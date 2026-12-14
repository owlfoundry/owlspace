use std::{
    borrow::Cow,
    collections::HashSet,
    net::SocketAddr,
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::State,
    http::{Method, Request, StatusCode as S},
    response::{IntoResponse as _, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use owlspace_server::{
    cloud_agents::{
        AnthropicManagedDriver, CloudAgentDriver, CloudDriverError, CloudTurnSubmit,
        ContextCreateAttempt, ContextCreateRequest, DecryptedCloudConnection, RemoteContextRef,
        RemoteRunHandle, RemoteRunState, StopDisposition, SubmissionMode, TurnSubmitAttempt,
    },
    config::SecretValue,
    dispatch::{Availability, UnavailableReason},
    kanban::{Category, links::CardReference},
};
use owlspace_types::cloud_agents::{CloudAgentBinding, CloudProviderKind};
use ring::hmac;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::{net::TcpListener, task::JoinHandle};
use tower::ServiceExt as _;
use uuid::Uuid;

use super::{
    cloud::{confirm, fixture, org},
    cloud_runtime::to_state,
    common::{
        self,
        auth::{Browser, call, expect},
    },
    kanban::{Fixture, human, rev},
};

const KEY: &str = "anthropic-mock-workspace-key";
const WORKSPACE: &str = "wrkspc_owlspace_mock";
const SESSION: &str = "sesn_mock";
const MESSAGE: &str = "sevt_user_message";
const CONFIRM: &str = "sevt_approval";
const PROVIDER_URL: &str = "https://api.anthropic.com";
const PROCESSED: &str = "2026-12-13T12:00:00Z";

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum BindingFault {
    #[default]
    None,
    Mcp,
    Environment,
    Vault,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Receipt {
    Create,
    Message,
    Approval,
}

#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent mock fault switches"
)]
struct Provider {
    fault: BindingFault,
    deny_health: bool,
    lost_receipts: HashSet<Receipt>,
    duplicate_context: bool,
    creates: Vec<Value>,
    session_lookups: usize,
    hidden_sessions: usize,
    hidden_message_reads: usize,
    events: Vec<Value>, // oldest first, like an append-only event stream
    posts: Vec<String>,
    status: &'static str,
    skill_uploads: Vec<String>,
    fail_skill_upload: bool,
    distinct_sessions: bool,
}

impl Provider {
    fn push(&mut self, mut event: Value) {
        event["id"] = json!(format!("sevt_{}", self.events.len()));
        event["processed_at"] = json!(PROCESSED);
        self.events.push(event);
    }

    fn idle(&mut self, reason: Value) {
        self.status = "idle";
        let mut event = json!({"type": "session.status_idle"});
        event["stop_reason"] = reason;
        self.push(event);
    }

    fn tool_call(&mut self, custom: bool) {
        self.events.push(json!({
            "type": if custom { "agent.custom_tool_use" } else { "agent.mcp_tool_use" },
            "id": CONFIRM, "evaluated_permission": "ask", "processed_at": PROCESSED,
        }));
    }

    fn pending(&mut self, custom: bool) {
        self.tool_call(custom);
        self.idle(json!({"type": "requires_action", "event_ids": [CONFIRM]}));
    }
}

#[derive(Clone)]
struct MockState {
    remote: Arc<Mutex<Provider>>,
    pool: Option<PgPool>,
}

struct Mock {
    address: SocketAddr,
    driver: AnthropicManagedDriver,
    remote: Arc<Mutex<Provider>>,
    task: JoinHandle<()>,
}

impl Mock {
    async fn start(pool: Option<&PgPool>) -> Self {
        let remote = Arc::new(Mutex::new(Provider::default()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let driver = AnthropicManagedDriver::for_loopback_test(address).unwrap();
        let app = Router::new().fallback(mock_request).with_state(MockState {
            remote: remote.clone(),
            pool: pool.cloned(),
        });
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self {
            address,
            driver,
            remote,
            task,
        }
    }

    fn driver(&self) -> AnthropicManagedDriver {
        AnthropicManagedDriver::for_loopback_test(self.address).unwrap()
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn page(data: Vec<Value>, next: Option<&str>) -> Response {
    let mut page = json!({"next_page": next});
    page["data"] = Value::Array(data);
    Json(page).into_response()
}

async fn mock_request(State(mock): State<MockState>, request: Request<Body>) -> Response {
    let (head, body) = request.into_parts();
    if head.method == Method::POST && head.uri.path() == "/v1/files" {
        assert_eq!(head.headers["x-api-key"], KEY);
        assert_eq!(head.headers["anthropic-version"], "2023-06-01");
        assert_eq!(head.headers["anthropic-beta"], "files-api-2025-04-14");
        assert_eq!(head.headers["anthropic-workspace-id"], WORKSPACE);
        assert!(!head.headers.contains_key("authorization"));
        let bytes = to_bytes(body, 512 * 1024).await.unwrap();
        let (_, file) = crate::cloud::multipart_file(&head.headers, &bytes, "file");
        let mut provider = mock.remote.lock().unwrap();
        provider
            .skill_uploads
            .push(String::from_utf8(file.to_vec()).unwrap());
        return if provider.fail_skill_upload {
            S::INTERNAL_SERVER_ERROR.into_response()
        } else {
            Json(json!({"id":format!("file_{}", provider.skill_uploads.len())})).into_response()
        };
    }
    assert_eq!(head.headers["authorization"], format!("Bearer {KEY}"));
    assert_eq!(head.headers["anthropic-version"], "2026-10-21");
    assert_eq!(head.headers["anthropic-beta"], "managed-agents-2026-04-01");
    assert_eq!(head.headers["anthropic-workspace-id"], WORKSPACE);
    let params =
        url::form_urlencoded::parse(head.uri.query().unwrap_or("").as_bytes()).collect::<Vec<_>>();
    let path = head
        .uri
        .path()
        .trim_start_matches('/')
        .split('/')
        .collect::<Vec<_>>();
    let payload = if head.method == Method::POST {
        serde_json::from_slice(&to_bytes(body, 512 * 1024).await.unwrap()).unwrap()
    } else {
        Value::Null
    };
    if let (Some(pool), Some("user.message"), ["v1", "sessions", session, "events"]) = (
        &mock.pool,
        payload["events"][0]["type"].as_str(),
        path.as_slice(),
    ) {
        // Validate the PostgreSQL checkpoint at the HTTP boundary, before accepting user input.
        let committed: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM cloud_delivery_runs WHERE remote_session_id=$1 AND external_operation='submit' AND turn_submit_started_at IS NOT NULL AND remote_entry_id IS NULL)")
            .bind(session).fetch_one(pool).await.unwrap();
        assert!(
            committed,
            "Core must persist the empty session ID before submitting work"
        );
    }
    let mut provider = mock.remote.lock().unwrap();
    mock_route(&mut provider, &head.method, &path, &params, payload)
}

#[expect(
    clippy::too_many_lines,
    reason = "keep the mock provider routes together"
)]
fn mock_route(
    provider: &mut Provider,
    method: &Method,
    path: &[&str],
    params: &[(Cow<'_, str>, Cow<'_, str>)],
    payload: Value,
) -> Response {
    let param = |key: &str| {
        params
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_ref())
    };
    match (method.as_str(), path) {
        ("GET", ["v1", "agents"]) if param("limit") == Some("1") => {
            if provider.deny_health { (S::UNAUTHORIZED, "test provider response is private").into_response() } else { page(vec![], None) }
        }
        ("GET", ["v1", "agents"]) => {
            assert_eq!(param("include_archived"), Some("false"));
            page(vec![json!({"id": "agent_mock", "name": "Test Agent", "description": "Picker description", "version": 3, "archived_at": null})], None)
        }
        ("GET", ["v1", "agents", "agent_mock", "versions"]) => {
            if param("page") == Some("older") {
                page(vec![json!({"version": 1})], None)
            } else {
                assert_eq!(param("page"), None);
                page(vec![json!({"version": 3}), json!({"version": 2})], Some("older"))
            }
        }
        ("GET", ["v1", "agents", "agent_mock"]) => {
            assert_eq!(param("version"), Some("2"));
            let url = if provider.fault == BindingFault::Mcp {
                "http://localhost:8080/other-mcp"
            } else {
                "http://LOCALHOST:8080/api/mcp/"
            };
            Json(json!({"id": "agent_mock", "version": 2, "archived_at": null, "mcp_servers": [{"type": "url", "url": url}]})).into_response()
        }
        ("GET", ["v1", "environments"]) => {
            assert_eq!(param("include_archived"), Some("false"));
            if param("page") == Some("self-hosted") {
                page(vec![json!({"id": "env_self", "name": "Self-hosted", "config": {"type": "self_hosted"}})], None)
            } else {
                page(vec![environment(false)], Some("self-hosted"))
            }
        }
        ("GET", ["v1", "environments", "env_mock"]) => {
            Json(environment(provider.fault == BindingFault::Environment)).into_response()
        }
        ("GET", ["v1", "vaults"]) => {
            page(vec![json!({"id": "vlt_mock", "display_name": "OwlSpace vault", "archived_at": null})], None)
        }
        ("GET", ["v1", "vaults", "vlt_mock"]) => {
            Json(json!({"id": "vlt_mock", "archived_at": (provider.fault == BindingFault::Vault).then_some(PROCESSED)})).into_response()
        }
        ("POST", ["v1", "sessions"]) => {
            assert!(payload.get("initial_events").is_none());
            assert_eq!(payload["environment_id"], "env_mock");
            assert_eq!(payload["agent"], json!({"type": "agent", "id": "agent_mock", "version": 2}));
            assert_eq!(payload["vault_ids"], json!(["vlt_mock"]));
            assert_eq!(payload["resources"][0]["checkout"], json!({"type": "branch", "name": "feature/branch"}));
            assert!(Uuid::parse_str(payload["metadata"]["owlspace_context_key"].as_str().unwrap()).is_ok());
            provider.creates.push(payload);
            provider.idle(json!({"type": "end_turn"})); // Idle on context creation belongs to no turn.
            if provider.lost_receipts.remove(&Receipt::Create) {
                (S::BAD_GATEWAY, "created without a receipt").into_response()
            } else {
                let id = if provider.distinct_sessions { format!("sesn_skill_{}", provider.creates.len()) } else { SESSION.to_owned() };
                Json(json!({"id": id})).into_response()
            }
        }
        ("GET", ["v1", "sessions"]) => {
            provider.session_lookups += 1;
            assert_eq!(param("agent_id"), Some("agent_mock"));
            if provider.hidden_sessions > 0 {
                provider.hidden_sessions -= 1;
                return page(vec![], None);
            }
            let metadata = provider.creates.first().map(|create| &create["metadata"]);
            if param("page") == Some("sessions") {
                page(metadata.map(|metadata| json!({"id": SESSION, "metadata": metadata})).into_iter().collect(), None)
            } else {
                let body = if provider.duplicate_context { json!({"id": "sesn_duplicate", "metadata": metadata}) }
                    else { json!({"id": "sesn_other", "metadata": {"owlspace_context_key": "different"}}) };
                page(vec![body], Some("sessions"))
            }
        }
        ("GET", ["v1", "sessions", session])
            if provider.distinct_sessions && session.starts_with("sesn_skill_") => Json(json!({"id":session,"status":"running"})).into_response(),
        ("GET", ["v1", "sessions", session, "events"])
            if provider.distinct_sessions && session.starts_with("sesn_skill_") => page(vec![], None),
        ("GET", ["v1", "sessions", SESSION]) => Json(json!({"id": SESSION, "status": provider.status})).into_response(),
        ("GET", ["v1", "sessions", SESSION, "events"]) => {
            assert_eq!(param("order"), Some("desc"));
            let types: Vec<_> = params.iter().filter(|(name, _)| name == "types[]").map(|(_, value)| value.as_ref()).collect();
            if types == ["user.message"] && provider.hidden_message_reads > 0 {
                provider.hidden_message_reads -= 1;
                return page(vec![], None);
            }
            let events: Vec<_> = provider.events.iter().rev().filter(|event| {
                types.is_empty() || event["type"].as_str().is_some_and(|kind| types.contains(&kind))
            }).cloned().collect();
            // Intentionally use small pages so an earlier status or submission can sit behind the cursor.
            let offset = param("page").map_or(0, |page| page.parse::<usize>().unwrap());
            let next = (offset + 2 < events.len()).then(|| (offset + 2).to_string());
            page(events.into_iter().skip(offset).take(2).collect(), next.as_deref())
        }
        ("POST", ["v1", "sessions", session, "events"])
            if *session == SESSION || (provider.distinct_sessions && session.starts_with("sesn_skill_")) => post_events(provider, &payload),
        (method, path) => panic!("unexpected mock endpoint: {method} {path:?}"),
    }
}

fn post_events(provider: &mut Provider, payload: &Value) -> Response {
    let mut sent = Vec::new();
    for mut event in payload["events"].as_array().unwrap().iter().cloned() {
        let kind = event["type"].as_str().unwrap().to_owned();
        provider.posts.push(kind.clone());
        match kind.as_str() {
            "user.message" => {
                assert!(
                    event["content"][0]["text"]
                        .as_str()
                        .unwrap()
                        .starts_with("OwlSpace delivery correlation: ")
                );
                assert!(
                    serde_json::from_str::<Value>(event["content"][1]["text"].as_str().unwrap())
                        .is_ok()
                );
                event["id"] = json!(MESSAGE);
                event["processed_at"] = Value::Null;
                provider.events.push(event.clone());
                if provider.lost_receipts.remove(&Receipt::Message) {
                    return S::BAD_GATEWAY.into_response();
                }
            }
            "user.tool_confirmation" => {
                assert_eq!(event["tool_use_id"], CONFIRM);
                assert_eq!(event["result"], "allow");
                provider.push(event.clone());
                event = provider.events.last().unwrap().clone();
                provider.push(json!({"type": "session.status_running"}));
                provider.push(json!({"type": "agent.message", "content": [{"type": "text", "text": "Work completed"}]}));
                provider.idle(json!({"type": "end_turn"}));
                if provider.lost_receipts.remove(&Receipt::Approval) {
                    return S::BAD_GATEWAY.into_response();
                }
            }
            "user.interrupt" => {
                provider.push(event);
                event = provider.events.last().unwrap().clone();
                provider.idle(json!({"type": "end_turn"}));
            }
            _ => panic!("unexpected event {kind}"),
        }
        sent.push(event);
    }
    Json(json!({"data": sent})).into_response()
}

fn environment(blocked: bool) -> Value {
    json!({"id": "env_mock", "name": "Cloud", "archived_at": null, "config": {
        "type": "cloud", "networking": {
            "type": "limited", "allowed_hosts": [if blocked { "other.example" } else { "localhost" }],
            "allow_mcp_servers": false, "allow_package_managers": true,
        },
        "packages": {"type": "packages", "apt": ["ripgrep"], "npm": [], "pip": []},
    }})
}

fn binding() -> Value {
    json!({"binding": {"provider_kind": "anthropic_managed", "remote_agent_id": "agent_mock", "version": 2,
        "environment_id": "env_mock", "vault_ids": ["vlt_mock"], "resources": [
            {"type": "github_repository", "url": "https://github.com/example/repo", "reference": "feature/branch"}
        ],
    }})
}

fn connection() -> DecryptedCloudConnection {
    DecryptedCloudConnection {
        organization_id: Uuid::new_v4(),
        machine_id: Uuid::new_v4(),
        provider_kind: CloudProviderKind::AnthropicManaged,
        base_url: PROVIDER_URL.into(),
        external_scope_id: Some(WORKSPACE.into()),
        api_key: SecretValue::new(KEY.into()),
    }
}

fn binding_path(f: &Fixture, agent: Uuid) -> String {
    format!(
        "{}/workspaces/{}/cloud/binding/{agent}",
        org(f),
        f.scope.workspace_id
    )
}

async fn register(f: &Fixture, owner: &Browser) -> (Uuid, Uuid, Value) {
    confirm(f, owner).await;
    let machine = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{}/cloud/connections", org(f)),
            json!({
                "provider_kind": "anthropic_managed", "name": "Claude", "api_key": KEY,
                "external_scope_id": WORKSPACE, "workspace_ids": [f.scope.workspace_id],
            }),
            Some(owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    assert_eq!(machine["base_url"], PROVIDER_URL);
    assert!(!machine.to_string().contains(KEY));
    let machine: Uuid = serde_json::from_value(machine["machine_id"].clone()).unwrap();
    let agent = Uuid::new_v4();
    expect(call(&f.app, Method::POST, &format!("{}/workspaces/{}/cloud/agents", org(f), f.scope.workspace_id), json!({
        "machine_id": machine, "agent_id": agent, "name": "Claude Agent", "permissions": ["read", "write", "dispatch"],
    }), Some(owner)).await, S::CREATED).await;
    let catalog = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{}/cloud/refresh/{machine}", org(f)),
            Value::Null,
            Some(owner),
        )
        .await,
        S::OK,
    )
    .await;
    (machine, agent, catalog["catalog"].clone())
}

