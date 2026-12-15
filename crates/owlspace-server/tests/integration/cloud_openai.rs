use std::{
    collections::{BTreeMap, HashMap},
    io::Read as _,
    sync::{Arc, Mutex, MutexGuard},
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use owlspace_server::{
    cloud_agents::{
        CloudAgentDriver, CloudDriverError, CloudTurnSubmit, ContextCreateAttempt,
        ContextCreateRequest, DecryptedCloudConnection, OpenAiAgentsDriver, RemoteContextRef,
        RemoteRunHandle, RemoteRunState, SubmissionMode, TurnSubmitAttempt,
    },
    config::SecretValue,
    dispatch::Availability,
    kanban::{Card, Category},
};
use owlspace_types::cloud_agents::{CloudAgentBinding, CloudProviderKind};
use ring::hmac;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::{net::TcpListener, sync::Notify, task::JoinHandle};
use tower::ServiceExt;
use url::{Url, form_urlencoded};
use uuid::Uuid;

use crate::{
    cloud::{cloud_skill, fixture, multipart_file, org, owner_dm, verified_agent},
    cloud_runtime::to_state,
    common::{
        self,
        auth::{Browser, ORIGIN, call, expect},
    },
    kanban::{Fixture, human, rev},
};

const AGENT: &str = "agent_work";
const TEMPLATE: &str = "envtemplate_dev";
const VAULT: &str = "vault_work";
const SESSION: &str = "sess_card";
const WORK_TURN: &str = "turn_work";
const OLD_TURN: &str = "turn_old";

struct Mock {
    endpoint: Url,
    state: Arc<Mutex<Provider>>,
    task: JoinHandle<()>,
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Mock {
    async fn start() -> Self {
        let state = Arc::new(Mutex::new(Provider {
            mcp_url: format!("{ORIGIN}/api/mcp/"),
            has_template: true,
            has_vault: true,
            session_status: "idle",
            ..Provider::default()
        }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let app = Router::new()
            .fallback(serve_provider)
            .with_state(state.clone());
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self {
            endpoint,
            state,
            task,
        }
    }

    fn driver(&self) -> OpenAiAgentsDriver {
        OpenAiAgentsDriver::with_test_base_url(self.endpoint.clone()).unwrap()
    }

    fn state(&self) -> MutexGuard<'_, Provider> {
        self.state.lock().unwrap()
    }
}

#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent fixture switches for catalog, faults, and visibility"
)]
struct Provider {
    calls: Vec<(Method, String)>,
    creates: Vec<Value>,
    sessions: Vec<Value>,
    session_list_override: Option<StatusCode>,
    events: Vec<(String, Value)>,
    dedup: HashMap<String, Value>,
    turn: Option<Value>,
    replacement_root: Option<Value>,
    items: Vec<Value>,
    actions: Vec<Value>,
    mcp_url: String,
    has_template: bool,
    has_vault: bool,
    redirect_agents: bool,
    session_status: &'static str,
    lose_create_receipt: bool,
    lose_submit_receipt: bool,
    delay_turn: bool,
    include_history: bool,
    skill_uploads: Vec<String>,
    skill_upload_gate: Option<(Arc<Notify>, Arc<Notify>)>,
    fail_skill_upload: bool,
    distinct_sessions: bool,
}

impl Provider {
    fn publish(&mut self, status: &str) {
        self.delay_turn = false;
        self.turn.as_mut().expect("provider accepted input")["status"] = json!(status);
    }

    fn event_count(&self, kind: &str) -> usize {
        self.events
            .iter()
            .filter(|(_, batch)| batch[0]["type"] == kind)
            .count()
    }
}

fn turn(id: &str, status: &str, subagent: Option<&str>) -> Value {
    json!({"id":id,"object":"agent.session.turn","session_id":SESSION,"subagent_id":subagent,"status":status})
}

fn page(data: &(impl serde::Serialize + ?Sized), last: Option<&str>) -> Value {
    json!({"object":"list","data":data,"has_more":last.is_some(),"last_id":last})
}

async fn serve_provider(State(state): State<Arc<Mutex<Provider>>>, request: Request) -> Response {
    if request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        != Some("Bearer secret-provider-key")
        || request
            .headers()
            .get("openai-beta")
            .and_then(|v| v.to_str().ok())
            != Some("agents=v1")
    {
        return (StatusCode::UNAUTHORIZED, "provider authentication failed").into_response();
    }
    let (parts, body) = request.into_parts();
    let bytes = to_bytes(body, 1024 * 1024).await.unwrap();
    if parts.method == Method::POST && parts.uri.path() == "/v1/skills" {
        let (headers, zip) = multipart_file(&parts.headers, &bytes, "files");
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
        let entries: Vec<_> = zip
            .file_names()
            .map(|name| name.unwrap().into_owned())
            .collect();
        let slug = entries[0].strip_suffix("/SKILL.md").unwrap();
        assert!(headers.contains(&format!("filename=\"{slug}.zip\"")));
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("content-type: application/zip")
        );
        assert_eq!(
            entries,
            [
                format!("{slug}/SKILL.md"),
                format!("{slug}/references/common.md")
            ]
        );
        let mut body = String::new();
        let mut main = zip.by_index(0).unwrap();
        assert_eq!(main.last_modified(), Some(zip::DateTime::default()));
        main.read_to_string(&mut body).unwrap();
        assert!(body.contains(&format!("name: {slug}")));
        if slug == "shared" {
            assert!(body.contains("Scope fixture: workspace"), "{body}");
        }
        let gate = state.lock().unwrap().skill_upload_gate.take();
        if let Some((arrived, resume)) = gate {
            arrived.notify_one();
            resume.notified().await;
        }
        let mut remote = state.lock().unwrap();
        remote.skill_uploads.push(slug.into());
        return if remote.fail_skill_upload {
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        } else {
            Json(json!({"id":format!("skill_{slug}"),"default_version":"1"})).into_response()
        };
    }
    let payload = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    let mut remote = state.lock().unwrap();
    respond(&mut remote, &parts, payload)
}

