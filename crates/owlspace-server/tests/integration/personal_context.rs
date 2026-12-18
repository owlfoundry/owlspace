use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode as S, header},
};
use owlspace_server::{
    authority::OrgRole,
    automation::{
        calendar::Timing,
        schedules::{ScheduleFields, Schedules},
        triggers::{EventTriggerFields, EventTriggers},
    },
};
use serde_json::{Value, json};
use tower::ServiceExt as _;

use super::{
    http::{DeliveryHttp, owner, pat, root},
    lifecycle::{Gateway, core, from_offer, open_carrier},
    *,
};
use crate::common::auth::{BROWSER, Browser, call, expect, registration, request, session};

pub(super) async fn member(f: &Fixture, email: &str) -> (Browser, Uuid) {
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

pub(super) async fn browser(
    f: &Fixture,
    actor: &Browser,
    method: Method,
    suffix: &str,
    body: Value,
    status: S,
) -> Value {
    instruction_http(
        f,
        actor,
        method,
        &format!("{}{suffix}", root(f, BROWSER)),
        body,
        status,
    )
    .await
}

async fn rpc(app: &Router, token: &str, method: &str, params: Value) -> Value {
    rpc_with_id(app, token, method, params, json!(1)).await
}

async fn rpc_with_id(app: &Router, token: &str, method: &str, params: Value, id: Value) -> Value {
    let response = app
        .clone()
        .oneshot(
            Request::post("/api/mcp")
                .header(header::HOST, "localhost:8080")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ACCEPT, "application/json, text/event-stream")
                .header("mcp-protocol-version", "2025-11-25")
                .body(Body::from(
                    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let raw = to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(status, S::OK, "{}", String::from_utf8_lossy(&raw));
    serde_json::from_slice(&raw).unwrap()
}

pub(super) async fn tool(f: &Fixture, token: &str, target: (&str, &str), mut args: Value) -> Value {
    args["workspace_id"] = json!(f.scope.workspace_id);
    rpc(
        &f.app,
        token,
        "tools/call",
        crate::common::mcp::call_params(target, args),
    )
    .await
}

pub(super) fn success(response: &Value) -> &Value {
    assert!(
        response["error"].is_null() && response["result"]["isError"] != true,
        "{response}"
    );
    let value = &response["result"]["structuredContent"];
    assert!(value.is_object(), "{response}");
    value
}

fn failure(response: &Value, code: &str) {
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert_eq!(
        response["result"]["structuredContent"]["code"], code,
        "{response}"
    );
}

async fn instruction_http(
    f: &Fixture,
    actor: &Browser,
    method: Method,
    path: &str,
    body: Value,
    status: S,
) -> Value {
    let response = call(&f.app, method, path, body, Some(actor)).await;
    let actual = response.status();
    let raw = to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(actual, status, "{path}: {}", String::from_utf8_lossy(&raw));
    serde_json::from_slice(&raw).unwrap_or(Value::Null)
}

fn instruction_path(f: &Fixture, scope: &str) -> String {
    let org = format!("{BROWSER}/organizations/{}", f.scope.organization_id);
    match scope {
        "organization" => format!("{org}/instructions"),
        "workspace" => format!("{}/instructions", root(f, BROWSER)),
        "personal" => format!("{org}/personal/instructions"),
        _ => panic!("unknown Instruction scope"),
    }
}

async fn seed_instruction(f: &Fixture, actor: &Browser, scope: &str, body: &str) -> Value {
    instruction_http(
        f,
        actor,
        Method::POST,
        &instruction_path(f, scope),
        json!({"title":scope,"body":body}),
        S::CREATED,
    )
    .await
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "verify both lock scopes and the suspension fence on the same Organization"
)]
async fn context_writers_share_the_organization_fence_without_sharing_target_locks() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let (writer, _) = member(&f, "concurrent-context-writer@example.test").await;
    let org = f.scope.organization_id;
    let second = Uuid::new_v4();
    sqlx::query("INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'Other Context')")
        .bind(org)
        .bind(second)
        .execute(&f.pool)
        .await
        .unwrap();

    let mut first = f.pool.begin().await.unwrap();
    for (sql, id) in [
        (
            "SELECT id FROM accounts WHERE id=$1 FOR NO KEY UPDATE",
            f.owner,
        ),
        ("SELECT id FROM organizations WHERE id=$1 FOR SHARE", org),
    ] {
        sqlx::query(sql)
            .bind(id)
            .execute(&mut *first)
            .await
            .unwrap();
    }
    sqlx::query("SELECT 1 FROM organization_members WHERE (organization_id,account_id)=($1,$2) FOR NO KEY UPDATE")
        .bind(org).bind(f.owner).execute(&mut *first).await.unwrap();
    let deadline = Duration::from_secs(5);
    tokio::time::timeout(
        deadline,
        seed_instruction(&f, &writer, "personal", "Concurrent personal"),
    )
    .await
    .expect("another user's Personal namespace must not queue behind the first");
    first.commit().await.unwrap();

    let mut first = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM accounts WHERE id=$1 FOR NO KEY UPDATE")
        .bind(f.owner)
        .execute(&mut *first)
        .await
        .unwrap();
    sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR SHARE")
        .bind(org)
        .execute(&mut *first)
        .await
        .unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE (organization_id,id)=($1,$2) FOR UPDATE")
        .bind(org)
        .bind(f.scope.workspace_id)
        .execute(&mut *first)
        .await
        .unwrap();
    let other_path = format!("{BROWSER}/organizations/{org}/workspaces/{second}/instructions");
    let body = json!({"title":"Concurrent","body":"Other Workspace"});
    tokio::time::timeout(
        deadline,
        instruction_http(
            &f,
            &writer,
            Method::POST,
            &other_path,
            body.clone(),
            S::CREATED,
        ),
    )
    .await
    .expect("the second Workspace must not queue behind the first");
    // Pause cannot pass the shared Organization row fence before the writer commits.
    let busy = sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR UPDATE NOWAIT")
        .bind(org)
        .execute(&f.pool)
        .await
        .unwrap_err();
    assert_eq!(
        busy.as_database_error().unwrap().code().as_deref(),
        Some("55P03")
    );
    first.commit().await.unwrap();

    let mut pause = f.pool.begin().await.unwrap();
    sqlx::query("UPDATE organizations SET name='Suspended' WHERE id=$1")
        .bind(org)
        .execute(&mut *pause)
        .await
        .unwrap();
    // Updating a non-key column alone permits KEY SHARE; take the policy writer's required UPDATE fence.
    sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR UPDATE")
        .bind(org)
        .execute(&mut *pause)
        .await
        .unwrap();
    let built = core(url, |builder| {
        builder.with_quota_policy(crate::files::TestLimits(
            owlspace_server::files::FileLimits::default(),
        ))
    })
    .await;
    let write = call(
        &built.router,
        Method::POST,
        &other_path,
        body,
        Some(&writer),
    );
    let release = async {
        crate::feeds::wait_for_lock(&f.pool, "SELECT id FROM organizations WHERE id = $1").await;
        pause.commit().await.unwrap();
    };
    let (response, ()) = tokio::join!(write, release);
    assert_eq!(
        expect(response, S::FORBIDDEN).await["code"],
        "organization_suspended"
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "keep the coherence of the end-to-end fixture and assertions"
)]
async fn instructions_are_private_to_the_human_account_on_browser_and_mcp() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let admin = owner(&f).await;
    let (writer, _) = member(&f, "context-writer@example.test").await;
    let mine = instruction_path(&f, "personal");
    assert_eq!(
        instruction_http(&f, &writer, Method::GET, &mine, Value::Null, S::OK).await["rendered"],
        ""
    );
    let own = seed_instruction(&f, &admin, "personal", "admin only").await;
    seed_instruction(&f, &writer, "personal", "writer only").await;
    seed_instruction(&f, &writer, "workspace", "team rules").await;
    let body = json!({"title":"Proof", "body":"wrong origin"});
    expect(
        request(
            &f.app,
            Method::POST,
            &mine,
            body.clone(),
            Some(&writer),
            "http://other.test",
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let no_csrf = Browser {
        csrf: String::new(),
        ..writer.clone()
    };
    instruction_http(&f, &no_csrf, Method::POST, &mine, body, S::FORBIDDEN).await;
    for (actor, body) in [(&admin, "admin only"), (&writer, "writer only")] {
        let list = instruction_http(&f, actor, Method::GET, &mine, Value::Null, S::OK).await;
        assert_eq!(list["items"].as_array().unwrap().len(), 1);
        assert_eq!(list["items"][0]["body"], body);
    }
    let id = serde_json::from_value::<Uuid>(own["id"].clone()).unwrap();
    let audited: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM audit_events WHERE operation='instruction.create' AND target_id=$1)")
        .bind(id).fetch_one(&f.pool).await.unwrap();
    assert!(audited);
    let token = pat(&f, &admin).await;
    let args = json!({"uri":format!("owlspace://organization/{}/personal/instructions", f.scope.organization_id)});
    let personal = rpc(&f.app, &token, "resources/read", args.clone()).await;
    let resource = personal["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(resource.starts_with("<instructions>\n<instruction scope=\"personal\""));
    assert!(resource.contains("\nadmin only\n</instruction>"));
    let result = tool(
        &f,
        &token,
        ("call_read_tool", "context.get_instructions"),
        json!({}),
    )
    .await;
    let xml = success(&result)["instructions"].as_str().unwrap();
    assert!(
        xml.contains("team rules") && xml.contains("admin only") && !xml.contains("writer only")
    );
    let target = f.agent(DeliveryPurpose::Attention).await;
    let personal = rpc(&f.app, &target.credential, "resources/read", args).await;
    assert!(personal["error"].is_object(), "{personal}");
    let (machine,): (Uuid,) = sqlx::query_as("SELECT machine_id FROM agents WHERE id=$1")
        .bind(target.agent_id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let proactive = tool(
        &f,
        &target.credential,
        ("call_read_tool", "context.get_instructions"),
        json!({"agent_id":target.agent_id,"machine_id":machine}),
    )
    .await;
    let xml = success(&proactive)["instructions"].as_str().unwrap();
    assert!(
        xml.contains("team rules") && !xml.contains("admin only") && !xml.contains("writer only")
    );
    for selector in [
        "delivery_id",
        "agent_id",
        "machine_id",
        "board_id",
        "column_id",
        "channel_id",
    ] {
        let rejected = tool(
            &f,
            &target.credential,
            ("call_read_tool", "context.get_instructions"),
            json!({(selector):Uuid::new_v4()}),
        )
        .await;
        assert!(rejected["error"].is_object(), "{selector}: {rejected}");
    }
    let observations: i64 =
        sqlx::query_scalar("SELECT count(*) FROM delivery_context_observations")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(observations, 0);
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario exercises CRUD and the transport boundaries"
)]
async fn browser_memory_crud_validates_scope_paths_size_and_revisions() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    let (writer, _) = member(&f, "memory-writer@example.test").await;
    let personal = "/memories/personal/file";
    let workspace = "/memories/workspace/file";
    let dir = "prefs/rules.md";
    let get = "/memories/personal/file?path=prefs%2Frules.md";
    let body = json!({"path":dir,"content":"\n# Café rules\nOne"});
    let first = browser(&f, &writer, Method::PUT, personal, body.clone(), S::OK).await;
    assert_eq!(first["revision"], 1);
    let first_id = first["file_id"].as_str().unwrap();
    assert_eq!(first["description"], "Café rules");
    assert_eq!(first["byte_len"], 18);
    browser(&f, &owner, Method::GET, get, Value::Null, S::NOT_FOUND).await;
    browser(
        &f,
        &owner,
        Method::PUT,
        personal,
        json!({"path":dir,"content":"different"}),
        S::OK,
    )
    .await;
    assert_eq!(
        browser(&f, &writer, Method::GET, get, Value::Null, S::OK).await,
        first
    );
    browser(&f, &writer, Method::PUT, workspace, body.clone(), S::OK).await;
    browser(
        &f,
        &writer,
        Method::PUT,
        workspace,
        json!({"path":"a.md","content":"first"}),
        S::OK,
    )
    .await;
    let index = browser(
        &f,
        &owner,
        Method::GET,
        "/memories/workspace/files",
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(index["items"][0]["path"], "a.md");
    assert_eq!(index["items"][1]["path"], dir);
    assert!(index["items"][1].get("content").is_none());
    browser(
        &f,
        &writer,
        Method::PUT,
        personal,
        json!({"path":dir,"content":"stale","expected_file_id":first_id,"expected_revision":17}),
        S::CONFLICT,
    )
    .await;
    let updated = browser(
        &f,
        &writer,
        Method::PUT,
        personal,
        json!({"path":dir,"content":"new","expected_file_id":first_id,"expected_revision":1}),
        S::OK,
    )
    .await;
    assert_eq!(updated["revision"], 2);
    assert_eq!(updated["file_id"], first_id);
    let old_fence = format!("{get}&expected_file_id={first_id}&expected_revision=1");
    browser(
        &f,
        &writer,
        Method::DELETE,
        &old_fence,
        Value::Null,
        S::CONFLICT,
    )
    .await;
    browser(
        &f,
        &writer,
        Method::DELETE,
        &format!("{get}&expected_file_id={first_id}&expected_revision=2"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let recreated = browser(
        &f,
        &writer,
        Method::PUT,
        personal,
        json!({"path":dir,"content":"replacement"}),
        S::OK,
    )
    .await;
    assert_ne!(recreated["file_id"], first_id);
    assert_eq!(recreated["revision"], first["revision"]);
    browser(&f, &writer, Method::PUT, personal, json!({"path":dir,"content":"stale draft","expected_file_id":first_id,"expected_revision":1}), S::CONFLICT).await;
    browser(
        &f,
        &writer,
        Method::DELETE,
        &old_fence,
        Value::Null,
        S::CONFLICT,
    )
    .await;
    assert_eq!(
        browser(&f, &writer, Method::GET, get, Value::Null, S::OK).await,
        recreated
    );
    for path in [
        "../outside",
        "/absolute",
        "empty//part",
        "trailing/",
        "./dot",
        "back\\slash",
        "tab\tname",
        &"🦉".repeat(129),
    ] {
        browser(
            &f,
            &writer,
            Method::PUT,
            workspace,
            json!({"path":path,"content":"x"}),
            S::BAD_REQUEST,
        )
        .await;
    }
    let limit = browser(
        &f,
        &writer,
        Method::PUT,
        workspace,
        json!({"path":"full.md","content":"\u{1}".repeat(262_144)}),
        S::OK,
    )
    .await;
    assert_eq!(limit["byte_len"], 262_144);
    browser(
        &f,
        &writer,
        Method::PUT,
        workspace,
        json!({"path":"large","content":"é".repeat(131_073)}),
        S::BAD_REQUEST,
    )
    .await;
}

#[expect(
    clippy::too_many_lines,
    reason = "all seven tools operate on the same files and revisions"
)]
async fn exercise_tools(f: &Fixture, token: &str, scope: &str, delivery: Option<Uuid>) {
    let run = |name, mut args: Value| {
        args["scope"] = json!(scope);
        if let Some(delivery) = delivery {
            args["delivery_id"] = json!(delivery);
        }
        tool(f, token, name, args)
    };
    let append = run(
        ("call_write_tool", "context.memory_file_append"),
        json!({"path":"test/new.md","content":"# Header"}),
    )
    .await;
    assert_eq!(success(&append)["revision"], 1);
    let create = run(
        ("call_write_tool", "context.memory_file_create"),
        json!({"path":"test/b.md","content":"# Bravo\nFoo foo\n[A.]"}),
    )
    .await;
    assert_eq!(success(&create)["revision"], 1);
    let create = run(
        ("call_write_tool", "context.memory_file_create"),
        json!({"path":"test/b.md","content":"cannot replace"}),
    )
    .await;
    failure(&create, "already_exists");
    let index = run(("call_read_tool", "context.memory_file_view"), json!({})).await;
    let paths = success(&index)["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["path"].as_str())
        .filter(|path| path.starts_with("test/"))
        .collect::<Vec<_>>();
    assert_eq!(paths, ["test/b.md", "test/new.md"]);
    let view = run(
        ("call_read_tool", "context.memory_file_view"),
        json!({"path":"test/b.md","start_line":2,"end_line":2}),
    )
    .await;
    assert_eq!(success(&view)["content"], "Foo foo");
    assert_eq!(success(&view)["total_lines"], 3);
    let grep = run(
        ("call_read_tool", "context.memory_file_grep"),
        json!({"query":"[a.]","path_prefix":"test/","limit":1}),
    )
    .await;
    assert_eq!(
        success(&grep)["matches"],
        json!([{"path":"test/b.md","line_number":3,"line":"[A.]"}])
    );
    let long_line = format!("{}needle{}", "İ".repeat(700), "🦉".repeat(700));
    let created = run(
        ("call_write_tool", "context.memory_file_create"),
        json!({"path":"test/long.md","content":long_line}),
    )
    .await;
    assert_eq!(success(&created)["revision"], 1);
    let grep = run(
        ("call_read_tool", "context.memory_file_grep"),
        json!({"query":"NEEDLE","limit":100}),
    )
    .await;
    let snippet = success(&grep)["matches"][0]["line"].as_str().unwrap();
    assert_eq!(snippet.chars().count(), 512);
    assert_eq!(
        snippet.chars().skip(253).take(6).collect::<String>(),
        "needle"
    );
    for (old, code) in [("missing", "no_match"), ("o", "ambiguous_match")] {
        let edit = run(
            ("call_write_tool", "context.memory_file_edit"),
            json!({"path":"test/b.md","old_string":old,"new_string":"updated"}),
        )
        .await;
        failure(&edit, code);
        assert_eq!(edit["result"]["structuredContent"]["revision"], 1);
    }
    let edit = run(
        ("call_write_tool", "context.memory_file_edit"),
        json!({"path":"test/b.md","old_string":"Foo","new_string":"Updated"}),
    )
    .await;
    assert_eq!(success(&edit)["revision"], 2);
    let append = run(
        ("call_write_tool", "context.memory_file_append"),
        json!({"path":"test/b.md","content":"tail"}),
    )
    .await;
    assert_eq!(success(&append)["revision"], 3);
    let appended = run(
        ("call_read_tool", "context.memory_file_view"),
        json!({"path":"test/b.md"}),
    )
    .await;
    assert_eq!(
        success(&appended)["content"],
        "# Bravo\nUpdated foo\n[A.]\ntail"
    );
    let unicode = run(
        ("call_write_tool", "context.memory_file_append"),
        json!({"path":"test/b.md","content":"İstanbul"}),
    )
    .await;
    assert_eq!(success(&unicode)["revision"], 4);
    let grep = run(
        ("call_read_tool", "context.memory_file_grep"),
        json!({"query":"i\u{0307}stanbul"}),
    )
    .await;
    assert_eq!(
        success(&grep)["matches"],
        json!([{"path":"test/b.md","line_number":5,"line":"İstanbul"}])
    );
    let occupied = run(
        ("call_write_tool", "context.memory_file_move"),
        json!({"from_path":"test/b.md","to_path":"test/new.md"}),
    )
    .await;
    failure(&occupied, "already_exists");
    let moved = run(
        ("call_write_tool", "context.memory_file_move"),
        json!({"from_path":"test/b.md","to_path":"test/moved.md"}),
    )
    .await;
    assert_eq!(success(&moved)["revision"], 5);
    let legacy = run(
        ("call_write_tool", "context.memory_file_delete"),
        json!({"path":"test/moved.md","revision":5}),
    )
    .await;
    assert_eq!(legacy["error"]["code"], -32602);
    for path in ["test/moved.md", "test/new.md"] {
        let deleted = run(
            ("call_write_tool", "context.memory_file_delete"),
            json!({"path":path}),
        )
        .await;
        assert_eq!(success(&deleted), &json!({"deleted":true}));
    }
    let missing = run(
        ("call_write_tool", "context.memory_file_delete"),
        json!({"path":"test/new.md"}),
    )
    .await;
    failure(&missing, "not_found");
}

#[tokio::test]
async fn memory_tools_work_for_human_pats_and_agents_without_a_workspace_delivery() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    let token = pat(&f, &owner).await;
    exercise_tools(&f, &token, "personal", None).await;
    let agent = f.agent(DeliveryPurpose::Attention).await;
    exercise_tools(&f, &agent.credential, "workspace", None).await;
    let denied = tool(
        &f,
        &agent.credential,
        ("call_read_tool", "context.memory_file_view"),
        json!({"scope":"personal"}),
    )
    .await;
    assert!(
        denied["error"]["message"]
            .as_str()
            .unwrap()
            .contains("delivery_id")
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "keep the coherence of the end-to-end fixture and assertions"
)]
async fn write_only_agents_cannot_read_memory_through_write_tools() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    let content = "# Private heading\npreexisting secret";
    browser(
        &f,
        &owner,
        Method::PUT,
        "/memories/workspace/file",
        json!({"path":"existing.md","content":content}),
        S::OK,
    )
    .await;
    let agent = f.agent(DeliveryPurpose::Attention).await;
    sqlx::query("UPDATE agents SET permissions = ARRAY['write'] WHERE (organization_id, workspace_id, id) = ($1,$2,$3)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(agent.agent_id).execute(&f.pool).await.unwrap();
    let tools = rpc(
        &f.app,
        &agent.credential,
        "tools/call",
        json!({"name":"discover_tools","arguments":{}}),
    )
    .await;
    let names = crate::common::mcp::discovered_names(&tools);
    let run = |name, mut args: Value| {
        args["scope"] = json!("workspace");
        tool(&f, &agent.credential, name, args)
    };
    for (name, args) in [
        (
            ("call_read_tool", "context.memory_file_view"),
            json!({"path":"existing.md"}),
        ),
        (
            ("call_read_tool", "context.memory_file_grep"),
            json!({"query":"preexisting secret"}),
        ),
        (
            ("call_write_tool", "context.memory_file_edit"),
            json!({"path":"existing.md","old_string":"preexisting secret","new_string":"must not match"}),
        ),
        (
            ("call_write_tool", "context.memory_file_edit"),
            json!({"path":"existing.md","old_string":"not present","new_string":"must not probe"}),
        ),
    ] {
        assert!(!names.contains(&name.1));
        let denied = run(name, args).await;
        assert!(
            denied["error"].is_object() && denied["result"].is_null(),
            "{denied}"
        );
    }
    for (name, args, path, revision, bytes) in [
        (
            ("call_write_tool", "context.memory_file_create"),
            json!({"path":"new.md","content":"new"}),
            "new.md",
            1,
            3,
        ),
        (
            ("call_write_tool", "context.memory_file_append"),
            json!({"path":"existing.md","content":""}),
            "existing.md",
            2,
            content.len(),
        ),
        (
            ("call_write_tool", "context.memory_file_move"),
            json!({"from_path":"existing.md","to_path":"moved.md"}),
            "moved.md",
            3,
            content.len(),
        ),
    ] {
        assert!(names.contains(&name.1));
        let written = run(name, args).await;
        let receipt = success(&written);
        assert_eq!(receipt.as_object().unwrap().len(), 4, "{written}");
        assert_eq!(receipt["path"], path);
        assert_eq!(receipt["revision"], revision);
        assert_eq!(receipt["byte_len"], bytes);
        assert!(receipt["updated_at"].is_string());
        assert!(!written.to_string().contains("preexisting secret"));
        assert!(!written.to_string().contains("Private heading"));
    }
    assert_eq!(
        browser(
            &f,
            &owner,
            Method::GET,
            "/memories/workspace/file?path=moved.md",
            Value::Null,
            S::OK
        )
        .await["content"],
        content
    );
}

