mod attachments_http;
mod gateway_http;
pub(super) mod http;
mod phase_a;

use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, OnceLock},
};

use axum::{
    Json, Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
    routing::post,
};
use owlspace_server::{
    ServerBuilder, ServerConfig, ServerMode,
    auth::{AuthService, ManagedAgentRegistration},
    authority::{DefaultAccess, HumanCaller, WorkspaceScope},
    channels::{
        Caller, Change, Channel, ChannelDelta, ChannelError, ChannelFields, ChannelObserver,
        Channels, Command, Committed, Content, CreationPolicy, EntryKind, Kind, LinkSource,
        MessageEdit, MessageTarget, MessageUpload, Participant, PostingPolicy, Role,
    },
    config::PayloadStorage,
    files::{
        FileCaller, FileError, FileLimits, SpaceFiles, Upload,
        chat::{AttachmentUpload, ChatDownload, ChatSource, Promotion},
    },
    jobs::JobRunner,
    kanban::{
        self, BoardFields, Card, CardFields, CommentContent, CommentEdit, CommentTarget,
        CommentUpload, Kanban, KanbanError, Location, NewCard, Revision,
        links::{CardLinkScope, CardReference},
    },
};
use owlspace_types::fleet::{
    AgentCredentialIssued, AgentPermission, AgentRegistrationRequest, DeliveryPurpose,
};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use tower::ServiceExt as _;
use uuid::Uuid;

use crate::common::{
    self,
    auth::{BROWSER, Browser, PASSWORD, call, expect, login, registration, secret, session},
};

struct Fixture {
    app: Router,
    pool: PgPool,
    auth: AuthService,
    jobs: JobRunner,
    files: Option<SpaceFiles>,
    scope: WorkspaceScope,
    owner: Uuid,
}

fn human(account_id: Uuid) -> HumanCaller {
    HumanCaller { account_id }
}

async fn fixture(url: String, pool: PgPool, gateway_url: Option<String>) -> Fixture {
    server_fixture(url, pool, gateway_url, None, FileLimits::default(), "/").await
}

async fn server_fixture(
    url: String,
    pool: PgPool,
    gateway_url: Option<String>,
    storage: Option<PayloadStorage>,
    limits: FileLimits,
    pwa_base_path: &str,
) -> Fixture {
    server_fixture_with(
        url,
        pool,
        gateway_url,
        storage,
        limits,
        pwa_base_path,
        std::convert::identity,
    )
    .await
}

