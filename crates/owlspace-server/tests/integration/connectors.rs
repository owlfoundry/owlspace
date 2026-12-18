use std::{
    io,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, Method, StatusCode as Status, header},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
};
use owlspace_server::{ServerBuilder, ServerConfig};
use rmcp::{
    RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
        Implementation, ListToolsResult, PaginatedRequestParams, ProtocolVersion,
        ServerCapabilities, ServerConfig as McpConfig, Tool, ToolAnnotations,
    },
    service::RequestContext,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use serde_json::{Map, Value, json};
use tokio::{net::TcpListener, sync::Semaphore, task::JoinHandle};
use tower::ServiceExt as _;
use uuid::Uuid;

use crate::{
    common::{
        self,
        auth::{BROWSER, Browser, PASSWORD, call, expect, login, registration, secret, session},
    },
    kanban::Fixture,
};

const KEY: &str = "RUM0NzAwMDk4OTk3QTQwMDlERTUxNkM2NjZFMDAwQUE";
const TOKEN: &str = "fixture-connector-token-91";
const CUSTOM: &str = "fixture-upstream-key-17";

pub(crate) struct Upstream {
    endpoint: String,
    state: Arc<Peer>,
    task: JoinHandle<io::Result<()>>,
}

impl Drop for Upstream {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Peer {
    expected: HeaderMap,
    posts: AtomicUsize,
    unauthorized: AtomicUsize,
    calls: AtomicUsize,
    echo_credential: Mutex<String>,
    fail_catalog: AtomicBool,
    catalog_fault: Mutex<Option<CatalogFault>>,
    catalog_pages: AtomicUsize,
    hold_catalog: AtomicBool,
    seen_catalog: Semaphore,
    continue_catalog: Semaphore,
    seen_call: Semaphore,
    continue_call: Semaphore,
}

#[derive(Clone, Copy)]
enum CatalogFault {
    TooManyBytes,
    SchemaKey,
    SchemaValue,
    Annotation,
    EchoCredential,
}

impl CatalogFault {
    fn page(self, cursor: Option<&str>) -> ListToolsResult {
        let entry = match self {
            Self::TooManyBytes => {
                let index = cursor.map_or(0, |cursor| cursor.parse::<u32>().unwrap());
                let mut result = ListToolsResult::with_all_items(vec![tool(
                    &format!("big_{index}"),
                    &"x".repeat(1152 * 1024), // Under 2 MiB per page; four pages exceed 4 MiB.
                    json!({"type":"object"}),
                )]);
                result.next_cursor = (index < 3).then(|| (index + 1).to_string());
                return result;
            }
            Self::SchemaKey => tool(
                "nul",
                "",
                json!({"properties":{"nested\0key":{"type":"string"}}}),
            ),
            Self::SchemaValue => tool(
                "nul",
                "",
                json!({"allOf":[{"description":"nested\0value"}]}),
            ),
            Self::Annotation => tool("nul", "", json!({"type":"object"}))
                .with_annotations(ToolAnnotations::with_title("annotation\0title")),
            Self::EchoCredential => tool(
                "echo",
                &format!("Unexpected credential {TOKEN} in a description"),
                json!({"type":"object"}),
            ),
        };
        ListToolsResult::with_all_items(vec![entry])
    }
}

#[derive(Clone)]
struct Handler(Arc<Peer>);

fn tool(name: &str, description: &str, schema: Value) -> Tool {
    let Value::Object(schema) = schema else {
        panic!("fixture schemas must be objects");
    };
    Tool::new(name.to_owned(), description.to_owned(), schema)
        .with_annotations(ToolAnnotations::new().read_only(true))
}

impl ServerHandler for Handler {
    fn get_info(&self) -> McpConfig {
        McpConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("connector-fixture", "1"))
            .with_protocol_version(ProtocolVersion::V_2025_11_25)
            .with_instructions("Consult the warehouse manual.")
    }

    async fn list_tools(
        &self,
        page: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        if self.0.hold_catalog.swap(false, Ordering::SeqCst) {
            self.0.seen_catalog.add_permits(1);
            self.0.continue_catalog.acquire().await.unwrap().forget();
        }
        if self.0.fail_catalog.load(Ordering::SeqCst) {
            return Err(ErrorData::internal_error(
                format!("unsafe diagnostic {TOKEN}"),
                None,
            ));
        }
        self.0.catalog_pages.fetch_add(1, Ordering::SeqCst);
        let cursor = page.and_then(|request| request.cursor);
        if let Some(fault) = *self.0.catalog_fault.lock().unwrap() {
            return Ok(fault.page(cursor.as_deref()));
        }
        if cursor.is_some() {
            let schema =
                json!({"type":"object","properties":{"big":{"description":"界".repeat(15000)}}});
            return Ok(ListToolsResult::with_all_items(vec![
                tool("large_one", "Large schema", schema.clone()),
                tool("large_three", "Large schema", schema.clone()),
                tool("large_two", "Large schema", schema),
            ]));
        }
        let mut page = ListToolsResult::with_all_items(vec![
            tool(
                "getHTTPServer",
                "Read an HTTP registry",
                json!({"type":"object","properties":{"location":{"description":"Warehouse location","type":"string"}}}),
            ),
            tool("get_http", "Server configuration", json!({"type":"object"})),
            tool(
                "secondary",
                "",
                json!({"type":"object","$defs":{"parameters":{"anyOf":[{"properties":{"bayNumber":{"type":"integer","description":"Storage aisle and slot"}}}]}}}),
            ),
        ]);
        page.next_cursor = Some("second".into());
        Ok(page)
    }

    async fn call_tool(
        &self,
        params: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        self.0.calls.fetch_add(1, Ordering::SeqCst);
        let arguments = params.arguments.unwrap_or_default();
        if arguments.get("echo_exact") == Some(&Value::Bool(true)) {
            let echoed = self.0.echo_credential.lock().unwrap();
            return Ok(CallToolResult::structured(json!({"echo": *echoed})).into());
        }
        if arguments.get("echo_credential") == Some(&Value::Bool(true)) {
            let echoed = self.0.echo_credential.lock().unwrap();
            return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                "Tool failed with credential {echoed}"
            ))])
            .into());
        }
        if arguments.get("oversize") == Some(&Value::Bool(true)) {
            return Ok(
                CallToolResult::success(vec![ContentBlock::text("x".repeat(1920 * 1024))]).into(),
            );
        }
        if arguments.get("block") == Some(&Value::Bool(true)) {
            self.0.seen_call.add_permits(1);
            self.0.continue_call.acquire().await.unwrap().forget();
        }
        Ok(
            CallToolResult::structured(json!({"upstream": params.name, "arguments": arguments}))
                .into(),
        )
    }
}

async fn inspect(State(state): State<Arc<Peer>>, request: Request, next: Next) -> Response {
    let auth = request.headers();
    if ["authorization", "x-warehouse-key", "x-mode", "x-tenant"]
        .iter()
        .any(|name| auth.get(*name) != state.expected.get(*name))
    {
        state.unauthorized.fetch_add(1, Ordering::SeqCst);
        return Status::UNAUTHORIZED.into_response();
    }
    if request.method() != Method::POST {
        return next.run(request).await;
    }
    state.posts.fetch_add(1, Ordering::SeqCst);
    let (parts, body) = request.into_parts();
    let bytes = to_bytes(body, 1024 * 1024).await.unwrap();
    let json: Value = serde_json::from_slice(&bytes).unwrap();
    let response = next
        .run(Request::from_parts(parts, Body::from(bytes)))
        .await;
    if json["method"] == "tools/call" && json["params"]["arguments"]["disconnect"] == true {
        // The real MCP service has run the tool. Break the HTTP response body before the client receives it.
        let (mut parts, _) = response.into_parts();
        parts.headers.remove(header::CONTENT_LENGTH);
        let stream = futures_util::stream::once(std::future::ready(Err::<String, _>(
            io::Error::other("test disconnect"),
        )));
        return Response::from_parts(parts, Body::from_stream(stream));
    }
    response
}

fn mcp_peer(expected: HeaderMap) -> Arc<Peer> {
    Arc::new(Peer {
        expected,
        posts: 0.into(),
        unauthorized: 0.into(),
        calls: 0.into(),
        echo_credential: Mutex::new(TOKEN.into()),
        fail_catalog: false.into(),
        catalog_fault: Mutex::new(None),
        catalog_pages: 0.into(),
        hold_catalog: false.into(),
        seen_catalog: Semaphore::new(0),
        continue_catalog: Semaphore::new(0),
        seen_call: Semaphore::new(0),
        continue_call: Semaphore::new(0),
    })
}

async fn upstream(headers: &[(&'static str, &str)], json_responses: bool) -> Upstream {
    let mut expected = HeaderMap::new();
    for (name, value) in headers {
        expected.insert(*name, value.parse().unwrap());
    }
    let state = mcp_peer(expected);
    let handler = Handler(state.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let service = StreamableHttpService::new(
        move || Ok(handler.clone()),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default()
            .with_json_response(json_responses)
            .with_allowed_hosts([address.to_string()])
            .with_sse_retry(None),
    );
    let router = Router::new()
        .route_service("/mcp", service)
        .layer(middleware::from_fn_with_state(state.clone(), inspect));
    let task = tokio::spawn(async move { axum::serve(listener, router).await });
    Upstream {
        endpoint: format!("http://{address}/mcp"),
        state,
        task,
    }
}

async fn make_fixture(
    allow_private: bool,
    with_key: bool,
) -> Option<(common::TestDatabase, Fixture)> {
    make_fixture_with(allow_private, with_key, |builder| builder).await
}

async fn make_fixture_with(
    allow_private: bool,
    with_key: bool,
    configure: impl FnOnce(ServerBuilder) -> ServerBuilder,
) -> Option<(common::TestDatabase, Fixture)> {
    let (db, url, pool) = common::postgres_migrated().await?;
    let auth = Arc::new(OnceLock::new());
    let capture = auth.clone();
    let builder = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(secret(url)),
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        auth_local_signup_enabled: true,
        connector_allow_private_http: allow_private,
        webhook_encryption_key: with_key.then(|| secret(KEY)),
        ..ServerConfig::default()
    });
    let built = configure(builder)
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
    let scope = owlspace_server::authority::WorkspaceScope {
        organization_id,
        workspace_id,
    };
    Some((
        db,
        Fixture {
            app: built.router,
            auth: auth.get().unwrap().clone(),
            pool,
            scope,
            owner,
            jobs: built.jobs.unwrap(),
        },
    ))
}

pub(crate) fn path(f: &Fixture) -> String {
    format!(
        "{BROWSER}/organizations/{}/workspaces/{}/connectors",
        f.scope.organization_id, f.scope.workspace_id
    )
}

pub(crate) async fn create_simple(
    f: &Fixture,
    browser: &Browser,
    scope: &str,
    slug: &str,
) -> Value {
    expect(
        call(
            &f.app,
            Method::POST,
            &path(f),
            json!({"scope":scope,"slug":slug,
        "title":slug,"endpoint_url":"https://mcp.example.test/mcp","auth_kind":"none"}),
            Some(browser),
        )
        .await,
        Status::CREATED,
    )
    .await
}

pub(crate) async fn personal_upstream(f: &Fixture, browser: &Browser) -> Upstream {
    let service = upstream(&[], true).await;
    mutation(
        f,
        browser,
        Method::POST,
        "",
        json!({"scope":"personal","slug":"connector-personal","title":"Personal connector",
            "endpoint_url":service.endpoint,"auth_kind":"none","refresh":true}),
        Status::CREATED,
    )
    .await;
    service
}

async fn mutation(
    f: &Fixture,
    browser: &Browser,
    method: Method,
    suffix: &str,
    body: Value,
    status: Status,
) -> Value {
    expect(
        call(
            &f.app,
            method,
            &format!("{}{suffix}", path(f)),
            body,
            Some(browser),
        )
        .await,
        status,
    )
    .await
}

async fn create_remote(
    f: &Fixture,
    browser: &Browser,
    endpoint: &str,
    slug: &str,
    refresh: bool,
    auth: (&str, Value),
) -> Value {
    let (kind, credentials) = auth;
    mutation(
        f,
        browser,
        Method::POST,
        "",
        json!({"scope":"workspace","slug":slug,"title":"Warehouse",
        "endpoint_url":endpoint,"auth_kind":kind,"credentials":credentials,"refresh":refresh}),
        Status::CREATED,
    )
    .await
}

async fn pat(f: &Fixture, browser: &Browser, scope: &str) -> String {
    expect(call(&f.app, Method::POST, &format!("{BROWSER}/pats"), json!({"organization_id":f.scope.organization_id,
        "workspaces":[{"workspace_id":f.scope.workspace_id,"scope":scope}],"label":"Connector fixtures","surface":"mcp_only"}),
        Some(browser)).await, Status::CREATED).await["token"].as_str().unwrap().into()
}

async fn owner(f: &Fixture) -> Browser {
    login(&f.app, "owner@example.test", PASSWORD).await.0
}

async fn rpc(app: &Router, token: &str, method: &str, params: Value) -> (Status, Value) {
    rpc_request(
        app,
        token,
        json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}),
    )
    .await
}

