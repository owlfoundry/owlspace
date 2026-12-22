#[path = "mcp_rechecker.rs"]
mod mcp_rechecker;

use std::{collections::HashMap, time::Duration};

use axum::{
    Router,
    http::{HeaderValue, Method, StatusCode, header},
};
use owlspace_server::{
    SchedulerMode, ServerBuilder, ServerConfig, ServerMode,
    authority::{DefaultAccess, OrgRole, WorkspaceRole},
};
use reqwest::{Client, RequestBuilder};
use rmcp::{
    ClientServiceExt,
    model::{
        CallToolRequestParams, ClientConfig, ClientJsonRpcMessage, ProtocolVersion,
        ReadResourceRequestParams,
    },
    service::ClientLifecycleMode,
    transport::streamable_http_client::{
        StreamableHttpClient, StreamableHttpClientTransport, StreamableHttpClientTransportConfig,
        StreamableHttpPostResponse,
    },
};
use serde_json::{Value, json};
use tokio::{
    io::AsyncWriteExt as _,
    net::{TcpListener, TcpStream},
    task::JoinHandle,
};
use uuid::Uuid;

use super::{Fixture, as_token, fixture_with_config, pair, refresh, register};
use crate::common::{
    self,
    auth::{BROWSER, Browser, call, expect, registration, secret, session},
    mcp::{call_params, discovered_names},
};

#[path = "mcp_collaboration.rs"]
mod collaboration;
#[path = "mcp_writes.rs"]
mod writes;

const PATH: &str = "/api/mcp";
const HOST: &str = "localhost:8080";
const PRIMARY: &str = "2026-07-28";
const LEGACY: &str = "2025-11-25";
const PROOF: &str = "remote-mcp-integration-fixture";

fn config(url: &str) -> ServerConfig {
    ServerConfig {
        database_url: Some(secret(url)),
        mode: ServerMode::Core,
        scheduler: SchedulerMode::External,
        internal_shared_secret: Some(secret(PROOF)),
        ..ServerConfig::default()
    }
}

struct Replica {
    endpoint: String,
    task: JoinHandle<()>,
}

impl Drop for Replica {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(app: Router) -> Replica {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}{PATH}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Replica { endpoint, task }
}

fn post(client: &Client, replica: &Replica, version: &str) -> RequestBuilder {
    client
        .post(&replica.endpoint)
        .header(header::HOST, HOST)
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header(header::CONTENT_TYPE, "application/json")
        .header("mcp-protocol-version", version)
}

fn tool_args(target: (&str, &str), arguments: &Value) -> CallToolRequestParams {
    serde_json::from_value(call_params(target, arguments.clone())).unwrap()
}

fn modern(method: &str, mut params: Value, progress: bool) -> Value {
    params["_meta"] = json!({"io.modelcontextprotocol/protocolVersion":PRIMARY,"io.modelcontextprotocol/clientCapabilities":{}});
    if progress {
        params["_meta"]["progressToken"] = json!(1);
    }
    json!({"jsonrpc":"2.0", "id":1, "method":method, "params":params})
}

fn legacy(method: &str, params: &Value) -> Value {
    json!({"jsonrpc":"2.0", "id":1, "method":method, "params":params})
}

async fn scoped_pat(f: &Fixture, surface: &str) -> String {
    pat_as(f, &f.owner, surface).await
}

async fn pat_as(f: &Fixture, browser: &Browser, surface: &str) -> String {
    pat_for(f, browser, surface, &[(f.scope.workspace_id, "read")]).await
}

