use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::State,
    http::{Method, Request, StatusCode as Status, header},
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use owlspace_server::kanban::{Card, Category, links::CardReference};
use ring::hmac;
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio::{net::TcpListener, task::JoinHandle};
use tower::ServiceExt;
use uuid::Uuid;

use crate::{
    cloud::{cloud_skill, fixture, multipart_file, org},
    cloud_runtime::to_state,
    common::{
        self,
        auth::{Browser, call, expect},
    },
    kanban::{Fixture, human, rev},
};

const API_KEY: &str = "a13n_mock_workspace_key";
const SCOPE: &str = "ws_test";
const AGENT: &str = "agt_test";
const REVISION: &str = "agr_default";
const FIRST_RUN: &str = "run_first";
const SUCCESSOR: &str = "run_resumed";
const THREAD: &str = "thr_test";
const ENTRY: &str = "ent_first";
const LATER_RUN: &str = "run_later";
const LATER_ENTRY: &str = "ent_later";
const LABEL: &str = "owlspace.submission";

#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent mock fault switches"
)]
struct Remote {
    traffic: Vec<ProviderRequest>,
    mcp_url: String,
    catalog_fault: CatalogFault,
    redirect_to: Option<String>,
    redirect_hits: usize,
    wait_reason: Option<&'static str>,
    first_status: Option<&'static str>,
    later_status: Option<&'static str>,
    successor_status: Option<&'static str>,
    later_withdrawn: bool,
    lose_receipt: LostReceipt,
    hide_once: Option<&'static str>,
    delay_cancel: bool,
    pinned_skill: bool,
    skill_uploads: Vec<String>,
    fail_skill_upload: bool,
    skill_creates: usize,
}