async fn bind(f: &Fixture, owner: &Browser, agent: Uuid) {
    expect(
        call(
            &f.app,
            Method::PUT,
            &binding_path(f, agent),
            binding(),
            Some(owner),
        )
        .await,
        S::OK,
    )
    .await;
}

async fn dispatch(f: &Fixture, agent: Uuid) -> (Uuid, Uuid) {
    let card = f
        .create(
            human(f.owner),
            f.board("Managed Anthropic").await,
            "Cloud work",
        )
        .await;
    let card = f.move_default(&card, Category::Ready).await;
    let dispatch = f
        .kanban()
        .dispatch_card(
            f.scope,
            human(f.owner),
            rev(card.id, card.revision),
            agent,
            &format!("work-{}", card.id),
        )
        .await
        .unwrap();
    (card.id, dispatch.delivery_id.unwrap())
}

async fn delivery_state(pool: &PgPool, id: Uuid) -> String {
    sqlx::query_scalar("SELECT state FROM deliveries WHERE id=$1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn tick_due(f: &Fixture, work: Uuid) {
    sqlx::query(
        "UPDATE cloud_delivery_runs SET next_poll_at=statement_timestamp() WHERE delivery_id=$1",
    )
    .bind(work)
    .execute(&f.pool)
    .await
    .unwrap();
    f.jobs.run_due_jobs(None).await.unwrap();
}

async fn run_error(pool: &PgPool, id: Uuid) -> Option<String> {
    sqlx::query_scalar("SELECT last_error FROM cloud_delivery_runs WHERE delivery_id=$1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

fn handle() -> RemoteRunHandle {
    RemoteRunHandle {
        context_ref: RemoteContextRef::Session(SESSION.into()),
        run_ref: None,
        entry_ref: Some(MESSAGE.into()),
    }
}

#[tokio::test]
async fn cloud_anthropic_catalog_and_binding_verify_pinned_agent_mcp_environment_and_vault() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start(Some(&pool)).await;
    let conn = connection();
    assert_eq!(
        mock.driver.check_health(&conn).await,
        Availability::Available
    );
    mock.remote.lock().unwrap().deny_health = true;
    assert_eq!(
        mock.driver.check_health(&conn).await,
        Availability::Unavailable(UnavailableReason::Offline)
    );
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(mock.driver())).await;
    let (_, agent, catalog) = register(&f, &owner).await;
    assert_eq!(catalog["provider_kind"], "anthropic_managed");
    assert_eq!(catalog["agents"][0]["versions"], json!([3, 2, 1]));
    assert_eq!(
        catalog["environments"][0]["networking"]["allowed_hosts"],
        json!(["localhost"])
    );
    assert_eq!(
        catalog["environments"][0]["packages"]["apt"],
        json!(["ripgrep"])
    );
    assert_eq!(catalog["environments"][1]["kind"], "self_hosted");
    assert_eq!(catalog["vaults"][0]["name"], "OwlSpace vault");

    let mut missing_environment = binding();
    missing_environment["binding"]
        .as_object_mut()
        .unwrap()
        .remove("environment_id");
    expect(
        call(
            &f.app,
            Method::PUT,
            &binding_path(&f, agent),
            missing_environment,
            Some(&owner),
        )
        .await,
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    for fault in [
        BindingFault::Mcp,
        BindingFault::Environment,
        BindingFault::Vault,
    ] {
        mock.remote.lock().unwrap().fault = fault;
        let rejected = expect(
            call(
                &f.app,
                Method::PUT,
                &binding_path(&f, agent),
                binding(),
                Some(&owner),
            )
            .await,
            S::BAD_GATEWAY,
        )
        .await;
        assert!(!rejected.to_string().contains(KEY));
    }
    mock.remote.lock().unwrap().fault = BindingFault::None;
    bind(&f, &owner, agent).await;
}

#[tokio::test]
async fn cloud_anthropic_work_reconciles_lost_receipts_and_auto_approves_once() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start(Some(&pool)).await;
    {
        let mut remote = mock.remote.lock().unwrap();
        remote
            .lost_receipts
            .extend([Receipt::Create, Receipt::Message, Receipt::Approval]);
        remote.hidden_sessions = 1;
    }
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(mock.driver())).await;
    let (_, agent, _) = register(&f, &owner).await;
    bind(&f, &owner, agent).await;
    let (_, work) = dispatch(&f, agent).await;
    to_state(&f, work, "running").await;
    let conn = connection();
    let handle = handle();
    assert!(matches!(
        mock.driver.observe_run(&conn, &handle).await.unwrap().state,
        RemoteRunState::Queued
    ));
    {
        let mut remote = mock.remote.lock().unwrap();
        assert_eq!(remote.creates.len(), 1);
        assert_eq!(remote.session_lookups, 3);
        assert_eq!(remote.posts, ["user.message"]);
        remote
            .events
            .iter_mut()
            .find(|event| event["id"] == MESSAGE)
            .unwrap()["processed_at"] = json!(PROCESSED);
    }
    assert!(matches!(
        mock.driver.observe_run(&conn, &handle).await.unwrap().state,
        RemoteRunState::Running
    ));
    {
        let mut remote = mock.remote.lock().unwrap();
        remote.status = "running";
        remote.push(json!({"type": "session.status_running"}));
        remote.tool_call(false);
    }
    assert!(matches!(
        mock.driver.observe_run(&conn, &handle).await.unwrap().state,
        RemoteRunState::AwaitingApproval { pending_approvals } if pending_approvals == [CONFIRM]
    ));
    to_state(&f, work, "succeeded").await;
    assert_eq!(delivery_state(&pool, work).await, "succeeded");
    assert_eq!(
        mock.remote.lock().unwrap().posts,
        ["user.message", "user.tool_confirmation"]
    );
    let receipt: (String, String) = sqlx::query_as(
        "SELECT remote_session_id,remote_entry_id FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(work)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(receipt, (SESSION.to_owned(), MESSAGE.to_owned()));
}

#[tokio::test]
async fn cloud_anthropic_budget_and_custom_tool_pause_never_settle_success() {
    for custom in [false, true] {
        let Some((_db, url, pool)) = common::postgres_migrated().await else {
            return;
        };
        let mock = Mock::start(Some(&pool)).await;
        let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(mock.driver())).await;
        let (_, agent, _) = register(&f, &owner).await;
        bind(&f, &owner, agent).await;
        let (_, work) = dispatch(&f, agent).await;
        to_state(&f, work, "running").await;
        {
            let mut remote = mock.remote.lock().unwrap();
            remote.events.last_mut().unwrap()["processed_at"] = json!(PROCESSED);
            if custom {
                remote.pending(true);
            } else {
                remote.idle(json!({"type": "budget_reached"}));
            }
        }
        let observed = mock
            .driver
            .observe_run(&connection(), &handle())
            .await
            .unwrap()
            .state;
        if custom {
            assert!(
                matches!(observed, RemoteRunState::Intervention { reason } if reason == "custom_tool_required")
            );
        } else {
            assert!(
                matches!(observed, RemoteRunState::Failed { reason } if reason == "budget_reached")
            );
        }
        to_state(&f, work, "failed").await;
        assert_eq!(delivery_state(&pool, work).await, "failed");
        assert_eq!(
            run_error(&pool, work).await.as_deref(),
            Some(if custom {
                "intervention_required"
            } else {
                "provider_failed"
            })
        );
        assert_eq!(mock.remote.lock().unwrap().posts, ["user.message"]);
    }
}

