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
                json!({"type":"object","properties":{"big":{"description":"界".repeat(4900)}}});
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
        if arguments.get("echo_credential") == Some(&Value::Bool(true)) {
            return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                "Tool failed with credential {TOKEN}"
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

async fn upstream(headers: &[(&'static str, &str)], json_responses: bool) -> Upstream {
    let mut expected = HeaderMap::new();
    for (name, value) in headers {
        expected.insert(*name, value.parse().unwrap());
    }
    let state = Arc::new(Peer {
        expected,
        posts: 0.into(),
        unauthorized: 0.into(),
        calls: 0.into(),
        fail_catalog: false.into(),
        catalog_fault: Mutex::new(None),
        catalog_pages: 0.into(),
        hold_catalog: false.into(),
        seen_catalog: Semaphore::new(0),
        continue_catalog: Semaphore::new(0),
        seen_call: Semaphore::new(0),
        continue_call: Semaphore::new(0),
    });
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
    let (db, url, pool) = common::postgres_migrated().await?;
    let auth = Arc::new(OnceLock::new());
    let capture = auth.clone();
    let built = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(secret(url)),
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        auth_local_signup_enabled: true,
        connector_allow_private_http: allow_private,
        webhook_encryption_key: with_key.then(|| secret(KEY)),
        ..ServerConfig::default()
    })
    .with_extension_routes(move |auth| {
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

async fn rpc_request(app: &Router, token: &str, request: Value) -> (Status, Value) {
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

pub(crate) async fn mcp(f: &Fixture, token: &str, name: &str, arguments: Value) -> Value {
    let mut arguments = arguments.as_object().unwrap().clone();
    arguments.insert("workspace_id".into(), json!(f.scope.workspace_id));
    let (status, result) = rpc(
        &f.app,
        token,
        "tools/call",
        json!({"name":name,"arguments":arguments}),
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
            "call_connector_tool",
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
        "call_connector_tool",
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
    let response = calls("discover_connector_tools", json!({"query":"http server"})).await;
    assert_eq!(structured(&response)["items"][0]["tool"], "getHTTPServer");
    let response = calls("discover_connector_tools", json!({"query":"GET_HTTP"})).await;
    assert_eq!(structured(&response)["items"][0]["tool"], "get_http");
    for query in ["bay number", "storage aisle"] {
        let response = calls("discover_connector_tools", json!({"query":query})).await;
        assert_eq!(structured(&response)["items"][0]["tool"], "secondary");
    }
    let response = calls("discover_connector_tools", json!({"query":"GETHTTPSERVER"})).await;
    assert_eq!(structured(&response)["detail"], "full");
    let response = calls("discover_connector_tools", json!({"query":"large_one"})).await;
    assert_eq!(structured(&response)["detail"], "summary");
    let response = calls(
        "discover_connector_tools",
        json!({"query":"large","detail":"full"}),
    )
    .await;
    let page = structured(&response);
    assert!(serde_json::to_vec(page).unwrap().len() <= 32_768);
    assert_eq!(page["next_offset"], 2);
    assert_eq!(
        page["items"][1]["input_schema"]["properties"]["big"]["description"],
        "界".repeat(4900)
    );
    let response = calls(
        "discover_connector_tools",
        json!({"query":"large","detail":"full","offset":2}),
    )
    .await;
    assert_eq!(structured(&response)["next_offset"], Value::Null);
    let response = calls(
        "describe_connector_tool",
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
    let response = calls("list_connector_tools", json!({"connector":"nonexistent"})).await;
    assert_eq!(structured(&response)["field"], "connector");
    assert_eq!(structured(&response)["items"], json!([]));
    let response = calls(
        "call_connector_tool",
        json!({"scope":"workspace","connector":"warehouse","tool":"missing","arguments":{}}),
    )
    .await;
    assert_eq!(structured(&response)["field"], "tool");
    assert_eq!(structured(&response)["executed"], false);
    assert_eq!(service.state.calls.load(Ordering::SeqCst), 0);
}

fn call_args(slug: &str, arguments: Value) -> Value {
    let mut input = json!({"scope":"workspace","connector":slug,"tool":"getHTTPServer"});
    input["arguments"] = arguments;
    input
}

#[tokio::test]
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
        "call_connector_tool",
        call_args("warehouse", json!({"audit_probe":"not an audit field"})),
    )
    .await;
    assert_eq!(structured(&output)["upstream"], "getHTTPServer");
    let output = mcp(
        &f,
        &token,
        "call_connector_tool",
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
    for _ in 0..32 {
        let app = f.app.clone();
        let token = token.clone();
        let mut arguments = call_args("warehouse", json!({"block":true}));
        arguments["workspace_id"] = json!(f.scope.workspace_id);
        inflight.spawn(async move {
            rpc(
                &app,
                &token,
                "tools/call",
                json!({"name":"call_connector_tool","arguments":arguments}),
            )
            .await
        });
    }
    tokio::time::timeout(
        Duration::from_secs(15),
        service.state.seen_call.acquire_many(32),
    )
    .await
    .unwrap()
    .unwrap()
    .forget();
    let reads = tokio::time::timeout(Duration::from_secs(5), async {
        for tool in ["list_boards", "list_channels"] {
            let result = mcp(&f, &token, tool, Value::Object(Map::new())).await;
            assert!(result["result"].is_object(), "{result}");
        }
    })
    .await;
    service.state.continue_call.add_permits(32);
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
        "call_connector_tool",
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
        "call_connector_tool",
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
        "method":"tools/call","params":{"name":"call_connector_tool","arguments":arguments}}),
    )
    .await;
    assert_eq!(status, Status::OK);
    assert_eq!(response["result"]["isError"], true);
    let result = structured(&response);
    assert_eq!(result["code"], "response_too_large", "{result}");
    assert_eq!(result["executed"], true);
    assert_eq!(service.state.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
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
    let response = tokio::time::timeout(
        Duration::from_secs(55),
        mcp(
            &f,
            &token,
            "call_connector_tool",
            call_args("warehouse", json!({"block":true})),
        ),
    )
    .await
    .expect("the production deadline must return a tool result");
    assert_eq!(structured(&response)["outcome_unknown"], true, "{response}");
    assert_eq!(service.state.calls.load(Ordering::SeqCst), 1);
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
    let response = mcp(&f, &token, "list_connectors", json!({})).await;
    let slugs: Vec<_> = structured(&response)["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, ["org", "workspace", "member-only"]);
    let (_, tools) = rpc(&f.app, &token, "tools/list", json!({})).await;
    assert!(
        tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["name"] == "call_connector_tool")
    );
    let view_token = pat(&f, &viewer, "read").await;
    let (_, tools) = rpc(&f.app, &view_token, "tools/list", json!({})).await;
    assert!(
        tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["name"] != "call_connector_tool")
    );
    assert!(mcp(&f, &view_token, "list_connectors", json!({})).await["error"].is_object());
    let (_, machine) = crate::dispatch::http::enroll(&f, &admin).await;
    let (status, _) = rpc(&f.app, &machine, "tools/list", json!({})).await;
    assert_eq!(status, Status::UNAUTHORIZED);
}