#[derive(Default, PartialEq, Eq)]
enum CatalogFault {
    #[default]
    None,
    MissingConnection,
    MissingMemory,
    WrongWorkspace,
    ConnectionStatus(&'static str),
    DisabledTemplate,
    EnvironmentStatus(&'static str),
    BrowserStatus(&'static str),
}

#[derive(Default, PartialEq, Eq)]
enum LostReceipt {
    #[default]
    None,
    First,
    Later,
    Resume,
}

struct ProviderRequest {
    method: Method,
    path: String,
    query: BTreeMap<String, String>,
    key: Option<String>,
    body: Value,
}

struct Mock {
    base_url: String,
    state: Arc<Mutex<Remote>>,
    task: JoinHandle<()>,
}

impl Mock {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/a13n", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(Remote::default()));
        let router = Router::new().fallback(provider).with_state(state.clone());
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self {
            base_url,
            state,
            task,
        }
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn provider(State(state): State<Arc<Mutex<Remote>>>, request: Request<Body>) -> Response {
    let (parts, body) = request.into_parts();
    if parts.uri.path() == "/redirect-target" {
        state.lock().unwrap().redirect_hits += 1;
        return Status::OK.into_response();
    }
    assert_eq!(
        parts.headers[header::AUTHORIZATION],
        format!("Bearer {API_KEY}")
    );
    assert!(!parts.headers.contains_key("x-workspace-id"));
    let path = parts.uri.path().strip_prefix("/a13n/api/v1/").unwrap();
    let query = url::form_urlencoded::parse(parts.uri.query().unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    let key = parts
        .headers
        .get("idempotency-key")
        .map(|value| value.to_str().unwrap().to_owned());
    let body = to_bytes(body, 300_000).await.unwrap();
    if parts.method == Method::POST && path == "uploads" {
        let (headers, bytes) = multipart_file(&parts.headers, &body, "file");
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("content-type: application/zip")
        );
        assert!(key.as_ref().unwrap().starts_with("owlspace-skill-"));
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let skill = archive
            .by_index(0)
            .unwrap()
            .name()
            .unwrap()
            .strip_suffix("/SKILL.md")
            .unwrap()
            .to_owned();
        assert!(headers.contains(&format!("filename=\"{skill}.zip\"")));
        let mut remote = state.lock().unwrap();
        remote.skill_uploads.push(skill.clone());
        return if remote.fail_skill_upload {
            Status::INTERNAL_SERVER_ERROR.into_response()
        } else {
            (
                Status::CREATED,
                Json(wire_fixture::<a13n::raw::models::Upload>(
                    json!({"upload_id":format!("upl_{skill}")}),
                )),
            )
                .into_response()
        };
    }
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap()
    };
    let mut remote = state.lock().unwrap();
    remote.traffic.push(ProviderRequest {
        method: parts.method.clone(),
        path: path.into(),
        query,
        key,
        body,
    });
    if let Some(location) = remote.redirect_to.as_ref() {
        return (
            Status::TEMPORARY_REDIRECT,
            [(header::LOCATION, location.as_str())],
        )
            .into_response();
    }
    if parts.method == Method::GET && remote.hide_once == Some(path) {
        remote.hide_once = None;
        return if path == "threads/thr_test/runs" {
            run_page(Vec::new())
        } else {
            page(Vec::new(), None)
        };
    }
    endpoint(&mut remote, &parts, path)
}

#[expect(
    clippy::too_many_lines,
    reason = "keep the mock provider routes together"
)]
fn endpoint(remote: &mut Remote, parts: &axum::http::request::Parts, path: &str) -> Response {
    match path.split('/').collect::<Vec<_>>().as_slice() {
        ["workspaces"] => {
            let id = if remote.catalog_fault == CatalogFault::WrongWorkspace {
                "ws_other"
            } else {
                SCOPE
            };
            page(
                vec![wire_fixture::<a13n::raw::models::Workspace>(
                    json!({"id":id,"name":"Cloud workspace","organization_id":"org_test"}),
                )],
                None,
            )
        }
        ["agents"] => agents(remote),
        ["agents", AGENT] => Json(agent_head(AGENT, REVISION)).into_response(),
        ["agents", AGENT, "revisions"] => {
            assert_eq!(remote.traffic.last().unwrap().query["view"], "compact");
            page(
                vec![
                    revision_summary(AGENT, REVISION, 2),
                    revision_summary(AGENT, "agr_pinned", 1),
                ],
                None,
            )
        }
        ["agents", "agt_second", "revisions"] => {
            page(vec![revision_summary("agt_second", "agr_second", 1)], None)
        }
        ["agents", AGENT, "revisions", revision] => {
            let mut config =
                json!({"model":"test-model","connection_tools":[{"connection_id":"conn_owl"}]});
            if remote.pinned_skill {
                config["skills"] = json!([{"skill_id":"sk_pinned","expose_in_instructions":false}]);
            }
            Json(wire_fixture::<a13n::raw::models::AgentRevision>(json!({
                "id":revision,"agent_id":AGENT,"config":config
            })))
            .into_response()
        }
        ["skills", "sk_pinned"] => Json(wire_fixture::<a13n::raw::models::Skill>(json!({
            "id":"sk_pinned", "name":"collision", "default_revision_id":"skr_pinned"
        })))
        .into_response(),
        ["skills", "sk_pinned", "revisions", "skr_pinned"] => {
            let config = wire_fixture::<a13n::raw::models::SkillManifest>(json!({
                "name":"collision", "source":{"kind":"upload","upload_id":"upl_pinned"}
            }));
            Json(wire_fixture::<a13n::raw::models::SkillRevision>(json!({
                "id":"skr_pinned", "skill_id":"sk_pinned", "config":config
            })))
            .into_response()
        }
        ["skills"] if parts.method == Method::POST => {
            let last = remote.traffic.last().unwrap();
            assert_eq!(last.body["source"]["kind"], "upload");
            let slug = last.body["source"]["upload_id"]
                .as_str()
                .unwrap()
                .strip_prefix("upl_")
                .unwrap();
            remote.skill_creates += 1;
            (Status::CREATED, Json(wire_fixture::<a13n::raw::models::Skill>(json!({
                "id":format!("sk_{slug}"), "name":slug, "default_revision_id":format!("skr_{slug}")
            })))).into_response()
        }
        ["environments"] => page(
            vec![
                resource("environments", "env_main"),
                resource("environments", "env_aux"),
            ],
            None,
        ),
        ["environment-templates"] => {
            page(vec![resource("environment-templates", "tpl_fresh")], None)
        }
        ["browsers"] => page(vec![resource("browsers", "brw_main")], None),
        ["memories"] => page(
            vec![
                resource("memories", "mem_main"),
                resource("memories", "mem_other"),
            ],
            None,
        ),
        ["connections"] => page(
            vec![
                connection(remote, Some("catalog-payload-secret")),
                wire_fixture::<a13n::raw::models::Connection>(
                    json!({"id":"conn_other", "name":"Other", "type":"connector", "config":{"app":"test","actions":[]}}),
                ),
            ],
            None,
        ),
        ["memories", _] if remote.catalog_fault == CatalogFault::MissingMemory => {
            (Status::NOT_FOUND, "provider-memory-secret").into_response()
        }
        [
            collection @ ("environments" | "environment-templates" | "browsers" | "memories"),
            id,
        ] => resource_detail(&remote.catalog_fault, collection, id),
        ["connections", "conn_owl"] if remote.catalog_fault == CatalogFault::MissingConnection => {
            (Status::NOT_FOUND, "provider-response-secret").into_response()
        }
        ["connections", "conn_owl"] => Json(connection(remote, None)).into_response(),
        ["threads"] if parts.method == Method::POST => submit(remote, true),
        ["threads", THREAD, "inbox"] if parts.method == Method::POST => submit(remote, false),
        ["threads", THREAD, "inbox", id] if parts.method == Method::DELETE => {
            assert_eq!(*id, LATER_ENTRY);
            assert_eq!(parts.headers[header::IF_MATCH], format!("\"{THREAD}:3\""));
            assert!(remote.later_status.is_none());
            remote.later_withdrawn = true;
            Json(json!({"thread":thread(false), "entry":entry(remote, id), "run":null}))
                .into_response()
        }
        ["threads", THREAD, "inbox", id] => Json(entry(remote, id)).into_response(),
        ["threads", THREAD, "inbox"] => inbox(remote),
        ["threads", THREAD, "runs"] => {
            let mut runs = vec![thread_run(remote, FIRST_RUN, 1)];
            if remote.successor_status.is_some() {
                runs.push(thread_run(remote, SUCCESSOR, 2));
            }
            run_page(runs)
        }
        ["threads", THREAD] => (
            [(header::ETAG, format!("\"{THREAD}:3\""))],
            Json(thread(true)),
        )
            .into_response(),
        ["sessions"] => sessions(remote),
        ["threads"] => {
            let last = remote.traffic.last().unwrap();
            assert_eq!(last.query["session_id"], "ses_test");
            assert_eq!(last.query["origin"], "new");
            page(vec![thread(false)], None)
        }
        ["runs", id] => Json(run(remote, id)).into_response(),
        ["runs", FIRST_RUN, "resume"] => resume(remote),
        ["runs", id, "cancel"] => cancel(remote, id),
        _ => panic!("unexpected request {} {path}", parts.method),
    }
}

fn inbox(remote: &Remote) -> Response {
    let request = remote.traffic.last().unwrap();
    assert_eq!(request.query["view"], "detailed");
    assert_eq!(request.query["kind"], "message");
    let mut entries = vec![entry(remote, ENTRY)];
    if remote
        .traffic
        .iter()
        .any(|item| item.path == "threads/thr_test/inbox" && item.method == Method::POST)
    {
        entries.push(entry(remote, LATER_ENTRY));
    }
    page(entries, None)
}

fn sessions(remote: &Remote) -> Response {
    let last = remote.traffic.last().unwrap();
    assert_eq!(last.query["application"], "owlspace");
    let submission = remote
        .traffic
        .iter()
        .find(|item| item.method == Method::POST && item.path == "threads");
    let sessions = submission.map(|item| {
        let labels = &item.body["session"]["labels"];
        assert_eq!(
            last.query["label"],
            format!("{LABEL}:{}", labels[LABEL].as_str().unwrap())
        );
        wire_fixture::<a13n::raw::models::SessionView>(
            json!({"id":"ses_test", "labels":labels,"workspace_id":SCOPE}),
        )
    });
    page(sessions.into_iter().collect(), None)
}

fn page(items: Vec<Value>, next_cursor: Option<&str>) -> Response {
    Json(json!({"items": Value::Array(items), "next_cursor": next_cursor})).into_response()
}

fn resource_detail(fault: &CatalogFault, collection: &str, id: &str) -> Response {
    let mut item = resource(collection, id);
    match collection {
        "environment-templates" => {
            item["enabled"] = json!(*fault != CatalogFault::DisabledTemplate);
        }
        "environments" => {
            item["status"] = json!(if let CatalogFault::EnvironmentStatus(status) = fault {
                *status
            } else {
                "ready"
            });
        }
        "browsers" => {
            item["status"] = json!(if let CatalogFault::BrowserStatus(status) = fault {
                *status
            } else {
                "ready"
            });
        }
        "memories" => {}
        _ => unreachable!(),
    }
    Json(item).into_response()
}

fn wire_fixture<T: Default + serde::Serialize>(fields: Value) -> Value {
    // Use the SDK's model defaults for fields irrelevant to the scenario, then set the values
    // that represent this test's Service state explicitly.
    let mut body = serde_json::to_value(T::default()).unwrap();
    let Value::Object(fields) = fields else {
        panic!("fixture overrides must be an object");
    };
    body.as_object_mut().unwrap().extend(fields);
    body
}

fn resource(collection: &str, id: &str) -> Value {
    use a13n::raw::models;
    let fields = json!({"id":id,"name":id,"workspace_id":SCOPE});
    match collection {
        "environment-templates" => wire_fixture::<models::Template>(fields),
        "environments" => wire_fixture::<models::EnvironmentView>(fields),
        "browsers" => wire_fixture::<models::Browser>(fields),
        "memories" => wire_fixture::<models::Memory>(fields),
        _ => unreachable!(),
    }
}

fn connection(remote: &Remote, secret: Option<&str>) -> Value {
    wire_fixture::<a13n::raw::models::Connection>(json!({
        "id":"conn_owl","name":"OwlSpace","type":"mcp","enabled":true,"archived":false,
        "status": if let CatalogFault::ConnectionStatus(status) = remote.catalog_fault { status } else { "ready" },
        "config":{"url":remote.mcp_url,"secret":secret},
        "workspace_id":SCOPE,
    }))
}

fn agent_head(id: &str, revision: &str) -> Value {
    wire_fixture::<a13n::raw::models::Agent>(
        json!({"id":id,"name":"Cloud test Agent","description":"Agent description","default_revision_id":revision,"archived_at":null,"workspace_id":SCOPE}),
    )
}

fn revision_summary(agent: &str, id: &str, number: i32) -> Value {
    wire_fixture::<a13n::raw::models::RevisionSummary>(
        json!({"agent_id":agent,"id":id,"number":number,"view":"compact"}),
    )
}

fn thread(detail: bool) -> Value {
    use a13n::raw::models;
    let fields = json!({"id":THREAD,"origin":"new","session_id":"ses_test","workspace_id":SCOPE,"version":3});
    if detail {
        wire_fixture::<models::ThreadDetail>(fields)
    } else {
        wire_fixture::<models::ThreadView>(fields)
    }
}

fn thread_run(remote: &Remote, id: &str, number: i32) -> Value {
    let mut item = wire_fixture::<a13n::raw::models::ThreadRunItem>(
        json!({"number":number,"workspace_id":SCOPE,"session_id":"ses_test","agent_id":AGENT}),
    );
    let run = run(remote, id);
    for key in [
        "id",
        "thread_id",
        "status",
        "parent_run_id",
        "trigger",
        "wait_reason",
    ] {
        item[key] = run[key].clone();
    }
    item
}

fn run_page(items: Vec<Value>) -> Response {
    let total = items.len();
    Json(json!({"total":total,"items":Value::Array(items),"next_cursor":null,"previous_cursor":null}))
        .into_response()
}

fn agents(remote: &Remote) -> Response {
    // An absolute-looking value has to stay an opaque query parameter at the original endpoint.
    const CURSOR: &str = "https://other.invalid/agents?opaque=yes";
    let query = &remote.traffic.last().unwrap().query;
    if query["limit"] == "1" {
        return page(vec![agent_head(AGENT, REVISION)], None);
    }
    assert_eq!(query["archived"], "false");
    match query.get("cursor").map(String::as_str) {
        None => page(vec![agent_head(AGENT, REVISION)], Some(CURSOR)),
        Some(CURSOR) => page(vec![agent_head("agt_second", "agr_second")], None),
        other => panic!("unexpected cursor {other:?}"),
    }
}

fn entry(remote: &Remote, id: &str) -> Value {
    let (path, assigned_run_id) = match id {
        ENTRY => ("threads", remote.first_status.map(|_| FIRST_RUN)),
        LATER_ENTRY => (
            "threads/thr_test/inbox",
            remote.later_status.map(|_| LATER_RUN),
        ),
        _ => panic!("unexpected inbox entry {id}"),
    };
    let post = remote
        .traffic
        .iter()
        .find(|item| item.method == Method::POST && item.path == path)
        .unwrap();
    wire_fixture::<a13n::raw::models::EntryView>(json!({
        "id":id, "thread_id":THREAD, "assigned_run_id":assigned_run_id, "options":post.body["options"],
        "principal_id":"prn_test", "kind":"message", "delivery":"queue",
        "status": if id == LATER_ENTRY && remote.later_withdrawn { "withdrawn" }
                 else if assigned_run_id.is_some() { "assigned" } else { "pending" },
    }))
}

fn submit(remote: &mut Remote, first: bool) -> Response {
    let post = remote.traffic.last().unwrap();
    assert!(post.key.is_some());
    let (entry_id, run) = if first {
        assert_eq!(post.body["session"]["origin"]["application"], "owlspace");
        assert_eq!(
            post.body["session"]["origin"]["external_id"],
            json!(post.key)
        );
        assert_eq!(
            post.body["session"]["labels"][LABEL],
            post.body["options"]["labels"][LABEL]
        );
        assert!(post.body["session"]["labels"][LABEL].as_str().is_some());
        remote.first_status.get_or_insert("accepted");
        if remote.lose_receipt == LostReceipt::First {
            remote.lose_receipt = LostReceipt::None;
            return (Status::BAD_GATEWAY, "provider-submission-secret").into_response();
        }
        (ENTRY, run(remote, FIRST_RUN))
    } else {
        if remote.lose_receipt == LostReceipt::Later {
            remote.lose_receipt = LostReceipt::None;
            return (Status::BAD_GATEWAY, "provider-message-secret").into_response();
        }
        (LATER_ENTRY, Value::Null)
    };
    (
        Status::CREATED,
        Json(json!({"thread":thread(false), "entry":entry(remote, entry_id), "run":run})),
    )
        .into_response()
}

fn run(remote: &Remote, id: &str) -> Value {
    let (status, trigger, parent) = match id {
        FIRST_RUN => (remote.first_status.unwrap(), "input", None),
        SUCCESSOR => (remote.successor_status.unwrap(), "resume", Some(FIRST_RUN)),
        LATER_RUN => (remote.later_status.unwrap(), "queued", Some(SUCCESSOR)),
        _ => panic!("unexpected run {id}"),
    };
    let waiting = status == "waiting";
    let pending = match remote.wait_reason.filter(|_| waiting) {
        Some("approval") => json!({"approvals":[
            {"tool_call_id":"approval-z", "tool_name":"write", "arguments":{}},
            {"tool_call_id":"approval-a", "tool_name":"write", "arguments":{}}
        ], "calls":[]}),
        Some("call") => {
            json!({"approvals":[],"calls":[{"tool_call_id":"call-1","tool_name":"ask","arguments":{}}]})
        }
        _ => Value::Null,
    };
    // Keep the effective environment in the response so the SDK decodes it in RunOptions.
    let source = if id == LATER_RUN { LATER_ENTRY } else { ENTRY };
    let options = &entry(remote, source)["options"];
    wire_fixture::<a13n::raw::models::RunView>(json!({
        "id":id,"thread_id":THREAD,"status":status,"parent_run_id":parent,"trigger":trigger,
        "agent_id":AGENT,"workspace_id":SCOPE,"session_id":"ses_test","principal_id":"prn_test",
        "wait_reason":remote.wait_reason.filter(|_| waiting),"pending":pending,
        "output":(status == "completed").then_some("Completed by mock A13N"),"options":options,
    }))
}

fn resume(remote: &mut Remote) -> Response {
    let request = remote.traffic.last().unwrap();
    assert!(
        request
            .key
            .as_ref()
            .unwrap()
            .starts_with("owlspace-resume-")
    );
    assert_eq!(
        request.body,
        json!({"approvals":{"approval-a":{"action":"approve"},"approval-z":{"action":"approve"}},"calls":{}})
    );
    assert_eq!(remote.first_status, Some("waiting"));
    remote.successor_status = Some("accepted");
    if remote.lose_receipt == LostReceipt::Resume {
        remote.lose_receipt = LostReceipt::None;
        return (Status::BAD_GATEWAY, "provider-resume-secret").into_response();
    }
    (Status::CREATED, Json(run(remote, SUCCESSOR))).into_response()
}

fn cancel(remote: &mut Remote, id: &str) -> Response {
    let status = match id {
        FIRST_RUN => &mut remote.first_status,
        SUCCESSOR => &mut remote.successor_status,
        LATER_RUN => &mut remote.later_status,
        _ => panic!("unexpected cancellation {id}"),
    };
    if matches!(
        *status,
        Some("waiting" | "completed" | "failed" | "cancelled")
    ) {
        return (Status::CONFLICT, "provider-cancel-secret").into_response();
    }
    if !std::mem::take(&mut remote.delay_cancel) {
        *status = Some("cancelled");
    }
    Json(run(remote, id)).into_response()
}

fn workspace(f: &Fixture) -> String {
    format!("{}/workspaces/{}", org(f), f.scope.workspace_id)
}

fn binding() -> Value {
    json!({"binding":{
        "provider_kind":"a13n_service", "remote_agent_id":AGENT,
        "environment":{"mode":"run_fresh", "template_id":"tpl_fresh"},
        "extra_environment_mounts":[{"name":"code", "environment_id":"env_aux", "working_directory":"/work"}],
        "browser_ids":["brw_main"], "memory_mounts":[
            {"name":"global", "memory_id":"mem_main", "access":"read"},
            {"name":"project", "memory_id":"mem_other", "access":"write", "recall":false}
        ],
    }})
}

async fn configure(f: &Fixture, owner: &Browser, mock: &Mock) -> (Uuid, Uuid) {
    let (machine, agent, _) = configure_with_credential(f, owner, mock).await;
    (machine, agent)
}

async fn configure_with_credential(
    f: &Fixture,
    owner: &Browser,
    mock: &Mock,
) -> (Uuid, Uuid, String) {
    let connection = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{}/cloud/connections", org(f)),
            json!({
                "provider_kind":"a13n_service", "base_url":mock.base_url, "external_scope_id":SCOPE,
                "name":"A13N mock", "api_key":API_KEY, "workspace_ids":[f.scope.workspace_id],
            }),
            Some(owner),
        )
        .await,
        Status::CREATED,
    )
    .await;
    assert!(!connection.to_string().contains(API_KEY));
    let machine: Uuid = serde_json::from_value(connection["machine_id"].clone()).unwrap();
    let agent = Uuid::new_v4();
    let issued = expect(call(&f.app, Method::POST, &format!("{}/cloud/agents", workspace(f)), json!({
        "machine_id":machine,"agent_id":agent,"name":"A13N Agent","permissions":["read","write","dispatch"],
    }), Some(owner)).await, Status::CREATED).await;
    issued["mcp_url"]
        .as_str()
        .unwrap()
        .clone_into(&mut mock.state.lock().unwrap().mcp_url);
    let catalog = refresh(f, owner, machine, Status::OK).await;
    let catalog = &catalog["catalog"];
    assert_eq!(catalog["provider_kind"], "a13n_service");
    assert_eq!(
        catalog["agents"][0]["revisions"][0],
        json!({"id":REVISION,"name":"Revision 2"})
    );
    assert_eq!(catalog["agents"][1]["id"], "agt_second");
    for (kind, count) in [
        ("environments", 2),
        ("environment_templates", 1),
        ("browsers", 1),
        ("memories", 2),
        ("connections", 1),
    ] {
        assert_eq!(catalog[kind].as_array().unwrap().len(), count, "{kind}");
    }
    assert_eq!(
        catalog["connections"][0],
        json!({"id":"conn_owl", "name":"OwlSpace"})
    );
    (
        machine,
        agent,
        issued["credential"].as_str().unwrap().to_owned(),
    )
}