#[tokio::test]
async fn cloud_anthropic_core_cancel_waits_for_queued_turn_and_interrupts_instead_of_succeeding() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start(Some(&pool)).await;
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(mock.driver())).await;
    let (_, agent, _) = register(&f, &owner).await;
    bind(&f, &owner, agent).await;
    let (card, work) = dispatch(&f, agent).await;
    to_state(&f, work, "running").await;
    let detail = f
        .kanban()
        .get_card(f.scope, human(f.owner), CardReference::Id(card))
        .await
        .unwrap();
    assert_eq!(f.state(card).await.0, Category::Active);
    f.move_default(&detail.card, Category::Ready).await;
    assert_eq!(delivery_state(&pool, work).await, "superseded");
    to_state(&f, work, "stopping").await;
    sqlx::query(
        "UPDATE cloud_delivery_runs SET next_poll_at=statement_timestamp() WHERE delivery_id=$1",
    )
    .bind(work)
    .execute(&pool)
    .await
    .unwrap();
    f.jobs.run_due_jobs(None).await.unwrap();
    let (state, attempts, confirmed): (String, i32, bool) = sqlx::query_as(
        "SELECT state,stop_attempts,stop_confirmed_at IS NOT NULL FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(work).fetch_one(&pool).await.unwrap();
    assert_eq!(
        (state.as_str(), attempts, confirmed),
        ("stopping", 1, false)
    );
    {
        let mut remote = mock.remote.lock().unwrap();
        assert_eq!(remote.status, "idle");
        assert!(remote.events.last().unwrap()["processed_at"].is_null());
        assert_eq!(remote.posts, ["user.message"]);
        remote.events.last_mut().unwrap()["processed_at"] = json!(PROCESSED);
        remote.status = "running";
        remote.push(json!({"type": "session.status_running"}));
    }
    to_state(&f, work, "superseded").await;
    assert_eq!(
        mock.remote.lock().unwrap().posts,
        ["user.message", "user.interrupt"]
    );
    assert!(matches!(
        mock.driver
            .observe_run(&connection(), &handle())
            .await
            .unwrap()
            .state,
        RemoteRunState::Cancelled
    ));
    let confirmed: bool = sqlx::query_scalar(
        "SELECT stop_confirmed_at IS NOT NULL FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(work)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(confirmed);
}

#[tokio::test]
async fn cloud_anthropic_signed_anthropic_envelope_wakes_polling_and_core_settles() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start(Some(&pool)).await;
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(mock.driver())).await;
    let (machine, agent, _) = register(&f, &owner).await;
    bind(&f, &owner, agent).await;
    let (_, work) = dispatch(&f, agent).await;
    to_state(&f, work, "running").await;
    let config = expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{}/cloud/webhooks/{machine}", org(&f)),
            json!({}),
            Some(&owner),
        )
        .await,
        S::OK,
    )
    .await;
    let secret = config["webhook_secret"]
        .as_str()
        .unwrap()
        .strip_prefix("whsec_")
        .unwrap();
    let key = hmac::Key::new(hmac::HMAC_SHA256, &STANDARD.decode(secret).unwrap());
    let later: OffsetDateTime = sqlx::query_scalar("UPDATE cloud_delivery_runs SET next_poll_at=statement_timestamp()+interval '1 hour' WHERE delivery_id=$1 RETURNING next_poll_at").bind(work).fetch_one(&pool).await.unwrap();
    let id = "whe_mock_idled";
    let body = json!({"type": "event", "id": id, "created_at": PROCESSED,
        "data": {"type": "session.status_idled", "id": SESSION, "organization_id": "org_mock", "workspace_id": WORKSPACE},
    }).to_string();
    let timestamp = OffsetDateTime::now_utc().unix_timestamp();
    let signature = STANDARD.encode(hmac::sign(
        &key,
        format!("{id}.{timestamp}.{body}").as_bytes(),
    ));
    let response = f
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/cloud-agents/webhooks/{machine}"))
                .header("webhook-id", id)
                .header("webhook-timestamp", timestamp.to_string())
                .header("webhook-signature", format!("v1,{signature}"))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), S::NO_CONTENT);
    assert!(response.headers().contains_key("x-owlspace-next-wake-at"));
    let wake: OffsetDateTime =
        sqlx::query_scalar("SELECT next_poll_at FROM cloud_delivery_runs WHERE delivery_id=$1")
            .bind(work)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(wake < later);
    assert_eq!(delivery_state(&pool, work).await, "claimed"); // A webhook is not completion evidence.
    {
        let mut remote = mock.remote.lock().unwrap();
        remote.events.last_mut().unwrap()["processed_at"] = json!(PROCESSED);
        remote.idle(json!({"type": "end_turn"}));
    }
    for _ in 0..3 {
        f.jobs.run_due_jobs(None).await.unwrap();
    }
    assert_eq!(delivery_state(&pool, work).await, "succeeded");
}