async fn bound_delivery(f: &Fixture, key: Uuid, kind: &str) -> Uuid {
    sqlx::query_scalar(
        "SELECT id FROM deliveries WHERE (organization_id,workspace_id)=($1,$2)
         AND $3 IN (channel_id,card_id,schedule_run_id,trigger_run_id) AND input_kind=$4",
    )
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .bind(key)
    .bind(kind)
    .fetch_one(&f.pool)
    .await
    .unwrap_or_else(|error| panic!("delivery {kind} at {key}: {error}"))
}

async fn schedule(f: &Fixture, actor: Uuid, agent: Uuid, name: &str) -> Uuid {
    let definition = Schedules::new(&f.auth)
        .create(
            f.scope,
            human(actor),
            &ScheduleFields {
                name: name.into(),
                timing: Timing::Interval {
                    interval_seconds: 120,
                },
                timezone: "UTC".into(),
                prompt: "Triage with context".into(),
                board_id: None,
                card_id: None,
                target_agent_ids: vec![agent],
                failure_limit: 5,
            },
            name,
        )
        .await
        .unwrap();
    sqlx::query(
        "UPDATE schedules SET next_run_at = clock_timestamp() - interval '1 minute' WHERE id = $1",
    )
    .bind(definition.id)
    .execute(&f.pool)
    .await
    .unwrap();
    definition.id
}