async fn refresh(f: &Fixture, owner: &Browser, machine: Uuid, status: Status) -> Value {
    expect(
        call(
            &f.app,
            Method::POST,
            &format!("{}/cloud/refresh/{machine}", org(f)),
            Value::Null,
            Some(owner),
        )
        .await,
        status,
    )
    .await
}

async fn put_binding(
    f: &Fixture,
    owner: &Browser,
    agent: Uuid,
    body: Value,
    status: Status,
) -> Value {
    expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{}/cloud/binding/{agent}", workspace(f)),
            body,
            Some(owner),
        )
        .await,
        status,
    )
    .await
}

async fn unbind(f: &Fixture, owner: &Browser, agent: Uuid) {
    let response = call(
        &f.app,
        Method::DELETE,
        &format!("{}/cloud/binding/{agent}", workspace(f)),
        Value::Null,
        Some(owner),
    )
    .await;
    assert_eq!(response.status(), Status::NO_CONTENT);
}

async fn new_card(f: &Fixture) -> Card {
    let card = f
        .create(human(f.owner), f.board("A13N work").await, "Work")
        .await;
    f.move_default(&card, Category::Ready).await
}

async fn dispatch(f: &Fixture, card: &Card, agent: Uuid) -> Uuid {
    f.kanban()
        .dispatch_card(
            f.scope,
            human(f.owner),
            rev(card.id, card.revision),
            agent,
            &Uuid::new_v4().to_string(),
        )
        .await
        .unwrap()
        .delivery_id
        .unwrap()
}