#[tokio::test]
async fn cloud_anthropic_uncertain_context_creation_never_replays() {
    let mock = Mock::start(None).await;
    let conn = connection();
    let binding: CloudAgentBinding = serde_json::from_value(binding()["binding"].clone()).unwrap();
    let key = Uuid::new_v4();
    let create = |mode, attempt_mode| ContextCreateRequest {
        binding: &binding,
        key,
        mode,
        attempt_mode,
        skills: &[],
    };
    assert!(matches!(
        mock.driver
            .create_context(
                &conn,
                create(SubmissionMode::RecoverOnly, ContextCreateAttempt::Fresh)
            )
            .await,
        Err(CloudDriverError::Absent)
    ));
    assert_eq!(mock.remote.lock().unwrap().creates, [] as [Value; 0]);
    {
        let mut remote = mock.remote.lock().unwrap();
        remote.lost_receipts.insert(Receipt::Create);
        remote.hidden_sessions = 1;
    }
    assert!(matches!(
        mock.driver
            .create_context(
                &conn,
                create(SubmissionMode::StartOrRecover, ContextCreateAttempt::Fresh)
            )
            .await,
        Err(CloudDriverError::Unavailable)
    ));
    let recover = || {
        create(
            SubmissionMode::StartOrRecover,
            ContextCreateAttempt::RecoverUncertain,
        )
    };
    assert!(matches!(
        mock.driver.create_context(&conn, recover()).await,
        Err(CloudDriverError::Unavailable)
    ));
    assert_eq!(
        mock.driver.create_context(&conn, recover()).await.unwrap(),
        RemoteContextRef::Session(SESSION.into())
    );
    mock.remote.lock().unwrap().duplicate_context = true;
    assert!(matches!(
        mock.driver.create_context(&conn, recover()).await,
        Err(CloudDriverError::Unavailable)
    ));
    assert_eq!(mock.remote.lock().unwrap().creates.len(), 1);
}