#[expect(
    clippy::too_many_lines,
    reason = "keep the mock REST route table together"
)]
fn respond(
    remote: &mut Provider,
    request: &axum::http::request::Parts,
    payload: Value,
) -> Response {
    let path = request.uri.path();
    remote
        .calls
        .push((request.method.clone(), request.uri.to_string()));
    let query: BTreeMap<_, _> =
        form_urlencoded::parse(request.uri.query().unwrap_or_default().as_bytes()).collect();
    let after = query.get("after").map(AsRef::as_ref);
    let segments: Vec<_> = path.split('/').skip(1).collect();
    let reply = match (&request.method, segments.as_slice()) {
        (&Method::GET, ["v1", "agents"]) if remote.redirect_agents => {
            return (
                StatusCode::TEMPORARY_REDIRECT,
                [(header::LOCATION, "/redirect-destination")],
            )
                .into_response();
        }
        (&Method::GET, ["v1", "agents"]) => {
            let agent = json!({"id":AGENT,"name":null,"model":"gpt-6","tools":[{"type":"mcp"}]});
            if query.get("limit").is_some_and(|limit| limit == "1") {
                page(&[agent], None)
            } else if after == Some(AGENT) {
                page(
                    &[json!({"id":"agent_other","name":"Second","model":"gpt-6","tools":[]})],
                    None,
                )
            } else {
                assert!(after.is_none());
                page(&[agent], Some(AGENT))
            }
        }
        (&Method::GET, ["v1", "agents", AGENT]) => json!({
            "id":AGENT,"name":null,"tools":[
                {"type":"function","server_url":format!("{ORIGIN}/api/mcp")},
                {"type":"mcp","transport":{"type":"http","server_url":remote.mcp_url}},
            ],
        }),
        (&Method::GET, ["v1", "agents", "environments", "templates"]) => {
            page(&[json!({"id":TEMPLATE,"name":"Dev template"})], None)
        }
        (&Method::GET, ["v1", "agents", "environments", "templates", TEMPLATE])
            if remote.has_template =>
        {
            json!({"id":TEMPLATE})
        }
        (&Method::GET, ["v1", "vaults"]) => page(&[json!({"id":VAULT,"name":"Work vault"})], None),
        (&Method::GET, ["v1", "vaults", VAULT]) if remote.has_vault => json!({"id":VAULT}),
        (&Method::POST, ["v1", "agents", "sessions"]) => {
            if !matches!(
                payload["environment"]["type"].as_str(),
                Some("openai_hosted" | "self_hosted")
            ) {
                return StatusCode::BAD_REQUEST.into_response();
            }
            assert_eq!(payload["agent_id"], AGENT);
            assert!(payload.get("initial_events").is_none());
            assert!(payload.get("input").is_none());
            assert!(request.headers.get("idempotency-key").is_none());
            Uuid::parse_str(
                payload["metadata"]["owlspace_context_key"]
                    .as_str()
                    .unwrap(),
            )
            .unwrap();
            let session_id = if remote.distinct_sessions {
                format!("sess_skill_{}", remote.creates.len())
            } else {
                SESSION.to_owned()
            };
            let session = json!({"id":session_id,"metadata":payload["metadata"]});
            remote.creates.push(payload);
            remote.sessions.push(session.clone());
            if std::mem::take(&mut remote.lose_create_receipt) {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            session
        }
        (&Method::GET, ["v1", "agents", "sessions"]) => {
            if let Some(status) = remote.session_list_override {
                return if status == StatusCode::OK {
                    Json(page(&[] as &[Value], None)).into_response()
                } else {
                    status.into_response()
                };
            }
            assert!(
                query
                    .keys()
                    .all(|key| matches!(key.as_ref(), "limit" | "order" | "after"))
            );
            if remote.sessions.len() > 1 && after.is_none() {
                page(&remote.sessions[..1], Some(SESSION))
            } else if after == Some(SESSION) {
                page(&remote.sessions[1..], None)
            } else {
                page(&remote.sessions, None)
            }
        }
        (&Method::GET, ["v1", "agents", "sessions", session])
            if remote.distinct_sessions && session.starts_with("sess_skill_") =>
        {
            json!({"id":session,"status":"idle","required_actions":[]})
        }
        (&Method::GET, ["v1", "agents", "sessions", session, "turns" | "items"])
            if remote.distinct_sessions && session.starts_with("sess_skill_") =>
        {
            page(&[] as &[Value], None)
        }
        (&Method::GET, ["v1", "agents", "sessions", SESSION]) => json!({
            "id":SESSION,"status":remote.session_status,"required_actions":remote.actions,
        }),
        (&Method::GET, ["v1", "agents", "sessions", SESSION, "turns"]) => {
            let mut turns: Vec<_> = remote.replacement_root.iter().cloned().collect();
            if let Some(turn) = remote.turn.as_ref().filter(|_| !remote.delay_turn) {
                turns.extend([turn_value_for_subagent(), turn.clone()]);
            }
            if remote.include_history {
                turns.push(turn(OLD_TURN, "completed", None));
            }
            page(&turns, None)
        }
        (&Method::GET, ["v1", "agents", "sessions", SESSION, "items"]) => {
            let mut items = if remote.delay_turn {
                Vec::new()
            } else {
                remote.items.clone()
            };
            if remote.include_history {
                items.push(json!({"type":"message","role":"assistant","turn_id":OLD_TURN,"content":[{"type":"output_text","text":"Previous work succeeded"}]}));
            }
            page(&items, None)
        }
        (&Method::GET, ["v1", "agents", "sessions", SESSION, "turns", id, "items"]) => {
            assert_eq!(query.get("order").map(AsRef::as_ref), Some("asc"));
            let items: Vec<_> = remote
                .items
                .iter()
                .rev()
                .filter(|item| item["turn_id"] == *id && !remote.delay_turn)
                .collect();
            page(&items, None)
        }
        (&Method::GET, ["v1", "agents", "sessions", SESSION, "turns", WORK_TURN]) => {
            let Some(turn) = remote.turn.as_ref().filter(|_| !remote.delay_turn) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            turn.clone()
        }
        (&Method::POST, ["v1", "agents", "sessions", session, "events"])
            if *session == SESSION
                || (remote.distinct_sessions && session.starts_with("sess_skill_")) =>
        {
            if remote.distinct_sessions {
                remote.turn = None;
            }
            return events(remote, request, &payload);
        }
        _ => return (StatusCode::NOT_FOUND, "not a published fixture endpoint").into_response(),
    };
    Json(reply).into_response()
}

fn turn_value_for_subagent() -> Value {
    turn("turn_subagent", "completed", Some("subagent_helper"))
}

fn events(
    remote: &mut Provider,
    request: &axum::http::request::Parts,
    payload: &Value,
) -> Response {
    let key = request.headers["idempotency-key"]
        .to_str()
        .unwrap()
        .to_owned();
    let batch = payload["events"].clone();
    remote.events.push((key.clone(), batch.clone()));
    if let Some(prior) = remote.dedup.get(&key) {
        assert_eq!(
            prior, &batch,
            "an idempotent replay must have an identical body"
        );
        return StatusCode::ACCEPTED.into_response();
    }
    remote.dedup.insert(key, batch.clone());
    match batch[0]["type"].as_str().unwrap() {
        "agent.session.input.message" => {
            assert!(remote.turn.is_none(), "only one work turn is expected");
            assert_eq!(batch[0]["input"][0]["role"], "user");
            remote.turn = Some(turn(WORK_TURN, "in_progress", None));
            remote.items.push(json!({"id":"item_work", "type":"message", "role":"user", "turn_id":WORK_TURN, "content":batch[0]["input"][0]["content"]}));
            if std::mem::take(&mut remote.lose_submit_receipt) {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
        }
        "agent.session.input.mcp_approval_request_result" => {
            for event in batch.as_array().unwrap() {
                assert_eq!(
                    event["response"],
                    json!({"type":"mcp_tool_call","decision":"approve"})
                );
                assert!(
                    remote
                        .actions
                        .iter()
                        .any(|action| action["request_id"] == event["request_id"])
                );
            }
            remote.actions.clear();
            remote.publish("in_progress");
            remote.session_status = "in_progress";
        }
        "agent.session.input.cancel" => {
            assert_eq!(batch, json!([{"type":"agent.session.input.cancel"}]));
        }
        _ => panic!("unexpected provider event"),
    }
    StatusCode::ACCEPTED.into_response()
}

fn binding(environment: &Value) -> Value {
    json!({"binding":{"provider_kind":"openai_agents","remote_agent_id":AGENT,"environment":environment,"vault_ids":[VAULT]}})
}

fn template() -> Value {
    json!({"type":"template","environment_template_id":TEMPLATE,"override":{"container_size":"small","desktop_enabled":true}})
}

fn approval(id: &str) -> Value {
    json!({"type":"mcp_approval_request","request_id":id,"turn_id":WORK_TURN,"request":{"type":"mcp_tool_call"}})
}

fn conn() -> DecryptedCloudConnection {
    DecryptedCloudConnection {
        organization_id: Uuid::new_v4(),
        machine_id: Uuid::new_v4(),
        provider_kind: CloudProviderKind::OpenaiAgents,
        base_url: "https://api.openai.com".to_owned(),
        external_scope_id: None,
        api_key: SecretValue::new("secret-provider-key".to_owned()),
    }
}

async fn work(f: &Fixture, agent: Uuid) -> (Card, Uuid) {
    let card = f
        .create(human(f.owner), f.board("OpenAI work").await, "OpenAI work")
        .await;
    let card = f.move_default(&card, Category::Ready).await;
    let delivery = f
        .kanban()
        .dispatch_card(
            f.scope,
            human(f.owner),
            rev(card.id, card.revision),
            agent,
            &format!("openai-{}", card.id),
        )
        .await
        .unwrap()
        .delivery_id
        .unwrap();
    (card, delivery)
}

async fn cancel_card(f: &Fixture, mut card: Card) {
    let (_, revision, _) = f.state(card.id).await;
    (card.revision, card.column_id) = (
        revision,
        sqlx::query_scalar("SELECT column_id FROM cards WHERE id=$1")
            .bind(card.id)
            .fetch_one(&f.pool)
            .await
            .unwrap(),
    );
    f.move_default(&card, Category::Cancelled).await;
}

async fn tick(f: &Fixture) {
    f.jobs.run_due_jobs(None).await.unwrap();
}

async fn due(pool: &PgPool, delivery: Uuid) {
    sqlx::query(
        "UPDATE cloud_delivery_runs SET next_poll_at=statement_timestamp() WHERE delivery_id=$1",
    )
    .bind(delivery)
    .execute(pool)
    .await
    .unwrap();
}

async fn core_state(pool: &PgPool, delivery: Uuid) -> String {
    sqlx::query_scalar("SELECT state FROM deliveries WHERE id=$1")
        .bind(delivery)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn cloud_openai_catalog_and_binding_use_saved_resources() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start().await;
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder.with_cloud_agent_driver(mock.driver())
    })
    .await;
    let body = binding(&template());
    let (machine, agent, _) = verified_agent(&f, &owner, "openai_agents", body.clone()).await;
    let catalog = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{}/cloud/refresh/{machine}", org(&f)),
            Value::Null,
            Some(&owner),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        catalog["catalog"],
        json!({
            "provider_kind":"openai_agents",
            "agents":[{"id":AGENT,"name":null},{"id":"agent_other","name":"Second"}],
            "environment_templates":[{"id":TEMPLATE,"name":"Dev template"}],
            "vaults":[{"id":VAULT,"name":"Work vault"}],
        })
    );
    let path = format!(
        "{}/workspaces/{}/cloud/binding/{agent}",
        org(&f),
        f.scope.workspace_id
    );
    for missing in ["mcp", "template", "vault"] {
        {
            let mut provider = mock.state();
            provider.mcp_url = if missing == "mcp" {
                format!("{ORIGIN}/api/mcp?unexpected=true")
            } else {
                format!("{ORIGIN}/api/mcp/")
            };
            provider.has_template = missing != "template";
            provider.has_vault = missing != "vault";
        }
        let response = call(&f.app, Method::PUT, &path, body.clone(), Some(&owner)).await;
        assert_eq!(
            response.status(),
            StatusCode::BAD_GATEWAY,
            "missing {missing}"
        );
    }
    let response = call(
        &f.app,
        Method::POST,
        &format!("{}/cloud/connections", org(&f)),
        json!({
            "provider_kind":"openai_agents", "name":"Unsafe origin", "base_url":mock.endpoint,
            "api_key":"secret-provider-key", "workspace_ids":[f.scope.workspace_id],
        }),
        Some(&owner),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(
        !mock
            .state()
            .calls
            .iter()
            .any(|(_, uri)| uri.starts_with("/v1/agents/environments?"))
    );
}