async fn terminal(f: &Fixture, id: Uuid) -> (String, Option<String>, Option<String>, bool) {
    sqlx::query_as(
        "SELECT d.state, r.remote_run_id, r.last_error, r.stop_confirmed_at IS NOT NULL
        FROM deliveries d JOIN cloud_delivery_runs r ON r.delivery_id=d.id WHERE d.id=$1",
    )
    .bind(id)
    .fetch_one(&f.pool)
    .await
    .unwrap()
}

async fn tick(f: &Fixture) {
    f.jobs.run_due_jobs(None).await.unwrap();
}

#[tokio::test]
async fn cloud_a13n_catalog_scope_binding_and_redirects() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |b| b).await;
    let mock = Mock::start().await;
    let (machine, agent) = configure(&f, &owner, &mock).await;
    let valid_url = mock.state.lock().unwrap().mcp_url.clone();
    mock.state.lock().unwrap().mcp_url = "https://elsewhere.invalid/api/mcp".into();
    put_binding(&f, &owner, agent, binding(), Status::BAD_GATEWAY).await;
    {
        let mut state = mock.state.lock().unwrap();
        state.mcp_url = valid_url;
        state.catalog_fault = CatalogFault::MissingConnection;
    }
    let response = put_binding(&f, &owner, agent, binding(), Status::BAD_GATEWAY).await;
    assert!(!response.to_string().contains("provider-response-secret"));
    mock.state.lock().unwrap().catalog_fault = CatalogFault::MissingMemory;
    put_binding(&f, &owner, agent, binding(), Status::BAD_GATEWAY).await;
    mock.state.lock().unwrap().catalog_fault = CatalogFault::None;
    let mut pinned = binding();
    pinned["binding"]["revision_id"] = json!("agr_pinned");
    assert!(put_binding(&f, &owner, agent, pinned, Status::OK).await["verified_at"].is_string());
    assert!(
        mock.state
            .lock()
            .unwrap()
            .traffic
            .iter()
            .any(|item| item.path == "agents/agt_test/revisions/agr_pinned")
    );

    mock.state.lock().unwrap().catalog_fault = CatalogFault::WrongWorkspace;
    refresh(&f, &owner, machine, Status::BAD_GATEWAY).await;
    {
        let mut state = mock.state.lock().unwrap();
        state.catalog_fault = CatalogFault::None;
        state.redirect_to = Some(format!(
            "{}/redirect-target",
            mock.base_url
                .strip_suffix("/a13n")
                .unwrap()
                .replace("127.0.0.1", "localhost")
        ));
    }
    refresh(&f, &owner, machine, Status::SERVICE_UNAVAILABLE).await;
    assert_eq!(mock.state.lock().unwrap().redirect_hits, 0);
}

