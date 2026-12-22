#![cfg(unix)]

#[path = "fixtures/process.rs"]
mod process;
#[path = "fixtures/profiles.rs"]
mod profiles;

use std::{
    fs,
    os::unix::fs::symlink,
    process::Output,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{StatusCode, header},
    response::{IntoResponse as _, Response},
};
use owlspace_cli::state::StateHome;
use serde_json::{Value, json};
use tokio::{net::TcpListener, process::Command, task::JoinHandle};
use uuid::Uuid;

const TOKEN: &str = "owls_agent_cli_fixture";
const BASE: &str = "/api/test/pages";
const SHARE: &str = "https://pages.example.test/demo#fixture-passphrase";
type CallLog = Arc<Mutex<Vec<(String, String, Value)>>>;

struct Fixture {
    root: tempfile::TempDir,
    org: Uuid,
    workspace: Uuid,
    calls: CallLog,
    server: JoinHandle<()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Fixture {
    async fn start(capability: Option<&'static str>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}/", listener.local_addr().unwrap());
        let calls = Arc::new(Mutex::new(Vec::new()));
        let stub = Stub {
            capability,
            calls: calls.clone(),
        };
        let server = tokio::spawn(async move {
            axum::serve(listener, Router::new().fallback(reply).with_state(stub))
                .await
                .unwrap();
        });
        // StateHome rejects symlink ancestors, including macOS's /var alias.
        let root = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
        let home = StateHome::open(root.path().join("state")).unwrap();
        let org = Uuid::new_v4();
        profiles::seed(&home, "test", &origin, org, Uuid::new_v4());
        Self {
            root,
            org,
            workspace: Uuid::new_v4(),
            calls,
            server,
        }
    }

    async fn page(&self, args: &[&str]) -> Output {
        self.page_with(args, None, true).await
    }

    async fn page_with(&self, args: &[&str], input: Option<&[u8]>, json: bool) -> Output {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_owlspace"));
        cli.env("OWLSPACE_HOME", self.root.path().join("state"))
            .env("TEST_AGENT", TOKEN)
            .args([
                "--profile",
                "test",
                "--workspace",
                &self.workspace.to_string(),
                "--agent",
                &Uuid::new_v4().to_string(),
                "--non-interactive",
            ]);
        if !args.contains(&"--agent-secret-stdin") {
            cli.args(["--agent-secret-env", "TEST_AGENT"]);
        }
        if json {
            cli.arg("--json");
        }
        cli.arg("page").args(args);
        process::collect(cli, Duration::from_secs(15), input)
            .await
            .unwrap()
    }
}

#[derive(Clone)]
struct Stub {
    capability: Option<&'static str>,
    calls: CallLog,
}

async fn reply(State(stub): State<Stub>, request: Request<Body>) -> Response {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path().to_owned();
    let method = parts.method.to_string();
    let bytes = to_bytes(body, 64 * 1024).await.unwrap();
    let input =
        serde_json::from_slice(&bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)));
    stub.calls
        .lock()
        .unwrap()
        .push((method.clone(), path.clone(), input.clone()));
    let ok = |payload: Value| (StatusCode::OK, Json(payload)).into_response();
    if path == "/api/machine/capabilities" {
        let caps = stub
            .capability
            .map(|base| json!({"id":"hosted_pages","base_path":base}));
        return ok(
            json!({"tenancy_mode":"single_organization","auth_local_password":true,"auth_owlauth":false,"api_capabilities":caps.into_iter().collect::<Vec<_>>()}),
        );
    }
    assert_eq!(
        parts.headers[header::AUTHORIZATION],
        format!("Bearer {TOKEN}")
    );
    if path == BASE {
        assert!(parts.uri.query().unwrap().contains("limit=1"));
        return ok(json!({"items":[],"next_cursor":null,"limits":{
            "ttl_options":[{"preset":"7d","seconds":604_800,"allowed":true}],
            "counts":{"public":{"current":0,"limit":5},"private":{"current":0,"limit":5},"publishes_last_hour":{"current":0,"limit":20}},
            "max_page_files":1000,"max_file_size_bytes":1_048_576,"can_publish":{"public":true,"private":true}
        }}));
    }
    if path.ends_with("/space-files/upload-intents") {
        let id = Uuid::new_v4();
        return (StatusCode::CREATED, Json(json!({"intent_id":id,"expires_at":"2026-01-01T01:00:00Z","upload":{"kind":"local","url":format!("{path}/{id}/content")}}))).into_response();
    }
    if path.contains("/space-files/upload-intents/") {
        return if method == "PUT" {
            StatusCode::NO_CONTENT.into_response()
        } else {
            ok(
                json!({"path_id":Uuid::new_v4(),"version_id":Uuid::new_v4(),"size_bytes":1,"sha256":"0".repeat(64),"content_type":"text/plain"}),
            )
        };
    }
    let payload = match path.strip_prefix(BASE) {
        Some("/publish") if input["slug"] == "uncertain" => {
            return (StatusCode::BAD_GATEWAY, "response lost after admission").into_response();
        }
        Some("/publish") => {
            json!({"status":"processing","request_key":input["request_key"],"staged_files":1,"total_files":2})
        }
        Some("/publish/resume") => {
            json!({"status":"projecting","request_key":input["request_key"],"generated_access":{"passphrase":"fixture-passphrase","share_url":SHARE},"page":fixture_page(&input)})
        }
        Some("/unpublish") => {
            return ok(
                json!({"unpublished_ids":input["page_ids"],"already_inactive_ids":[],"pending_projection_ids":[]}),
            );
        }
        _ if method == "PATCH" && path.starts_with(BASE) => {
            return ok(json!({"status":"updated","page": fixture_page(&input)}));
        }
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    (StatusCode::ACCEPTED, Json(payload)).into_response()
}

