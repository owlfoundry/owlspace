use std::time::Duration;

use axum::{
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode as S, header},
};
use serde_json::{Value, json};
use tower::ServiceExt as _;
use uuid::Uuid;

use super::{
    DeliveryPurpose, Fixture, common, fixture,
    http::{enroll, owner, pat, root},
    personal_context::{browser, member, success, tool},
};
use crate::{
    channels::http::{Credential, MACHINE, json_request},
    common::auth::{BROWSER, Browser, call, expect},
};

fn package(slug: &str) -> Value {
    json!([
        {"path":"SKILL.md", "content":format!("---\nname: {slug}\ndescription: Useful instructions\nmetadata:\n  version: '1'\n---\n# Read me\n")},
        {"path":"references/kit #1.bin", "content":"AP8=", "encoding":"base64"},
        {"path":"references/notes.md", "content":"# Companion"},
    ])
}

async fn create(f: &Fixture, who: &Browser, scope: &str, slug: &str) -> Value {
    browser(
        f,
        who,
        Method::POST,
        "/skills",
        json!({"scope":scope,"files":package(slug)}),
        S::CREATED,
    )
    .await
}

async fn machine(f: &Fixture, token: &str, suffix: &str, status: S) -> Value {
    expect(
        json_request(
            &f.app,
            Credential::Bearer(token),
            Method::GET,
            &format!("{}/skills{suffix}", root(f, MACHINE)),
            Value::Null,
            None,
        )
        .await,
        status,
    )
    .await
}