async fn server_fixture_with(
    url: String,
    pool: PgPool,
    gateway_url: Option<String>,
    storage: Option<PayloadStorage>,
    limits: FileLimits,
    pwa_base_path: &str,
    configure: impl FnOnce(ServerBuilder) -> ServerBuilder,
) -> Fixture {
    let capture = Arc::new(OnceLock::new());
    let slot = capture.clone();
    let built = configure(
        ServerBuilder::single_organization(ServerConfig {
            mode: if gateway_url.is_some() {
                ServerMode::Core
            } else {
                ServerMode::All
            },
            gateway_url,
            internal_shared_secret: Some(secret("test-channel-hints")),
            database_url: Some(secret(url)),
            storage,
            pwa_base_path: pwa_base_path.into(),
            auth_local_signup_enabled: true,
            bootstrap_admin_email: Some("owner@example.test".into()),
            bootstrap_admin_password: Some(secret(PASSWORD)),
            ..ServerConfig::default()
        })
        .with_quota_policy(crate::files::TestLimits(limits)),
    )
    .with_extension_routes(move |extension| {
        let auth = extension.auth;
        assert!(slot.set(auth).is_ok());
        Router::new()
    })
    .build_server()
    .await
    .unwrap();
    let (organization_id, workspace_id, owner) = sqlx::query_as("SELECT o.id, o.default_workspace_id, om.account_id
        FROM organizations o JOIN organization_members om ON om.organization_id = o.id WHERE om.role = 'owner'")
        .fetch_one(&pool).await.unwrap();
    Fixture {
        app: built.router,
        jobs: built.jobs.unwrap(),
        files: built.files,
        pool,
        auth: capture.get().unwrap().clone(),
        scope: WorkspaceScope {
            organization_id,
            workspace_id,
        },
        owner,
    }
}

impl Fixture {
    fn channels(&self) -> Channels<'_> {
        Channels::new(&self.auth)
    }

    async fn person(&self, email: &str, role: &str) -> (Uuid, Browser) {
        let (browser, body) = session(
            call(
                &self.app,
                Method::POST,
                &format!("{BROWSER}/auth/signup"),
                registration(email),
                None,
            )
            .await,
        )
        .await;
        let account = serde_json::from_value(body["account_id"].clone()).unwrap();
        sqlx::query("UPDATE organization_members SET role = $3 WHERE (organization_id, account_id) = ($1, $2)")
            .bind(self.scope.organization_id).bind(account).bind(role).execute(&self.pool).await.unwrap();
        (account, browser)
    }

    async fn agent(&self, permissions: Vec<AgentPermission>) -> (Uuid, AgentCredentialIssued) {
        let machine = Uuid::new_v4();
        sqlx::query("INSERT INTO machines (organization_id, id, owner_account_id, installation_id, kind, name)
            VALUES ($1, $2, $3, $2, 'managed_service', 'Channel worker')")
            .bind(self.scope.organization_id).bind(machine).bind(self.owner).execute(&self.pool).await.unwrap();
        sqlx::query("INSERT INTO workspace_machines (organization_id, workspace_id, machine_id) VALUES ($1, $2, $3)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(machine).execute(&self.pool).await.unwrap();
        sqlx::query("INSERT INTO group_machines (organization_id, workspace_id, group_id, machine_id)
            SELECT organization_id, workspace_id, id, $3 FROM groups WHERE (organization_id, workspace_id) = ($1, $2) AND name = 'default'")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(machine).execute(&self.pool).await.unwrap();
        let mut tx = self.auth.begin().await.unwrap();
        let (agent, effects) = self
            .auth
            .register_managed_agent(
                &mut tx,
                human(self.owner),
                &ManagedAgentRegistration {
                    scope: self.scope,
                    machine_id: machine,
                    agent: AgentRegistrationRequest {
                        agent_id: Uuid::new_v4(),
                        name: "Channel worker".into(),
                        permissions,
                    },
                    delivery_purposes: vec![DeliveryPurpose::Attention],
                },
            )
            .await
            .unwrap();
        tx.commit().await.unwrap();
        effects.publish(&self.auth).await;
        (machine, agent)
    }

    async fn create(&self, author: Uuid, kind: Kind, name: &str) -> Channel {
        self.channels()
            .create(self.scope, Caller::Human(human(author)), kind, fields(name))
            .await
            .unwrap()
            .channel
            .unwrap()
    }

    async fn mutate(
        &self,
        caller: Caller<'_>,
        channel: Uuid,
        command: Command,
    ) -> std::result::Result<Committed, ChannelError> {
        self.channels()
            .apply(self.scope, caller, channel, command)
            .await
    }

    async fn invite(&self, channel: Uuid, participant: Participant) {
        self.mutate(
            Caller::Human(human(self.owner)),
            channel,
            Command::SetMember {
                participant,
                role: Role::Member,
            },
        )
        .await
        .unwrap();
    }

    async fn get(&self, browser: &Browser, path: &str) -> Value {
        let uri = format!(
            "{BROWSER}/organizations/{}/workspaces/{}{path}",
            self.scope.organization_id, self.scope.workspace_id
        );
        expect(
            call(&self.app, Method::GET, &uri, Value::Null, Some(browser)).await,
            StatusCode::OK,
        )
        .await
    }

    async fn notice_count(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM notifications WHERE workspace_id = $1")
            .bind(self.scope.workspace_id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

fn fields(name: &str) -> ChannelFields {
    ChannelFields {
        name: name.into(),
        ..Default::default()
    }
}

fn send(body: &str, epoch: i64) -> Command {
    Command::Append {
        expected_thread_epoch: epoch,
        content: Content {
            body: body.into(),
            ..Default::default()
        },
    }
}

fn mention(account: Uuid) -> Content {
    Content {
        body: "A structured @mention".into(),
        mentioned_account_ids: vec![account],
        ..Default::default()
    }
}

#[tokio::test]
async fn workspace_provisions_general_and_preserves_default() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let (pool, workspace) = (f.pool, f.scope.workspace_id);
    let defaults: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT name, kind, posting_policy FROM channels WHERE workspace_id = $1 AND is_default",
    )
    .bind(workspace)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        defaults,
        [("general".into(), "public".into(), "all_members".into())]
    );
    for sql in [
        "UPDATE channels SET name = NULL WHERE workspace_id = $1 AND is_default",
        "UPDATE channels SET archived_at = now() WHERE workspace_id = $1 AND is_default",
        "UPDATE channels SET kind = 'private' WHERE workspace_id = $1 AND is_default",
        "UPDATE channels SET posting_policy = NULL WHERE workspace_id = $1 AND is_default",
    ] {
        assert!(
            sqlx::query(sql)
                .bind(workspace)
                .execute(&pool)
                .await
                .is_err()
        );
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn channel_policy_and_visibility_follow_workspace_and_membership() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let service = f.channels();
    let owner = Caller::Human(human(f.owner));
    let mut tx = f.auth.begin().await.unwrap();
    let regular = f
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            human(f.owner),
            f.scope.organization_id,
            "Another",
            DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    for scope in [f.scope, regular] {
        let rows = service.list(scope, owner).await.unwrap();
        assert_eq!(rows.len(), 1);
        let general = &rows[0].channel;
        assert!(general.is_default && general.name.as_deref() == Some("general"));
        for command in [
            Command::MakePrivate {
                expected_revision: 1,
            },
            Command::Archive {
                expected_revision: 1,
            },
            Command::Settings {
                expected_revision: 1,
                fields: fields("new-name"),
            },
        ] {
            assert!(matches!(
                service.apply(scope, owner, general.id, command).await,
                Err(ChannelError::Invalid(_))
            ));
        }
    }
    let (member, _) = f.person("member@example.test", "member").await;
    let (admin, _) = f.person("admin@example.test", "admin").await;
    let (viewer, _) = f.person("viewer@example.test", "viewer").await;
    let existing: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM members WHERE workspace_id = $1 AND account_id = $2",
    )
    .bind(f.scope.workspace_id)
    .bind(admin)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(existing, 0);
    let member = Caller::Human(human(member));
    let admin = Caller::Human(human(admin));
    service
        .set_creation_policies(
            f.scope,
            admin,
            CreationPolicy::MembersAndAdmins,
            CreationPolicy::AdminsOnly,
        )
        .await
        .unwrap();
    assert!(
        service
            .create(f.scope, member, Kind::Private, fields("denied"))
            .await
            .is_err()
    );
    let public = service
        .create(f.scope, member, Kind::Public, fields("Open"))
        .await
        .unwrap()
        .channel
        .unwrap();
    service
        .set_creation_policies(
            f.scope,
            admin,
            CreationPolicy::AdminsOnly,
            CreationPolicy::MembersAndAdmins,
        )
        .await
        .unwrap();
    assert!(
        service
            .create(f.scope, member, Kind::Public, fields("denied"))
            .await
            .is_err()
    );
    assert!(
        service
            .create(f.scope, member, Kind::Private, fields("permitted"))
            .await
            .is_ok()
    );
    assert!(
        service
            .create(
                f.scope,
                Caller::Human(human(viewer)),
                Kind::Private,
                fields("denied")
            )
            .await
            .is_err()
    );
    let message = f
        .mutate(owner, public.id, send("Hello", 1))
        .await
        .unwrap()
        .message
        .unwrap();
    let viewer_caller = Caller::Human(human(viewer));
    assert!(
        f.mutate(viewer_caller, public.id, send("No", 1))
            .await
            .is_err()
    );
    assert_eq!(
        service
            .mark_read(f.scope, viewer_caller, public.id, message.id)
            .await
            .unwrap(),
        1
    );
    let settings = f
        .mutate(
            admin,
            public.id,
            Command::Settings {
                expected_revision: 1,
                fields: ChannelFields {
                    posting_policy: PostingPolicy::ManagersOnly,
                    ..fields("Open")
                },
            },
        )
        .await
        .unwrap()
        .channel
        .unwrap();
    let (other, _) = f.person("outsider@example.test", "member").await;
    let other = Caller::Human(human(other));
    assert!(
        f.mutate(other, public.id, send("Denied by posting policy", 1))
            .await
            .is_err()
    );
    assert!(
        f.mutate(member, public.id, send("Creator is manager", 1))
            .await
            .is_ok()
    );
    f.invite(public.id, Participant::Human(viewer)).await;
    f.mutate(
        admin,
        public.id,
        Command::MakePrivate {
            expected_revision: settings.revision,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        service.history(f.scope, other, public.id, 0, 50).await,
        Err(ChannelError::NotFound)
    ));
    for authorized in [member, admin, viewer_caller] {
        assert!(
            service
                .history(f.scope, authorized, public.id, 0, 50)
                .await
                .is_ok()
        );
    }
    assert!(
        f.mutate(viewer_caller, public.id, send("Still readonly", 1))
            .await
            .is_err()
    );
    assert_eq!(
        service
            .mark_read(f.scope, viewer_caller, public.id, message.id)
            .await
            .unwrap(),
        1
    );
    assert!(
        f.mutate(
            admin,
            public.id,
            Command::MakePrivate {
                expected_revision: settings.revision + 1
            }
        )
        .await
        .is_err()
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn agent_channel_admission_requires_dispatch_and_live_read() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let channel = f.create(f.owner, Kind::Private, "Private").await;
    let (machine, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let (_, write_only) = f.agent(vec![AgentPermission::Write]).await;
    let owner = Caller::Human(human(f.owner));
    let agent_caller = Caller::Agent(&agent.credential);
    let admit = |agent| Command::SetMember {
        participant: Participant::Agent(agent),
        role: Role::Member,
    };
    let mention_agent = || Command::Append {
        expected_thread_epoch: 1,
        content: Content {
            body: "@agent".into(),
            mentioned_agent_ids: vec![agent.agent_id],
            ..Default::default()
        },
    };
    assert!(
        f.mutate(agent_caller, channel.id, admit(agent.agent_id))
            .await
            .is_err()
    );
    let denied_mention = f.mutate(owner, channel.id, mention_agent()).await.unwrap();
    assert_eq!(denied_mention.message.unwrap().body, "@agent");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM deliveries WHERE channel_id=$1")
            .bind(channel.id)
            .fetch_one(&f.pool)
            .await
            .unwrap(),
        0
    );
    assert!(
        f.mutate(owner, channel.id, admit(write_only.agent_id))
            .await
            .is_err()
    );
    let (member, _) = f.person("manager@example.test", "member").await;
    let manager = f.create(member, Kind::Private, "Others").await;
    sqlx::query("DELETE FROM group_machines WHERE workspace_id = $1 AND machine_id = $2")
        .bind(f.scope.workspace_id)
        .bind(machine)
        .execute(&f.pool)
        .await
        .unwrap();
    assert!(
        f.mutate(
            Caller::Human(human(member)),
            manager.id,
            admit(agent.agent_id)
        )
        .await
        .is_err()
    );
    sqlx::query("INSERT INTO group_machines (organization_id, workspace_id, group_id, machine_id)
        SELECT organization_id, workspace_id, id, $2 FROM groups WHERE workspace_id = $1 AND name = 'default'")
        .bind(f.scope.workspace_id).bind(machine).execute(&f.pool).await.unwrap();
    f.invite(channel.id, Participant::Agent(agent.agent_id))
        .await;
    assert!(f.mutate(owner, channel.id, mention_agent()).await.is_ok());
    assert!(
        f.mutate(agent_caller, channel.id, send("Reply", 1))
            .await
            .is_ok()
    );
    assert!(
        f.mutate(owner, channel.id, send("Plain @other-agent stays plain", 1))
            .await
            .is_ok()
    );
    f.mutate(
        owner,
        channel.id,
        Command::RemoveMember(Participant::Agent(agent.agent_id)),
    )
    .await
    .unwrap();
    assert!(matches!(
        f.channels()
            .history(f.scope, agent_caller, channel.id, 0, 50)
            .await,
        Err(ChannelError::NotFound)
    ));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn agent_dm_retained_history_obeys_current_authority() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let service = f.channels();
    let (account, browser) = f.person("dm-human@example.test", "member").await;
    let (other_admin, _) = f.person("dm-admin@example.test", "admin").await;
    let (machine, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let user = Caller::Human(human(account));
    let agent_caller = Caller::Agent(&agent.credential);
    // HTTP owns concurrent canonical creation; exercise retained-history policy here.
    let dm = service
        .open_dm(f.scope, user, agent.agent_id)
        .await
        .unwrap()
        .channel
        .unwrap();
    assert!(
        service
            .members(f.scope, user, dm.id)
            .await
            .unwrap()
            .is_empty()
    );
    for outsider in [f.owner, other_admin] {
        let outsider = Caller::Human(human(outsider));
        assert!(matches!(
            service.history(f.scope, outsider, dm.id, 0, 10).await,
            Err(ChannelError::NotFound)
        ));
        assert!(f.mutate(outsider, dm.id, send("Denied", 1)).await.is_err());
    }
    f.mutate(user, dm.id, send("Prompt", 1)).await.unwrap();
    assert_eq!(f.notice_count().await, 0);
    let reply = f
        .mutate(agent_caller, dm.id, send("Reply", 1))
        .await
        .unwrap()
        .message
        .unwrap();
    assert_eq!(f.notice_count().await, 1);
    let active = f.get(&browser, "/inbox").await;
    assert_eq!(active["groups"][0]["anchor_id"], json!(dm.id));
    assert_eq!(active["groups"][0]["category"], "mention");
    assert!(
        f.mutate(
            user,
            dm.id,
            Command::Delete {
                message_id: reply.id,
                expected_revision: 1
            }
        )
        .await
        .is_err()
    );
    sqlx::query("UPDATE agents SET permissions = ARRAY['read'] WHERE id = $1")
        .bind(agent.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert!(
        f.mutate(agent_caller, dm.id, send("No live write", 1))
            .await
            .is_err()
    );
    sqlx::query("UPDATE agents SET permissions = ARRAY['read','write'] WHERE id = $1")
        .bind(agent.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM group_machines WHERE workspace_id = $1 AND machine_id = $2")
        .bind(f.scope.workspace_id)
        .bind(machine)
        .execute(&f.pool)
        .await
        .unwrap();
    assert!(
        f.mutate(agent_caller, dm.id, send("Human can no longer exchange", 1))
            .await
            .is_err()
    );
    assert!(
        f.mutate(
            user,
            dm.id,
            Command::Reset {
                expected_thread_epoch: 1
            }
        )
        .await
        .is_err()
    );
    assert!(
        f.mutate(
            user,
            dm.id,
            Command::SetProject {
                expected_revision: 1,
                project_id: None
            }
        )
        .await
        .is_err()
    );
    assert!(
        service
            .history(f.scope, agent_caller, dm.id, 0, 10)
            .await
            .is_ok()
    );
    sqlx::query("UPDATE workspace_machines SET detached_at = clock_timestamp() WHERE workspace_id = $1 AND machine_id = $2")
        .bind(f.scope.workspace_id).bind(machine).execute(&f.pool).await.unwrap();
    sqlx::query("UPDATE agents SET removed_at = clock_timestamp() WHERE id = $1")
        .bind(agent.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        service
            .history(f.scope, user, dm.id, 0, 10)
            .await
            .unwrap()
            .1
            .len(),
        2
    );
    assert!(f.mutate(user, dm.id, send("Detached", 1)).await.is_err());
    assert_eq!(
        service
            .open_dm(f.scope, user, agent.agent_id)
            .await
            .unwrap()
            .channel
            .unwrap()
            .id,
        dm.id
    );
    sqlx::query("UPDATE organization_members SET role = 'viewer' WHERE (organization_id, account_id) = ($1, $2)")
        .bind(f.scope.organization_id).bind(account).execute(&f.pool).await.unwrap();
    assert!(
        service
            .open_dm(f.scope, user, agent.agent_id)
            .await
            .is_err()
    );
    assert!(matches!(
        service.history(f.scope, user, dm.id, 0, 10).await,
        Err(ChannelError::NotFound)
    ));
    let hidden = f.get(&browser, "/inbox").await;
    assert_eq!(hidden["unread_group_count"], 0);
    assert_eq!(hidden["groups"], json!([]));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn channel_timeline_fences_edits_and_epochs_and_separates_inbox_from_cursors() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let service = f.channels();
    let owner = Caller::Human(human(f.owner));
    let (account, browser) = f.person("mentioned@example.test", "member").await;
    let reader = Caller::Human(human(account));
    let channel = f.create(f.owner, Kind::Public, "Timeline").await;
    let first = f
        .mutate(owner, channel.id, send("First", 1))
        .await
        .unwrap()
        .message
        .unwrap();
    let second = f
        .mutate(owner, channel.id, send("Second", 1))
        .await
        .unwrap()
        .message
        .unwrap();
    assert_eq!((first.seq, second.seq), (1, 2));
    assert_eq!(f.notice_count().await, 0);
    let summary = |rows: Vec<owlspace_server::channels::ChannelSummary>| {
        let row = rows
            .into_iter()
            .find(|r| r.channel.id == channel.id)
            .unwrap();
        (row.has_unread, row.has_unread_mention)
    };
    assert_eq!(
        summary(service.list(f.scope, reader).await.unwrap()),
        (true, false)
    );
    assert_eq!(
        service
            .mark_read(f.scope, reader, channel.id, second.id)
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        service
            .mark_read(f.scope, reader, channel.id, first.id)
            .await
            .unwrap(),
        2
    );
    let edit = |revision, content| Command::Edit {
        message_id: first.id,
        expected_revision: revision,
        content,
    };
    assert!(
        f.mutate(reader, channel.id, edit(1, mention(account)))
            .await
            .is_err()
    );
    assert!(matches!(
        f.mutate(owner, channel.id, edit(2, mention(account))).await,
        Err(ChannelError::Revision { current: 1 })
    ));
    let revised = f
        .mutate(owner, channel.id, edit(1, mention(account)))
        .await
        .unwrap()
        .message
        .unwrap();
    assert_eq!((revised.seq, revised.revision), (1, 2));
    assert_eq!(
        summary(service.list(f.scope, reader).await.unwrap()),
        (false, false)
    );
    assert_eq!(f.notice_count().await, 1);
    f.mutate(owner, channel.id, edit(2, mention(account)))
        .await
        .unwrap();
    assert_eq!(f.notice_count().await, 1);
    f.mutate(owner, channel.id, edit(3, Content::default()))
        .await
        .unwrap();
    f.mutate(owner, channel.id, edit(4, mention(account)))
        .await
        .unwrap();
    assert_eq!(
        f.notice_count().await,
        2,
        "fresh edit source bypasses old source dedupe"
    );
    let reset = f
        .mutate(
            owner,
            channel.id,
            Command::Reset {
                expected_thread_epoch: 1,
            },
        )
        .await
        .unwrap();
    let divider = reset.message.unwrap();
    assert_eq!(reset.channel.as_ref().unwrap().thread_epoch, 2);
    assert_eq!(
        (divider.seq, divider.entry_kind, divider.thread_epoch),
        (3, EntryKind::ContextDivider, 2)
    );
    assert!(
        f.mutate(
            owner,
            channel.id,
            Command::Delete {
                message_id: divider.id,
                expected_revision: 1
            }
        )
        .await
        .is_err()
    );
    assert!(
        service
            .mark_read(f.scope, reader, channel.id, divider.id)
            .await
            .is_err()
    );
    assert_eq!(
        summary(service.list(f.scope, reader).await.unwrap()),
        (false, false)
    );
    assert!(matches!(
        f.mutate(owner, channel.id, send("Stale", 1)).await,
        Err(ChannelError::ThreadEpoch { current: 2 })
    ));
    let message = f
        .mutate(
            owner,
            channel.id,
            Command::Append {
                expected_thread_epoch: 2,
                content: mention(account),
            },
        )
        .await
        .unwrap()
        .message
        .unwrap();
    assert_eq!(message.seq, 4);
    assert_eq!(
        summary(service.list(f.scope, reader).await.unwrap()),
        (true, true)
    );
    f.mutate(
        owner,
        channel.id,
        Command::Delete {
            message_id: message.id,
            expected_revision: 1,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        summary(service.list(f.scope, reader).await.unwrap()),
        (false, false)
    );
    let (_, history) = service
        .history(f.scope, reader, channel.id, 0, 50)
        .await
        .unwrap();
    assert_eq!(history.len(), 4);
    assert!(history[3].deleted_at.is_some() && history[3].body.is_empty());
    let replay_rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM workspace_events WHERE workspace_id = $1")
            .bind(f.scope.workspace_id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(replay_rows, 0);
    let inbox = f.get(&browser, "/inbox").await;
    assert_eq!(inbox["unread_group_count"], 1);
    assert_eq!(inbox["groups"][0]["anchor_id"], json!(channel.id));
    f.mutate(
        owner,
        channel.id,
        Command::MakePrivate {
            expected_revision: reset.channel.as_ref().unwrap().revision,
        },
    )
    .await
    .unwrap();
    // Seed impossible ordinary replay rows to test defensive filtering independently of producers.
    let mut tx = f.auth.begin().await.unwrap();
    for (seq, kind, id) in [
        (1_i64, "channel", channel.id),
        (2, "channel_message", first.id),
    ] {
        sqlx::query("INSERT INTO workspace_events (organization_id, workspace_id, seq, event_id, event_type,
            resource_kind, resource_id, actor_kind, payload, expires_at) VALUES ($1, $2, $3, $4, 'fixture.changed', $5, $6, 'system', '{}', clock_timestamp() + interval '30 days')")
            .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(seq).bind(Uuid::new_v4())
            .bind(kind).bind(id).execute(&mut *tx).await.unwrap();
    }
    sqlx::query("UPDATE workspace_event_heads SET last_seq = 2 WHERE (organization_id, workspace_id) = ($1, $2)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let inbox = f.get(&browser, "/inbox").await;
    assert_eq!(inbox["groups"], json!([]));
    assert_eq!(inbox["unread_group_count"], 0);
    let notices = f
        .get(
            &browser,
            &format!(
                "/inbox/notices?anchor_kind=channel&anchor_id={}",
                channel.id
            ),
        )
        .await;
    assert_eq!(notices["notices"], json!([]));
    let replay = f.get(&browser, "/events").await;
    assert_eq!(replay["events"], json!([]));
    assert_eq!(replay["last_seq"], 2);
    f.invite(channel.id, Participant::Human(account)).await;
    assert_eq!(
        f.get(&browser, "/events").await["events"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

struct RejectReset;

impl ChannelObserver for RejectReset {
    fn before_commit<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        delta: ChannelDelta<'a>,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<owlspace_server::dispatch::ObserverEffects, ChannelError>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            assert_eq!(delta.change, Change::Reset);
            assert_eq!(delta.channel.thread_epoch, 2);
            let divider = delta.message.unwrap();
            assert_eq!(divider.entry_kind, EntryKind::ContextDivider);
            let epoch: i64 =
                sqlx::query_scalar("SELECT thread_epoch FROM channel_messages WHERE id = $1")
                    .bind(divider.id)
                    .fetch_one(&mut **tx)
                    .await?;
            assert_eq!(epoch, 2);
            Err(ChannelError::Invalid("observer rejected fixture mutation"))
        })
    }
}

#[tokio::test]
async fn channel_observer_uses_the_mutation_transaction() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let channel = f.create(f.owner, Kind::Public, "Observed").await;
    let owner = Caller::Human(human(f.owner));
    assert!(
        f.channels()
            .with_observer(&RejectReset)
            .apply(
                f.scope,
                owner,
                channel.id,
                Command::Reset {
                    expected_thread_epoch: 1
                }
            )
            .await
            .is_err()
    );
    let (channel, entries) = f
        .channels()
        .history(f.scope, owner, channel.id, 0, 10)
        .await
        .unwrap();
    assert_eq!(channel.thread_epoch, 1);
    assert!(entries.is_empty());
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn channel_hints_target_current_browser_epochs_after_commit() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gateway = format!("http://{}", listener.local_addr().unwrap());
    let (send_push, mut pushes) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let callback = Router::new().route(
        "/internal/ws/push",
        post(move |Json(body): Json<Value>| {
            let tx = send_push.clone();
            async move {
                tx.send(body).unwrap();
                StatusCode::OK
            }
        }),
    );
    let task = tokio::spawn(async move { axum::serve(listener, callback).await.unwrap() });
    let f = fixture(url, pool, Some(gateway.clone())).await;
    let (admin, _) = f.person("push-admin@example.test", "admin").await;
    let (reader, _) = f.person("push-reader@example.test", "member").await;
    let (revoked, _) = f.person("push-revoked@example.test", "member").await;
    login(&f.app, "owner@example.test", PASSWORD).await;
    let owner_member: Uuid =
        sqlx::query_scalar("SELECT id FROM members WHERE workspace_id = $1 AND account_id = $2")
            .bind(f.scope.workspace_id)
            .bind(f.owner)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    let mut epochs = Vec::new();
    for (account, principal) in [
        (f.owner, owner_member.to_string()),
        (admin, format!("account:{admin}")),
        (reader, format!("account:{reader}")),
        (revoked, format!("account:{revoked}")),
    ] {
        let epoch: i64 = sqlx::query_scalar("INSERT INTO ws_connections (organization_id, workspace_id, kind, principal_id,
            account_id, bff_session_id, authority_expires_at, gateway_url, state)
            SELECT $1, $2, 'browser', $3, $4, id, expires_at, $5, 'open' FROM bff_sessions WHERE account_id = $4
            RETURNING connection_epoch")
            .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(&principal).bind(account).bind(&gateway)
            .fetch_one(&f.pool).await.unwrap();
        epochs.push((principal, epoch));
    }
    sqlx::query("UPDATE bff_sessions SET revoked_at = clock_timestamp() WHERE account_id = $1")
        .bind(revoked)
        .execute(&f.pool)
        .await
        .unwrap();
    let owner = Caller::Human(human(f.owner));
    let channel = f.create(f.owner, Kind::Public, "Public").await;
    let message = f
        .mutate(
            owner,
            channel.id,
            Command::Append {
                expected_thread_epoch: 1,
                content: mention(reader),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        f.channels()
            .history(f.scope, owner, channel.id, 0, 10)
            .await
            .unwrap()
            .1
            .len(),
        1
    );
    assert!(pushes.try_recv().is_err());
    message.hint(&f.jobs, &f.auth).await;
    expect_push(&mut pushes, "channels", &epochs[..3]);
    expect_push(&mut pushes, "inbox", &epochs[2..3]);
    let private = f
        .mutate(
            owner,
            channel.id,
            Command::MakePrivate {
                expected_revision: 1,
            },
        )
        .await
        .unwrap();
    private.hint(&f.jobs, &f.auth).await;
    expect_push(&mut pushes, "channels", &epochs[..2]);
    // Even a delayed mention hint rechecks current ChannelRead; the former reader is out.
    message.hint(&f.jobs, &f.auth).await;
    expect_push(&mut pushes, "channels", &epochs[..2]);
    assert!(pushes.try_recv().is_err());
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let dm = f
        .channels()
        .open_dm(f.scope, owner, agent.agent_id)
        .await
        .unwrap()
        .channel
        .unwrap();
    let reply = f
        .mutate(Caller::Agent(&agent.credential), dm.id, send("Reply", 1))
        .await
        .unwrap();
    reply.hint(&f.jobs, &f.auth).await;
    expect_push(&mut pushes, "channels", &epochs[..1]);
    expect_push(&mut pushes, "inbox", &epochs[..1]);
    sqlx::query("UPDATE ws_connections SET authority_expires_at = clock_timestamp()")
        .execute(&f.pool)
        .await
        .unwrap();
    reply.hint(&f.jobs, &f.auth).await;
    assert!(pushes.try_recv().is_err());
    task.abort();
}

fn expect_push(
    pushes: &mut tokio::sync::mpsc::UnboundedReceiver<Value>,
    scope: &str,
    recipients: &[(String, i64)],
) {
    use std::collections::BTreeSet;

    let push = pushes.try_recv().unwrap();
    assert_eq!(push["hint"], json!({"scope": scope}));
    let members: BTreeSet<String> = serde_json::from_value(push["member_ids"].clone()).unwrap();
    let epochs: BTreeSet<i64> = serde_json::from_value(push["epochs"].clone()).unwrap();
    assert_eq!(
        members,
        recipients
            .iter()
            .map(|(principal, _)| principal.clone())
            .collect()
    );
    assert_eq!(epochs, recipients.iter().map(|(_, epoch)| *epoch).collect());
}

#[tokio::test]
async fn write_only_agent_gets_public_receipt_without_read_projection() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let public = f.create(f.owner, Kind::Public, "Public").await;
    let private = f.create(f.owner, Kind::Private, "Private").await;
    let (_, agent) = f.agent(vec![AgentPermission::Write]).await;
    let actor = Caller::Agent(&agent.credential);
    assert!(f.channels().list(f.scope, actor).await.is_err());
    assert!(
        f.mutate(actor, private.id, send("Denied", 1))
            .await
            .is_err()
    );
    let receipt = f
        .mutate(actor, public.id, send("Write-only delivery", 1))
        .await
        .unwrap();
    assert_eq!(receipt.channel_id, public.id);
    assert_eq!(receipt.revision, 1);
    assert!(receipt.channel.is_none() && receipt.message.is_none());
    let id = receipt.message_id.unwrap();
    let owner = Caller::Human(human(f.owner));
    let (_, messages) = f
        .channels()
        .history(f.scope, owner, public.id, 0, 10)
        .await
        .unwrap();
    assert_eq!(messages[0].id, id);
    assert_eq!(messages[0].author_principal_id, Some(agent.agent_id));
    f.mutate(
        owner,
        public.id,
        Command::Settings {
            expected_revision: 1,
            fields: ChannelFields {
                posting_policy: PostingPolicy::ManagersOnly,
                ..fields("Public")
            },
        },
    )
    .await
    .unwrap();
    assert!(
        f.mutate(actor, public.id, send("Denied by policy", 1))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn first_dm_send_rolls_back_creation_on_stale_epoch_and_can_own_attachment() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let owner = Caller::Human(human(f.owner));
    let service = f.channels();
    let content = || Content {
        body: "First message".into(),
        ..Default::default()
    };
    assert!(matches!(
        service
            .send_dm(f.scope, owner, agent.agent_id, 2, content())
            .await,
        Err(ChannelError::ThreadEpoch { current: 1 })
    ));
    assert_eq!(service.list(f.scope, owner).await.unwrap().len(), 1);
    let sent = service
        .send_dm(f.scope, owner, agent.agent_id, 1, content())
        .await
        .unwrap();
    assert_eq!(sent.message.as_ref().unwrap().seq, 1);
    assert_eq!(
        service
            .open_dm(f.scope, owner, agent.agent_id)
            .await
            .unwrap()
            .channel_id,
        sent.channel_id
    );
    let insert = "INSERT INTO attachments (organization_id, workspace_id, id, message_id, storage_key, size_bytes,
        sha256, content_type, filename) VALUES ($1, $2, $3, $4, $5, 0, repeat('a', 64), 'text/plain', 'fixture.txt')";
    for (key, message, valid) in [
        ("message-backed", sent.message_id, true),
        ("no-owner", None, false),
        ("bad-message", Some(Uuid::new_v4()), false),
    ] {
        let result = sqlx::query(insert)
            .bind(f.scope.organization_id)
            .bind(f.scope.workspace_id)
            .bind(Uuid::new_v4())
            .bind(message)
            .bind(key)
            .execute(&f.pool)
            .await;
        assert_eq!(result.is_ok(), valid);
    }
}

fn revision(id: Uuid, expected: i64) -> Revision {
    Revision { id, expected }
}

impl Fixture {
    async fn board(&self) -> Uuid {
        Kanban::new(&self.auth)
            .apply(
                self.scope,
                kanban::Caller::Human(human(self.owner)),
                kanban::Command::CreateBoard(BoardFields {
                    name: "Channel links".into(),
                    ..Default::default()
                }),
            )
            .await
            .unwrap()
            .id
    }

    async fn card(
        &self,
        account: Uuid,
        board: Uuid,
        title: &str,
        source: (Option<Uuid>, Option<Uuid>),
    ) -> Result<Card, KanbanError> {
        let (column, board_revision, column_revision): (Uuid, i64, i64) = sqlx::query_as(
            "SELECT c.id,b.revision,c.revision FROM boards b JOIN columns c ON
               (c.organization_id,c.workspace_id,c.board_id) = (b.organization_id,b.workspace_id,b.id)
             WHERE b.id = $1 AND c.category = 'backlog' AND c.is_default_for_category"
        ).bind(board).fetch_one(&self.pool).await.unwrap();
        Ok(Kanban::new(&self.auth)
            .apply(
                self.scope,
                kanban::Caller::Human(human(account)),
                kanban::Command::CreateCard(NewCard {
                    organization: kanban::CardOrganization::default(),
                    location: Location {
                        board: revision(board, board_revision),
                        column: revision(column, column_revision),
                    },
                    position: 0,
                    fields: CardFields {
                        title: title.into(),
                        description: String::new(),
                        project_id: None,
                    },
                    source_channel_id: source.0,
                    source_message_id: source.1,
                }),
            )
            .await?
            .card
            .unwrap())
    }

    async fn agent_usage(&self, token: &str) -> Value {
        let request = Request::builder()
            .uri(format!(
                "/api/machine/organizations/{}/workspaces/{}/usage",
                self.scope.organization_id, self.scope.workspace_id
            ))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        expect(
            self.app.clone().oneshot(request).await.unwrap(),
            StatusCode::OK,
        )
        .await
    }

    async fn org_usage(&self, browser: &Browser) -> Value {
        expect(
            call(
                &self.app,
                Method::GET,
                &format!(
                    "{BROWSER}/organizations/{}/usage",
                    self.scope.organization_id
                ),
                Value::Null,
                Some(browser),
            )
            .await,
            StatusCode::OK,
        )
        .await
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn message_card_links_preserve_provenance_and_recheck_both_endpoints() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let (member, _) = f.person("link-member@example.test", "member").await;
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let (_, write_only) = f.agent(vec![AgentPermission::Write]).await;
    let owner = Caller::Human(human(f.owner));
    let user = Caller::Human(human(member));
    let origin = url::Url::parse("https://owl.example").unwrap();
    let service = f.channels().with_link_scope(CardLinkScope {
        origin: &origin,
        base_path: "",
        organization: None,
        workspace: "default",
    });
    let board = f.board().await;
    let a = f.card(f.owner, board, "Prose", (None, None)).await.unwrap();
    let b = f.card(f.owner, board, "URL", (None, None)).await.unwrap();
    let c = f
        .card(f.owner, board, "Code or explicit", (None, None))
        .await
        .unwrap();
    let private = f
        .create(f.owner, Kind::Private, "Restricted planning")
        .await;
    let body = format!(
        "Private plan #{} [canonical]({}default/cards/{}) `#{}`\n\n```\n#{}\n```\n\nhttps://other.example/default/cards/{} #99999",
        a.card_number, origin, b.id, c.card_number, c.card_number, c.id
    );
    let initial = service
        .apply(
            f.scope,
            owner,
            private.id,
            Command::Append {
                expected_thread_epoch: 1,
                content: Content {
                    body,
                    card_ids: Some(vec![a.id]),
                    ..Default::default()
                },
            },
        )
        .await
        .unwrap()
        .message
        .unwrap();
    assert_eq!(
        initial
            .linked_cards
            .iter()
            .map(|card| card.card_id)
            .collect::<Vec<_>>(),
        vec![a.id, b.id]
    );
    let summary = &initial.linked_cards[0];
    assert_eq!(
        (
            summary.card_id,
            summary.card_number,
            summary.title.as_str(),
            summary.column_category,
            summary.board_id,
            summary.archived
        ),
        (
            a.id,
            a.card_number,
            "Prose",
            kanban::Category::Backlog,
            board,
            false
        )
    );
    assert_eq!(initial.link_locations.len(), 3);
    let from_private = (Some(private.id), Some(initial.id));
    assert!(matches!(
        f.card(f.owner, board, "Partial", (Some(private.id), None))
            .await,
        Err(KanbanError::Invalid(_))
    ));
    assert!(matches!(
        f.card(member, board, "Forbidden private source", from_private)
            .await,
        Err(KanbanError::NotFound)
    ));
    let linked = f
        .card(f.owner, board, "From private", from_private)
        .await
        .unwrap();
    let edit = |expected_revision, body, card_ids, card_numbers| Command::Edit {
        message_id: initial.id,
        expected_revision,
        content: Content {
            body,
            card_ids,
            card_numbers,
            ..Default::default()
        },
    };
    let kept = service
        .apply(
            f.scope,
            owner,
            private.id,
            edit(1, "Body links removed".into(), None, None),
        )
        .await
        .unwrap()
        .message
        .unwrap();
    assert_eq!(
        kept.link_locations
            .iter()
            .map(|l| (l.card_id, l.source))
            .collect::<Vec<_>>(),
        vec![
            (a.id, LinkSource::Explicit),
            (linked.id, LinkSource::CreatedFromMessage)
        ]
    );
    let replaced = service
        .apply(
            f.scope,
            owner,
            private.id,
            edit(
                2,
                format!("#{}", linked.card_number),
                None,
                Some(vec![c.card_number]),
            ),
        )
        .await
        .unwrap()
        .message
        .unwrap();
    assert_eq!(
        replaced
            .linked_cards
            .iter()
            .map(|card| card.card_id)
            .collect::<Vec<_>>(),
        vec![c.id, linked.id]
    );
    assert_eq!(replaced.link_locations.len(), 3);
    assert!(
        service
            .apply(
                f.scope,
                owner,
                private.id,
                edit(3, "invalid edit".into(), Some(vec![Uuid::new_v4()]), None)
            )
            .await
            .is_err()
    );
    let (_, history) = service
        .history(f.scope, owner, private.id, 0, 10)
        .await
        .unwrap();
    assert_eq!(history[0].revision, 3);
    assert_eq!(history[0].link_locations.len(), 3);
    let clear = service
        .apply(
            f.scope,
            owner,
            private.id,
            edit(3, format!("#{}", linked.card_number), Some(vec![]), None),
        )
        .await
        .unwrap()
        .message
        .unwrap();
    assert_eq!(clear.linked_cards.len(), 1);
    assert_eq!(clear.link_locations.len(), 2);
    assert!(
        clear
            .link_locations
            .iter()
            .any(|l| l.source == LinkSource::CreatedFromMessage)
    );

    let kanban = Kanban::new(&f.auth);
    let card_reader = |account| kanban::Caller::Human(human(account));
    let detail = kanban
        .get_card(f.scope, card_reader(f.owner), CardReference::Id(linked.id))
        .await
        .unwrap();
    assert_eq!(
        detail.source_channel_message,
        Some((private.id, initial.id))
    );
    assert_eq!(
        detail.linked_discussions[0].channel_name.as_deref(),
        Some("Restricted planning")
    );
    let hidden = kanban
        .get_card(
            f.scope,
            card_reader(member),
            CardReference::Number(linked.card_number),
        )
        .await
        .unwrap();
    assert!(hidden.linked_discussions.is_empty() && hidden.source_channel_message.is_none());
    f.invite(private.id, Participant::Human(member)).await;
    let admitted = kanban
        .get_card(f.scope, card_reader(member), CardReference::Id(linked.id))
        .await
        .unwrap();
    assert_eq!(admitted.linked_discussions[0].message_id, initial.id);
    let dm = service
        .send_dm(
            f.scope,
            user,
            agent.agent_id,
            1,
            Content {
                body: "Confidential DM source".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let dm_source = (Some(dm.channel_id), dm.message_id);
    assert!(matches!(
        f.card(f.owner, board, "Forbidden DM source", dm_source)
            .await,
        Err(KanbanError::NotFound)
    ));
    let from_dm = f.card(member, board, "From DM", dm_source).await.unwrap();
    let admin = kanban
        .get_card(f.scope, card_reader(f.owner), CardReference::Id(from_dm.id))
        .await
        .unwrap();
    assert!(admin.source_channel_message.is_none() && admin.linked_discussions.is_empty());
    let private_ids = [
        private.id.to_string(),
        initial.id.to_string(),
        dm.channel_id.to_string(),
        dm.message_id.unwrap().to_string(),
        "Confidential DM source".into(),
        "Restricted planning".into(),
    ];
    let events: Vec<(String, String)> = sqlx::query_as("SELECT ca.summary::text,we.payload::text FROM card_activity ca
        JOIN workspace_events we ON we.event_id = ca.event_id WHERE ca.card_id = ANY($1) AND ca.operation='created'")
        .bind(vec![linked.id, from_dm.id]).fetch_all(&f.pool).await.unwrap();
    assert_eq!(events.len(), 2);
    for (summary, event) in events {
        assert!(
            private_ids
                .iter()
                .all(|secret| !summary.contains(secret) && !event.contains(secret))
        );
    }

    kanban
        .apply(
            f.scope,
            card_reader(f.owner),
            kanban::Command::Card(kanban::CardChange {
                card: revision(linked.id, linked.revision),
                run_fence: None,
                action: kanban::CardAction::Archive,
            }),
        )
        .await
        .unwrap();
    let (_, history) = service
        .history(f.scope, owner, private.id, 0, 10)
        .await
        .unwrap();
    assert_eq!(history[0].linked_cards.len(), 1);
    assert!(history[0].linked_cards[0].archived);
    assert!(!history[0].link_locations.is_empty());
    assert_eq!(history[0].body, format!("#{}", linked.card_number));
    let public = f.create(f.owner, Kind::Public, "Link test").await;
    let writer = Caller::Agent(&write_only.credential);
    let body = format!("Prose reference #{} remains visible as text", a.card_number);
    let receipt = f.mutate(writer, public.id, send(&body, 1)).await.unwrap();
    assert!(receipt.message.is_none());
    let (_, rows) = service
        .history(f.scope, owner, public.id, 0, 10)
        .await
        .unwrap();
    assert_eq!(rows[0].body, body);
    assert!(rows[0].linked_cards.is_empty() && rows[0].link_locations.is_empty());
    assert!(
        f.mutate(
            writer,
            public.id,
            Command::Append {
                expected_thread_epoch: 1,
                content: Content {
                    card_numbers: Some(vec![a.card_number]),
                    ..Default::default()
                },
            }
        )
        .await
        .is_err()
    );
    assert_eq!(
        service
            .history(f.scope, owner, public.id, 0, 10)
            .await
            .unwrap()
            .1
            .len(),
        1
    );
}

fn upload<'a>(operation_id: &'a str, bytes: &[u8], sha256: &'a str) -> Upload<'a> {
    Upload {
        operation_id,
        size_bytes: i64::try_from(bytes.len()).unwrap(),
        sha256,
        content_type: "image/png",
    }
}

async fn stage(
    files: &SpaceFiles,
    scope: WorkspaceScope,
    account: Uuid,
    intent: Uuid,
    bytes: &'static [u8],
) {
    files
        .stage_local_upload(
            FileCaller::Human(human(account)),
            scope,
            intent,
            futures_util::stream::iter([Ok(bytes)]),
        )
        .await
        .unwrap();
}

const APPEND: MessageTarget = MessageTarget::Append {
    expected_thread_epoch: 1,
};

impl Fixture {
    async fn reserve_message(
        &self,
        account: Uuid,
        channel_id: Uuid,
        target: MessageTarget,
        key: &str,
        bytes: &'static [u8],
    ) -> Uuid {
        use sha2::{Digest as _, Sha256};
        let files = self.files.as_ref().unwrap();
        let sha = hex::encode(Sha256::digest(bytes));
        let intent = self
            .channels()
            .create_message_upload_intent(
                files,
                self.scope,
                Caller::Human(human(account)),
                MessageUpload {
                    channel_id,
                    target,
                    idempotency_key: key,
                    upload: upload(key, bytes, &sha),
                },
            )
            .await
            .unwrap();
        stage(files, self.scope, account, intent.intent_id, bytes).await;
        intent.intent_id
    }

    async fn post_file(
        &self,
        account: Uuid,
        channel: Uuid,
        key: &str,
        bytes: &'static [u8],
    ) -> (Uuid, Uuid) {
        let intent = self
            .reserve_message(account, channel, APPEND, key, bytes)
            .await;
        let caller = Caller::Human(human(account));
        let service = self.channels();
        let message = service
            .write_message(
                self.files.as_ref().unwrap(),
                self.scope,
                caller,
                message_edit(channel, APPEND, key, intent, Content::default()),
            )
            .await
            .unwrap()
            .message_id
            .unwrap();
        let file = service
            .list_message_attachments(self.scope, caller, channel, message)
            .await
            .unwrap()
            .remove(0);
        assert!(file.available);
        (message, file.id)
    }

    async fn comment_file(
        &self,
        account: Uuid,
        card: &Card,
        key: &str,
        bytes: &'static [u8],
    ) -> Uuid {
        use sha2::{Digest as _, Sha256};
        let kanban = Kanban::new(&self.auth);
        let files = self.files.as_ref().unwrap();
        let caller = kanban::Caller::Human(human(account));
        let target = CommentTarget::Create {
            card: revision(card.id, card.revision),
        };
        let sha = hex::encode(Sha256::digest(bytes));
        let intent = kanban
            .create_comment_upload_intent(
                files,
                self.scope,
                caller,
                CommentUpload {
                    target,
                    idempotency_key: key,
                    upload: upload(key, bytes, &sha),
                },
            )
            .await
            .unwrap();
        stage(files, self.scope, account, intent.intent_id, bytes).await;
        let origin = url::Url::parse("https://owl.example").unwrap();
        let comment = kanban
            .write_comment(
                Some(files),
                self.scope,
                caller,
                CommentEdit {
                    target,
                    idempotency_key: key,
                    content: CommentContent::default(),
                    link_scope: CardLinkScope {
                        origin: &origin,
                        base_path: "",
                        organization: None,
                        workspace: "default",
                    },
                    attachments: vec![AttachmentUpload {
                        intent_id: intent.intent_id,
                        filename: "comment.png".into(),
                    }],
                },
            )
            .await
            .unwrap();
        kanban
            .list_comment_attachments(self.scope, caller, card.id, comment.id)
            .await
            .unwrap()
            .remove(0)
            .id
    }

    async fn file_state(&self, file: Uuid) -> (String, bool, bool) {
        sqlx::query_as(
            "SELECT a.storage_key, a.deleted_at IS NOT NULL,
            EXISTS (SELECT 1 FROM blob_gc_jobs g WHERE g.storage_key = a.storage_key)
            FROM attachments a WHERE a.id = $1",
        )
        .bind(file)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    async fn chat_bytes(&self) -> i64 {
        sqlx::query_scalar("SELECT chat_files_bytes FROM workspace_usage WHERE workspace_id=$1")
            .bind(self.scope.workspace_id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

fn message_edit(
    channel_id: Uuid,
    target: MessageTarget,
    key: &str,
    intent_id: Uuid,
    content: Content,
) -> MessageEdit<'_> {
    MessageEdit {
        channel_id,
        target,
        idempotency_key: key,
        content,
        attachments: vec![AttachmentUpload {
            intent_id,
            filename: "message.png".into(),
        }],
    }
}

struct RejectPublish;

impl ChannelObserver for RejectPublish {
    fn before_commit<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        delta: ChannelDelta<'a>,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<owlspace_server::dispatch::ObserverEffects, ChannelError>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            let id = delta.message.unwrap().id;
            let (attachments, links): (i64, i64) = sqlx::query_as(
                "SELECT
                (SELECT count(*) FROM attachments WHERE message_id=$1),
                (SELECT count(*) FROM channel_message_card_links WHERE message_id=$1)",
            )
            .bind(id)
            .fetch_one(&mut **tx)
            .await?;
            assert_eq!((attachments, links), (1, 1));
            Err(ChannelError::Invalid("observer rejected publication"))
        })
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn chat_message_publication_and_usage_preserve_current_discussion_privacy() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let f = server_fixture(
        url,
        pool,
        None,
        Some(PayloadStorage::Local(root.path().into())),
        FileLimits::default(),
        "/",
    )
    .await;
    let files = f.files.as_ref().unwrap();
    let (member, browser) = f.person("files-participant@example.test", "member").await;
    let (admin, admin_browser) = f.person("files-admin@example.test", "admin").await;
    let (outsider, outside_browser) = f.person("files-outsider@example.test", "member").await;
    let owner = Caller::Human(human(f.owner));
    let user = Caller::Human(human(member));
    let third_party = Caller::Human(human(admin));
    let (machine, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let service = f.channels();
    let dm = service
        .open_dm(f.scope, user, agent.agent_id)
        .await
        .unwrap()
        .channel_id;
    let (dm_message, dm_file) = f.post_file(member, dm, "DM", b"secret").await;
    let (_, other_agent) = f.agent(vec![AgentPermission::Read]).await;
    assert_eq!(
        f.agent_usage(&agent.credential).await["chat_files"]["used"],
        6
    );
    assert_eq!(
        f.agent_usage(&other_agent.credential).await["chat_files"]["used"],
        0
    );
    assert_eq!(f.get(&browser, "/usage").await["chat_files"]["used"], 6);
    assert_eq!(
        f.get(&admin_browser, "/usage").await["chat_files"]["used"],
        0
    );
    assert_eq!(f.org_usage(&admin_browser).await["chat_files"]["used"], 0);
    assert!(
        service
            .list_message_attachments(f.scope, third_party, dm, dm_message)
            .await
            .is_err()
    );
    let source = |attachment_id| ChatSource {
        scope: f.scope,
        attachment_id,
    };
    let download = || ChatDownload {
        ttl: std::time::Duration::from_secs(60),
        content_disposition: "attachment",
        preview_app_origin: None,
    };
    assert!(
        service
            .download_message_attachment(files, third_party, source(dm_file), download())
            .await
            .is_err()
    );

    let board = f.board().await;
    let card = f
        .card(f.owner, board, "Chat file backlink", (None, None))
        .await
        .unwrap();
    f.comment_file(f.owner, &card, "comment", b"comm").await;
    let private = f
        .create(f.owner, Kind::Private, "Private attachments")
        .await
        .id;
    f.post_file(f.owner, private, "private", b"priv!").await;
    let public = f
        .create(f.owner, Kind::Public, "Public attachments")
        .await
        .id;
    let notices_before = f.notice_count().await;
    let failed = f
        .reserve_message(f.owner, public, APPEND, "atomic-failure", b"fail")
        .await;
    let mention = || Content {
        body: format!("#{}", card.card_number),
        mentioned_account_ids: vec![member],
        ..Default::default()
    };
    assert!(
        f.channels()
            .with_observer(&RejectPublish)
            .write_message(
                files,
                f.scope,
                owner,
                message_edit(public, APPEND, "atomic-failure", failed, mention())
            )
            .await
            .is_err()
    );
    assert!(
        service
            .history(f.scope, owner, public, 0, 10)
            .await
            .unwrap()
            .1
            .is_empty()
    );
    assert_eq!(f.chat_bytes().await, 15);
    assert_eq!(f.notice_count().await, notices_before);
    assert_eq!(
        f.get(&admin_browser, "/usage").await["chat_files"]["reserved"],
        0
    );
    let intent = f
        .reserve_message(f.owner, public, APPEND, "publish", b"pub!")
        .await;
    let append = || message_edit(public, APPEND, "publish", intent, mention());
    let committed = service
        .write_message(files, f.scope, owner, append())
        .await
        .unwrap();
    let message = committed.message_id.unwrap();
    let retry = service
        .write_message(files, f.scope, owner, append())
        .await
        .unwrap();
    assert_eq!((retry.message_id, retry.revision), (Some(message), 1));
    assert_eq!(f.notice_count().await, notices_before + 1);
    assert_eq!(retry.message.unwrap().linked_cards[0].card_id, card.id);
    let first = service
        .list_message_attachments(f.scope, owner, public, message)
        .await
        .unwrap()
        .remove(0)
        .id;
    let edit = MessageTarget::Edit {
        message_id: message,
        expected_revision: 1,
    };
    let added = f
        .reserve_message(f.owner, public, edit, "edit", b"ed")
        .await;
    let request = || message_edit(public, edit, "edit", added, mention());
    assert_eq!(
        service
            .write_message(files, f.scope, owner, request())
            .await
            .unwrap()
            .revision,
        2
    );
    assert_eq!(
        service
            .write_message(files, f.scope, owner, request())
            .await
            .unwrap()
            .revision,
        2
    );
    assert_eq!(f.notice_count().await, notices_before + 1);
    let rows = service
        .list_message_attachments(f.scope, owner, public, message)
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    let second = rows.iter().find(|row| row.id != first).unwrap().id;
    let pending = f
        .reserve_message(member, public, APPEND, "pending", b"own")
        .await;
    let usage = f.get(&browser, "/usage").await;
    assert_eq!(
        (
            usage["chat_files"]["used"].as_i64(),
            usage["chat_files"]["reserved"].as_i64()
        ),
        (Some(16), Some(3))
    );
    let usage = f.get(&outside_browser, "/usage").await;
    assert_eq!(
        (
            usage["chat_files"]["used"].as_i64(),
            usage["chat_files"]["reserved"].as_i64()
        ),
        (Some(10), Some(0))
    );
    for usage in [
        f.get(&admin_browser, "/usage").await,
        f.org_usage(&admin_browser).await,
    ] {
        assert_eq!(
            (
                usage["chat_files"]["used"].as_i64(),
                usage["chat_files"]["reserved"].as_i64()
            ),
            (Some(15), Some(0))
        );
    }
    service
        .cancel_message_upload_intent(files, f.scope, user, public, pending)
        .await
        .unwrap();

    let promoted = service
        .promote_message_attachment(
            files,
            owner,
            source(first),
            f.scope,
            Promotion {
                uri: &format!("space://{}/chat/export.png", f.scope.workspace_id),
                expected_revision: 0,
                operation_id: "promote",
            },
        )
        .await
        .unwrap();
    assert_eq!(promoted.size_bytes, 4);
    assert!(root.path().join(&promoted.storage_key).exists());
    sqlx::query("DELETE FROM group_machines WHERE workspace_id=$1 AND machine_id=$2")
        .bind(f.scope.workspace_id)
        .bind(machine)
        .execute(&f.pool)
        .await
        .unwrap();
    assert!(
        f.mutate(user, dm, send("cannot exchange", 1))
            .await
            .is_err()
    );
    service
        .download_message_attachment(files, user, source(dm_file), download())
        .await
        .unwrap();
    assert!(
        f.mutate(
            Caller::Human(human(outsider)),
            public,
            Command::DeleteAttachment {
                message_id: message,
                attachment_id: first,
                expected_revision: 2
            }
        )
        .await
        .is_err()
    );
    let remove = |expected_revision| Command::DeleteAttachment {
        message_id: message,
        attachment_id: first,
        expected_revision,
    };
    assert!(matches!(
        f.mutate(third_party, public, remove(1)).await,
        Err(ChannelError::Revision { current: 2 })
    ));
    sqlx::query("UPDATE organizations SET name='Suspended' WHERE id=$1")
        .bind(f.scope.organization_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert!(f.mutate(owner, public, send("suspended", 1)).await.is_err());
    assert_eq!(
        f.mutate(third_party, public, remove(2))
            .await
            .unwrap()
            .revision,
        3
    );
    assert!(f.mutate(third_party, public, remove(3)).await.is_err());
    assert_eq!(f.chat_bytes().await, 17);
    let unavailable = service
        .list_message_attachments(f.scope, owner, public, message)
        .await
        .unwrap();
    assert!(
        !unavailable
            .iter()
            .find(|row| row.id == first)
            .unwrap()
            .available
    );
    assert!(
        service
            .download_message_attachment(files, owner, source(first), download())
            .await
            .is_err()
    );
    let delete = || Command::Delete {
        message_id: message,
        expected_revision: 3,
    };
    f.mutate(owner, public, delete()).await.unwrap();
    assert!(f.mutate(owner, public, delete()).await.is_err());
    assert_eq!(f.chat_bytes().await, 15);
    sqlx::query(
        "UPDATE attachments SET created_at = clock_timestamp() - interval '31 days' WHERE id=$1",
    )
    .bind(dm_file)
    .execute(&f.pool)
    .await
    .unwrap();
    let expired = service
        .list_message_attachments(f.scope, user, dm, dm_message)
        .await
        .unwrap();
    assert!(!expired[0].available);
    let app_origin = url::Url::parse("https://owl.example").unwrap();
    assert!(matches!(
        service
            .download_message_attachment(
                files,
                user,
                source(dm_file),
                ChatDownload {
                    preview_app_origin: Some(&app_origin),
                    ..download()
                }
            )
            .await,
        Err(ChannelError::File(FileError::NotFound))
    ));
    assert_eq!(f.get(&browser, "/usage").await["chat_files"]["used"], 4);
    let mut deleted_keys = Vec::new();
    for id in [first, second] {
        let (key, deleted, queued) = f.file_state(id).await;
        assert!(deleted && queued);
        deleted_keys.push(key);
    }
    files.run_file_jobs(64).await.unwrap();
    assert!(
        deleted_keys
            .iter()
            .all(|key| !root.path().join(key).exists())
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn mixed_chat_fifo_and_workspace_retirement_collect_both_owner_types() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let mut f = server_fixture(
        url,
        pool,
        None,
        Some(PayloadStorage::Local(root.path().into())),
        FileLimits {
            chat_files_pool_bytes: 8,
            max_chat_file_size_bytes: 7,
            ..FileLimits::default()
        },
        "/",
    )
    .await;
    let mut tx = f.auth.begin().await.unwrap();
    f.scope = f
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            human(f.owner),
            f.scope.organization_id,
            "Disposable discussions",
            DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let files = f.files.as_ref().unwrap();
    let board = f.board().await;
    let card = f
        .card(f.owner, board, "Mixed FIFO", (None, None))
        .await
        .unwrap();
    let channel = f
        .create(f.owner, Kind::Private, "Mixed owner capacity")
        .await
        .id;
    let (reader, _) = f.person("fifo-member@example.test", "member").await;
    let public = f
        .create(f.owner, Kind::Public, "Publication after private uploads")
        .await
        .id;
    let held = f
        .reserve_message(f.owner, channel, APPEND, "hold-private", b"12345")
        .await;
    let sha = "0000000000000000000000000000000000000000000000000000000000000000";
    let denied = f
        .channels()
        .create_message_upload_intent(
            files,
            f.scope,
            Caller::Human(human(reader)),
            MessageUpload {
                channel_id: public,
                target: APPEND,
                idempotency_key: "over-reserved",
                upload: upload("over-reserved", b"1234", sha),
            },
        )
        .await;
    assert!(matches!(
        denied,
        Err(ChannelError::File(FileError::Quota {
            limit: "chat_files_reserved_bytes",
            current: None,
            ..
        }))
    ));
    f.channels()
        .cancel_message_upload_intent(files, f.scope, Caller::Human(human(f.owner)), channel, held)
        .await
        .unwrap();
    let oldest_comment = f
        .comment_file(f.owner, &card, "oldest-comment", b"oldc")
        .await;
    let (message, oldest_message) = f
        .post_file(f.owner, channel, "oldest-message", b"oldm")
        .await;
    let (_, live_message) = f.post_file(reader, public, "later-message", b"newm").await;
    assert!(f.file_state(oldest_comment).await.1);
    assert!(!f.file_state(oldest_message).await.1);
    let live_comment = f
        .comment_file(reader, &card, "later-comment", b"newc")
        .await;
    assert!(f.file_state(oldest_message).await.1);
    assert!(!f.file_state(live_message).await.1 && !f.file_state(live_comment).await.1);
    let service = f.channels();
    let owner = Caller::Human(human(f.owner));
    let metadata = service
        .list_message_attachments(f.scope, owner, channel, message)
        .await
        .unwrap();
    assert_eq!(metadata.len(), 1);
    assert!(!metadata[0].available);
    assert_eq!(f.chat_bytes().await, 8);
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_lifecycle(
            &mut tx,
            human(f.owner),
            f.scope,
            owlspace_server::authority::WorkspaceLifecycle::Delete,
        )
        .await
        .unwrap()
        .commit(tx, f.auth.authority())
        .await
        .unwrap();
    assert_eq!(f.chat_bytes().await, 0);
    for id in [live_message, live_comment] {
        let (key, deleted, queued) = f.file_state(id).await;
        assert!(!deleted && !queued);
        assert!(root.path().join(&key).exists());
    }
    files.run_file_jobs(64).await.unwrap();
    for id in [oldest_comment, oldest_message, live_message, live_comment] {
        let (key, deleted, queued) = f.file_state(id).await;
        assert!(deleted && !queued);
        assert!(!root.path().join(&key).exists());
    }

    // Advance the tombstone and any residual local stage deletions to the purge window.
    sqlx::query("UPDATE blob_gc_jobs SET not_before=now() WHERE workspace_id=$1")
        .bind(f.scope.workspace_id)
        .execute(&f.pool)
        .await
        .unwrap();
    files.run_file_jobs(64).await.unwrap();
    sqlx::query("UPDATE workspaces SET deleted_at=now()-interval '25 hours' WHERE id=$1")
        .bind(f.scope.workspace_id)
        .execute(&f.pool)
        .await
        .unwrap();
    f.jobs.run_maintenance(Some(32)).await.unwrap();
    let purged: bool = sqlx::query_scalar(
        "SELECT cleanup_completed_at IS NOT NULL
        AND NOT EXISTS (SELECT FROM cards WHERE workspace_id=w.id)
        AND NOT EXISTS (SELECT FROM channels WHERE workspace_id=w.id)
        AND NOT EXISTS (SELECT FROM attachments WHERE workspace_id=w.id)
        FROM workspaces w WHERE id=$1 AND status='deleted'",
    )
    .bind(f.scope.workspace_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert!(purged);
}

#[tokio::test]
async fn evicted_attachments_still_fill_the_message_and_comment_caps() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let f = server_fixture(
        url,
        pool,
        None,
        Some(PayloadStorage::Local(dir.path().into())),
        FileLimits {
            chat_files_pool_bytes: 8,
            max_chat_file_size_bytes: 7,
            chat_attachment_cap: 1,
            ..FileLimits::default()
        },
        "/",
    )
    .await;
    let files = f.files.as_ref().unwrap();
    let actor = human(f.owner);
    let channel = f.create(f.owner, Kind::Public, "Attachment cap").await.id;
    let board = f.board().await;
    let card = f
        .card(f.owner, board, "Attachment cap", (None, None))
        .await
        .unwrap();
    let (message, message_attachment) = f.post_file(f.owner, channel, "message", b"first").await;
    let comment_attachment = f.comment_file(f.owner, &card, "comment", b"second").await;
    f.post_file(f.owner, channel, "evict-comment", b"third")
        .await;
    assert!(f.file_state(message_attachment).await.1);
    assert!(f.file_state(comment_attachment).await.1);

    let sha = "0000000000000000000000000000000000000000000000000000000000000000";
    let channels = f.channels();
    let result = channels
        .create_message_upload_intent(
            files,
            f.scope,
            Caller::Human(actor),
            MessageUpload {
                channel_id: channel,
                target: MessageTarget::Edit {
                    message_id: message,
                    expected_revision: 1,
                },
                idempotency_key: "another-message-file",
                upload: upload("another-message-file", b"new", sha),
            },
        )
        .await;
    assert!(matches!(
        result,
        Err(ChannelError::File(FileError::Quota {
            limit: "chat_attachment_cap",
            max: 1,
            ..
        }))
    ));

    let comment = sqlx::query_scalar("SELECT comment_id FROM attachments WHERE id = $1")
        .bind(comment_attachment)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let result = Kanban::new(&f.auth)
        .create_comment_upload_intent(
            files,
            f.scope,
            kanban::Caller::Human(actor),
            CommentUpload {
                target: CommentTarget::Edit {
                    card_id: card.id,
                    comment: revision(comment, 1),
                },
                idempotency_key: "another-comment-file",
                upload: upload("another-comment-file", b"new", sha),
            },
        )
        .await;
    assert!(matches!(
        result,
        Err(KanbanError::File(FileError::Quota {
            limit: "chat_attachment_cap",
            max: 1,
            ..
        }))
    ));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn organization_fifo_evicts_hidden_attachments_and_serializes_cross_workspace_uploads() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let left = server_fixture(
        url,
        pool,
        None,
        Some(PayloadStorage::Local(root.path().into())),
        FileLimits {
            chat_files_pool_bytes: 8,
            max_chat_file_size_bytes: 7,
            ..FileLimits::default()
        },
        "/",
    )
    .await;
    let mut tx = left.auth.begin().await.unwrap();
    let second = left
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            human(left.owner),
            left.scope.organization_id,
            "Other workspace",
            DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let right = Fixture {
        app: left.app.clone(),
        pool: left.pool.clone(),
        auth: left.auth.clone(),
        jobs: left.jobs.clone(),
        files: left.files.clone(),
        scope: second,
        owner: left.owner,
    };
    let (reader, browser) = right.person("cross-fifo@example.test", "member").await;
    let private = left
        .create(left.owner, Kind::Private, "Hidden oldest")
        .await
        .id;
    let public = right
        .create(right.owner, Kind::Public, "Pressure destination")
        .await
        .id;

    let files = left.files.as_ref().unwrap();
    let (message, hidden) = left.post_file(left.owner, private, "hidden", b"held").await;
    let held = left
        .reserve_message(left.owner, private, APPEND, "hidden-reservation", b"12345")
        .await;
    let denial = right
        .channels()
        .create_message_upload_intent(
            files,
            right.scope,
            Caller::Human(human(reader)),
            MessageUpload {
                channel_id: public,
                target: APPEND,
                idempotency_key: "over-org-capacity",
                upload: upload(
                    "over-org-capacity",
                    b"1234",
                    "0000000000000000000000000000000000000000000000000000000000000000",
                ),
            },
        )
        .await;
    assert!(matches!(
        denial,
        Err(ChannelError::File(FileError::Quota {
            limit: "chat_files_reserved_bytes",
            current: None,
            ..
        }))
    ));
    assert!(!left.file_state(hidden).await.1);
    left.channels()
        .cancel_message_upload_intent(
            files,
            left.scope,
            Caller::Human(human(left.owner)),
            private,
            held,
        )
        .await
        .unwrap();
    let (_, first) = right
        .post_file(reader, public, "first-visible", b"part")
        .await;
    assert!(!left.file_state(hidden).await.1);
    let (_, second) = right
        .post_file(reader, public, "second-visible", b"part")
        .await;
    let (key, tombstone, queued) = left.file_state(hidden).await;
    assert!(tombstone && queued);
    let gc_workspace: Uuid =
        sqlx::query_scalar("SELECT workspace_id FROM blob_gc_jobs WHERE storage_key = $1")
            .bind(key)
            .fetch_one(&left.pool)
            .await
            .unwrap();
    assert_eq!(gc_workspace, left.scope.workspace_id);
    assert_eq!(left.chat_bytes().await, 0);
    assert_eq!(right.chat_bytes().await, 8);
    assert!(
        left.channels()
            .list_message_attachments(left.scope, Caller::Human(human(reader)), private, message)
            .await
            .is_err()
    );
    assert_eq!(left.get(&browser, "/usage").await["chat_files"]["used"], 0);

    let ((_, a), (_, b)) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(
            left.post_file(left.owner, private, "concurrent-left", b"newa"),
            right.post_file(reader, public, "concurrent-right", b"newb")
        )
    })
    .await
    .expect("concurrent uploads must complete without a lock cycle");
    for id in [first, second] {
        let (_, tombstone, queued) = right.file_state(id).await;
        assert!(tombstone && queued);
    }
    assert!(!left.file_state(a).await.1 && !right.file_state(b).await.1);
    assert_eq!((left.chat_bytes().await, right.chat_bytes().await), (4, 4));
    files.reconcile_usage(left.scope).await.unwrap();
    files.reconcile_usage(right.scope).await.unwrap();
    assert_eq!((left.chat_bytes().await, right.chat_bytes().await), (4, 4));
}

#[tokio::test]
async fn organization_fifo_skips_deleted_workspace_until_chat_gc() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let active = server_fixture(
        url,
        pool,
        None,
        Some(PayloadStorage::Local(root.path().into())),
        FileLimits {
            chat_files_pool_bytes: 8,
            max_chat_file_size_bytes: 7,
            ..FileLimits::default()
        },
        "/",
    )
    .await;
    let mut tx = active.auth.begin().await.unwrap();
    let scope = active
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            human(active.owner),
            active.scope.organization_id,
            "Disposable workspace",
            DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let deleted = Fixture {
        app: active.app.clone(),
        pool: active.pool.clone(),
        auth: active.auth.clone(),
        jobs: active.jobs.clone(),
        files: active.files.clone(),
        scope,
        owner: active.owner,
    };
    let private = deleted
        .create(deleted.owner, Kind::Private, "Oldest payload")
        .await
        .id;
    let (_, old) = deleted
        .post_file(deleted.owner, private, "deleted-oldest", b"old!")
        .await;
    let public = active
        .create(active.owner, Kind::Public, "Surviving channel")
        .await
        .id;
    let board = active.board().await;
    let card = active
        .card(active.owner, board, "Surviving Card", (None, None))
        .await
        .unwrap();
    let (_, first) = active
        .post_file(active.owner, public, "first", b"one!")
        .await;
    let mut tx = active.auth.begin().await.unwrap();
    active
        .auth
        .authority()
        .set_workspace_lifecycle(
            &mut tx,
            human(active.owner),
            scope,
            owlspace_server::authority::WorkspaceLifecycle::Delete,
        )
        .await
        .unwrap()
        .commit(tx, active.auth.authority())
        .await
        .unwrap();
    assert_eq!(deleted.chat_bytes().await, 0);
    assert!(!deleted.file_state(old).await.1);

    let (_, second) = active
        .post_file(active.owner, public, "second", b"second")
        .await;
    assert!(active.file_state(first).await.1);
    assert!(!active.file_state(second).await.1);
    let third = active
        .comment_file(active.owner, &card, "third", b"third")
        .await;
    assert!(active.file_state(second).await.1);
    assert!(!active.file_state(third).await.1);
    assert!(!deleted.file_state(old).await.1);
    assert_eq!(active.chat_bytes().await, 5);
}