fn fixture_page(input: &Value) -> Value {
    json!({
        "page_id":Uuid::new_v4(),"slug":"demo","url":"https://pages.example.test/demo","source_space_path":format!("space://{}/demo",input["workspace_id"].as_str().unwrap()),"kind":"website","visibility":"private","spa_fallback":false,"ttl_preset":"7d","expires_at":null,"first_published_at":"2026-01-01T00:00:00Z","last_published_at":"2026-01-01T00:00:00Z","total_bytes":9,"file_count":2,"revision":1,"status":"projecting"
    })
}

#[tokio::test]
async fn page_publish_discovers_before_reading_or_uploading_and_rejects_symlinks() {
    for (capability, code) in [
        (None, "capability_unavailable"),
        (Some("//elsewhere.example/api"), "request_failed"),
    ] {
        let f = Fixture::start(capability).await;
        let missing = f.root.path().join("missing.md");
        let output = f.page(&["publish", missing.to_str().unwrap()]).await;
        assert!(!output.status.success());
        let out = String::from_utf8(output.stdout).unwrap();
        assert!(out.contains(code), "{out}");
        let calls = f.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1, "/api/machine/capabilities");
    }
    let f = Fixture::start(Some(BASE)).await;
    let source = f.root.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("index.html"), "hello").unwrap();
    let nested = source.join("nested");
    fs::create_dir(&nested).unwrap();
    symlink(source.join("index.html"), nested.join("link")).unwrap();
    let top = f.root.path().join("top.md");
    symlink(source.join("index.html"), &top).unwrap();
    for path in [top, source] {
        let output = f.page(&["publish", path.to_str().unwrap()]).await;
        assert!(!output.status.success());
        let out = String::from_utf8(output.stdout).unwrap();
        assert!(out.contains("page_source_symlink"), "{out}");
    }
    let calls = f.calls.lock().unwrap();
    assert_eq!(
        calls.iter().map(|call| call.1.as_str()).collect::<Vec<_>>(),
        [
            "/api/machine/capabilities",
            BASE,
            "/api/machine/capabilities",
            BASE
        ]
    );
}

#[tokio::test]
async fn page_publish_uploads_exact_manifest_then_resumes_with_key_and_prints_projecting_access_once()
 {
    let f = Fixture::start(Some("/api/test/pages/")).await;
    let source = f.root.path().join("website");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("index.html"), "home").unwrap();
    fs::write(source.join("assets #.css"), "style").unwrap();
    let output = f
        .page_with(
            &[
                "publish",
                source.to_str().unwrap(),
                "--visibility",
                "private",
                "--password-stdin",
            ],
            Some(b"input password\n"),
            true,
        )
        .await;
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("projecting"));
    assert_eq!(stdout.matches(SHARE).count(), 1);
    assert!(!stdout.contains("input password"));
    assert!(!stderr.contains("fixture-passphrase"));
    let calls = f.calls.lock().unwrap();
    assert_eq!(calls.len(), 10);
    assert_eq!(calls[0].1, "/api/machine/capabilities");
    assert_eq!(calls[1].1, BASE);
    let publish = &calls[8].2;
    let key = publish["request_key"].as_str().unwrap();
    let root = format!("space://{}/pages/{key}", f.workspace);
    let paths = [
        format!("{root}/assets%20%23.css"),
        format!("{root}/index.html"),
    ];
    assert_eq!(publish["source_space_path"], root);
    assert_eq!(publish["source_space_paths"], json!(paths));
    assert_eq!(publish["kind"], "website");
    assert_eq!(publish["password"], "input password");
    for (index, expected) in paths.iter().enumerate() {
        let i = 2 + index * 3;
        assert!(calls[i].1.ends_with("/upload-intents"));
        assert_eq!(calls[i].2["path"], *expected);
        assert_eq!(calls[i + 1].0, "PUT");
        assert_eq!(calls[i + 1].2, ["style", "home"][index]);
        assert!(calls[i + 2].1.ends_with("/publish"));
    }
    assert_eq!(calls[8].1, format!("{BASE}/publish"));
    assert_eq!(calls[9].1, format!("{BASE}/publish/resume"));
    assert_eq!(
        calls[9].2,
        json!({"organization_id":f.org,"workspace_id":f.workspace,"request_key":key})
    );
}