#[tokio::test]
async fn cloud_openai_card_waits_for_correlated_turn_auto_approves_and_webhook_wakes_poll() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start().await;
    {
        let mut remote = mock.state();
        remote.delay_turn = true;
        remote.include_history = true;
    }
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder.with_cloud_agent_driver(mock.driver())
    })
    .await;
    let (machine, agent, _) =
        verified_agent(&f, &owner, "openai_agents", binding(&template())).await;
    let (card, delivery) = work(&f, agent).await;
    for _ in 0..8 {
        if !mock.state().creates.is_empty() {
            break;
        }
        tick(&f).await;
    }
    let saved: String = sqlx::query_scalar(
        "SELECT remote_session_id FROM cloud_context_bindings WHERE scope_id=$1",
    )
    .bind(card.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(saved, SESSION);
    assert!(
        mock.state().events.is_empty(),
        "persist the empty session first"
    );
    to_state(&f, delivery, "running").await;
    let (run_id, entry): (Option<String>, String) = sqlx::query_as(
        "SELECT remote_run_id,remote_entry_id FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(delivery)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        run_id.is_none(),
        "provider returned 202 before materializing a turn"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&entry).unwrap()["baseline"],
        OLD_TURN
    );
    due(&pool, delivery).await;
    tick(&f).await;
    assert_ne!(core_state(&pool, delivery).await, "succeeded");
    {
        let mut remote = mock.state();
        assert_eq!(
            remote.creates[0]["environment"],
            json!({"type":"openai_hosted","environment_template_id":TEMPLATE,"container_size":"small","desktop":{"enabled":true}})
        );
        assert_eq!(remote.creates[0]["vault_ids"], json!([VAULT]));
        assert_eq!(remote.events[0].0, format!("{delivery}:1"));
        let message = &remote.events[0].1[0]["input"][0]["content"][0]["text"];
        let input: Value = serde_json::from_str(message.as_str().unwrap()).unwrap();
        assert_eq!(input["card_id"], json!(card.id));
        let baseline_call = remote
            .calls
            .iter()
            .position(|(method, path)| *method == Method::GET && path.contains("/turns?"))
            .unwrap();
        let submit_call = remote
            .calls
            .iter()
            .position(|(method, path)| *method == Method::POST && path.ends_with("/events"))
            .unwrap();
        assert!(baseline_call < submit_call);
        remote.publish("waiting");
        remote.session_status = "requires_action";
        remote.actions = vec![approval("req_2"), approval("req_1")];
    }
    to_state(&f, delivery, "approving").await;
    to_state(&f, delivery, "running").await;
    {
        let mut remote = mock.state();
        assert_eq!(remote.events[1].1[0]["request_id"], "req_1");
        assert_eq!(remote.events[1].1[1]["request_id"], "req_2");
        remote.publish("completed");
        remote.session_status = "idle";
    }
    wake_with_idle_webhook(&f, &owner, machine, delivery).await;
    for _ in 0..3 {
        tick(&f).await;
    }
    assert_eq!(core_state(&pool, delivery).await, "succeeded");
    assert_eq!(mock.state().event_count("agent.session.input.message"), 1);
}