#[tokio::test]
async fn cloud_anthropic_uncertain_submission_and_recover_only_approval_are_read_only() {
    let mock = Mock::start(None).await;
    let conn = connection();
    let binding: CloudAgentBinding = serde_json::from_value(binding()["binding"].clone()).unwrap();
    let context = RemoteContextRef::Session(SESSION.into());
    let input = json!({"card_id": "mock"});
    let submit = |mode, attempt_mode| CloudTurnSubmit {
        binding: &binding,
        submission_key: "key:test",
        mode,
        attempt_mode,
        input: &input,
        a13n_skill_override: None,
    };
    for mode in [SubmissionMode::StartOrRecover, SubmissionMode::RecoverOnly] {
        assert!(matches!(
            mock.driver
                .submit_turn(
                    &conn,
                    Some(&context),
                    submit(mode, TurnSubmitAttempt::RecoverUncertain)
                )
                .await,
            Err(CloudDriverError::Unavailable)
        ));
    }
    assert_eq!(mock.remote.lock().unwrap().posts, [] as [String; 0]);
    mock.driver
        .submit_turn(
            &conn,
            Some(&context),
            submit(SubmissionMode::StartOrRecover, TurnSubmitAttempt::Fresh),
        )
        .await
        .unwrap();
    let receipt = mock
        .driver
        .submit_turn(
            &conn,
            Some(&context),
            submit(
                SubmissionMode::RecoverOnly,
                TurnSubmitAttempt::RecoverUncertain,
            ),
        )
        .await
        .unwrap();
    assert_eq!(receipt.entry_ref.as_deref(), Some(MESSAGE));
    {
        let mut remote = mock.remote.lock().unwrap();
        remote.events.last_mut().unwrap()["processed_at"] = json!(PROCESSED);
        remote.pending(false);
    }
    let pending = vec![CONFIRM.to_owned()];
    assert!(matches!(
        mock.driver
            .approve_pending(&conn, &handle(), &pending, SubmissionMode::RecoverOnly)
            .await,
        Err(CloudDriverError::Absent)
    ));
    mock.driver
        .approve_pending(&conn, &handle(), &pending, SubmissionMode::StartOrRecover)
        .await
        .unwrap();
    mock.remote
        .lock()
        .unwrap()
        .push(json!({"type": "user.interrupt"}));
    mock.driver
        .approve_pending(&conn, &handle(), &pending, SubmissionMode::RecoverOnly)
        .await
        .unwrap();
    let remote = mock.remote.lock().unwrap();
    assert_eq!(remote.posts, ["user.message", "user.tool_confirmation"]);
}