#[tokio::test]
async fn cloud_a13n_card_approval_successor_webhook_and_later_entry() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |b| b).await;
    let mock = Mock::start().await;
    let (machine, agent) = configure(&f, &owner, &mock).await;
    put_binding(&f, &owner, agent, binding(), Status::OK).await;
    let card = new_card(&f).await;
    let id = dispatch(&f, &card, agent).await;
    to_state(&f, id, "running").await;
    {
        let mut remote = mock.state.lock().unwrap();
        let submitted = remote
            .traffic
            .iter()
            .find(|item| item.path == "threads" && item.method == Method::POST)
            .unwrap();
        assert_eq!(submitted.key.as_deref(), Some(format!("{id}:1").as_str()));
        assert_eq!(submitted.body["delivery"], "next_run");
        assert_eq!(submitted.body["agent_id"], AGENT);
        assert!(submitted.body.get("agent_revision_id").is_none());
        assert_eq!(
            submitted.body["environments"],
            json!([{"name":"code","environment_id":"env_aux","working_directory":"/work"}])
        );
        assert_eq!(submitted.body["browser_bindings"], json!(["brw_main"]));
        assert_eq!(
            submitted.body["memories"],
            json!([
                {"name":"global","memory_id":"mem_main","access":"read"},
                {"name":"project","memory_id":"mem_other","access":"write","recall":false},
            ])
        );
        assert_eq!(
            submitted.body["options"]["environment"],
            json!({"mode":"fresh", "template_id":"tpl_fresh"})
        );
        assert!(submitted.body["options"].get("overrides").is_none());
        let content = &submitted.body["input"]["content"][0];
        assert_eq!(content["type"], "text");
        let text = content["text"].as_str().unwrap();
        let mut input: Value = serde_json::from_str(text).unwrap();
        assert_eq!(input["card_id"], json!(card.id));
        assert!(input["run_fence"].is_string());
        input.sort_all_objects();
        assert_eq!(text, input.to_string());
        remote.first_status = Some("waiting");
        remote.wait_reason = Some("approval");
    }
    to_state(&f, id, "approving").await;
    to_state(&f, id, "running").await;
    assert_eq!(terminal(&f, id).await.1.as_deref(), Some(SUCCESSOR));
    tick(&f).await;
    mock.state.lock().unwrap().successor_status = Some("completed");
    let setup = expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{}/cloud/webhooks/{machine}", org(&f)),
            json!({}),
            Some(&owner),
        )
        .await,
        Status::OK,
    )
    .await;
    let secret = setup["webhook_secret"].as_str().unwrap();
    let updated = json!({"type":"agent.session.updated"});
    assert_webhook_wake(&f, machine, id, secret, "updated", &updated, true).await;
    assert_webhook_wake(&f, machine, id, secret, "updated", &updated, false).await;
    let completed = json!({"type":"run.completed", "data":{"id":SUCCESSOR,"thread_id":THREAD}});
    assert_webhook_wake(&f, machine, id, secret, "completed", &completed, true).await;
    for _ in 0..4 {
        tick(&f).await;
    }
    assert_eq!(
        terminal(&f, id).await,
        ("succeeded".into(), Some(SUCCESSOR.into()), None, false)
    );

    assert_webhook_wake(&f, machine, id, secret, "after-settlement", &updated, false).await;
    verify_later_entry(&f, &mock, &card, agent).await;
}