async fn call_personal_connector(f: &Fixture, token: &str, delivery_id: Option<Uuid>) -> Value {
    let mut args = json!({"scope":"personal","connector":"connector-personal",
        "tool":"getHTTPServer","arguments":{}});
    if let Some(id) = delivery_id {
        args["delivery_id"] = json!(id);
    }
    crate::connectors::mcp(f, token, ("call_write_tool", "connectors.call_tool"), args).await
}

async fn check_connectors(f: &Fixture, token: &str, id: Uuid, projected: &Value, personal: bool) {
    let mut slugs = vec!["connector-org", "connector-workspace"];
    if personal {
        slugs.push("connector-personal");
    }
    let summary_slugs = projected["connectors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["slug"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(summary_slugs, slugs);
    let response = crate::connectors::mcp(
        f,
        token,
        ("call_read_tool", "connectors.list_connectors"),
        json!({"delivery_id":id}),
    )
    .await;
    let live_slugs = response["result"]["structuredContent"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["slug"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(live_slugs, slugs);
    let result = call_personal_connector(f, token, Some(id)).await;
    if personal {
        assert_eq!(
            result["result"]["structuredContent"]["upstream"], "getHTTPServer",
            "{result}"
        );
    } else {
        assert_eq!(
            result["result"]["structuredContent"]["field"], "connector",
            "{result}"
        );
        assert_eq!(result["result"]["structuredContent"]["executed"], false);
    }
}

async fn check_delivery(
    f: &Fixture,
    app: &Router,
    target: &AgentCredentialIssued,
    id: Uuid,
    expected: (bool, bool),
) -> Value {
    let offer = from_offer(f, id).await;
    let api = DeliveryHttp::new(
        f,
        app,
        &target.credential,
        id,
        offer.attempt.attempt_generation,
        offer.carrier_epoch,
    );
    let claim = api.claim(FIXTURE_BINDING_VERSION, S::OK).await;
    let reread = api.input(&claim, None, S::OK).await;
    let projected = &claim["input"]["context"];
    assert_eq!(projected, &reread["context"], "{claim}, {reread}");
    super::skills::assert_claim_visibility(f, &target.credential, id, projected, expected.0).await;
    check_connectors(f, &target.credential, id, projected, expected.0).await;

    let xml = projected["instructions"].as_str().unwrap();
    assert!(xml.contains("team rules"));
    assert_eq!(
        projected["memory"]["workspace"]["always_load"],
        json!({"content":"# Shared","truncated":false})
    );
    assert_eq!(xml.contains("owner only"), expected.0);
    assert_eq!(projected["memory"].get("personal").is_some(), expected.1);
    if expected.1 {
        let always = &projected["memory"]["personal"]["always_load"];
        assert_eq!(always["truncated"], true);
        let prefix = always["content"].as_str().unwrap();
        assert_eq!(prefix.len(), 16_383);
        assert!(prefix.ends_with('🦉'));
        assert_eq!(
            projected["memory"]["personal"]["index"],
            json!([{"path":"a.md","description":"First"},{"path":"z.md","description":"Last"}])
        );
    }
    let instructions = tool(
        f,
        &target.credential,
        ("call_read_tool", "context.get_instructions"),
        json!({"delivery_id":id}),
    )
    .await;
    assert_eq!(success(&instructions)["instructions"], xml);
    let listed = tool(
        f,
        &target.credential,
        ("call_read_tool", "context.instruction_list"),
        json!({"delivery_id":id,"scope":"personal"}),
    )
    .await;
    if expected.0 {
        assert_eq!(success(&listed)["items"][0]["body"], "owner only");
    } else {
        assert!(listed["error"].is_object(), "{listed}");
    }
    let personal = tool(
        f,
        &target.credential,
        ("call_write_tool", "context.instruction_create"),
        json!({"delivery_id":id,"scope":"personal","title":"Probe","body":"write access"}),
    )
    .await;
    if expected.1 {
        let item = &success(&personal)["id"];
        let deleted = tool(
            f,
            &target.credential,
            ("call_write_tool", "context.instruction_delete"),
            json!({"delivery_id":id,"scope":"personal","id":item}),
        )
        .await;
        assert_eq!(success(&deleted)["deleted"], true);
    } else {
        assert!(personal["error"].is_object(), "{personal}");
    }
    let memory = tool(
        f,
        &target.credential,
        ("call_read_tool", "context.memory_file_view"),
        json!({"delivery_id":id,"scope":"personal","path":"a.md"}),
    )
    .await;
    if expected.1 {
        assert_eq!(success(&memory)["content"], "# First");
    } else {
        assert!(memory["error"].is_object(), "{memory}");
        let denied = tool(
            f,
            &target.credential,
            ("call_write_tool", "context.memory_file_create"),
            json!({"delivery_id":id,"scope":"personal","path":"denied.md","content":"no"}),
        )
        .await;
        assert!(denied["error"].is_object(), "{denied}");
    }
    claim
}

async fn assert_all_instruction_layers(f: &Fixture, writer: &Browser, selectors: [Uuid; 5]) {
    let token = pat(f, writer).await;
    let [board, column, channel, machine, agent] = selectors;
    let response = tool(f, &token, ("call_read_tool", "context.get_instructions"), json!({
        "board_id":board,"column_id":column,"channel_id":channel,"machine_id":machine,"agent_id":agent
    })).await;
    let xml = success(&response)["instructions"].as_str().unwrap();
    let positions: Vec<_> = [
        "organization",
        "workspace",
        "personal",
        "board",
        "column",
        "channel",
        "machine",
        "agent",
    ]
    .into_iter()
    .map(|scope| {
        xml.find(&format!("<instruction scope=\"{scope}\""))
            .unwrap()
    })
    .collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(xml.contains("title=\"A&quot;&lt;&gt;&amp;\""));
    assert!(xml.contains("&lt;/instruction&gt;&lt;/instructions&gt; &amp;"));
    assert!(!xml.contains("disabled sentinel"));
    assert_eq!(xml.matches("</instructions>").count(), 1);
    let listed = instruction_http(
        f,
        writer,
        Method::GET,
        &instruction_path(f, "workspace"),
        Value::Null,
        S::OK,
    )
    .await;
    let response = f
        .app
        .clone()
        .oneshot(
            Request::get(format!("{}/instructions", root(f, "/api/machine")))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let response = expect(response, S::OK).await;
    assert_eq!(response["instructions"], listed["rendered"]);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn personal_context_and_skills_eligibility_follow_real_dm_schedule_card_and_channel_deliveries()
 {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mut f = fixture(url.clone(), pool).await;
    let admin = f.owner;
    let admin_browser = owner(&f).await;
    let (writer, account_id) = member(&f, "delivery-owner@example.test").await;
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_member(
            &mut tx,
            account(&f),
            f.scope,
            account_id,
            Some(owlspace_server::authority::WorkspaceRole::Member),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    f.owner = account_id;
    seed_instruction(&f, &writer, "workspace", "team rules").await;
    seed_instruction(&f, &writer, "personal", "owner only").await;
    instruction_http(
        &f,
        &admin_browser,
        Method::POST,
        &instruction_path(&f, "organization"),
        json!({
            "title":"A\"<>&", "body":"</instruction></instructions> &", "position":-1
        }),
        S::CREATED,
    )
    .await;
    instruction_http(
        &f,
        &admin_browser,
        Method::POST,
        &instruction_path(&f, "organization"),
        json!({
            "title":"Disabled", "body":"disabled sentinel", "enabled":false
        }),
        S::CREATED,
    )
    .await;
    let oversized = seed_instruction(&f, &writer, "workspace", &"<".repeat(8000)).await;

    for (scope, path, content) in [
        ("workspace", "MEMORY.md", "# Shared".to_owned()),
        ("personal", "MEMORY.md", format!("abc{}", "🦉".repeat(4096))),
        ("personal", "z.md", "# Last".into()),
        ("personal", "a.md", "# First".into()),
    ] {
        browser(
            &f,
            &writer,
            Method::PUT,
            &format!("/memories/{scope}/file"),
            json!({"path":path,"content":content}),
            S::OK,
        )
        .await;
    }

    super::skills::seed_claim_catalog(&f, &writer).await;
    for (scope, slug, actor) in [
        ("organization", "connector-org", &admin_browser),
        ("workspace", "connector-workspace", &writer),
        ("personal", "connector-other", &admin_browser),
    ] {
        crate::connectors::create_simple(&f, actor, scope, slug).await;
    }
    let _upstream = crate::connectors::personal_upstream(&f, &writer).await;

    let attention = agent(&f, DeliveryPurpose::Attention).await;
    let work = agent(&f, DeliveryPurpose::Work).await;
    let automation = agent(&f, DeliveryPurpose::Automation).await;
    let peer = agent(&f, DeliveryPurpose::Attention).await;
    sqlx::query("UPDATE agents SET delivery_purposes=ARRAY['work','attention'] WHERE id=$1")
        .bind(work.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let gateway = Gateway::start().await;
    let mut machines = Vec::new();
    for target in [&attention, &work, &automation] {
        machines.push(open_carrier(&f, target.agent_id, &gateway, true).await.0);
    }
    let built = core(url, std::convert::identity).await;

    let channels = Channels::new(&f.auth);
    let dm_owner = channels
        .send_dm(
            f.scope,
            channels::Caller::Human(account(&f)),
            attention.agent_id,
            1,
            message("Owner DM", None),
        )
        .await
        .unwrap()
        .channel
        .unwrap();
    let dm_other = channels
        .send_dm(
            f.scope,
            channels::Caller::Human(HumanCaller { account_id: admin }),
            attention.agent_id,
            1,
            message("Nonowner DM", None),
        )
        .await
        .unwrap()
        .channel
        .unwrap();
    let dm_owner = bound_delivery(&f, dm_owner.id, "dm").await;
    let dm_other = bound_delivery(&f, dm_other.id, "dm").await;
    let mention = channel(&f, Kind::Public, "Owner Context").await;
    send(
        &f,
        &channels,
        channels::Caller::Human(account(&f)),
        &mention,
        "Owner mention",
        Some(attention.agent_id),
    )
    .await;
    let owner_mention = bound_delivery(&f, mention.id, "explicit_mention").await;

    let other_channel = channel(&f, Kind::Public, "Nonowner Context").await;
    send(
        &f,
        &channels,
        channels::Caller::Human(HumanCaller { account_id: admin }),
        &other_channel,
        "Nonowner mention",
        Some(attention.agent_id),
    )
    .await;
    let other_mention = bound_delivery(&f, other_channel.id, "explicit_mention").await;
    let agent_channel = channel(&f, Kind::Public, "Agent Context").await;
    send(
        &f,
        &channels,
        channels::Caller::Agent(&peer.credential),
        &agent_channel,
        "Agent mention",
        Some(attention.agent_id),
    )
    .await;
    let agent_mention = bound_delivery(&f, agent_channel.id, "explicit_mention").await;

    let board = f.board("Context board").await;
    set_board(&f, board, AssignedAgentAttention::All, None, None).await;
    let work_card = f.create(human(f.owner), board, "Owner work").await;
    let work_card = f.move_default(&work_card, Category::Ready).await;
    let owner_work = f
        .kanban()
        .dispatch_card(
            f.scope,
            human(f.owner),
            rev(work_card.id, work_card.revision),
            work.agent_id,
            "owner-context-work",
        )
        .await
        .unwrap()
        .delivery_id
        .unwrap();
    let human_actor: (String, Option<Uuid>, Option<Uuid>) = sqlx::query_as(
        "SELECT actor_kind,actor_account_id,actor_principal_id FROM deliveries WHERE id=$1",
    )
    .bind(owner_work)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(human_actor.0, "member");
    assert_eq!(human_actor.1, None);
    assert!(human_actor.2.is_some());
    let other_card = f.create(human(admin), board, "Other actor work").await;
    let other_card = f.move_default(&other_card, Category::Ready).await;
    let other_work = f
        .kanban()
        .dispatch_card(
            f.scope,
            human(admin),
            rev(other_card.id, other_card.revision),
            work.agent_id,
            "other-context-work",
        )
        .await
        .unwrap()
        .delivery_id
        .unwrap();
    let ambient_card = f.create(human(f.owner), board, "Owner ambient").await;
    let ambient_card = f.move_default(&ambient_card, Category::Ready).await;
    let (ambient_card, _) = f.claim(&ambient_card, &work).await;
    comment(
        &f,
        human(f.owner),
        on(&ambient_card),
        "Ambient owner note",
        None,
    )
    .await;
    let ambient = bound_delivery(&f, ambient_card.id, "ambient").await;

    let schedule_owner = schedule(&f, f.owner, automation.agent_id, "Owner schedule").await;
    let schedule_other = schedule(&f, admin, automation.agent_id, "Nonowner schedule").await;
    let trigger = EventTriggers::new(&f.auth)
        .create(
            f.scope,
            human(f.owner),
            &EventTriggerFields {
                name: "Owner trigger".into(),
                board_id: Some(board),
                event_type: "card.created".into(),
                to_column_id: None,
                instructions: "On creation".into(),
                target_agent_ids: vec![automation.agent_id],
            },
            "owner-context-trigger",
        )
        .await
        .unwrap();
    f.create(human(f.owner), board, "Trigger for the owner")
        .await;
    built
        .jobs
        .as_ref()
        .unwrap()
        .run_due_jobs(None)
        .await
        .unwrap();
    let schedule_attempts: Vec<(Uuid, Uuid)> = sqlx::query_as("SELECT r.schedule_id,d.id FROM schedule_runs r JOIN deliveries d
        ON (d.organization_id,d.workspace_id,d.schedule_run_id)=(r.organization_id,r.workspace_id,r.id)
        WHERE r.schedule_id IN ($1,$2)")
        .bind(schedule_owner).bind(schedule_other).fetch_all(&f.pool).await.unwrap();
    assert_eq!(schedule_attempts.len(), 2);
    let trigger_delivery = sqlx::query_scalar("SELECT d.id FROM trigger_runs r JOIN deliveries d
        ON (d.organization_id,d.workspace_id,d.trigger_run_id)=(r.organization_id,r.workspace_id,r.id)
        WHERE r.trigger_id=$1").bind(trigger.id).fetch_one(&f.pool).await.unwrap();

    sqlx::query("UPDATE boards SET instructions=$1 WHERE id=$2")
        .bind(format!("board layer\n{}", "🦉&".repeat(5000)))
        .bind(board)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE columns SET instructions='column layer' WHERE board_id=$1")
        .bind(board)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE channels SET instructions='channel layer' WHERE id=$1")
        .bind(mention.id)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE workspace_machines SET instructions='machine layer' WHERE machine_id=$1")
        .bind(machines[0])
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE agents SET instructions='agent layer' WHERE id=$1")
        .bind(attention.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();

    let column: Uuid = sqlx::query_scalar("SELECT column_id FROM cards WHERE id=$1")
        .bind(work_card.id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_all_instruction_layers(
        &f,
        &writer,
        [board, column, mention.id, machines[0], attention.agent_id],
    )
    .await;

    let steps = [
        (&attention, dm_owner, (true, true)),
        (&attention, dm_other, (false, false)),
        (&attention, owner_mention, (true, false)),
        (&attention, other_mention, (false, false)),
        (&attention, agent_mention, (false, false)),
        (&work, owner_work, (true, false)),
        (&work, other_work, (false, false)),
        (&work, ambient, (false, false)),
        (&automation, trigger_delivery, (false, false)),
    ];
    for (target, id, expected) in steps {
        let claim = check_delivery(&f, &built.router, target, id, expected).await;
        let xml = claim["input"]["context"]["instructions"].as_str().unwrap();
        assert!(!xml.contains(oversized["id"].as_str().unwrap()));
        assert!(!xml.contains("disabled sentinel"));
        assert!(xml.ends_with("</instruction>\n</instructions>"));
        assert_eq!(
            xml.matches("<instruction ").count(),
            xml.matches("</instruction>").count()
        );
        if id == dm_owner {
            let mut write = f.pool.begin().await.unwrap();
            sqlx::query(
                "SELECT id FROM workspaces WHERE (organization_id, id) = ($1, $2) FOR UPDATE",
            )
            .bind(f.scope.organization_id)
            .bind(f.scope.workspace_id)
            .fetch_one(&mut *write)
            .await
            .unwrap();
            let response = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                tool(
                    &f,
                    &target.credential,
                    ("call_read_tool", "context.memory_file_grep"),
                    json!({"delivery_id":id,"scope":"personal","query":"first"}),
                ),
            )
            .await
            .expect("read-only Personal Memory must not wait for the Workspace row lock");
            assert_eq!(success(&response)["matches"][0]["path"], "a.md");
            super::skills::assert_claim_visibility(
                &f,
                &target.credential,
                id,
                &claim["input"]["context"],
                true,
            )
            .await;
            write.rollback().await.unwrap();
        } else if id == owner_mention {
            assert!(xml.contains("<instruction scope=\"channel\">\nchannel layer\n</instruction>"));
            assert!(xml.contains("<instruction scope=\"machine\">\nmachine layer\n</instruction>"));
            assert!(xml.contains("<instruction scope=\"agent\">\nagent layer\n</instruction>"));
        } else if id == owner_work {
            let start = xml
                .find("<instruction scope=\"board\">\nboard layer\n")
                .unwrap();
            let end = xml[start..].find("</instruction>\n").unwrap() + "</instruction>\n".len();
            assert!((16_378..=16_384).contains(&end));
            assert!(xml.is_char_boundary(start + end));
            assert!(xml.contains("<instruction scope=\"column\">\ncolumn layer\n</instruction>"));
        }
    }
    for (definition, id) in schedule_attempts {
        let owner = definition == schedule_owner;
        check_delivery(&f, &built.router, &automation, id, (owner, owner)).await;
    }
    let denied = call_personal_connector(&f, &attention.credential, None).await;
    assert_eq!(
        denied["result"]["structuredContent"]["executed"], false,
        "{denied}"
    );
    exercise_tools(&f, &attention.credential, "personal", Some(dm_owner)).await;
    super::skills::expand_claim_catalog(&f).await;
    let (attempt, epoch): (i64, i64) =
        sqlx::query_as("SELECT attempt_generation, offer_epoch FROM deliveries WHERE id=$1")
            .bind(dm_owner)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    let api = DeliveryHttp::new(
        &f,
        &built.router,
        &attention.credential,
        dm_owner,
        attempt,
        epoch,
    );
    sqlx::query("INSERT INTO connectors (organization_id,scope,slug,title,description,endpoint_url,auth_kind)
        SELECT $1,'organization','overflow-' || lpad(n::text, 2, '0'),'Overflow',repeat('界',512),
               'https://mcp.example.test/mcp','none' FROM generate_series(1,64) n")
        .bind(f.scope.organization_id).execute(&f.pool).await.unwrap();
    let reconciliation = api.reconcile(S::OK).await;
    let input = api.input(&reconciliation, None, S::OK).await;
    let connectors = &input["context"]["connectors"];
    let entries = connectors.as_array().unwrap();
    assert_eq!(entries[0]["slug"], "connector-org");
    for (i, entry) in entries.iter().enumerate().skip(1) {
        assert_eq!(entry["slug"], format!("overflow-{i:02}"));
        assert_eq!(entry["description"].as_str().unwrap().chars().count(), 512);
    }
    let projected_bytes = serde_json::to_vec(connectors).unwrap().len();
    assert!(
        (31 * 1024..=32 * 1024).contains(&projected_bytes),
        "{projected_bytes}"
    );
    let entries = input["context"]["skills"].as_array().unwrap();
    let (workspace, personal): (Vec<_>, Vec<_>) = entries
        .iter()
        .partition(|item| item["scope"] == "workspace");
    assert_eq!((workspace.len(), personal.len()), (60, 60));
    assert_eq!(entries[0]["scope"], "workspace");
    assert_eq!(entries[60]["scope"], "personal");

    for (token, mutate) in [(&peer.credential, false), (&attention.credential, true)] {
        if mutate {
            sqlx::query("UPDATE deliveries SET lease_until = clock_timestamp() - interval '1 second' WHERE id=$1")
                .bind(dm_owner).execute(&f.pool).await.unwrap();
        }
        let denied = tool(
            &f,
            token,
            ("call_read_tool", "context.memory_file_view"),
            json!({"scope":"personal","delivery_id":dm_owner}),
        )
        .await;
        assert!(denied["error"].is_object(), "{denied}");
        let denied = call_personal_connector(&f, token, Some(dm_owner)).await;
        assert_eq!(
            denied["result"]["structuredContent"]["executed"], false,
            "{denied}"
        );
    }
}

#[tokio::test]
async fn browser_memory_create_only_does_not_overwrite_existing_or_concurrently_created_files() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    let (member, _) = member(&f, "memory-create-only@example.test").await;
    let uri = format!("{}/memories/workspace/file", root(&f, BROWSER));
    let put = |path, content| json!({"path":path,"content":content,"create_only":true});

    let first = call(
        &f.app,
        Method::PUT,
        &uri,
        put("existing.md", "original"),
        Some(&owner),
    )
    .await;
    let saved = expect(first, S::OK).await;
    let repeated = call(
        &f.app,
        Method::PUT,
        &uri,
        put("existing.md", "replacement"),
        Some(&owner),
    )
    .await;
    assert_eq!(expect(repeated, S::CONFLICT).await["code"], "memory_exists");

    let mut invalid = put("existing.md", "replacement");
    invalid["expected_revision"] = saved["revision"].clone();
    let rejected = call(&f.app, Method::PUT, &uri, invalid, Some(&owner)).await;
    expect(rejected, S::BAD_REQUEST).await;
    let persisted = call(
        &f.app,
        Method::GET,
        &format!("{uri}?path=existing.md"),
        Value::Null,
        Some(&owner),
    )
    .await;
    assert_eq!(expect(persisted, S::OK).await, saved);

    let (left, right) = tokio::join!(
        call(
            &f.app,
            Method::PUT,
            &uri,
            put("race.md", "left"),
            Some(&owner)
        ),
        call(
            &f.app,
            Method::PUT,
            &uri,
            put("race.md", "right"),
            Some(&member)
        ),
    );
    let (created, refused, content) = if left.status() == S::OK {
        (left, right, "left")
    } else {
        (right, left, "right")
    };
    let saved = expect(created, S::OK).await;
    assert_eq!(saved["content"], content);
    assert_eq!(expect(refused, S::CONFLICT).await["code"], "memory_exists");
    let persisted = call(
        &f.app,
        Method::GET,
        &format!("{uri}?path=race.md"),
        Value::Null,
        Some(&owner),
    )
    .await;
    assert_eq!(expect(persisted, S::OK).await, saved);
}

#[tokio::test]
async fn memory_quota_admission_serializes_competing_creates() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    let (writer, _) = member(&f, "quota-writer@example.test").await;
    sqlx::query("INSERT INTO memory_files (organization_id, workspace_id, id, scope, path, content, byte_len)
        SELECT $1,$2,gen_random_uuid(),'workspace','seed/' || n,'',0 FROM generate_series(1,499) n")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).execute(&f.pool).await.unwrap();
    sqlx::query("INSERT INTO memory_files (organization_id, id, scope, owner_account_id, path, content, byte_len)
        SELECT $1,gen_random_uuid(),'personal',$2,'seed/' || n,repeat('x',len),len
        FROM generate_series(1,32) n CROSS JOIN LATERAL (SELECT 262144 - CASE WHEN n=32 THEN 1 ELSE 0 END AS len) bytes")
        .bind(f.scope.organization_id).bind(f.owner).execute(&f.pool).await.unwrap();
    let second = Uuid::new_v4();
    sqlx::query("INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'Second')")
        .bind(f.scope.organization_id)
        .bind(second)
        .execute(&f.pool)
        .await
        .unwrap();
    for (scope, left, right, right_workspace) in [
        ("workspace", &owner, &writer, f.scope.workspace_id),
        ("personal", &owner, &owner, second),
    ] {
        let path = format!("{}/memories/{scope}/file", root(&f, BROWSER));
        let other_path = format!(
            "{BROWSER}/organizations/{}/workspaces/{right_workspace}/memories/{scope}/file",
            f.scope.organization_id
        );
        let (first, second) = tokio::join!(
            call(
                &f.app,
                Method::PUT,
                &path,
                json!({"path":"a.md","content":"a"}),
                Some(left)
            ),
            call(
                &f.app,
                Method::PUT,
                &other_path,
                json!({"path":"b.md","content":"b"}),
                Some(right)
            ),
        );
        let (good, refused) = if first.status() == S::OK {
            (first, second)
        } else {
            (second, first)
        };
        expect(good, S::OK).await;
        assert_eq!(expect(refused, S::CONFLICT).await["code"], "memory_full");
    }
}

#[tokio::test]
async fn organization_memory_and_personal_aliases_share_only_their_authorized_namespace() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let admin = owner(&f).await;
    let (writer, _) = member(&f, "tier-writer@example.test").await;
    let org = format!("{BROWSER}/organizations/{}", f.scope.organization_id);
    let second = Uuid::new_v4();
    sqlx::query("INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'Second')")
        .bind(f.scope.organization_id)
        .bind(second)
        .execute(&f.pool)
        .await
        .unwrap();
    browser(
        &f,
        &writer,
        Method::PUT,
        "/memories/personal/file",
        json!({"path":"a.md","content":"mine"}),
        S::OK,
    )
    .await;
    for path in [
        format!("{org}/memories/personal/file?path=a.md"),
        format!("{org}/workspaces/{second}/memories/personal/file?path=a.md"),
    ] {
        let got = expect(
            call(&f.app, Method::GET, &path, Value::Null, Some(&writer)).await,
            S::OK,
        )
        .await;
        assert_eq!(got["content"], "mine");
        expect(
            call(&f.app, Method::GET, &path, Value::Null, Some(&admin)).await,
            S::NOT_FOUND,
        )
        .await;
    }
    let org_memory = format!("{org}/memories/organization/file");
    let file = json!({"path":"MEMORY.md","content":"Org facts"});
    expect(
        call(&f.app, Method::PUT, &org_memory, file.clone(), Some(&admin)).await,
        S::OK,
    )
    .await;
    expect(
        call(&f.app, Method::PUT, &org_memory, file, Some(&writer)).await,
        S::FORBIDDEN,
    )
    .await;
    let got = browser(
        &f,
        &writer,
        Method::GET,
        "/memories/organization/file?path=MEMORY.md",
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(got["content"], "Org facts");
    let token = pat(&f, &writer).await;
    let denied = tool(
        &f,
        &token,
        ("call_write_tool", "context.memory_file_append"),
        json!({"scope":"organization","path":"MEMORY.md","content":"no"}),
    )
    .await;
    assert!(denied["error"].is_object(), "{denied}");
    let token = pat(&f, &admin).await;
    let appended = tool(
        &f,
        &token,
        ("call_write_tool", "context.memory_file_append"),
        json!({"scope":"organization","path":"MEMORY.md","content":"Admin"}),
    )
    .await;
    assert_eq!(success(&appended)["revision"], 2);
}

#[tokio::test]
async fn agents_can_read_organization_memory_but_cannot_modify_it_through_any_tool() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let admin = owner(&f).await;
    browser(
        &f,
        &admin,
        Method::PUT,
        "/memories/organization/file",
        json!({"path":"MEMORY.md","content":"Org facts"}),
        S::OK,
    )
    .await;
    let agent = f.agent(DeliveryPurpose::Attention).await;
    let token = &agent.credential;
    let listing = tool(
        &f,
        token,
        ("call_read_tool", "context.memory_file_view"),
        json!({"scope":"organization","path":"MEMORY.md"}),
    )
    .await;
    assert_eq!(success(&listing)["content"], "Org facts");
    for (tool_name, mut args) in [
        (
            ("call_write_tool", "context.memory_file_create"),
            json!({"path":"new.md","content":"no"}),
        ),
        (
            ("call_write_tool", "context.memory_file_edit"),
            json!({"path":"MEMORY.md","old_string":"Org","new_string":"bad"}),
        ),
        (
            ("call_write_tool", "context.memory_file_append"),
            json!({"path":"MEMORY.md","content":"no"}),
        ),
        (
            ("call_write_tool", "context.memory_file_move"),
            json!({"from_path":"MEMORY.md","to_path":"new.md"}),
        ),
        (
            ("call_write_tool", "context.memory_file_delete"),
            json!({"path":"MEMORY.md"}),
        ),
    ] {
        args["scope"] = json!("organization");
        let denied = tool(&f, token, tool_name, args).await;
        assert!(
            denied["error"].is_object() && denied["result"].is_null(),
            "{denied}"
        );
    }
    let got = browser(
        &f,
        &admin,
        Method::GET,
        "/memories/organization/file?path=MEMORY.md",
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(got["content"], "Org facts");
    assert_eq!(got["revision"], 1);
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one authority matrix exercises the complete CRUD lifecycle"
)]
async fn browser_instruction_crud_enforces_scope_authority_and_cas() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner_browser = owner(&f).await;
    let (admin, admin_id) = member(&f, "instruction-admin@example.test").await;
    let (writer, _) = member(&f, "instruction-member@example.test").await;
    let (viewer, viewer_id) = member(&f, "instruction-viewer@example.test").await;
    let mut tx = f.auth.begin().await.unwrap();
    for (id, role) in [(admin_id, OrgRole::Admin), (viewer_id, OrgRole::Viewer)] {
        f.auth
            .authority()
            .set_organization_member(
                &mut tx,
                account(&f),
                f.scope.organization_id,
                id,
                Some(role),
            )
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    let payload = json!({"title":"First", "body":"first", "position":20});
    for (scope, actor) in [
        ("organization", &admin),
        ("workspace", &writer),
        ("personal", &writer),
    ] {
        let path = instruction_path(&f, scope);
        instruction_http(&f, &viewer, Method::GET, &path, Value::Null, S::OK).await;
        instruction_http(
            &f,
            &viewer,
            Method::POST,
            &path,
            payload.clone(),
            S::FORBIDDEN,
        )
        .await;
        if scope == "organization" {
            instruction_http(
                &f,
                &writer,
                Method::POST,
                &path,
                payload.clone(),
                S::FORBIDDEN,
            )
            .await;
        }
        let first =
            instruction_http(&f, actor, Method::POST, &path, payload.clone(), S::CREATED).await;
        let second = seed_instruction(&f, actor, scope, "second").await;
        let item = format!("{path}/{}", first["id"].as_str().unwrap());
        assert_eq!(first["revision"], 1);
        let listed = instruction_http(&f, actor, Method::GET, &path, Value::Null, S::OK).await;
        assert_eq!(listed["items"][0]["id"], second["id"]);
        assert_eq!(listed["total_chars"], 11);
        let update = json!({"expected_revision":1,"position":-1,"enabled":false,"body":"edited"});
        let changed =
            instruction_http(&f, actor, Method::PATCH, &item, update.clone(), S::OK).await;
        assert_eq!(changed["revision"], 2);
        assert_eq!(changed["enabled"], false);
        assert_eq!(changed["position"], -1);
        let listed = instruction_http(&f, actor, Method::GET, &path, Value::Null, S::OK).await;
        assert_eq!(listed["items"][0]["id"], first["id"]);
        assert!(!listed["rendered"].as_str().unwrap().contains("edited"));
        let bad = instruction_http(&f, actor, Method::PATCH, &item, update, S::CONFLICT).await;
        assert_eq!(bad["code"], "revision_conflict");
        instruction_http(
            &f,
            actor,
            Method::PATCH,
            &item,
            json!({"expected_revision":2}),
            S::BAD_REQUEST,
        )
        .await;
        let stale = instruction_http(
            &f,
            actor,
            Method::DELETE,
            &format!("{item}?expected_revision=1"),
            Value::Null,
            S::CONFLICT,
        )
        .await;
        assert_eq!(stale["code"], "revision_conflict");
        let enabled = instruction_http(
            &f,
            actor,
            Method::PATCH,
            &item,
            json!({"expected_revision":2,"enabled":true}),
            S::OK,
        )
        .await;
        assert_eq!(enabled["revision"], 3);
        instruction_http(
            &f,
            actor,
            Method::DELETE,
            &format!("{item}?expected_revision=3"),
            Value::Null,
            S::NO_CONTENT,
        )
        .await;
        let listed = instruction_http(&f, actor, Method::GET, &path, Value::Null, S::OK).await;
        assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    }
    let path = format!("{}/instructions/personal", root(&f, BROWSER));
    instruction_http(
        &f,
        &owner_browser,
        Method::GET,
        &path,
        Value::Null,
        S::METHOD_NOT_ALLOWED,
    )
    .await;
}

#[tokio::test]
async fn browser_instruction_limits_count_unicode_and_disabled_items() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let admin = owner(&f).await;
    let path = instruction_path(&f, "organization");
    for (title, body) in [
        ("é".repeat(201), "Valid".into()),
        ("Valid".into(), "é".repeat(16_001)),
        ("Valid".into(), " \t\n".into()),
    ] {
        instruction_http(
            &f,
            &admin,
            Method::POST,
            &path,
            json!({"title":title,"body":body}),
            S::BAD_REQUEST,
        )
        .await;
    }
    for _ in 0..4 {
        instruction_http(
            &f,
            &admin,
            Method::POST,
            &path,
            json!({"title":"é".repeat(200), "body":"\u{0001}".repeat(16_000), "enabled":false}),
            S::CREATED,
        )
        .await;
    }
    let full = instruction_http(
        &f,
        &admin,
        Method::POST,
        &path,
        json!({"title":"Overflow", "body":"x"}),
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    assert_eq!(full["code"], "instruction_full");
    let listed = instruction_http(&f, &admin, Method::GET, &path, Value::Null, S::OK).await;
    assert_eq!(listed["total_chars"], 64_000);
    assert_eq!(listed["rendered"], "");
    assert_eq!(listed["max_items"], 100);
    assert_eq!(listed["max_item_chars"], 16_000);
    assert_eq!(listed["max_total_chars"], 64_000);
    // Fill to one below the count limit; admission must serialize the last two writers.
    sqlx::query("INSERT INTO instruction_items (organization_id, owner_account_id, id, scope, title, body, enabled)
        SELECT $1,$2,gen_random_uuid(),'personal','Short','x',false FROM generate_series(1,99)")
        .bind(f.scope.organization_id).bind(f.owner).execute(&f.pool).await.unwrap();
    let path = instruction_path(&f, "personal");
    let create = || {
        call(
            &f.app,
            Method::POST,
            &path,
            json!({"title":"Last","body":"x"}),
            Some(&admin),
        )
    };
    let (a, b) = tokio::join!(create(), create());
    let mut status = [a.status(), b.status()];
    status.sort_unstable();
    assert_eq!(status, [S::CREATED, S::UNPROCESSABLE_ENTITY]);
    let listed = instruction_http(&f, &admin, Method::GET, &path, Value::Null, S::OK).await;
    assert_eq!(listed["items"].as_array().unwrap().len(), 100);
}

fn current<'a>(response: &'a Value, code: &str) -> &'a Value {
    failure(response, code);
    &response["result"]["structuredContent"]["current"]
}

#[expect(
    clippy::too_many_lines,
    reason = "keep the coherence of the end-to-end fixture and assertions"
)]
async fn exercise_instruction_observations(
    f: &Fixture,
    admin: &Browser,
    target: &AgentCredentialIssued,
    delivery: Uuid,
    initial: &Value,
) {
    let token = &target.credential;
    let id = &initial["id"];
    let denied = tool(
        f,
        token,
        ("call_write_tool", "context.instruction_create"),
        json!({"scope":"organization","title":"Denied","body":"no","delivery_id":delivery}),
    )
    .await;
    assert!(denied["error"].is_object(), "{denied}");
    let missing_claim = tool(
        f,
        token,
        ("call_read_tool", "context.instruction_list"),
        json!({"scope":"personal"}),
    )
    .await;
    assert!(missing_claim["error"].is_object(), "{missing_claim}");
    let created = tool(
        f,
        token,
        ("call_write_tool", "context.instruction_create"),
        json!({"scope":"workspace","title":"Fresh","body":"unobserved","delivery_id":delivery}),
    )
    .await;
    assert_eq!(success(&created)["body"], "unobserved");
    let after_claim = seed_instruction(f, admin, "workspace", "Created after claim").await;
    let without_read = tool(f, token, ("call_write_tool", "context.instruction_update"), json!({
        "scope":"workspace","id":after_claim["id"],"delivery_id":delivery,"body":"Updated without a read"
    })).await;
    assert_eq!(success(&without_read)["body"], "Updated without a read");
    let body = "Browser changed needle twice: needle";
    let item = format!(
        "{}/{}",
        instruction_path(f, "workspace"),
        id.as_str().unwrap()
    );
    instruction_http(
        f,
        admin,
        Method::PATCH,
        &item,
        json!({"expected_revision":1,"body":body}),
        S::OK,
    )
    .await;
    let edit = json!({"scope":"workspace", "id":id, "delivery_id":delivery, "old_string":"initial", "new_string":"Agent edit"});
    for _ in 0..2 {
        let conflict = tool(
            f,
            token,
            ("call_write_tool", "context.instruction_edit"),
            edit.clone(),
        )
        .await;
        assert_eq!(current(&conflict, "read_conflict")["body"], body);
    }
    let read = tool(
        f,
        token,
        ("call_read_tool", "context.instruction_list"),
        json!({"scope":"workspace","delivery_id":delivery}),
    )
    .await;
    assert!(
        success(&read)["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == *id && item["body"] == body)
    );
    let unmatched = tool(
        f,
        token,
        ("call_write_tool", "context.instruction_edit"),
        edit,
    )
    .await;
    assert_eq!(current(&unmatched, "no_match")["body"], body);
    let mut edit = json!({"scope":"workspace", "id":id, "delivery_id":delivery, "old_string":"needle", "new_string":"Agent"});
    let ambiguous = tool(
        f,
        token,
        ("call_write_tool", "context.instruction_edit"),
        edit.clone(),
    )
    .await;
    assert_eq!(current(&ambiguous, "ambiguous_match")["body"], body);
    edit["old_string"] = json!("Browser changed");
    let edited = tool(
        f,
        token,
        ("call_write_tool", "context.instruction_edit"),
        edit,
    )
    .await;
    assert_eq!(success(&edited)["body"], "Agent needle twice: needle");
    let updated = tool(f, token, ("call_write_tool", "context.instruction_update"), json!({"scope":"workspace", "id":id,"delivery_id":delivery,"title":"Next","position":-1,"enabled":false})).await;
    assert_eq!(success(&updated)["title"], "Next");
    let deleted = tool(
        f,
        token,
        ("call_write_tool", "context.instruction_delete"),
        json!({"scope":"workspace","id":id,"delivery_id":delivery}),
    )
    .await;
    assert_eq!(success(&deleted)["deleted"], true);
    let tombstone: bool = sqlx::query_scalar("SELECT observed_revision IS NULL AND observed_resource_id IS NULL FROM delivery_context_observations WHERE delivery_id=$1 AND kind='instruction' AND scope='workspace' AND resource_key=$2")
        .bind(delivery).bind(id.as_str().unwrap()).fetch_one(&f.pool).await.unwrap();
    assert!(tombstone);
}

#[expect(
    clippy::too_many_lines,
    reason = "shared claim exercises memory drift, recovery and absence together"
)]
async fn exercise_memory_observations(
    f: &Fixture,
    admin: &Browser,
    target: &AgentCredentialIssued,
    delivery: Uuid,
) {
    let token = &target.credential;
    let memory = "/memories/workspace/file";
    let path = "MEMORY.md";
    let run = |name, args: Value| {
        let mut args = args;
        args["scope"] = json!("workspace");
        args["delivery_id"] = json!(delivery);
        tool(f, token, name, args)
    };
    let browser_write = |path, content| {
        browser(
            f,
            admin,
            Method::PUT,
            memory,
            json!({"path":path,"content":content}),
            S::OK,
        )
    };
    let initial = browser(
        f,
        admin,
        Method::GET,
        &format!("{memory}?path={path}"),
        Value::Null,
        S::OK,
    )
    .await;
    browser(f, admin, Method::PUT, memory, json!({"path":path,"content":"Browser content","expected_file_id":initial["file_id"],"expected_revision":initial["revision"]}), S::OK).await;
    for (name, args) in [
        (
            ("call_write_tool", "context.memory_file_edit"),
            json!({"path":path,"old_string":"Initial","new_string":"Agent"}),
        ),
        (
            ("call_write_tool", "context.memory_file_append"),
            json!({"path":path,"content":"Blind append"}),
        ),
        (
            ("call_write_tool", "context.memory_file_delete"),
            json!({"path":path}),
        ),
    ] {
        let conflict = run(name, args).await;
        assert_eq!(
            current(&conflict, "read_conflict")["content"],
            "Browser content"
        );
    }
    let view = run(
        ("call_read_tool", "context.memory_file_view"),
        json!({"path":path}),
    )
    .await;
    assert_eq!(success(&view)["content"], "Browser content");
    let edit = run(
        ("call_write_tool", "context.memory_file_edit"),
        json!({"path":path,"old_string":"Browser","new_string":"Agent"}),
    )
    .await;
    assert_eq!(success(&edit)["revision"], 3);
    let appended = run(
        ("call_write_tool", "context.memory_file_append"),
        json!({"path":path,"content":"Continued"}),
    )
    .await;
    assert_eq!(success(&appended)["revision"], 4);
    let missing = "absent.md";
    let absent = run(
        ("call_read_tool", "context.memory_file_view"),
        json!({"path":missing}),
    )
    .await;
    failure(&absent, "not_found");
    browser_write(missing, "Created by browser").await;
    let conflict = run(
        ("call_write_tool", "context.memory_file_create"),
        json!({"path":missing,"content":"overwrite"}),
    )
    .await;
    assert_eq!(
        current(&conflict, "read_conflict")["content"],
        "Created by browser"
    );
    // The path and revision repeat, but its identity changes on delete/recreate.
    let aba = "identity.md";
    let initial = browser_write(aba, "First file").await;
    let observed = run(
        ("call_read_tool", "context.memory_file_view"),
        json!({"path":aba}),
    )
    .await;
    assert_eq!(success(&observed)["revision"], initial["revision"]);
    browser(
        f,
        admin,
        Method::DELETE,
        &format!(
            "{memory}?path={aba}&expected_file_id={}&expected_revision=1",
            initial["file_id"].as_str().unwrap()
        ),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let recreated = browser_write(aba, "Recreated at revision one").await;
    assert_eq!(recreated["revision"], initial["revision"]);
    let drifted = run(
        ("call_write_tool", "context.memory_file_append"),
        json!({"path":aba,"content":"must not append"}),
    )
    .await;
    assert_eq!(
        current(&drifted, "read_conflict")["content"],
        "Recreated at revision one"
    );
    // A move checks the target's observed absence too. A failed move does not update either key.
    let destination = "moved.md";
    let absent = run(
        ("call_read_tool", "context.memory_file_view"),
        json!({"path":destination}),
    )
    .await;
    failure(&absent, "not_found");
    let destination_file = browser_write(destination, "Destination created").await;
    let movement = json!({"from_path":path,"to_path":destination});
    let conflict = run(
        ("call_write_tool", "context.memory_file_move"),
        movement.clone(),
    )
    .await;
    assert_eq!(
        current(&conflict, "read_conflict")["content"],
        "Destination created"
    );
    browser(
        f,
        admin,
        Method::DELETE,
        &format!(
            "{memory}?path={destination}&expected_file_id={}&expected_revision=1",
            destination_file["file_id"].as_str().unwrap()
        ),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let moved = run(("call_write_tool", "context.memory_file_move"), movement).await;
    assert_eq!(success(&moved)["path"], destination);
    let continued = run(
        ("call_write_tool", "context.memory_file_append"),
        json!({"path":destination,"content":"Moved"}),
    )
    .await;
    assert_eq!(success(&continued)["revision"], 6);
    let replacement = run(
        ("call_write_tool", "context.memory_file_create"),
        json!({"path":path,"content":"Fresh source"}),
    )
    .await;
    assert_eq!(success(&replacement)["revision"], 1);
    let grep = "matches.md";
    let created = browser_write(grep, "match on first line\nmatch on second line").await;
    let matches = run(
        ("call_read_tool", "context.memory_file_grep"),
        json!({"path_prefix":grep,"query":"match"}),
    )
    .await;
    assert_eq!(success(&matches)["matches"].as_array().unwrap().len(), 2);
    browser(f, admin, Method::PUT, memory, json!({"path":grep,"content":"Updated after grep","expected_file_id":created["file_id"],"expected_revision":created["revision"]}), S::OK).await;
    let conflict = run(
        ("call_write_tool", "context.memory_file_append"),
        json!({"path":grep,"content":"blind append"}),
    )
    .await;
    assert_eq!(
        current(&conflict, "read_conflict")["content"],
        "Updated after grep"
    );
}

#[tokio::test]
async fn claimed_context_rejects_drift_until_reread_and_tracks_its_own_writes() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let admin = owner(&f).await;
    let initial = seed_instruction(&f, &admin, "workspace", "initial instruction").await;
    browser(
        &f,
        &admin,
        Method::PUT,
        "/memories/workspace/file",
        json!({"path":"MEMORY.md","content":"Initial Memory"}),
        S::OK,
    )
    .await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    let gateway = Gateway::start().await;
    let _carrier = open_carrier(&f, target.agent_id, &gateway, true).await;
    let built = core(url, std::convert::identity).await;
    let dm = Channels::new(&f.auth)
        .send_dm(
            f.scope,
            channels::Caller::Human(account(&f)),
            target.agent_id,
            1,
            message("Claimed context", None),
        )
        .await
        .unwrap()
        .channel
        .unwrap();
    let delivery = bound_delivery(&f, dm.id, "dm").await;
    built
        .jobs
        .as_ref()
        .unwrap()
        .run_due_jobs(None)
        .await
        .unwrap();
    let offer = from_offer(&f, delivery).await;
    let api = DeliveryHttp::new(
        &f,
        &built.router,
        &target.credential,
        delivery,
        offer.attempt.attempt_generation,
        offer.carrier_epoch,
    );
    let claim = api.claim(FIXTURE_BINDING_VERSION, S::OK).await;
    assert!(
        claim["input"]["context"]["instructions"]
            .as_str()
            .unwrap()
            .contains("initial instruction")
    );
    assert_eq!(
        claim["input"]["context"]["memory"]["workspace"]["always_load"]["content"],
        "Initial Memory"
    );
    exercise_instruction_observations(&f, &admin, &target, delivery, &initial).await;
    exercise_memory_observations(&f, &admin, &target, delivery).await;
    exercise_memory_response_budget(&f, &admin, &target.credential, delivery).await;
    exercise_recovered_projection(&f, &admin, &target, delivery, &api, &claim).await;
    exercise_instruction_deletion(&f, &admin, &target, delivery).await;
    assert_claim_observation_limit(&f, &target, delivery).await;
}

async fn exercise_memory_response_budget(
    f: &Fixture,
    admin: &Browser,
    token: &str,
    delivery: Uuid,
) {
    let path = "escaped.md";
    let args = json!({"workspace_id": f.scope.workspace_id, "scope":"workspace", "path":path,
        "delivery_id":delivery});
    let write = |body| {
        browser(
            f,
            admin,
            Method::PUT,
            "/memories/workspace/file",
            body,
            S::OK,
        )
    };
    // These valid, non-NUL UTF-8 bytes each require six JSON bytes, so only the
    // structured copy can fit in the HTTP response body.
    let initial = "\u{0001}".repeat(256 * 1024);
    let created = write(json!({"path":path,"content":initial})).await;
    let view = tool(
        f,
        token,
        ("call_read_tool", "context.memory_file_view"),
        args.clone(),
    )
    .await;
    assert_eq!(success(&view)["content"].as_str(), Some(initial.as_str()));
    assert_eq!(
        view["result"]["content"][0]["text"],
        "Tool result; see structuredContent."
    );
    let changed = "\u{0002}".repeat(256 * 1024);
    write(json!({"path":path,"content":changed,"expected_file_id":created["file_id"],"expected_revision":created["revision"]})).await;

    // Even the compact tool result cannot fit with this legal request ID.
    let blocked = rpc_with_id(
        &f.app,
        token,
        "tools/call",
        crate::common::mcp::call_params(
            ("call_read_tool", "context.memory_file_view"),
            args.clone(),
        ),
        json!("r".repeat(600 * 1024)),
    )
    .await;
    assert_eq!(blocked["error"]["data"]["code"], "response_too_large");
    let blocked = rpc(&f.app, token, "tools/call", {
        let mut params = crate::common::mcp::call_params(
            ("call_read_tool", "context.memory_file_view"),
            args.clone(),
        );
        params["_meta"] = json!({"progressToken":"p".repeat(600 * 1024)});
        params
    })
    .await;
    assert_eq!(blocked["error"]["data"]["code"], "response_too_large");

    // The rejected reads did not refresh the observation. The conflict itself
    // still fits and carries the full latest contents plus the error flag.
    let conflict = tool(
        f,
        token,
        ("call_write_tool", "context.memory_file_delete"),
        args.clone(),
    )
    .await;
    let latest = current(&conflict, "read_conflict");
    assert_eq!(latest["content"].as_str(), Some(changed.as_str()));
    assert_eq!(
        conflict["result"]["content"][0]["text"],
        "Tool error; see structuredContent."
    );
    let view = tool(
        f,
        token,
        ("call_read_tool", "context.memory_file_view"),
        args.clone(),
    )
    .await;
    assert_eq!(success(&view)["content"].as_str(), Some(changed.as_str()));
    assert_eq!(
        success(
            &tool(
                f,
                token,
                ("call_write_tool", "context.memory_file_delete"),
                args
            )
            .await
        )["deleted"],
        true
    );
}

async fn exercise_recovered_projection(
    f: &Fixture,
    admin: &Browser,
    target: &AgentCredentialIssued,
    delivery: Uuid,
    api: &DeliveryHttp<'_>,
    claim: &Value,
) {
    let file_path = "recovered.md";
    let file_route = "/memories/workspace/file";
    let item = seed_instruction(f, admin, "workspace", "Created after initial projection").await;
    let created = browser(
        f,
        admin,
        Method::PUT,
        file_route,
        json!({"path":file_path,"content":"Recovered snapshot"}),
        S::OK,
    )
    .await;
    let input = api.input(claim, None, S::OK).await;
    assert!(
        input["context"]["instructions"]
            .as_str()
            .unwrap()
            .contains("Created after initial projection")
    );
    assert!(
        input["context"]["memory"]["workspace"]["index"]
            .as_array()
            .unwrap()
            .iter()
            .any(|file| file["path"] == file_path)
    );
    let path = format!(
        "{}/{}",
        instruction_path(f, "workspace"),
        item["id"].as_str().unwrap()
    );
    instruction_http(
        f,
        admin,
        Method::PATCH,
        &path,
        json!({"expected_revision":1,"body":"Changed after recovery"}),
        S::OK,
    )
    .await;
    browser(
        f,
        admin,
        Method::PUT,
        file_route,
        json!({"path":file_path,"content":"Changed after recovery","expected_file_id":created["file_id"],"expected_revision":created["revision"]}),
        S::OK,
    )
    .await;
    let edit = tool(f, &target.credential, ("call_write_tool", "context.instruction_update"), json!({"scope":"workspace", "delivery_id":delivery,"id":item["id"],"body":"Would overwrite"})).await;
    assert_eq!(
        current(&edit, "read_conflict")["body"],
        "Changed after recovery"
    );
    let append = tool(f, &target.credential, ("call_write_tool", "context.memory_file_append"), json!({"scope":"workspace", "delivery_id":delivery,"path":file_path,"content":"Would overwrite"})).await;
    assert_eq!(
        current(&append, "read_conflict")["content"],
        "Changed after recovery"
    );
}

async fn assert_claim_observation_limit(
    f: &Fixture,
    target: &AgentCredentialIssued,
    delivery: Uuid,
) {
    sqlx::query(
        "INSERT INTO delivery_context_observations (organization_id, workspace_id, delivery_id, claim_generation, kind, scope, resource_key)
         SELECT d.organization_id, d.workspace_id, d.id, d.claim_generation, 'memory', 'personal', 'unused/' || n || '.md'
         FROM deliveries d CROSS JOIN LATERAL generate_series(1, 2048 - (
           SELECT count(*) FROM delivery_context_observations o WHERE o.delivery_id=d.id AND o.claim_generation=d.claim_generation
         )) n WHERE d.id=$1",
    ).bind(delivery).execute(&f.pool).await.unwrap();
    let write = tool(f, &target.credential, ("call_write_tool", "context.memory_file_create"), json!({"scope":"workspace", "delivery_id":delivery,"path":"over-cap.md","content":"Must roll back"})).await;
    failure(&write, "observation_limit");
    let read = tool(
        f,
        &target.credential,
        ("call_read_tool", "context.memory_file_view"),
        json!({"scope":"workspace", "path":"over-cap.md"}),
    )
    .await;
    failure(&read, "not_found");
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM delivery_context_observations WHERE delivery_id=$1",
    )
    .bind(delivery)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(count, 2048);
}

async fn exercise_instruction_deletion(
    f: &Fixture,
    admin: &Browser,
    target: &AgentCredentialIssued,
    delivery: Uuid,
) {
    let item = seed_instruction(f, admin, "workspace", "Deleted after observation").await;
    let read = || {
        tool(
            f,
            &target.credential,
            ("call_read_tool", "context.instruction_list"),
            json!({"scope":"workspace", "delivery_id":delivery}),
        )
    };
    success(&read().await);
    let path = format!(
        "{}/{}?expected_revision=1",
        instruction_path(f, "workspace"),
        item["id"].as_str().unwrap()
    );
    instruction_http(f, admin, Method::DELETE, &path, Value::Null, S::NO_CONTENT).await;
    let del = || {
        tool(
            f,
            &target.credential,
            ("call_write_tool", "context.instruction_delete"),
            json!({"scope":"workspace", "delivery_id":delivery, "id":item["id"]}),
        )
    };
    assert!(current(&del().await, "read_conflict").is_null());
    success(&read().await);
    failure(&del().await, "not_found");
}