#[tokio::test]
async fn cloud_anthropic_cancel_waits_for_visibility_after_uncertain_submission() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start(Some(&pool)).await;
    {
        let mut remote = mock.remote.lock().unwrap();
        remote.lost_receipts.insert(Receipt::Message);
        remote.hidden_message_reads = 1;
    }
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(mock.driver())).await;
    let (_, agent, _) = register(&f, &owner).await;
    bind(&f, &owner, agent).await;
    let (card, work) = dispatch(&f, agent).await;
    to_state(&f, work, "submitting").await;
    for _ in 0..6 {
        if !mock.remote.lock().unwrap().posts.is_empty() {
            break;
        }
        tick_due(&f, work).await;
    }
    assert_eq!(mock.remote.lock().unwrap().posts, ["user.message"]);
    let detail = f
        .kanban()
        .get_card(f.scope, human(f.owner), CardReference::Id(card))
        .await
        .unwrap();
    f.move_default(&detail.card, Category::Ready).await;
    tick_due(&f, work).await;
    let state: (String, bool, bool, i32, bool) = sqlx::query_as(
        "SELECT state,turn_submit_started_at IS NOT NULL,remote_entry_id IS NULL,stop_attempts,
            stop_confirmed_at IS NULL FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(work)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state, ("submitting".into(), true, true, 1, true));
    {
        let mut remote = mock.remote.lock().unwrap();
        assert_eq!(remote.hidden_message_reads, 0);
        assert_eq!(remote.posts, ["user.message"]);
        assert_eq!(remote.status, "idle");
        remote.events.last_mut().unwrap()["processed_at"] = json!(PROCESSED);
        remote.status = "running";
        remote.push(json!({"type": "session.status_running"}));
    }
    to_state(&f, work, "superseded").await;
    assert_eq!(
        mock.remote.lock().unwrap().posts,
        ["user.message", "user.interrupt"]
    );
    let receipt: (String, bool) = sqlx::query_as(
        "SELECT remote_entry_id,stop_confirmed_at IS NOT NULL FROM cloud_delivery_runs WHERE delivery_id=$1",
    ).bind(work).fetch_one(&pool).await.unwrap();
    assert_eq!(receipt, (MESSAGE.into(), true));
}