async fn pat_for(
    f: &Fixture,
    browser: &Browser,
    surface: &str,
    workspaces: &[(Uuid, &str)],
) -> String {
    let workspaces: Vec<_> = workspaces
        .iter()
        .map(|(id, scope)| json!({"workspace_id":id,"scope":scope}))
        .collect();
    expect(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/pats"),
            json!({
                "organization_id": f.scope.organization_id, "workspaces": workspaces,
                "label":"Remote MCP integration", "surface":surface,
            }),
            Some(browser),
        )
        .await,
        StatusCode::CREATED,
    )
    .await["token"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn credentials(f: &Fixture) -> (String, String, Uuid, Uuid) {
    let org = f.scope.organization_id;
    let workspace = f.scope.workspace_id;
    let enrollment = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/organizations/{org}/machine-enrollments"),
            json!({"kind":"local_daemon","workspace_ids":[workspace]}),
            Some(&f.owner),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let machine = Uuid::new_v4();
    let issued = expect(call(&f.app, Method::POST, "/api/machine/enrollments/redeem",
        json!({"code":enrollment["code"], "organization_id":org, "machine_id":machine,"installation_id":Uuid::new_v4(),"name":"MCP Test Machine"}), None).await, StatusCode::CREATED).await;
    let agent = Uuid::new_v4();
    let registered = expect(
        call(
            &f.app,
            Method::POST,
            &format!(
                "{BROWSER}/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents"
            ),
            json!({"agent_id":agent, "name":"MCP Test Agent", "permissions":["read","write"]}),
            Some(&f.owner),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    (
        as_token(&issued, "credential").to_owned(),
        as_token(&registered, "credential").to_owned(),
        machine,
        agent,
    )
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn real_stateless_clients_use_two_postgres_replicas_and_live_oauth() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/app", config(&url)).await;
    let a = serve(f.app.clone()).await;
    let b = serve(
        ServerBuilder::single_organization(config(&url))
            .build()
            .await
            .unwrap(),
    )
    .await;
    let http = Client::new();
    let workspace = f.scope.workspace_id;
    let org = f.scope.organization_id;
    let oauth_client = register(&f.app).await;
    let tokens = pair(&f, &f.owner, &oauth_client, &[(workspace, "read")]).await;
    let access = as_token(&tokens, "access_token");

    let sdk = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(b.endpoint.clone())
            .auth_header(access)
            .custom_headers(HashMap::from([(
                header::HOST,
                HeaderValue::from_static(HOST),
            )])),
    );
    let sdk = ClientConfig::default()
        .serve_with_lifecycle(
            sdk,
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .unwrap();
    let tools = sdk.list_tools(None).await.unwrap();
    assert_eq!(
        tools
            .tools
            .iter()
            .map(|tool| tool.name.as_ref())
            .collect::<Vec<_>>(),
        ["discover_tools", "call_read_tool", "call_write_tool"]
    );
    assert_eq!(tools.ttl_ms, Some(0));
    for (tool, read) in tools.tools.iter().zip([true, true, false]) {
        assert_eq!(
            tool.annotations.as_ref().unwrap().read_only_hint,
            Some(read)
        );
    }
    let discover = sdk
        .call_tool(CallToolRequestParams::new("discover_tools"))
        .await
        .unwrap();
    assert!(
        discover.structured_content.unwrap()["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["group"] == "directory")
    );
    let result = sdk
        .call_tool(tool_args(
            ("call_read_tool", "identity.list_workspaces"),
            &json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(
        result.structured_content.unwrap()["items"][0]["id"],
        json!(workspace)
    );
    let boards = sdk
        .call_tool(tool_args(
            ("call_read_tool", "kanban.list_boards"),
            &json!({"workspace_id":workspace}),
        ))
        .await
        .unwrap();
    assert!(boards.structured_content.unwrap()["items"].is_array());
    let skills = sdk
        .call_tool(tool_args(
            ("call_read_tool", "skills.list_skills"),
            &json!({"workspace_id":workspace,"scope":"personal"}),
        ))
        .await
        .unwrap();
    assert_eq!(skills.structured_content.unwrap()["items"], json!([]));
    let read = sdk
        .read_resource(ReadResourceRequestParams::new(format!(
            "owlspace://workspace/{workspace}/instructions"
        )))
        .await
        .unwrap();
    assert_eq!(read.ttl_ms, Some(0));
    let instructions = sdk
        .call_tool(tool_args(
            ("call_read_tool", "context.get_instructions"),
            &json!({"workspace_id":workspace}),
        ))
        .await
        .unwrap();
    assert_eq!(instructions.structured_content.unwrap()["instructions"], "");
    let memory = sdk
        .call_tool(tool_args(
            ("call_read_tool", "context.memory_file_view"),
            &json!({"workspace_id":workspace,"scope":"personal"}),
        ))
        .await
        .unwrap();
    assert_eq!(memory.structured_content.unwrap()["items"], json!([]));
    sdk.cancel().await.unwrap();

    // Use the SDK's reqwest Streamable HTTP backend across both sockets with a
    // single legacy initialize. No replica ever receives a session identifier.
    let headers = HashMap::from([(header::HOST, HeaderValue::from_static(HOST))]);
    let init: ClientJsonRpcMessage = serde_json::from_value(legacy("initialize", &json!({"protocolVersion":LEGACY,"clientInfo":{"name":"integration","version":"1"},"capabilities":{}}))).unwrap();
    let result = http
        .post_message(
            a.endpoint.clone().into(),
            init,
            None,
            Some(access.to_owned()),
            headers.clone(),
        )
        .await
        .unwrap();
    assert!(matches!(result, StreamableHttpPostResponse::Json(_, None)));
    for replica in [&b, &a, &b] {
        let mut headers = headers.clone();
        headers.insert(
            "mcp-protocol-version".parse().unwrap(),
            HeaderValue::from_static(LEGACY),
        );
        let message = serde_json::from_value(legacy("tools/list", &json!({}))).unwrap();
        let result = http
            .post_message(
                replica.endpoint.clone().into(),
                message,
                None,
                Some(access.to_owned()),
                headers,
            )
            .await
            .unwrap();
        let StreamableHttpPostResponse::Json(body, None) = result else {
            panic!("expected legacy JSON without a session");
        };
        let body = serde_json::to_value(body).unwrap();
        let tools = body["result"]["tools"].as_array().unwrap();
        assert_eq!(
            tools.iter().map(|tool| &tool["name"]).collect::<Vec<_>>(),
            [
                &json!("discover_tools"),
                &json!("call_read_tool"),
                &json!("call_write_tool")
            ]
        );
    }

    let discover = post(&http, &a, PRIMARY)
        .bearer_auth(access)
        .header("mcp-method", "server/discover")
        .json(&modern("server/discover", json!({}), false))
        .send()
        .await
        .unwrap();
    assert_eq!(discover.status(), StatusCode::OK);
    assert_eq!(discover.headers()[header::CACHE_CONTROL], "no-store");
    let discover: Value = discover.json().await.unwrap();
    assert_eq!(discover["result"]["cacheScope"], "private");
    assert_eq!(discover["result"]["ttlMs"], 0);
    assert_eq!(
        discover["result"]["supportedVersions"],
        json!([PRIMARY, LEGACY])
    );

    let request = modern(
        "tools/call",
        call_params(
            ("call_read_tool", "kanban.list_boards"),
            json!({"workspace_id":workspace}),
        ),
        false,
    );
    let send = |method, name, workspace_header: String| {
        post(&http, &b, PRIMARY)
            .bearer_auth(access)
            .header("mcp-method", method)
            .header("mcp-name", name)
            .header("mcp-param-workspace-id", workspace_header)
            .json(&request)
    };
    assert_eq!(
        send("tools/call", "call_read_tool", workspace.to_string())
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    for (method, name, target) in [
        ("tools/list", "call_read_tool", workspace),
        ("tools/call", "discover_tools", workspace),
        ("tools/call", "call_read_tool", Uuid::new_v4()),
    ] {
        let response = send(method, name, target.to_string()).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            response.json::<Value>().await.unwrap()["error"]["code"],
            -32020
        );
    }

    let rejected_flat = post(&http, &b, LEGACY)
        .bearer_auth(access)
        .json(&legacy(
            "tools/call",
            &json!({"name":"list_boards","arguments":{"workspace_id":workspace}}),
        ))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert!(rejected_flat["error"].is_object(), "{rejected_flat}");
    let tools = legacy(
        "tools/call",
        &call_params(("call_read_tool", "identity.list_workspaces"), json!({})),
    );
    let (machine, agent, machine_id, agent_id) = credentials(&f).await;
    let mcp = scoped_pat(&f, "mcp_only").await;
    let all = scoped_pat(&f, "all").await;
    let machine_read = format!("/api/machine/organizations/{org}/workspaces/{workspace}/boards");
    assert_eq!(
        super::bearer_get(&f.app, &machine_read, &mcp).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        super::bearer_get(&f.app, &machine_read, &all).await,
        StatusCode::OK
    );
    for token in [mcp.as_str(), all.as_str(), agent.as_str()] {
        let response = post(&http, &b, LEGACY)
            .bearer_auth(token)
            .json(&tools)
            .send()
            .await
            .unwrap();
        let body = response.json::<Value>().await.unwrap();
        assert_eq!(
            body["result"]["structuredContent"]["items"][0]["id"],
            json!(workspace)
        );
    }
    let agent_read = legacy(
        "resources/read",
        &json!({"uri":format!("owlspace://workspace/{workspace}/machines/{machine_id}/agents/{agent_id}/instructions")}),
    );
    let resp = post(&http, &b, LEGACY)
        .bearer_auth(&agent)
        .json(&agent_read)
        .send()
        .await
        .unwrap();
    assert!(resp.json::<Value>().await.unwrap()["result"]["contents"].is_array());
    for token in [machine.as_str(), "malformed-bearer"] {
        let rejected = post(&http, &b, LEGACY)
            .bearer_auth(token)
            .json(&tools)
            .send()
            .await
            .unwrap();
        assert_eq!(rejected.status(), StatusCode::UNAUTHORIZED);
        assert!(
            rejected.headers()[header::WWW_AUTHENTICATE]
                .to_str()
                .unwrap()
                .ends_with(", error=\"invalid_token\"")
        );
    }
    let session = post(&http, &a, LEGACY)
        .header(header::COOKIE, &f.owner.cookie)
        .json(&tools)
        .send()
        .await
        .unwrap();
    assert_eq!(session.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        session.headers()[header::WWW_AUTHENTICATE],
        "Bearer resource_metadata=\"http://localhost:8080/.well-known/oauth-protected-resource/api/mcp\""
    );

    let mut tx = f.auth.begin().await.unwrap();
    let hidden = f
        .auth
        .authority()
        .create_workspace(&mut tx, f.actor, org, "Unselected", DefaultAccess::Read)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let read = legacy(
        "resources/read",
        &json!({"uri":format!("owlspace://workspace/{}", hidden.workspace_id)}),
    );
    let rejected = post(&http, &b, LEGACY)
        .bearer_auth(access)
        .json(&read)
        .send()
        .await
        .unwrap();
    assert_ne!(rejected.status(), StatusCode::UNAUTHORIZED);
    assert!(
        rejected
            .json::<Value>()
            .await
            .unwrap()
            .get("error")
            .is_some()
    );

    let old = as_token(&tokens, "refresh_token");
    let rotated = expect(
        refresh(&f.app, &oauth_client, old, None).await,
        StatusCode::OK,
    )
    .await;
    let rotated = as_token(&rotated, "access_token");
    assert_eq!(
        post(&http, &b, LEGACY)
            .bearer_auth(rotated)
            .json(&tools)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        refresh(&f.app, &oauth_client, old, None).await.status(),
        StatusCode::BAD_REQUEST
    );
    let revoked = post(&http, &b, LEGACY)
        .bearer_auth(rotated)
        .json(&tools)
        .send()
        .await
        .unwrap();
    assert_eq!(revoked.status(), StatusCode::UNAUTHORIZED);
    assert!(
        revoked.headers()[header::WWW_AUTHENTICATE]
            .to_str()
            .unwrap()
            .contains("invalid_token")
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn remote_mcp_enforces_http_admission_and_bounded_progress_streams() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/", config(&url)).await;
    let a = serve(f.app.clone()).await;
    let token = scoped_pat(&f, "mcp_only").await;
    let http = Client::new();
    for method in [Method::GET, Method::DELETE] {
        let response = http.request(method, &a.endpoint).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(response.headers()[header::ALLOW], "POST");
    }
    let ping = legacy("ping", &json!({}));
    for (name, value) in [
        (header::ORIGIN, "https://different.test"),
        (header::HOST, "different.test"),
    ] {
        let response = post(&http, &a, LEGACY)
            .header(name, value)
            .bearer_auth(&token)
            .json(&ping)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    let forwarded = |proof| {
        http.post(&a.endpoint)
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header("mcp-protocol-version", LEGACY)
            .header("x-owlspace-internal-public-host", HOST)
            .header("x-owlspace-internal-proxy-proof", proof)
            .bearer_auth(&token)
            .json(&ping)
    };
    assert_eq!(
        forwarded("invalid").send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        forwarded(PROOF).send().await.unwrap().status(),
        StatusCode::OK
    );
    assert_eq!(
        post(&http, &a, "2025-06-18")
            .bearer_auth(&token)
            .json(&ping)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    let without_version = http
        .post(&a.endpoint)
        .header(header::HOST, HOST)
        .header(header::ACCEPT, "application/json, text/event-stream")
        .bearer_auth(&token)
        .json(&ping)
        .send()
        .await
        .unwrap();
    assert_eq!(without_version.status(), StatusCode::BAD_REQUEST);
    let large = post(&http, &a, LEGACY)
        .bearer_auth(&token)
        .body(" ".repeat(1024 * 1024 + 1))
        .send()
        .await
        .unwrap();
    assert_eq!(large.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let progress = modern(
        "tools/call",
        call_params(("call_read_tool", "identity.list_workspaces"), json!({})),
        true,
    );
    let response = post(&http, &a, PRIMARY)
        .bearer_auth(&token)
        .header("mcp-method", "tools/call")
        .header("mcp-name", "call_read_tool")
        .json(&progress)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/event-stream")
    );
    let mut response = response;
    let first = response.chunk().await.unwrap().unwrap();
    let transactions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND state = 'idle in transaction'",
    ).fetch_one(&f.pool).await.unwrap();
    assert_eq!(
        transactions, 0,
        "MCP must close its read transaction before streaming"
    );
    let mut body = first.to_vec();
    body.extend(response.bytes().await.unwrap());
    let body = String::from_utf8(body).unwrap();
    assert!(body.contains("notifications/progress"));
    assert!(body.contains("structuredContent"));
    assert!(body.len() < 2 * 1024 * 1024);

    // Keep each admitted request pending on its HTTP body, after credential admission.
    let address = a
        .endpoint
        .strip_prefix("http://")
        .unwrap()
        .strip_suffix(PATH)
        .unwrap();
    let mut pending = Vec::new();
    for _ in 0..96 {
        let mut stream = TcpStream::connect(address).await.unwrap();
        stream.write_all(format!("POST {PATH} HTTP/1.1\r\nHost: {HOST}\r\nAuthorization: Bearer {token}\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nContent-Length: 1024\r\nMcp-Protocol-Version: {LEGACY}\r\n\r\n{{").as_bytes()).await.unwrap();
        pending.push(stream);
    }
    let capped = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let response = post(&http, &a, LEGACY)
                .bearer_auth(&token)
                .json(&ping)
                .send()
                .await
                .unwrap();
            if response.status() == StatusCode::SERVICE_UNAVAILABLE {
                break response;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(capped.headers()[header::RETRY_AFTER], "1");
    assert_eq!(capped.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(capped.headers()["x-owlspace-mcp-admission"], "rejected");
    assert_eq!(
        capped.json::<Value>().await.unwrap(),
        json!({"code":"mcp_admission_rejected","executed":false})
    );
    drop(pending);
}

async fn call_read(
    http: &Client,
    replica: &Replica,
    token: &str,
    target: (&str, &str),
    args: Value,
) -> Value {
    let request = legacy("tools/call", &call_params(target, args));
    let response = post(http, replica, LEGACY)
        .bearer_auth(token)
        .json(&request)
        .send()
        .await
        .unwrap();
    assert_ne!(response.status(), StatusCode::UNAUTHORIZED);
    response.json().await.unwrap()
}

async fn rpc(request: RequestBuilder) -> Value {
    let response = request.send().await.unwrap();
    let status = response.status();
    let body: Value = response.json().await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

fn structured(response: &Value) -> &Value {
    let content = &response["result"]["structuredContent"];
    assert!(content.is_object(), "{response}");
    content
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn mcp_columns_supply_the_revision_fences_for_card_creation_and_move() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/", config(&url)).await;
    let workspace = f.scope.workspace_id;
    let org = f.scope.organization_id;
    let root = format!("{BROWSER}/organizations/{org}/workspaces/{workspace}");
    expect(
        call(
            &f.app,
            Method::POST,
            &format!("{root}/boards"),
            json!({"name":"MCP revision fences"}),
            Some(&f.owner),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let token = pat_for(&f, &f.owner, "mcp_only", &[(workspace, "write")]).await;
    let (_, _, machine, agent) = credentials(&f).await;
    let replica = serve(f.app.clone()).await;
    let http = Client::new();
    let invoke = |name, args| call_read(&http, &replica, &token, name, args);
    let boards = invoke(
        ("call_read_tool", "kanban.list_boards"),
        json!({"workspace_id":workspace}),
    )
    .await;
    let board = &structured(&boards)["items"][0]["id"];
    let small = invoke(
        ("call_read_tool", "kanban.list_columns"),
        json!({"workspace_id":workspace,"board_id":board,"limit":1}),
    )
    .await;
    let first = structured(&small);
    assert_eq!(first["items"].as_array().unwrap().len(), 1);
    assert!(first["next_cursor"].is_string());
    let next = invoke(
        ("call_read_tool", "kanban.list_columns"),
        json!({"workspace_id":workspace,"board_id":board,"limit":1,"cursor":first["next_cursor"]}),
    )
    .await;
    assert_ne!(structured(&next)["items"][0]["id"], first["items"][0]["id"]);
    let args = || json!({"workspace_id":workspace,"board_id":board});
    let columns = invoke(("call_read_tool", "kanban.list_columns"), args()).await;
    let columns = structured(&columns);
    let column = |columns: &Value, category: &str| {
        columns["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|column| column["category"] == category)
            .unwrap()
            .clone()
    };
    let backlog = column(columns, "backlog");
    assert!(backlog["name"].is_string() && backlog["position"].is_i64());
    let created = invoke(("call_write_tool", "kanban.create_card"), json!({"workspace_id":workspace,"board_id":board,"column_id":backlog["id"],
        "expected_board_revision":columns["board_revision"],"expected_column_revision":backlog["revision"],"position":0,"title":"Pure MCP card"})).await;
    let card = structured(&created);
    let columns = invoke(("call_read_tool", "kanban.list_columns"), args()).await;
    let columns = structured(&columns);
    let location = |category| {
        let column = column(columns, category);
        json!({"board_id":board,"column_id":column["id"],"expected_board_revision":columns["board_revision"],"expected_column_revision":column["revision"]})
    };
    let moved = invoke(
        ("call_write_tool", "kanban.move_card"),
        json!({"workspace_id":workspace,"card_id":card["id"],"expected_revision":card["revision"],
        "from":location("backlog"),"to":location("ready"),"position":0}),
    )
    .await;
    let card = structured(&moved);
    assert_eq!(card["column_id"], column(columns, "ready")["id"]);
    assert_eq!(card["category"], "ready");

    // Seed a pending dispatch; both MCP reads must project the same committed observation.
    let card_id: Uuid = serde_json::from_value(card["id"].clone()).unwrap();
    let board_id: Uuid = serde_json::from_value(board.clone()).unwrap();
    let delivery_id = Uuid::new_v4();
    sqlx::query("INSERT INTO deliveries (organization_id,workspace_id,id,machine_id,target_agent_id,purpose,input_kind,
        actor_kind,authorizer_account_id,correlation_id,card_id,board_id,eligibility_generation,route_mode,state)
        VALUES ($1,$2,$3,$4,$5,'work','work','system',$6,$3,$7,$8,$9,'greenfield','pending')")
        .bind(org).bind(workspace).bind(delivery_id).bind(machine).bind(agent).bind(f.actor.account_id)
        .bind(card_id).bind(board_id).bind(card["eligibility_generation"].as_i64().unwrap()).execute(&f.pool).await.unwrap();
    let list = invoke(("call_read_tool", "kanban.list_cards"), args()).await;
    let details = invoke(
        ("call_read_tool", "kanban.get_card"),
        json!({"workspace_id":workspace,"card_id":card_id}),
    )
    .await;
    let task = &structured(&details)["task_status"];
    assert_eq!(task["status"], "queued");
    assert_eq!(task["delivery_id"], json!(delivery_id));
    assert_eq!(structured(&list)["items"][0]["task_status"], *task);
    let browser = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{root}/boards/{board_id}/cards"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(browser[0]["task_status"], *task);
}

async fn add_cards(f: &Fixture, root: &str) -> (Uuid, Vec<Value>) {
    let board = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{root}/boards"),
            json!({"name":"MCP Planning","instructions":"Read before working"}),
            Some(&f.owner),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let id: Uuid = serde_json::from_value(board["id"].clone()).unwrap();
    let columns = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{root}/boards/{id}/columns"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let column = columns
        .as_array()
        .expect("column snapshot")
        .iter()
        .find(|column| column["category"] == "backlog")
        .unwrap();
    let mut cards = Vec::new();
    for (position, title) in [(0, "First card"), (1, "Second card")] {
        let column_revision = column["revision"].as_i64().unwrap() + position;
        cards.push(expect(call(&f.app, Method::POST, &format!("{root}/boards/{id}/cards"),
            json!({"column_id":column["id"],"expected_board_revision":board["revision"],"expected_column_revision":column_revision,"position":position,"title":title}),
            Some(&f.owner)).await, StatusCode::CREATED).await);
    }
    (id, cards)
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn mcp_hides_private_conversations_and_fences_cross_replica_card_cursors() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/", config(&url)).await;
    let a = serve(f.app.clone()).await;
    let b = serve(
        ServerBuilder::single_organization(config(&url))
            .build()
            .await
            .unwrap(),
    )
    .await;
    let http = Client::new();
    let scope = f.scope;
    let root = format!(
        "{BROWSER}/organizations/{}/workspaces/{}",
        scope.organization_id, scope.workspace_id
    );
    let (member, user) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("mcp-reader@example.test"),
            None,
        )
        .await,
    )
    .await;
    let peer: Uuid = serde_json::from_value(user["account_id"].clone()).unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_member(&mut tx, f.actor, scope, peer, Some(WorkspaceRole::Member))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let (_, _, _, agent) = credentials(&f).await;
    let private = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{root}/channels"),
            json!({"kind":"private","name":"Private Planning","instructions":"Members only"}),
            Some(&f.owner),
        )
        .await,
        StatusCode::CREATED,
    )
    .await["id"]
        .clone();
    let dm = expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{root}/agent-dms/{agent}"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        StatusCode::OK,
    )
    .await["id"]
        .clone();
    let human_dm = expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{root}/human-dms/{peer}"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        StatusCode::OK,
    )
    .await["id"]
        .clone();
    let owner_token = scoped_pat(&f, "mcp_only").await;
    let member_token = pat_as(&f, &member, "mcp_only").await;
    let has = |payload: &Value, id: &Value| {
        payload["result"]["structuredContent"]["items"]
            .as_array()
            .expect("Channel list")
            .iter()
            .any(|row| &row["id"] == id)
    };
    let workspace_id = scope.workspace_id;
    let args = json!({"workspace_id":workspace_id});
    let owner_list = call_read(
        &http,
        &a,
        &owner_token,
        ("call_read_tool", "channels.list_channels"),
        args.clone(),
    )
    .await;
    assert!(has(&owner_list, &private) && has(&owner_list, &dm) && has(&owner_list, &human_dm));
    let write_token = pat_for(&f, &f.owner, "mcp_only", &[(workspace_id, "write")]).await;
    let write_list = call_read(
        &http,
        &a,
        &write_token,
        ("call_read_tool", "channels.list_channels"),
        args.clone(),
    )
    .await;
    for (listed, expected) in [(&owner_list, false), (&write_list, true)] {
        let row = listed["result"]["structuredContent"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == dm)
            .unwrap();
        assert_eq!(row["can_send"], expected);
    }
    let peer_list = call_read(
        &http,
        &b,
        &member_token,
        ("call_read_tool", "channels.list_channels"),
        args.clone(),
    )
    .await;
    assert!(!has(&peer_list, &private) && !has(&peer_list, &dm) && has(&peer_list, &human_dm));
    let direct = call_read(
        &http,
        &b,
        &owner_token,
        ("call_read_tool", "channels.get_channel_messages"),
        json!({"workspace_id":workspace_id,"channel_id":human_dm}),
    )
    .await;
    assert!(structured(&direct)["messages"].is_array());
    for (token, id) in [(&member_token, &private), (&member_token, &dm)] {
        let body = call_read(
            &http,
            &b,
            token,
            ("call_read_tool", "channels.get_channel_messages"),
            json!({"workspace_id":workspace_id,"channel_id":id}),
        )
        .await;
        assert!(body.get("error").is_some());
    }
    expect(
        call(
            &f.app,
            Method::POST,
            &format!("{root}/channels"),
            json!({"kind":"public","name":"Second public Channel"}),
            Some(&f.owner),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let first = call_read(
        &http,
        &a,
        &member_token,
        ("call_read_tool", "channels.list_channels"),
        json!({"workspace_id":workspace_id,"limit":1}),
    )
    .await;
    let cursor = &structured(&first)["next_cursor"];
    assert!(cursor.is_string());
    let private_id = private.as_str().unwrap();
    let response = call(
        &f.app,
        Method::PUT,
        &format!("{root}/channels/{private_id}/members/human/{peer}"),
        json!({"role":"member"}),
        Some(&f.owner),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let stale = call_read(
        &http,
        &b,
        &member_token,
        ("call_read_tool", "channels.list_channels"),
        json!({"workspace_id":workspace_id,"limit":1,"cursor":cursor}),
    )
    .await;
    assert_eq!(stale["error"]["code"], -32602, "{stale}");
    assert!(has(
        &call_read(
            &http,
            &b,
            &member_token,
            ("call_read_tool", "channels.list_channels"),
            args.clone()
        )
        .await,
        &private
    ));
    let (board, cards) = add_cards(&f, &root).await;
    let list = |cursor: Value| json!({"workspace_id":workspace_id,"board_id":board,"limit":1,"cursor":cursor});
    let first = call_read(
        &http,
        &a,
        &member_token,
        ("call_read_tool", "kanban.list_cards"),
        list(Value::Null),
    )
    .await;
    assert_eq!(
        first["result"]["structuredContent"]["items"][0]["id"],
        cards[0]["id"]
    );
    let cursor = first["result"]["structuredContent"]["next_cursor"].clone();
    assert!(cursor.is_string());
    let second = call_read(
        &http,
        &b,
        &member_token,
        ("call_read_tool", "kanban.list_cards"),
        list(cursor.clone()),
    )
    .await;
    assert_eq!(
        second["result"]["structuredContent"]["items"][0]["id"],
        cards[1]["id"]
    );
    let cross = call_read(
        &http,
        &b,
        &owner_token,
        ("call_read_tool", "kanban.list_cards"),
        list(cursor.clone()),
    )
    .await;
    assert_eq!(cross["error"]["code"], -32602);
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_organization_member(
            &mut tx,
            f.actor,
            scope.organization_id,
            peer,
            Some(OrgRole::Admin),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let stale = call_read(
        &http,
        &b,
        &member_token,
        ("call_read_tool", "kanban.list_cards"),
        list(cursor),
    )
    .await;
    assert_eq!(stale["error"]["code"], -32602);
    let admin_list = call_read(
        &http,
        &b,
        &member_token,
        ("call_read_tool", "channels.list_channels"),
        args,
    )
    .await;
    assert!(has(&admin_list, &private) && !has(&admin_list, &dm) && has(&admin_list, &human_dm));
    let number = format!("#{}", cards[0]["card_number"].as_i64().unwrap());
    for reference in [cards[0]["id"].as_str().unwrap(), &number] {
        let body = call_read(
            &http,
            &b,
            &member_token,
            ("call_read_tool", "kanban.get_card"),
            json!({"workspace_id":workspace_id,"card_id":reference}),
        )
        .await;
        let card = &body["result"]["structuredContent"];
        assert_eq!(card["id"], cards[0]["id"], "unexpected read: {body}");
        assert!(card["assignee_principal_ids"].is_array());
        assert!(card["prerequisite_ids"].is_array());
        assert!(card["linked_discussions"].is_array());
    }
}

#[tokio::test]
async fn typescript_sdks_interoperate_with_core_and_gateway() {
    if std::env::var_os("OWLSPACE_TEST_POSTGRES_URL").is_none() && !common::docker_required() {
        return;
    }
    let (_db, url, pool) = common::postgres_migrated()
        .await
        .expect("required PG17 fixture");
    let f = fixture_with_config(url.clone(), pool, "/app", config(&url)).await;
    let (_, _, _, target) = credentials(&f).await;
    let workspace = f.scope.workspace_id;
    let client = register(&f.app).await;
    let tokens = pair(&f, &f.owner, &client, &[(workspace, "write")]).await;
    let core = serve(f.app).await;
    let gateway = serve(
        ServerBuilder::single_organization(ServerConfig {
            mode: ServerMode::Gateway,
            core_url: Some(core.endpoint.trim_end_matches(PATH).to_owned()),
            internal_shared_secret: Some(secret(PROOF)),
            ..ServerConfig::default()
        })
        .build()
        .await
        .unwrap(),
    )
    .await;
    let mut command = tokio::process::Command::new("node");
    command
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/interop/mcp/verify_mcp.mjs"
        ))
        .args([
            &core.endpoint,
            &gateway.endpoint,
            &workspace.to_string(),
            &target.to_string(),
        ])
        .env("OWLSPACE_MCP_TEST_TOKEN", as_token(&tokens, "access_token"));
    let output = crate::process::collect(command, Duration::from_secs(45), None)
        .await
        .expect("start Node 24 (run make mcp-interop-install)");
    print!("{}", String::from_utf8_lossy(&output.stdout));
    assert!(
        output.status.success(),
        "Node MCP interop failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

const EXTENSION_SKILL: &str = "skill://hosted-page/SKILL.md";
const EXTENSION_SUPPORT: &str = "skill://hosted-page/references/format.md";
const EXTENSION_BODY: &str = "---\nname: hosted-page\ndescription: Compose a hosted page in a Workspace.\nmetadata:\n  version: '1'\n---\n# Compose a hosted page\n";
const EXTENSION_REFERENCE: &str = "# Page format\n\nUse UTF-8: Grüße.\n";

struct ExampleExtension(usize);

impl owlspace_server::McpExtensionProvider for ExampleExtension {
    fn tools(&self) -> Vec<owlspace_server::McpExtensionTool> {
        (0..self.0)
            .map(|index| owlspace_server::McpExtensionTool {
                group: "hosted",
                read_only: true,
                definition: rmcp::model::Tool::new(
                    if index == 0 {
                        "hosted_page_workspace".to_owned()
                    } else {
                        format!("hosted_page_workspace_{index:02}")
                    },
                    "Read the Workspace name for its hosted page.",
                    json!({
                        "type":"object", "additionalProperties":false
                    })
                    .as_object()
                    .unwrap()
                    .clone(),
                ),
                action: owlspace_server::authority::WorkspaceAction::Read,
            })
            .collect()
    }

    fn skills(&self) -> Vec<owlspace_server::McpStaticSkill> {
        const FILES: &[(&str, &[u8])] = &[
            ("SKILL.md", EXTENSION_BODY.as_bytes()),
            ("references/format.md", EXTENSION_REFERENCE.as_bytes()),
        ];
        vec![owlspace_server::McpStaticSkill {
            name: "hosted-page",
            files: FILES,
        }]
    }

    fn is_visible<'a>(
        &'a self,
        mut context: owlspace_server::McpExtensionContext<'a>,
        _: &'a str,
    ) -> futures_util::future::BoxFuture<'a, Result<bool, rmcp::model::ErrorData>> {
        Box::pin(async move {
            let scope = context.scope();
            let enabled: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM instruction_items WHERE (organization_id,workspace_id) = ($1,$2) AND scope = 'workspace' AND enabled AND body = 'hosting enabled')")
                .bind(scope.organization_id).bind(scope.workspace_id).fetch_one(context.connection()).await.unwrap();
            Ok(context.agent_id().is_none() && enabled)
        })
    }

    fn call_tool<'a>(
        &'a self,
        mut context: owlspace_server::McpExtensionContext<'a>,
        _: CallToolRequestParams,
    ) -> futures_util::future::BoxFuture<
        'a,
        Result<owlspace_server::McpExtensionOutcome, rmcp::model::ErrorData>,
    > {
        Box::pin(async move {
            let scope = context.scope();
            let name: String = sqlx::query_scalar(
                "SELECT name FROM workspaces WHERE (organization_id,id) = ($1,$2)",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .fetch_one(context.connection())
            .await
            .unwrap();
            Ok(owlspace_server::McpExtensionOutcome::Complete(
                rmcp::model::CallToolResult::structured(
                    json!({"workspace_id":scope.workspace_id,"name":name,"account_id":context.account_id()}),
                ),
            ))
        })
    }
}

struct WakeExtension {
    pool: sqlx::PgPool,
    deadline: time::OffsetDateTime,
}

fn oversized_extension_error() -> rmcp::model::ErrorData {
    // JSON escaping pushes the serialized error over 2 MiB.
    rmcp::model::ErrorData::internal_error(
        "oversized extension error",
        Some(json!("\u{0001}".repeat(400 * 1024))),
    )
}

impl owlspace_server::McpExtensionProvider for WakeExtension {
    fn tools(&self) -> Vec<owlspace_server::McpExtensionTool> {
        vec![owlspace_server::McpExtensionTool {
            group: "test",
            read_only: false,
            definition: rmcp::model::Tool::new(
                "observe_commit",
                "Test the extension commit boundary.",
                json!({
                    "type":"object", "properties": {
                        "phase":{"enum":["rollback","committed_error","committed_large_error"]}
                    }, "required":["phase"], "additionalProperties":false
                })
                .as_object()
                .unwrap()
                .clone(),
            ),
            action: owlspace_server::authority::WorkspaceAction::Write,
        }]
    }

    fn skills(&self) -> Vec<owlspace_server::McpStaticSkill> {
        Vec::new()
    }

    fn is_visible<'a>(
        &'a self,
        mut context: owlspace_server::McpExtensionContext<'a>,
        _: &'a str,
    ) -> futures_util::future::BoxFuture<'a, Result<bool, rmcp::model::ErrorData>> {
        Box::pin(async move {
            let scope = context.scope();
            let name: String = sqlx::query_scalar(
                "SELECT name FROM workspaces WHERE (organization_id,id)=($1,$2)",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .fetch_one(context.connection())
            .await
            .unwrap();
            if name == "committed_large_error" {
                Err(oversized_extension_error())
            } else {
                Ok(context.agent_id().is_some())
            }
        })
    }

    fn call_tool<'a>(
        &'a self,
        mut context: owlspace_server::McpExtensionContext<'a>,
        request: CallToolRequestParams,
    ) -> futures_util::future::BoxFuture<
        'a,
        Result<owlspace_server::McpExtensionOutcome, rmcp::model::ErrorData>,
    > {
        use rmcp::model::ErrorData;

        Box::pin(async move {
            let phase = request.arguments.as_ref().unwrap()["phase"]
                .as_str()
                .unwrap()
                .to_owned();
            let scope = context.scope();
            context.wake_after_commit(self.deadline + time::Duration::seconds(20));
            context.wake_after_commit(self.deadline);
            sqlx::query("UPDATE workspaces SET name=$3 WHERE (organization_id,id)=($1,$2)")
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(&phase)
                .execute(context.connection())
                .await
                .unwrap();
            if phase == "rollback" {
                return Err(ErrorData::internal_error("rollback requested", None));
            }
            let pool = self.pool.clone();
            let deadline = self.deadline;
            Ok(owlspace_server::McpExtensionOutcome::AfterCommit(Box::pin(
                async move {
                    // An independent transaction can immediately lock the changed row and see the commit.
                    let mut tx = pool.begin().await.unwrap();
                    let name: String = sqlx::query_scalar("SELECT name FROM workspaces WHERE (organization_id,id)=($1,$2) FOR UPDATE NOWAIT")
                    .bind(scope.organization_id).bind(scope.workspace_id)
                    .fetch_one(&mut *tx).await.unwrap();
                    assert_eq!(name, phase);
                    tx.commit().await.unwrap();
                    owlspace_server::jobs::record_committed_wake(
                        deadline + time::Duration::seconds(10),
                    );
                    Err(if phase == "committed_large_error" {
                        oversized_extension_error()
                    } else {
                        ErrorData::internal_error("post-commit error", None)
                    })
                },
            )))
        })
    }
}

#[tokio::test]
async fn in_process_agent_mcp_shares_authority_dispatch_and_committed_wakes() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/app", config(&url)).await;
    let (machine, credential, machine_id, agent_id) = credentials(&f).await;
    let pat = scoped_pat(&f, "mcp_only").await;
    let deadline = time::OffsetDateTime::now_utc() + time::Duration::minutes(1);
    let built = ServerBuilder::single_organization(config(&url))
        .with_mcp_extension_provider(WakeExtension {
            pool: f.pool.clone(),
            deadline,
        })
        .build_server()
        .await
        .unwrap();
    let mcp = built.mcp.unwrap();
    let tools = mcp.list_tools(&credential, None).await.unwrap();
    assert!(tools.tools.iter().any(|tool| tool.name == "call_read_tool"));
    for wrong in [machine, pat] {
        assert!(mcp.list_tools(&wrong, None).await.is_err());
    }

    let replica = serve(built.router).await;
    let http = Client::new();
    let request = call_params(("call_read_tool", "identity.list_workspaces"), json!({}));
    let wire = rpc(post(&http, &replica, PRIMARY)
        .bearer_auth(&credential)
        .header("mcp-method", "tools/call")
        .header("mcp-name", "call_read_tool")
        .json(&modern("tools/call", request, false)))
    .await;
    let direct = mcp
        .call_tool(
            &credential,
            tool_args(("call_read_tool", "identity.list_workspaces"), &json!({})),
        )
        .await;
    assert_eq!(
        direct.result.unwrap().structured_content.as_ref(),
        Some(structured(&wire))
    );

    assert_extension_wake_and_response_budget(&mcp, &credential, &f, deadline).await;

    expect(
        call(
            &f.app,
            Method::DELETE,
            &format!(
                "{BROWSER}/organizations/{}/workspaces/{}/machines/{machine_id}/agents/{agent_id}",
                f.scope.organization_id, f.scope.workspace_id
            ),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        StatusCode::NO_CONTENT,
    )
    .await;
    assert!(mcp.list_tools(&credential, None).await.is_err());
    assert!(
        mcp.call_tool(
            &credential,
            tool_args(("call_read_tool", "identity.list_workspaces"), &json!({}))
        )
        .await
        .result
        .is_err()
    );
}

async fn assert_extension_wake_and_response_budget(
    mcp: &owlspace_server::AgentMcp,
    credential: &str,
    f: &Fixture,
    deadline: time::OffsetDateTime,
) {
    let oversized = "MCP result exceeds the response byte limit";
    let bounded = json!({"code":"response_too_large"});
    for (phase, message, next_wake, error_data) in [
        ("rollback", "rollback requested", None, None),
        ("committed_error", "post-commit error", Some(deadline), None),
        (
            "committed_large_error",
            oversized,
            Some(deadline),
            Some(bounded.clone()),
        ),
    ] {
        let result = mcp
            .call_tool(
                credential,
                tool_args(
                    ("call_write_tool", "test.observe_commit"),
                    &json!({"workspace_id":f.scope.workspace_id,"phase":phase}),
                ),
            )
            .await;
        let failure = result.result.unwrap_err();
        assert_eq!(failure.message, message);
        assert_eq!(failure.data, error_data);
        assert_eq!(result.next_wake_at, next_wake);
        if phase == "rollback" {
            let name: String = sqlx::query_scalar("SELECT name FROM workspaces WHERE id=$1")
                .bind(f.scope.workspace_id)
                .fetch_one(&f.pool)
                .await
                .unwrap();
            assert_ne!(name, phase);
        }
    }
    let tools = mcp.list_tools(credential, None).await.unwrap();
    assert_eq!(tools.tools.len(), 3);
    let failure = mcp
        .call_tool(
            credential,
            CallToolRequestParams::new("discover_tools").with_arguments(
                json!({"group":"test","workspace_id":f.scope.workspace_id})
                    .as_object()
                    .unwrap()
                    .clone(),
            ),
        )
        .await
        .result
        .unwrap_err();
    assert_eq!(failure.message, oversized);
    assert_eq!(failure.data, Some(bounded));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn hosted_extension_skills_and_tools_recheck_authority_on_every_request() {
    use sha2::{Digest as _, Sha256};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = super::fixture_with_builder(url.clone(), pool, "/app", config(&url), |builder| {
        builder.with_mcp_extension_provider(ExampleExtension(1))
    })
    .await;
    let workspace = f.scope.workspace_id;
    sqlx::query("INSERT INTO instruction_items (organization_id, workspace_id, id, scope, title, body) SELECT organization_id, id, gen_random_uuid(), 'workspace', 'Hosting', 'hosting enabled' FROM workspaces WHERE id = $1")
        .bind(workspace)
        .execute(&f.pool)
        .await
        .unwrap();
    let human = scoped_pat(&f, "mcp_only").await;
    let (_, agent, _, agent_id) = credentials(&f).await;
    sqlx::query("UPDATE agents SET permissions = ARRAY['read'], delivery_purposes = ARRAY['automation'] WHERE id = $1")
        .bind(agent_id).execute(&f.pool).await.unwrap();
    let replica = serve(f.app).await;
    let http = Client::new();
    let request = |token: &str, method: &str, params: Value, name: Option<&str>| {
        let mut req = post(&http, &replica, PRIMARY)
            .bearer_auth(token)
            .header("mcp-method", method);
        if let Some(name) = name {
            req = req.header("mcp-name", name);
        }
        req.json(&modern(method, params, false))
    };
    let rpc = |req: RequestBuilder| async move {
        req.send().await.unwrap().json::<Value>().await.unwrap()
    };
    let listing = rpc(request(&human, "skills/list", json!({}), None)).await;
    let entry = &listing["result"]["skills"][2];
    assert_eq!(entry["uri"], EXTENSION_SKILL);
    assert_eq!(entry["frontmatter"]["metadata"]["version"], "1");
    assert_eq!(listing["result"]["cacheScope"], "private");
    let retrieved = rpc(request(
        &human,
        "skills/get",
        json!({"uri":EXTENSION_SKILL}),
        None,
    ))
    .await;
    assert_eq!(retrieved["result"]["skill"], *entry);
    for (uri, exact) in [
        (EXTENSION_SKILL, EXTENSION_BODY),
        (EXTENSION_SUPPORT, EXTENSION_REFERENCE),
    ] {
        let file = entry["resources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|file| file["uri"] == uri)
            .unwrap();
        let resource = rpc(request(
            &human,
            "resources/read",
            json!({"uri":uri}),
            Some(uri),
        ))
        .await;
        let contents = resource["result"]["contents"][0]["text"].as_str().unwrap();
        assert_eq!(contents, exact);
        assert_eq!(file["size"], exact.len());
        assert_eq!(
            file["digest"],
            format!(
                "sha256:{}",
                hex::encode(Sha256::digest(contents.as_bytes()))
            )
        );
    }
    let tool = |token: &str| {
        request(
            token,
            "tools/call",
            call_params(
                ("call_read_tool", "hosted.hosted_page_workspace"),
                json!({"workspace_id":workspace}),
            ),
            Some("call_read_tool"),
        )
    };
    assert_eq!(
        tool(&human).send().await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    let invoke =
        |token: &str| rpc(tool(token).header("mcp-param-workspace-id", workspace.to_string()));
    assert_eq!(
        invoke(&human).await["result"]["structuredContent"]["account_id"],
        json!(f.actor.account_id)
    );
    for token in [&human, &agent] {
        let tools = rpc(request(
            token,
            "tools/call",
            json!({"name":"discover_tools","arguments":{}}),
            Some("discover_tools"),
        ))
        .await;
        let list = discovered_names(&tools);
        assert_eq!(
            list.contains(&"hosted.hosted_page_workspace"),
            token == &human
        );
        assert_eq!(list.contains(&"automation.agent_notify"), token == &agent);
        assert!(!list.contains(&"kanban.create_card"));
    }
    assert!(invoke(&agent).await["error"].is_object());
    assert_eq!(
        rpc(request(&agent, "skills/list", json!({}), None)).await["result"]["skills"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    sqlx::query("DELETE FROM instruction_items WHERE workspace_id = $1 AND scope = 'workspace' AND title = 'Hosting'")
        .bind(workspace)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        rpc(request(
            &human,
            "skills/get",
            json!({"uri":EXTENSION_SKILL}),
            None
        ))
        .await["error"]["code"],
        -32602
    );
    assert!(
        rpc(request(
            &human,
            "resources/read",
            json!({"uri":EXTENSION_SUPPORT}),
            Some(EXTENSION_SUPPORT)
        ))
        .await["error"]
            .is_object()
    );
    assert!(invoke(&human).await["error"].is_object());
}

#[tokio::test]
async fn oauth_refresh_keeps_archived_read_bindings_and_rejects_archived_write_bindings() {
    use owlspace_server::authority::WorkspaceLifecycle;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/", config(&url)).await;
    let org = f.scope.organization_id;
    let mut tx = f.auth.begin().await.unwrap();
    let archive = f
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            f.actor,
            org,
            "Archived read binding",
            DefaultAccess::Read,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let client = register(&f.app).await;
    let read_bindings = [
        (archive.workspace_id, "read"),
        (f.scope.workspace_id, "write"),
    ];
    let write_bindings = [(archive.workspace_id, "write")];
    let read = pair(&f, &f.owner, &client, &read_bindings).await;
    let write = pair(&f, &f.owner, &client, &write_bindings).await;
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_lifecycle(&mut tx, f.actor, archive, WorkspaceLifecycle::Archive)
        .await
        .unwrap()
        .commit(tx, f.auth.authority())
        .await
        .unwrap();

    let rotated = expect(
        refresh(&f.app, &client, as_token(&read, "refresh_token"), None).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        expect(
            refresh(&f.app, &client, as_token(&write, "refresh_token"), None).await,
            StatusCode::BAD_REQUEST
        )
        .await["error"],
        "invalid_grant"
    );
    let prepared = super::prepare(&f, &f.owner, &client).await;
    let entry = prepared["organizations"][0]["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["workspace_id"] == json!(archive.workspace_id))
        .unwrap();
    assert_eq!(entry["scopes"], json!(["read"]));
    let denied = call(
        &f.app,
        Method::POST,
        super::CONSENT,
        super::approve_body(&f, &prepared["request_token"], &write_bindings),
        Some(&f.owner),
    )
    .await;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    let fresh = pair(&f, &f.owner, &client, &read_bindings).await;
    let replica = serve(f.app.clone()).await;
    let http = Client::new();
    for tokens in [&rotated, &fresh] {
        let access = as_token(tokens, "access_token");
        for scope in [archive, f.scope] {
            let result = call_read(
                &http,
                &replica,
                access,
                ("call_read_tool", "kanban.list_boards"),
                json!({"workspace_id":scope.workspace_id}),
            )
            .await;
            assert!(structured(&result)["items"].is_array());
        }
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn workspace_cursors_and_tool_discovery_follow_live_workspace_access() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/", config(&url)).await;
    let (member, _) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("workspace-cursor@example.test"),
            None,
        )
        .await,
    )
    .await;
    let mut tx = f.auth.begin().await.unwrap();
    let mut scopes = vec![(f.scope.workspace_id, "read")];
    for index in 0..50 {
        let scope = f
            .auth
            .authority()
            .create_workspace(
                &mut tx,
                f.actor,
                f.scope.organization_id,
                &format!("Cursor Workspace {index}"),
                if index == 0 {
                    DefaultAccess::Write
                } else {
                    DefaultAccess::Read
                },
            )
            .await
            .unwrap();
        scopes.push((scope.workspace_id, "read"));
    }
    tx.commit().await.unwrap();
    let many = pat_for(&f, &member, "mcp_only", &scopes).await;
    let mixed = pat_for(
        &f,
        &member,
        "mcp_only",
        &[(scopes[1].0, "write"), (scopes[2].0, "read")],
    )
    .await;
    let single_read = scoped_for_member(&f, &member, "read").await;
    let single_write = scoped_for_member(&f, &member, "write").await;
    let replica = serve(f.app.clone()).await;
    let http = Client::new();
    let list_tools = |token: &str| {
        post(&http, &replica, PRIMARY)
            .bearer_auth(token)
            .header("mcp-method", "tools/call")
            .header("mcp-name", "discover_tools")
            .json(&modern(
                "tools/call",
                json!({"name":"discover_tools","arguments":{}}),
                false,
            ))
    };
    let reads = rpc(list_tools(&single_read)).await;
    let reads = discovered_names(&reads);
    assert!(reads.contains(&"kanban.list_columns"));
    assert!(
        !reads.contains(&"kanban.create_card") && !reads.contains(&"automation.create_schedule")
    );
    let writes = rpc(list_tools(&single_write)).await;
    let writes = discovered_names(&writes);
    assert!(
        writes.contains(&"kanban.create_card")
            && writes.contains(&"automation.create_schedule")
            && !writes.contains(&"automation.agent_notify")
    );
    let mixed_names = rpc(list_tools(&mixed)).await;
    let mixed_names = discovered_names(&mixed_names);
    assert!(
        mixed_names.contains(&"automation.create_schedule")
            && mixed_names.contains(&"kanban.list_columns")
    );
    let mixed_workspaces = call_read(
        &http,
        &replica,
        &mixed,
        ("call_read_tool", "identity.list_workspaces"),
        json!({}),
    )
    .await;
    assert_eq!(
        structured(&mixed_workspaces)["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let resources = |params| {
        post(&http, &replica, PRIMARY)
            .bearer_auth(&many)
            .header("mcp-method", "resources/list")
            .json(&modern("resources/list", params, false))
    };
    let ws = call_read(
        &http,
        &replica,
        &many,
        ("call_read_tool", "identity.list_workspaces"),
        json!({"limit":1}),
    )
    .await;
    let ws_cursor = &structured(&ws)["next_cursor"];
    assert!(ws_cursor.is_string());
    let rs = rpc(resources(json!({}))).await;
    assert_eq!(rs["result"]["resources"].as_array().unwrap().len(), 50);
    let rs_cursor = &rs["result"]["nextCursor"];
    assert!(rs_cursor.is_string());
    let page = rpc(resources(json!({"cursor":rs_cursor}))).await;
    assert_eq!(page["result"]["resources"].as_array().unwrap().len(), 1);

    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_default_access(&mut tx, f.actor, f.scope, DefaultAccess::None)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let ws = call_read(
        &http,
        &replica,
        &many,
        ("call_read_tool", "identity.list_workspaces"),
        json!({"limit":1,"cursor":ws_cursor}),
    )
    .await;
    assert_eq!(ws["error"]["code"], -32602);
    let rs = rpc(resources(json!({"cursor":rs_cursor}))).await;
    assert_eq!(rs["error"]["code"], -32602);
    assert_eq!(
        discovered_names(&rpc(list_tools(&single_write)).await),
        ["identity.list_workspaces", "identity.whoami"]
    );
    let empty = call_read(
        &http,
        &replica,
        &single_write,
        ("call_read_tool", "identity.list_workspaces"),
        json!({}),
    )
    .await;
    assert_eq!(structured(&empty)["items"], json!([]));
    let hidden = call_read(
        &http,
        &replica,
        &single_write,
        ("call_read_tool", "kanban.list_boards"),
        json!({"workspace_id":f.scope.workspace_id}),
    )
    .await;
    assert!(hidden["error"].is_object());
    let mut tx = f.auth.begin().await.unwrap();
    let writable = owlspace_server::authority::WorkspaceScope {
        workspace_id: scopes[1].0,
        ..f.scope
    };
    f.auth
        .authority()
        .set_default_access(&mut tx, f.actor, writable, DefaultAccess::Read)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let narrowed = rpc(list_tools(&mixed)).await;
    let narrowed = discovered_names(&narrowed);
    assert!(
        narrowed.contains(&"kanban.list_columns")
            && !narrowed.contains(&"automation.create_schedule")
    );
}

async fn scoped_for_member(f: &Fixture, browser: &Browser, scope: &str) -> String {
    pat_for(f, browser, "mcp_only", &[(f.scope.workspace_id, scope)]).await
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn tools_and_automation_lists_bound_pages_and_bind_current_visibility() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = super::fixture_with_builder(url.clone(), pool, "/", config(&url), |builder| {
        builder.with_mcp_extension_provider(ExampleExtension(51))
    })
    .await;
    let workspace = f.scope.workspace_id;
    let org = f.scope.organization_id;
    sqlx::query("INSERT INTO instruction_items (organization_id, workspace_id, id, scope, title, body) SELECT organization_id, id, gen_random_uuid(), 'workspace', 'Hosting', 'hosting enabled' FROM workspaces WHERE id = $1")
        .bind(workspace)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO schedules (organization_id,workspace_id,id,name,state,kind,once_at,timezone,prompt,authorizer_account_id)
        SELECT $1,$2,gen_random_uuid(),'Schedule ' || i,'paused','once',now() + interval '1 day','UTC','Coordinate',$3 FROM generate_series(1,51) i")
        .bind(org).bind(workspace).bind(f.actor.account_id).execute(&f.pool).await.unwrap();
    sqlx::query("INSERT INTO event_triggers (organization_id,workspace_id,id,name,state,event_type,instructions,authorizer_account_id)
        SELECT $1,$2,gen_random_uuid(),'Trigger ' || i,'paused','card.created','Coordinate',$3 FROM generate_series(1,51) i")
        .bind(org).bind(workspace).bind(f.actor.account_id).execute(&f.pool).await.unwrap();
    let token = scoped_pat(&f, "mcp_only").await;
    let replica = serve(f.app.clone()).await;
    let http = Client::new();
    let list_tools = |cursor: Option<&Value>| {
        post(&http, &replica, PRIMARY).bearer_auth(&token)
            .header("mcp-method", "tools/call").header("mcp-name", "discover_tools")
            .json(&modern("tools/call", json!({"name":"discover_tools","arguments":{"group":"hosted","cursor":cursor,"detail":"full"}}), false))
    };
    let first = rpc(list_tools(None)).await;
    let first = structured(&first);
    assert_eq!(first["items"].as_array().unwrap().len(), 50);
    let cursor = &first["next_cursor"];
    assert!(cursor.is_string());
    let second = rpc(list_tools(Some(cursor))).await;
    let second = structured(&second);
    assert_eq!(second["items"].as_array().unwrap().len(), 1);
    assert!(second["next_cursor"].is_null());
    let names = first["items"]
        .as_array()
        .unwrap()
        .iter()
        .chain(second["items"].as_array().unwrap())
        .map(|tool| tool["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
    sqlx::query("DELETE FROM instruction_items WHERE workspace_id = $1 AND scope = 'workspace' AND title = 'Hosting'")
        .bind(workspace)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(rpc(list_tools(Some(cursor))).await["error"]["code"], -32602);

    for target in [
        ("call_read_tool", "automation.list_schedules"),
        ("call_read_tool", "automation.list_event_triggers"),
    ] {
        let invoke = |args| {
            post(&http, &replica, PRIMARY)
                .bearer_auth(&token)
                .header("mcp-method", "tools/call")
                .header("mcp-name", target.0)
                .header("mcp-param-workspace-id", workspace.to_string())
                .json(&modern("tools/call", call_params(target, args), false))
        };
        let first = rpc(invoke(json!({"workspace_id":workspace}))).await;
        let first = structured(&first);
        assert_eq!(first["cacheScope"], "private");
        assert_eq!(first["ttlMs"], 0);
        assert_eq!(first["items"].as_array().unwrap().len(), 50);
        let cursor = &first["next_cursor"];
        assert!(cursor.is_string());
        let args = json!({"workspace_id":workspace,"cursor":cursor});
        let second = rpc(invoke(args.clone())).await;
        let second = structured(&second);
        assert_eq!(second["items"].as_array().unwrap().len(), 1);
        assert!(second["next_cursor"].is_null());
        let ids = first["items"]
            .as_array()
            .unwrap()
            .iter()
            .chain(second["items"].as_array().unwrap())
            .map(|row| row["id"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
        let hidden: Uuid = ids[0].parse().unwrap();
        let update = if target.1 == "automation.list_schedules" {
            "UPDATE schedules SET state = 'deleted', deleted_at = now() WHERE (organization_id,workspace_id,id) = ($1,$2,$3)"
        } else {
            "UPDATE event_triggers SET state = 'deleted', deleted_at = now() WHERE (organization_id,workspace_id,id) = ($1,$2,$3)"
        };
        sqlx::query(update)
            .bind(org)
            .bind(workspace)
            .bind(hidden)
            .execute(&f.pool)
            .await
            .unwrap();
        assert_eq!(rpc(invoke(args)).await["error"]["code"], -32602);
    }
}

#[tokio::test]
async fn mcp_writes_preserve_structured_authorized_quota_and_suspension_errors() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = super::fixture_with_builder(url.clone(), pool, "/", config(&url), |builder| {
        builder.with_quota_policy(crate::automation::Limits)
    })
    .await;
    let workspace = f.scope.workspace_id;
    let (_, _, machine, target) = credentials(&f).await;
    sqlx::query("UPDATE agents SET delivery_purposes = ARRAY['automation'] WHERE id = $1")
        .bind(target)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id)
        SELECT organization_id,workspace_id,id,$1 FROM groups WHERE workspace_id = $2 AND name = 'default' ON CONFLICT DO NOTHING")
        .bind(machine).bind(workspace).execute(&f.pool).await.unwrap();
    let token = pat_for(&f, &f.owner, "mcp_only", &[(workspace, "write")]).await;
    let replica = serve(f.app.clone()).await;
    let http = Client::new();
    let args = json!({"workspace_id":workspace,"name":"Quota test","timing":{"kind":"interval","interval_seconds":120},
        "timezone":"UTC","prompt":"Triage Cards","target_agent_ids":[target]});
    let create = |key| {
        post(&http, &replica, LEGACY)
            .bearer_auth(&token)
            .header("idempotency-key", key)
            .json(&legacy(
                "tools/call",
                &call_params(
                    ("call_write_tool", "automation.create_schedule"),
                    args.clone(),
                ),
            ))
    };
    let first = rpc(create("create")).await;
    assert_eq!(first["result"]["isError"], false, "{first}");
    assert_eq!(structured(&first)["revision"], 1);
    let capped = rpc(create("would-exceed-quota")).await;
    assert_eq!(capped["result"]["isError"], true);
    assert_eq!(
        *structured(&capped),
        json!({"code":"quota_exceeded","scope":"workspace","metric":"max_active_schedules","limit":1,"current":1,"manage_url":"https://example.test/automation"})
    );
    sqlx::query("UPDATE organizations SET name = 'Suspended' WHERE id = $1")
        .bind(f.scope.organization_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let suspended = rpc(create("suspended")).await;
    assert_eq!(suspended["result"]["isError"], true);
    assert_eq!(
        *structured(&suspended),
        json!({"code":"organization_suspended"})
    );
}