async fn wake_with_idle_webhook(f: &Fixture, owner: &Browser, machine: Uuid, delivery: Uuid) {
    let setup = expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{}/cloud/webhooks/{machine}", org(f)),
            json!({}),
            Some(owner),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let raw = setup["webhook_secret"]
        .as_str()
        .unwrap()
        .strip_prefix("whsec_")
        .unwrap();
    let key = hmac::Key::new(hmac::HMAC_SHA256, &STANDARD.decode(raw).unwrap());
    let body = json!({"type":"agent.session.idle", "data":{"id":SESSION}}).to_string();
    let timestamp = OffsetDateTime::now_utc().unix_timestamp();
    let event_id = "openai-root-idle";
    let signature = STANDARD.encode(hmac::sign(
        &key,
        format!("{event_id}.{timestamp}.{body}").as_bytes(),
    ));
    sqlx::query("UPDATE cloud_delivery_runs SET next_poll_at=statement_timestamp()+interval '1 hour' WHERE delivery_id=$1").bind(delivery).execute(&f.pool).await.unwrap();
    let response = f
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/cloud-agents/webhooks/{machine}"))
                .header("webhook-id", event_id)
                .header("webhook-timestamp", timestamp)
                .header("webhook-signature", format!("v1,{signature}"))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(response.headers().contains_key("x-owlspace-next-wake-at"));
}