async fn dispatch_again(f: &Fixture, card: &Card, agent: Uuid) -> Uuid {
    let updated = f
        .kanban()
        .get_card(f.scope, human(f.owner), CardReference::Id(card.id))
        .await
        .unwrap()
        .card;
    // The provider settled its turn; the human decides how to advance the Card.
    let ready = f.move_default(&updated, Category::Ready).await;
    dispatch(f, &ready, agent).await
}

async fn verify_later_entry(f: &Fixture, mock: &Mock, card: &Card, agent: Uuid) {
    let next = dispatch_again(f, card, agent).await;
    to_state(f, next, "running").await;
    tick(f).await;
    assert!(terminal(f, next).await.1.is_none());
    {
        let mut remote = mock.state.lock().unwrap();
        let message = remote
            .traffic
            .iter()
            .find(|item| item.path == "threads/thr_test/inbox" && item.method == Method::POST)
            .unwrap();
        assert_eq!(message.key.as_deref(), Some(format!("{next}:1").as_str()));
        assert_eq!(
            message.body["options"]["environment"],
            json!({"mode":"fresh", "template_id":"tpl_fresh"})
        );
        for first_only in ["session", "environments", "browser_bindings", "memories"] {
            assert!(message.body.get(first_only).is_none());
        }
        assert!(
            remote
                .traffic
                .iter()
                .any(|item| item.path == "threads/thr_test/inbox/ent_later")
        );
        remote.later_status = Some("completed");
    }
    to_state(f, next, "succeeded").await;
    assert_eq!(terminal(f, next).await.0, "succeeded");
}

async fn assert_webhook_wake(
    f: &Fixture,
    machine: Uuid,
    delivery: Uuid,
    secret: &str,
    webhook_id: &str,
    payload: &Value,
    nudged: bool,
) {
    let key = hmac::Key::new(
        hmac::HMAC_SHA256,
        &STANDARD
            .decode(secret.strip_prefix("whsec_").unwrap())
            .unwrap(),
    );
    let body = payload.to_string();
    let timestamp = OffsetDateTime::now_utc().unix_timestamp();
    let signature = STANDARD.encode(hmac::sign(
        &key,
        format!("{webhook_id}.{timestamp}.{body}").as_bytes(),
    ));
    let later: OffsetDateTime = sqlx::query_scalar("UPDATE cloud_delivery_runs SET next_poll_at=statement_timestamp()+interval '1 hour' WHERE delivery_id=$1 RETURNING next_poll_at")
        .bind(delivery).fetch_one(&f.pool).await.unwrap();
    let response = f
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/api/cloud-agents/webhooks/{machine}"))
                .header("webhook-id", webhook_id)
                .header("webhook-timestamp", timestamp.to_string())
                .header("webhook-signature", format!("v1,{signature}"))
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), Status::NO_CONTENT);
    assert_eq!(
        response.headers().contains_key("x-owlspace-next-wake-at"),
        nudged
    );
    let next: OffsetDateTime =
        sqlx::query_scalar("SELECT next_poll_at FROM cloud_delivery_runs WHERE delivery_id=$1")
            .bind(delivery)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(next < later, nudged);
}

#[tokio::test]
async fn cloud_a13n_external_calls_fail_closed() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |b| b).await;
    let mock = Mock::start().await;
    let (_, agent) = configure(&f, &owner, &mock).await;
    let mut config = binding();
    config["binding"]["environment"] =
        json!({"mode":"thread_instance", "environment_id":"env_main"});
    put_binding(&f, &owner, agent, config, Status::OK).await;
    let id = dispatch(&f, &new_card(&f).await, agent).await;
    to_state(&f, id, "running").await;
    {
        let mut remote = mock.state.lock().unwrap();
        let submitted = remote
            .traffic
            .iter()
            .find(|item| item.path == "threads")
            .unwrap();
        assert_eq!(
            submitted.body["environments"][0],
            json!({"name":"workspace","environment_id":"env_main"})
        );
        assert!(submitted.body["options"].get("environment").is_none());
        remote.first_status = Some("waiting");
        remote.wait_reason = Some("call");
    }
    to_state(&f, id, "failed").await;
    assert_eq!(
        terminal(&f, id).await,
        (
            "failed".into(),
            Some(FIRST_RUN.into()),
            Some("intervention_required".into()),
            false
        )
    );
    let remote = mock.state.lock().unwrap();
    assert!(
        !remote
            .traffic
            .iter()
            .any(|item| item.path.ends_with("/resume"))
    );
    assert!(
        remote
            .traffic
            .iter()
            .any(|item| item.path == "runs/run_first/cancel")
    );
}