fn slugs(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["slug"].as_str().unwrap())
        .collect()
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario exercises the package lifecycle and ownership boundary"
)]
async fn browser_crud_preserves_package_integrity_and_owner_isolation() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    let (member, _) = member(&f, "skill-writer@example.test").await;
    let shared = create(&f, &owner, "workspace", "shared").await;
    let private = create(&f, &owner, "personal", "mine").await;
    let theirs = create(&f, &member, "personal", "mine").await;
    assert_eq!(
        shared["digest"],
        "9e18abe83e1a4206d3d4dddd71b1bee612867bb16f728438805908f40a1d5290"
    );
    assert_ne!(private["id"], theirs["id"]);
    assert_eq!(private["digest"], theirs["digest"]);
    let private_uri = format!("/skills/{}", private["id"].as_str().unwrap());
    let shared_uri = format!("/skills/{}", shared["id"].as_str().unwrap());
    for (method, body) in [
        (Method::GET, Value::Null),
        (Method::DELETE, Value::Null),
        (Method::PUT, json!({"files":package("mine")})),
    ] {
        browser(&f, &member, method, &private_uri, body, S::NOT_FOUND).await;
    }
    assert_eq!(
        browser(&f, &owner, Method::GET, &private_uri, Value::Null, S::OK).await,
        private
    );
    assert_eq!(
        browser(&f, &member, Method::GET, &shared_uri, Value::Null, S::OK).await,
        shared
    );
    let all = browser(&f, &member, Method::GET, "/skills", Value::Null, S::OK).await;
    assert_eq!(slugs(&all["items"]), ["shared", "mine"]);
    assert_eq!(all["items"][1]["id"], theirs["id"]);
    assert!(all["items"][0].get("files").is_none());
    browser(
        &f,
        &member,
        Method::POST,
        "/skills",
        json!({"scope":"workspace","files":package("shared")}),
        S::CONFLICT,
    )
    .await;
    let occupied = create(&f, &owner, "workspace", "taken").await;
    browser(
        &f,
        &member,
        Method::PUT,
        &shared_uri,
        json!({"files":package("taken")}),
        S::CONFLICT,
    )
    .await;
    assert_eq!(
        browser(&f, &member, Method::GET, &shared_uri, Value::Null, S::OK).await,
        shared
    );
    assert_ne!(occupied["digest"], shared["digest"]);
    let mut reversed = package("shared");
    reversed.as_array_mut().unwrap().reverse();
    let reordered = browser(
        &f,
        &member,
        Method::PUT,
        &shared_uri,
        json!({"files":reversed,"expected_revision":1}),
        S::OK,
    )
    .await;
    assert_eq!(reordered["digest"], shared["digest"]);
    assert_eq!(reordered["files"], shared["files"]);
    assert_eq!(reordered["revision"], 2);
    browser(
        &f,
        &member,
        Method::PUT,
        &shared_uri,
        json!({"files":package("shared"),"expected_revision":1}),
        S::CONFLICT,
    )
    .await;
    let renamed = browser(
        &f,
        &member,
        Method::PUT,
        &shared_uri,
        json!({"files":[package("renamed")[0]]}),
        S::OK,
    )
    .await;
    assert_eq!(renamed["slug"], "renamed");
    assert_eq!(renamed["file_count"], 1);
    assert_eq!(renamed["files"].as_array().unwrap().len(), 1);
    assert_eq!(renamed["revision"], 3);
    assert_ne!(renamed["digest"], shared["digest"]);
    browser(
        &f,
        &owner,
        Method::DELETE,
        &format!("{shared_uri}?expected_revision=2"),
        Value::Null,
        S::CONFLICT,
    )
    .await;
    browser(
        &f,
        &owner,
        Method::DELETE,
        &shared_uri,
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    browser(
        &f,
        &owner,
        Method::GET,
        &shared_uri,
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    let id: Uuid = serde_json::from_value(shared["id"].clone()).unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM skill_files WHERE skill_id = $1")
        .bind(id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    let audit: Vec<String> = sqlx::query_scalar(
        "SELECT operation FROM audit_events WHERE target_id=$1 ORDER BY occurred_at",
    )
    .bind(id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        audit,
        [
            "skill.create",
            "skill.update",
            "skill.update",
            "skill.delete"
        ]
    );
}

#[tokio::test]
async fn rejects_invalid_skill_packages_and_caps_the_namespace() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    let mut invalid = vec![
        json!([]),
        json!([{"path":"a.md","content":"missing entry"}]),
        json!([{"path":"SKILL.md","content":"---\nname: Bad\ndescription: Use it\n---"}]),
        json!([{"path":"SKILL.md","content":"---\nname: -bad\ndescription: Use it\n---"}]),
        json!([{"path":"SKILL.md","content":"---\nname: bad--slug\ndescription: Use it\n---"}]),
        json!([{"path":"SKILL.md","content":"---\nname: no-description\n---"}]),
        json!([{"path":"SKILL.md","content":format!("---\nname: long-description\ndescription: {}\n---", "x".repeat(1025))}]),
        json!([{"path":"SKILL.md","content":"---\nname: not-yaml\ndescription: [broken\n---"}]),
        json!([package("shared")[0], {"path":"empty","content":"!!!","encoding":"base64"}]),
        json!([package("shared")[0], {"path":"large","content":"a".repeat(512 * 1024 + 1)}]),
    ];
    for path in [
        "/abs",
        "trailing/",
        "empty//part",
        "dot/./path",
        "../escape",
        "a\\b",
        "control\nfile",
        "SKILL.md",
        &"x".repeat(257),
    ] {
        invalid.push(json!([package("shared")[0], {"path":path,"content":""}]));
    }
    for (count, size) in [(256, 0), (8, 512 * 1024)] {
        let mut files = vec![package("shared")[0].clone()];
        files.extend(
            (0..count)
                .map(|index| json!({"path":format!("files/{index}"),"content":"a".repeat(size)})),
        );
        invalid.push(json!(files));
    }
    invalid.push(json!([{"path":"SKILL.md","content":format!(
        "---\nname: large-expansion\ndescription: Use it\nlarge: &entry {}\ncopies: [{}]\n---",
        "a".repeat(16 * 1024), vec!["*entry"; 20].join(", "),
    )}]));
    for files in invalid {
        browser(
            &f,
            &owner,
            Method::POST,
            "/skills",
            json!({"scope":"workspace","files":files}),
            S::BAD_REQUEST,
        )
        .await;
    }
    let first = create(&f, &owner, "workspace", "first").await;
    sqlx::query("INSERT INTO skills (organization_id, workspace_id, id, scope, slug, description, digest, total_bytes, file_count)
        SELECT organization_id, workspace_id, gen_random_uuid(), scope, 'filler-' || n, description, digest, total_bytes, file_count
        FROM skills CROSS JOIN generate_series(1,99) n WHERE id=$1")
        .bind(serde_json::from_value::<Uuid>(first["id"].clone()).unwrap()).execute(&f.pool).await.unwrap();
    browser(
        &f,
        &owner,
        Method::POST,
        "/skills",
        json!({"scope":"workspace","files":package("full")}),
        S::CONFLICT,
    )
    .await;
    create(&f, &owner, "personal", "first").await;
}

async fn native(f: &Fixture, token: &str, method: &str, mut params: Value) -> Value {
    const VERSION: &str = "2026-07-28";
    params["_meta"] = json!({"io.modelcontextprotocol/protocolVersion":VERSION,"io.modelcontextprotocol/clientCapabilities":{}});
    let mut request = Request::post("/api/mcp")
        .header(header::HOST, "localhost:8080")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header("mcp-protocol-version", VERSION)
        .header("mcp-method", method);
    if method == "resources/read" {
        request = request.header("mcp-name", params["uri"].as_str().unwrap());
    }
    let response = f
        .app
        .clone()
        .oneshot(
            request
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

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario exercises every read surface under the same row lock"
)]
async fn machine_and_mcp_reads_distribute_only_authorized_packages_without_row_locks() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    let (other, _) = member(&f, "other-skill-owner@example.test").await;
    let shared = create(&f, &owner, "workspace", "shared").await;
    let private = create(&f, &owner, "personal", "mine").await;
    create(&f, &other, "personal", "theirs").await;
    let (machine_id, daemon) = enroll(&f, &owner).await;
    let human = pat(&f, &owner).await;
    let agent = f.agent(DeliveryPurpose::Attention).await;
    let shared_id = format!("/{}", shared["id"].as_str().unwrap());
    let private_id = format!("/{}", private["id"].as_str().unwrap());
    let mut lock = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE (organization_id, id) = ($1, $2) FOR UPDATE")
        .bind(f.scope.organization_id)
        .bind(f.scope.workspace_id)
        .fetch_one(&mut *lock)
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        for (token, expected) in [
            (&daemon, vec!["shared", "mine"]),
            (&human, vec!["shared", "mine"]),
            (&agent.credential, vec!["shared"]),
        ] {
            let listed = machine(&f, token, "", S::OK).await;
            assert_eq!(slugs(&listed["items"]), expected);
            assert_eq!(machine(&f, token, &shared_id, S::OK).await, shared);
        }
        assert_eq!(machine(&f, &daemon, &private_id, S::OK).await, private);
        assert_eq!(machine(&f, &human, &private_id, S::OK).await, private);
        machine(&f, &agent.credential, &private_id, S::NOT_FOUND).await;
        let variants = browser(
            &f,
            &owner,
            Method::GET,
            "/skills?scope=personal",
            Value::Null,
            S::OK,
        )
        .await;
        assert_eq!(slugs(&variants["items"]), ["mine"]);
        for id in [&shared_id, &private_id] {
            browser(
                &f,
                &owner,
                Method::GET,
                &format!("/skills{id}"),
                Value::Null,
                S::OK,
            )
            .await;
        }
        let mcp = tool(
            &f,
            &human,
            ("call_read_tool", "skills.list_skills"),
            json!({}),
        )
        .await;
        assert_eq!(slugs(&success(&mcp)["items"]), ["shared", "mine"]);
        let mcp = tool(
            &f,
            &agent.credential,
            ("call_read_tool", "skills.list_skills"),
            json!({}),
        )
        .await;
        assert_eq!(slugs(&success(&mcp)["items"]), ["shared"]);
        for (scope, slug) in [("workspace", "shared"), ("personal", "mine")] {
            let body = tool(
                &f,
                &human,
                ("call_read_tool", "skills.read_skill"),
                json!({"scope":scope,"slug":slug}),
            )
            .await;
            assert_eq!(success(&body)["path"], "SKILL.md");
            assert_eq!(
                success(&body)["files"],
                json!(["SKILL.md", "references/kit #1.bin", "references/notes.md"])
            );
            let bin = tool(
                &f,
                &human,
                ("call_read_tool", "skills.read_skill"),
                json!({"scope":scope,"slug":slug,"path":"references/kit #1.bin"}),
            )
            .await;
            assert_eq!(success(&bin)["content"], "AP8=");
            assert_eq!(success(&bin)["encoding"], "base64");
        }
        let listing = native(&f, &human, "skills/list", json!({})).await;
        let entries = listing["result"]["skills"].as_array().unwrap();
        assert_eq!(listing["result"]["cacheScope"], "private");
        assert!(
            entries
                .iter()
                .any(|entry| entry["uri"] == "skill://coordinate-card/SKILL.md")
        );
        assert!(
            entries
                .iter()
                .all(|entry| entry["frontmatter"]["name"] != "theirs")
        );
        for (scope, slug) in [("workspace", "shared"), ("personal", "mine")] {
            let location = if scope == "personal" {
                f.scope.organization_id
            } else {
                f.scope.workspace_id
            };
            let prefix = format!("skill://{scope}/{location}/{slug}");
            let uri = format!("{prefix}/SKILL.md");
            let entry = entries.iter().find(|entry| entry["uri"] == uri).unwrap();
            let binary_uri = format!("{prefix}/references/kit%20%231.bin");
            let binary = entry["resources"]
                .as_array()
                .unwrap()
                .iter()
                .find(|file| file["uri"] == binary_uri)
                .unwrap();
            assert_eq!(binary["size"], 2);
            assert_eq!(
                binary["digest"],
                "sha256:06eb7d6a69ee19e5fbdf749018d3d2abfa04bcbd1365db312eb86dc7169389b8"
            );
            let get = native(&f, &human, "skills/get", json!({"uri":uri})).await;
            assert_eq!(&get["result"]["skill"], entry);
            assert_eq!(entry["frontmatter"]["metadata"]["version"], "1");
            let resource = native(&f, &human, "resources/read", json!({"uri":uri})).await;
            assert_eq!(
                resource["result"]["contents"][0]["text"],
                package(slug)[0]["content"]
            );
            let resource = native(
                &f,
                &human,
                "resources/read",
                json!({"uri":format!("{prefix}/references/kit%20%231.bin")}),
            )
            .await;
            assert_eq!(resource["result"]["contents"][0]["blob"], "AP8=");
            let get = native(&f, &agent.credential, "skills/get", json!({"uri":uri})).await;
            assert_eq!(get["result"].is_object(), scope == "workspace", "{get}");
        }
        let listed = native(&f, &agent.credential, "skills/list", json!({})).await;
        assert!(
            listed["result"]["skills"]
                .as_array()
                .unwrap()
                .iter()
                .all(|entry| !entry["uri"]
                    .as_str()
                    .unwrap()
                    .starts_with("skill://personal/"))
        );
        let old_uri = format!("skill://personal/{}/mine/SKILL.md", f.scope.workspace_id);
        let wrong_locator = native(&f, &human, "resources/read", json!({"uri":old_uri})).await;
        assert!(wrong_locator["error"].is_object());
        let uri = format!("skill://personal/{}/mine/SKILL.md", f.scope.organization_id);
        let denied = native(&f, &agent.credential, "resources/read", json!({"uri":uri})).await;
        assert!(denied["error"].is_object());
    })
    .await
    .expect("Skill reads must not wait for the Workspace row lock");
    lock.rollback().await.unwrap();
    sqlx::query(
        "UPDATE workspace_machines SET detached_at = clock_timestamp() WHERE machine_id = $1",
    )
    .bind(machine_id)
    .execute(&f.pool)
    .await
    .unwrap();
    machine(&f, &daemon, "", S::NOT_FOUND).await;
}