#[tokio::test]
async fn cloud_openai_idle_cannot_hide_a_failed_root_turn() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start().await;
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder.with_cloud_agent_driver(mock.driver())
    })
    .await;
    let (_, agent, _) = verified_agent(&f, &owner, "openai_agents", binding(&Value::Null)).await;
    let (_, delivery) = work(&f, agent).await;
    to_state(&f, delivery, "running").await;
    {
        let mut provider = mock.state();
        provider.publish("failed");
        // The session is idle and a newer-listed subagent turn succeeded.
        assert_eq!(provider.session_status, "idle");
        assert_eq!(
            provider.creates[0]["environment"],
            json!({"type":"openai_hosted"})
        );
    }
    to_state(&f, delivery, "failed").await;
    assert_eq!(core_state(&pool, delivery).await, "failed");
}

#[tokio::test]
async fn cloud_openai_uncertain_create_recovers_one_exact_session_but_not_two() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start().await;
    mock.state().lose_create_receipt = true;
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder.with_cloud_agent_driver(mock.driver())
    })
    .await;
    let (_, agent, _) = verified_agent(&f, &owner, "openai_agents", binding(&json!({"type":"self_hosted","workspace_directory":"/project","capability_directories":["/tools"]}))).await;
    let (card, delivery) = work(&f, agent).await;
    for _ in 0..8 {
        if !mock.state().creates.is_empty() {
            break;
        }
        tick(&f).await;
    }
    {
        let mut remote = mock.state();
        assert_eq!(remote.creates.len(), 1);
        assert_eq!(
            remote.creates[0]["environment"],
            json!({"type":"self_hosted","workspace_directory":"/project","capability_directories":["/tools"]})
        );
        let mut duplicate = remote.sessions[0].clone();
        duplicate["id"] = json!("sess_duplicate");
        remote.sessions.push(duplicate);
    }
    let binding: CloudAgentBinding =
        serde_json::from_value(binding(&Value::Null)["binding"].clone()).unwrap();
    let request = |key| ContextCreateRequest {
        binding: &binding,
        key,
        mode: SubmissionMode::RecoverOnly,
        attempt_mode: ContextCreateAttempt::RecoverUncertain,
        skills: &[],
    };
    assert_eq!(
        mock.driver()
            .create_context(&conn(), request(Uuid::new_v4()))
            .await,
        Err(CloudDriverError::Unavailable)
    );
    let context_key = Uuid::parse_str(
        mock.state().creates[0]["metadata"]["owlspace_context_key"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        mock.driver()
            .create_context(&conn(), request(context_key))
            .await,
        Err(CloudDriverError::Unavailable)
    );
    due(&pool, delivery).await;
    tick(&f).await;
    {
        let mut remote = mock.state();
        assert_eq!(remote.creates.len(), 1);
        assert_eq!(remote.events, []);
        remote.sessions.pop();
    }
    to_state(&f, delivery, "running").await;
    assert_eq!(mock.state().creates.len(), 1);
    let saved: String = sqlx::query_scalar(
        "SELECT remote_session_id FROM cloud_context_bindings WHERE scope_id=$1",
    )
    .bind(card.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(saved, SESSION);
    mock.state().publish("completed");
    to_state(&f, delivery, "succeeded").await;
}

#[tokio::test]
async fn cloud_openai_core_cancel_waits_for_the_root_turn_to_stop() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start().await;
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder.with_cloud_agent_driver(mock.driver())
    })
    .await;
    let (_, agent, _) = verified_agent(&f, &owner, "openai_agents", binding(&Value::Null)).await;
    let (card, delivery) = work(&f, agent).await;
    to_state(&f, delivery, "running").await;
    cancel_card(&f, card).await;
    to_state(&f, delivery, "stopping").await;
    due(&pool, delivery).await;
    tick(&f).await;
    assert_eq!(mock.state().event_count("agent.session.input.cancel"), 1);
    let stopped: bool = sqlx::query_scalar(
        "SELECT stop_confirmed_at IS NOT NULL FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(delivery)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!stopped, "202 accepted is not turn cancellation");
    mock.state().publish("cancelled");
    to_state(&f, delivery, "settling_failure").await;
    let stopped: bool = sqlx::query_scalar(
        "SELECT stop_confirmed_at IS NOT NULL FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(delivery)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(stopped);
    assert_eq!(mock.state().event_count("agent.session.input.cancel"), 1);
}

#[tokio::test]
async fn cloud_openai_event_replay_recovers_without_posting_in_recover_only() {
    let mock = Mock::start().await;
    let driver = mock.driver();
    let conn = conn();
    let context = RemoteContextRef::Session(SESSION.to_owned());
    let config: CloudAgentBinding =
        serde_json::from_value(binding(&Value::Null)["binding"].clone()).unwrap();
    let input = json!({"input":"same input"});
    let request = |key, mode, attempt_mode| CloudTurnSubmit {
        binding: &config,
        submission_key: key,
        mode,
        attempt_mode,
        input: &input,
        a13n_skill_override: None,
    };
    let fresh = TurnSubmitAttempt::Fresh;
    let uncertain = TurnSubmitAttempt::RecoverUncertain;
    let submit = SubmissionMode::StartOrRecover;
    let recover = SubmissionMode::RecoverOnly;
    assert_eq!(
        driver
            .submit_turn(&conn, Some(&context), request("absent", recover, uncertain))
            .await
            .err(),
        Some(CloudDriverError::Unavailable)
    );
    {
        let mut remote = mock.state();
        remote.delay_turn = true;
        remote.lose_submit_receipt = true;
    }
    assert_eq!(
        driver
            .submit_turn(&conn, Some(&context), request("delivery:1", submit, fresh))
            .await
            .err(),
        Some(CloudDriverError::Unavailable)
    );
    let queued = driver
        .submit_turn(
            &conn,
            Some(&context),
            request("delivery:1", submit, uncertain),
        )
        .await
        .unwrap();
    assert!(queued.run_ref.is_none());
    mock.state().publish("in_progress");
    let recovered = driver
        .submit_turn(
            &conn,
            Some(&context),
            request("delivery:1", recover, uncertain),
        )
        .await
        .unwrap();
    assert_eq!(recovered.run_ref.as_deref(), Some(WORK_TURN));
    let handle = RemoteRunHandle {
        context_ref: recovered.context_ref,
        run_ref: recovered.run_ref,
        entry_ref: recovered.entry_ref,
    };
    {
        let mut remote = mock.state();
        remote.actions = vec![
            approval("yes"),
            json!({"type":"function_call","turn_id":WORK_TURN}),
        ];
        remote.session_status = "requires_action";
    }
    assert!(matches!(
        driver.observe_run(&conn, &handle).await.unwrap().state,
        RemoteRunState::Intervention { .. }
    ));
    driver
        .approve_pending(&conn, &handle, &vec!["yes".to_owned()], recover)
        .await
        .unwrap();
    assert_eq!(mock.state().event_count("agent.session.input.message"), 2);
    assert_eq!(mock.state().events.len(), 2);
    mock.state().actions = vec![approval("yes")];
    let pending = vec!["yes".to_owned()];
    for _ in 0..2 {
        driver
            .approve_pending(&conn, &handle, &pending, submit)
            .await
            .unwrap();
    }
    assert_eq!(
        mock.state()
            .event_count("agent.session.input.mcp_approval_request_result"),
        1
    );
}

#[tokio::test]
async fn cloud_openai_rejects_a_marker_steered_into_a_foreign_turn() {
    let mock = Mock::start().await;
    let driver = mock.driver();
    let conn = conn();
    let context = RemoteContextRef::Session(SESSION.to_owned());
    let config: CloudAgentBinding =
        serde_json::from_value(binding(&Value::Null)["binding"].clone()).unwrap();
    let request = |mode, attempt_mode| CloudTurnSubmit {
        binding: &config,
        submission_key: "delivery:1",
        mode,
        attempt_mode,
        input: &Value::Null,
        a13n_skill_override: None,
    };
    mock.state().delay_turn = true;
    let receipt = driver
        .submit_turn(
            &conn,
            Some(&context),
            request(SubmissionMode::StartOrRecover, TurnSubmitAttempt::Fresh),
        )
        .await
        .unwrap();
    let handle = RemoteRunHandle {
        context_ref: receipt.context_ref,
        run_ref: receipt.run_ref,
        entry_ref: receipt.entry_ref,
    };
    {
        let mut remote = mock.state();
        remote.items.push(
            json!({"id":"somebody-else", "type":"message", "role":"user", "turn_id":WORK_TURN,
            "content":[{"type":"input_text","text":"This distinct message opened the root."}]}),
        );
        remote.publish("completed");
    }
    assert_eq!(
        driver.observe_run(&conn, &handle).await.err(),
        Some(CloudDriverError::Unavailable)
    );
    assert_eq!(
        driver.request_stop(&conn, &handle).await.err(),
        Some(CloudDriverError::Unavailable)
    );
    assert_eq!(
        driver
            .submit_turn(
                &conn,
                Some(&context),
                request(
                    SubmissionMode::RecoverOnly,
                    TurnSubmitAttempt::RecoverUncertain
                )
            )
            .await
            .err(),
        Some(CloudDriverError::Unavailable)
    );
    assert_eq!(mock.state().events.len(), 1);
}

#[tokio::test]
async fn cloud_openai_http_probe_keeps_auth_on_the_configured_origin() {
    let mock = Mock::start().await;
    let driver = mock.driver();
    let mut conn = conn();
    assert_eq!(driver.check_health(&conn).await, Availability::Available);
    conn.api_key = SecretValue::new("wrong-test-key".to_owned());
    assert!(matches!(
        driver.check_health(&conn).await,
        Availability::Unavailable(_)
    ));
    conn.api_key = SecretValue::new("secret-provider-key".to_owned());
    mock.state().redirect_agents = true;
    assert!(matches!(
        driver.check_health(&conn).await,
        Availability::Unavailable(_)
    ));
    assert!(
        !mock
            .state()
            .calls
            .iter()
            .any(|(_, path)| path == "/redirect-destination")
    );
}

#[tokio::test]
async fn cloud_openai_lost_create_receipt_does_not_retry_post_on_empty_or_denied_listing() {
    let mock = Mock::start().await;
    let driver = mock.driver();
    let conn = conn();
    let binding = serde_json::from_value(binding(&Value::Null)["binding"].clone()).unwrap();
    let key = Uuid::new_v4();
    let request = |attempt_mode, mode| ContextCreateRequest {
        binding: &binding,
        key,
        mode,
        attempt_mode,
        skills: &[],
    };
    mock.state().lose_create_receipt = true;
    let start = SubmissionMode::StartOrRecover;
    let uncertain = ContextCreateAttempt::RecoverUncertain;
    assert_eq!(
        driver
            .create_context(&conn, request(ContextCreateAttempt::Fresh, start))
            .await,
        Err(CloudDriverError::Unavailable)
    );
    for status in [StatusCode::OK, StatusCode::FORBIDDEN] {
        mock.state().session_list_override = Some(status);
        for mode in [start, SubmissionMode::RecoverOnly] {
            assert_eq!(
                driver.create_context(&conn, request(uncertain, mode)).await,
                Err(CloudDriverError::Unavailable)
            );
        }
        assert_eq!(mock.state().creates.len(), 1);
    }
    mock.state().session_list_override = None;
    assert_eq!(
        driver
            .create_context(&conn, request(uncertain, start))
            .await,
        Ok(RemoteContextRef::Session(SESSION.to_owned()))
    );
    assert_eq!(mock.state().creates.len(), 1);
}

#[tokio::test]
async fn cloud_openai_approval_refuses_missing_and_foreign_turn_ids_and_rechecks_the_active_root() {
    let mock = Mock::start().await;
    let driver = mock.driver();
    let conn = conn();
    let context = RemoteContextRef::Session(SESSION.to_owned());
    let binding = serde_json::from_value(binding(&Value::Null)["binding"].clone()).unwrap();
    let start = SubmissionMode::StartOrRecover;
    mock.state().delay_turn = true;
    let receipt = driver
        .submit_turn(
            &conn,
            Some(&context),
            CloudTurnSubmit {
                binding: &binding,
                submission_key: "delivery:1",
                mode: start,
                attempt_mode: TurnSubmitAttempt::Fresh,
                input: &Value::Null,
                a13n_skill_override: None,
            },
        )
        .await
        .unwrap();
    assert!(
        receipt.run_ref.is_none(),
        "prove the delayed receipt is resolved by its entry"
    );
    let handle = RemoteRunHandle {
        context_ref: context,
        run_ref: None,
        entry_ref: receipt.entry_ref,
    };
    {
        let mut remote = mock.state();
        remote.publish("waiting");
        remote.session_status = "requires_action";
    }
    let pending = vec!["requested".to_owned(), "other".to_owned()];
    for turn_id in [Value::Null, json!("turn_foreign")] {
        let mut invalid = approval("other");
        if turn_id.is_null() {
            invalid.as_object_mut().unwrap().remove("turn_id");
        } else {
            invalid["turn_id"] = turn_id;
        }
        mock.state().actions = vec![approval("requested"), invalid];
        assert_eq!(
            driver.observe_run(&conn, &handle).await.err(),
            Some(CloudDriverError::Unavailable)
        );
        assert_eq!(
            driver
                .approve_pending(&conn, &handle, &pending, start)
                .await
                .err(),
            Some(CloudDriverError::Unavailable)
        );
        assert_eq!(
            mock.state()
                .event_count("agent.session.input.mcp_approval_request_result"),
            0
        );
    }
    mock.state().actions = vec![approval("requested")];
    let RemoteRunState::AwaitingApproval { pending_approvals } =
        driver.observe_run(&conn, &handle).await.unwrap().state
    else {
        panic!("the current root requested a valid approval");
    };
    assert_eq!(pending_approvals, ["requested"]);
    {
        let mut remote = mock.state();
        remote.replacement_root = Some(turn("turn_replacement", "waiting", None));
        // Deliberately leave the old action snapshot visible while the root changes.
    }
    assert_eq!(
        driver
            .approve_pending(&conn, &handle, &pending_approvals, start)
            .await
            .err(),
        Some(CloudDriverError::Unavailable)
    );
    assert_eq!(
        mock.state()
            .event_count("agent.session.input.mcp_approval_request_result"),
        0
    );
}

#[tokio::test]
async fn cloud_openai_cancel_recovers_the_late_turn_after_a_lost_event_receipt() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start().await;
    {
        let mut remote = mock.state();
        remote.delay_turn = true;
        remote.lose_submit_receipt = true;
    }
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder.with_cloud_agent_driver(mock.driver())
    })
    .await;
    let (_, agent, _) = verified_agent(&f, &owner, "openai_agents", binding(&Value::Null)).await;
    let (card, delivery) = work(&f, agent).await;
    for _ in 0..8 {
        if !mock.state().events.is_empty() {
            break;
        }
        tick(&f).await;
    }
    assert_eq!(mock.state().event_count("agent.session.input.message"), 1);
    cancel_card(&f, card).await;
    due(&pool, delivery).await;
    tick(&f).await;
    let (state, stopped, entry): (String, bool, Option<String>) = sqlx::query_as(
        "SELECT state, stop_confirmed_at IS NOT NULL, remote_entry_id FROM cloud_delivery_runs WHERE delivery_id=$1",
    ).bind(delivery).fetch_one(&pool).await.unwrap();
    assert_eq!(
        state, "submitting",
        "a missing input marker is not proof of no work"
    );
    assert!(!stopped);
    assert!(entry.is_none());
    let context_only = RemoteRunHandle {
        context_ref: RemoteContextRef::Session(SESSION.to_owned()),
        run_ref: None,
        entry_ref: None,
    };
    assert_eq!(
        mock.driver()
            .request_stop(&conn(), &context_only)
            .await
            .err(),
        Some(CloudDriverError::Unavailable)
    );
    {
        let mut remote = mock.state();
        assert_eq!(remote.session_status, "idle");
        assert_eq!(remote.events.len(), 1);
        remote.publish("in_progress");
        remote.session_status = "in_progress";
    }
    to_state(&f, delivery, "stopping").await;
    due(&pool, delivery).await;
    tick(&f).await;
    assert_eq!(mock.state().event_count("agent.session.input.cancel"), 1);
    mock.state().publish("cancelled");
    to_state(&f, delivery, "settling_failure").await;
    let stopped: bool = sqlx::query_scalar(
        "SELECT stop_confirmed_at IS NOT NULL FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(delivery)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(stopped);
    assert_eq!(mock.state().event_count("agent.session.input.message"), 1);
}

