use owlspace_server::{
    auth::{AuthService, ManagedAgentRegistration, ManagedMachineRegistration},
    authority::{HumanCaller, WorkspaceRole, WorkspaceScope},
    automation::{
        Caller,
        calendar::Timing,
        schedules::{ScheduleFields, Schedules},
    },
    dispatch::{
        Availability, Claim, DeliveryInput, DeliveryTransport, ExecutionTarget, ExecutorFuture,
        ManagedAgentExecutor, ManagedClaim, Offer,
    },
};
use owlspace_types::fleet::{
    AgentCredentialIssued, AgentPermission, AgentRegistrationRequest, DeliveryPurpose,
};
use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};
use tokio::sync::mpsc;
use uuid::Uuid;

use super::{
    BROWSER, Fixture, LEGACY, Replica, add_cards, call, common, config, fixture_with_config,
    legacy, pat_for, post, registration, rpc, serve, session, structured,
};
use crate::dispatch::{
    gateway_http::{GatewayPair, frame, register},
    http::{DeliveryHttp, enroll, owner},
};

fn invoke(
    http: &Client,
    replica: &Replica,
    token: &str,
    target: (&str, &str),
    args: &Value,
) -> RequestBuilder {
    post(http, replica, LEGACY).bearer_auth(token).json(&legacy(
        "tools/call",
        &super::call_params(target, args.clone()),
    ))
}

fn invalid(response: &Value, message: &str) {
    assert_eq!(response["error"]["code"], -32602, "{response}");
    assert_eq!(response["error"]["message"], message, "{response}");
}

fn hidden(response: &Value) {
    assert_eq!(response["error"]["code"], -32002, "{response}");
    assert_eq!(
        response["error"]["message"], "Resource not found",
        "{response}"
    );
}