#[tokio::test]
async fn native_skill_pagination_keeps_manifest_entries_in_uri_order() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    for index in 0..49 {
        let scope = if index % 2 == 0 {
            "workspace"
        } else {
            "personal"
        };
        create(&f, &owner, scope, &format!("package-{index:02}")).await;
    }
    let token = pat(&f, &owner).await;
    let first = native(&f, &token, "skills/list", json!({})).await;
    let first = &first["result"];
    assert_eq!(first["skills"].as_array().unwrap().len(), 50);
    let cursor = first["nextCursor"].as_str().unwrap();
    let second = native(&f, &token, "skills/list", json!({"cursor":cursor})).await;
    let second = &second["result"];
    assert_eq!(second["skills"].as_array().unwrap().len(), 1);
    assert!(second.get("nextCursor").is_none());
    let last = &second["skills"][0];
    let previous = &first["skills"][49];
    assert!(last["uri"].as_str().unwrap() > previous["uri"].as_str().unwrap());
    assert_eq!(last["frontmatter"]["name"], "package-48");
    assert_eq!(last["resources"].as_array().unwrap().len(), 3);
    let fetched = native(&f, &token, "skills/get", json!({"uri":last["uri"]})).await;
    assert_eq!(&fetched["result"]["skill"], last);
}