#[tokio::test]
async fn cloud_openai_permanently_unseen_turn_does_not_renew_and_isolates_on_expiry() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start().await;
    mock.state().delay_turn = true;
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder.with_cloud_agent_driver(mock.driver())
    })
    .await;
    let (_, agent, _) = verified_agent(&f, &owner, "openai_agents", binding(&Value::Null)).await;
    let (card, delivery) = work(&f, agent).await;
    to_state(&f, delivery, "running").await;
    let lease: OffsetDateTime = sqlx::query_scalar(
        "UPDATE deliveries SET lease_until=statement_timestamp()+interval '30 seconds' WHERE id=$1 RETURNING lease_until",
    ).bind(delivery).fetch_one(&pool).await.unwrap();
    for _ in 0..3 {
        due(&pool, delivery).await;
        tick(&f).await;
        let after: OffsetDateTime =
            sqlx::query_scalar("SELECT lease_until FROM deliveries WHERE id=$1")
                .bind(delivery)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(
            after, lease,
            "unknown turn identity must not renew the lease"
        );
    }
    let (error, observed): (String, Option<OffsetDateTime>) = sqlx::query_as(
        "SELECT last_error, last_observed_at FROM cloud_delivery_runs WHERE delivery_id=$1",
    )
    .bind(delivery)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(error, "observation_unavailable");
    assert!(observed.is_none());
    sqlx::query(
        "UPDATE deliveries SET lease_until=statement_timestamp()-interval '1 second' WHERE id=$1",
    )
    .bind(delivery)
    .execute(&pool)
    .await
    .unwrap();
    to_state(&f, delivery, "settling_failure").await;
    let isolated: bool = sqlx::query_scalar(
        "SELECT isolated_at IS NOT NULL FROM cloud_context_bindings WHERE scope_id=$1",
    )
    .bind(card.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(isolated);
    assert_eq!(
        mock.state().events.len(),
        1,
        "do not cancel an uncorrelated turn"
    );
}