#[tokio::test]
async fn retryable_tool_keys_share_header_validation_and_receipts() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/", config(&url)).await;
    let scope = f.scope;
    let base = format!(
        "{BROWSER}/organizations/{}/workspaces/{}",
        scope.organization_id, scope.workspace_id
    );
    let (_, cards) = add_cards(&f, &base).await;
    let card = &cards[0];
    let token = pat_for(&f, &f.owner, "mcp_only", &[(scope.workspace_id, "write")]).await;
    let replica = serve(f.app.clone()).await;
    let http = Client::new();
    let revised = rpc(invoke(
        &http,
        &replica,
        &token,
        ("call_write_tool", "kanban.update_card"),
        &json!({"workspace_id": scope.workspace_id, "card_id": card["id"],
            "expected_revision": card["revision"], "action": "update", "title": "Revised card"}),
    ))
    .await;
    structured(&revised);
    let id: Uuid = serde_json::from_value(card["id"].clone()).unwrap();
    let revision: i64 = sqlx::query_scalar("SELECT revision FROM cards WHERE id=$1")
        .bind(id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert!(revision > 1);
    let args = json!({"workspace_id": scope.workspace_id, "card_id": card["id"],
        "expected_revision": revision, "body": "One comment"});
    let comment = |args: &Value| {
        invoke(
            &http,
            &replica,
            &token,
            ("call_write_tool", "kanban.add_card_comment"),
            args,
        )
    };

    invalid(
        &rpc(comment(&args)).await,
        "Idempotency-Key header or idempotency_key argument required",
    );
    let mut keyed = args.clone();
    keyed["idempotency_key"] = json!("comment-key");
    invalid(
        &rpc(comment(&keyed).header("idempotency-key", "different-key")).await,
        "Idempotency-Key header conflicts with idempotency_key argument",
    );
    invalid(
        &rpc(comment(&keyed)
            .header("idempotency-key", "comment-key")
            .header("idempotency-key", "comment-key"))
        .await,
        "Supply at most one Idempotency-Key header",
    );
    for key in ["bad\nkey", "café", " leading", "trailing ", "\tedge\t"] {
        let mut rejected = args.clone();
        rejected["idempotency_key"] = json!(key);
        invalid(
            &rpc(comment(&rejected)).await,
            "Invalid Idempotency-Key header or idempotency_key argument",
        );
    }
    for key in [String::new(), "a".repeat(256)] {
        let mut rejected = args.clone();
        rejected["idempotency_key"] = json!(key);
        let from_argument = rpc(comment(&rejected)).await;
        let from_header = rpc(comment(&args).header("idempotency-key", key)).await;
        assert_eq!(from_argument["error"]["code"], -32602, "{from_argument}");
        assert_eq!(from_argument["error"], from_header["error"]);
    }

    let first = rpc(comment(&keyed)).await;
    let receipt = structured(&first);
    assert_eq!(receipt["card_revision"], revision);
    assert_eq!(receipt["comment_revision"], 1);
    for request in [
        comment(&keyed),
        comment(&args).header("idempotency-key", "comment-key"),
        comment(&keyed).header("idempotency-key", "comment-key"),
    ] {
        assert_eq!(structured(&rpc(request).await), receipt);
    }
    keyed["body"] = json!("Different comment with the same key");
    invalid(
        &rpc(comment(&keyed)).await,
        "Conflict: refresh current state before retrying",
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM card_comments WHERE card_id=$1")
        .bind(id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

struct ManagedOffers {
    machine: Uuid,
    tx: mpsc::UnboundedSender<(Offer, ManagedClaim)>,
}

impl ManagedAgentExecutor for ManagedOffers {
    fn handles_machine(&self, _: WorkspaceScope, machine: Uuid) -> bool {
        self.machine == machine
    }

    fn check_availability(&self, _: ExecutionTarget) -> ExecutorFuture<'_, Availability> {
        Box::pin(async { Availability::Available })
    }

    fn deliver(&self, offer: Offer, claim: ManagedClaim) -> ExecutorFuture<'_, DeliveryTransport> {
        self.tx.send((offer, claim)).unwrap();
        Box::pin(async { DeliveryTransport::Delivered })
    }
}

async fn managed_owner(f: &Fixture) -> HumanCaller {
    let (_, user) = session(
        call(
            &f.app,
            reqwest::Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("managed-agent-owner@example.test"),
            None,
        )
        .await,
    )
    .await;
    let account_id = serde_json::from_value(user["account_id"].clone()).unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_member(
            &mut tx,
            f.actor,
            f.scope,
            account_id,
            Some(WorkspaceRole::Member),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    HumanCaller { account_id }
}

async fn set_managed_owner_role(f: &Fixture, owner: HumanCaller, role: &str) {
    // Leave the claim held to exercise reauthorization by MCP, not eager supersession.
    let changed = sqlx::query(
        "UPDATE members SET role=$4 WHERE (organization_id,workspace_id,account_id)=($1,$2,$3)",
    )
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .bind(owner.account_id)
    .bind(role)
    .execute(&f.pool)
    .await
    .unwrap();
    assert_eq!(changed.rows_affected(), 1);
}

async fn managed_agent(f: &Fixture, owner: HumanCaller, machine_id: Uuid) -> AgentCredentialIssued {
    let mut tx = f.auth.begin().await.unwrap();
    let (issued, effects) = f
        .auth
        .register_managed_agent(
            &mut tx,
            owner,
            &ManagedAgentRegistration {
                scope: f.scope,
                machine_id,
                agent: AgentRegistrationRequest {
                    agent_id: Uuid::new_v4(),
                    name: "Managed test Agent".into(),
                    permissions: vec![AgentPermission::Read],
                },
                delivery_purposes: vec![DeliveryPurpose::Automation],
            },
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    effects.publish(&f.auth).await;
    issued
}

async fn schedule_once(auth: &AuthService, scope: WorkspaceScope, actor: HumanCaller, agent: Uuid) {
    Schedules::new(auth)
        .create(
            scope,
            Caller::Human(actor),
            &ScheduleFields {
                name: "MCP claim notice".into(),
                timing: Timing::Once {
                    once_at: OffsetDateTime::now_utc() - Duration::seconds(1),
                },
                timezone: "UTC".into(),
                prompt: "Run a test turn".into(),
                board_id: None,
                card_id: None,
                target_agent_ids: vec![agent],
                failure_limit: 5,
            },
            "mcp-once",
        )
        .await
        .unwrap();
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "keep the coherence of the end-to-end fixture and assertions"
)]
async fn managed_agent_notify_checks_live_claim_and_owner_authority_and_replays_once() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let machine = Uuid::new_v4();
    let (tx, mut offers) = mpsc::unbounded_channel();
    let f = super::super::fixture_with_builder(url.clone(), pool, "/", config(&url), |builder| {
        builder.with_managed_agent_executor(ManagedOffers { machine, tx })
    })
    .await;
    let agent_owner = managed_owner(&f).await;
    let mut tx = f.auth.begin().await.unwrap();
    let (_, effects) = f
        .auth
        .register_managed_machine(
            &mut tx,
            agent_owner,
            &ManagedMachineRegistration {
                organization_id: f.scope.organization_id,
                machine_id: machine,
                installation_id: Uuid::new_v4(),
                name: "Managed notice Machine".into(),
                workspace_ids: vec![f.scope.workspace_id],
            },
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    effects.publish(&f.auth).await;
    sqlx::query("INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id)
        SELECT organization_id,workspace_id,id,$1 FROM groups WHERE workspace_id=$2 AND name='default' ON CONFLICT DO NOTHING")
        .bind(machine).bind(f.scope.workspace_id).execute(&f.pool).await.unwrap();
    let agent = managed_agent(&f, agent_owner, machine).await;
    let other = managed_agent(&f, agent_owner, machine).await;
    schedule_once(&f.auth, f.scope, f.actor, agent.agent_id).await;
    f.jobs.run_due_jobs(None).await.unwrap();
    let (offer, claim) = offers.try_recv().expect("carrierless offer");
    claim.receipt().await.unwrap();
    let Claim::Held {
        lease,
        input: DeliveryInput::Automation(_),
    } = claim.claim().await.unwrap()
    else {
        panic!("automation claim expected");
    };
    let run = offer.automation_run_id.unwrap();
    let replica = serve(f.app.clone()).await;
    let http = Client::new();
    let notify = |token, args: &Value| {
        invoke(
            &http,
            &replica,
            token,
            ("call_write_tool", "automation.agent_notify"),
            args,
        )
    };
    let args = json!({"workspace_id": f.scope.workspace_id, "schedule_run_id": run,
        "fence": {"attempt_generation": offer.attempt_generation, "claim_generation": lease.claim_generation},
        "summary": "Managed result", "needs_attention": true, "idempotency_key": "managed-notice"});
    hidden(&rpc(notify(&other.credential, &args)).await);
    for (field, value) in [
        ("attempt_generation", json!(offer.attempt_generation + 1)),
        ("claim_generation", json!(Uuid::new_v4())),
        ("carrier_epoch", json!(1)),
    ] {
        let mut stale = args.clone();
        stale["fence"][field] = value;
        invalid(
            &rpc(notify(&agent.credential, &stale)).await,
            "Conflict: refresh current state before retrying",
        );
    }
    let first = rpc(notify(&agent.credential, &args)).await;
    let id: Uuid = serde_json::from_value(structured(&first)["id"].clone()).unwrap();
    assert_eq!(
        structured(&rpc(notify(&agent.credential, &args)).await),
        structured(&first)
    );
    let notice: (Uuid, String, Uuid) = sqlx::query_as(
        "SELECT anchor_id, category, recipient_account_id FROM notifications
         WHERE source_id=$1 AND anchor_kind='schedule_run' AND source_kind='agent_notify'",
    )
    .bind(id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(notice, (run, "needs_action".into(), f.actor.account_id));
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notifications WHERE anchor_id=$1 AND source_kind='agent_notify'",
    )
    .bind(run)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(count, 1);
    set_managed_owner_role(&f, agent_owner, "viewer").await;
    hidden(&rpc(notify(&agent.credential, &args)).await);
    set_managed_owner_role(&f, agent_owner, "member").await;
    sqlx::query("UPDATE deliveries SET lease_until=clock_timestamp() WHERE id=$1")
        .bind(offer.delivery_id)
        .execute(&f.pool)
        .await
        .unwrap();
    invalid(
        &rpc(notify(&agent.credential, &args)).await,
        "Conflict: refresh current state before retrying",
    );
}

#[tokio::test]
async fn local_agent_notify_requires_current_gateway_epoch() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = crate::kanban::fixture(url.clone(), pool).await;
    let browser = owner(&f).await;
    let (machine, machine_token) = enroll(&f, &browser).await;
    let (agent, token, binding) = register(&f, &browser, machine).await;
    let gateway = GatewayPair::start(url).await;
    let (mut socket, epoch) = gateway.machine(&f, &machine_token).await;
    schedule_once(
        &f.auth,
        f.scope,
        HumanCaller {
            account_id: f.owner,
        },
        agent,
    )
    .await;
    gateway.jobs.run_due_jobs(None).await.unwrap();
    let wake = loop {
        let next = frame(&mut socket).await;
        if next["type"] == "wakeup" {
            break next;
        }
        assert_eq!(next["type"], "bindings_changed");
    };
    let delivery = serde_json::from_value(wake["delivery_id"].clone()).unwrap();
    let attempt = wake["attempt_generation"].as_i64().unwrap();
    let api = DeliveryHttp::new(&f, &gateway.app, &token, delivery, attempt, epoch);
    let claim = api.claim(binding, reqwest::StatusCode::OK).await;
    let replica = serve(gateway.app.clone()).await;
    let http = Client::new();
    let notify = |args: &Value| {
        invoke(
            &http,
            &replica,
            &token,
            ("call_write_tool", "automation.agent_notify"),
            args,
        )
    };
    let mut args = json!({"workspace_id": f.scope.workspace_id, "schedule_run_id": wake["automation_run_id"],
        "fence": {"attempt_generation": attempt, "claim_generation": claim["claim_generation"]},
        "summary": "Local result", "idempotency_key": "local-notice"});
    invalid(
        &rpc(notify(&args)).await,
        "Conflict: refresh current state before retrying",
    );
    args["fence"]["carrier_epoch"] = json!(epoch + 1);
    invalid(
        &rpc(notify(&args)).await,
        "Conflict: refresh current state before retrying",
    );
    args["fence"]["carrier_epoch"] = json!(epoch);
    assert!(structured(&rpc(notify(&args)).await)["id"].is_string());
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn scoped_files_group_binds_cursors_and_promotes_through_the_existing_meta_tools() {
    use crate::channels::http::{Credential, raw_request};
    use axum::{
        body::Body,
        http::{Method, StatusCode as S},
    };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let storage = tempfile::tempdir().unwrap();
    let f = fixture_with_config(
        url.clone(),
        pool,
        "/",
        super::ServerConfig {
            storage: Some(owlspace_server::config::PayloadStorage::Local(
                storage.path().into(),
            )),
            ..config(&url)
        },
    )
    .await;
    let root = format!(
        "{BROWSER}/organizations/{}/space-files",
        f.scope.organization_id
    );
    let personal = "?scope=personal";
    for path in ["a.txt", "b.txt"] {
        let intent = super::expect(call(&f.app, Method::POST, &format!("{root}/upload-intents{personal}"),
            json!({"path":path,"expected_revision":0,"operation_id":path,"declared_size_bytes":0,
                "sha256":"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855","content_type":"text/plain"}),
            Some(&f.owner)).await, S::CREATED).await;
        super::expect(
            raw_request(
                &f.app,
                Credential::Browser(&f.owner),
                Method::PUT,
                intent["upload"]["url"].as_str().unwrap(),
                Body::empty(),
                None,
                None,
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
        let id = intent["intent_id"].as_str().unwrap();
        super::expect(
            call(
                &f.app,
                Method::POST,
                &format!("{root}/upload-intents/{id}/publish{personal}"),
                Value::Null,
                Some(&f.owner),
            )
            .await,
            S::OK,
        )
        .await;
    }
    let workspace = f.scope.workspace_id;
    let pat = pat_for(&f, &f.owner, "mcp_only", &[(workspace, "write")]).await;
    let replica = serve(f.app.clone()).await;
    let transport = Client::new();
    let listed = rpc(invoke(
        &transport,
        &replica,
        &pat,
        ("call_read_tool", "files.list_space_files"),
        &json!({"workspace_id":workspace,"scope":"personal","limit":1}),
    ))
    .await;
    let page = structured(&listed);
    let cursor = page["next_cursor"].as_str().unwrap();
    let row = &page["items"][0];
    assert_eq!(row["path"], "a.txt");
    let wrong = rpc(invoke(
        &transport,
        &replica,
        &pat,
        ("call_read_tool", "files.list_space_files"),
        &json!({"workspace_id":workspace, "scope":"workspace", "limit":1,"cursor":cursor}),
    ))
    .await;
    assert_eq!(wrong["error"]["code"], -32602, "{wrong}");
    let next = rpc(invoke(
        &transport,
        &replica,
        &pat,
        ("call_read_tool", "files.list_space_files"),
        &json!({"workspace_id":workspace, "scope":"personal", "limit":1,"cursor":cursor}),
    ))
    .await;
    assert_eq!(structured(&next)["items"][0]["path"], "b.txt");
    let args = json!({"workspace_id":workspace,"scope":"personal","path_id":row["path_id"],"version_id":row["version_id"]});
    let download = rpc(invoke(
        &transport,
        &replica,
        &pat,
        ("call_read_tool", "files.get_space_file_download_url"),
        &args,
    ))
    .await;
    assert!(
        structured(&download)["url"]
            .as_str()
            .unwrap()
            .contains("/downloads/")
    );

    let discovered = rpc(post(&transport, &replica, LEGACY).bearer_auth(&pat).json(&legacy(
        "tools/call",
        &json!({"name":"discover_tools", "arguments":{"group":"files", "workspace_id": workspace, "detail":"groups"}}),
    ))).await;
    let mut names = super::discovered_names(&discovered);
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "files.get_attachment_download_url",
            "files.get_space_file_download_url",
            "files.list_attachments",
            "files.list_space_files",
            "files.promote_attachment_to_space_file",
            "files.promote_space_file",
        ]
    );
    for (meta, removed) in [
        ("call_read_tool", "files.download_space_file"),
        ("call_write_tool", "files.promote_attachment"),
    ] {
        invalid(
            &rpc(invoke(&transport, &replica, &pat, (meta, removed), &args)).await,
            "Unknown target tool",
        );
    }
    let mut promote = args;
    promote["path"] = json!("shared.txt");
    promote["target_scope"] = json!("organization");
    promote["expected_revision"] = json!(0);
    promote["operation_id"] = json!("scoped-promotion");
    let result = rpc(invoke(
        &transport,
        &replica,
        &pat,
        ("call_write_tool", "files.promote_space_file"),
        &promote,
    ))
    .await;
    assert!(structured(&result)["version_id"].is_string());
}
