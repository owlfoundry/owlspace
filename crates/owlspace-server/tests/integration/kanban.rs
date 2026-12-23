mod attachments_http;
mod http;
mod organization;
mod views_http;

use std::{
    collections::BTreeSet,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock},
};

use axum::{
    Router,
    http::{Method, StatusCode},
};
use owlspace_server::{
    ServerBuilder, ServerConfig,
    auth::{AuthService, ManagedAgentRegistration},
    authority::{AuthorityError, DefaultAccess, HumanCaller, WorkspaceLifecycle, WorkspaceScope},
    config::PayloadStorage,
    events::{self, WorkspaceEventInput},
    files::{
        FileCaller, FileError, FileLimits, SpaceFiles, Upload, VersionRef,
        chat::{ChatDownload, ChatSource},
        store::{DownloadOptions, DownloadTarget, ObjectStore, Preview},
    },
    jobs::JobRunner,
    kanban::{
        AgentMention, ArtifactChange, ArtifactTarget, AssignedAgentAttention, Assignment,
        BoardChange, BoardFields, Caller, Card, CardAction, CardChange, CardFields,
        CardOrganization, Category, ColumnChange, ColumnFields, Command, CommentAttachment,
        CommentContent, CommentEdit, CommentLinks, CommentTarget, CommentUpload, Committed, Follow,
        Kanban, KanbanError, Location, NewCard, Notify, NotifyLimit, Retirement, Revision,
        Selection, WorkflowChanges, WorkflowObserver, links::CardLinkScope,
    },
};
use owlspace_types::fleet::{
    AgentCredentialIssued, AgentPermission, AgentRegistrationRequest, DeliveryPurpose,
};
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use url::Url;
use uuid::Uuid;

use crate::common::{
    self,
    auth::{BROWSER, PASSWORD, call, expect, login, secret},
};

#[derive(Clone)]
pub(super) struct Fixture {
    pub(super) app: Router,
    pub(super) jobs: JobRunner,
    pub(super) pool: PgPool,
    pub(super) auth: AuthService,
    pub(super) scope: WorkspaceScope,
    pub(super) owner: Uuid,
}

pub(super) fn human(account_id: Uuid) -> Caller<'static> {
    Caller::Human(HumanCaller { account_id })
}

pub(super) fn rev(id: Uuid, expected: i64) -> Revision {
    Revision { id, expected }
}

pub(super) async fn fixture(url: String, pool: PgPool) -> Fixture {
    server_fixture(url, pool, None).await.0
}

pub(super) async fn server_fixture(
    url: String,
    pool: PgPool,
    storage: Option<PayloadStorage>,
) -> (Fixture, Option<SpaceFiles>) {
    server_fixture_with_limits(url, pool, storage, FileLimits::default()).await
}

async fn server_fixture_with_limits(
    url: String,
    pool: PgPool,
    storage: Option<PayloadStorage>,
    limits: FileLimits,
) -> (Fixture, Option<SpaceFiles>) {
    server_fixture_with_quota(url, pool, storage, crate::files::TestLimits(limits)).await
}

pub(super) async fn server_fixture_with_quota(
    url: String,
    pool: PgPool,
    storage: Option<PayloadStorage>,
    quota: impl owlspace_server::authority::QuotaPolicy,
) -> (Fixture, Option<SpaceFiles>) {
    let auth = Arc::new(OnceLock::new());
    let capture = auth.clone();
    let built = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(secret(url)),
        storage,
        auth_local_signup_enabled: true,
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        ..ServerConfig::default()
    })
    .with_quota_policy(quota)
    .with_extension_routes(move |extension| {
        let auth = extension.auth;
        assert!(capture.set(auth).is_ok());
        Router::new()
    })
    .build_server()
    .await
    .unwrap();
    let (organization_id, workspace_id, owner) = sqlx::query_as("SELECT o.id,o.default_workspace_id,m.account_id
        FROM organizations o JOIN organization_members m ON m.organization_id=o.id WHERE m.role='owner'")
        .fetch_one(&pool).await.unwrap();
    (
        Fixture {
            app: built.router,
            jobs: built.jobs.unwrap(),
            pool,
            auth: auth.get().unwrap().clone(),
            scope: WorkspaceScope {
                organization_id,
                workspace_id,
            },
            owner,
        },
        built.files,
    )
}

impl Fixture {
    async fn suspend(&self) {
        sqlx::query("UPDATE organizations SET name='Suspended' WHERE id=$1")
            .bind(self.scope.organization_id)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    pub(super) fn kanban(&self) -> Kanban<'_> {
        Kanban::new(&self.auth)
    }

    pub(super) async fn apply(
        &self,
        caller: Caller<'_>,
        cmd: Command,
    ) -> Result<Committed, KanbanError> {
        self.kanban().apply(self.scope, caller, cmd).await
    }