#[tokio::test]
async fn cloud_openai_native_skills_are_cached_and_personal_stays_out_of_shared_sessions() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start().await;
    mock.state().distinct_sessions = true;
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(mock.driver())).await;
    let (machine, agent, credential) =
        verified_agent(&f, &owner, "openai_agents", binding(&template())).await;
    cloud_skill(&f, &owner, "workspace", "shared").await;
    cloud_skill(&f, &owner, "organization", "shared").await;
    cloud_skill(&f, &owner, "organization", "base").await;
    cloud_skill(&f, &owner, "personal", "mine").await;
    let shared = json!({"type":"skill_reference","skill_id":"skill_shared","version":"1"});
    let organization = json!({"type":"skill_reference","skill_id":"skill_base","version":"1"});
    let private = json!({"type":"skill_reference","skill_id":"skill_mine","version":"1"});

    for i in 0..2 {
        let (_, delivery) = work(&f, agent).await;
        to_state(&f, delivery, "running").await;
        let remote = mock.state();
        assert_eq!(
            remote.creates[i]["environment"]["skills"],
            json!([shared, organization])
        );
        assert_eq!(
            remote.creates[i]["environment"]["environment_template_id"],
            TEMPLATE
        );
        assert_eq!(remote.skill_uploads, ["shared", "base"]);
    }
    let dm = owner_dm(&f, agent).await;
    to_state(&f, dm, "running").await;
    {
        let remote = mock.state();
        assert_eq!(
            remote.creates[2]["environment"]["skills"],
            json!([private, shared, organization])
        );
        assert_eq!(remote.skill_uploads, ["shared", "base", "mine"]);
    }
    cloud_skill(&f, &owner, "workspace", "fallback").await;
    mock.state().fail_skill_upload = true;
    let (_, delivery) = work(&f, agent).await;
    to_state(&f, delivery, "running").await;
    {
        let remote = mock.state();
        assert_eq!(
            remote.creates[3]["environment"]["skills"],
            json!([shared, organization])
        );
        assert_eq!(remote.skill_uploads, ["shared", "base", "mine", "fallback"]);
        assert_eq!(remote.event_count("agent.session.input.message"), 4);
    }
    let mappings: i64 = sqlx::query_scalar("SELECT count(*) FROM cloud_skill_mappings WHERE machine_id=$1 AND provider_kind='openai_agents'")
        .bind(machine).fetch_one(&pool).await.unwrap();
    assert_eq!(mappings, 3);
    let fallback =
        crate::cloud::read_cloud_skill(&f, &credential, "workspace", "fallback", delivery).await;
    assert!(
        fallback["result"].to_string().contains("name: fallback"),
        "{fallback}"
    );
}