#[tokio::test]
async fn cloud_a13n_core_cancellation_reconciles_lost_thread_receipt() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |b| b).await;
    let mock = Mock::start().await;
    let (_, agent) = configure(&f, &owner, &mock).await;
    let mut config = binding();
    config["binding"]["environment"] = json!({"mode":"run_none"});
    put_binding(&f, &owner, agent, config, Status::OK).await;
    mock.state.lock().unwrap().lose_receipt = LostReceipt::First;
    let id = dispatch(&f, &new_card(&f).await, agent).await;
    for _ in 0..8 {
        tick(&f).await;
        if mock.state.lock().unwrap().first_status.is_some() {
            break;
        }
    }
    assert_eq!(mock.state.lock().unwrap().first_status, Some("accepted"));
    assert!(terminal(&f, id).await.1.is_none());
    mock.state.lock().unwrap().first_status = Some("running");
    {
        let mut remote = mock.state.lock().unwrap();
        remote.delay_cancel = true;
        remote.hide_once = Some("sessions");
    }
    unbind(&f, &owner, agent).await;
    to_state(&f, id, "superseded").await;
    assert_eq!(
        terminal(&f, id).await,
        ("superseded".into(), Some(FIRST_RUN.into()), None, true)
    );
    let remote = mock.state.lock().unwrap();
    assert_eq!(
        remote
            .traffic
            .iter()
            .filter(|request| request.method == Method::POST && request.path == "threads")
            .count(),
        1
    );
    let submitted = remote
        .traffic
        .iter()
        .find(|request| request.method == Method::POST && request.path == "threads")
        .unwrap();
    assert_eq!(
        submitted.body["options"]["environment"],
        json!({"mode":"none"})
    );
    assert_eq!(
        remote
            .traffic
            .iter()
            .filter(|request| request.path == "sessions")
            .count(),
        2
    );
    assert_eq!(
        remote
            .traffic
            .iter()
            .filter(|request| request.path == "runs/run_first/cancel")
            .count(),
        2
    );
}

#[tokio::test]
async fn cloud_a13n_core_cancellation_reconciles_lost_resume_receipt() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |b| b).await;
    let mock = Mock::start().await;
    let (_, agent) = configure(&f, &owner, &mock).await;
    let mut config = binding();
    config["binding"]["environment"] = json!({"mode":"run_existing", "environment_id":"env_main"});
    put_binding(&f, &owner, agent, config, Status::OK).await;
    let id = dispatch(&f, &new_card(&f).await, agent).await;
    to_state(&f, id, "running").await;
    {
        let mut state = mock.state.lock().unwrap();
        let submitted = state
            .traffic
            .iter()
            .find(|request| request.method == Method::POST && request.path == "threads")
            .unwrap();
        assert_eq!(
            submitted.body["options"]["environment"],
            json!({"mode":"existing", "environment_id":"env_main"})
        );
        // The success receipt already echoed `existing` and was decoded to reach `running`.
        // The subsequent waiting observation and cancel receipt echo those options too.
        state.first_status = Some("waiting");
        state.wait_reason = Some("approval");
        state.lose_receipt = LostReceipt::Resume;
        state.hide_once = Some("threads/thr_test/runs");
    }
    to_state(&f, id, "approving").await;
    tick(&f).await;
    assert!(mock.state.lock().unwrap().successor_status.is_some());
    assert_eq!(terminal(&f, id).await.1.as_deref(), Some(FIRST_RUN));
    unbind(&f, &owner, agent).await;
    to_state(&f, id, "superseded").await;
    assert_eq!(
        terminal(&f, id).await,
        ("superseded".into(), Some(SUCCESSOR.into()), None, true)
    );
    let remote = mock.state.lock().unwrap();
    assert_eq!(
        remote
            .traffic
            .iter()
            .filter(|request| request.path.ends_with("/resume"))
            .count(),
        1
    );
    assert_eq!(
        remote
            .traffic
            .iter()
            .filter(|request| request.path == "threads/thr_test/runs")
            .count(),
        2
    );
    assert!(
        remote
            .traffic
            .iter()
            .any(|request| request.path == "runs/run_resumed/cancel")
    );
}

#[tokio::test]
async fn cloud_a13n_core_cancellation_withdraws_lost_queued_entry_receipt() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |b| b).await;
    let mock = Mock::start().await;
    let (_, agent) = configure(&f, &owner, &mock).await;
    put_binding(&f, &owner, agent, binding(), Status::OK).await;
    let card = new_card(&f).await;
    let first = dispatch(&f, &card, agent).await;
    to_state(&f, first, "running").await;
    mock.state.lock().unwrap().first_status = Some("completed");
    to_state(&f, first, "succeeded").await;

    mock.state.lock().unwrap().lose_receipt = LostReceipt::Later;
    let id = dispatch_again(&f, &card, agent).await;
    for _ in 0..8 {
        tick(&f).await;
        if mock.state.lock().unwrap().lose_receipt == LostReceipt::None {
            break;
        }
    }
    assert!(mock.state.lock().unwrap().lose_receipt == LostReceipt::None);
    unbind(&f, &owner, agent).await;
    to_state(&f, id, "superseded").await;
    assert_eq!(
        terminal(&f, id).await,
        ("superseded".into(), None, None, true)
    );
    let remote = mock.state.lock().unwrap();
    assert!(remote.later_withdrawn);
    assert_eq!(
        remote
            .traffic
            .iter()
            .filter(|request| request.path == "threads/thr_test/inbox"
                && request.method == Method::POST)
            .count(),
        1
    );
    assert!(
        remote.traffic.iter().any(
            |request| request.path == "threads/thr_test/inbox" && request.method == Method::GET
        )
    );
    assert!(
        !remote
            .traffic
            .iter()
            .any(|request| request.path.ends_with("/cancel"))
    );
}

#[tokio::test]
async fn cloud_a13n_binding_rejects_unusable_resources_and_mcp_paths() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |b| b).await;
    let mock = Mock::start().await;
    let (_, agent) = configure(&f, &owner, &mock).await;
    for fault in [
        CatalogFault::ConnectionStatus("pending"),
        CatalogFault::ConnectionStatus("reauthorization_required"),
        CatalogFault::DisabledTemplate,
        CatalogFault::EnvironmentStatus("disabled"),
        CatalogFault::EnvironmentStatus("deleting"),
        CatalogFault::EnvironmentStatus("deleted"),
        CatalogFault::BrowserStatus("lost"),
        CatalogFault::BrowserStatus("deleting"),
        CatalogFault::BrowserStatus("deleted"),
    ] {
        mock.state.lock().unwrap().catalog_fault = fault;
        put_binding(&f, &owner, agent, binding(), Status::BAD_GATEWAY).await;
    }
    {
        let mut remote = mock.state.lock().unwrap();
        remote.catalog_fault = CatalogFault::None;
        remote.mcp_url.push_str("//");
    }
    put_binding(&f, &owner, agent, binding(), Status::BAD_GATEWAY).await;
    {
        let mut remote = mock.state.lock().unwrap();
        let len = remote.mcp_url.len();
        remote.mcp_url.truncate(len - 2);
    }
    put_binding(&f, &owner, agent, binding(), Status::OK).await;
}

