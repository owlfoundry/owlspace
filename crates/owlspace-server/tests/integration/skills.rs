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
    common::auth::{Browser, expect},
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
        let mcp = tool(&f, &human, "list_skills", json!({})).await;
        assert_eq!(slugs(&success(&mcp)["items"]), ["shared", "mine"]);
        let mcp = tool(&f, &agent.credential, "list_skills", json!({})).await;
        assert_eq!(slugs(&success(&mcp)["items"]), ["shared"]);
        for (scope, slug) in [("workspace", "shared"), ("personal", "mine")] {
            let body = tool(&f, &human, "read_skill", json!({"scope":scope,"slug":slug})).await;
            assert_eq!(success(&body)["path"], "SKILL.md");
            assert_eq!(
                success(&body)["files"],
                json!(["SKILL.md", "references/kit #1.bin", "references/notes.md"])
            );
            let bin = tool(
                &f,
                &human,
                "read_skill",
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
            let prefix = format!("skill://{scope}/{}/{slug}", f.scope.workspace_id);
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
        let uri = format!("skill://personal/{}/mine/SKILL.md", f.scope.workspace_id);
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
    let list = tool(f, token, "list_skills", json!({"delivery_id":id})).await;
    assert_eq!(slugs(&success(&list)["items"]), expected);
    for (name, args) in [
        ("list_skills", json!({"scope":"personal","delivery_id":id})),
        (
            "read_skill",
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
        SELECT organization_id,workspace_id,gen_random_uuid(),scope,owner_account_id,'extra-' || n,description,digest,total_bytes,file_count
        FROM skills CROSS JOIN generate_series(1,59) n WHERE (organization_id,workspace_id)=($1,$2)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).execute(&f.pool).await.unwrap();
}