#[tokio::test]
async fn cloud_skill_upload_fences_machine_before_connection_and_discards_stale_mapping() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mock = Mock::start().await;
    let (f, owner) = fixture(&url, &pool, |b| b.with_cloud_agent_driver(mock.driver())).await;
    let (machine, agent, _) =
        verified_agent(&f, &owner, "openai_agents", binding(&template())).await;
    cloud_skill(&f, &owner, "workspace", "shared").await;
    let (arrived, resume) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    mock.state().skill_upload_gate = Some((arrived.clone(), resume.clone()));
    let (_, delivery) = work(&f, agent).await;
    tokio::join!(
        async {
            for _ in 0..12 {
                due(&pool, delivery).await;
                f.jobs.run_due_jobs(None).await.unwrap();
                if !mock.state().skill_uploads.is_empty() {
                    return;
                }
            }
            panic!("provider upload was not attempted");
        },
        async {
            tokio::time::timeout(std::time::Duration::from_secs(3), arrived.notified())
                .await
                .expect("provider upload began");
            let mut replace = pool.begin().await.unwrap();
            sqlx::query("SET LOCAL lock_timeout = '1s'")
                .execute(&mut *replace)
                .await
                .unwrap();
            sqlx::query("SELECT id FROM machines WHERE (organization_id,id)=($1,$2) FOR UPDATE")
                .bind(f.scope.organization_id)
                .bind(machine)
                .execute(&mut *replace)
                .await
                .unwrap();
            resume.notify_one();
            crate::feeds::wait_for_lock(
                &pool,
                "SELECT id FROM machines WHERE (organization_id,id)=($1,$2) FOR KEY SHARE",
            )
            .await;
            sqlx::query(
            "UPDATE cloud_service_connections SET configuration_revision=configuration_revision+1
             WHERE (organization_id,machine_id)=($1,$2)",
        )
        .bind(f.scope.organization_id)
        .bind(machine)
        .execute(&mut *replace)
        .await
        .expect("the waiting upload holds no conflicting connection lock");
            replace.commit().await.unwrap();
        }
    );
    assert_eq!(mock.state().skill_uploads, ["shared"]);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM cloud_skill_mappings WHERE machine_id=$1"
        )
        .bind(machine)
        .fetch_one(&pool)
        .await
        .unwrap(),
        0,
    );
}