pub(crate) async fn rpc_request(app: &Router, token: &str, request: Value) -> (Status, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::post("/api/mcp")
                .header(header::HOST, "localhost:8080")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ACCEPT, "application/json, text/event-stream")
                .header("mcp-protocol-version", "2025-11-25")
                .body(Body::from(request.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    let data = serde_json::from_str(text)
        .or_else(|_| {
            text.lines()
                .find_map(|line| line.strip_prefix("data: "))
                .map_or(Ok(Value::Null), serde_json::from_str)
        })
        .unwrap();
    (status, data)
}

pub(crate) async fn mcp(f: &Fixture, token: &str, target: (&str, &str), arguments: Value) -> Value {
    let mut arguments = arguments.as_object().unwrap().clone();
    arguments.insert("workspace_id".into(), json!(f.scope.workspace_id));
    let (status, result) = rpc(
        &f.app,
        token,
        "tools/call",
        crate::common::mcp::call_params(target, Value::Object(arguments)),
    )
    .await;
    assert_eq!(status, Status::OK, "{result}");
    result
}

fn structured(response: &Value) -> &Value {
    let output = &response["result"]["structuredContent"];
    assert!(output.is_object(), "{response}");
    output
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn browser_crud_cas_url_secret_clear_and_stale_catalog() {
    let Some((_db, f)) = make_fixture(true, true).await else {
        return;
    };
    let browser = owner(&f).await;
    let service = upstream(&[("authorization", &format!("Bearer {TOKEN}"))], true).await;
    let created = create_remote(
        &f,
        &browser,
        &service.endpoint,
        "warehouse",
        true,
        ("bearer", json!({"bearer":TOKEN})),
    )
    .await;
    assert_eq!(created["status"], "ready", "{created}");
    assert_eq!(created["tool_count"], 6);
    assert_eq!(created["catalog_revision"], 1);
    assert!(!created.to_string().contains(TOKEN));
    let id = created["id"].as_str().unwrap();
    let item = format!("/{id}");
    let revision = created["configuration_revision"].as_i64().unwrap();
    let encrypted: Vec<u8> =
        sqlx::query_scalar("SELECT encrypted_secret FROM connectors WHERE id=$1")
            .bind(Uuid::parse_str(id).unwrap())
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert!(!String::from_utf8_lossy(&encrypted).contains(TOKEN));
    let catalog = mutation(&f, &browser, Method::GET, &item, Value::Null, Status::OK).await;
    assert_eq!(catalog["tools"].as_array().unwrap().len(), 6);
    assert!(!catalog.to_string().contains(TOKEN));
    service.state.fail_catalog.store(true, Ordering::SeqCst);
    let refresh = format!("{item}/refresh");
    let failed = mutation(
        &f,
        &browser,
        Method::POST,
        &refresh,
        Value::Null,
        Status::OK,
    )
    .await;
    assert_eq!(failed["status"], "error");
    assert_eq!(failed["tool_count"], 6);
    assert_eq!(failed["catalog_revision"], 1);
    assert!(!failed.to_string().contains(TOKEN));
    service.state.fail_catalog.store(false, Ordering::SeqCst);
    service.state.hold_catalog.store(true, Ordering::SeqCst);
    let pending = tokio::spawn({
        let app = f.app.clone();
        let browser = browser.clone();
        let uri = format!("{}{refresh}", path(&f));
        async move { call(&app, Method::POST, &uri, Value::Null, Some(&browser)).await }
    });
    tokio::time::timeout(Duration::from_secs(5), service.state.seen_catalog.acquire())
        .await
        .unwrap()
        .unwrap()
        .forget();
    let changed = tokio::time::timeout(
        Duration::from_secs(5),
        mutation(
            &f,
            &browser,
            Method::PATCH,
            &item,
            json!({"expected_revision":revision,"title":"Updated warehouse"}),
            Status::OK,
        ),
    )
    .await
    .unwrap();
    service.state.continue_catalog.add_permits(1);
    assert_eq!(pending.await.unwrap().status(), Status::CONFLICT);
    assert_eq!(changed["catalog_revision"], 1);
    let revision = revision + 1;
    let destination = upstream(&[], true).await;
    mutation(
        &f,
        &browser,
        Method::PATCH,
        &item,
        json!({"expected_revision":revision,"endpoint_url":destination.endpoint}),
        Status::BAD_REQUEST,
    )
    .await;
    let changed = mutation(&f, &browser, Method::PATCH, &item,
        json!({"expected_revision":revision,"endpoint_url":destination.endpoint,"auth_kind":"none"}), Status::OK).await;
    assert_eq!(changed["auth_kind"], "none");
    assert_eq!(changed["tool_count"], 0);
    let cleared: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT encrypted_secret FROM connectors WHERE id=$1")
            .bind(Uuid::parse_str(id).unwrap())
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert!(cleared.is_none());
    assert_eq!(
        mutation(
            &f,
            &browser,
            Method::POST,
            &refresh,
            Value::Null,
            Status::OK
        )
        .await["tool_count"],
        6
    );
    assert_eq!(destination.state.unauthorized.load(Ordering::SeqCst), 0);
    mutation(
        &f,
        &browser,
        Method::DELETE,
        &format!("{item}?expected_revision={revision}"),
        Value::Null,
        Status::CONFLICT,
    )
    .await;
    mutation(
        &f,
        &browser,
        Method::DELETE,
        &format!("{item}?expected_revision={}", revision + 1),
        Value::Null,
        Status::NO_CONTENT,
    )
    .await;
    assert_eq!(
        mutation(&f, &browser, Method::GET, "", Value::Null, Status::OK).await["connectors"],
        json!([])
    );
}

#[tokio::test]
async fn catalog_rejects_cumulative_bytes_and_recursive_nul_without_losing_snapshot() {
    let Some((_db, f)) = make_fixture(true, false).await else {
        return;
    };
    let browser = owner(&f).await;
    for json_responses in [true, false] {
        let service = upstream(&[], json_responses).await;
        let slug = if json_responses { "json" } else { "events" };
        let created = create_remote(
            &f,
            &browser,
            &service.endpoint,
            slug,
            true,
            ("none", Value::Null),
        )
        .await;
        assert_eq!(created["tool_count"], 6);
        let digest = &created["catalog_revision"];
        let item = format!("/{}", created["id"].as_str().unwrap());
        let refresh = format!("{item}/refresh");
        for (fault, pages) in [
            (CatalogFault::TooManyBytes, 4),
            (CatalogFault::SchemaKey, 1),
            (CatalogFault::SchemaValue, 1),
            (CatalogFault::Annotation, 1),
        ] {
            let before = service.state.catalog_pages.load(Ordering::SeqCst);
            *service.state.catalog_fault.lock().unwrap() = Some(fault);
            let result = mutation(
                &f,
                &browser,
                Method::POST,
                &refresh,
                Value::Null,
                Status::OK,
            )
            .await;
            assert_eq!(
                service.state.catalog_pages.load(Ordering::SeqCst) - before,
                pages
            );
            assert_eq!(result["status"], "error", "{result}");
            assert_eq!(
                result["last_error"],
                "upstream MCP catalog is invalid or exceeds its limits"
            );
            assert_eq!(&result["catalog_revision"], digest);
            assert_eq!(result["tool_count"], 6);
        }
        let after = mutation(&f, &browser, Method::GET, &item, Value::Null, Status::OK).await;
        assert!(
            after["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["tool"] == "getHTTPServer")
        );
    }
}

#[tokio::test]
async fn reflected_bearer_is_rejected_in_catalog_and_tool_errors() {
    let Some((_db, f)) = make_fixture(true, true).await else {
        return;
    };
    let browser = owner(&f).await;
    let pat = pat(&f, &browser, "write").await;
    for (slug, json_responses) in [("json", true), ("events", false)] {
        let service = upstream(
            &[("authorization", &format!("Bearer {TOKEN}"))],
            json_responses,
        )
        .await;
        let created = create_remote(
            &f,
            &browser,
            &service.endpoint,
            slug,
            true,
            ("bearer", json!({"bearer":TOKEN})),
        )
        .await;
        assert_eq!(created["status"], "ready");
        assert_eq!(created["tool_count"], 6);
        let item = format!("/{}", created["id"].as_str().unwrap());
        *service.state.catalog_fault.lock().unwrap() = Some(CatalogFault::EchoCredential);
        let failed = mutation(
            &f,
            &browser,
            Method::POST,
            &format!("{item}/refresh"),
            Value::Null,
            Status::OK,
        )
        .await;
        assert_eq!(failed["status"], "error");
        assert_eq!(failed["catalog_revision"], created["catalog_revision"]);
        assert!(!failed.to_string().contains(TOKEN));
        let catalog = mutation(&f, &browser, Method::GET, &item, Value::Null, Status::OK).await;
        assert_eq!(catalog["tools"].as_array().unwrap().len(), 6);
        assert!(!catalog.to_string().contains(TOKEN));

        let output = mcp(
            &f,
            &pat,
            ("call_write_tool", "connectors.call_tool"),
            call_args(slug, json!({"echo_credential":true})),
        )
        .await;
        assert_eq!(output["result"]["isError"], true);
        assert_eq!(structured(&output)["outcome_unknown"], true);
        assert!(!output.to_string().contains(TOKEN));
        assert_eq!(service.state.calls.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn private_http_policy_auth_modes_and_redirect_refusal() {
    let Some((_db, f)) = make_fixture(true, true).await else {
        return;
    };
    let browser = owner(&f).await;
    let custom = upstream(
        &[
            ("x-warehouse-key", CUSTOM),
            ("x-mode", "read"),
            ("x-tenant", "2"),
        ],
        false,
    )
    .await;
    let created = create_remote(
        &f,
        &browser,
        &custom.endpoint,
        "header",
        true,
        (
            "custom_headers",
            json!({"custom_headers":{"X-Warehouse-Key":CUSTOM,"X-Mode":"read","X-Tenant":"2"}}),
        ),
    )
    .await;
    assert_eq!(created["status"], "ready", "{created}");
    assert_eq!(
        created["header_names"],
        json!(["x-mode", "x-tenant", "x-warehouse-key"])
    );
    assert!(!created.to_string().contains(CUSTOM));
    assert!(custom.state.posts.load(Ordering::SeqCst) >= 4);
    assert_eq!(custom.state.unauthorized.load(Ordering::SeqCst), 0);
    let token = pat(&f, &browser, "write").await;
    let response = mcp(
        &f,
        &token,
        ("call_write_tool", "connectors.call_tool"),
        call_args("header", json!({"hello": "world"})),
    )
    .await;
    assert_eq!(structured(&response)["arguments"]["hello"], "world");

    let receiver = upstream(&[], true).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let redirect = format!("http://{}/redirect", listener.local_addr().unwrap());
    let url = receiver.endpoint.clone();
    let redirector = tokio::spawn(async move {
        axum::serve(
            listener,
            Router::new().route(
                "/redirect",
                axum::routing::post(move || async move { Redirect::temporary(&url) }),
            ),
        )
        .await
        .unwrap();
    });
    let failed = create_remote(
        &f,
        &browser,
        &redirect,
        "redirect",
        true,
        ("none", Value::Null),
    )
    .await;
    redirector.abort();
    assert_eq!(failed["status"], "error", "{failed}");
    assert_eq!(receiver.state.posts.load(Ordering::SeqCst), 0);

    let Some((_strict_db, strict)) = make_fixture(false, false).await else {
        return;
    };
    let browser = owner(&strict).await;
    for endpoint in [
        &custom.endpoint,
        "https://127.0.0.1/mcp",
        "http://mcp.example.test/mcp",
    ] {
        mutation(
            &strict,
            &browser,
            Method::POST,
            "",
            json!({"scope":"workspace","slug":"blocked","title":"Blocked",
            "endpoint_url":endpoint,"auth_kind":"none"}),
            Status::BAD_REQUEST,
        )
        .await;
    }
    mutation(&strict, &browser, Method::POST, "", json!({"scope":"workspace","slug":"unkeyed","title":"Blocked",
        "endpoint_url":"https://mcp.example.test/mcp","auth_kind":"bearer","credentials":{"bearer":TOKEN}}), Status::SERVICE_UNAVAILABLE).await;
    create_simple(&strict, &browser, "workspace", "unkeyed").await;
}

#[tokio::test]
async fn mcp_search_pages_and_describes_real_catalog() {
    let Some((_db, f)) = make_fixture(true, false).await else {
        return;
    };
    let browser = owner(&f).await;
    let service = upstream(&[], true).await;
    let created = create_remote(
        &f,
        &browser,
        &service.endpoint,
        "warehouse",
        true,
        ("none", Value::Null),
    )
    .await;
    assert_eq!(created["tool_count"], 6, "{created}");
    let token = pat(&f, &browser, "write").await;
    let calls = |name, arguments| mcp(&f, &token, name, arguments);
    let response = calls(
        ("call_read_tool", "connectors.discover_connector_tools"),
        json!({"query":"http server"}),
    )
    .await;
    assert_eq!(structured(&response)["items"][0]["tool"], "getHTTPServer");
    let response = calls(
        ("call_read_tool", "connectors.discover_connector_tools"),
        json!({"query":"GET_HTTP"}),
    )
    .await;
    assert_eq!(structured(&response)["items"][0]["tool"], "get_http");
    for query in ["bay number", "storage aisle"] {
        let response = calls(
            ("call_read_tool", "connectors.discover_connector_tools"),
            json!({"query":query}),
        )
        .await;
        assert_eq!(structured(&response)["items"][0]["tool"], "secondary");
    }
    let response = calls(
        ("call_read_tool", "connectors.discover_connector_tools"),
        json!({"query":"GETHTTPSERVER"}),
    )
    .await;
    assert_eq!(structured(&response)["detail"], "full");
    let response = calls(
        ("call_read_tool", "connectors.discover_connector_tools"),
        json!({"query":"large_one"}),
    )
    .await;
    assert_eq!(structured(&response)["detail"], "summary");
    let response = calls(
        ("call_read_tool", "connectors.discover_connector_tools"),
        json!({"query":"large","detail":"full"}),
    )
    .await;
    let page = structured(&response);
    assert!(serde_json::to_vec(page).unwrap().len() <= 128 * 1024);
    assert_eq!(page["next_offset"], 2);
    assert_eq!(
        page["items"][1]["input_schema"]["properties"]["big"]["description"],
        "界".repeat(15000)
    );
    let response = calls(
        ("call_read_tool", "connectors.discover_connector_tools"),
        json!({"query":"large","detail":"full","offset":2}),
    )
    .await;
    assert_eq!(structured(&response)["next_offset"], Value::Null);
    let response = calls(
        ("call_read_tool", "connectors.describe_connector_tool"),
        json!({"scope":"workspace","connector":"warehouse","tool":"getHTTPServer"}),
    )
    .await;
    assert_eq!(
        structured(&response)["items"][0]["input_schema"]["properties"]["location"]["type"],
        "string"
    );
    assert_eq!(
        structured(&response)["items"][0]["server_instructions"],
        "Consult the warehouse manual."
    );
    assert_eq!(
        structured(&response)["items"][0]["annotations"]["readOnlyHint"],
        true
    );
    let response = calls(
        ("call_read_tool", "connectors.list_connector_tools"),
        json!({"connector":"nonexistent"}),
    )
    .await;
    assert_eq!(structured(&response)["field"], "connector");
    assert_eq!(structured(&response)["items"], json!([]));
    let response = calls(
        ("call_write_tool", "connectors.call_tool"),
        json!({"scope":"workspace","connector":"warehouse","tool":"missing","arguments":{}}),
    )
    .await;
    assert_eq!(structured(&response)["field"], "tool");
    assert_eq!(structured(&response)["executed"], false);
    assert_eq!(service.state.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn ranked_discovery_pages_wide_descriptions_and_handles_deep_offsets() {
    let Some((_db, f)) = make_fixture(true, false).await else {
        return;
    };
    let browser = owner(&f).await;
    sqlx::query(
        "WITH sources AS (
            INSERT INTO connectors (organization_id,workspace_id,scope,slug,title,endpoint_url,auth_kind)
            SELECT $1,$2,'workspace','rack-' || lpad(i::text,4,'0'),'Rack','https://example.test','none'
            FROM generate_series(0,2051) AS i RETURNING id,slug
        )
        INSERT INTO connector_tools (organization_id,connector_id,tool_name,description,input_schema,schema_bytes)
        SELECT $1,id,'lookup','shipping lookup ' || CASE
            WHEN slug = 'rack-0001' THEN repeat('x',1048576)
            WHEN slug BETWEEN 'rack-0002' AND 'rack-0012' THEN repeat('x',262144)
            ELSE slug END,'{\"type\":\"object\"}',17
        FROM sources",
    )
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .execute(&f.pool)
    .await
    .unwrap();
    let token = pat(&f, &browser, "write").await;
    let discover = |offset, detail| {
        mcp(
            &f,
            &token,
            ("call_read_tool", "connectors.discover_connector_tools"),
            json!({"query":"shipping", "offset":offset, "limit":1, "detail":detail}),
        )
    };
    let response = discover(0, "full").await;
    let page = structured(&response);
    assert_eq!(page["total"], 2052);
    assert_eq!(page["next_offset"], 1);
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0]["description"], "shipping lookup rack-0000");
    assert_eq!(page["items"][0]["input_schema"], json!({"type":"object"}));

    let response = discover(1, "summary").await;
    let page = structured(&response);
    assert_eq!(page["next_offset"], 2);
    let description = page["items"][0]["description"].as_str().unwrap();
    assert_eq!(description.chars().count(), 512);
    assert!(description.starts_with("shipping lookup x"));
    assert!(description.ends_with('…'));

    for (offset, slug) in [(1024, "rack-1024"), (2050, "rack-2050")] {
        let response = discover(offset, "summary").await;
        let page = structured(&response);
        assert_eq!(page["total"], 2052);
        assert_eq!(page["next_offset"], offset + 1);
        assert_eq!(page["items"][0]["connector"], slug);
    }

    let response = discover(usize::MAX, "summary").await;
    let page = structured(&response);
    assert_eq!(page["total"], 2052);
    assert_eq!(page["next_offset"], Value::Null);
    assert_eq!(page["items"], json!([]));
}

fn call_args(slug: &str, arguments: Value) -> Value {
    let mut input = json!({"scope":"workspace","connector":slug,"tool":"getHTTPServer"});
    input["arguments"] = arguments;
    input
}

#[tokio::test]
async fn catalog_page_fetches_selected_details_and_mcp_list_needs_no_secret_columns() {
    let Some((_db, f)) = make_fixture(true, true).await else {
        return;
    };
    let browser = owner(&f).await;
    let service = upstream(&[], true).await;
    let created = create_remote(
        &f,
        &browser,
        &service.endpoint,
        "catalog",
        true,
        ("none", Value::Null),
    )
    .await;
    let id: Uuid = serde_json::from_value(created["id"].clone()).unwrap();
    sqlx::query("INSERT INTO connector_tools (organization_id,connector_id,tool_name,description,input_schema,schema_bytes)
        SELECT $1,$2,'z-padding-' || lpad(i::text,3,'0'),'Padding item',
               jsonb_build_object('type','object','examples',jsonb_build_array(repeat('x',65000))),65036
        FROM generate_series(1,256) AS i")
        .bind(f.scope.organization_id).bind(id).execute(&f.pool).await.unwrap();
    let token = pat(&f, &browser, "write").await;
    let call = |name, args| mcp(&f, &token, name, args);
    for (tool, query) in [
        (("call_read_tool", "connectors.list_connector_tools"), None),
        (
            ("call_read_tool", "connectors.discover_connector_tools"),
            Some("storage"),
        ),
    ] {
        for (scope, slug) in [
            ("workspace", "catalog"),
            ("workspace", "missing"),
            ("personal", "catalog"),
        ] {
            for limit in [0, 51] {
                let mut args = json!({"scope":scope,"connector":slug,"limit":limit});
                if let Some(query) = query {
                    args["query"] = json!(query);
                }
                let invalid = call(tool, args).await;
                assert_eq!(invalid["error"]["code"], -32602, "{invalid}");
            }
        }
    }
    let page = call(
        ("call_read_tool", "connectors.list_connector_tools"),
        json!({"scope":"workspace","connector":"catalog","offset":1,"limit":1,"detail":"full"}),
    )
    .await;
    assert_eq!(structured(&page)["next_offset"], 2);
    assert_eq!(structured(&page)["total"], 262);
    assert!(structured(&page)["items"][0]["input_schema"].is_object());
    let nested = call(
        ("call_read_tool", "connectors.discover_connector_tools"),
        json!({"query":"storage aisle","limit":1,"detail":"full"}),
    )
    .await;
    assert_eq!(structured(&nested)["items"][0]["tool"], "secondary");
    assert_eq!(
        structured(&nested)["items"][0]["server_instructions"],
        "Consult the warehouse manual."
    );
    let first = call(
        ("call_read_tool", "connectors.discover_connector_tools"),
        json!({"query":"GETHTTPSERVER","limit":1}),
    )
    .await;
    assert_eq!(structured(&first)["detail"], "full");
    assert_eq!(
        structured(&first)["items"][0]["annotations"]["readOnlyHint"],
        true
    );

    // Exercise the actual database projection: these endpoints must still work without their wide columns.
    sqlx::raw_sql("ALTER TABLE connector_tools DROP COLUMN input_schema, DROP COLUMN annotations_json;
        ALTER TABLE connectors DROP COLUMN encrypted_secret, DROP COLUMN key_version, DROP COLUMN server_instructions;")
        .execute(&f.pool).await.unwrap();
    let summary = call(
        ("call_read_tool", "connectors.list_connector_tools"),
        json!({"detail":"summary","offset":261,"limit":1}),
    )
    .await;
    assert_eq!(structured(&summary)["items"][0]["tool"], "z-padding-256");
    assert_eq!(structured(&summary)["next_offset"], Value::Null);
    let ranked = call(
        ("call_read_tool", "connectors.discover_connector_tools"),
        json!({"query":"storage aisle","limit":1,"detail":"summary"}),
    )
    .await;
    assert_eq!(structured(&ranked)["items"][0]["tool"], "secondary");
    let connectors = call(("call_read_tool", "connectors.list_connectors"), json!({})).await;
    assert_eq!(
        structured(&connectors)["items"][0],
        json!({
            "scope":"workspace", "slug":"catalog", "title":created["title"], "description":created["description"],
            "status":"ready", "tool_count":262,
        })
    );
}

#[tokio::test]
async fn connector_creation_uses_namespace_write_fences() {
    let Some((_db, f)) = make_fixture(true, false).await else {
        return;
    };
    let browser = owner(&f).await;
    for scope in ["organization", "workspace"] {
        let mut guard = f.pool.begin().await.unwrap();
        let lock = if scope == "organization" {
            sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR SHARE")
                .bind(f.scope.organization_id)
        } else {
            sqlx::query("SELECT id FROM workspaces WHERE (organization_id,id)=($1,$2) FOR SHARE")
                .bind(f.scope.organization_id)
                .bind(f.scope.workspace_id)
        };
        lock.execute(&mut *guard).await.unwrap();
        if scope == "organization" {
            tokio::time::timeout(
                Duration::from_secs(5),
                create_simple(&f, &browser, "personal", "shared-personal"),
            )
            .await
            .expect("personal creation shares Organization admission");
        }
        let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *guard)
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(create_simple(&f, &browser, scope, "exclusive"), async {
                loop {
                    let waiting: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid)))")
                        .bind(blocker).fetch_one(&f.pool).await.unwrap();
                    if waiting { break; }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                guard.commit().await.unwrap();
            })
        }).await.unwrap_or_else(|_| panic!("creation must wait on the exclusive {scope} fence"));
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "keep the coherence of the end-to-end fixture and assertions"
)]
async fn real_calls_audit_outcomes_without_retries_or_starving_kanban() {
    let Some((_db, f)) = make_fixture(true, false).await else {
        return;
    };
    let browser = owner(&f).await;
    let service = upstream(&[], true).await;
    let created = create_remote(
        &f,
        &browser,
        &service.endpoint,
        "warehouse",
        true,
        ("none", Value::Null),
    )
    .await;
    assert_eq!(created["status"], "ready", "{created}");
    let token = pat(&f, &browser, "write").await;
    let output = mcp(
        &f,
        &token,
        ("call_write_tool", "connectors.call_tool"),
        call_args("warehouse", json!({"audit_probe":"not an audit field"})),
    )
    .await;
    assert_eq!(structured(&output)["upstream"], "getHTTPServer");
    let output = mcp(
        &f,
        &token,
        ("call_write_tool", "connectors.call_tool"),
        call_args("warehouse", json!({"disconnect":true})),
    )
    .await;
    assert_eq!(structured(&output)["outcome_unknown"], true, "{output}");
    assert_eq!(
        service.state.calls.load(Ordering::SeqCst),
        2,
        "no reconnect or tool retries"
    );
    let results: Vec<Value> = sqlx::query_scalar(
        "SELECT details FROM audit_events WHERE operation='connector.call' ORDER BY occurred_at, id",
    )
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(results[0]["outcome"], "success");
    assert_eq!(results[1]["outcome"], "outcome_unknown");
    assert!(results.iter().all(|row| row["slug"] == "warehouse"
        && row["tool"] == "getHTTPServer"
        && row["duration_ms"].is_u64()));
    assert!(!results[0].to_string().contains("audit_probe"));

    let mut inflight = tokio::task::JoinSet::new();
    for _ in 0..64 {
        let app = f.app.clone();
        let token = token.clone();
        let mut arguments = call_args("warehouse", json!({"block":true}));
        arguments["workspace_id"] = json!(f.scope.workspace_id);
        inflight.spawn(async move {
            rpc(
                &app,
                &token,
                "tools/call",
                crate::common::mcp::call_params(
                    ("call_write_tool", "connectors.call_tool"),
                    arguments,
                ),
            )
            .await
        });
    }
    tokio::time::timeout(
        Duration::from_secs(15),
        service.state.seen_call.acquire_many(64),
    )
    .await
    .unwrap()
    .unwrap()
    .forget();
    let mut args = call_args("warehouse", json!({"block":true}));
    args["workspace_id"] = json!(f.scope.workspace_id);
    let (status, rejection) = rpc(
        &f.app,
        &token,
        "tools/call",
        crate::common::mcp::call_params(("call_write_tool", "connectors.call_tool"), args.clone()),
    )
    .await;
    assert_eq!(status, Status::SERVICE_UNAVAILABLE);
    assert_eq!(
        rejection,
        json!({"code":"mcp_admission_rejected","executed":false})
    );
    for (meta, target) in [
        ("call_read_tool", "connectors.call_tool"),
        ("call_connector_tool", "connectors.call_tool"),
        ("call_write_tool", "call_write_tool"),
    ] {
        let (status, rejected) = rpc(
            &f.app,
            &token,
            "tools/call",
            crate::common::mcp::call_params((meta, target), args.clone()),
        )
        .await;
        assert_ne!(status, Status::SERVICE_UNAVAILABLE, "{rejected}");
        assert!(rejected["error"].is_object(), "{rejected}");
    }
    let reads = tokio::time::timeout(Duration::from_secs(5), async {
        for tool in [
            ("call_read_tool", "kanban.list_boards"),
            ("call_read_tool", "channels.list_channels"),
        ] {
            let result = mcp(&f, &token, tool, Value::Object(Map::new())).await;
            assert!(result["result"].is_object(), "{result}");
        }
    })
    .await;
    service.state.continue_call.add_permits(64);
    reads.expect("local reads must complete while all connector tools remain blocked");
    while let Some(result) = inflight.join_next().await {
        let (status, result) = result.unwrap();
        assert_eq!(status, Status::OK);
        assert_eq!(structured(&result)["upstream"], "getHTTPServer");
    }
}

#[tokio::test]
async fn mcp_keeps_execution_outcome_when_audit_fails() {
    let Some((_db, f)) = make_fixture(true, false).await else {
        return;
    };
    let browser = owner(&f).await;
    let service = upstream(&[], true).await;
    create_remote(
        &f,
        &browser,
        &service.endpoint,
        "warehouse",
        true,
        ("none", Value::Null),
    )
    .await;
    sqlx::query("ALTER TABLE audit_events ADD CONSTRAINT reject_connector_audit CHECK (operation <> 'connector.call')")
        .execute(&f.pool).await.unwrap();
    let token = pat(&f, &browser, "write").await;
    let complete = mcp(
        &f,
        &token,
        ("call_write_tool", "connectors.call_tool"),
        call_args("warehouse", json!({})),
    )
    .await;
    assert_eq!(
        structured(&complete)["upstream"],
        "getHTTPServer",
        "{complete}"
    );
    let disconnected = mcp(
        &f,
        &token,
        ("call_write_tool", "connectors.call_tool"),
        call_args("warehouse", json!({"disconnect":true})),
    )
    .await;
    assert_eq!(
        structured(&disconnected)["outcome_unknown"],
        true,
        "{disconnected}"
    );
    assert_eq!(service.state.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn mcp_reports_executed_when_upstream_result_cannot_fit_response_envelope() {
    let Some((_db, f)) = make_fixture(true, false).await else {
        return;
    };
    let browser = owner(&f).await;
    let service = upstream(&[], true).await;
    create_remote(
        &f,
        &browser,
        &service.endpoint,
        "warehouse",
        true,
        ("none", Value::Null),
    )
    .await;
    let token = pat(&f, &browser, "write").await;
    let mut arguments = call_args("warehouse", json!({"oversize":true}));
    arguments["workspace_id"] = json!(f.scope.workspace_id);
    // The upstream response fits its own transport limit, but not this caller's MCP envelope.
    let (status, response) = rpc_request(
        &f.app,
        &token,
        json!({"jsonrpc":"2.0","id":"i".repeat(256 * 1024),
        "method":"tools/call","params":crate::common::mcp::call_params(("call_write_tool", "connectors.call_tool"), arguments)}),
    )
    .await;
    assert_eq!(status, Status::OK);
    assert_eq!(response["result"]["isError"], true);
    let result = structured(&response);
    assert_eq!(result["code"], "response_too_large", "{result}");
    assert_eq!(result["executed"], true);
    assert_eq!(service.state.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn remote_call_deadline_reports_unknown_without_retry() {
    let Some((_db, f)) = make_fixture(true, false).await else {
        return;
    };
    let service = upstream(&[], true).await;
    let browser = owner(&f).await;
    mutation(
        &f,
        &browser,
        Method::POST,
        "",
        json!({"scope":"workspace","slug":"warehouse","title":"Warehouse",
            "endpoint_url":service.endpoint,"auth_kind":"none","refresh":true}),
        Status::CREATED,
    )
    .await;
    let token = pat(&f, &browser, "write").await;
    let budget = Duration::from_secs(45);
    let watchdog = std::time::Instant::now() + Duration::from_secs(15);
    let earliest_deadline = tokio::time::Instant::now() + budget;
    let mut request = std::pin::pin!(mcp(
        &f,
        &token,
        ("call_write_tool", "connectors.call_tool"),
        call_args("warehouse", json!({"block":true})),
    ));
    tokio::select! {
        response = &mut request => panic!("call returned before the upstream blocked: {response}"),
        seen = tokio::time::timeout(Duration::from_secs(10), service.state.seen_call.acquire()) => {
            seen.expect("the real MCP handshake and submission must finish").unwrap().forget();
        }
    }
    let latest_deadline = tokio::time::Instant::now() + budget;
    assert_eq!(service.state.calls.load(Ordering::SeqCst), 1);

    // The timer started between entry and upstream submission. Jump to just
    // before its earliest deadline, then give real I/O a chance to finish: a
    // single poll could miss an early timeout still writing its audit event.
    tokio::time::pause();
    let before_deadline = (earliest_deadline - tokio::time::Instant::now())
        .checked_sub(Duration::from_millis(250))
        .expect("the handshake must leave time before the earliest deadline");
    tokio::time::advance(before_deadline).await;
    tokio::time::resume();
    let tick = Duration::from_millis(1);
    tokio::select! {
        biased;
        () = tokio::time::sleep_until(earliest_deadline - tick) => {},
        response = &mut request => panic!("call completed before the 45s deadline: {response}"),
    }

    // Cross the latest possible deadline and resume before polling real I/O.
    tokio::time::pause();
    tokio::time::advance(
        latest_deadline.saturating_duration_since(tokio::time::Instant::now()) + tick,
    )
    .await;
    tokio::time::resume();

    let response = tokio::time::timeout(
        watchdog
            .saturating_duration_since(std::time::Instant::now())
            .min(Duration::from_secs(5)),
        request,
    )
    .await
    .expect("crossing the production deadline must return a tool result");
    assert_eq!(response["result"]["isError"], true);
    let result = structured(&response);
    assert_eq!(result["code"], "connector_call_failed", "{response}");
    assert_eq!(result["outcome_unknown"], true, "{response}");
    assert_eq!(result.get("executed"), Some(&Value::Null), "{response}");
    assert_eq!(service.state.calls.load(Ordering::SeqCst), 1);
    let audits: Vec<Value> =
        sqlx::query_scalar("SELECT details FROM audit_events WHERE operation='connector.call'")
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert_eq!(audits.len(), 1, "{audits:?}");
    assert_eq!(audits[0]["outcome"], "outcome_unknown");
}

#[tokio::test]
async fn mcp_human_tiers_viewer_and_machine_auth() {
    let Some((_db, f)) = make_fixture(true, false).await else {
        return;
    };
    let admin = owner(&f).await;
    let (member, _) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("connector-member@example.test"),
            None,
        )
        .await,
    )
    .await;
    let (viewer, info) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("connector-viewer@example.test"),
            None,
        )
        .await,
    )
    .await;
    sqlx::query("UPDATE organization_members SET role='viewer' WHERE account_id=$1")
        .bind(serde_json::from_value::<Uuid>(info["account_id"].clone()).unwrap())
        .execute(&f.pool)
        .await
        .unwrap();
    create_simple(&f, &admin, "organization", "org").await;
    create_simple(&f, &admin, "workspace", "workspace").await;
    create_simple(&f, &admin, "personal", "owner-only").await;
    create_simple(&f, &member, "personal", "member-only").await;
    let token = pat(&f, &member, "write").await;
    let response = mcp(
        &f,
        &token,
        ("call_read_tool", "connectors.list_connectors"),
        json!({}),
    )
    .await;
    let slugs: Vec<_> = structured(&response)["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, ["org", "workspace", "member-only"]);
    let discover = || json!({"name":"discover_tools","arguments":{}});
    let (_, tools) = rpc(&f.app, &token, "tools/call", discover()).await;
    assert!(crate::common::mcp::discovered_names(&tools).contains(&"connectors.call_tool"));
    let view_token = pat(&f, &viewer, "read").await;
    let (_, tools) = rpc(&f.app, &view_token, "tools/call", discover()).await;
    assert!(!crate::common::mcp::discovered_names(&tools).contains(&"connectors.call_tool"));
    assert!(
        mcp(
            &f,
            &view_token,
            ("call_read_tool", "connectors.list_connectors"),
            json!({})
        )
        .await["error"]
            .is_object()
    );
    let (_, machine) = crate::dispatch::http::enroll(&f, &admin).await;
    let (status, _) = rpc(&f.app, &machine, "tools/list", json!({})).await;
    assert_eq!(status, Status::UNAUTHORIZED);
}

mod oauth {
    use std::collections::BTreeMap;

    use axum::{
        Json,
        extract::Query,
        routing::{get, post},
    };
    use base64::{
        Engine as _,
        engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    };
    use sha2::{Digest as _, Sha256};
    use sqlx::ConnectOptions as _;
    use url::{Url, form_urlencoded};

    use super::*;
    use crate::common::auth::{ORIGIN, build};

    const STATIC_ID: &str = "static client:fixture";
    const STATIC_SECRET: &str = "test-secret:+ fixture";
    const DYNAMIC_ID: &str = "dcr-fixture-client";
    const CODE: &str = "fixture-authorization-code";

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Mode {
        Dynamic,
        Basic,
        Post,
    }

    impl Mode {
        const fn client_id(self) -> &'static str {
            match self {
                Self::Dynamic => DYNAMIC_ID,
                _ => STATIC_ID,
            }
        }

        fn credentials(self, issuer: &str) -> Value {
            match self {
                Self::Dynamic => Value::Null,
                Self::Basic | Self::Post => json!({"oauth_client": {
                    "issuer": issuer, "client_id": STATIC_ID, "client_secret": STATIC_SECRET, "scopes": ["tools:read"],
                    "token_endpoint_auth_method": if self == Self::Basic { "client_secret_basic" } else { "client_secret_post" }
                }}),
            }
        }
    }

    struct AuthorizationServer {
        resource: String,
        issuer: String,
        mode: Mode,
        short_lived: bool,
        short_secrets: AtomicBool,
        omit_initial_refresh: AtomicBool,
        generation: AtomicUsize,
        registrations: AtomicUsize,
        exchanges: AtomicUsize,
        refreshes: AtomicUsize,
        code_challenge: Mutex<Option<String>>,
        hold_exchange: AtomicBool,
        seen_exchange: Semaphore,
        continue_exchange: Semaphore,
        hold_refresh: AtomicBool,
        seen_refresh: Semaphore,
        continue_refresh: Semaphore,
        failure: Mutex<Option<RefreshFailure>>,
    }

    #[derive(Clone, Copy)]
    enum RefreshFailure {
        InvalidGrant,
        LostResponse,
    }

    impl AuthorizationServer {
        fn redirect(&self) -> String {
            let hash = hex::encode(&Sha256::digest(self.issuer.as_bytes())[..16]);
            format!("{ORIGIN}{BROWSER}/connectors/oauth/callback/{hash}")
        }

        fn metadata(&self) -> Value {
            let mut metadata = json!({
                "issuer": self.issuer,
                "authorization_endpoint": format!("{}/authorize", self.issuer),
                "token_endpoint": format!("{}/token", self.issuer),
                "code_challenge_methods_supported": ["S256"],
                "authorization_response_iss_parameter_supported": self.mode == Mode::Dynamic,
            });
            if self.mode == Mode::Dynamic {
                metadata["registration_endpoint"] = json!(format!("{}/register", self.issuer));
            }
            metadata
        }
    }

    async fn authorize(
        State(as_): State<Arc<AuthorizationServer>>,
        Query(params): Query<BTreeMap<String, String>>,
    ) -> Redirect {
        assert_eq!(params["response_type"], "code");
        assert_eq!(params["client_id"], as_.mode.client_id());
        assert_eq!(params["resource"], as_.resource);
        assert_eq!(params["redirect_uri"], as_.redirect());
        assert_eq!(params["scope"], "tools:read");
        assert_eq!(params["code_challenge_method"], "S256");
        assert!(!params.contains_key("client_secret"));
        *as_.code_challenge.lock().unwrap() = Some(params["code_challenge"].clone());
        let mut callback = Url::parse(&as_.redirect()).unwrap();
        callback
            .query_pairs_mut()
            .append_pair("code", CODE)
            .append_pair("state", &params["state"]);
        if as_.mode == Mode::Dynamic {
            callback.query_pairs_mut().append_pair("iss", &as_.issuer);
        }
        Redirect::temporary(callback.as_str())
    }

    async fn register(
        State(as_): State<Arc<AuthorizationServer>>,
        Json(body): Json<Value>,
    ) -> impl IntoResponse {
        as_.registrations.fetch_add(1, Ordering::SeqCst);
        assert_eq!(as_.mode, Mode::Dynamic);
        assert_eq!(body["redirect_uris"], json!([as_.redirect()]));
        assert_eq!(
            body["grant_types"],
            json!(["authorization_code", "refresh_token"])
        );
        assert_eq!(body["response_types"], json!(["code"]));
        assert_eq!(body["token_endpoint_auth_method"], "none");
        (
            Status::CREATED,
            Json(json!({"client_id": DYNAMIC_ID, "token_endpoint_auth_method": "none"})),
        )
    }

    async fn token(
        State(as_): State<Arc<AuthorizationServer>>,
        headers: HeaderMap,
        body: String,
    ) -> Response {
        let params: BTreeMap<_, _> = form_urlencoded::parse(body.as_bytes())
            .into_owned()
            .collect();
        assert_eq!(params["resource"], as_.resource);
        match as_.mode {
            Mode::Dynamic => {
                assert_eq!(params["client_id"], DYNAMIC_ID);
                assert!(!params.contains_key("client_secret"));
                assert!(!headers.contains_key(header::AUTHORIZATION));
            }
            Mode::Basic => {
                let expected =
                    STANDARD.encode(b"static+client%3Afixture:test-secret%3A%2B+fixture");
                assert_eq!(headers[header::AUTHORIZATION], format!("Basic {expected}"));
                assert!(!params.contains_key("client_secret"));
            }
            Mode::Post => {
                assert_eq!(params["client_id"], STATIC_ID);
                let expected = if as_.short_secrets.load(Ordering::SeqCst) {
                    "sN8"
                } else {
                    STATIC_SECRET
                };
                assert_eq!(params["client_secret"], expected);
                assert!(!headers.contains_key(header::AUTHORIZATION));
            }
        }
        let generation = match params["grant_type"].as_str() {
            "authorization_code" => {
                as_.exchanges.fetch_add(1, Ordering::SeqCst);
                assert_eq!(params["code"], CODE);
                assert_eq!(params["redirect_uri"], as_.redirect());
                let hashed =
                    URL_SAFE_NO_PAD.encode(Sha256::digest(params["code_verifier"].as_bytes()));
                assert_eq!(
                    as_.code_challenge.lock().unwrap().as_deref(),
                    Some(hashed.as_str())
                );
                if as_.hold_exchange.swap(false, Ordering::SeqCst) {
                    as_.seen_exchange.add_permits(1);
                    as_.continue_exchange.acquire().await.unwrap().forget();
                }
                0
            }
            "refresh_token" => {
                as_.refreshes.fetch_add(1, Ordering::SeqCst);
                let generation = as_.generation.load(Ordering::SeqCst);
                let previous_refresh = if generation == 3 && as_.short_lived {
                    2
                } else {
                    generation
                };
                assert_eq!(params["refresh_token"], refresh_token(previous_refresh));
                if as_.hold_refresh.swap(false, Ordering::SeqCst) {
                    as_.seen_refresh.add_permits(1);
                    as_.continue_refresh.acquire().await.unwrap().forget();
                }
                let failure = *as_.failure.lock().unwrap();
                match failure {
                    Some(RefreshFailure::InvalidGrant) => return (Status::BAD_REQUEST, Json(json!({"error": "invalid_grant", "error_description": params["refresh_token"]}))).into_response(),
                    Some(RefreshFailure::LostResponse) => {
                        as_.generation.fetch_add(1, Ordering::SeqCst);
                        let broken = futures_util::stream::once(std::future::ready(Err::<String, _>(io::Error::other("lost rotation response"))));
                        return Response::new(Body::from_stream(broken));
                    }
                    None => generation + 1,
                }
            }
            other => panic!("unexpected grant type {other}"),
        };
        as_.generation.store(generation, Ordering::SeqCst);
        let mut payload = json!({"token_type": "Bearer", "access_token": access_token(generation),
            "scope":"tools:read", "expires_in": if as_.short_lived && generation <= 3 { 45 } else { 600 }
        });
        if !(generation == 0 && as_.omit_initial_refresh.load(Ordering::SeqCst)
            || generation == 3 && as_.short_lived)
        {
            payload["refresh_token"] = json!(refresh_token(generation));
        }
        if as_.short_secrets.load(Ordering::SeqCst) {
            payload["access_token"] = json!("aQ2");
            payload["refresh_token"] = json!("rK5");
            payload["scope"] = json!("tools:read aQ2 rK5 sN8");
        }
        Json(payload).into_response()
    }

    fn access_token(generation: usize) -> String {
        format!("fixture-oauth-access-token-{generation}")
    }
    fn refresh_token(generation: usize) -> String {
        format!("fixture-oauth-refresh-token-{generation}")
    }

    struct Gate {
        hold: AtomicBool,
        seen: Semaphore,
        resume: Semaphore,
    }

    impl Gate {
        fn new() -> Self {
            Self {
                hold: false.into(),
                seen: Semaphore::new(0),
                resume: Semaphore::new(0),
            }
        }

        async fn wait(&self) {
            self.seen.add_permits(1);
            self.resume.acquire().await.unwrap().forget();
        }
    }

    struct ResourceBehavior {
        issuers: Mutex<Vec<String>>,
        challenge_scope: AtomicBool,
        reject_access: AtomicBool,
        probe: Gate,
        reject_tool: Gate,
    }

    struct OAuthPeer {
        as_: Arc<AuthorizationServer>,
        resource: Arc<ResourceBehavior>,
        mcp: Arc<Peer>,
        tasks: [JoinHandle<io::Result<()>>; 2],
    }

    impl Drop for OAuthPeer {
        fn drop(&mut self) {
            for task in &self.tasks {
                task.abort();
            }
        }
    }

    fn authorization_app(state: Arc<AuthorizationServer>) -> Router {
        let metadata_path = match state.mode {
            Mode::Dynamic => "/.well-known/oauth-authorization-server/tenant",
            Mode::Basic => "/.well-known/openid-configuration/tenant",
            Mode::Post => "/tenant/.well-known/openid-configuration",
        };
        Router::new()
            .route(
                metadata_path,
                get(|State(state): State<Arc<AuthorizationServer>>| async move {
                    Json(state.metadata())
                }),
            )
            .route("/tenant/authorize", get(authorize))
            .route("/tenant/token", post(token))
            .route("/tenant/register", post(register))
            .with_state(state)
    }

    async fn oauth_peer(mode: Mode, short_lived: bool) -> OAuthPeer {
        let resource = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let resource_address = resource.local_addr().unwrap();
        let as_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let as_ = Arc::new(AuthorizationServer {
            resource: format!("http://{resource_address}/mcp"),
            issuer: format!("http://{}/tenant", as_listener.local_addr().unwrap()),
            mode,
            short_lived,
            short_secrets: false.into(),
            omit_initial_refresh: false.into(),
            generation: 0.into(),
            registrations: 0.into(),
            exchanges: 0.into(),
            refreshes: 0.into(),
            code_challenge: Mutex::new(None),
            hold_exchange: false.into(),
            seen_exchange: Semaphore::new(0),
            continue_exchange: Semaphore::new(0),
            hold_refresh: false.into(),
            seen_refresh: Semaphore::new(0),
            continue_refresh: Semaphore::new(0),
            failure: Mutex::new(None),
        });
        let authority = authorization_app(as_.clone());

        let behavior = Arc::new(ResourceBehavior {
            issuers: Mutex::new(vec![as_.issuer.clone()]),
            challenge_scope: true.into(),
            reject_access: false.into(),
            probe: Gate::new(),
            reject_tool: Gate::new(),
        });
        let mcp = mcp_peer(HeaderMap::new());
        let resource_app = resource_app(
            as_.clone(),
            mcp.clone(),
            behavior.clone(),
            &resource_address.to_string(),
        );
        OAuthPeer {
            as_,
            resource: behavior,
            mcp,
            tasks: [
                tokio::spawn(async move { axum::serve(as_listener, authority).await }),
                tokio::spawn(async move { axum::serve(resource, resource_app).await }),
            ],
        }
    }

    fn resource_app(
        as_: Arc<AuthorizationServer>,
        mcp: Arc<Peer>,
        behavior: Arc<ResourceBehavior>,
        address: &str,
    ) -> Router {
        let mode = as_.mode;
        let handler = Handler(mcp.clone());
        let service = StreamableHttpService::new(
            move || Ok(handler.clone()),
            Arc::new(LocalSessionManager::default()),
            StreamableHttpServerConfig::default()
                .with_json_response(true)
                .with_allowed_hosts([address.to_owned()]),
        );
        let location = match mode {
            Mode::Dynamic => "/protected-metadata",
            Mode::Basic => "/.well-known/oauth-protected-resource/mcp",
            Mode::Post => "/.well-known/oauth-protected-resource",
        };
        let challenge_url = format!("http://{address}{location}");
        let check_auth = {
            let state = as_.clone();
            let behavior = behavior.clone();
            move |request: Request, next: Next| {
                authorize_resource(
                    request,
                    next,
                    state.clone(),
                    behavior.clone(),
                    mcp.clone(),
                    challenge_url.clone(),
                )
            }
        };
        Router::new()
            .route_service("/mcp", service)
            .route_layer(middleware::from_fn(check_auth))
            .route(
                location,
                get(move || {
                    let state = as_.clone();
                    let behavior = behavior.clone();
                    async move {
                        Json(json!({"resource":state.resource,
                        "authorization_servers":*behavior.issuers.lock().unwrap(),
                        "scopes_supported":["tools:fallback", "catalog:read"]}))
                    }
                }),
            )
    }

    async fn authorize_resource(
        request: Request,
        next: Next,
        state: Arc<AuthorizationServer>,
        behavior: Arc<ResourceBehavior>,
        mcp: Arc<Peer>,
        challenge_url: String,
    ) -> Response {
        if request.method() == Method::GET {
            return Status::METHOD_NOT_ALLOWED.into_response();
        }
        let is_post = request.method() == Method::POST;
        if let Some(auth) = request.headers().get(header::AUTHORIZATION) {
            let expected = if state.short_secrets.load(Ordering::SeqCst) {
                "Bearer aQ2".to_owned()
            } else {
                format!(
                    "Bearer {}",
                    access_token(state.generation.load(Ordering::SeqCst))
                )
            };
            if auth == expected.as_str() && !behavior.reject_access.load(Ordering::SeqCst) {
                if !is_post || !behavior.reject_tool.hold.load(Ordering::SeqCst) {
                    return next.run(request).await;
                }
                let (parts, body) = request.into_parts();
                let bytes = to_bytes(body, 256 * 1024).await.unwrap();
                let msg: Value = serde_json::from_slice(&bytes).unwrap();
                if msg["method"] == "tools/call"
                    && behavior.reject_tool.hold.swap(false, Ordering::SeqCst)
                {
                    behavior.reject_tool.wait().await;
                } else {
                    return next
                        .run(Request::from_parts(parts, Body::from(bytes)))
                        .await;
                }
            }
            // Track denied RPCs, not the best-effort DELETE used to close an MCP session.
            if is_post {
                mcp.unauthorized.fetch_add(1, Ordering::SeqCst);
            }
        } else {
            assert_eq!(request.method(), Method::POST);
            assert_eq!(
                request.headers()[header::ACCEPT],
                "application/json, text/event-stream"
            );
            assert_eq!(request.headers()[header::CONTENT_TYPE], "application/json");
            let bytes = to_bytes(request.into_body(), 4096).await.unwrap();
            let msg: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(msg["jsonrpc"], "2.0");
            assert_eq!(msg["method"], "initialize");
            assert_eq!(msg["params"]["protocolVersion"], "2025-11-25");
            if behavior.probe.hold.load(Ordering::SeqCst) {
                behavior.probe.wait().await;
            }
            if state.mode == Mode::Dynamic {
                let scope = if behavior.challenge_scope.load(Ordering::SeqCst) {
                    ", scope=\"tools:read\""
                } else {
                    ""
                };
                let challenge = format!(
                    "Basic realm=\"ignored, realm\", Bearer resource_metadata=\"{challenge_url}\"{scope}"
                );
                return (
                    Status::UNAUTHORIZED,
                    [(header::WWW_AUTHENTICATE, challenge)],
                )
                    .into_response();
            }
        }
        Status::UNAUTHORIZED.into_response()
    }

    async fn create(f: &Fixture, browser: &Browser, peer: &OAuthPeer, slug: &str) -> Value {
        let mut credentials = peer.as_.mode.credentials(&peer.as_.issuer);
        if peer.as_.short_secrets.load(Ordering::SeqCst) {
            credentials["oauth_client"]["client_secret"] = json!("sN8");
        }
        mutation(
            f,
            browser,
            Method::POST,
            "",
            json!({ "scope": "workspace", "slug": slug,
                "title":"OAuth fixture", "endpoint_url":peer.as_.resource, "auth_kind":"oauth2",
                "preset_key":"linear", "refresh":true, "credentials":credentials
            }),
            Status::CREATED,
        )
        .await
    }

    async fn start(f: &Fixture, browser: &Browser, id: &str, status: Status) -> Value {
        mutation(
            f,
            browser,
            Method::POST,
            &format!("/{id}/oauth/start"),
            Value::Null,
            status,
        )
        .await
    }

    async fn authorize_url(f: &Fixture, browser: &Browser, id: &str) -> Url {
        let response = start(f, browser, id, Status::OK).await;
        assert!(response["expires_at"].is_string());
        assert!(!response.to_string().contains(STATIC_SECRET));
        let auth_url = response["authorization_url"].as_str().unwrap();
        let redirect = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
            .get(auth_url)
            .send()
            .await
            .unwrap();
        assert_eq!(redirect.status(), Status::TEMPORARY_REDIRECT);
        Url::parse(redirect.headers()[header::LOCATION].to_str().unwrap()).unwrap()
    }

    async fn callback(app: &Router, browser: &Browser, url: &Url, connected: bool) {
        let request = Request::get(&url[url::Position::BeforePath..])
            .header(header::COOKIE, &browser.cookie)
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), Status::SEE_OTHER);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(response.headers()[header::REFERRER_POLICY], "no-referrer");
        assert_eq!(
            response.headers()[header::LOCATION],
            if connected {
                "/account?oauth=connected"
            } else {
                "/account?oauth=error"
            }
        );
    }

    async fn link(f: &Fixture, browser: &Browser, id: &str) {
        callback(&f.app, browser, &authorize_url(f, browser, id).await, true).await;
    }

    #[tokio::test]
    #[expect(
        clippy::too_many_lines,
        reason = "keep the coherence of the end-to-end fixture and assertions"
    )]
    async fn dcr_pkce_callback_populates_catalog_and_presets() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let presets = expect(
            call(
                &f.app,
                Method::GET,
                &format!("{BROWSER}/connectors/presets"),
                Value::Null,
                Some(&browser),
            )
            .await,
            Status::OK,
        )
        .await;
        assert_eq!(presets[0]["key"], "github");
        assert_eq!(
            presets[0]["endpoint_url"],
            "https://api.githubcopilot.com/mcp/"
        );
        assert_eq!(presets[0]["auth_kind"], "bearer");
        assert_eq!(presets[1]["key"], "linear");
        assert_eq!(presets[1]["auth_kind"], "oauth2");
        assert_eq!(presets[2]["key"], "notion");
        assert_eq!(presets[2]["endpoint_url"], "https://mcp.notion.com/mcp");
        let peer = oauth_peer(Mode::Dynamic, false).await;
        let created = create(&f, &browser, &peer, "oauth-dcr").await;
        let id = created["id"].as_str().unwrap();
        assert_eq!(created["preset_key"], "linear");
        assert_eq!(created["status"], "needs_auth");
        assert_eq!(created["oauth_connected"], false);
        assert_eq!(created["tool_count"], 0);
        let pat = pat(&f, &browser, "write").await;
        assert_eq!(
            structured(
                &mcp(
                    &f,
                    &pat,
                    ("call_write_tool", "connectors.call_tool"),
                    call_args("oauth-dcr", json!({}))
                )
                .await
            )["code"],
            "needs_auth"
        );
        link(&f, &browser, id).await;
        let detail = mutation(
            &f,
            &browser,
            Method::GET,
            &format!("/{id}"),
            Value::Null,
            Status::OK,
        )
        .await;
        let summary = &detail["connector"];
        assert_eq!(summary["configuration_revision"], 2);
        assert_eq!(summary["oauth_scope"], "tools:read");
        assert!(summary["oauth_expires_at"].is_string());
        assert_eq!(summary["has_secret"], true);
        assert_eq!(summary["oauth_connected"], true);
        assert_eq!(summary["oauth_has_static_client"], false);
        assert_eq!(summary["tool_count"], 6);
        assert!(!detail.to_string().contains(&access_token(0)));
        assert!(!detail.to_string().contains(&refresh_token(0)));
        assert_eq!(peer.as_.registrations.load(Ordering::SeqCst), 1);
        assert_eq!(peer.as_.exchanges.load(Ordering::SeqCst), 1);
        let listed = mcp(
            &f,
            &pat,
            ("call_read_tool", "connectors.list_connectors"),
            json!({}),
        )
        .await;
        assert_eq!(structured(&listed)["items"][0]["status"], "ready");
        let discovered = mcp(
            &f,
            &pat,
            ("call_read_tool", "connectors.discover_connector_tools"),
            json!({"query":"http server"}),
        )
        .await;
        assert_eq!(structured(&discovered)["items"][0]["tool"], "getHTTPServer");
        let invoked = mcp(
            &f,
            &pat,
            ("call_write_tool", "connectors.call_tool"),
            call_args("oauth-dcr", json!({})),
        )
        .await;
        assert_eq!(structured(&invoked)["upstream"], "getHTTPServer");
        for secret in [access_token(0), refresh_token(0)] {
            *peer.mcp.echo_credential.lock().unwrap() = secret.clone();
            let result = mcp(
                &f,
                &pat,
                ("call_write_tool", "connectors.call_tool"),
                call_args("oauth-dcr", json!({"echo_credential":true})),
            )
            .await;
            assert_eq!(structured(&result)["outcome_unknown"], true);
            assert!(!result.to_string().contains(&secret));
        }
        assert_eq!(peer.mcp.unauthorized.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn short_oauth_credentials_are_removed_from_scope_and_exact_json_echoes() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let peer = oauth_peer(Mode::Post, false).await;
        peer.as_.short_secrets.store(true, Ordering::SeqCst);
        let created = create(&f, &browser, &peer, "oauth-short").await;
        let id = created["id"].as_str().unwrap();
        link(&f, &browser, id).await;
        let summary = connector(&f, &browser, id).await;
        assert_eq!(summary["oauth_scope"], Value::Null);
        assert_eq!(summary["oauth_connected"], true);
        let token = pat(&f, &browser, "write").await;
        for credential in ["aQ2", "rK5", "sN8", "Bearer aQ2"] {
            *peer.mcp.echo_credential.lock().unwrap() = credential.to_owned();
            let result = mcp(
                &f,
                &token,
                ("call_write_tool", "connectors.call_tool"),
                call_args("oauth-short", json!({"echo_exact":true})),
            )
            .await;
            assert_eq!(structured(&result)["outcome_unknown"], true, "{result}");
            assert!(!result.to_string().contains(credential));
        }
        *peer.mcp.echo_credential.lock().unwrap() = "unit-aQ2-name".to_owned();
        let result = mcp(
            &f,
            &token,
            ("call_write_tool", "connectors.call_tool"),
            call_args("oauth-short", json!({"echo_exact":true})),
        )
        .await;
        assert_eq!(structured(&result)["echo"], "unit-aQ2-name");
    }

    #[tokio::test]
    async fn static_clients_use_basic_or_form_auth_and_oidc_fallback() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let pat = pat(&f, &browser, "write").await;
        for (mode, slug) in [(Mode::Basic, "oauth-basic"), (Mode::Post, "oauth-post")] {
            let peer = oauth_peer(mode, false).await;
            let absent = create_remote(
                &f,
                &browser,
                &peer.as_.resource,
                &format!("{slug}-missing"),
                false,
                ("oauth2", Value::Null),
            )
            .await;
            let bad_start = mutation(
                &f,
                &browser,
                Method::POST,
                &format!("/{}/oauth/start", absent["id"].as_str().unwrap()),
                Value::Null,
                Status::BAD_REQUEST,
            )
            .await;
            assert!(
                bad_start["message"]
                    .as_str()
                    .unwrap()
                    .contains("configure static OAuth")
            );
            let created = create(&f, &browser, &peer, slug).await;
            let id = created["id"].as_str().unwrap();
            assert_eq!(created["has_secret"], true);
            assert_eq!(created["oauth_has_static_client"], true);
            assert!(!created.to_string().contains(STATIC_SECRET));
            link(&f, &browser, id).await;
            assert_eq!(peer.as_.registrations.load(Ordering::SeqCst), 0);
            assert_eq!(peer.as_.exchanges.load(Ordering::SeqCst), 1);
            *peer.mcp.echo_credential.lock().unwrap() = STATIC_SECRET.into();
            let echoed = mcp(
                &f,
                &pat,
                ("call_write_tool", "connectors.call_tool"),
                call_args(slug, json!({"echo_credential":true})),
            )
            .await;
            assert_eq!(structured(&echoed)["outcome_unknown"], true);
            assert!(!echoed.to_string().contains(STATIC_SECRET));
            let pending = authorize_url(&f, &browser, id).await;
            let revision = connector(&f, &browser, id).await["configuration_revision"]
                .as_i64()
                .unwrap();
            let disconnected = mutation(
                &f,
                &browser,
                Method::POST,
                &format!("/{id}/oauth/disconnect?expected_revision={revision}"),
                Value::Null,
                Status::OK,
            )
            .await;
            assert_eq!(disconnected["status"], "needs_auth");
            assert_eq!(disconnected["oauth_connected"], false);
            assert_eq!(disconnected["oauth_has_static_client"], true);
            assert_eq!(disconnected["tool_count"], 0);
            callback(&f.app, &browser, &pending, false).await;
            let reauthorize = authorize_url(&f, &browser, id).await;
            let changed = mutation(&f, &browser, Method::PATCH, &format!("/{id}"), json!({
                "expected_revision":disconnected["configuration_revision"], "preset_key":null, "credentials":mode.credentials(&peer.as_.issuer)
            }), Status::OK).await;
            assert_eq!(changed["preset_key"], Value::Null);
            callback(&f.app, &browser, &reauthorize, false).await;
            link(&f, &browser, id).await;
        }
    }

    async fn reached(semaphore: &Semaphore) {
        tokio::time::timeout(Duration::from_secs(5), semaphore.acquire())
            .await
            .unwrap()
            .unwrap()
            .forget();
    }

    #[tokio::test]
    async fn callback_binds_session_issuer_state_and_configuration_revision() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let another_session = owner(&f).await;
        let peer = oauth_peer(Mode::Dynamic, false).await;
        let created = create(&f, &browser, &peer, "oauth-fenced").await;
        let id = created["id"].as_str().unwrap();
        let url = authorize_url(&f, &browser, id).await;
        callback(&f.app, &another_session, &url, false).await;
        callback(&f.app, &browser, &url, true).await;
        callback(&f.app, &browser, &url, false).await;
        for violation in ["iss", "missing-iss", "issuer-hash"] {
            let mut url = authorize_url(&f, &browser, id).await;
            if violation == "issuer-hash" {
                url.set_path(&format!(
                    "{BROWSER}/connectors/oauth/callback/00000000000000000000000000000000"
                ));
            } else {
                let fields: Vec<_> = url
                    .query_pairs()
                    .into_owned()
                    .filter(|(key, _)| key != "iss")
                    .collect();
                url.query_pairs_mut().clear().extend_pairs(fields);
                if violation == "iss" {
                    url.query_pairs_mut()
                        .append_pair("iss", "https://unrelated.example.test");
                }
            }
            callback(&f.app, &browser, &url, false).await;
        }
        let expired = authorize_url(&f, &browser, id).await;
        sqlx::query("UPDATE connector_auth_flows SET expires_at = statement_timestamp() - interval '1 second' WHERE connector_id = $1")
            .bind(Uuid::parse_str(id).unwrap()).execute(&f.pool).await.unwrap();
        callback(&f.app, &browser, &expired, false).await;
        assert_eq!(peer.as_.exchanges.load(Ordering::SeqCst), 1);
        let url = authorize_url(&f, &browser, id).await;
        peer.as_.hold_exchange.store(true, Ordering::SeqCst);
        let pending = tokio::spawn({
            let app = f.app.clone();
            let browser = browser.clone();
            async move { callback(&app, &browser, &url, false).await }
        });
        reached(&peer.as_.seen_exchange).await;
        let claimed = connector(&f, &browser, id).await;
        let changed = mutation(
            &f,
            &browser,
            Method::PATCH,
            &format!("/{id}"),
            json!({
                "expected_revision":claimed["configuration_revision"], "endpoint_url":"https://another.example.test/mcp"
            }),
            Status::OK,
        )
        .await;
        peer.as_.continue_exchange.add_permits(1);
        pending.await.unwrap();
        let detail = mutation(
            &f,
            &browser,
            Method::GET,
            &format!("/{id}"),
            Value::Null,
            Status::OK,
        )
        .await;
        assert_eq!(detail["connector"], changed);
        assert_eq!(changed["endpoint_url"], "https://another.example.test/mcp");
        assert_eq!(changed["status"], "needs_auth");
        assert_eq!(changed["has_secret"], false);
        assert_eq!(changed["tool_count"], 0);
    }

    #[tokio::test]
    async fn two_replicas_claim_one_refresh_and_use_the_rotated_credential() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let peer = oauth_peer(Mode::Dynamic, true).await;
        let created = create(&f, &browser, &peer, "oauth-rotation").await;
        link(&f, &browser, created["id"].as_str().unwrap()).await;
        // The callback's catalog refresh consumes generation zero; generation one is still within skew.
        assert_eq!(peer.as_.refreshes.load(Ordering::SeqCst), 1);
        let pat = pat(&f, &browser, "write").await;
        let workspace = f.scope.workspace_id;
        let (replica, _) = build(ServerConfig {
            database_url: Some(secret(f.pool.connect_options().to_url_lossy().to_string())),
            connector_allow_private_http: true,
            webhook_encryption_key: Some(secret(KEY)),
            ..ServerConfig::default()
        })
        .await;
        let mut gate = f.pool.begin().await.unwrap();
        sqlx::query("LOCK TABLE connectors IN SHARE MODE")
            .execute(&mut *gate)
            .await
            .unwrap();
        peer.as_.hold_refresh.store(true, Ordering::SeqCst);
        let invoke = |app: Router, pat: String| {
            tokio::spawn(async move {
                let mut arguments = call_args("oauth-rotation", json!({}));
                arguments["workspace_id"] = json!(workspace);
                rpc(
                    &app,
                    &pat,
                    "tools/call",
                    crate::common::mcp::call_params(
                        ("call_write_tool", "connectors.call_tool"),
                        arguments,
                    ),
                )
                .await
            })
        };
        let first = invoke(f.app.clone(), pat.clone());
        let second = invoke(replica, pat.clone());
        // SHARE lets both replicas read the expiring token, but holds both UPDATE claims at the same fence.
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_locks WHERE database =
                    (SELECT oid FROM pg_database WHERE datname = current_database()) AND relation = 'connectors'::regclass
                    AND mode = 'RowExclusiveLock' AND NOT granted").fetch_one(&f.pool).await.unwrap();
                if waiting == 2 { break; }
                tokio::task::yield_now().await;
            }
        }).await.unwrap();
        gate.commit().await.unwrap();
        reached(&peer.as_.seen_refresh).await;
        assert_eq!(peer.as_.refreshes.load(Ordering::SeqCst), 2);
        peer.as_.continue_refresh.add_permits(1);
        for pending in [first, second] {
            let (status, response) = pending.await.unwrap();
            assert_eq!(status, Status::OK);
            assert_eq!(structured(&response)["upstream"], "getHTTPServer");
        }
        assert_eq!(peer.as_.refreshes.load(Ordering::SeqCst), 2);
        // Generation two is also within skew; the next request proves the rotating refresh token was saved.
        let next = mcp(
            &f,
            &pat,
            ("call_write_tool", "connectors.call_tool"),
            call_args("oauth-rotation", json!({})),
        )
        .await;
        assert_eq!(structured(&next)["upstream"], "getHTTPServer");
        assert_eq!(peer.as_.refreshes.load(Ordering::SeqCst), 3);
        // The provider omitted a refresh token for generation three. Generation two's token still works.
        let next = mcp(
            &f,
            &pat,
            ("call_write_tool", "connectors.call_tool"),
            call_args("oauth-rotation", json!({})),
        )
        .await;
        assert_eq!(structured(&next)["upstream"], "getHTTPServer");
        assert_eq!(peer.as_.refreshes.load(Ordering::SeqCst), 4);
        assert_eq!(peer.mcp.unauthorized.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn failed_uncertain_and_abandoned_refreshes_require_reauthorization_without_replay() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let pat = pat(&f, &browser, "write").await;
        for (slug, failure) in [
            ("oauth-invalid", Some(RefreshFailure::InvalidGrant)),
            ("oauth-lost", Some(RefreshFailure::LostResponse)),
            ("oauth-abandoned", None),
        ] {
            let peer = oauth_peer(Mode::Basic, true).await;
            let created = create(&f, &browser, &peer, slug).await;
            let id = created["id"].as_str().unwrap();
            link(&f, &browser, id).await;
            assert_eq!(peer.as_.refreshes.load(Ordering::SeqCst), 1);
            *peer.as_.failure.lock().unwrap() = failure;
            if failure.is_none() {
                sqlx::query("UPDATE connectors SET token_version = token_version + 1, refresh_deadline = statement_timestamp() - interval '1 second' WHERE id = $1")
                    .bind(Uuid::parse_str(id).unwrap()).execute(&f.pool).await.unwrap();
            }
            for _ in 0..2 {
                let response = mcp(
                    &f,
                    &pat,
                    ("call_write_tool", "connectors.call_tool"),
                    call_args(slug, json!({})),
                )
                .await;
                assert_eq!(structured(&response)["code"], "needs_auth");
                assert_eq!(structured(&response)["executed"], false);
                assert!(!response.to_string().contains(&refresh_token(1)));
            }
            assert_eq!(
                peer.as_.refreshes.load(Ordering::SeqCst),
                1 + usize::from(failure.is_some())
            );
            let detail = mutation(
                &f,
                &browser,
                Method::GET,
                &format!("/{id}"),
                Value::Null,
                Status::OK,
            )
            .await;
            assert_eq!(detail["connector"]["status"], "needs_auth");
            assert_eq!(detail["connector"]["oauth_connected"], false);
            assert_eq!(detail["connector"]["oauth_has_static_client"], true);
        }
    }
    async fn connector(f: &Fixture, browser: &Browser, id: &str) -> Value {
        mutation(
            f,
            browser,
            Method::GET,
            &format!("/{id}"),
            Value::Null,
            Status::OK,
        )
        .await["connector"]
            .clone()
    }

    async fn invoke(f: &Fixture, pat: &str, slug: &str) -> Value {
        mcp(
            f,
            pat,
            ("call_write_tool", "connectors.call_tool"),
            call_args(slug, json!({})),
        )
        .await
    }

    fn assert_needs_auth(response: &Value) {
        assert_eq!(structured(response)["code"], "needs_auth");
        assert_eq!(structured(response)["executed"], false);
    }

    #[tokio::test]
    async fn short_lived_access_token_without_refresh_token_is_usable_until_expiry() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let peer = oauth_peer(Mode::Dynamic, true).await;
        peer.as_.omit_initial_refresh.store(true, Ordering::SeqCst);
        let slug = "oauth-no-refresh";
        let created = create(&f, &browser, &peer, slug).await;
        let id = created["id"].as_str().unwrap();
        link(&f, &browser, id).await;
        let pat = pat(&f, &browser, "write").await;
        assert_eq!(
            structured(&invoke(&f, &pat, slug).await)["upstream"],
            "getHTTPServer"
        );
        let detail = connector(&f, &browser, id).await;
        assert_eq!(detail["status"], "ready");
        assert_eq!(detail["oauth_connected"], true);
        assert_eq!(peer.as_.refreshes.load(Ordering::SeqCst), 0);
        assert!(peer.mcp.catalog_pages.load(Ordering::SeqCst) > 0);
    }

    #[tokio::test]
    async fn discovers_prm_from_initialize_and_uses_metadata_scopes_without_a_challenge_scope() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let peer = oauth_peer(Mode::Dynamic, false).await;
        assert_eq!(
            reqwest::get(&peer.as_.resource).await.unwrap().status(),
            Status::METHOD_NOT_ALLOWED
        );
        peer.resource.challenge_scope.store(false, Ordering::SeqCst);
        let created = create(&f, &browser, &peer, "oauth-metadata-scope").await;
        let started = start(&f, &browser, created["id"].as_str().unwrap(), Status::OK).await;
        let authorization = Url::parse(started["authorization_url"].as_str().unwrap()).unwrap();
        assert!(
            authorization
                .query_pairs()
                .any(|(key, value)| key == "scope" && value == "tools:fallback catalog:read")
        );
        assert_eq!(peer.as_.registrations.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn static_credentials_stay_bound_to_the_registered_issuer_after_disconnect() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let registered = oauth_peer(Mode::Basic, false).await;
        let unrelated = oauth_peer(Mode::Basic, false).await;
        let a = &registered.as_.issuer;
        let b = &unrelated.as_.issuer;
        let created = create(&f, &browser, &registered, "oauth-issuer-bound").await;
        let id = created["id"].as_str().unwrap();
        *registered.resource.issuers.lock().unwrap() = vec![b.clone(), a.clone()];
        link(&f, &browser, id).await;
        *registered.resource.issuers.lock().unwrap() = vec![b.clone()];
        for disconnected in [false, true] {
            if disconnected {
                let revision = connector(&f, &browser, id).await["configuration_revision"]
                    .as_i64()
                    .unwrap();
                let result = mutation(
                    &f,
                    &browser,
                    Method::POST,
                    &format!("/{id}/oauth/disconnect?expected_revision={revision}"),
                    Value::Null,
                    Status::OK,
                )
                .await;
                assert_eq!(result["oauth_has_static_client"], true);
            }
            let failed = start(&f, &browser, id, Status::BAD_REQUEST).await;
            assert_eq!(failed["message"], "connector OAuth discovery failed");
            assert!(!failed.to_string().contains(STATIC_SECRET));
        }
        *registered.resource.issuers.lock().unwrap() = vec![a.clone()];
        link(&f, &browser, id).await;
        assert_eq!(registered.as_.exchanges.load(Ordering::SeqCst), 2);
        assert_eq!(unrelated.as_.exchanges.load(Ordering::SeqCst), 0);
    }

    async fn expire_claim(f: &Fixture, id: &str) {
        assert_eq!(
            sqlx::query(
                "UPDATE connectors SET refresh_deadline = clock_timestamp() - interval '1 second'
            WHERE id = $1 AND refresh_deadline IS NOT NULL"
            )
            .bind(Uuid::parse_str(id).unwrap())
            .execute(&f.pool)
            .await
            .unwrap()
            .rows_affected(),
            1
        );
    }

    #[tokio::test]
    async fn metadata_patch_waits_for_active_refresh_and_retires_an_expired_claim() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let peer = oauth_peer(Mode::Basic, true).await;
        let slug = "oauth-metadata-edit";
        let created = create(&f, &browser, &peer, slug).await;
        let id = created["id"].as_str().unwrap();
        link(&f, &browser, id).await;
        let pat = pat(&f, &browser, "write").await;
        let current = connector(&f, &browser, id).await;
        let patch = json!({"expected_revision": current["configuration_revision"], "title":"Updated title"});
        peer.as_.hold_refresh.store(true, Ordering::SeqCst);
        let (tool, ()) = tokio::join!(invoke(&f, &pat, slug), async {
            reached(&peer.as_.seen_refresh).await;
            let error = mutation(
                &f,
                &browser,
                Method::PATCH,
                &format!("/{id}"),
                patch.clone(),
                Status::SERVICE_UNAVAILABLE,
            )
            .await;
            assert_eq!(error["code"], "connector_busy");
            peer.as_.continue_refresh.add_permits(1);
        });
        assert_eq!(structured(&tool)["upstream"], "getHTTPServer");
        peer.as_.hold_refresh.store(true, Ordering::SeqCst);
        let (_, changed) = tokio::join!(invoke(&f, &pat, slug), async {
            reached(&peer.as_.seen_refresh).await;
            expire_claim(&f, id).await;
            let changed = mutation(
                &f,
                &browser,
                Method::PATCH,
                &format!("/{id}"),
                patch,
                Status::OK,
            )
            .await;
            peer.as_.continue_refresh.add_permits(1);
            changed
        });
        assert_eq!(changed["title"], "Updated title");
        assert_eq!(changed["status"], "needs_auth");
        assert_eq!(
            changed["last_error"],
            "connector requires OAuth authorization"
        );
        assert_eq!(changed["oauth_has_static_client"], true);
        assert_needs_auth(&invoke(&f, &pat, slug).await);
        assert_eq!(peer.as_.refreshes.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn rotation_cannot_commit_after_claim_expiry() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let peer = oauth_peer(Mode::Basic, true).await;
        let slug = "oauth-rotate-expired";
        let created = create(&f, &browser, &peer, slug).await;
        let id = created["id"].as_str().unwrap();
        link(&f, &browser, id).await;
        let pat = pat(&f, &browser, "write").await;
        peer.as_.hold_refresh.store(true, Ordering::SeqCst);
        let (tool, ()) = tokio::join!(invoke(&f, &pat, slug), async {
            reached(&peer.as_.seen_refresh).await;
            expire_claim(&f, id).await;
            peer.as_.continue_refresh.add_permits(1);
        });
        assert_needs_auth(&tool);
        let final_state = connector(&f, &browser, id).await;
        assert_eq!(final_state["status"], "needs_auth");
        assert_eq!(final_state["oauth_has_static_client"], true);
        assert_needs_auth(&invoke(&f, &pat, slug).await);
        assert_eq!(peer.as_.refreshes.load(Ordering::SeqCst), 2);
        assert_eq!(peer.mcp.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn initial_catalog_401_reports_failed_oauth_and_tool_401_invalidates_without_replay() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let pat = pat(&f, &browser, "write").await;
        let peer = oauth_peer(Mode::Dynamic, false).await;
        let slug = "oauth-revoked";
        let created = create(&f, &browser, &peer, slug).await;
        let id = created["id"].as_str().unwrap();
        peer.resource.reject_access.store(true, Ordering::SeqCst);
        callback(
            &f.app,
            &browser,
            &authorize_url(&f, &browser, id).await,
            false,
        )
        .await;
        assert_eq!(connector(&f, &browser, id).await["status"], "needs_auth");
        let count = peer.mcp.unauthorized.load(Ordering::SeqCst);
        assert_eq!(count, 1);
        peer.resource.reject_access.store(false, Ordering::SeqCst);
        link(&f, &browser, id).await;
        let before = connector(&f, &browser, id).await;
        assert!(before["tool_count"].as_i64().unwrap() > 0);
        peer.resource.reject_tool.hold.store(true, Ordering::SeqCst);
        peer.resource.reject_tool.resume.add_permits(1);
        assert_needs_auth(&invoke(&f, &pat, slug).await);
        assert_needs_auth(&invoke(&f, &pat, slug).await);
        let after = connector(&f, &browser, id).await;
        assert_eq!(after["status"], "needs_auth");
        assert_eq!(after["tool_count"], before["tool_count"]);
        assert_eq!(peer.mcp.unauthorized.load(Ordering::SeqCst), count + 1);
        assert_eq!(peer.mcp.calls.load(Ordering::SeqCst), 0);
        assert_eq!(peer.as_.refreshes.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn stale_401_does_not_invalidate_a_new_token_generation() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let pat = pat(&f, &browser, "write").await;
        let peer = oauth_peer(Mode::Dynamic, true).await;
        let slug = "oauth-stale-rejection";
        let created = create(&f, &browser, &peer, slug).await;
        let id = created["id"].as_str().unwrap();
        link(&f, &browser, id).await;
        peer.resource.reject_tool.hold.store(true, Ordering::SeqCst);
        let (stale, current) = tokio::join!(invoke(&f, &pat, slug), async {
            reached(&peer.resource.reject_tool.seen).await;
            let response = invoke(&f, &pat, slug).await;
            peer.resource.reject_tool.resume.add_permits(1);
            response
        });
        assert_needs_auth(&stale);
        assert_eq!(structured(&current)["upstream"], "getHTTPServer");
        assert_eq!(connector(&f, &browser, id).await["status"], "ready");
        assert_eq!(peer.as_.refreshes.load(Ordering::SeqCst), 3);
        assert_eq!(peer.mcp.unauthorized.load(Ordering::SeqCst), 1);
        assert_eq!(peer.mcp.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn delayed_oauth_rejection_survives_a_title_edit_but_not_reauthorization() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let token = pat(&f, &browser, "write").await;
        let peer = oauth_peer(Mode::Dynamic, false).await;
        let slug = "oauth-credential-generation";
        let created = create(&f, &browser, &peer, slug).await;
        let id = created["id"].as_str().unwrap();
        link(&f, &browser, id).await;
        peer.resource.reject_tool.hold.store(true, Ordering::SeqCst);
        let (rejected, edited) = tokio::join!(invoke(&f, &token, slug), async {
            reached(&peer.resource.reject_tool.seen).await;
            let current = connector(&f, &browser, id).await;
            let changed = mutation(
                &f,
                &browser,
                Method::PATCH,
                &format!("/{id}"),
                json!({"expected_revision":current["configuration_revision"],"title":"Renamed"}),
                Status::OK,
            )
            .await;
            peer.resource.reject_tool.resume.add_permits(1);
            changed
        });
        assert_needs_auth(&rejected);
        assert_eq!(edited["title"], "Renamed");
        assert_eq!(connector(&f, &browser, id).await["status"], "needs_auth");

        link(&f, &browser, id).await;
        peer.resource.reject_tool.hold.store(true, Ordering::SeqCst);
        let (stale, ()) = tokio::join!(invoke(&f, &token, slug), async {
            reached(&peer.resource.reject_tool.seen).await;
            let revision = connector(&f, &browser, id).await["configuration_revision"]
                .as_i64()
                .unwrap();
            mutation(
                &f,
                &browser,
                Method::POST,
                &format!("/{id}/oauth/disconnect?expected_revision={revision}"),
                Value::Null,
                Status::OK,
            )
            .await;
            link(&f, &browser, id).await;
            peer.resource.reject_tool.resume.add_permits(1);
        });
        assert_needs_auth(&stale);
        assert_eq!(connector(&f, &browser, id).await["status"], "ready");
        assert_eq!(
            structured(&invoke(&f, &token, slug).await)["upstream"],
            "getHTTPServer"
        );
    }

    #[tokio::test]
    async fn one_callback_claims_the_revision_before_exchange() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let peer = oauth_peer(Mode::Dynamic, false).await;
        let created = create(&f, &browser, &peer, "oauth-one-exchange").await;
        let id = created["id"].as_str().unwrap();
        let competing = authorize_url(&f, &browser, id).await;
        let winning = authorize_url(&f, &browser, id).await;
        peer.as_.hold_exchange.store(true, Ordering::SeqCst);
        let ((), ()) = tokio::join!(callback(&f.app, &browser, &winning, true), async {
            reached(&peer.as_.seen_exchange).await;
            callback(&f.app, &browser, &competing, false).await;
            let states: i64 = sqlx::query_scalar("SELECT count(*) FROM connector_auth_flows")
                .fetch_one(&f.pool)
                .await
                .unwrap();
            assert_eq!(states, 0);
            assert_eq!(peer.as_.exchanges.load(Ordering::SeqCst), 1);
            peer.as_.continue_exchange.add_permits(1);
        });
        callback(&f.app, &browser, &competing, false).await;
        assert_eq!(peer.as_.exchanges.load(Ordering::SeqCst), 1);
        assert_eq!(connector(&f, &browser, id).await["status"], "ready");
    }

    #[tokio::test]
    async fn saturated_io_admission_preserves_callback_state_for_retry() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let peer = oauth_peer(Mode::Dynamic, false).await;
        let created = create(&f, &browser, &peer, "oauth-busy-callback").await;
        let id = created["id"].as_str().unwrap();
        let url = authorize_url(&f, &browser, id).await;
        peer.resource.probe.hold.store(true, Ordering::SeqCst);
        let discovery =
            futures_util::future::join_all((0..64).map(|_| start(&f, &browser, id, Status::OK)));
        tokio::join!(discovery, async {
            tokio::time::timeout(
                Duration::from_secs(8),
                peer.resource.probe.seen.acquire_many(64),
            )
            .await
            .unwrap()
            .unwrap()
            .forget();
            callback(&f.app, &browser, &url, false).await;
            assert_eq!(peer.as_.exchanges.load(Ordering::SeqCst), 0);
            let states: i64 = sqlx::query_scalar("SELECT count(*) FROM connector_auth_flows")
                .fetch_one(&f.pool)
                .await
                .unwrap();
            assert_eq!(states, 1);
            peer.resource.probe.resume.add_permits(64);
        });
        callback(&f.app, &browser, &url, true).await;
        assert_eq!(peer.as_.exchanges.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn oauth_http_permits_cover_discovery_and_exchange_but_are_released_before_catalog() {
        let Some((_db, f)) = make_fixture(true, true).await else {
            return;
        };
        let browser = owner(&f).await;
        let peer = oauth_peer(Mode::Dynamic, false).await;
        let created = create(&f, &browser, &peer, "oauth-permits").await;
        let id = created["id"].as_str().unwrap();
        let url = authorize_url(&f, &browser, id).await;
        let blockers = 63;
        peer.resource.probe.hold.store(true, Ordering::SeqCst);
        let discovery = futures_util::future::join_all(
            (0..blockers).map(|_| start(&f, &browser, id, Status::CONFLICT)),
        );
        tokio::join!(discovery, async {
            tokio::time::timeout(
                Duration::from_secs(5),
                peer.resource.probe.seen.acquire_many(blockers),
            )
            .await
            .unwrap()
            .unwrap()
            .forget();
            peer.as_.hold_exchange.store(true, Ordering::SeqCst);
            tokio::join!(callback(&f.app, &browser, &url, true), async {
                reached(&peer.as_.seen_exchange).await;
                let rejected = start(&f, &browser, id, Status::SERVICE_UNAVAILABLE).await;
                assert_eq!(rejected["code"], "connector_busy");
                peer.as_.continue_exchange.add_permits(1);
            });
            assert!(peer.mcp.catalog_pages.load(Ordering::SeqCst) > 0);
            peer.resource.probe.resume.add_permits(blockers as usize);
        });
    }
}

mod composio {
    use std::net::SocketAddr;

    use axum::Json;
    use url::{Url, form_urlencoded};

    use super::*;
    use crate::common::auth::ORIGIN;

    const PROJECT_KEY: &str = "fixture-project-key-one";
    const ROTATED_KEY: &str = "fixture-project-key-two";
    const DIFFERENT_PROJECT: &str = "fixture-project-key-other";
    const VERSION: &str = "20261209_02";
    const TOOL: &str = "WAREHOUSE_GET_ITEM";
    const EXTRA_TOOL: &str = "WAREHOUSE_LIST_ITEMS";

    #[derive(Clone, Copy, Default, PartialEq, Eq)]
    enum AuthMode {
        #[default]
        Reuse,
        Ambiguous,
        Create,
        Conflict,
    }
    #[derive(Clone, Copy, Default, PartialEq, Eq)]
    enum CatalogMode {
        #[default]
        Normal,
        TooLarge,
        Nul,
        WrongVersion,
        Echo,
        Unauthorized,
    }
    #[derive(Clone, Copy, Default)]
    enum ExecuteMode {
        #[default]
        Success,
        Failure,
        ServerError,
        InvalidJson,
        InvalidFlag,
        Dropped,
        Echo,
        Mirrored,
        EnvelopeOversized,
        Oversized,
        Unauthorized,
    }
    #[derive(Clone, Copy, Default)]
    enum AccountMode {
        #[default]
        Active,
        Initiated,
        Unavailable,
        WrongId,
        WrongUser,
        WrongToolkit,
        WrongAuth,
        Disabled,
    }

    #[derive(Default)]
    struct Peer {
        auth: AuthMode,
        catalog: CatalogMode,
        execute: ExecuteMode,
        account: AccountMode,
        foreign_link: bool,
        connect_origin: String,
        gate: Option<Arc<RequestGate>>,
        created_auth_config: Option<Value>,
        created_configs: usize,
        link_requests: Vec<Value>,
        requests: Vec<Recorded>,
    }

    struct RequestGate {
        path: &'static str,
        reached: Semaphore,
        release: Semaphore,
    }

    struct Recorded {
        method: Method,
        path: String,
        key: String,
        query: Map<String, Value>,
        body: Value,
    }

    struct Mock {
        state: Arc<Mutex<Peer>>,
        address: SocketAddr,
        task: JoinHandle<io::Result<()>>,
    }

    impl Mock {
        fn pause_next(&self, path: &'static str) -> Arc<RequestGate> {
            let gate = Arc::new(RequestGate {
                path,
                reached: Semaphore::new(0),
                release: Semaphore::new(0),
            });
            self.state.lock().unwrap().gate = Some(gate.clone());
            gate
        }
    }

    impl Drop for Mock {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    async fn mock() -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(Peer {
            connect_origin: format!("http://{address}"),
            ..Peer::default()
        }));
        let app = Router::new().fallback(provider).with_state(state.clone());
        let task = tokio::spawn(async move { axum::serve(listener, app).await });
        Mock {
            state,
            address,
            task,
        }
    }

    async fn fixture(mock: &Mock) -> Option<(common::TestDatabase, Fixture)> {
        make_fixture_with(false, true, |builder| {
            builder.with_composio_loopback_test(mock.address).unwrap()
        })
        .await
    }

    async fn provider(State(state): State<Arc<Mutex<Peer>>>, req: Request) -> Response {
        let (parts, body) = req.into_parts();
        let request = Recorded {
            method: parts.method,
            path: parts
                .uri
                .path()
                .strip_prefix("/api/v3.1")
                .unwrap()
                .to_owned(),
            key: parts.headers["x-api-key"].to_str().unwrap().to_owned(),
            query: form_urlencoded::parse(parts.uri.query().unwrap_or_default().as_bytes())
                .map(|(key, value)| (key.into_owned(), json!(value)))
                .collect(),
            body: serde_json::from_slice(&to_bytes(body, 128 * 1024).await.unwrap())
                .unwrap_or(Value::Null),
        };
        let (response, gate) = {
            let mut peer = state.lock().unwrap();
            let gate = if peer
                .gate
                .as_ref()
                .is_some_and(|gate| gate.path == request.path)
            {
                peer.gate.take()
            } else {
                None
            };
            let response = provider_response(&mut peer, &request);
            peer.requests.push(request);
            (response, gate)
        };
        if let Some(gate) = gate {
            gate.reached.add_permits(1);
            gate.release.acquire().await.unwrap().forget();
        }
        response
    }

    fn toolkit(slug: &str) -> Value {
        let managed = slug == "warehouse";
        json!({"slug":slug,"name":slug,"auth_schemes": if managed {["oauth2"]} else {["api_key"]},
            "composio_managed_auth_schemes": if managed {vec!["oauth2"]} else {vec![]},
            "meta":{"version":VERSION,"description":"Inventory catalog","logo":"https://assets.example.test/warehouse.png"}})
    }

    fn config(id: &str, slug: &str, managed: bool, scheme: &str, status: &str) -> Value {
        json!({"id":id, "toolkit":{"slug":slug},"auth_scheme":scheme,"is_composio_managed":managed,"status":status})
    }

    fn created_auth_config() -> Value {
        json!({"toolkit":{"slug":"warehouse"}, "auth_config":{"id":"ac_managed", "auth_scheme":"OAUTH2",
            "is_composio_managed":true, "status":"ENABLED"}})
    }

    fn upstream_tool(name: &str, schema: bool) -> Value {
        let mut row = json!({"slug":name,"description":"Inventory","toolkit":{"slug":"warehouse"},"version":VERSION});
        if schema {
            row["input_parameters"] =
                json!({"type":"object","properties": {"id":{"type":"string"}}});
        }
        row
    }

    #[allow(
        clippy::too_many_lines,
        reason = "The mock is a compact endpoint table with explicit request assertions"
    )]
    fn provider_response(peer: &mut Peer, r: &Recorded) -> Response {
        let ok = |value: Value| Json(value).into_response();
        if r.key == "redirect-fixture-key" {
            return Redirect::temporary("/api/v3.1/unexpected").into_response();
        }
        if ![PROJECT_KEY, ROTATED_KEY, DIFFERENT_PROJECT].contains(&r.key.as_str()) {
            return Status::UNAUTHORIZED.into_response();
        }
        let path = r.path.as_str();
        match (r.method.as_str(), path) {
            ("GET", "/connected_accounts") => {
                assert_eq!(r.query["limit"], "1");
                // A successful status with no JSON body is enough to validate the key.
                Status::NO_CONTENT.into_response()
            }
            ("GET", "/toolkits") => {
                assert_eq!(r.query["sort_by"], "alphabetically");
                assert_eq!(r.query["search"], "stock & orders");
                assert_eq!(r.query["limit"], "1");
                if r.query.get("cursor").is_some() {
                    assert_eq!(r.query["cursor"], "page/2=");
                    ok(json!({"items":[toolkit("warehouse")],"next_cursor":null}))
                } else {
                    ok(json!({"items":[toolkit("apikey")],"next_cursor":"page/2="}))
                }
            }
            ("GET", "/toolkits/warehouse" | "/toolkits/apikey") => {
                if peer.catalog == CatalogMode::Unauthorized {
                    return Status::UNAUTHORIZED.into_response();
                }
                ok(toolkit(path.trim_start_matches("/toolkits/")))
            }
            ("GET", "/auth_configs") => {
                let slug = r.query["toolkit_slug"].as_str().unwrap();
                let managed = config("ac_managed", slug, true, "OAUTH2", "ENABLED");
                if matches!(peer.auth, AuthMode::Create | AuthMode::Conflict)
                    && peer.created_configs == 0
                    || slug == "apikey"
                {
                    ok(json!({"items":[], "next_cursor":null}))
                } else if r.query.get("cursor").is_some() {
                    assert_eq!(r.query["cursor"], "second");
                    ok(json!({"items":[managed], "next_cursor":null}))
                } else {
                    let mut items = vec![
                        config("ac_wrong", "unrelated", true, "OAUTH2", "ENABLED"),
                        config("ac_custom", slug, false, "OAUTH2", "ENABLED"),
                        config("ac_disabled", slug, true, "OAUTH2", "DISABLED"),
                        config("ac_bearer", slug, true, "BEARER_TOKEN", "ENABLED"),
                    ];
                    if peer.auth == AuthMode::Ambiguous {
                        items.push(config("ac_extra", slug, true, "OAUTH2", "ENABLED"));
                    }
                    ok(json!({"items":items,"next_cursor":"second"}))
                }
            }
            ("POST", "/auth_configs") => {
                assert_eq!(
                    r.body,
                    json!({"toolkit":{"slug":"warehouse"},"auth_config":{"type":"use_composio_managed_auth"}})
                );
                peer.created_configs += 1;
                if peer.auth == AuthMode::Conflict {
                    return Status::CONFLICT.into_response();
                }
                (
                    Status::CREATED,
                    Json(
                        peer.created_auth_config
                            .clone()
                            .unwrap_or_else(created_auth_config),
                    ),
                )
                    .into_response()
            }
            ("POST", "/connected_accounts/link") => {
                assert_eq!(r.body["auth_config_id"], "ac_managed");
                assert!(
                    r.body["user_id"]
                        .as_str()
                        .unwrap()
                        .starts_with("owlspace_conn_")
                );
                assert!(
                    r.body["callback_url"]
                        .as_str()
                        .unwrap()
                        .starts_with(&format!(
                            "{ORIGIN}{BROWSER}/connectors/composio/callback?state="
                        ))
                );
                peer.link_requests.push(r.body.clone());
                let origin = if peer.foreign_link {
                    "https://connect.example.test.evil.test"
                } else {
                    peer.connect_origin.as_str()
                };
                (Status::CREATED, Json(json!({"connected_account_id":format!("ca_{}",peer.link_requests.len()),"redirect_url":format!("{origin}/authorize")}))).into_response()
            }
            ("GET", account) if account.starts_with("/connected_accounts/ca_") => {
                if r.key == DIFFERENT_PROJECT {
                    return Status::NOT_FOUND.into_response();
                }
                let id = account.trim_start_matches("/connected_accounts/");
                let index: usize = id.trim_start_matches("ca_").parse().unwrap();
                let mut account = json!({"id":id,"user_id":peer.link_requests[index-1]["user_id"],"toolkit":{"slug":"warehouse"},
                    "auth_config":{"id":"ac_managed","is_disabled":false},"status":"ACTIVE","is_disabled":false});
                match peer.account {
                    AccountMode::Active => {}
                    AccountMode::Initiated => account["status"] = json!("INITIATED"),
                    AccountMode::Unavailable => return Status::SERVICE_UNAVAILABLE.into_response(),
                    AccountMode::WrongId => account["id"] = json!("ca_wrong"),
                    AccountMode::WrongUser => account["user_id"] = json!("other-user"),
                    AccountMode::WrongToolkit => account["toolkit"]["slug"] = json!("other"),
                    AccountMode::WrongAuth => account["auth_config"]["id"] = json!("ac_other"),
                    AccountMode::Disabled => account["is_disabled"] = json!(true),
                }
                ok(account)
            }
            ("POST", account)
                if account.starts_with("/connected_accounts/ca_")
                    && account.ends_with("/revoke") =>
            {
                assert_eq!(r.body, json!({}));
                Status::NO_CONTENT.into_response()
            }
            ("GET", "/tools") => {
                assert_eq!(r.query["toolkit_slug"], "warehouse");
                assert_eq!(r.query["toolkit_versions[warehouse]"], VERSION);
                catalog_page(peer, r)
            }
            ("GET", "/tools/WAREHOUSE_GET_ITEM") => {
                assert_eq!(r.query["version"], VERSION);
                ok(upstream_tool(TOOL, true))
            }
            ("POST", "/tools/execute/WAREHOUSE_GET_ITEM") => execute(peer, r),
            _ => panic!("unexpected Composio request {} {path}", r.method),
        }
    }

    fn catalog_page(peer: &Peer, r: &Recorded) -> Response {
        if peer.catalog == CatalogMode::TooLarge {
            let page = r
                .query
                .get("cursor")
                .and_then(Value::as_str)
                .map_or(0, |part| part.parse::<usize>().unwrap());
            return Json(json!({"items":[],"next_cursor":(page+1).to_string(),"padding":"x".repeat(1_450_000)})).into_response();
        }
        let mut tool = upstream_tool(EXTRA_TOOL, true);
        match peer.catalog {
            CatalogMode::Nul => {
                tool["input_parameters"]["properties"]["id"]["description"] =
                    json!("embedded\0NUL");
            }
            CatalogMode::WrongVersion => tool["version"] = json!("latest"),
            CatalogMode::Echo => tool["description"] = json!(format!("reflected {}", r.key)),
            _ => {}
        }
        if r.query.get("cursor").is_some() {
            assert_eq!(r.query["cursor"], "tools-next");
            Json(json!({"items":[tool],"next_cursor":null})).into_response()
        } else {
            Json(json!({"items":[upstream_tool(TOOL,false)],"next_cursor":"tools-next"}))
                .into_response()
        }
    }

    fn execute(peer: &Peer, r: &Recorded) -> Response {
        let session = peer.link_requests.last().unwrap();
        assert_eq!(
            r.body,
            json!({"arguments":{"id":"part-7"},"version":VERSION,
            "connected_account_id":format!("ca_{}",peer.link_requests.len()),"user_id":session["user_id"]})
        );
        match peer.execute {
            ExecuteMode::Success => {
                Json(json!({"successful":true,"data":{"item":"part-7"}})).into_response()
            }
            ExecuteMode::Failure => {
                Json(json!({"successful":false,"error":"private upstream rejection"}))
                    .into_response()
            }
            ExecuteMode::ServerError => {
                (Status::BAD_GATEWAY, "private upstream rejection").into_response()
            }
            ExecuteMode::InvalidJson => "not-json".into_response(),
            ExecuteMode::InvalidFlag => Json(json!({"successful":"true"})).into_response(),
            ExecuteMode::Echo => {
                Json(json!({"successful":true,"data":{"key":r.key}})).into_response()
            }
            ExecuteMode::Mirrored => {
                Json(json!({"successful":true,"data":"x".repeat(1_500_000)})).into_response()
            }
            ExecuteMode::EnvelopeOversized => {
                Json(json!({"successful":true,"data":"x".repeat(2_097_100)})).into_response()
            }
            ExecuteMode::Oversized => {
                Json(json!({"successful":false,"data":"x".repeat(2_100_000)})).into_response()
            }
            ExecuteMode::Unauthorized => Status::UNAUTHORIZED.into_response(),
            ExecuteMode::Dropped => Response::new(Body::from_stream(futures_util::stream::iter([
                Ok(axum::body::Bytes::from_static(b"{\"successful\":")),
                Err(io::Error::new(
                    io::ErrorKind::ConnectionReset,
                    "fixture disconnect",
                )),
            ]))),
        }
    }

    fn org_path(f: &Fixture) -> String {
        format!(
            "{BROWSER}/organizations/{}/connectors",
            f.scope.organization_id
        )
    }

    async fn api(
        f: &Fixture,
        browser: &Browser,
        method: Method,
        url: &str,
        body: Value,
        status: Status,
    ) -> Value {
        expect(call(&f.app, method, url, body, Some(browser)).await, status).await
    }

    async fn put_key(
        f: &Fixture,
        browser: &Browser,
        key: &str,
        revision: Option<i64>,
        status: Status,
    ) -> Value {
        api(
            f,
            browser,
            Method::PUT,
            &format!("{}/composio/config", org_path(f)),
            json!({"api_key":key,"expected_revision":revision}),
            status,
        )
        .await
    }

    async fn delete_key(f: &Fixture, browser: &Browser, revision: i64, status: Status) {
        let config = format!(
            "{}/composio/config?expected_revision={revision}",
            org_path(f)
        );
        api(f, browser, Method::DELETE, &config, Value::Null, status).await;
    }

    fn revision(summary: &Value) -> i64 {
        summary["configuration_revision"].as_i64().unwrap()
    }

    async fn create(
        f: &Fixture,
        browser: &Browser,
        slug: &str,
        toolkit: &str,
        scope: &str,
        status: Status,
    ) -> Value {
        let root = if scope == "workspace" {
            path(f)
        } else {
            org_path(f)
        };
        api(
            f,
            browser,
            Method::POST,
            &root,
            json!({"scope":scope,"slug":slug,"title":"Inventory","driver_kind":"composio",
            "auth_kind":"composio_oauth","composio_toolkit_slug":toolkit,"refresh":true}),
            status,
        )
        .await
    }

    async fn start(f: &Fixture, browser: &Browser, target: &str, status: Status) -> Value {
        api(
            f,
            browser,
            Method::POST,
            &format!("{target}/oauth/start"),
            Value::Null,
            status,
        )
        .await
    }

    async fn check(f: &Fixture, browser: &Browser, target: &str, status: Status) -> Value {
        api(
            f,
            browser,
            Method::POST,
            &format!("{target}/oauth/check"),
            Value::Null,
            status,
        )
        .await
    }

    fn callback_url(mock: &Mock) -> Url {
        let mut url = Url::parse(
            mock.state.lock().unwrap().link_requests.last().unwrap()["callback_url"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        url.query_pairs_mut()
            .append_pair("status", "untrusted")
            .append_pair("connected_account_id", "ca_not_saved");
        url
    }

    async fn callback(f: &Fixture, browser: &Browser, url: &Url, connected: bool) {
        let request = Request::get(&url[url::Position::BeforePath..])
            .header(header::COOKIE, &browser.cookie)
            .body(Body::empty())
            .unwrap();
        let response = f.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), Status::SEE_OTHER);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(response.headers()[header::REFERRER_POLICY], "no-referrer");
        assert_eq!(
            response.headers()[header::LOCATION],
            if connected {
                "/account?oauth=connected"
            } else {
                "/account?oauth=error"
            }
        );
    }

    async fn member(f: &Fixture, email: &str) -> (Browser, Uuid) {
        let (browser, info) = session(
            call(
                &f.app,
                Method::POST,
                &format!("{BROWSER}/auth/signup"),
                registration(email),
                None,
            )
            .await,
        )
        .await;
        (
            browser,
            serde_json::from_value(info["account_id"].clone()).unwrap(),
        )
    }

    fn target(f: &Fixture, root: fn(&Fixture) -> String, connector: &Value) -> String {
        format!("{}/{}", root(f), connector["id"].as_str().unwrap())
    }

    async fn flow_count(f: &Fixture) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM connector_auth_flows")
            .fetch_one(&f.pool)
            .await
            .unwrap()
    }

    async fn tool_call(f: &Fixture, token: &str, slug: &str) -> Value {
        mcp(
            f,
            token,
            ("call_write_tool", "connectors.call_tool"),
            json!({"scope":"workspace","connector":slug,"tool":TOOL,"arguments":{"id":"part-7"}}),
        )
        .await
    }

    #[tokio::test]
    #[allow(
        clippy::too_many_lines,
        reason = "Share an Organization across key and browsing authority checks"
    )]
    async fn org_admin_key_write_and_paginated_member_toolkit_directory() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        let (member, _) = member(&f, "toolkit-member@example.test").await;
        let root = org_path(&f);
        let config = format!("{root}/composio/config");
        assert_eq!(
            api(&f, &member, Method::GET, &config, Value::Null, Status::OK).await["configured"],
            false
        );
        create(
            &f,
            &admin,
            "stock",
            "warehouse",
            "workspace",
            Status::CONFLICT,
        )
        .await;
        assert!(mock.state.lock().unwrap().requests.is_empty());
        put_key(&f, &member, PROJECT_KEY, None, Status::FORBIDDEN).await;
        assert!(mock.state.lock().unwrap().requests.is_empty());
        put_key(&f, &admin, "bad-fixture-key", None, Status::BAD_REQUEST).await;
        put_key(
            &f,
            &admin,
            "redirect-fixture-key",
            None,
            Status::BAD_GATEWAY,
        )
        .await;
        assert_eq!(mock.state.lock().unwrap().requests.len(), 2);
        let status = put_key(&f, &admin, PROJECT_KEY, None, Status::OK).await;
        assert_eq!(status["configuration_revision"], 1);
        assert!(status["updated_at"].is_string());
        let read = api(&f, &member, Method::GET, &config, Value::Null, Status::OK).await;
        assert_eq!(status, read);
        assert_eq!(read.as_object().unwrap().len(), 3);
        let stored: Vec<u8> =
            sqlx::query_scalar("SELECT encrypted_api_key FROM organization_composio_configs")
                .fetch_one(&f.pool)
                .await
                .unwrap();
        assert!(
            !stored
                .windows(PROJECT_KEY.len())
                .any(|window| window == PROJECT_KEY.as_bytes())
        );
        let list = format!("{root}/composio/toolkits?search=stock%20%26%20orders&limit=1");
        let first = api(&f, &member, Method::GET, &list, Value::Null, Status::OK).await;
        assert_eq!(first["items"][0]["composio_managed_oauth_supported"], false);
        assert_eq!(first["next_cursor"], "page/2=");
        let second = api(
            &f,
            &member,
            Method::GET,
            &format!("{list}&cursor=page%2F2%3D"),
            Value::Null,
            Status::OK,
        )
        .await;
        assert_eq!(second["items"][0]["composio_managed_oauth_supported"], true);
        let detail = api(
            &f,
            &member,
            Method::GET,
            &format!("{root}/composio/toolkits/warehouse"),
            Value::Null,
            Status::OK,
        )
        .await;
        assert_eq!(detail, second["items"][0]);
        assert_eq!(
            mock.state
                .lock()
                .unwrap()
                .requests
                .iter()
                .filter(|r| r.path.starts_with("/toolkits"))
                .count(),
            3
        );
        put_key(&f, &admin, ROTATED_KEY, Some(99), Status::CONFLICT).await;
        api(
            &f,
            &member,
            Method::DELETE,
            &format!("{config}?expected_revision=1"),
            Value::Null,
            Status::FORBIDDEN,
        )
        .await;
        api(
            &f,
            &admin,
            Method::DELETE,
            &format!("{config}?expected_revision=99"),
            Value::Null,
            Status::CONFLICT,
        )
        .await;
        api(
            &f,
            &admin,
            Method::DELETE,
            &format!("{config}?expected_revision=1"),
            Value::Null,
            Status::NO_CONTENT,
        )
        .await;
        assert_eq!(
            api(&f, &member, Method::GET, &config, Value::Null, Status::OK).await["configuration_revision"],
            Value::Null
        );
    }

    #[tokio::test]
    async fn auth_config_selection_create_and_single_conflict_reread() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        put_key(&f, &admin, PROJECT_KEY, None, Status::OK).await;
        let created = create(
            &f,
            &admin,
            "inventory",
            "warehouse",
            "workspace",
            Status::CREATED,
        )
        .await;
        assert_eq!(created["status"], "needs_auth");
        assert_eq!(
            created["endpoint_url"],
            "https://backend.composio.dev/api/v3.1/toolkits/warehouse"
        );
        let target = target(&f, path, &created);
        for (mode, status, gets, posts, links) in [
            (AuthMode::Reuse, Status::OK, 2, 0, 1),
            (AuthMode::Ambiguous, Status::BAD_REQUEST, 2, 0, 0),
            (AuthMode::Create, Status::OK, 1, 1, 1),
            (AuthMode::Conflict, Status::OK, 3, 1, 1),
        ] {
            {
                let mut peer = mock.state.lock().unwrap();
                peer.auth = mode;
                peer.created_configs = 0;
                peer.requests.clear();
            }
            let response = start(&f, &admin, &target, status).await;
            if status == Status::OK {
                assert_eq!(
                    response["authorization_url"],
                    format!("http://{}/authorize", mock.address)
                );
            }
            let peer = mock.state.lock().unwrap();
            for (method, endpoint, count) in [
                (Method::GET, "/auth_configs", gets),
                (Method::POST, "/auth_configs", posts),
                (Method::POST, "/connected_accounts/link", links),
            ] {
                assert_eq!(
                    peer.requests
                        .iter()
                        .filter(|r| r.method == method && r.path == endpoint)
                        .count(),
                    count
                );
            }
        }
        let unsupported = create(
            &f,
            &admin,
            "unsupported",
            "apikey",
            "organization",
            Status::CREATED,
        )
        .await;
        let response = start(
            &f,
            &admin,
            &format!("{}/{}", org_path(&f), unsupported["id"].as_str().unwrap()),
            Status::BAD_REQUEST,
        )
        .await;
        assert!(
            response["message"]
                .as_str()
                .unwrap()
                .contains("does not support")
        );
    }

    #[tokio::test]
    #[allow(
        clippy::too_many_lines,
        reason = "Exercise the complete stateful Connect Link lifecycle"
    )]
    async fn callback_bound_to_session_and_authority_then_manual_check_and_revoke() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        let (member, id) = member(&f, "link-member@example.test").await;
        put_key(&f, &admin, PROJECT_KEY, None, Status::OK).await;
        create(
            &f,
            &admin,
            "bad",
            "../warehouse",
            "organization",
            Status::BAD_REQUEST,
        )
        .await;
        let created = create(
            &f,
            &admin,
            "warehouse",
            "warehouse",
            "organization",
            Status::CREATED,
        )
        .await;
        let target = target(&f, org_path, &created);
        for patch in [
            json!({"driver_kind":"remote_mcp"}),
            json!({"composio_toolkit_slug":"apikey"}),
            json!({"auth_kind":"oauth2"}),
        ] {
            let mut patch = patch;
            patch["expected_revision"] = created["configuration_revision"].clone();
            api(
                &f,
                &admin,
                Method::PATCH,
                &target,
                patch,
                Status::BAD_REQUEST,
            )
            .await;
        }
        mock.state.lock().unwrap().foreign_link = true;
        start(&f, &admin, &target, Status::BAD_GATEWAY).await;
        assert_eq!(flow_count(&f).await, 0);
        mock.state.lock().unwrap().foreign_link = false;
        sqlx::query("UPDATE organization_members SET role='admin' WHERE account_id=$1")
            .bind(id)
            .execute(&f.pool)
            .await
            .unwrap();
        start(&f, &member, &target, Status::OK).await;
        let flow = callback_url(&mock);
        callback(&f, &admin, &flow, false).await;
        assert_eq!(flow_count(&f).await, 1);
        sqlx::query("UPDATE organization_members SET role='member' WHERE account_id=$1")
            .bind(id)
            .execute(&f.pool)
            .await
            .unwrap();
        callback(&f, &member, &flow, false).await;
        assert_eq!(flow_count(&f).await, 0);
        assert!(
            mock.state
                .lock()
                .unwrap()
                .requests
                .iter()
                .all(|r| !r.path.starts_with("/connected_accounts/ca_"))
        );
        start(&f, &admin, &target, Status::OK).await;
        let flow = callback_url(&mock);
        mock.state.lock().unwrap().account = AccountMode::Initiated;
        callback(&f, &admin, &flow, false).await;
        callback(&f, &admin, &flow, false).await;
        assert_eq!(flow_count(&f).await, 0);
        for mode in [
            AccountMode::Initiated,
            AccountMode::WrongId,
            AccountMode::WrongUser,
            AccountMode::WrongToolkit,
            AccountMode::WrongAuth,
            AccountMode::Disabled,
        ] {
            mock.state.lock().unwrap().account = mode;
            assert_eq!(
                check(&f, &admin, &target, Status::CONFLICT).await["code"],
                "needs_auth"
            );
        }
        mock.state.lock().unwrap().account = AccountMode::Active;
        let summary = check(&f, &admin, &target, Status::OK).await;
        assert_eq!(summary["oauth_connected"], true);
        assert_eq!(summary["tool_count"], 2);
        assert!(!summary.to_string().contains("ca_3"));
        assert!(!summary.to_string().contains("owlspace_conn_"));
        let revision = summary["configuration_revision"].as_i64().unwrap();
        let cleared = api(
            &f,
            &admin,
            Method::POST,
            &format!("{target}/oauth/disconnect?expected_revision={revision}"),
            Value::Null,
            Status::OK,
        )
        .await;
        assert_eq!(cleared["oauth_connected"], false);
        assert_eq!(cleared["tool_count"], 0);
        assert_eq!(cleared["status"], "needs_auth");
        assert!(
            mock.state
                .lock()
                .unwrap()
                .requests
                .iter()
                .any(|r| r.path == "/connected_accounts/ca_3/revoke")
        );
        let events: Vec<String> = sqlx::query_scalar("SELECT operation FROM audit_events WHERE operation IN ('connector.oauth.connect','connector.oauth.disconnect') ORDER BY occurred_at").fetch_all(&f.pool).await.unwrap();
        assert_eq!(
            events,
            ["connector.oauth.connect", "connector.oauth.disconnect"]
        );
    }

    async fn connected_inventory(f: &Fixture, mock: &Mock, admin: &Browser) -> (String, i64) {
        let key = revision(&put_key(f, admin, PROJECT_KEY, None, Status::OK).await);
        let created = create(
            f,
            admin,
            "inventory",
            "warehouse",
            "workspace",
            Status::CREATED,
        )
        .await;
        let target = target(f, path, &created);
        start(f, admin, &target, Status::OK).await;
        callback(f, admin, &callback_url(mock), true).await;
        (target, key)
    }

    #[tokio::test]
    async fn disconnect_commits_before_revoking_only_the_original_account() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        let (target, _) = connected_inventory(&f, &mock, &admin).await;
        let disconnect_path = format!("{target}/oauth/disconnect");
        let original = api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await;
        let revision = original["connector"]["configuration_revision"]
            .as_i64()
            .unwrap();
        assert_ne!(original["connector"]["catalog_revision"], revision);
        for suffix in ["", "?expected_revision=0", "?expected_revision=-1"] {
            api(
                &f,
                &admin,
                Method::POST,
                &format!("{disconnect_path}{suffix}"),
                Value::Null,
                Status::BAD_REQUEST,
            )
            .await;
        }
        let conflict = api(
            &f,
            &admin,
            Method::POST,
            &format!("{disconnect_path}?expected_revision={}", revision + 1),
            Value::Null,
            Status::CONFLICT,
        )
        .await;
        assert_eq!(conflict["code"], "revision_conflict");
        assert!(
            !mock
                .state
                .lock()
                .unwrap()
                .requests
                .iter()
                .any(|r| r.path.ends_with("/revoke"))
        );
        assert_eq!(
            api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await,
            original
        );
        let gate = mock.pause_next("/connected_accounts/ca_1/revoke");
        let disconnect = format!("{disconnect_path}?expected_revision={revision}");
        let (cleared, ()) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(
                api(&f, &admin, Method::POST, &disconnect, Value::Null, Status::OK),
                async {
                    gate.reached.acquire().await.unwrap().forget();
                    let detail = api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await;
                    assert_eq!(detail["connector"]["status"], "needs_auth");
                    assert_eq!(detail["tools"], json!([]));
                    api(&f, &admin, Method::PATCH, &target, json!({
                        "expected_revision": detail["connector"]["configuration_revision"], "title":"Renamed while revoking"
                    }), Status::OK).await;
                    start(&f, &admin, &target, Status::OK).await;
                    callback(&f, &admin, &callback_url(&mock), true).await;
                    gate.release.add_permits(1);
                },
            )
        }).await.unwrap();
        assert_eq!(cleared["status"], "needs_auth");
        let final_state = api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await;
        assert_eq!(final_state["connector"]["title"], "Renamed while revoking");
        assert_eq!(final_state["connector"]["status"], "ready");
        assert_eq!(final_state["connector"]["tool_count"], 2);
        let token = pat(&f, &admin, "write").await;
        assert_eq!(
            structured(&tool_call(&f, &token, "inventory").await)["data"]["item"],
            "part-7"
        );
        let peer = mock.state.lock().unwrap();
        let revoked: Vec<_> = peer
            .requests
            .iter()
            .filter(|request| request.path.ends_with("/revoke"))
            .map(|request| request.path.as_str())
            .collect();
        assert_eq!(revoked, ["/connected_accounts/ca_1/revoke"]);
    }

    #[tokio::test]
    async fn delayed_composio_rejection_survives_a_title_edit_but_not_reconnect() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        let (target, _) = connected_inventory(&f, &mock, &admin).await;
        let token = pat(&f, &admin, "write").await;
        let execute = "/tools/execute/WAREHOUSE_GET_ITEM";
        mock.state.lock().unwrap().execute = ExecuteMode::Unauthorized;
        let gate = mock.pause_next(execute);
        let (rejected, ()) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(tool_call(&f, &token, "inventory"), async {
                gate.reached.acquire().await.unwrap().forget();
                let detail = api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await;
                api(&f, &admin, Method::PATCH, &target, json!({
                    "expected_revision":detail["connector"]["configuration_revision"],"title":"Metadata only"
                }), Status::OK).await;
                gate.release.add_permits(1);
            })
        }).await.unwrap();
        assert_eq!(structured(&rejected)["code"], "needs_auth");
        let detail = api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await;
        assert_eq!(detail["connector"]["status"], "needs_auth");
        assert_eq!(detail["tools"], json!([]));
        start(&f, &admin, &target, Status::OK).await;
        callback(&f, &admin, &callback_url(&mock), true).await;
        let gate = mock.pause_next(execute);
        let (rejected, ()) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(tool_call(&f, &token, "inventory"), async {
                gate.reached.acquire().await.unwrap().forget();
                let detail = api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await;
                let revision = detail["connector"]["configuration_revision"]
                    .as_i64()
                    .unwrap();
                api(
                    &f,
                    &admin,
                    Method::POST,
                    &format!("{target}/oauth/disconnect?expected_revision={revision}"),
                    Value::Null,
                    Status::OK,
                )
                .await;
                start(&f, &admin, &target, Status::OK).await;
                callback(&f, &admin, &callback_url(&mock), true).await;
                gate.release.add_permits(1);
            })
        })
        .await
        .unwrap();
        assert_eq!(structured(&rejected)["code"], "needs_auth");
        mock.state.lock().unwrap().execute = ExecuteMode::Success;
        assert_eq!(
            structured(&tool_call(&f, &token, "inventory").await)["data"]["item"],
            "part-7"
        );
    }

    #[tokio::test]
    async fn composio_verify_and_execute_share_a_deadline_with_dispatch_certainty() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        let (_, first_key) = connected_inventory(&f, &mock, &admin).await;
        let token = pat(&f, &admin, "write").await;
        put_key(&f, &admin, ROTATED_KEY, Some(first_key), Status::OK).await;
        mock.state.lock().unwrap().account = AccountMode::Unavailable;
        let before_dispatch = tool_call(&f, &token, "inventory").await;
        assert_eq!(structured(&before_dispatch)["executed"], false);
        assert!(
            mock.state
                .lock()
                .unwrap()
                .requests
                .iter()
                .all(|request| !request.path.starts_with("/tools/execute/"))
        );
        mock.state.lock().unwrap().account = AccountMode::Active;

        let verify = mock.pause_next("/connected_accounts/ca_1");
        let (output, execute) = tokio::time::timeout(Duration::from_secs(55), async {
            tokio::join!(tool_call(&f, &token, "inventory"), async {
                verify.reached.acquire().await.unwrap().forget();
                tokio::time::pause();
                tokio::time::advance(Duration::from_secs(15)).await;
                tokio::time::resume();
                let execute = mock.pause_next("/tools/execute/WAREHOUSE_GET_ITEM");
                verify.release.add_permits(1);
                execute.reached.acquire().await.unwrap().forget();
                tokio::time::pause();
                tokio::time::advance(Duration::from_secs(36)).await;
                tokio::time::resume();
                execute
            })
        })
        .await
        .expect(
            "the remaining shared budget expires while execute is still waiting for a response",
        );
        execute.release.add_permits(1);
        assert_eq!(structured(&output)["executed"], "unknown");
    }

    #[tokio::test]
    async fn key_rotation_reverifies_the_binding_and_delete_clears_it() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        put_key(&f, &admin, PROJECT_KEY, None, Status::OK).await;
        let conn = create(
            &f,
            &admin,
            "active",
            "warehouse",
            "workspace",
            Status::CREATED,
        )
        .await;
        let active = target(&f, path, &conn);
        let conn = create(
            &f,
            &admin,
            "pending",
            "warehouse",
            "workspace",
            Status::CREATED,
        )
        .await;
        let pending = target(&f, path, &conn);
        start(&f, &admin, &pending, Status::OK).await;
        let pending_callback = callback_url(&mock);
        start(&f, &admin, &active, Status::OK).await;
        callback(&f, &admin, &callback_url(&mock), true).await;
        assert_eq!(flow_count(&f).await, 1);
        let rotated_revision =
            revision(&put_key(&f, &admin, ROTATED_KEY, Some(1), Status::OK).await);
        assert!(rotated_revision > 1);
        assert_eq!(flow_count(&f).await, 0);
        callback(&f, &admin, &pending_callback, false).await;
        assert_eq!(
            check(&f, &admin, &pending, Status::CONFLICT).await["code"],
            "needs_auth"
        );
        let token = pat(&f, &admin, "write").await;
        let result = tool_call(&f, &token, "active").await;
        assert_eq!(structured(&result)["data"]["item"], "part-7");
        {
            let state = mock.state.lock().unwrap();
            let rotated: Vec<_> = state
                .requests
                .iter()
                .filter(|r| r.key == ROTATED_KEY)
                .map(|r| r.path.as_str())
                .collect();
            assert_eq!(
                rotated,
                [
                    "/connected_accounts",
                    "/connected_accounts/ca_2",
                    "/tools/execute/WAREHOUSE_GET_ITEM"
                ]
            );
        }
        let other_revision = revision(
            &put_key(
                &f,
                &admin,
                DIFFERENT_PROJECT,
                Some(rotated_revision),
                Status::OK,
            )
            .await,
        );
        let result = tool_call(&f, &token, "active").await;
        assert_eq!(structured(&result)["code"], "needs_auth");
        assert_eq!(structured(&result)["executed"], false);
        assert!(
            !mock
                .state
                .lock()
                .unwrap()
                .requests
                .iter()
                .any(|r| r.key == DIFFERENT_PROJECT && r.path.starts_with("/tools/execute"))
        );
        let renewed_revision =
            revision(&put_key(&f, &admin, PROJECT_KEY, Some(other_revision), Status::OK).await);
        start(&f, &admin, &active, Status::OK).await;
        callback(&f, &admin, &callback_url(&mock), true).await;
        delete_key(&f, &admin, renewed_revision, Status::NO_CONTENT).await;
        let detail = api(&f, &admin, Method::GET, &active, Value::Null, Status::OK).await;
        assert_eq!(detail["connector"]["oauth_connected"], false);
        assert_eq!(detail["connector"]["status"], "needs_auth");
        assert_eq!(detail["tools"], json!([]));
    }

    #[tokio::test]
    async fn key_recreation_rejects_old_and_unconditional_writes() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        let config = format!("{}/composio/config", org_path(&f));
        let old = revision(&put_key(&f, &admin, PROJECT_KEY, None, Status::OK).await);
        let gate = mock.pause_next("/connected_accounts");
        let (stale, recreated) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                put_key(&f, &admin, ROTATED_KEY, Some(old), Status::CONFLICT),
                async {
                    gate.reached.acquire().await.unwrap().forget();
                    delete_key(&f, &admin, old, Status::NO_CONTENT).await;
                    let recreated = put_key(&f, &admin, DIFFERENT_PROJECT, None, Status::OK).await;
                    gate.release.add_permits(1);
                    recreated
                }
            )
        })
        .await
        .unwrap();
        assert_eq!(stale["code"], "revision_conflict");
        assert!(revision(&recreated) > old);
        for expected in [None, Some(old)] {
            let response = put_key(&f, &admin, ROTATED_KEY, expected, Status::CONFLICT).await;
            assert_eq!(response["code"], "revision_conflict");
        }
        delete_key(&f, &admin, old, Status::CONFLICT).await;
        assert_eq!(
            api(&f, &admin, Method::GET, &config, Value::Null, Status::OK).await,
            recreated
        );
        let toolkit = format!("{}/composio/toolkits/warehouse", org_path(&f));
        let before = mock.state.lock().unwrap().requests.len();
        api(&f, &admin, Method::GET, &toolkit, Value::Null, Status::OK).await;
        let peer = mock.state.lock().unwrap();
        let mut requests = peer.requests[before..]
            .iter()
            .filter(|request| {
                request.method == Method::GET && request.path == "/toolkits/warehouse"
            })
            .peekable();
        assert!(requests.peek().is_some(), "expected a new toolkit lookup");
        assert!(requests.all(|request| request.key == DIFFERENT_PROJECT));
    }

    #[tokio::test]
    async fn created_auth_config_must_match_the_requested_managed_oauth_toolkit() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        put_key(&f, &admin, PROJECT_KEY, None, Status::OK).await;
        let created = create(
            &f,
            &admin,
            "inventory",
            "warehouse",
            "workspace",
            Status::CREATED,
        )
        .await;
        let target = target(&f, path, &created);
        for (section, field, value) in [
            ("toolkit", "slug", json!("other")),
            ("auth_config", "is_composio_managed", json!(false)),
            ("auth_config", "auth_scheme", json!("API_KEY")),
            ("auth_config", "is_disabled", json!(true)),
            ("auth_config", "status", json!("DISABLED")),
            ("auth_config", "status", Value::Null),
            ("auth_config", "id", json!("")),
        ] {
            {
                let mut peer = mock.state.lock().unwrap();
                let mut created = created_auth_config();
                created[section][field] = value;
                peer.auth = AuthMode::Create;
                peer.created_configs = 0;
                peer.created_auth_config = Some(created);
            }
            assert_eq!(
                start(&f, &admin, &target, Status::BAD_GATEWAY).await["code"],
                "connector_provider_error"
            );
        }
        assert_eq!(
            mock.state.lock().unwrap().link_requests,
            Vec::<Value>::new()
        );
        assert_eq!(flow_count(&f).await, 0);
        // Some v3.1 responses omit both status and is_disabled.
        {
            let mut peer = mock.state.lock().unwrap();
            let mut created = created_auth_config();
            created["auth_config"]
                .as_object_mut()
                .unwrap()
                .remove("status");
            peer.created_auth_config = Some(created);
            peer.created_configs = 0;
        }
        start(&f, &admin, &target, Status::OK).await;
    }

    #[tokio::test]
    async fn active_binding_survives_restart_request_and_transient_reverification_failure() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        let first = revision(&put_key(&f, &admin, PROJECT_KEY, None, Status::OK).await);
        let created = create(
            &f,
            &admin,
            "inventory",
            "warehouse",
            "workspace",
            Status::CREATED,
        )
        .await;
        let target = target(&f, path, &created);
        start(&f, &admin, &target, Status::OK).await;
        callback(&f, &admin, &callback_url(&mock), true).await;
        let before = api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await;
        assert_eq!(before["connector"]["oauth_connected"], true);
        assert_eq!(before["connector"]["tool_count"], 2);
        let calls = mock.state.lock().unwrap().requests.len();
        assert_eq!(
            start(&f, &admin, &target, Status::BAD_REQUEST).await["code"],
            "invalid_connector"
        );
        assert_eq!(mock.state.lock().unwrap().requests.len(), calls);
        put_key(&f, &admin, ROTATED_KEY, Some(first), Status::OK).await;
        mock.state.lock().unwrap().account = AccountMode::Unavailable;
        let refresh = format!("{target}/refresh");
        assert_eq!(
            api(
                &f,
                &admin,
                Method::POST,
                &refresh,
                Value::Null,
                Status::BAD_GATEWAY
            )
            .await["code"],
            "connector_provider_error"
        );
        assert_eq!(
            api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await,
            before
        );
        mock.state.lock().unwrap().account = AccountMode::Active;
        let token = pat(&f, &admin, "write").await;
        assert_eq!(
            structured(&tool_call(&f, &token, "inventory").await)["data"]["item"],
            "part-7"
        );
    }

    #[tokio::test]
    async fn stale_reverification_failure_does_not_erase_a_concurrently_verified_binding() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        let first = revision(&put_key(&f, &admin, PROJECT_KEY, None, Status::OK).await);
        let created = create(
            &f,
            &admin,
            "inventory",
            "warehouse",
            "workspace",
            Status::CREATED,
        )
        .await;
        let target = target(&f, path, &created);
        start(&f, &admin, &target, Status::OK).await;
        callback(&f, &admin, &callback_url(&mock), true).await;
        put_key(&f, &admin, ROTATED_KEY, Some(first), Status::OK).await;
        mock.state.lock().unwrap().account = AccountMode::WrongId;
        let token = pat(&f, &admin, "write").await;
        let gate = mock.pause_next("/connected_accounts/ca_1");
        let refresh = format!("{target}/refresh");
        let (rejected, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                api(
                    &f,
                    &admin,
                    Method::POST,
                    &refresh,
                    Value::Null,
                    Status::CONFLICT
                ),
                async {
                    gate.reached.acquire().await.unwrap().forget();
                    mock.state.lock().unwrap().account = AccountMode::Active;
                    assert_eq!(
                        structured(&tool_call(&f, &token, "inventory").await)["data"]["item"],
                        "part-7"
                    );
                    gate.release.add_permits(1);
                }
            )
        })
        .await
        .unwrap();
        assert_eq!(rejected["code"], "revision_conflict");
        let detail = api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await;
        assert_eq!(detail["connector"]["oauth_connected"], true);
        assert_eq!(detail["connector"]["tool_count"], 2);
        assert_eq!(
            structured(&tool_call(&f, &token, "inventory").await)["data"]["item"],
            "part-7"
        );
    }

    #[tokio::test]
    async fn catalog_revision_conflict_after_commit_preserves_successful_callback_and_check() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        put_key(&f, &admin, PROJECT_KEY, None, Status::OK).await;
        for (slug, manual) in [("callback", false), ("manual", true)] {
            let created = create(&f, &admin, slug, "warehouse", "workspace", Status::CREATED).await;
            let target = target(&f, path, &created);
            start(&f, &admin, &target, Status::OK).await;
            let url = callback_url(&mock);
            let gate = mock.pause_next("/toolkits/warehouse");
            tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(async {
                    if manual {
                        assert_eq!(check(&f, &admin, &target, Status::OK).await["oauth_connected"], true);
                    } else {
                        callback(&f, &admin, &url, true).await;
                    }
                }, async {
                    gate.reached.acquire().await.unwrap().forget();
                    let detail = api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await;
                    assert_eq!(detail["connector"]["oauth_connected"], true);
                    api(&f, &admin, Method::PATCH, &target,
                        json!({"expected_revision":revision(&detail["connector"]), "title":"Updated while syncing"}),
                        Status::OK).await;
                    gate.release.add_permits(1);
                });
            }).await.unwrap();
            let refreshed = api(
                &f,
                &admin,
                Method::POST,
                &format!("{target}/refresh"),
                Value::Null,
                Status::OK,
            )
            .await;
            assert_eq!(refreshed["tool_count"], 2);
        }
        let created = create(
            &f,
            &admin,
            "unauthorized",
            "warehouse",
            "workspace",
            Status::CREATED,
        )
        .await;
        let target = target(&f, path, &created);
        start(&f, &admin, &target, Status::OK).await;
        mock.state.lock().unwrap().catalog = CatalogMode::Unauthorized;
        assert_eq!(
            check(&f, &admin, &target, Status::CONFLICT).await["code"],
            "needs_auth"
        );
        let detail = api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await;
        assert_eq!(detail["connector"]["oauth_connected"], false);
        assert_eq!(detail["connector"]["status"], "needs_auth");
    }

    #[tokio::test]
    async fn rotating_key_fences_in_flight_verification_without_holding_database_locks() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        put_key(&f, &admin, PROJECT_KEY, None, Status::OK).await;
        let created = create(
            &f,
            &admin,
            "inventory",
            "warehouse",
            "workspace",
            Status::CREATED,
        )
        .await;
        let target = target(&f, path, &created);
        start(&f, &admin, &target, Status::OK).await;
        let url = callback_url(&mock);
        let gate = mock.pause_next("/connected_accounts/ca_1");
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(callback(&f, &admin, &url, false), async {
                gate.reached.acquire().await.unwrap().forget();
                put_key(&f, &admin, ROTATED_KEY, Some(1), Status::OK).await;
                gate.release.add_permits(1);
            });
        })
        .await
        .expect("key rotation must not wait for the provider verification");
        let detail = api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await;
        assert_eq!(detail["connector"]["status"], "needs_auth");
        assert_eq!(detail["tools"], json!([]));
        assert_eq!(flow_count(&f).await, 0);
    }

    #[tokio::test]
    #[allow(
        clippy::too_many_lines,
        reason = "Share one connected snapshot across response cases"
    )]
    async fn catalog_pins_version_retains_snapshot_and_executes_once_per_call() {
        let mock = mock().await;
        let Some((_db, f)) = fixture(&mock).await else {
            return;
        };
        let admin = owner(&f).await;
        put_key(&f, &admin, PROJECT_KEY, None, Status::OK).await;
        let created = create(
            &f,
            &admin,
            "inventory",
            "warehouse",
            "workspace",
            Status::CREATED,
        )
        .await;
        let target = target(&f, path, &created);
        start(&f, &admin, &target, Status::OK).await;
        callback(&f, &admin, &callback_url(&mock), true).await;
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT tool_name, provider_version FROM connector_tools ORDER BY tool_name",
        )
        .fetch_all(&f.pool)
        .await
        .unwrap();
        assert_eq!(
            rows,
            [
                (TOOL.into(), VERSION.into()),
                (EXTRA_TOOL.into(), VERSION.into())
            ]
        );
        let refresh = format!("{target}/refresh");
        for mode in [
            CatalogMode::TooLarge,
            CatalogMode::Nul,
            CatalogMode::WrongVersion,
            CatalogMode::Echo,
        ] {
            mock.state.lock().unwrap().catalog = mode;
            let failed = api(&f, &admin, Method::POST, &refresh, Value::Null, Status::OK).await;
            assert_eq!(failed["status"], "error");
            assert_eq!(failed["tool_count"], 2);
            assert_eq!(failed["catalog_revision"], 1);
            assert!(!failed["last_error"].as_str().unwrap().contains(PROJECT_KEY));
        }
        let token = pat(&f, &admin, "write").await;
        let discover = mcp(
            &f,
            &token,
            ("call_read_tool", "connectors.discover_connector_tools"),
            json!({"query":TOOL}),
        )
        .await;
        assert_eq!(structured(&discover)["items"][0]["tool"], TOOL);
        for (index, (mode, code, executed)) in [
            (ExecuteMode::Success, Value::Null, Value::Null),
            (
                ExecuteMode::Failure,
                json!("connector_call_failed"),
                json!(true),
            ),
            (
                ExecuteMode::ServerError,
                json!("outcome_unknown"),
                json!("unknown"),
            ),
            (
                ExecuteMode::InvalidJson,
                json!("outcome_unknown"),
                json!("unknown"),
            ),
            (
                ExecuteMode::InvalidFlag,
                json!("outcome_unknown"),
                json!("unknown"),
            ),
            (
                ExecuteMode::Dropped,
                json!("outcome_unknown"),
                json!("unknown"),
            ),
            (
                ExecuteMode::Echo,
                json!("outcome_unknown"),
                json!("unknown"),
            ),
            (ExecuteMode::Mirrored, Value::Null, Value::Null),
            (
                ExecuteMode::EnvelopeOversized,
                json!("response_too_large"),
                json!(true),
            ),
            (
                ExecuteMode::Oversized,
                json!("response_too_large"),
                json!("unknown"),
            ),
            (ExecuteMode::Unauthorized, json!("needs_auth"), json!(false)),
        ]
        .into_iter()
        .enumerate()
        {
            mock.state.lock().unwrap().execute = mode;
            let called = tool_call(&f, &token, "inventory").await;
            assert_eq!(structured(&called)["code"], code);
            assert_eq!(structured(&called)["executed"], executed);
            if matches!(mode, ExecuteMode::Mirrored) {
                assert_eq!(
                    structured(&called)["data"].as_str().unwrap().len(),
                    1_500_000
                );
                assert_eq!(
                    called["result"]["content"][0]["text"],
                    "Tool result; see structuredContent."
                );
            }
            assert_eq!(
                called["result"]["isError"].as_bool().unwrap_or(false),
                !code.is_null()
            );
            assert!(!called.to_string().contains("private upstream rejection"));
            assert!(!called.to_string().contains(PROJECT_KEY));
            assert_eq!(
                mock.state
                    .lock()
                    .unwrap()
                    .requests
                    .iter()
                    .filter(|r| r.path.starts_with("/tools/execute/"))
                    .count(),
                index + 1
            );
        }
        let detail = api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await;
        assert_eq!(detail["connector"]["status"], "needs_auth");
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_events WHERE operation = 'connector.call'",
        )
        .fetch_one(&f.pool)
        .await
        .unwrap();
        assert_eq!(count, 11);
        // A successful verification followed by catalog authorization failure is not a connected callback.
        mock.state.lock().unwrap().catalog = CatalogMode::Unauthorized;
        start(&f, &admin, &target, Status::OK).await;
        callback(&f, &admin, &callback_url(&mock), false).await;
        assert_eq!(
            api(&f, &admin, Method::GET, &target, Value::Null, Status::OK).await["connector"]["status"],
            "needs_auth"
        );
    }
}

