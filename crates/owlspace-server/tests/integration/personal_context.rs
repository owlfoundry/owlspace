use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode as S, header},
};
use owlspace_server::automation::{
    calendar::Timing,
    schedules::{ScheduleFields, Schedules},
    triggers::{EventTriggerFields, EventTriggers},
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
    let response = call(
        &f.app,
        method,
        &format!("{}{suffix}", root(f, BROWSER)),
        body,
        Some(actor),
    )
    .await;
    let actual = response.status();
    let raw = to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(
        actual,
        status,
        "{suffix}: {}",
        String::from_utf8_lossy(&raw)
    );
    serde_json::from_slice(&raw).unwrap_or(Value::Null)
}

async fn rpc(app: &Router, token: &str, method: &str, params: Value) -> Value {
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
                    json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string(),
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

pub(super) async fn tool(f: &Fixture, token: &str, name: &str, mut args: Value) -> Value {
    args["workspace_id"] = json!(f.scope.workspace_id);
    rpc(
        &f.app,
        token,
        "tools/call",
        json!({"name":name,"arguments":args}),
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

#[tokio::test]
async fn instructions_are_private_to_the_human_account_on_browser_and_mcp() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let admin = owner(&f).await;
    let (writer, id) = member(&f, "context-writer@example.test").await;
    let mine = "/instructions/personal";
    let text = |instructions| json!({"instructions":instructions});
    assert_eq!(
        browser(&f, &writer, Method::GET, mine, Value::Null, S::OK).await,
        text("")
    );
    browser(
        &f,
        &writer,
        Method::PUT,
        mine,
        json!({"instructions":"x".repeat(32_000)}),
        S::NO_CONTENT,
    )
    .await;
    for (actor, path, body) in [
        (&admin, mine, text("admin only")),
        (&writer, mine, text("writer only")),
        (&writer, "/instructions", text("team rules")),
    ] {
        browser(&f, actor, Method::PUT, path, body, S::NO_CONTENT).await;
    }
    expect(
        request(
            &f.app,
            Method::PUT,
            &format!("{}{mine}", root(&f, BROWSER)),
            text("wrong origin"),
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
    browser(
        &f,
        &no_csrf,
        Method::PUT,
        mine,
        text("no proof"),
        S::FORBIDDEN,
    )
    .await;
    browser(
        &f,
        &writer,
        Method::PUT,
        mine,
        json!({"instructions":"x".repeat(32_001)}),
        S::BAD_REQUEST,
    )
    .await;
    assert_eq!(
        browser(&f, &admin, Method::GET, mine, Value::Null, S::OK).await,
        text("admin only")
    );
    assert_eq!(
        browser(&f, &writer, Method::GET, mine, Value::Null, S::OK).await,
        text("writer only")
    );
    let audited: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM audit_events WHERE operation='organization.personal_instructions.set' AND target_id=$1)")
        .bind(id).fetch_one(&f.pool).await.unwrap();
    assert!(audited);
    let token = pat(&f, &admin).await;
    let args = json!({"uri":format!("owlspace://workspace/{}/instructions/personal", f.scope.workspace_id)});
    let personal = rpc(&f.app, &token, "resources/read", args.clone()).await;
    assert_eq!(
        personal["result"]["contents"][0]["text"], "admin only",
        "{personal}"
    );
    let layers = tool(&f, &token, "get_instructions", json!({})).await;
    assert_eq!(
        success(&layers),
        &json!({"organization":"","workspace":"team rules","personal":"admin only"})
    );
    let target = f.agent(DeliveryPurpose::Attention).await;
    let personal = rpc(&f.app, &target.credential, "resources/read", args).await;
    assert!(
        personal["error"]["message"]
            .as_str()
            .unwrap()
            .contains("get_instructions")
    );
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
        json!({"path":dir,"content":"stale","expected_revision":17}),
        S::CONFLICT,
    )
    .await;
    let updated = browser(
        &f,
        &writer,
        Method::PUT,
        personal,
        json!({"path":dir,"content":"new","expected_revision":1}),
        S::OK,
    )
    .await;
    assert_eq!(updated["revision"], 2);
    browser(
        &f,
        &writer,
        Method::DELETE,
        &format!("{get}&expected_revision=1"),
        Value::Null,
        S::CONFLICT,
    )
    .await;
    browser(
        &f,
        &writer,
        Method::DELETE,
        &format!("{get}&expected_revision=2"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    browser(
        &f,
        &writer,
        Method::PUT,
        personal,
        json!({"path":dir,"content":"unconditional delete"}),
        S::OK,
    )
    .await;
    for status in [S::NO_CONTENT, S::NOT_FOUND] {
        browser(&f, &writer, Method::DELETE, get, Value::Null, status).await;
    }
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
        "memory_file_append",
        json!({"path":"test/new.md","content":"# Header"}),
    )
    .await;
    assert_eq!(success(&append)["revision"], 1);
    let create = run(
        "memory_file_create",
        json!({"path":"test/b.md","content":"# Bravo\nFoo foo\n[A.]"}),
    )
    .await;
    assert_eq!(success(&create)["revision"], 1);
    let create = run(
        "memory_file_create",
        json!({"path":"test/b.md","content":"cannot replace"}),
    )
    .await;
    failure(&create, "already_exists");
    let index = run("memory_file_view", json!({})).await;
    let paths = success(&index)["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["path"].as_str())
        .filter(|path| path.starts_with("test/"))
        .collect::<Vec<_>>();
    assert_eq!(paths, ["test/b.md", "test/new.md"]);
    let view = run(
        "memory_file_view",
        json!({"path":"test/b.md","start_line":2,"end_line":2}),
    )
    .await;
    assert_eq!(success(&view)["content"], "Foo foo");
    assert_eq!(success(&view)["total_lines"], 3);
    let grep = run(
        "memory_file_grep",
        json!({"query":"[a.]","path_prefix":"test/","limit":1}),
    )
    .await;
    assert_eq!(
        success(&grep)["matches"],
        json!([{"path":"test/b.md","line_number":3,"line":"[A.]"}])
    );
    let long_line = format!("{}needle{}", "İ".repeat(700), "🦉".repeat(700));
    let created = run(
        "memory_file_create",
        json!({"path":"test/long.md","content":long_line}),
    )
    .await;
    assert_eq!(success(&created)["revision"], 1);
    let grep = run("memory_file_grep", json!({"query":"NEEDLE","limit":100})).await;
    let snippet = success(&grep)["matches"][0]["line"].as_str().unwrap();
    assert_eq!(snippet.chars().count(), 512);
    assert_eq!(
        snippet.chars().skip(253).take(6).collect::<String>(),
        "needle"
    );
    for (old, code) in [("missing", "no_match"), ("o", "ambiguous_match")] {
        let edit = run(
            "memory_file_edit",
            json!({"path":"test/b.md","old_string":old,"new_string":"updated"}),
        )
        .await;
        failure(&edit, code);
        assert_eq!(edit["result"]["structuredContent"]["revision"], 1);
    }
    let edit = run(
        "memory_file_edit",
        json!({"path":"test/b.md","old_string":"Foo","new_string":"Updated"}),
    )
    .await;
    assert_eq!(success(&edit)["revision"], 2);
    let append = run(
        "memory_file_append",
        json!({"path":"test/b.md","content":"tail"}),
    )
    .await;
    assert_eq!(success(&append)["revision"], 3);
    let appended = run("memory_file_view", json!({"path":"test/b.md"})).await;
    assert_eq!(
        success(&appended)["content"],
        "# Bravo\nUpdated foo\n[A.]\ntail"
    );
    let unicode = run(
        "memory_file_append",
        json!({"path":"test/b.md","content":"İstanbul"}),
    )
    .await;
    assert_eq!(success(&unicode)["revision"], 4);
    let grep = run("memory_file_grep", json!({"query":"i\u{0307}stanbul"})).await;
    assert_eq!(
        success(&grep)["matches"],
        json!([{"path":"test/b.md","line_number":5,"line":"İstanbul"}])
    );
    let occupied = run(
        "memory_file_move",
        json!({"from_path":"test/b.md","to_path":"test/new.md"}),
    )
    .await;
    failure(&occupied, "already_exists");
    let moved = run(
        "memory_file_move",
        json!({"from_path":"test/b.md","to_path":"test/moved.md"}),
    )
    .await;
    assert_eq!(success(&moved)["revision"], 5);
    let legacy = run(
        "memory_file_delete",
        json!({"path":"test/moved.md","revision":5}),
    )
    .await;
    assert_eq!(legacy["error"]["code"], -32602);
    for path in ["test/moved.md", "test/new.md"] {
        let deleted = run("memory_file_delete", json!({"path":path})).await;
        assert_eq!(success(&deleted), &json!({"deleted":true}));
    }
    let missing = run("memory_file_delete", json!({"path":"test/new.md"})).await;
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
        "memory_file_view",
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
    let tools = rpc(&f.app, &agent.credential, "tools/list", json!({})).await;
    let names: Vec<_> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["name"].as_str())
        .collect();
    let run = |name, mut args: Value| {
        args["scope"] = json!("workspace");
        tool(&f, &agent.credential, name, args)
    };
    for (name, args) in [
        ("memory_file_view", json!({"path":"existing.md"})),
        ("memory_file_grep", json!({"query":"preexisting secret"})),
        (
            "memory_file_edit",
            json!({"path":"existing.md","old_string":"preexisting secret","new_string":"must not match"}),
        ),
        (
            "memory_file_edit",
            json!({"path":"existing.md","old_string":"not present","new_string":"must not probe"}),
        ),
    ] {
        assert!(!names.contains(&name));
        let denied = run(name, args).await;
        assert!(
            denied["error"].is_object() && denied["result"].is_null(),
            "{denied}"
        );
    }
    for (name, args, path, revision, bytes) in [
        (
            "memory_file_create",
            json!({"path":"new.md","content":"new"}),
            "new.md",
            1,
            3,
        ),
        (
            "memory_file_append",
            json!({"path":"existing.md","content":""}),
            "existing.md",
            2,
            content.len(),
        ),
        (
            "memory_file_move",
            json!({"from_path":"existing.md","to_path":"moved.md"}),
            "moved.md",
            3,
            content.len(),
        ),
    ] {
        assert!(names.contains(&name));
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
    assert_eq!(projected["instructions"]["workspace"], "team rules");
    assert_eq!(
        projected["memory"]["workspace"]["always_load"],
        json!({"content":"# Shared","truncated":false})
    );
    assert_eq!(
        projected["instructions"]
            .get("personal")
            .and_then(Value::as_str),
        expected.0.then_some("owner only")
    );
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
        "get_instructions",
        json!({"delivery_id":id}),
    )
    .await;
    assert_eq!(
        success(&instructions)
            .get("personal")
            .and_then(Value::as_str),
        expected.0.then_some("owner only")
    );
    let memory = tool(
        f,
        &target.credential,
        "memory_file_view",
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
            "memory_file_create",
            json!({"delivery_id":id,"scope":"personal","path":"denied.md","content":"no"}),
        )
        .await;
        assert!(denied["error"].is_object(), "{denied}");
    }
    claim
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
    let instructions = |text| json!({"instructions":text});
    for (path, body) in [
        ("/instructions", instructions("team rules")),
        ("/instructions/personal", instructions("owner only")),
    ] {
        browser(&f, &writer, Method::PUT, path, body, S::NO_CONTENT).await;
    }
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

    sqlx::query("UPDATE boards SET instructions='board layer' WHERE id=$1")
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

    let steps = [
        (&attention, dm_owner, (true, true)),
        (&attention, dm_other, (false, false)),
        (&attention, owner_mention, (true, false)),
        (&attention, other_mention, (false, false)),
        (&attention, agent_mention, (false, false)),
        (&work, owner_work, (true, false)),
        (&work, ambient, (false, false)),
        (&automation, trigger_delivery, (false, false)),
    ];
    for (target, id, expected) in steps {
        let claim = check_delivery(&f, &built.router, target, id, expected).await;
        let layers = &claim["input"]["context"]["instructions"];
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
                    "memory_file_grep",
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
            assert_eq!(layers["channel"], "channel layer");
            assert_eq!(layers["machine"], "machine layer");
            assert_eq!(layers["agent"], "agent layer");
        } else if id == owner_work {
            assert_eq!(layers["board"], "board layer");
            assert_eq!(layers["column"], "column layer");
        }
    }
    for (definition, id) in schedule_attempts {
        let owner = definition == schedule_owner;
        check_delivery(&f, &built.router, &automation, id, (owner, owner)).await;
    }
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
    let reconciliation = api.reconcile(S::OK).await;
    let input = api.input(&reconciliation, None, S::OK).await;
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
            "memory_file_view",
            json!({"scope":"personal","delivery_id":dm_owner}),
        )
        .await;
        assert!(denied["error"].is_object(), "{denied}");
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
#[expect(
    clippy::too_many_lines,
    reason = "one fixture verifies cross-Workspace aliases and non-leakage"
)]
async fn organization_context_and_personal_aliases_share_only_their_authorized_namespace() {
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
    let org_instructions = format!("{org}/instructions");
    let text = |instructions: &str| json!({"instructions":instructions});
    for (len, status) in [(32_000, S::NO_CONTENT), (32_001, S::BAD_REQUEST)] {
        expect(
            call(
                &f.app,
                Method::PUT,
                &org_instructions,
                text(&"é".repeat(len)),
                Some(&admin),
            )
            .await,
            status,
        )
        .await;
    }
    expect(
        call(
            &f.app,
            Method::PUT,
            &org_instructions,
            text("Org rules"),
            Some(&admin),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &org_instructions,
            text("no"),
            Some(&writer),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let instructions = expect(
        call(
            &f.app,
            Method::GET,
            &org_instructions,
            Value::Null,
            Some(&writer),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(instructions, text("Org rules"));
    browser(
        &f,
        &writer,
        Method::PUT,
        "/instructions/personal",
        text("My rules"),
        S::NO_CONTENT,
    )
    .await;
    for path in [
        format!("{org}/personal/instructions"),
        format!("{org}/workspaces/{second}/instructions/personal"),
    ] {
        let got = expect(
            call(&f.app, Method::GET, &path, Value::Null, Some(&writer)).await,
            S::OK,
        )
        .await;
        assert_eq!(got, text("My rules"));
        let other = expect(
            call(&f.app, Method::GET, &path, Value::Null, Some(&admin)).await,
            S::OK,
        )
        .await;
        assert_eq!(other, text(""));
    }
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
    let layers = tool(&f, &token, "get_instructions", json!({})).await;
    assert_eq!(success(&layers)["organization"], "Org rules");
    assert_eq!(success(&layers)["personal"], "My rules");
    let resource = rpc(&f.app, &token, "resources/read", json!({"uri":format!("owlspace://organization/{}/personal/instructions", f.scope.organization_id)})).await;
    assert_eq!(resource["result"]["contents"][0]["text"], "My rules");
    let denied = tool(
        &f,
        &token,
        "memory_file_append",
        json!({"scope":"organization","path":"MEMORY.md","content":"no"}),
    )
    .await;
    assert!(denied["error"].is_object(), "{denied}");
    let token = pat(&f, &admin).await;
    let appended = tool(
        &f,
        &token,
        "memory_file_append",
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
        "memory_file_view",
        json!({"scope":"organization","path":"MEMORY.md"}),
    )
    .await;
    assert_eq!(success(&listing)["content"], "Org facts");
    for (tool_name, mut args) in [
        (
            "memory_file_create",
            json!({"path":"new.md","content":"no"}),
        ),
        (
            "memory_file_edit",
            json!({"path":"MEMORY.md","old_string":"Org","new_string":"bad"}),
        ),
        (
            "memory_file_append",
            json!({"path":"MEMORY.md","content":"no"}),
        ),
        (
            "memory_file_move",
            json!({"from_path":"MEMORY.md","to_path":"new.md"}),
        ),
        ("memory_file_delete", json!({"path":"MEMORY.md"})),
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