#[tokio::test]
async fn cloud_a13n_waiting_run_conflict_stops_active_successor() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |b| b).await;
    let mock = Mock::start().await;
    let (_, agent) = configure(&f, &owner, &mock).await;
    put_binding(&f, &owner, agent, binding(), Status::OK).await;
    let id = dispatch(&f, &new_card(&f).await, agent).await;
    to_state(&f, id, "running").await;
    {
        // A provider-side resume is already running while Core only knows the original Run.
        let mut remote = mock.state.lock().unwrap();
        remote.first_status = Some("waiting");
        remote.wait_reason = Some("approval");
        remote.successor_status = Some("running");
        remote.delay_cancel = true;
    }
    unbind(&f, &owner, agent).await;
    to_state(&f, id, "superseded").await;
    assert_eq!(
        terminal(&f, id).await,
        ("superseded".into(), Some(FIRST_RUN.into()), None, true)
    );
    let remote = mock.state.lock().unwrap();
    assert_eq!(remote.first_status, Some("waiting"));
    assert_eq!(remote.successor_status, Some("cancelled"));
    let cancels: Vec<_> = remote
        .traffic
        .iter()
        .filter(|request| request.path.ends_with("/cancel"))
        .map(|request| request.path.as_str())
        .collect();
    assert_eq!(
        cancels,
        [
            "runs/run_first/cancel",
            "runs/run_resumed/cancel",
            "runs/run_first/cancel",
            "runs/run_resumed/cancel"
        ]
    );
    assert!(
        !remote
            .traffic
            .iter()
            .any(|request| request.path.ends_with("/resume"))
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise three environment and upload outcomes in one cache lifecycle"
)]
async fn cloud_a13n_native_workspace_skills_merge_once_and_personal_only_uses_scoped_mcp() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |b| b).await;
    let mock = Mock::start().await;
    mock.state.lock().unwrap().pinned_skill = true;
    let (machine, agent, credential) = configure_with_credential(&f, &owner, &mock).await;
    put_binding(&f, &owner, agent, binding(), Status::OK).await;
    for (scope, slug) in [
        ("organization", "shared"),
        ("workspace", "collision"),
        ("personal", "mine"),
    ] {
        cloud_skill(&f, &owner, scope, slug).await;
    }
    let (member, principal) = f.person("member", Some("member")).await;
    sqlx::query(
        "INSERT INTO group_principals (organization_id,workspace_id,group_id,principal_id)
        SELECT organization_id,workspace_id,id,$3 FROM groups
        WHERE (organization_id,workspace_id)=($1,$2) AND name='default'",
    )
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .bind(principal.unwrap())
    .execute(&pool)
    .await
    .unwrap();
    let expected = json!([
        {"skill_id":"sk_pinned","revision_id":"skr_pinned","expose_in_instructions":false},
        {"skill_id":"sk_shared","revision_id":"skr_shared"},
    ]);
    for (actor, allowed_personal) in [(f.owner, true), (member, false)] {
        let card = new_card(&f).await;
        let id = f
            .kanban()
            .dispatch_card(
                f.scope,
                human(actor),
                rev(card.id, card.revision),
                agent,
                &Uuid::new_v4().to_string(),
            )
            .await
            .unwrap()
            .delivery_id
            .unwrap();
        to_state(&f, id, "running").await;
        let input: Value =
            sqlx::query_scalar("SELECT submit_input FROM cloud_delivery_runs WHERE delivery_id=$1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(
            input["input"]["context"]["skills"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["slug"] == "mine"),
            allowed_personal
        );
        let personal =
            crate::cloud::read_cloud_skill(&f, &credential, "personal", "mine", id).await;
        assert_eq!(
            personal["result"].to_string().contains("name: mine"),
            allowed_personal,
            "{personal}"
        );
        let remote = mock.state.lock().unwrap();
        let submitted = remote
            .traffic
            .iter()
            .rev()
            .find(|r| r.method == Method::POST && r.path == "threads")
            .unwrap();
        assert_eq!(submitted.body["agent_revision_id"], REVISION);
        assert_eq!(submitted.body["options"]["overrides"]["skills"], expected);
        assert_eq!(remote.skill_uploads, ["shared"]);
        assert_eq!(remote.skill_creates, 1);
    }
    let mapping: (String, String, String) = sqlx::query_as("SELECT remote_id,remote_version,remote_name FROM cloud_skill_mappings WHERE machine_id=$1 AND provider_kind='a13n_service'")
        .bind(machine).fetch_one(&pool).await.unwrap();
    assert_eq!(
        mapping,
        ("sk_shared".into(), "skr_shared".into(), "shared".into())
    );
    cloud_skill(&f, &owner, "workspace", "fallback").await;
    mock.state.lock().unwrap().fail_skill_upload = true;
    let card = new_card(&f).await;
    let fallback = dispatch(&f, &card, agent).await;
    to_state(&f, fallback, "running").await;
    let mut none = binding();
    none["binding"]["environment"] = json!({"mode":"run_none"});
    none["binding"]["extra_environment_mounts"] = json!([]);
    put_binding(&f, &owner, agent, none, Status::OK).await;
    let card = new_card(&f).await;
    let no_environment = dispatch(&f, &card, agent).await;
    to_state(&f, no_environment, "running").await;
    let remote = mock.state.lock().unwrap();
    assert_eq!(remote.skill_uploads, ["shared", "fallback"]);
    let submitted: Vec<_> = remote
        .traffic
        .iter()
        .filter(|r| r.method == Method::POST && r.path == "threads")
        .collect();
    assert_eq!(submitted.len(), 4);
    assert!(submitted[2].body["options"].get("overrides").is_none());
    assert!(submitted[3].body["options"].get("overrides").is_none());
    assert_eq!(submitted[3].body["options"]["environment"]["mode"], "none");
}