#[tokio::test]
async fn read_skill_tool_returns_large_escaped_content_within_the_mcp_limit() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use owlspace_types::skills::{MAX_SKILL_FILE_BYTES, MAX_SKILL_PACKAGE_BYTES};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    let content = "\u{1}".repeat(MAX_SKILL_FILE_BYTES);
    let manifest = "---\nname: large\ndescription: Skill with a large file\n---\n# Large";
    let mut files = vec![json!({"path":"SKILL.md", "content":manifest})];
    let mut remaining = MAX_SKILL_PACKAGE_BYTES - manifest.len();
    while remaining > 0 {
        let len = remaining.min(MAX_SKILL_FILE_BYTES);
        files.push(json!({
            "path": format!("large-{}.txt", files.len()),
            "content": STANDARD.encode(&content.as_bytes()[..len]),
            "encoding": "base64",
        }));
        remaining -= len;
    }
    let response = call(
        &f.app,
        Method::POST,
        &format!("{}/skills", root(&f, BROWSER)),
        json!({"scope":"organization","files":files}),
        Some(&owner),
    )
    .await;
    assert_eq!(response.status(), S::CREATED);
    let body = to_bytes(response.into_body(), 16 * 1024 * 1024)
        .await
        .unwrap();
    let detail: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(detail["total_bytes"], MAX_SKILL_PACKAGE_BYTES);
    assert_eq!(detail["files"][0]["encoding"], "utf8");
    assert_eq!(detail["files"][1]["encoding"], "base64");
    let token = pat(&f, &owner).await;
    let response = tool(
        &f,
        &token,
        ("call_read_tool", "skills.read_skill"),
        json!({"scope":"organization","slug":"large","path":"large-1.txt"}),
    )
    .await;
    let result = success(&response);
    assert_eq!(result["encoding"], "base64");
    let bytes = STANDARD
        .decode(result["content"].as_str().unwrap())
        .unwrap();
    assert!(bytes == content.as_bytes());
}