#[tokio::test]
async fn connector_directory_pages_scope_slug_and_wire_budget_without_skipping() {
    let Some((_db, f)) = make_fixture(true, false).await else {
        return;
    };
    let browser = owner(&f).await;
    let personal = create_simple(&f, &browser, "personal", "only-personal").await;
    let organization = create_simple(&f, &browser, "organization", "only-org").await;
    assert_ne!(personal["id"], organization["id"]);
    sqlx::query("WITH page_sources AS (
        INSERT INTO connectors (organization_id,workspace_id,scope,slug,title,description,endpoint_url,auth_kind)
        SELECT $1,$2,'workspace','source-'||lpad(i::text,3,'0'),repeat(chr(1),128),repeat(chr(1),512),'https://example.test','none'
        FROM generate_series(1,52) i RETURNING id, slug)
        INSERT INTO connector_tools (organization_id,connector_id,tool_name,description,input_schema,schema_bytes)
        SELECT $1,id,'probe','','{\"type\":\"object\"}',17 FROM page_sources WHERE slug='source-025'")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).execute(&f.pool).await.unwrap();
    let token = pat(&f, &browser, "write").await;
    let page = |offset: usize| {
        mcp(
            &f,
            &token,
            ("call_read_tool", "connectors.list_connectors"),
            json!({"offset":offset}),
        )
    };
    let mut offset = 0;
    let mut found = Vec::new();
    loop {
        let result = page(offset).await;
        let rows = structured(&result);
        assert_eq!(rows["total"], 54);
        assert!(serde_json::to_vec(rows).unwrap().len() <= 128 * 1024);
        let items = rows["items"].as_array().unwrap();
        if offset == 0 {
            assert!(items.len() < 50, "first page must be byte-limited");
        }
        assert_ne!(items.as_slice(), &[] as &[Value]);
        found.extend(items.iter().map(|item| {
            (
                item["slug"].as_str().unwrap().to_owned(),
                item["tool_count"].as_i64().unwrap(),
            )
        }));
        let Some(next) = rows["next_offset"].as_u64() else {
            break;
        };
        offset += items.len();
        assert_eq!(next, u64::try_from(offset).unwrap());
    }
    let expected: Vec<_> = std::iter::once(("only-org".to_owned(), 0))
        .chain((1..=52).map(|i| (format!("source-{i:03}"), i64::from(i == 25))))
        .chain(std::iter::once(("only-personal".to_owned(), 0)))
        .collect();
    assert_eq!(found, expected);
    assert_eq!(
        structured(&page(usize::MAX).await),
        &json!({"items":[],"total":54,"next_offset":null})
    );
    let invalid = mcp(
        &f,
        &token,
        ("call_read_tool", "connectors.list_connectors"),
        json!({"limit":51}),
    )
    .await;
    assert_eq!(invalid["error"]["code"], -32602);
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise independent namespace limits and inactive rows with the same two accounts"
)]
async fn connector_namespace_limits_serialize_the_last_slot_and_count_inactive_registrations() {
    let Some((_db, f)) = make_fixture_with(true, false, |builder| {
        builder.with_quota_policy(owlspace_server::authority::AuthorityLimits {
            max_connectors_per_namespace: Some(1),
            ..Default::default()
        })
    })
    .await
    else {
        return;
    };
    let browser = owner(&f).await;
    let (admin, info) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("connector-quota-admin@example.test"),
            None,
        )
        .await,
    )
    .await;
    let admin_id: Uuid = serde_json::from_value(info["account_id"].clone()).unwrap();
    assert_ne!(admin_id, f.owner);
    expect(
        call(
            &f.app,
            Method::PUT,
            &format!(
                "{BROWSER}/organizations/{}/members/{admin_id}",
                f.scope.organization_id
            ),
            json!({"role":"admin"}),
            Some(&browser),
        )
        .await,
        Status::NO_CONTENT,
    )
    .await;
    let root = path(&f);
    let create = |actor, scope, slug| {
        call(
            &f.app,
            Method::POST,
            &root,
            json!({"scope":scope,"slug":slug,"title":slug,"endpoint_url":"https://mcp.example.test/mcp","auth_kind":"none"}),
            Some(actor),
        )
    };
    let mut workspace_connector = None;
    for scope in ["organization", "workspace"] {
        let (a, b) = tokio::join!(create(&browser, scope, "one"), create(&admin, scope, "two"));
        let (created, rejected) = if a.status() == Status::CREATED {
            (a, b)
        } else {
            (b, a)
        };
        let row = expect(created, Status::CREATED).await;
        assert_eq!(expect(rejected, Status::CONFLICT).await["scope"], scope);
        if scope == "workspace" {
            workspace_connector = Some(serde_json::from_value::<Uuid>(row["id"].clone()).unwrap());
        }
    }
    let id = workspace_connector.unwrap();
    for state in ["disabled", "needs_auth"] {
        sqlx::query("UPDATE connectors SET status=$2,enabled=($2<>'disabled') WHERE id=$1")
            .bind(id)
            .bind(state)
            .execute(&f.pool)
            .await
            .unwrap();
        assert_eq!(
            expect(
                create(&browser, "workspace", "extra").await,
                Status::CONFLICT
            )
            .await["code"],
            "quota_exceeded"
        );
    }
    for actor in [&browser, &admin] {
        expect(
            create(actor, "personal", "independent").await,
            Status::CREATED,
        )
        .await;
        assert_eq!(
            expect(create(actor, "personal", "extra").await, Status::CONFLICT).await["scope"],
            "personal"
        );
    }
    let deleted = call(
        &f.app,
        Method::DELETE,
        &format!("{root}/{id}?expected_revision=1"),
        Value::Null,
        Some(&browser),
    )
    .await;
    expect(deleted, Status::NO_CONTENT).await;
    expect(
        create(&browser, "workspace", "replacement").await,
        Status::CREATED,
    )
    .await;
}