#[tokio::test]
async fn page_unpublish_splits_fifty_one_ids_into_workspace_batches() {
    let f = Fixture::start(Some(BASE)).await;
    let ids = (0..51)
        .map(|_| Uuid::new_v4().to_string())
        .collect::<Vec<_>>();
    let args = std::iter::once("unpublish")
        .chain(ids.iter().map(String::as_str))
        .collect::<Vec<_>>();
    let output = f.page(&args).await;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let calls = f.calls.lock().unwrap();
    assert_eq!(calls.len(), 3);
    for (call, ids) in calls[1..].iter().zip(ids.chunks(50)) {
        assert_eq!(call.1, format!("{BASE}/unpublish"));
        assert_eq!(
            call.2,
            json!({"organization_id":f.org,"workspace_id":f.workspace,"page_ids":ids})
        );
    }
}

#[tokio::test]
async fn page_publish_reports_runnable_resume_command_on_uncertain_plain_output() {
    let f = Fixture::start(Some(BASE)).await;
    let source = format!("space://{}/index.html", f.workspace);
    let output = f
        .page_with(&["publish", &source, "--slug", "uncertain"], None, false)
        .await;
    assert!(!output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let key = f.calls.lock().unwrap().last().unwrap().2["request_key"]
        .as_str()
        .unwrap()
        .to_owned();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains(&format!("Request key: {key}")), "{stderr}");
    let command = stderr
        .lines()
        .find_map(|line| line.strip_prefix("Resume with: "))
        .unwrap();
    let mut words = command.split_ascii_whitespace();
    assert_eq!(words.next(), Some("owlspace"));
    let mut cli = Command::new(env!("CARGO_BIN_EXE_owlspace"));
    cli.env("OWLSPACE_HOME", f.root.path().join("state"))
        .env("TEST_AGENT", TOKEN)
        .args(words);
    let resumed = process::collect(cli, Duration::from_secs(15), None)
        .await
        .unwrap();
    let out = String::from_utf8(resumed.stdout).unwrap();
    assert!(
        resumed.status.success(),
        "{out}\n{}",
        String::from_utf8_lossy(&resumed.stderr)
    );
    assert_eq!(out.matches(SHARE).count(), 1);
    let calls = f.calls.lock().unwrap();
    assert_eq!(
        calls
            .iter()
            .filter(|call| call.1 == format!("{BASE}/publish"))
            .count(),
        1
    );
    assert_eq!(calls.last().unwrap().1, format!("{BASE}/publish/resume"));
    assert_eq!(
        calls.last().unwrap().2,
        json!({"organization_id":f.org,"workspace_id":f.workspace,"request_key":key})
    );
}

#[tokio::test]
async fn page_configure_takes_password_from_stdin_and_reuses_explicit_key() {
    let f = Fixture::start(Some(BASE)).await;
    let page = Uuid::new_v4().to_string();
    let key = Uuid::new_v4().to_string();
    let args = [
        "configure",
        &page,
        "--request-key",
        &key,
        "--password-stdin",
    ];
    let blank = f.page_with(&args, Some(b" \t\n"), true).await;
    assert!(!blank.status.success());
    assert!(String::from_utf8_lossy(&blank.stdout).contains("invalid_secret_input"));
    for _ in 0..2 {
        let output = f.page_with(&args, Some(b"other passphrase\n"), true).await;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!String::from_utf8_lossy(&output.stdout).contains("other passphrase"));
    }
    let conflict = f
        .page(&[
            "configure",
            &page,
            "--password-stdin",
            "--agent-secret-stdin",
        ])
        .await;
    assert!(!conflict.status.success());
    let stderr = String::from_utf8_lossy(&conflict.stderr);
    assert!(stderr.contains("ArgumentConflict"), "{stderr}");
    let calls = f.calls.lock().unwrap();
    let patches = calls
        .iter()
        .filter(|call| call.0 == "PATCH")
        .collect::<Vec<_>>();
    assert_eq!(patches.len(), 2);
    assert_eq!(patches[0].2, patches[1].2);
    assert_eq!(patches[0].2["request_key"], key);
    assert_eq!(patches[0].2["password"], "other passphrase");
}