#[tokio::test]
async fn list_skill_tool_pages_an_over_quota_catalog_by_count_and_bytes() {
    const PERSONAL_PACKAGES: i32 = 570;
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    for scope in ["organization", "workspace"] {
        create(&f, &owner, scope, "package-0000").await;
    }
    // A migration may retain distinct packages from multiple legacy Workspaces.
    let long_description = "🦉".repeat(1024);
    assert!((PERSONAL_PACKAGES as usize - 50) * long_description.len() > 2 * 1024 * 1024);
    sqlx::query("INSERT INTO skills (organization_id,id,scope,owner_account_id,slug,description,digest,total_bytes,file_count)
        SELECT $1,gen_random_uuid(),'personal',$2,'package-' || lpad(n::text,4,'0'),
               CASE WHEN n < 50 THEN 'Short description' ELSE $4 END,repeat('0',64),0,1
        FROM generate_series(0,$3-1) n")
        .bind(f.scope.organization_id).bind(f.owner).bind(PERSONAL_PACKAGES).bind(long_description)
        .execute(&f.pool).await.unwrap();
    let token = pat(&f, &owner).await;
    let reply = tool(
        &f,
        &token,
        ("call_read_tool", "skills.list_skills"),
        json!({"limit":1}),
    )
    .await;
    let first = success(&reply);
    assert_eq!(first["items"].as_array().unwrap().len(), 1);
    assert_eq!(first["items"][0]["scope"], "workspace");
    let cursor = first["next_cursor"].as_str().unwrap();
    let reply = tool(
        &f,
        &token,
        ("call_read_tool", "skills.list_skills"),
        json!({"limit":2,"cursor":cursor}),
    )
    .await;
    assert_eq!(
        slugs(&success(&reply)["items"]),
        ["package-0000", "package-0001"]
    );
    let (other, _) = member(&f, "catalog-cursor@example.test").await;
    let other_token = pat(&f, &other).await;
    for (credential, args) in [
        (&token, json!({"scope":"personal","cursor":cursor})),
        (&other_token, json!({"cursor":cursor})),
        (&token, json!({"limit":0})),
        (&token, json!({"limit":51})),
    ] {
        let reply = tool(
            &f,
            credential,
            ("call_read_tool", "skills.list_skills"),
            args,
        )
        .await;
        assert_eq!(reply["error"]["code"], -32602, "{reply}");
    }

    let mut cursor = None;
    let mut found = Vec::new();
    let mut byte_limited = false;
    for _ in 0..PERSONAL_PACKAGES {
        let reply = tool(
            &f,
            &token,
            ("call_read_tool", "skills.list_skills"),
            json!({"cursor":cursor}),
        )
        .await;
        let result = success(&reply);
        let items = result["items"].as_array().unwrap();
        assert!(!items.is_empty() && items.len() <= 50);
        assert!(serde_json::to_vec(items).unwrap().len() <= 128 * 1024);
        if cursor.is_none() {
            assert_eq!(items.len(), 50);
        }
        found.extend(items.iter().map(|item| {
            (
                item["scope"].as_str().unwrap().to_owned(),
                item["slug"].as_str().unwrap().to_owned(),
            )
        }));
        cursor = result["next_cursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
        byte_limited |= items.len() < 50;
    }
    assert!(cursor.is_none() && byte_limited);
    let expected: Vec<_> = std::iter::once(("workspace".into(), "package-0000".into()))
        .chain((0..PERSONAL_PACKAGES).map(|n| ("personal".into(), format!("package-{n:04}"))))
        .chain(std::iter::once((
            "organization".into(),
            "package-0000".into(),
        )))
        .collect();
    assert_eq!(found, expected);
}

pub(super) async fn seed_claim_catalog(f: &Fixture, actor: &Browser) {
    create(f, actor, "workspace", "shared").await;
    create(f, actor, "personal", "mine").await;
}

pub(super) async fn assert_claim_visibility(
    f: &Fixture,
    token: &str,
    id: Uuid,
    context: &Value,
    eligible: bool,
) {
    let expected: &[&str] = if eligible {
        &["shared", "mine"]
    } else {
        &["shared"]
    };
    assert_eq!(slugs(&context["skills"]), expected);
    for item in context["skills"].as_array().unwrap() {
        assert_eq!(item["description"], "Useful instructions");
        assert_eq!(item["digest"].as_str().unwrap().len(), 64);
        assert_eq!(item.as_object().unwrap().len(), 4);
    }
    let read = machine(f, token, &format!("?delivery_id={id}"), S::OK).await;
    assert_eq!(slugs(&read["items"]), expected);
    if eligible {
        let skill_id = read["items"][1]["id"].as_str().unwrap();
        let detail = machine(f, token, &format!("/{skill_id}?delivery_id={id}"), S::OK).await;
        assert_eq!(detail["scope"], "personal");
    }
    let list = tool(
        f,
        token,
        ("call_read_tool", "skills.list_skills"),
        json!({"delivery_id":id}),
    )
    .await;
    assert_eq!(slugs(&success(&list)["items"]), expected);
    assert!(success(&list)["next_cursor"].is_null());
    for (name, args) in [
        (
            ("call_read_tool", "skills.list_skills"),
            json!({"scope":"personal","delivery_id":id}),
        ),
        (
            ("call_read_tool", "skills.read_skill"),
            json!({"scope":"personal","delivery_id":id,"slug":"mine"}),
        ),
    ] {
        let reply = tool(f, token, name, args).await;
        if eligible {
            success(&reply);
        } else {
            assert!(
                reply["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("delivery_id"),
                "{reply}"
            );
        }
    }
}

pub(super) async fn expand_claim_catalog(f: &Fixture) {
    sqlx::query("INSERT INTO skills (organization_id,workspace_id,id,scope,owner_account_id,slug,description,digest,total_bytes,file_count)
        SELECT organization_id,workspace_id,gen_random_uuid(),scope,owner_account_id,scope || '-extra-' || n,description,digest,total_bytes,file_count
        FROM skills CROSS JOIN generate_series(1,59) n WHERE organization_id=$1
        AND ((scope='workspace' AND workspace_id=$2) OR (scope='personal' AND owner_account_id=$3))")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(f.owner).execute(&f.pool).await.unwrap();
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // One fixture exercises CRUD, Machine reads, and SEP-2640.
async fn organization_skill_and_personal_skill_are_visible_across_workspaces_with_distinct_authority()
 {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool).await;
    let owner = owner(&f).await;
    let (member, _) = member(&f, "tier-skill-writer@example.test").await;
    let org = format!(
        "{}/organizations/{}",
        crate::common::auth::BROWSER,
        f.scope.organization_id
    );
    let second = Uuid::new_v4();
    sqlx::query("INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'Second')")
        .bind(f.scope.organization_id)
        .bind(second)
        .execute(&f.pool)
        .await
        .unwrap();
    let attempts = json!({"scope":"organization","files":package("same")});
    expect(
        call(
            &f.app,
            Method::POST,
            &format!("{org}/skills"),
            attempts.clone(),
            Some(&member),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let shared = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{org}/skills"),
            attempts,
            Some(&owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    let duplicate = browser(
        &f,
        &owner,
        Method::POST,
        "/skills",
        json!({"scope":"organization","files":package("same")}),
        S::CONFLICT,
    )
    .await;
    assert_eq!(duplicate["code"], "skill_slug_exists");
    let shared_id = shared["id"].as_str().unwrap();
    let private = create(&f, &member, "personal", "same").await;
    create(&f, &member, "workspace", "same").await;
    let list = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{org}/workspaces/{second}/skills"),
            Value::Null,
            Some(&member),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(list["items"].as_array().unwrap().len(), 2);
    assert!(
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == private["id"])
    );
    let path = format!("{org}/skills/{shared_id}");
    let update = json!({"files":package("same"),"expected_revision":1});
    expect(
        call(&f.app, Method::PUT, &path, update.clone(), Some(&member)).await,
        S::FORBIDDEN,
    )
    .await;
    let updated = expect(
        call(&f.app, Method::PUT, &path, update, Some(&owner)).await,
        S::OK,
    )
    .await;
    assert_eq!(updated["revision"], 2);
    let agent = f.agent(DeliveryPurpose::Attention).await;
    let listed = machine(&f, &agent.credential, "?scope=organization", S::OK).await;
    assert_eq!(listed["items"][0]["id"], shared["id"]);
    let uri = format!(
        "skill://organization/{}/same/SKILL.md",
        f.scope.organization_id
    );
    let list = native(&f, &agent.credential, "skills/list", json!({})).await;
    assert!(
        list["result"]["skills"]
            .as_array()
            .unwrap()
            .iter()
            .any(|skill| skill["uri"] == uri)
    );
    let skill = native(&f, &agent.credential, "skills/get", json!({"uri":uri})).await;
    assert_eq!(skill["result"]["skill"]["uri"], uri);
    expect(
        call(&f.app, Method::DELETE, &path, Value::Null, Some(&member)).await,
        S::FORBIDDEN,
    )
    .await;
    expect(
        call(&f.app, Method::DELETE, &path, Value::Null, Some(&owner)).await,
        S::NO_CONTENT,
    )
    .await;
}