fn seed_turn(provider: &mut Provider, id: &str) {
    provider
        .events
        .push(json!({"type": "user.message", "id": id, "processed_at": PROCESSED}));
    provider.status = "running";
    provider.push(json!({"type": "session.status_running"}));
}

#[tokio::test]
async fn cloud_anthropic_old_or_missing_anchor_never_interrupts_the_successor() {
    for completed in [true, false] {
        let mock = Mock::start(None).await;
        let conn = connection();
        {
            let mut remote = mock.remote.lock().unwrap();
            seed_turn(&mut remote, MESSAGE);
            if completed {
                remote.idle(json!({"type": "end_turn"}));
            }
            seed_turn(&mut remote, "sevt_successor");
        }
        let handle = handle();
        let observation = mock.driver.observe_run(&conn, &handle).await;
        let stopped = mock.driver.request_stop(&conn, &handle).await.unwrap();
        if completed {
            assert!(matches!(
                observation.unwrap().state,
                RemoteRunState::Completed { .. }
            ));
            assert!(matches!(stopped, StopDisposition::ConfirmedStopped));
        } else {
            assert!(matches!(observation, Err(CloudDriverError::Unavailable)));
            assert!(matches!(stopped, StopDisposition::Unknown));
        }
        for entry_ref in [None, Some("not-an-event".to_owned())] {
            let unknown = RemoteRunHandle {
                entry_ref,
                ..handle.clone()
            };
            assert!(matches!(
                mock.driver.observe_run(&conn, &unknown).await,
                Err(CloudDriverError::Unavailable)
            ));
            assert!(matches!(
                mock.driver.request_stop(&conn, &unknown).await.unwrap(),
                StopDisposition::Unknown
            ));
        }
        mock.remote.lock().unwrap().status = "idle";
        let unknown = RemoteRunHandle {
            entry_ref: None,
            ..handle.clone()
        };
        assert!(matches!(
            mock.driver.request_stop(&conn, &unknown).await.unwrap(),
            StopDisposition::Unknown
        ));
        mock.remote.lock().unwrap().status = "terminated";
        assert!(matches!(
            mock.driver.request_stop(&conn, &unknown).await.unwrap(),
            StopDisposition::ConfirmedStopped
        ));
        assert_eq!(mock.remote.lock().unwrap().posts, [] as [String; 0]);
    }
}

#[tokio::test]
async fn cloud_anthropic_approval_rechecks_active_turn_and_tool_ownership() {
    for stale in ["wrong_id", "resolved", "ended", "successor"] {
        let mock = Mock::start(None).await;
        let conn = connection();
        let handle = handle();
        {
            let mut remote = mock.remote.lock().unwrap();
            // A real tool from the previous turn must not be approved either.
            seed_turn(&mut remote, "sevt_previous");
            remote.push(json!({"type": "agent.tool_use", "evaluated_permission": "ask"}));
            remote.idle(json!({"type": "end_turn"}));
            seed_turn(&mut remote, MESSAGE);
            remote.tool_call(false);
        }
        let state = mock.driver.observe_run(&conn, &handle).await.unwrap().state;
        assert!(
            matches!(state, RemoteRunState::AwaitingApproval { pending_approvals } if pending_approvals == [CONFIRM])
        );
        let pending = {
            let mut remote = mock.remote.lock().unwrap();
            match stale {
                "wrong_id" => vec!["sevt_2".to_owned(), CONFIRM.to_owned()],
                "resolved" => {
                    remote
                        .push(json!({"type": "agent.mcp_tool_result", "mcp_tool_use_id": CONFIRM}));
                    vec![CONFIRM.to_owned()]
                }
                "ended" => {
                    remote.idle(json!({"type": "end_turn"}));
                    vec![CONFIRM.to_owned()]
                }
                "successor" => {
                    seed_turn(&mut remote, "sevt_successor");
                    vec![CONFIRM.to_owned()]
                }
                _ => unreachable!(),
            }
        };
        assert!(
            matches!(
                mock.driver
                    .approve_pending(&conn, &handle, &pending, SubmissionMode::StartOrRecover)
                    .await,
                Err(CloudDriverError::Rejected)
            ),
            "must not approve {stale}"
        );
        assert_eq!(mock.remote.lock().unwrap().posts, [] as [String; 0]);
    }
}

#[tokio::test]
async fn cloud_anthropic_interrupt_blocks_approval_before_idle() {
    let mock = Mock::start(None).await;
    let conn = connection();
    let handle = handle();
    {
        let mut remote = mock.remote.lock().unwrap();
        seed_turn(&mut remote, MESSAGE);
        remote.tool_call(false);
    }
    assert!(matches!(
        mock.driver.observe_run(&conn, &handle).await.unwrap().state,
        RemoteRunState::AwaitingApproval { pending_approvals } if pending_approvals == [CONFIRM]
    ));

    // An external caller queued this interrupt after Core observed the approval request.
    {
        let mut remote = mock.remote.lock().unwrap();
        remote.push(json!({"type": "user.interrupt"}));
        remote.events.last_mut().unwrap()["processed_at"] = Value::Null;
    }
    assert!(matches!(
        mock.driver.observe_run(&conn, &handle).await,
        Err(CloudDriverError::Unavailable)
    ));
    let pending = vec![CONFIRM.to_owned()];
    for mode in [SubmissionMode::StartOrRecover, SubmissionMode::RecoverOnly] {
        assert!(matches!(
            mock.driver
                .approve_pending(&conn, &handle, &pending, mode)
                .await,
            Err(CloudDriverError::Rejected)
        ));
    }
    {
        let mut remote = mock.remote.lock().unwrap();
        assert_eq!(remote.posts, [] as [String; 0]);
        remote.events.last_mut().unwrap()["processed_at"] = json!(PROCESSED);
        remote.idle(json!({"type": "end_turn"}));
    }
    assert!(matches!(
        mock.driver.observe_run(&conn, &handle).await.unwrap().state,
        RemoteRunState::Cancelled
    ));
}