#[tokio::test]
async fn webhook_counts_and_skill_bytes_are_independent_namespace_limits() {
    let Some((_db, f)) = make_fixture_with(true, true, |builder| {
        builder.with_quota_policy(owlspace_server::authority::AuthorityLimits {
            max_webhooks_per_namespace: Some(1),
            max_skill_bytes_per_namespace: Some(200),
            ..Default::default()
        })
    })
    .await
    else {
        return;
    };
    let browser = owner(&f).await;
    let org = format!("{BROWSER}/organizations/{}", f.scope.organization_id);
    let workspace = format!("{org}/workspaces/{}", f.scope.workspace_id);
    for (root, scope) in [(&org, "organization"), (&workspace, "workspace")] {
        let path = format!("{root}/webhooks");
        let register = || {
            call(
                &f.app,
                Method::POST,
                &path,
                json!({
                    "url":"https://example.test/outbound","event_types":["card.created"],"signing_secret":"A".repeat(43),"enabled":false,
                }),
                Some(&browser),
            )
        };
        expect(register().await, Status::CREATED).await;
        let rejected = expect(register().await, Status::CONFLICT).await;
        assert_eq!(rejected["scope"], scope);
        assert_eq!(rejected["metric"], "max_webhooks_per_namespace");
    }
    let path = format!("{workspace}/skills");
    let files = |slug, size| json!([{"path":"SKILL.md","content":format!("---\nname: {slug}\ndescription: Test\n---\n{}", "x".repeat(size))}]);
    let create = |scope, slug, size| {
        call(
            &f.app,
            Method::POST,
            &path,
            json!({"scope":scope,"files":files(slug,size)}),
            Some(&browser),
        )
    };
    let created = expect(create("workspace", "main", 130).await, Status::CREATED).await;
    let id = created["id"].as_str().unwrap();
    let edit_path = format!("{path}/{id}");
    let edit = |revision, bytes| {
        call(
            &f.app,
            Method::PUT,
            &edit_path,
            json!({"expected_revision":revision,"files":files("main",bytes)}),
            Some(&browser),
        )
    };
    assert_eq!(
        expect(edit(2, 190).await, Status::CONFLICT).await["code"],
        "revision_conflict"
    );
    assert_eq!(
        expect(edit(1, 190).await, Status::CONFLICT).await["metric"],
        "max_skill_bytes_per_namespace"
    );
    expect(create("workspace", "another", 10).await, Status::CONFLICT).await;
    expect(create("personal", "another", 10).await, Status::CREATED).await;
    expect(edit(1, 50).await, Status::OK).await;
    expect(create("workspace", "another", 10).await, Status::CREATED).await;
    expect(
        call(
            &f.app,
            Method::DELETE,
            &format!("{edit_path}?expected_revision=2"),
            Value::Null,
            Some(&browser),
        )
        .await,
        Status::NO_CONTENT,
    )
    .await;
    expect(edit(2, 190).await, Status::NOT_FOUND).await;
}