    pub(super) async fn person(
        &self,
        role: &str,
        local_role: Option<&str>,
    ) -> (Uuid, Option<Uuid>) {
        let account = Uuid::new_v4();
        sqlx::query("INSERT INTO accounts (id,display_name) VALUES ($1,'Colleague')")
            .bind(account)
            .execute(&self.pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO organization_members (organization_id,account_id,role) VALUES ($1,$2,$3)",
        )
        .bind(self.scope.organization_id)
        .bind(account)
        .bind(role)
        .execute(&self.pool)
        .await
        .unwrap();
        let Some(role) = local_role else {
            return (account, None);
        };
        let (member, principal) = (Uuid::new_v4(), Uuid::new_v4());
        sqlx::query("INSERT INTO members (organization_id,workspace_id,id,account_id,role) VALUES ($1,$2,$3,$4,$5)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(member).bind(account).bind(role).execute(&self.pool).await.unwrap();
        sqlx::query("INSERT INTO principals (organization_id,workspace_id,id,kind,member_id) VALUES ($1,$2,$3,'member',$4)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(principal).bind(member).execute(&self.pool).await.unwrap();
        (account, Some(principal))
    }

    pub(super) async fn agent(&self, purpose: DeliveryPurpose) -> AgentCredentialIssued {
        let machine = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO machines (organization_id,id,owner_account_id,installation_id,kind,name)
            VALUES ($1,$2,$3,$2,'managed_service','Worker')",
        )
        .bind(self.scope.organization_id)
        .bind(machine)
        .bind(self.owner)
        .execute(&self.pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO workspace_machines (organization_id,workspace_id,machine_id) VALUES ($1,$2,$3)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(machine).execute(&self.pool).await.unwrap();
        let mut tx = self.auth.begin().await.unwrap();
        let (result, effects) = self
            .auth
            .register_managed_agent(
                &mut tx,
                HumanCaller {
                    account_id: self.owner,
                },
                &ManagedAgentRegistration {
                    scope: self.scope,
                    machine_id: machine,
                    agent: AgentRegistrationRequest {
                        agent_id: Uuid::new_v4(),
                        name: "Worker".into(),
                        permissions: vec![AgentPermission::Read, AgentPermission::Write],
                    },
                    delivery_purposes: vec![purpose],
                },
            )
            .await
            .unwrap();
        // The synthetic executor starts with the fixture's snapshot already applied.
        sqlx::query(
            "UPDATE machines SET acked_binding_version = binding_version, binding_retry_at = NULL
            WHERE (organization_id,id) = ($1,$2)",
        )
        .bind(self.scope.organization_id)
        .bind(machine)
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
        effects.publish(&self.auth).await;
        result
    }

    pub(super) async fn board(&self, name: &str) -> Uuid {
        self.apply(
            human(self.owner),
            Command::CreateBoard(BoardFields {
                name: name.into(),
                ..BoardFields::default()
            }),
        )
        .await
        .unwrap()
        .id
    }

    pub(super) async fn location(&self, board: Uuid, category: Category) -> Location {
        let column = sqlx::query_scalar(
            "SELECT id FROM columns WHERE board_id=$1 AND category=$2 AND is_default_for_category",
        )
        .bind(board)
        .bind(category)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        self.column(board, column).await
    }

    pub(super) async fn column(&self, board: Uuid, column: Uuid) -> Location {
        let (board_rev, column_rev) = sqlx::query_as("SELECT b.revision,c.revision FROM boards b JOIN columns c
            ON (c.organization_id,c.workspace_id,c.board_id)=(b.organization_id,b.workspace_id,b.id) WHERE b.id=$1 AND c.id=$2")
            .bind(board).bind(column).fetch_one(&self.pool).await.unwrap();
        Location {
            board: rev(board, board_rev),
            column: rev(column, column_rev),
        }
    }

    pub(super) async fn create(&self, caller: Caller<'_>, board: Uuid, name: &str) -> Card {
        let location = self.location(board, Category::Backlog).await;
        self.apply(
            caller,
            Command::CreateCard(NewCard {
                organization: CardOrganization::default(),
                source_channel_id: None,
                source_message_id: None,
                location,
                position: 0,
                fields: CardFields {
                    title: name.into(),
                    description: String::new(),
                    project_id: None,
                },
            }),
        )
        .await
        .unwrap()
        .card
        .unwrap()
    }

    pub(super) async fn action(
        &self,
        caller: Caller<'_>,
        card: &Card,
        action: CardAction,
    ) -> Result<Committed, KanbanError> {
        self.apply(caller, command(card, action, None)).await
    }

    pub(super) async fn move_to(&self, card: &Card, to: Location) -> Card {
        let from = self.column(card.board_id, card.column_id).await;
        self.action(
            human(self.owner),
            card,
            CardAction::Move {
                from,
                to,
                position: 7,
            },
        )
        .await
        .unwrap()
        .card
        .unwrap()
    }

    pub(super) async fn move_default(&self, card: &Card, destination: Category) -> Card {
        self.move_to(card, self.location(card.board_id, destination).await)
            .await
    }

    pub(super) async fn claim(&self, card: &Card, agent: &AgentCredentialIssued) -> (Card, Uuid) {
        let committed = self
            .action(
                Caller::Agent(&agent.credential),
                card,
                CardAction::Claim { agent_id: None },
            )
            .await
            .unwrap();
        (committed.card.unwrap(), committed.run_fence.unwrap())
    }

    pub(super) async fn state(&self, id: Uuid) -> (Category, i64, i64) {
        sqlx::query_as("SELECT k.category,c.revision,c.eligibility_generation FROM cards c JOIN columns k
            ON (k.organization_id,k.workspace_id,k.board_id,k.id)=(c.organization_id,c.workspace_id,c.board_id,c.column_id) WHERE c.id=$1")
            .bind(id).fetch_one(&self.pool).await.unwrap()
    }

    async fn live_fence(&self, id: Uuid) -> Option<Uuid> {
        sqlx::query_scalar(
            "SELECT run_fence FROM work_claims WHERE card_id=$1 AND closed_at IS NULL",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .unwrap()
    }
}

fn command(card: &Card, action: CardAction, run_fence: Option<Uuid>) -> Command {
    Command::Card(CardChange {
        card: rev(card.id, card.revision),
        run_fence,
        action,
    })
}

fn column_fields(name: &str, position: i64, make_default: bool) -> ColumnFields {
    ColumnFields {
        name: name.into(),
        instructions: "# Handoff".into(),
        position,
        make_default,
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn board_columns_and_card_numbers_are_revision_fenced() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = human(f.owner);
    let a = f.board("First").await;
    let b = f.board("Second").await;
    let categories: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT category,count(*),count(*) FILTER (WHERE is_default_for_category)
        FROM columns WHERE board_id=$1 GROUP BY category ORDER BY category",
    )
    .bind(a)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        categories,
        [
            "active",
            "backlog",
            "blocked",
            "cancelled",
            "done",
            "ready",
            "review"
        ]
        .map(|name| (name.into(), 1, 1))
    );
    f.apply(
        owner,
        Command::Board(BoardChange {
            board: rev(a, 1),
            fields: BoardFields {
                name: "Renamed".into(),
                instructions: "# Instructions".into(),
                attention: AssignedAgentAttention::All,
                loop_guard_warning: Some(0),
                loop_guard_hard_stop: Some(10),
                ..BoardFields::default()
            },
        }),
    )
    .await
    .unwrap();
    let policy: (String, Option<i32>, Option<i32>, i64) = sqlx::query_as(
        "SELECT assigned_agent_attention,loop_guard_warning_override,
        loop_guard_hard_stop_override,revision FROM boards WHERE id=$1",
    )
    .bind(a)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(policy, ("all".into(), Some(0), Some(10), 2));
    let (ordinary, _) = f.person("member", None).await;
    let policy_change = || {
        Command::Board(BoardChange {
            board: rev(a, 2),
            fields: BoardFields {
                name: "Renamed".into(),
                loop_guard_hard_stop: Some(0),
                ..BoardFields::default()
            },
        })
    };
    assert!(matches!(
        f.apply(human(ordinary), policy_change()).await,
        Err(KanbanError::Authority(AuthorityError::Denied))
    ));
    let card = f.create(owner, a, "One").await;
    let second = f.create(owner, b, "Two").await;
    assert_eq!((card.card_number, second.card_number), (1, 2));
    let from = f.location(a, Category::Backlog).await;
    let target = f.location(b, Category::Backlog).await;
    let moved = f.move_to(&card, target).await;
    assert_eq!(
        (moved.board_id, moved.card_number, moved.revision),
        (b, 1, 2)
    );
    assert!(matches!(
        f.action(owner, &card, CardAction::Archive).await,
        Err(KanbanError::Revision { current: 2 })
    ));
    let stale_create = NewCard {
        organization: CardOrganization::default(),
        source_channel_id: None,
        source_message_id: None,
        location: from,
        position: 0,
        fields: CardFields {
            title: "Stale".into(),
            description: String::new(),
            project_id: None,
        },
    };
    assert!(matches!(
        f.apply(owner, Command::CreateCard(stale_create)).await,
        Err(KanbanError::Revision { .. })
    ));
    let old_default = f.location(b, Category::Backlog).await;
    assert!(matches!(
        f.apply(
            owner,
            Command::Column(ColumnChange::Retire {
                location: old_default,
                migration: None
            })
        )
        .await,
        Err(KanbanError::Invalid(_))
    ));
    f.apply(
        owner,
        Command::Column(ColumnChange::Add {
            board: old_default.board,
            category: Category::Backlog,
            fields: column_fields("Triage", -1, false),
        }),
    )
    .await
    .unwrap();
    let triage: Uuid =
        sqlx::query_scalar("SELECT id FROM columns WHERE board_id=$1 AND name='Triage'")
            .bind(b)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert!(matches!(
        f.apply(
            owner,
            Command::Column(ColumnChange::Update {
                location: old_default,
                fields: column_fields("Stale", 0, false)
            })
        )
        .await,
        Err(KanbanError::Revision { .. })
    ));
    let new_location = f.column(b, triage).await;
    f.apply(
        owner,
        Command::Column(ColumnChange::Update {
            location: new_location,
            fields: column_fields("Triage new", -2, false),
        }),
    )
    .await
    .unwrap();
    let from = f.location(b, Category::Backlog).await;
    let to = f.column(b, triage).await;
    let retirement = |first_revision| {
        Command::Column(ColumnChange::Retire {
            location: from,
            migration: Some(Retirement {
                destination: to.column,
                cards: vec![
                    rev(moved.id, first_revision),
                    rev(second.id, second.revision),
                ],
            }),
        })
    };
    assert!(matches!(
        f.apply(owner, retirement(1)).await,
        Err(KanbanError::Revision { current: 2 })
    ));
    f.apply(owner, retirement(2)).await.unwrap();
    assert_eq!(f.location(b, Category::Backlog).await.column.id, triage);
    let cards: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT card_number,revision FROM cards WHERE column_id=$1 ORDER BY card_number",
    )
    .bind(triage)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(cards, vec![(1, 3), (2, 2)]);
    assert_eq!(f.create(owner, b, "Three").await.card_number, 3);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn assignment_uses_scoped_agent_principals_and_human_account_fallback() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = human(f.owner);
    let (admin, _) = f.person("admin", None).await;
    let (writer, _) = f.person("member", None).await;
    let (reader, principal) = f.person("member", Some("viewer")).await;
    let principal = principal.unwrap();
    let first = f.agent(DeliveryPurpose::Work).await;
    let second = f.agent(DeliveryPurpose::Work).await;
    let board = f.board("Assignments").await;
    let card = f.create(human(writer), board, "Card").await;
    let add = Assignment {
        add: vec![first.agent_id, principal],
        ..Assignment::default()
    };
    let c = f
        .action(human(admin), &card, CardAction::Assign(add))
        .await
        .unwrap()
        .card
        .unwrap();
    assert_eq!(
        (
            c.execution_agent_id,
            c.execution_authorizer_account_id,
            c.execution_authorizer_principal_id
        ),
        (Some(first.agent_id), Some(admin), None)
    );
    assert_eq!(c.eligibility_generation, card.eligibility_generation + 1);
    let c = f
        .action(
            owner,
            &c,
            CardAction::Assign(Assignment {
                add: vec![second.agent_id],
                ..Assignment::default()
            }),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    assert_eq!(c.execution_agent_id, Some(first.agent_id));
    assert_eq!(c.eligibility_generation, card.eligibility_generation + 1);
    let c = f.move_default(&c, Category::Ready).await;
    let (c, fence) = f.claim(&c, &first).await;
    assert_eq!(c.execution_authorizer_principal_id, Some(first.agent_id));
    let c2 = f
        .action(
            owner,
            &c,
            CardAction::Assign(Assignment {
                remove: vec![principal],
                ..Assignment::default()
            }),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    assert_eq!(c2.eligibility_generation, c.eligibility_generation);
    assert_eq!(f.live_fence(c.id).await, Some(fence));
    let c3 = f
        .action(
            human(writer),
            &c2,
            CardAction::Assign(Assignment {
                remove: vec![first.agent_id],
                execution: Selection::Select(second.agent_id),
                ..Assignment::default()
            }),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    assert_eq!(
        (
            c3.category,
            c3.execution_agent_id,
            c3.execution_authorizer_account_id,
            c3.eligibility_generation
        ),
        (
            Category::Ready,
            Some(second.agent_id),
            Some(writer),
            c2.eligibility_generation + 1
        )
    );
    assert_eq!(f.live_fence(c.id).await, None);
    let followers: Vec<Uuid> = sqlx::query_scalar(
        "SELECT account_id FROM card_subscriptions WHERE card_id=$1 AND state='following'",
    )
    .bind(c.id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        followers.into_iter().collect::<BTreeSet<_>>(),
        BTreeSet::from([reader, writer])
    );
}

#[tokio::test]
async fn concurrent_work_claims_require_work_purpose_and_fence_every_exit() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let a = f.agent(DeliveryPurpose::Work).await;
    let b = f.agent(DeliveryPurpose::Work).await;
    let attention = f.agent(DeliveryPurpose::Attention).await;
    let board = f.board("Work").await;
    let card = f.create(human(f.owner), board, "Run").await;
    let card = f.move_default(&card, Category::Ready).await;
    let claim = || CardAction::Claim { agent_id: None };
    let try_claim = |agent| f.action(Caller::Agent(agent), &card, claim());
    assert!(matches!(
        try_claim(&attention.credential).await,
        Err(KanbanError::Invalid(_))
    ));
    let (a_result, b_result) = tokio::join!(try_claim(&a.credential), try_claim(&b.credential));
    let (first, winning) = match (a_result, b_result) {
        (Ok(first), Err(KanbanError::Revision { .. })) => (first, &a),
        (Err(KanbanError::Revision { .. }), Ok(first)) => (first, &b),
        result => panic!("exactly one live claim must win: {result:?}"),
    };
    let active = first.card.unwrap();
    let fence = first.run_fence.unwrap();
    assert_eq!(f.live_fence(card.id).await, Some(fence));
    let review = f.move_default(&active, Category::Review).await;
    assert_eq!(f.live_fence(card.id).await, None);
    let (reclaimed, new_fence) = f.claim(&review, winning).await;
    let mutate = || {
        CardAction::Update(
            CardFields {
                title: "Run progress".into(),
                description: String::new(),
                project_id: None,
            }
            .into(),
        )
    };
    assert!(matches!(
        f.apply(
            Caller::Agent(&winning.credential),
            command(&reclaimed, mutate(), Some(fence))
        )
        .await,
        Err(KanbanError::RunFence)
    ));
    let settled = f
        .apply(
            Caller::Agent(&winning.credential),
            command(&reclaimed, mutate(), Some(new_fence)),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    let done = f.move_default(&settled, Category::Done).await;
    assert_eq!(f.live_fence(done.id).await, None);
    assert_ne!(new_fence, fence);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn cross_board_dag_rotates_only_eligible_ready_and_preserves_active_review() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = human(f.owner);
    let agent = f.agent(DeliveryPurpose::Work).await;
    let upstream = f.board("Upstream").await;
    let downstream_board = f.board("Downstream").await;
    let prerequisite = f.create(owner, upstream, "Prerequisite").await;
    let alternate = f.create(owner, upstream, "Alternative").await;
    let mut downstream = Vec::new();
    for label in ["Ready", "Active", "Review", "Terminal"] {
        let dependent = f.create(owner, downstream_board, label).await;
        let dependent = f
            .action(owner, &dependent, CardAction::AddPrerequisite(alternate.id))
            .await
            .unwrap()
            .card
            .unwrap();
        let dependent = f
            .action(
                owner,
                &dependent,
                CardAction::AddPrerequisite(prerequisite.id),
            )
            .await
            .unwrap()
            .card
            .unwrap();
        downstream.push(f.move_default(&dependent, Category::Ready).await);
    }
    let [mut ready, active, review, terminal] = downstream.try_into().unwrap();
    assert!(matches!(
        f.action(owner, &prerequisite, CardAction::AddPrerequisite(ready.id))
            .await,
        Err(KanbanError::Invalid("prerequisite cycle"))
    ));
    assert!(matches!(
        f.action(
            Caller::Agent(&agent.credential),
            &ready,
            CardAction::Claim { agent_id: None }
        )
        .await,
        Err(KanbanError::Invalid(_))
    ));
    let alternate = f.move_default(&alternate, Category::Cancelled).await;
    assert_eq!(f.state(ready.id).await.2, ready.eligibility_generation);
    let mut held = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM cards WHERE id=$1 FOR UPDATE")
        .bind(ready.id)
        .execute(&mut *held)
        .await
        .unwrap();
    let prerequisite = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        f.move_default(&prerequisite, Category::Ready),
    )
    .await
    .expect("nonterminal movement must not lock downstream cards");
    held.rollback().await.unwrap();
    let (prerequisite, _) = f.claim(&prerequisite, &agent).await;
    let prerequisite = f.move_default(&prerequisite, Category::Done).await;
    let refresh = |mut dependent: Card, (_, revision, generation): (Category, i64, i64)| {
        dependent.revision = revision;
        dependent.eligibility_generation = generation;
        dependent
    };
    let before = ready.eligibility_generation;
    ready = refresh(ready.clone(), f.state(ready.id).await);
    assert_eq!(ready.eligibility_generation, before + 1);
    let (active, fence) = f
        .claim(&refresh(active.clone(), f.state(active.id).await), &agent)
        .await;
    let (review, _) = f
        .claim(&refresh(review.clone(), f.state(review.id).await), &agent)
        .await;
    let review = f.move_default(&review, Category::Review).await;
    let terminal = f
        .move_default(
            &refresh(terminal.clone(), f.state(terminal.id).await),
            Category::Cancelled,
        )
        .await;
    assert!(matches!(
        f.action(owner, &prerequisite, CardAction::Archive).await,
        Err(KanbanError::Invalid(_))
    ));
    sqlx::query(
        "UPDATE card_subscriptions SET state='unfollowed' WHERE card_id=$1 AND account_id=$2",
    )
    .bind(review.id)
    .bind(f.owner)
    .execute(&f.pool)
    .await
    .unwrap();
    let reopened = f
        .action(owner, &prerequisite, CardAction::Reopen)
        .await
        .unwrap();
    assert_eq!(reopened.card.unwrap().category, Category::Backlog);
    assert_eq!(
        f.state(ready.id).await,
        (
            Category::Ready,
            ready.revision + 1,
            ready.eligibility_generation + 1
        )
    );
    assert_eq!(
        f.state(active.id).await,
        (
            Category::Active,
            active.revision,
            active.eligibility_generation
        )
    );
    assert_eq!(
        f.state(review.id).await,
        (
            Category::Review,
            review.revision,
            review.eligibility_generation
        )
    );
    assert_eq!(f.live_fence(active.id).await, Some(fence));
    assert_eq!(
        f.state(terminal.id).await,
        (
            Category::Cancelled,
            terminal.revision,
            terminal.eligibility_generation
        )
    );
    let logged: i64 = sqlx::query_scalar("SELECT count(*) FROM card_activity a JOIN workspace_events e ON e.event_id=a.event_id
        WHERE a.id=$1 AND a.operation='prerequisite_reopened' AND e.event_type='card.prerequisite_reopened' AND e.causation_id=$1")
        .bind(reopened.source_id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(logged, 2);
    let notices: Vec<Uuid> = sqlx::query_scalar(
        "SELECT n.anchor_id FROM notifications n JOIN workspace_events e ON e.event_id=n.source_id WHERE e.causation_id=$1 AND n.reason='prerequisite_reopened'",
    )
    .bind(reopened.source_id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(notices, vec![active.id]);
    let ready = refresh(ready.clone(), f.state(ready.id).await);
    let ready = f
        .action(
            owner,
            &ready,
            CardAction::RemovePrerequisite(owlspace_server::kanban::links::CardReference::Id(
                prerequisite.id,
            )),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    let (_, live) = f.claim(&ready, &agent).await;
    assert_eq!(f.live_fence(ready.id).await, Some(live));
    // A terminal dependent does not prevent archiving its prerequisite. Reopening it
    // later still cannot claim while the archived prerequisite remains in its DAG.
    let archived = f.create(owner, upstream, "Historical upstream").await;
    let archived = f.move_default(&archived, Category::Cancelled).await;
    let old = f
        .create(owner, downstream_board, "Historical downstream")
        .await;
    let old = f
        .action(owner, &old, CardAction::AddPrerequisite(archived.id))
        .await
        .unwrap()
        .card
        .unwrap();
    let old = f.move_default(&old, Category::Cancelled).await;
    f.action(owner, &archived, CardAction::Archive)
        .await
        .unwrap();
    let reopened_old = f
        .action(owner, &old, CardAction::Reopen)
        .await
        .unwrap()
        .card
        .unwrap();
    let reopened_old = f.move_default(&reopened_old, Category::Ready).await;
    assert!(matches!(
        f.action(
            Caller::Agent(&agent.credential),
            &reopened_old,
            CardAction::Claim { agent_id: None }
        )
        .await,
        Err(KanbanError::Invalid("prerequisites are not satisfied"))
    ));
    assert_eq!(alternate.category, Category::Cancelled);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn blocking_gate_colleagues_and_read_only_assignees_get_distinct_authority() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = human(f.owner);
    let (admin, _) = f.person("admin", None).await;
    let (viewer, principal) = f.person("member", Some("viewer")).await;
    let principal = principal.unwrap();
    let agent = f.agent(DeliveryPurpose::Work).await;
    let board = f.board("Gates").await;
    let c = f.create(owner, board, "Gate one").await;
    let c = f
        .action(
            owner,
            &c,
            CardAction::Assign(Assignment {
                add: vec![principal],
                ..Assignment::default()
            }),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    sqlx::query(
        "UPDATE card_subscriptions SET state='unfollowed' WHERE card_id=$1 AND account_id=$2",
    )
    .bind(c.id)
    .bind(viewer)
    .execute(&f.pool)
    .await
    .unwrap();
    let c = f.move_default(&c, Category::Ready).await;
    let unassigned: i64 = sqlx::query_scalar("SELECT count(*) FROM workspace_events WHERE resource_id=$1 AND event_type='card.ready_unassigned'")
        .bind(c.id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(unassigned, 0, "a viewer assignee still counts as assigned");
    let missing_agent = CardAction::Claim {
        agent_id: Some(Uuid::new_v4()),
    };
    assert!(matches!(
        f.action(human(viewer), &c, missing_agent).await,
        Err(KanbanError::Authority(AuthorityError::Denied))
    ));
    let (c, fence) = f.claim(&c, &agent).await;
    let open = || CardAction::OpenGate {
        reason: "Needs a human decision".into(),
    };
    assert!(matches!(
        f.action(human(viewer), &c, open()).await,
        Err(KanbanError::Authority(AuthorityError::Denied))
    ));
    let gate = f
        .action(Caller::Agent(&agent.credential), &c, open())
        .await
        .unwrap();
    let id = gate.gate_id.unwrap();
    let c = gate.card.unwrap();
    assert_eq!(
        (c.category, f.live_fence(c.id).await),
        (Category::Blocked, None)
    );
    assert_eq!(
        gate.hint_recipients,
        BTreeSet::from([f.owner, admin, viewer])
    );
    let second = f.create(owner, board, "Gate two").await;
    let second = f.move_default(&second, Category::Ready).await;
    let gate2 = f.action(owner, &second, open()).await.unwrap();
    let second = gate2.card.unwrap();
    let resolve = |expected_gate| CardAction::ResolveGate {
        expected_gate: Some(expected_gate),
        destination: Category::Ready,
        note: Some("Approved".into()),
    };
    assert!(matches!(
        f.action(human(viewer), &c, resolve(id)).await,
        Err(KanbanError::Authority(AuthorityError::Denied))
    ));
    assert!(matches!(
        f.action(owner, &c, resolve(gate2.gate_id.unwrap())).await,
        Err(KanbanError::GateFence)
    ));
    let edited = f
        .action(
            human(admin),
            &c,
            CardAction::Update(
                CardFields {
                    title: "Waiting for decision".into(),
                    description: "Colleagues can still edit".into(),
                    project_id: None,
                }
                .into(),
            ),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    assert!(matches!(
        f.apply(
            Caller::Agent(&agent.credential),
            command(&edited, resolve(id), Some(fence))
        )
        .await,
        Err(KanbanError::RunFence)
    ));
    let resolved = f.action(human(admin), &edited, resolve(id)).await.unwrap();
    assert_eq!(
        resolved.hint_recipients,
        BTreeSet::from([f.owner, admin, viewer])
    );
    assert_eq!(resolved.card.unwrap().category, Category::Ready);
    let resolution: (Uuid,Uuid,String,String) = sqlx::query_as("SELECT g.opener_principal_id,g.resolver_account_id,
        a.principal_kind,a.summary->>'resolution_note' FROM blocking_gates g JOIN card_activity a ON a.card_id=g.card_id WHERE g.id=$1 AND a.id=$2")
        .bind(id).bind(resolved.source_id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(
        resolution,
        (agent.agent_id, admin, "member".into(), "Approved".into())
    );
    let resolutions: Vec<(Uuid, bool, bool)> = sqlx::query_as(
        "SELECT gate_id,resolved_at IS NOT NULL,read_at IS NULL
        FROM notifications WHERE gate_id IS NOT NULL",
    )
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert!(
        resolutions
            .iter()
            .all(|(notice_gate, closed, unread)| *closed == (*notice_gate == id) && *unread)
    );
    let s = f.move_default(&second, Category::Backlog).await;
    let s = f.move_default(&s, Category::Ready).await;
    let third_gate = f.action(owner, &s, open()).await.unwrap();
    let agent_done = f
        .action(
            Caller::Agent(&agent.credential),
            &third_gate.card.unwrap(),
            resolve(third_gate.gate_id.unwrap()),
        )
        .await
        .unwrap();
    assert_eq!(agent_done.card.unwrap().category, Category::Ready);
    let remaining: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notifications WHERE gate_id IS NOT NULL AND resolved_at IS NULL",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(remaining, 0);
}

struct RejectingObserver;

impl WorkflowObserver for RejectingObserver {
    fn before_commit<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        changes: WorkflowChanges<'a>,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<owlspace_server::dispatch::ObserverEffects, KanbanError>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            let [transition] = changes.eligible else {
                panic!("one eligibility transition expected");
            };
            let advanced: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM cards c JOIN card_activity a ON a.card_id=c.id
                WHERE c.id=$1 AND c.eligibility_generation=$2 AND a.id=$3)",
            )
            .bind(transition.card_id)
            .bind(transition.generation)
            .bind(changes.source_id)
            .fetch_one(&mut **tx)
            .await?;
            assert!(advanced);
            assert!(
                changes
                    .events
                    .iter()
                    .any(|event| event.event_id == transition.event_id
                        && event.event_type == "card.ready_unassigned")
            );
            Err(KanbanError::Invalid("observer declined"))
        })
    }
}

#[tokio::test]
async fn eligibility_hook_shares_the_organization_fenced_write_transaction() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = human(f.owner);
    let board = f.board("Transaction").await;
    let card = f.create(owner, board, "Atomicity").await;
    let mut org = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR UPDATE")
        .bind(f.scope.organization_id)
        .fetch_one(&mut *org)
        .await
        .unwrap();
    let from = f.location(board, Category::Backlog).await;
    let to = f.location(board, Category::Ready).await;
    let op = || {
        command(
            &card,
            CardAction::Move {
                from,
                to,
                position: 0,
            },
            None,
        )
    };
    let service = f.kanban().with_observer(&RejectingObserver);
    let (error, ()) = tokio::join!(service.apply(f.scope, owner, op()), async {
        crate::feeds::wait_for_lock(&f.pool, "SELECT id FROM organizations WHERE id = $1").await;
        org.rollback().await.unwrap();
    });
    assert!(matches!(
        error,
        Err(KanbanError::Invalid("observer declined"))
    ));
    assert_eq!(
        f.state(card.id).await,
        (
            Category::Backlog,
            card.revision,
            card.eligibility_generation
        )
    );
    assert_eq!(f.location(board, Category::Ready).await.column, to.column);
    let moves: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM workspace_events WHERE resource_id=$1 AND event_type='card.moved'",
    )
    .bind(card.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(moves, 0);
    f.apply(owner, op()).await.unwrap();
}

#[tokio::test]
async fn replay_resolves_board_card_and_comment_in_the_current_workspace() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let (browser, _) = login(&f.app, "owner@example.test", PASSWORD).await;
    let uri = format!(
        "{BROWSER}/organizations/{}/workspaces/{}/events",
        f.scope.organization_id, f.scope.workspace_id
    );
    let snapshot = expect(
        call(&f.app, Method::GET, &uri, Value::Null, Some(&browser)).await,
        StatusCode::OK,
    )
    .await;
    let board = f.board("Replay board").await;
    let card = f.create(human(f.owner), board, "Replay card").await;
    let comment = Uuid::new_v4();
    let mut tx = f.pool.begin().await.unwrap();
    let replay_ttl = f
        .auth
        .authority()
        .workspace_replay_ttl(&mut tx, f.scope)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO card_comments (organization_id,workspace_id,card_id,id,author_account_id,body)
        VALUES ($1,$2,$3,$4,$5,'Historical comment')",
    )
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .bind(card.id)
    .bind(comment)
    .bind(f.owner)
    .execute(&mut *tx)
    .await
    .unwrap();
    for resource_id in [comment, Uuid::new_v4()] {
        events::append(
            &mut tx,
            f.scope,
            WorkspaceEventInput {
                event_id: Uuid::new_v4(),
                event_type: "card.commented".into(),
                resource_kind: "comment".into(),
                resource_id,
                resource_revision: Some(1),
                actor_kind: "member".into(),
                actor_id: Some(f.owner),
                audit_event_id: None,
                correlation_id: None,
                causation_id: None,
                payload: Value::Null,
                occurred_at: time::OffsetDateTime::now_utc(),
            },
            replay_ttl,
        )
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    let cursor = snapshot["snapshot_cursor"].as_str().unwrap();
    let replay = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{uri}?cursor={cursor}"),
            Value::Null,
            Some(&browser),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let visible: Vec<(&str, Uuid)> = replay["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| {
            (
                event["resource_kind"].as_str().unwrap(),
                serde_json::from_value(event["resource_id"].clone()).unwrap(),
            )
        })
        .collect();
    assert_eq!(
        visible,
        vec![("board", board), ("card", card.id), ("comment", comment)]
    );
}

struct CommentObserver {
    mentions: Mutex<Vec<AgentMention>>,
    reject: bool,
}

impl WorkflowObserver for CommentObserver {
    fn before_commit<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        changes: WorkflowChanges<'a>,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<owlspace_server::dispatch::ObserverEffects, KanbanError>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            self.mentions.lock().unwrap().extend(changes.agent_mentions);
            if self.reject {
                let attachments: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM attachments WHERE deleted_at IS NULL")
                        .fetch_one(&mut **tx)
                        .await?;
                assert_eq!(
                    attachments, 1,
                    "owner and attachment are already visible in the observer transaction"
                );
                return Err(KanbanError::Invalid("observer rejected publication"));
            }
            Ok(owlspace_server::dispatch::ObserverEffects::default())
        })
    }
}

fn link_scope(origin: &Url) -> CardLinkScope<'_> {
    CardLinkScope {
        origin,
        base_path: "",
        organization: None,
        workspace: "work",
    }
}

fn human_caller(account_id: Uuid) -> HumanCaller {
    HumanCaller { account_id }
}

fn comment_create(card: &Card) -> CommentTarget {
    CommentTarget::Create {
        card: rev(card.id, card.revision),
    }
}

async fn discussion_counts(pool: &PgPool) -> (i64, i64, i64, i64) {
    sqlx::query_as(
        "SELECT (SELECT count(*) FROM card_comments),(SELECT count(*) FROM card_activity),
        (SELECT count(*) FROM workspace_events),(SELECT count(*) FROM notifications)",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn comments_resolve_and_hydrate_visible_links_and_new_mentions_only() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let observer = CommentObserver {
        mentions: Mutex::new(Vec::new()),
        reject: false,
    };
    let kanban = f.kanban().with_observer(&observer);
    let owner = human(f.owner);
    let (writer, _) = f.person("member", None).await;
    sqlx::query("UPDATE workspaces SET default_access='write' WHERE id=$1")
        .bind(f.scope.workspace_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let (first, _) = f.person("viewer", None).await;
    let (second, _) = f.person("viewer", None).await;
    let agent = f.agent(DeliveryPurpose::Attention).await;
    let board = f.board("Discussion").await;
    let a = f.create(owner, board, "origin").await;
    let b = f.create(owner, board, "visible").await;
    let c = f.create(owner, board, "hidden title").await;
    f.action(owner, &c, CardAction::Archive).await.unwrap();
    let origin = Url::parse("https://owl.example").unwrap();
    let body = format!(
        "#{} [same-origin](https://owl.example/work/cards/{}) #{} `#999`\n\n~~~\n#{}\n~~~",
        b.card_number, b.id, c.card_number, a.card_number
    );
    let created = kanban
        .write_comment(
            None,
            f.scope,
            human(writer),
            CommentEdit {
                target: comment_create(&a),
                idempotency_key: "new",
                link_scope: link_scope(&origin),
                attachments: vec![],
                content: CommentContent {
                    body: body.clone(),
                    mentioned_account_ids: BTreeSet::from([first]),
                    mentioned_agent_ids: BTreeSet::from([agent.agent_id]),
                    explicit: Some(CommentLinks {
                        linked_card_ids: vec![b.id],
                        card_numbers: vec![b.card_number],
                    }),
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(
        kanban
            .get_follow(f.scope, human_caller(writer), a.id)
            .await
            .unwrap(),
        Some(Follow::Following)
    );
    let rows = kanban
        .list_comments(f.scope, owner, a.id, None, 50)
        .await
        .unwrap()
        .items;
    assert_eq!(rows[0].comment.author_account_id, Some(writer));
    assert_eq!(rows[0].comment.author_principal_id, None);
    assert_eq!(rows[0].comment.body, body);
    assert_eq!(rows[0].comment.mentioned_agent_ids, vec![agent.agent_id]);
    for anchor in [a.id, b.id] {
        let links = kanban
            .list_comment_links(f.scope, human(first), anchor)
            .await
            .unwrap();
        assert_eq!(
            links.iter().map(|l| l.source.as_str()).collect::<Vec<_>>(),
            vec!["body_ref", "explicit"]
        );
        assert!(links.iter().all(|l| l.target_card_id == b.id
            && l.from_card_id == a.id
            && l.target_card_title == "visible"));
    }
    assert_eq!(
        observer.mentions.lock().unwrap().as_slice()[0].event_id,
        created.source_id
    );
    assert_eq!(
        observer.mentions.lock().unwrap().as_slice()[0].agent_id,
        agent.agent_id
    );
    let updated = kanban
        .write_comment(
            None,
            f.scope,
            owner,
            CommentEdit {
                target: CommentTarget::Edit {
                    card_id: a.id,
                    comment: rev(created.id, 1),
                },
                idempotency_key: "edit",
                link_scope: link_scope(&origin),
                attachments: vec![],
                content: CommentContent {
                    body: "latest confidential body".into(),
                    mentioned_account_ids: BTreeSet::from([first, second]),
                    mentioned_agent_ids: BTreeSet::from([agent.agent_id]),
                    explicit: None,
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.hint_recipients, BTreeSet::from([second]));
    assert_eq!(observer.mentions.lock().unwrap().len(), 1);
    let links = kanban
        .list_comment_links(f.scope, owner, a.id)
        .await
        .unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].source, "explicit");
    f.action(owner, &b, CardAction::Archive).await.unwrap();
    let links = kanban
        .list_comment_links(f.scope, owner, a.id)
        .await
        .unwrap();
    assert_eq!(links.len(), 1);
    assert!(links[0].target_archived);
    assert!(matches!(
        kanban.list_comment_links(f.scope, owner, b.id).await,
        Err(KanbanError::NotFound)
    ));
    let edited = kanban
        .list_comments(f.scope, owner, a.id, None, 50)
        .await
        .unwrap()
        .items;
    assert!(edited[0].comment.edited_by_principal_id.is_some());
    assert_eq!(edited[0].comment.edited_by_account_id, Some(f.owner));
    kanban
        .soft_delete_comment(f.scope, owner, a.id, rev(created.id, updated.revision))
        .await
        .unwrap();
    kanban
        .soft_delete_comment(f.scope, owner, a.id, rev(created.id, updated.revision))
        .await
        .unwrap();
    let rows = kanban
        .list_comments(f.scope, owner, a.id, None, 50)
        .await
        .unwrap()
        .items;
    assert!(rows[0].comment.deleted_at.is_some() && rows[0].comment.body.is_empty());
    let operations: Vec<(String, Value)> = sqlx::query_as("SELECT operation,summary FROM card_activity WHERE card_id=$1 AND summary ? 'comment_id' ORDER BY created_at")
        .bind(a.id).fetch_all(&f.pool).await.unwrap();
    assert_eq!(
        operations.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(),
        ["commented", "comment_updated", "comment_deleted"]
    );
    assert!(
        operations
            .iter()
            .all(|entry| !entry.1.to_string().contains("confidential"))
    );
    let recipients: Vec<Uuid> = sqlx::query_scalar("SELECT recipient_account_id FROM notifications WHERE category='mention' ORDER BY created_at")
        .fetch_all(&f.pool).await.unwrap();
    assert_eq!(recipients, vec![first, second]);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn follow_is_personal_and_notify_routes_without_public_side_effects() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let observer = CommentObserver {
        mentions: Mutex::new(Vec::new()),
        reject: false,
    };
    let kanban = f.kanban().with_observer(&observer);
    let owner = human(f.owner);
    let (viewer, principal) = f.person("viewer", Some("viewer")).await;
    let (default_viewer, _) = f.person("viewer", None).await;
    let (writer, _) = f.person("member", Some("member")).await;
    let (admin, _) = f.person("admin", None).await;
    sqlx::query("UPDATE workspaces SET default_access='read' WHERE id=$1")
        .bind(f.scope.workspace_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let agent = f.agent(DeliveryPurpose::Automation).await;
    let actor = Caller::Agent(&agent.credential);
    let board = f.board("Follow").await;
    let card = f.create(owner, board, "Assigned").await;
    let original = discussion_counts(&f.pool).await;
    kanban
        .set_follow(f.scope, human_caller(viewer), card.id, Follow::Unfollowed)
        .await
        .unwrap();
    kanban
        .set_follow(
            f.scope,
            human_caller(default_viewer),
            card.id,
            Follow::Following,
        )
        .await
        .unwrap();
    assert_eq!(f.state(card.id).await.1, card.revision);
    assert_eq!(discussion_counts(&f.pool).await, original);
    let card = f
        .action(
            owner,
            &card,
            CardAction::Assign(Assignment {
                add: vec![principal.unwrap()],
                ..Assignment::default()
            }),
        )
        .await
        .unwrap()
        .card
        .unwrap();
    assert_eq!(
        kanban
            .get_follow(f.scope, human_caller(viewer), card.id)
            .await
            .unwrap(),
        Some(Follow::Unfollowed)
    );
    let origin = Url::parse("https://owl.example").unwrap();
    kanban
        .write_comment(
            None,
            f.scope,
            owner,
            CommentEdit {
                target: comment_create(&card),
                idempotency_key: "comment",
                link_scope: link_scope(&origin),
                attachments: vec![],
                content: CommentContent {
                    body: "direct".into(),
                    mentioned_account_ids: BTreeSet::from([viewer]),
                    ..CommentContent::default()
                },
            },
        )
        .await
        .unwrap();
    let card = f.move_default(&card, Category::Ready).await;
    f.action(
        owner,
        &card,
        CardAction::OpenGate {
            reason: "needs approval".into(),
        },
    )
    .await
    .unwrap();
    let viewer_categories: Vec<String> = sqlx::query_scalar(
        "SELECT category FROM notifications WHERE recipient_account_id=$1 ORDER BY created_at",
    )
    .bind(viewer)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(viewer_categories, ["mention", "needs_action"]);
    let no_humans = f.create(actor, board, "Admin fallback").await;
    let authorization = f.create(actor, board, "Authorizer fallback").await;
    f.action(
        human(writer),
        &authorization,
        CardAction::Assign(Assignment {
            add: vec![agent.agent_id],
            execution: Selection::Select(agent.agent_id),
            ..Assignment::default()
        }),
    )
    .await
    .unwrap();
    let before = discussion_counts(&f.pool).await;
    let limit = NotifyLimit {
        max: 3,
        window: time::Duration::hours(1),
    };
    let notify = |idempotency_key| Notify {
        idempotency_key,
        title: Some("Plain summary"),
        body: "#123 @human <img>",
    };
    let first = kanban
        .notify(f.scope, &agent.credential, card.id, notify("first"), limit)
        .await
        .unwrap();
    assert_eq!(
        first.hint_recipients,
        BTreeSet::from([viewer, default_viewer, f.owner])
    );
    let retry = kanban
        .notify(f.scope, &agent.credential, card.id, notify("first"), limit)
        .await
        .unwrap();
    assert_eq!(first.id, retry.id);
    assert!(retry.hint_recipients.is_empty());
    assert!(matches!(
        kanban
            .notify(
                f.scope,
                &agent.credential,
                no_humans.id,
                notify("first"),
                limit
            )
            .await,
        Err(KanbanError::Authority(AuthorityError::IdempotencyConflict))
    ));
    let second = kanban
        .notify(
            f.scope,
            &agent.credential,
            authorization.id,
            notify("second"),
            limit,
        )
        .await
        .unwrap();
    assert_eq!(second.hint_recipients, BTreeSet::from([writer]));
    let third = kanban
        .notify(
            f.scope,
            &agent.credential,
            no_humans.id,
            notify("third"),
            limit,
        )
        .await
        .unwrap();
    assert_eq!(third.hint_recipients, BTreeSet::from([f.owner, admin]));
    assert!(matches!(
        kanban
            .notify(
                f.scope,
                &agent.credential,
                no_humans.id,
                notify("fourth"),
                limit
            )
            .await,
        Err(KanbanError::NotifyBurstLimit)
    ));
    assert_eq!(
        kanban
            .notify(f.scope, &agent.credential, card.id, notify("first"), limit)
            .await
            .unwrap()
            .id,
        first.id
    );
    assert!(
        kanban
            .notify(
                f.scope,
                "not-an-agent-credential",
                card.id,
                notify("bad bearer"),
                limit
            )
            .await
            .is_err()
    );
    let notices: Vec<(String, String)> =
        sqlx::query_as("SELECT category,body FROM notifications WHERE source_kind='agent_notify'")
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert_eq!(notices.len(), 6);
    assert!(
        notices
            .iter()
            .all(|(category, body)| category == "update" && body == "#123 @human <img>")
    );
    let after = discussion_counts(&f.pool).await;
    assert_eq!(after, (before.0, before.1, before.2, before.3 + 6));
}

fn upload<'a>(operation_id: &'a str, bytes: &[u8], sha256: &'a str) -> Upload<'a> {
    Upload {
        operation_id,
        content_type: "image/png",
        size_bytes: i64::try_from(bytes.len()).unwrap(),
        sha256,
    }
}

async fn stage(
    files: &SpaceFiles,
    account: Uuid,
    scope: WorkspaceScope,
    intent: Uuid,
    bytes: &'static [u8],
) {
    files
        .stage_local_upload(
            FileCaller::Human(human_caller(account)),
            scope,
            intent,
            futures_util::stream::iter([Ok(bytes)]),
        )
        .await
        .unwrap();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn artifacts_pin_exact_live_versions_through_path_delete_and_preserve_read_leases() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let (f, _) = server_fixture(url, pool, Some(PayloadStorage::Local(root.path().into()))).await;
    let files = SpaceFiles::new(
        f.pool.clone(),
        f.auth.authority().clone(),
        ObjectStore::Local(root.path().into()),
    );
    let kanban = f.kanban();
    let owner = human(f.owner);
    let file_caller = FileCaller::Human(human_caller(f.owner));
    let board = f.board("Files").await;
    let card = f.create(owner, board, "Durable evidence").await;
    let bytes = b"evidence";
    let sha = hex::encode(Sha256::digest(bytes));
    let uri = format!("space://{}/report.png", f.scope.workspace_id);
    let intent = files
        .create_upload_intent(
            file_caller,
            f.scope,
            owlspace_server::files::SpaceUpload {
                uri: &uri,
                expected_revision: 0,
                upload: upload("pin", bytes, &sha),
            },
        )
        .await
        .unwrap();
    stage(&files, f.owner, f.scope, intent.intent_id, bytes).await;
    let version = files
        .publish_upload_intent(file_caller, f.scope, intent.intent_id)
        .await
        .unwrap();
    let reference = VersionRef {
        path_id: version.path_id,
        version_id: version.version_id,
    };
    let invalid = kanban
        .change_artifact(
            &files,
            f.scope,
            owner,
            rev(card.id, card.revision),
            ArtifactChange::Add {
                title: "Not HTTPS",
                target: ArtifactTarget::Https(Url::parse("http://owl.example/a").unwrap()),
            },
        )
        .await;
    assert!(matches!(invalid, Err(KanbanError::Invalid(_))));
    let mismatched = kanban
        .change_artifact(
            &files,
            f.scope,
            owner,
            rev(card.id, card.revision),
            ArtifactChange::Add {
                title: "Wrong path",
                target: ArtifactTarget::Version(VersionRef {
                    path_id: Uuid::new_v4(),
                    version_id: version.version_id,
                }),
            },
        )
        .await;
    assert!(matches!(
        mismatched,
        Err(KanbanError::File(FileError::NotFound))
    ));
    let pinned = kanban
        .change_artifact(
            &files,
            f.scope,
            owner,
            rev(card.id, card.revision),
            ArtifactChange::Add {
                title: "Exact version",
                target: ArtifactTarget::Version(reference),
            },
        )
        .await
        .unwrap();
    let displayed = kanban
        .change_artifact(
            &files,
            f.scope,
            owner,
            rev(card.id, pinned.revision),
            ArtifactChange::Add {
                title: "Spec",
                target: ArtifactTarget::Https(Url::parse("https://owl.example/spec").unwrap()),
            },
        )
        .await
        .unwrap();
    let rows = kanban
        .list_artifacts(f.scope, owner, card.id)
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|row| row.url.is_none() && row.version_id == Some(version.version_id))
    );
    assert!(
        rows.iter().any(|row| row.version_id.is_none()
            && row.url.as_deref() == Some("https://owl.example/spec"))
    );
    let violation =
        sqlx::query("UPDATE card_artifacts SET url='https://owl.example/both' WHERE id=$1")
            .bind(pinned.id)
            .execute(&f.pool)
            .await
            .unwrap_err();
    assert_eq!(
        violation.as_database_error().unwrap().code().as_deref(),
        Some("23514")
    );
    files
        .delete_path(file_caller, f.scope, &uri, 1)
        .await
        .unwrap();
    assert_eq!(
        files
            .get_version(file_caller, f.scope, reference)
            .await
            .unwrap()
            .version_id,
        version.version_id
    );
    assert_eq!(
        files
            .usage(file_caller, f.scope)
            .await
            .unwrap()
            .space_files_bytes,
        8
    );
    let lease = files
        .begin_read_snapshot(
            file_caller,
            f.scope,
            &[reference],
            time::Duration::minutes(2),
        )
        .await
        .unwrap();
    let archived = f
        .apply(
            owner,
            Command::Card(CardChange {
                card: rev(card.id, displayed.revision),
                run_fence: None,
                action: CardAction::Archive,
            }),
        )
        .await
        .unwrap();
    f.suspend().await;
    let browser = f.owner_browser().await;
    let removed = http::send(
        &f.app,
        http::Credential::Browser(&browser),
        Method::DELETE,
        &format!(
            "{}/cards/{}/artifacts/{}?expected_revision={}",
            f.root(BROWSER),
            card.card_number,
            pinned.id,
            archived.revision
        ),
        Value::Null,
        StatusCode::OK,
    )
    .await;
    assert_eq!(removed["card_revision"], archived.revision + 1);
    assert!(matches!(
        files.get_version(file_caller, f.scope, reference).await,
        Err(FileError::NotFound)
    ));
    assert_eq!(
        files
            .usage(file_caller, f.scope)
            .await
            .unwrap()
            .space_files_bytes,
        0
    );
    let not_before: time::OffsetDateTime =
        sqlx::query_scalar("SELECT not_before FROM blob_gc_jobs WHERE storage_key=$1")
            .bind(&version.storage_key)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(not_before, lease.expires_at);
    files.run_file_jobs(32).await.unwrap();
    let payload = root.path().join(&version.storage_key);
    assert!(payload.exists());
    // Advance the lease deadline without sleeping in the test.
    let mut tx = f.auth.begin().await.unwrap();
    sqlx::query(
        "UPDATE space_file_versions SET read_pinned_until=clock_timestamp() WHERE storage_key=$1",
    )
    .bind(&version.storage_key)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("UPDATE blob_gc_jobs SET not_before=clock_timestamp() WHERE storage_key=$1")
        .bind(&version.storage_key)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    files.run_file_jobs(32).await.unwrap();
    assert!(!payload.exists());
}

async fn reserve_chat(
    f: &Fixture,
    files: &SpaceFiles,
    card: &Card,
    account: Uuid,
    key: &str,
    bytes: &'static [u8],
) -> Uuid {
    let sha = hex::encode(Sha256::digest(bytes));
    let intent = f
        .kanban()
        .create_comment_upload_intent(
            files,
            f.scope,
            human(account),
            CommentUpload {
                target: comment_create(card),
                idempotency_key: key,
                upload: upload(key, bytes, &sha),
            },
        )
        .await
        .unwrap();
    stage(files, account, f.scope, intent.intent_id, bytes).await;
    intent.intent_id
}

fn attached_edit<'a>(
    target: CommentTarget,
    key: &'a str,
    origin: &'a Url,
    intent: Uuid,
) -> CommentEdit<'a> {
    CommentEdit {
        target,
        idempotency_key: key,
        link_scope: link_scope(origin),
        attachments: vec![CommentAttachment {
            intent_id: intent,
            filename: "evidence.png".into(),
        }],
        content: CommentContent {
            body: "file comment".into(),
            ..CommentContent::default()
        },
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn comment_chat_publication_is_atomic_and_replayable_with_scoped_usage_and_gc() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let (mut f, files) =
        server_fixture(url, pool, Some(PayloadStorage::Local(root.path().into()))).await;
    let files = files.unwrap();
    let owner = human(f.owner);
    let file_caller = FileCaller::Human(human_caller(f.owner));
    let origin = Url::parse("https://owl.example").unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    f.scope = f
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            human_caller(f.owner),
            f.scope.organization_id,
            "Temporary",
            DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let (writer, _) = f.person("member", None).await;
    let board = f.board("Chat Files").await;
    let card = f.create(owner, board, "Visible").await;
    let hidden = f.create(owner, board, "Hidden later").await;
    let kanban = f.kanban();
    let stale_card = f.create(owner, board, "Revision checked twice").await;
    let stale_intent =
        reserve_chat(&f, &files, &stale_card, f.owner, "stale-publish", b"stale").await;
    f.move_default(&stale_card, Category::Ready).await;
    let sha = hex::encode(Sha256::digest(b"stale"));
    let stale_create = kanban
        .create_comment_upload_intent(
            &files,
            f.scope,
            owner,
            CommentUpload {
                target: comment_create(&stale_card),
                idempotency_key: "stale-create",
                upload: upload("stale-create", b"stale", &sha),
            },
        )
        .await;
    assert!(matches!(
        stale_create,
        Err(KanbanError::File(FileError::Revision { .. }))
    ));
    let stale_publish = kanban
        .write_comment(
            Some(&files),
            f.scope,
            owner,
            attached_edit(
                comment_create(&stale_card),
                "stale-publish",
                &origin,
                stale_intent,
            ),
        )
        .await;
    assert!(matches!(
        stale_publish,
        Err(KanbanError::File(FileError::Revision { .. }))
    ));
    kanban
        .cancel_comment_upload_intent(&files, f.scope, owner, stale_intent)
        .await
        .unwrap();
    let reject = CommentObserver {
        mentions: Mutex::new(Vec::new()),
        reject: true,
    };
    let first = reserve_chat(&f, &files, &card, f.owner, "reject", b"one").await;
    let before = discussion_counts(&f.pool).await;
    assert!(
        kanban
            .with_observer(&reject)
            .write_comment(
                Some(&files),
                f.scope,
                owner,
                attached_edit(comment_create(&card), "reject", &origin, first)
            )
            .await
            .is_err()
    );
    assert_eq!(discussion_counts(&f.pool).await, before);
    assert_eq!(
        files
            .usage(file_caller, f.scope)
            .await
            .unwrap()
            .chat_files_bytes,
        0
    );
    let kanban = f.kanban();
    let i = reserve_chat(&f, &files, &card, f.owner, "visible", b"visible").await;
    let initial = kanban
        .write_comment(
            Some(&files),
            f.scope,
            owner,
            attached_edit(comment_create(&card), "visible", &origin, i),
        )
        .await
        .unwrap();
    let stable = discussion_counts(&f.pool).await;
    let retry = kanban
        .write_comment(
            Some(&files),
            f.scope,
            owner,
            attached_edit(comment_create(&card), "visible", &origin, i),
        )
        .await
        .unwrap();
    assert_eq!(
        (retry.id, retry.source_id, retry.revision),
        (initial.id, initial.source_id, initial.revision)
    );
    assert_eq!(discussion_counts(&f.pool).await, stable);
    let rows = kanban
        .list_comment_attachments(f.scope, owner, card.id, initial.id)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].filename, "evidence.png");
    assert!(rows[0].available);
    let default_files = SpaceFiles::new(
        f.pool.clone(),
        f.auth.authority().clone(),
        ObjectStore::Local(root.path().into()),
    );
    default_files.reconcile_usage(f.scope).await.unwrap();
    assert_eq!(
        default_files
            .usage(file_caller, f.scope)
            .await
            .unwrap()
            .chat_files_bytes,
        7
    );
    let attachment = rows[0].id;
    let source = ChatSource {
        scope: f.scope,
        attachment_id: attachment,
    };
    sqlx::query("UPDATE attachments SET created_at=clock_timestamp()-interval '30 days' + interval '40 seconds' WHERE id=$1")
        .bind(attachment).execute(&f.pool).await.unwrap();
    let (download, ttl) = kanban
        .download_comment_attachment(
            &files,
            owner,
            source,
            ChatDownload {
                ttl: std::time::Duration::from_secs(120),
                content_disposition: "attachment",
                preview_app_origin: Some(&origin),
            },
        )
        .await
        .unwrap();
    assert!(matches!(download, DownloadTarget::Local { .. }));
    assert!((1..=40).contains(&ttl.as_secs()));
    let promoted = kanban
        .promote_comment_attachment(
            &files,
            owner,
            source,
            f.scope,
            owlspace_server::files::chat::Promotion {
                uri: &format!("space://{}/evidence.png", f.scope.workspace_id),
                expected_revision: 0,
                operation_id: "promoted",
            },
        )
        .await
        .unwrap();
    assert_eq!(promoted.size_bytes, 7);
    let j = reserve_chat(&f, &files, &hidden, f.owner, "hidden", b"hidden").await;
    kanban
        .write_comment(
            Some(&files),
            f.scope,
            owner,
            attached_edit(comment_create(&hidden), "hidden", &origin, j),
        )
        .await
        .unwrap();
    f.action(owner, &hidden, CardAction::Archive).await.unwrap();
    let pending = reserve_chat(&f, &files, &card, f.owner, "pending", b"pending").await;
    let foreign_pending = reserve_chat(&f, &files, &card, writer, "other", b"someone else").await;
    let (browser, _) = login(&f.app, "owner@example.test", PASSWORD).await;
    let uri = format!(
        "{BROWSER}/organizations/{}/workspaces/{}/usage",
        f.scope.organization_id, f.scope.workspace_id
    );
    let usage = expect(
        call(&f.app, Method::GET, &uri, Value::Null, Some(&browser)).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(usage["chat_files"]["used"], 7);
    assert_eq!(usage["chat_files"]["reserved"], 7);
    let usage = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{BROWSER}/organizations/{}/usage", f.scope.organization_id),
            Value::Null,
            Some(&browser),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(usage["chat_files"]["used"], 7); // Excludes the archived Card's attachment.
    assert_eq!(usage["chat_files"]["reserved"], 7); // Excludes another actor's reservation.
    assert_eq!(
        files
            .usage(file_caller, f.scope)
            .await
            .unwrap()
            .chat_files_bytes,
        13
    );
    kanban
        .cancel_comment_upload_intent(&files, f.scope, owner, pending)
        .await
        .unwrap();
    kanban
        .cancel_comment_upload_intent(&files, f.scope, human(writer), foreign_pending)
        .await
        .unwrap();
    kanban
        .delete_comment_attachment(f.scope, owner, card.id, rev(initial.id, 1), attachment)
        .await
        .unwrap();
    assert!(matches!(
        kanban
            .delete_comment_attachment(f.scope, owner, card.id, rev(initial.id, 1), attachment)
            .await,
        Err(KanbanError::NotFound)
    ));
    assert_eq!(
        files
            .usage(file_caller, f.scope)
            .await
            .unwrap()
            .chat_files_bytes,
        6
    );
    let intent = reserve_chat(&f, &files, &card, f.owner, "delete-whole", b"world").await;
    let edit_target = CommentTarget::Edit {
        card_id: card.id,
        comment: rev(initial.id, 2),
    };
    let sha = hex::encode(Sha256::digest(b"edit"));
    let extra = kanban
        .create_comment_upload_intent(
            &files,
            f.scope,
            owner,
            CommentUpload {
                target: edit_target,
                idempotency_key: "edit-attach",
                upload: upload("edit-stage", b"edit", &sha),
            },
        )
        .await
        .unwrap();
    stage(&files, f.owner, f.scope, extra.intent_id, b"edit").await;
    let edited = kanban
        .write_comment(
            Some(&files),
            f.scope,
            owner,
            attached_edit(edit_target, "edit-attach", &origin, extra.intent_id),
        )
        .await
        .unwrap();
    assert_eq!((edited.id, edited.revision), (initial.id, 3));
    kanban
        .soft_delete_comment(f.scope, owner, card.id, rev(initial.id, 3))
        .await
        .unwrap();
    kanban
        .soft_delete_comment(f.scope, owner, card.id, rev(initial.id, 3))
        .await
        .unwrap();
    kanban
        .cancel_comment_upload_intent(&files, f.scope, owner, intent)
        .await
        .unwrap();
    assert_eq!(
        files
            .usage(file_caller, f.scope)
            .await
            .unwrap()
            .chat_files_bytes,
        6
    );
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_lifecycle(
            &mut tx,
            human_caller(f.owner),
            f.scope,
            WorkspaceLifecycle::Delete,
        )
        .await
        .unwrap()
        .commit(tx, f.auth.authority())
        .await
        .unwrap();
    files.run_file_jobs(64).await.unwrap();
    let reclaimed: (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER(WHERE a.deleted_at IS NOT NULL),count(g.storage_key)
        FROM attachments a LEFT JOIN blob_gc_jobs g USING(storage_key) WHERE a.workspace_id=$1",
    )
    .bind(f.scope.workspace_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(reclaimed, (3, 0));
}

#[test]
fn presigned_preview_respects_mime_and_isolated_origin() {
    let asset_origin = Url::parse("https://objects.example").unwrap();
    let isolated = Url::parse("https://owl.example").unwrap();
    let same_host_other_port = Url::parse("https://OBJECTS.example:9000").unwrap();
    let same_host_dotted = Url::parse("https://objects.example.:9000").unwrap();
    let s3 = ObjectStore::s3(
        asset_origin.clone(),
        "uploads".into(),
        "auto".into(),
        "key".into(),
        "secret".into(),
    )
    .unwrap();
    for (app_origin, mime, disposition, content_type) in [
        (&isolated, "image/png", "inline", "image/png"),
        (&isolated, "video/mp4", "inline", "video/mp4"),
        (&isolated, "audio/ogg", "inline", "audio/ogg"),
        (
            &same_host_other_port,
            "image/png",
            "attachment",
            "application/octet-stream",
        ),
        (
            &same_host_dotted,
            "image/png",
            "attachment",
            "application/octet-stream",
        ),
        (
            &isolated,
            "image/svg+xml",
            "attachment",
            "application/octet-stream",
        ),
        (
            &isolated,
            "text/html",
            "attachment",
            "application/octet-stream",
        ),
        (
            &asset_origin,
            "image/png",
            "attachment",
            "application/octet-stream",
        ),
    ] {
        let DownloadTarget::S3(url) = s3
            .issue_download(
                &Uuid::new_v4().to_string(),
                DownloadOptions {
                    ttl: std::time::Duration::from_secs(37),
                    content_disposition: "attachment",
                    preview: Some(Preview {
                        app_origin,
                        content_type: mime,
                    }),
                },
            )
            .unwrap()
        else {
            panic!("expected S3 target");
        };
        let params: std::collections::BTreeMap<_, _> = url.query_pairs().collect();
        assert_eq!(&params["response-content-disposition"], disposition);
        assert_eq!(&params["response-content-type"], content_type);
        assert_eq!(&params["X-Amz-Expires"], "37");
    }
}

#[tokio::test]
async fn a_write_only_agent_can_comment_without_reading_the_card_or_its_links() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let agent = f.agent(DeliveryPurpose::Attention).await;
    sqlx::query("UPDATE agents SET permissions=ARRAY['write'] WHERE id=$1")
        .bind(agent.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let owner = human(f.owner);
    let board = f.board("Write only").await;
    let card = f.create(owner, board, "Private Card").await;
    let target = f.create(owner, board, "Private Target").await;
    let origin = Url::parse("https://owl.example").unwrap();
    let agent_caller = Caller::Agent(&agent.credential);
    let kanban = f.kanban();
    let edit = |key, explicit| CommentEdit {
        target: comment_create(&card),
        idempotency_key: key,
        link_scope: link_scope(&origin),
        attachments: vec![],
        content: CommentContent {
            body: format!("#{}", target.card_number),
            explicit,
            ..CommentContent::default()
        },
    };
    let created = kanban
        .write_comment(None, f.scope, agent_caller, edit("raw", None))
        .await
        .unwrap();
    let replayed = kanban
        .write_comment(None, f.scope, agent_caller, edit("raw", None))
        .await
        .unwrap();
    assert_eq!(created.id, replayed.id);
    assert!(created.card.is_none() && replayed.card.is_none());
    assert!(
        kanban
            .list_comments(f.scope, agent_caller, card.id, None, 50)
            .await
            .is_err()
    );
    let rows = kanban
        .list_comments(f.scope, owner, card.id, None, 50)
        .await
        .unwrap()
        .items;
    assert_eq!(rows[0].comment.author_principal_id, Some(agent.agent_id));
    assert_eq!(rows[0].comment.author_account_id, None);
    assert_eq!(rows[0].comment.body, format!("#{}", target.card_number));
    assert!(
        kanban
            .list_comment_links(f.scope, owner, card.id)
            .await
            .unwrap()
            .is_empty()
    );
    let denied = kanban
        .write_comment(
            None,
            f.scope,
            agent_caller,
            edit(
                "explicit",
                Some(CommentLinks {
                    linked_card_ids: vec![target.id],
                    card_numbers: vec![],
                }),
            ),
        )
        .await;
    assert!(matches!(denied, Err(KanbanError::NotFound)));
    assert_eq!(
        kanban
            .list_comments(f.scope, owner, card.id, None, 50)
            .await
            .unwrap()
            .items
            .len(),
        1
    );
}

#[tokio::test]
async fn work_claim_appends_after_a_saturated_column_in_stable_order() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = human(f.owner);
    let worker = f.agent(DeliveryPurpose::Work).await;
    let board = f.board("Position bounds").await;
    let first = f.create(owner, board, "First").await;
    let first = f.move_default(&first, Category::Ready).await;
    let (first, _) = f.claim(&first, &worker).await;
    let active = f.location(board, Category::Active).await;
    let first = f
        .action(
            owner,
            &first,
            CardAction::Move {
                from: active,
                to: active,
                position: i64::MAX,
            },
        )
        .await
        .unwrap()
        .card
        .unwrap();
    assert_eq!(first.position, i64::MAX);
    let second = f.create(owner, board, "Second").await;
    let second = f.move_default(&second, Category::Ready).await;
    let (second, _) = f.claim(&second, &worker).await;
    assert_eq!(second.position, 2);
    let (position, revision, summary, event_type): (i64, i64, Value, String) = sqlx::query_as(
        "SELECT c.position,c.revision,a.summary,e.event_type FROM cards c JOIN card_activity a
          ON (a.organization_id,a.workspace_id,a.card_id,a.card_revision)=(c.organization_id,c.workspace_id,c.id,c.revision)
        JOIN workspace_events e ON (e.organization_id,e.workspace_id,e.event_id)=(a.organization_id,a.workspace_id,a.event_id)
        WHERE c.id=$1 AND e.resource_id=c.id AND e.resource_revision=c.revision")
        .bind(first.id).fetch_one(&f.pool).await.unwrap();
    assert_eq!((position, revision), (1, first.revision + 1));
    assert_eq!(
        summary["position"],
        serde_json::json!({"from":i64::MAX,"to":1})
    );
    assert_eq!(event_type, "card.updated");
}

#[tokio::test]
async fn account_suspension_permanently_fences_direct_self_claim_without_moving_card() {
    use owlspace_server::auth::AccountChange;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let (session, _) = login(&f.app, "owner@example.test", PASSWORD).await;
    let actor = common::auth::verified(&f.auth, &session).await;
    let worker = f.agent(DeliveryPurpose::Work).await;
    let board = f.board("Suspension review").await;
    let card = f
        .create(human(f.owner), board, "Keep the active card")
        .await;
    let card = f.move_default(&card, Category::Ready).await;
    let (active, old_fence) = f.claim(&card, &worker).await;
    let before = f.state(card.id).await;
    let mut change = f
        .auth
        .fence_account_change(
            f.auth.begin().await.unwrap(),
            &actor,
            f.owner,
            AccountChange::Suspend,
        )
        .await
        .unwrap();
    change.apply(1).await.unwrap();
    change.commit().await.unwrap();
    assert_eq!(f.state(card.id).await, before);
    assert_ne!(f.live_fence(card.id).await.unwrap(), old_fence);

    // Model a second trusted operator with its own unaffected local session.
    let (operator, _) = common::auth::session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            common::auth::registration("operator@example.test"),
            None,
        )
        .await,
    )
    .await;
    let operator = common::auth::verified(&f.auth, &operator).await;
    let proof = f.auth.prepare_reactivation(f.owner).await.unwrap();
    let mut restore = f
        .auth
        .fence_account_change(
            f.auth.begin().await.unwrap(),
            &operator,
            f.owner,
            AccountChange::Restore(proof),
        )
        .await
        .unwrap();
    restore.apply(2).await.unwrap();
    restore.commit().await.unwrap();
    let update = || {
        CardAction::Update(
            CardFields {
                title: "Worker progress".into(),
                description: String::new(),
                project_id: None,
            }
            .into(),
        )
    };
    let caller = || Caller::Agent(&worker.credential);
    assert!(matches!(
        f.apply(caller(), command(&active, update(), Some(old_fence)))
            .await,
        Err(KanbanError::RunFence)
    ));
    let review = f.move_default(&active, Category::Review).await;
    let (fresh, fence) = f.claim(&review, &worker).await;
    assert_ne!(fence, old_fence);
    assert!(matches!(
        f.apply(caller(), command(&fresh, update(), Some(old_fence)))
            .await,
        Err(KanbanError::RunFence)
    ));
    f.apply(caller(), command(&fresh, update(), Some(fence)))
        .await
        .unwrap();
}