#[tokio::test]
async fn cloud_anthropic_mounts_cached_files_and_keeps_personal_off_shared_contexts() {
    use crate::{
        cloud::{cloud_skill, owner_dm},
        cloud_runtime::to_state,
    };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start(Some(&pool)).await;
    mock.remote.lock().unwrap().distinct_sessions = true;
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(mock.driver())).await;
    let (machine, agent, _) = register(&f, &owner).await;
    bind(&f, &owner, agent).await;
    cloud_skill(&f, &owner, "workspace", "shared").await;
    cloud_skill(&f, &owner, "personal", "mine").await;
    let (_, first) = dispatch(&f, agent).await;
    to_state(&f, first, "running").await;
    let dm = owner_dm(&f, agent).await;
    to_state(&f, dm, "running").await;
    {
        let remote = mock.remote.lock().unwrap();
        let shared = json!({"type":"file","file_id":"file_1","mount_path":"/owlspace-skills/workspace/shared/SKILL.md"});
        assert_eq!(remote.creates[0]["resources"][1], shared);
        assert_eq!(remote.creates[0]["resources"].as_array().unwrap().len(), 3);
        assert_eq!(
            remote.creates[1]["resources"][1],
            json!({"type":"file","file_id":"file_3","mount_path":"/owlspace-skills/personal/mine/SKILL.md"})
        );
        assert_eq!(
            remote.creates[1]["resources"][2],
            json!({"type":"file","file_id":"file_2","mount_path":"/owlspace-skills/personal/mine/references/common.md"})
        );
        assert_eq!(remote.creates[1]["resources"][3], shared);
        assert_eq!(
            remote.skill_uploads.len(),
            3,
            "the SHA of common.md is shared across scopes"
        );
        let event = remote
            .events
            .iter()
            .find(|event| event["type"] == "user.message")
            .unwrap();
        let input: Value =
            serde_json::from_str(event["content"][1]["text"].as_str().unwrap()).unwrap();
        assert_eq!(input["materialized_skills_root"], "/owlspace-skills");
        assert!(
            input["mcp_note"]
                .as_str()
                .unwrap()
                .contains("list_skills and read_skill")
        );
        // The mock has no POST /v1/agents route and would reject any mutation of the saved Agent.
    }
    cloud_skill(&f, &owner, "workspace", "fallback").await;
    mock.remote.lock().unwrap().fail_skill_upload = true;
    let (_, delivery) = dispatch(&f, agent).await;
    to_state(&f, delivery, "running").await;
    let mappings: i64 = sqlx::query_scalar("SELECT count(*) FROM cloud_skill_mappings WHERE machine_id=$1 AND provider_kind='anthropic_managed'")
        .bind(machine).fetch_one(&pool).await.unwrap();
    assert_eq!(mappings, 3);
    let remote = mock.remote.lock().unwrap();
    assert_eq!(remote.skill_uploads.len(), 4);
    assert_eq!(remote.creates[2]["resources"].as_array().unwrap().len(), 3);
    assert!(
        remote.creates[2]["resources"]
            .to_string()
            .contains("/workspace/shared/")
    );
    assert_eq!(
        remote
            .posts
            .iter()
            .filter(|post| post.as_str() == "user.message")
            .count(),
        3
    );
}

#[tokio::test]
async fn cloud_anthropic_binding_resources_leave_room_only_for_a_whole_skill_package() {
    use crate::{cloud::cloud_skill, cloud_runtime::to_state};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start(Some(&pool)).await;
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(mock.driver())).await;
    let (_, agent, _) = register(&f, &owner).await;
    let mut selected = binding();
    let resources = selected["binding"]["resources"].as_array_mut().unwrap();
    resources
        .extend((0..498).map(|i| json!({"type":"file","file_id":format!("file_existing_{i}")})));
    let user_resource_count = resources.len();
    expect(
        call(
            &f.app,
            Method::PUT,
            &binding_path(&f, agent),
            selected,
            Some(&owner),
        )
        .await,
        S::OK,
    )
    .await;

    cloud_skill(&f, &owner, "workspace", "a-too-large").await;
    expect(
        call(&f.app, Method::POST, &format!("{}/workspaces/{}/skills", org(&f), f.scope.workspace_id),
            json!({"scope":"workspace","files":[{"path":"SKILL.md","content":"---\nname: b-one-file\ndescription: Fits the remaining slot\n---\n# One file\n"}]}), Some(&owner)).await,
        S::CREATED,
    ).await;
    let (_, delivery) = dispatch(&f, agent).await;
    to_state(&f, delivery, "running").await;

    let remote = mock.remote.lock().unwrap();
    assert_eq!(user_resource_count, 499);
    let resources = remote.creates[0]["resources"].as_array().unwrap();
    assert_eq!(resources.len(), 500);
    assert_eq!(resources[498]["file_id"], "file_existing_497");
    assert_eq!(
        resources[499],
        json!({"type":"file","file_id":"file_1","mount_path":"/owlspace-skills/workspace/b-one-file/SKILL.md"})
    );
    assert_eq!(remote.skill_uploads.len(), 1);
    assert!(remote.skill_uploads[0].contains("name: b-one-file"));
}
