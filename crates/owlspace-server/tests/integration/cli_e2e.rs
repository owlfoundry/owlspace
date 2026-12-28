//! Exercise the installed BSD CLI over the real combined HTTP/WS adapter and PostgreSQL.

#[cfg(unix)]
mod daemon;

#[cfg(unix)]
use std::io::Write as _;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    body::Body,
    extract::{Request, State},
    http::{Method, StatusCode},
    middleware::{self, Next},
    response::Response,
};
use owlspace_client::{
    AgentCredential, MachineCredential, OwlSpaceClient, ScopedPat, WorkspaceClient,
};
use owlspace_server::config::PayloadStorage;
use owlspace_types::auth::PatMetadata;
use serde_json::{Value, json};
use tokio::{net::TcpListener, process::Command, task::JoinHandle};
use uuid::Uuid;

use crate::{
    common::{
        self,
        auth::{BROWSER, Browser, PASSWORD, call, expect, login},
    },
    kanban::{self, Fixture},
};

const ALIAS: &str = "cli-e2e";
const IO_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) struct Running(JoinHandle<()>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) async fn serve(router: Router) -> (String, Running) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async { axum::serve(listener, router).await.unwrap() });
    (url, Running(task))
}

fn cli_binary() -> Option<PathBuf> {
    if let Some(path) = env::var_os("OWLSPACE_CLI_BIN").map(PathBuf::from) {
        assert!(
            path.is_file(),
            "OWLSPACE_CLI_BIN does not point to a built CLI"
        );
        return Some(path);
    }
    let test = env::current_exe().unwrap();
    let name = format!("owlspace{}", env::consts::EXE_SUFFIX);
    // Cargo can place the integration executable in deps/ or an internal build/out/.
    let path = test
        .ancestors()
        .skip(1)
        .take(7)
        .filter(|ancestor| ancestor.join(".cargo-lock").is_file() || ancestor.join("deps").is_dir())
        .map(|profile| profile.join(&name))
        .find(|path| path.is_file());
    if path.is_none() {
        assert!(
            env::var_os("OWLSPACE_TEST_POSTGRES_URL").is_none() && !common::docker_required(),
            "CLI E2E requires a compiled owlspace binary; set OWLSPACE_CLI_BIN or use make test-pg"
        );
        eprintln!("skipping CLI E2E without a built owlspace binary; use make test-pg");
    }
    path
}

struct Cli {
    binary: PathBuf,
    home: PathBuf,
    workspace: Uuid,
}

impl Cli {
    fn fixture_path(&self) -> Option<PathBuf> {
        let bin = self.home.parent()?.join("fixture-bin");
        bin.is_dir().then_some(bin)
    }

    async fn run(&self, args: &[&str], stdin: Option<&str>, expected_exit: i32) -> Value {
        let mut command = Command::new(&self.binary);
        if let Some(bin) = self.fixture_path() {
            command.env("PATH", bin);
        }
        command
            .env("OWLSPACE_HOME", &self.home)
            .args(["--json", "--non-interactive"])
            .args(args);
        let input = stdin.map(|secret| format!("{secret}\n"));
        let output = crate::process::collect(
            command,
            Duration::from_secs(30),
            input.as_deref().map(str::as_bytes),
        )
        .await
        .expect("run CLI command");
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        let secret_prefixes = [
            "owls_machine_",
            "owls_agent_",
            "owls_pat_",
            "owls_enroll_",
            "owls_setup_",
            "owls_aconn_",
        ];
        for prefix in secret_prefixes {
            assert!(
                !stdout.contains(prefix) && !stderr.contains(prefix),
                "CLI exposed credential material"
            );
        }
        if let Some(secret) = stdin {
            assert!(
                !stdout.contains(secret) && !stderr.contains(secret),
                "CLI echoed secret input"
            );
        }
        let safe_args: Vec<_> = args
            .iter()
            .map(|arg| {
                if secret_prefixes.iter().any(|prefix| arg.contains(prefix)) {
                    "[REDACTED]"
                } else {
                    arg
                }
            })
            .collect();
        assert_eq!(
            output.status.code(),
            Some(expected_exit),
            "args={safe_args:?}\nstdout={stdout}\nstderr={stderr}"
        );
        let envelope: Value = serde_json::from_str(&stdout)
            .unwrap_or_else(|_| panic!("non-JSON result for {safe_args:?}"));
        assert_eq!(envelope["schema_version"], 1);
        let disposition = match expected_exit {
            0 => "completed",
            1 => "failed",
            2 => "invalid_input",
            3 => "blocked",
            4 => "unknown_commit",
            _ => unreachable!(),
        };
        assert_eq!(envelope["disposition"], disposition);
        envelope
    }

    async fn scoped(&self, args: &[&str], stdin: Option<&str>, exit: i32) -> Value {
        let workspace = self.workspace.to_string();
        let mut all = vec!["--profile", ALIAS, "--workspace", &workspace];
        all.extend_from_slice(args);
        let response = self.run(&all, stdin, exit).await;
        if exit == 0 {
            assert_eq!(response["scope"]["workspace_id"], workspace);
        }
        response
    }

    fn stored_secret(&self, prefix: &str) -> String {
        let credentials = self.home.join("profiles").join(ALIAS).join("credentials");
        fs::read_dir(credentials)
            .unwrap()
            .find_map(|entry| {
                let value: Value =
                    serde_json::from_slice(&fs::read(entry.ok()?.path()).ok()?).ok()?;
                let secret = value["secret"].as_str()?;
                secret.starts_with(prefix).then(|| secret.to_owned())
            })
            .expect("fixture credential was written to the private store")
    }
}

fn enroll_file_args(origin: &str) -> [&str; 7] {
    [
        "enroll",
        origin,
        "--profile",
        ALIAS,
        "--credential-store",
        "file",
        "--token-stdin",
    ]
}

fn uuid(value: &Value) -> Uuid {
    serde_json::from_value(value.clone()).unwrap()
}
fn str_field(value: &Value, field: &str) -> String {
    value[field].as_str().unwrap().to_owned()
}

async fn owner(f: &Fixture) -> Browser {
    let (owner, _) = login(&f.app, "owner@example.test", PASSWORD).await;
    owner
}

async fn enrollment_code(f: &Fixture, owner: &Browser) -> String {
    issue_enrollment(f, owner, None).await
}

async fn issue_enrollment(f: &Fixture, owner: &Browser, recovery: Option<Uuid>) -> String {
    let issue = expect(
        call(
            &f.app,
            Method::POST,
            &format!(
                "{BROWSER}/organizations/{}/machine-enrollments",
                f.scope.organization_id
            ),
            json!({"kind":"local_daemon", "workspace_ids":[f.scope.workspace_id], "recovery_machine_id":recovery}),
            Some(owner),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    str_field(&issue, "code")
}

async fn pat_code(f: &Fixture, owner: &Browser) -> String {
    let issue = expect(call(&f.app, Method::POST, &format!("{BROWSER}/pat-exchange-codes"), json!({
        "organization_id":f.scope.organization_id, "workspaces":[{"workspace_id":f.scope.workspace_id,"scope":"write"}],
        "label":"CLI integration", "surface":"all",
    }), Some(owner)).await, StatusCode::CREATED).await;
    str_field(&issue, "code")
}

async fn register_agent(f: &Fixture, owner: &Browser, machine: Uuid) -> (Uuid, String) {
    let agent = Uuid::new_v4();
    let uri = format!(
        "{BROWSER}/organizations/{}/workspaces/{}/machines/{machine}/agents",
        f.scope.organization_id, f.scope.workspace_id
    );
    let body = expect(
        call(
            &f.app,
            Method::POST,
            &uri,
            json!({"agent_id":agent,"name":"CLI Agent","permissions":["read","write","dispatch"]}),
            Some(owner),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    assert_eq!(body["agent_id"], agent.to_string());
    // The default actor group may dispatch to this Machine. The Agent's own data permissions are separate.
    sqlx::query(
        "INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id)
        SELECT organization_id,workspace_id,id,$1 FROM groups
        WHERE (organization_id,workspace_id,name)=($2,$3,'default') ON CONFLICT DO NOTHING",
    )
    .bind(machine)
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .execute(&f.pool)
    .await
    .unwrap();
    (agent, str_field(&body, "credential"))
}

#[tokio::test]
async fn pg17_cli_business_commands_and_gateway() {
    let Some(binary) = cli_binary() else {
        return;
    };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let scratch = tempfile::tempdir().unwrap();
    let (fixture, _) = kanban::server_fixture(
        url,
        pool,
        Some(PayloadStorage::Local(scratch.path().join("payloads"))),
    )
    .await;
    let canonical_origin: reqwest::Url = common::auth::ORIGIN.parse().unwrap();
    let canonical_host: axum::http::HeaderValue = canonical_origin.authority().parse().unwrap();
    // The test transport binds a random port; preserve the fixture's public MCP authority.
    let (origin, _server) = serve(fixture.app.clone().layer(middleware::from_fn(
        move |mut request: Request, next: Next| {
            let canonical_host = canonical_host.clone();
            async move {
                if request.uri().path() == "/api/mcp" {
                    request
                        .headers_mut()
                        .insert(axum::http::header::HOST, canonical_host);
                }
                next.run(request).await
            }
        },
    )))
    .await;
    let cli = Cli {
        binary,
        home: scratch.path().join("cli-home"),
        workspace: fixture.scope.workspace_id,
    };
    let owner = owner(&fixture).await;
    let (machine_id, pat) = setup_profiles(&cli, &fixture, &owner, &origin).await;
    let deployment = OwlSpaceClient::new(&origin).unwrap();
    let machine_token = cli.stored_secret("owls_machine_");
    let machine = deployment.machine(MachineCredential::new(&machine_token).unwrap());
    let pat_token = cli.stored_secret("owls_pat_");
    let workspace = deployment
        .workspace_pat(
            fixture.scope.organization_id,
            cli.workspace,
            ScopedPat::new(&pat_token, &pat).unwrap(),
        )
        .unwrap();
    let (agent, agent_token) = register_agent(&fixture, &owner, machine_id).await;
    integrate_commands(&cli, agent, &agent_token, &machine_token, &pat_token).await;
    first_contact(&cli, agent, fixture.owner).await;
    runtime_config_commands(&cli, agent).await;
    crate::connectors::create_simple(&fixture, &owner, "personal", "cli-personal").await;
    connector_commands(&cli, agent, &machine_token).await;
    let agent_client = deployment.workspace_agent(
        fixture.scope.organization_id,
        cli.workspace,
        AgentCredential::new(&agent_token).unwrap(),
    );
    project_commands(&cli, &fixture, &owner, machine_id, scratch.path()).await;
    let (board, card) = card_commands(&cli, &fixture, &workspace).await;
    channel_commands(&cli, &workspace, board).await;
    gateway_and_delivery(
        &cli,
        &fixture,
        &machine,
        &workspace,
        &agent_client,
        agent,
        &agent_token,
        card,
    )
    .await;
    identity_isolation(
        &cli,
        &deployment,
        &fixture,
        &machine_token,
        &pat_token,
        agent,
        card,
    )
    .await;
    file_commands(&cli, &workspace, scratch.path(), card).await;
    automation_commands(&cli, scratch.path(), agent).await;
    profile_removal(&cli, &fixture, &owner, &origin).await;
    assert!(
        machine.get_bindings().await.is_ok(),
        "offline removal did not revoke the remote Machine"
    );
    let account_keys = cli.home.join("profiles").join(ALIAS).join("credentials");
    assert_eq!(fs::read_dir(account_keys).unwrap().count(), 0);
}

async fn profile_removal(cli: &Cli, f: &Fixture, owner: &Browser, origin: &str) {
    let profile = cli.home.join("profiles").join(ALIAS);
    let overrides = profile.join("agents.local.toml");
    let edited = fs::read(&overrides).unwrap();
    let ledger = profile.join("ledger.json");
    fs::copy(&overrides, &ledger).unwrap();
    let pending = json!({
        "schema_version":2,
        "workspaces":{(cli.workspace.to_string()):{(Uuid::new_v4().to_string()):{
            "attempts":{"1":{"agent_id":Uuid::new_v4(),"claim_by":"2026-12-12T00:00:00Z","settled":false}},
            "invocation":null
        }}}
    }).to_string();
    for (data, reason, purge) in [
        (pending.as_str(), "profile_recovery_pending", false),
        ("{not valid json", "profile_ledger_unreadable", true),
        (
            r#"{"schema_version":1}"#,
            "profile_ledger_unreadable",
            false,
        ),
    ] {
        fs::write(&ledger, data).unwrap();
        let files = [
            profile.join("profile.toml"),
            overrides.clone(),
            ledger.clone(),
            profile.join("pats.json"),
        ]
        .into_iter()
        .chain(
            fs::read_dir(profile.join("credentials"))
                .unwrap()
                .map(|entry| entry.unwrap().path()),
        )
        .map(|path| {
            let bytes = fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect::<Vec<_>>();
        let mut args = vec!["profile", "remove", ALIAS, "--yes"];
        if purge {
            args.push("--purge-data");
        }
        assert_eq!(
            cli.run(&args, None, 3).await["reason_codes"],
            json!([reason])
        );
        assert!(
            files
                .iter()
                .all(|(path, before)| fs::read(path).is_ok_and(|after| after == *before)),
            "blocked removal changed profile state or credentials"
        );
    }
    fs::write(&ledger, r#"{"schema_version":2,"workspaces":{}}"#).unwrap();
    let removed = cli
        .run(&["profile", "remove", ALIAS, "--yes"], None, 0)
        .await;
    assert_eq!(removed["data"]["remote_revocation"], "not_attempted");
    assert_eq!(removed["data"]["runtime_overrides"], "preserved");
    assert_eq!(fs::read(&overrides).unwrap(), edited);
    assert_eq!(
        cli.run(&["profile", "list"], None, 0).await["data"]["profiles"],
        json!([])
    );
    let code = enrollment_code(f, owner).await;
    cli.run(
        &[
            "enroll",
            origin,
            "--profile",
            ALIAS,
            "--credential-store",
            "file",
            "--token-stdin",
        ],
        Some(&code),
        0,
    )
    .await;
    assert_eq!(fs::read(&overrides).unwrap(), edited);
    let purged = cli
        .run(
            &["profile", "remove", ALIAS, "--yes", "--purge-data"],
            None,
            0,
        )
        .await;
    assert_eq!(purged["data"]["runtime_overrides"], "purged");
    assert!(!overrides.exists());
}

async fn setup_profiles(
    cli: &Cli,
    f: &Fixture,
    owner: &Browser,
    origin: &str,
) -> (Uuid, PatMetadata) {
    let status = cli.run(&["status"], None, 0).await;
    assert_eq!(status["data"]["daemon"]["state"], "not_running");
    assert!(
        !cli.home.exists(),
        "status on an empty home must not create state"
    );
    assert_eq!(
        cli.run(&["health", "--url", origin], None, 0).await["data"]["health"]["status"],
        "ok"
    );
    let code = enrollment_code(f, owner).await;
    let enroll = [
        "enroll",
        origin,
        "--profile",
        ALIAS,
        "--credential-store",
        "file",
        "--machine-name",
        "CLI E2E Machine",
        "--token-stdin",
    ];
    let enrolled = cli.run(&enroll, Some(&code), 0).await;
    let machine = uuid(&enrolled["data"]["machine_id"]);
    assert_eq!(enrolled["scope"]["machine_id"], machine.to_string());
    assert!(
        !cli.home
            .join("profiles")
            .join(ALIAS)
            .join("enrollment.json")
            .exists()
    );
    cli.run(&enroll, Some(&code), 1).await;
    let code = pat_code(f, owner).await;
    let auth = [
        "auth",
        "exchange",
        "--profile",
        ALIAS,
        "--code-stdin",
        "--allow-loopback-http",
    ];
    let mut exchange_args = auth.to_vec();
    if cfg!(any(target_os = "macos", target_os = "windows")) {
        exchange_args.extend(["--credential-store", "file"]);
    } else {
        let mut os_args = auth.to_vec();
        os_args.extend(["--credential-store", "os"]);
        assert_eq!(
            cli.run(&os_args, Some(&code), 3).await["reason_codes"][0],
            "local_state_blocked"
        );
    }
    // A strict OS-store failure must leave the one-time code available to Auto.
    let exchange = cli.run(&exchange_args, Some(&code), 0).await;
    let metadata = serde_json::from_value(exchange["data"]["metadata"].clone()).unwrap();
    let status = cli.run(&["status", "--profile", ALIAS], None, 0).await;
    assert_eq!(status["data"]["credential"]["backend"], "file");
    assert_eq!(status["data"]["daemon"]["state"], "not_running");
    assert_eq!(
        cli.run(&["doctor", "--profile", ALIAS], None, 3).await["data"]["daemon"]["state"],
        "not_running"
    );
    let probe = cli
        .run(&["doctor", "--profile", ALIAS, "--probe"], None, 0)
        .await;
    assert_eq!(probe["data"]["probe"]["bindings"]["state"], "reachable");
    cli.run(&["config", "export", "--profile", ALIAS], None, 0)
        .await;
    cli.run(&["config", "export", "--profile", ALIAS], None, 1)
        .await;
    cli.run(
        &["config", "export", "--profile", ALIAS, "--force"],
        None,
        0,
    )
    .await;
    assert_eq!(
        cli.run(&["config", "show", "--profile", ALIAS], None, 0)
            .await["data"]["agents"],
        json!([])
    );
    let list = cli.run(&["profile", "list"], None, 0).await;
    assert_eq!(list["data"]["profiles"][0]["alias"], ALIAS);
    let bindings = cli
        .run(&["machine", "bindings", "--profile", ALIAS], None, 0)
        .await;
    assert_eq!(
        bindings["data"]["snapshot"]["bindings"][0]["workspace_id"],
        cli.workspace.to_string()
    );
    cli.scoped(&["machine", "instructions"], None, 0).await;
    (machine, metadata)
}

#[derive(Default)]
struct PausedBindings {
    snapshot_ready: tokio::sync::Notify,
    resume: tokio::sync::Notify,
    channel_requests: AtomicUsize,
}

async fn pause_bindings_for_alias_rebind(
    State(pause): State<Arc<PausedBindings>>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if path.ends_with("/channels") {
        pause.channel_requests.fetch_add(1, Ordering::SeqCst);
    }
    let binding_request = path == "/api/machine/bindings";
    let response = next.run(request).await;
    if binding_request {
        pause.snapshot_ready.notify_one();
        tokio::time::timeout(IO_TIMEOUT * 2, pause.resume.notified())
            .await
            .unwrap();
    }
    response
}

#[cfg(unix)]
#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "Exercise enrollment, PAT exchange and local Agent setup in one CLI profile"
)]
async fn pg17_cli_one_line_setup_with_default_profile_and_auto_detected_harness() {
    use std::os::unix::fs::PermissionsExt as _;

    let Some(binary) = cli_binary() else { return };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = kanban::fixture(url, pool).await;
    let owner = owner(&f).await;
    let (origin, _server) = serve(f.app.clone()).await;
    let scratch = tempfile::tempdir().unwrap();
    let cli = Cli {
        binary,
        home: scratch.path().join("owlspace"),
        workspace: f.scope.workspace_id,
    };
    let bin = scratch.path().join("fixture-bin");
    fs::create_dir(&bin).unwrap();
    let claude = bin.join("claude");
    fs::write(&claude, "#!/bin/sh\nprintf '1.2.3\\n'\n").unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();

    let enrollment = enrollment_code(&f, &owner).await;
    let enroll = [
        "enroll",
        &origin,
        "--credential-store",
        "file",
        "--token",
        &enrollment,
    ];
    let machine = uuid(&cli.run(&enroll, None, 0).await["data"]["machine_id"]);
    assert!(cli.home.join("profiles/default/profile.toml").is_file());
    let mut explicit_collision = enroll.to_vec();
    explicit_collision.extend(["--profile", "default"]);
    let conflict = cli.run(&explicit_collision, None, 1).await;
    assert_eq!(conflict["reason_codes"][0], "profile_alias_collision");
    let exchange = pat_code(&f, &owner).await;
    assert!(exchange.starts_with("owls_setup_"));
    cli.run(
        &[
            "auth",
            "exchange",
            "--code",
            &exchange,
            "--credential-store",
            "file",
            "--allow-loopback-http",
        ],
        None,
        0,
    )
    .await;

    let workspace = f.scope.workspace_id;
    let agent = Uuid::new_v4();
    let route = format!(
        "{BROWSER}/organizations/{}/workspaces/{workspace}/machines/{machine}/agents/connect-code",
        f.scope.organization_id
    );
    let issued = expect(
        call(
            &f.app,
            Method::POST,
            &route,
            json!({"agent_id":agent,"name":"One-line CLI","permissions":["read"]}),
            Some(&owner),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let code = str_field(&issued, "code");
    let agent_arg = agent.to_string();
    let workspace_arg = workspace.to_string();
    let wrong = cli
        .run(
            &[
                "integrate",
                "connect",
                "--agent",
                &agent_arg,
                "--workspace",
                &workspace_arg,
                "--token",
                "owls_agent_never_echo_this",
            ],
            None,
            2,
        )
        .await;
    assert_eq!(wrong["reason_codes"][0], "invalid_connect_code");
    let connect = [
        "integrate",
        "connect",
        "--agent",
        &agent_arg,
        "--workspace",
        &workspace_arg,
        "--token",
        &code,
    ];
    let mut preview = connect.to_vec();
    preview.push("--dry-run");
    assert_eq!(
        cli.run(&preview, None, 0).await["data"]["harness"],
        "claude"
    );
    let result = cli.run(&connect, None, 0).await;
    assert_eq!(result["scope"]["profile"], "default");
    assert_eq!(result["data"]["harness"], "claude");
    assert!(
        cli.home
            .join(format!(
                "profiles/default/integrations/{workspace}/{agent}/integrate.json"
            ))
            .is_file()
    );
    let active: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM agent_credentials WHERE agent_id=$1 AND revoked_at IS NULL",
    )
    .bind(agent)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(active, 1);
}

#[tokio::test]
async fn pg17_cli_alias_rebind_never_sends_replacement_pat_to_old_origin() {
    let Some(binary) = cli_binary() else { return };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = kanban::fixture(url, pool).await;
    let owner = owner(&f).await;
    // Two origins over the fixture share a Workspace, so the replacement PAT would pass
    // scope checks if the in-flight command used the replacement credential namespace.
    let pause = Arc::new(PausedBindings::default());
    let (old_origin, _old) = serve(f.app.clone().layer(middleware::from_fn_with_state(
        pause.clone(),
        pause_bindings_for_alias_rebind,
    )))
    .await;
    let (new_origin, _new) = serve(f.app.clone()).await;
    let cli_home = tempfile::tempdir().unwrap();
    let cli = Cli {
        binary,
        home: cli_home.path().join("owlspace"),
        workspace: f.scope.workspace_id,
    };
    let code = enrollment_code(&f, &owner).await;
    cli.run(&enroll_file_args(&old_origin), Some(&code), 0)
        .await;
    let old_machine = cli.stored_secret("owls_machine_");
    let snapshot = OwlSpaceClient::new(&new_origin)
        .unwrap()
        .machine(MachineCredential::new(&old_machine).unwrap())
        .get_bindings()
        .await
        .unwrap();
    let workspace_name = &snapshot.bindings[0].workspace_name;
    let args = [
        "--profile",
        ALIAS,
        "--workspace",
        workspace_name,
        "channel",
        "list",
    ];
    let rebind = async {
        tokio::time::timeout(IO_TIMEOUT, pause.snapshot_ready.notified())
            .await
            .unwrap();
        cli.run(&["profile", "remove", ALIAS, "--yes"], None, 0)
            .await;
        let code = enrollment_code(&f, &owner).await;
        cli.run(&enroll_file_args(&new_origin), Some(&code), 0)
            .await;
        let code = pat_code(&f, &owner).await;
        cli.run(
            &[
                "auth",
                "exchange",
                "--profile",
                ALIAS,
                "--code-stdin",
                "--allow-loopback-http",
                "--credential-store",
                "file",
            ],
            Some(&code),
            0,
        )
        .await;
        cli.scoped(&["channel", "list"], None, 0).await;
        pause.resume.notify_one();
    };
    let (old_result, ()) = tokio::join!(cli.run(&args, None, 3), rebind);
    assert_eq!(old_result["reason_codes"], json!(["local_state_blocked"]));
    assert_eq!(
        pause.channel_requests.load(Ordering::SeqCst),
        0,
        "old origin received a Workspace request"
    );
}

#[derive(Clone)]
struct RedemptionFault {
    attempts: Arc<AtomicUsize>,
    commit_first: bool,
}

async fn drop_first_redemption_response(
    State(fault): State<RedemptionFault>,
    request: Request,
    next: Next,
) -> Response {
    if request.uri().path() != "/api/machine/enrollments/redeem"
        || fault.attempts.fetch_add(1, Ordering::SeqCst) != 0
    {
        return next.run(request).await;
    }
    if fault.commit_first {
        let response = next.run(request).await;
        assert_eq!(response.status(), StatusCode::CREATED);
    }
    // The client cannot know whether the request reached Core before the transport failed.
    let error_stream = futures_util::stream::once(std::future::ready(Err::<axum::body::Bytes, _>(
        std::io::Error::other("simulated connection loss"),
    )));
    Response::builder()
        .status(StatusCode::CREATED)
        .body(Body::from_stream(error_stream))
        .unwrap()
}

#[tokio::test]
async fn pg17_cli_lost_enrollment_response_recovers_existing_machine() {
    let Some(binary) = cli_binary() else {
        return;
    };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = kanban::fixture(url, pool).await;
    let attempts = Arc::new(AtomicUsize::new(0));
    let (origin, _server) = serve(f.app.clone().layer(middleware::from_fn_with_state(
        RedemptionFault {
            attempts: attempts.clone(),
            commit_first: true,
        },
        drop_first_redemption_response,
    )))
    .await;
    let cli_home = tempfile::tempdir().unwrap();
    let cli = Cli {
        binary,
        home: cli_home.path().join("owlspace"),
        workspace: f.scope.workspace_id,
    };
    let owner = owner(&f).await;
    let code = enrollment_code(&f, &owner).await;
    let args = enroll_file_args(&origin);
    let result = cli.run(&args, Some(&code), 4).await;
    let machine = uuid(&result["data"]["machine_id"]);
    assert!(
        result["next_action"]
            .as_str()
            .unwrap()
            .contains("reconcile")
    );
    let journal = cli
        .home
        .join("profiles")
        .join(ALIAS)
        .join("enrollment.json");
    assert!(journal.is_file());
    assert_eq!(
        cli.run(&args, Some(&code), 4).await["data"]["machine_id"],
        machine.to_string()
    );
    cli.run(
        &["enroll", &origin, "--profile", ALIAS, "--recover-local"],
        None,
        4,
    )
    .await;
    let recovery_args = [
        "enroll",
        &origin,
        "--profile",
        ALIAS,
        "--recover-enrollment",
        "--token-stdin",
    ];
    cli.run(&recovery_args, Some(&code), 4).await;
    let ordinary_code = enrollment_code(&f, &owner).await;
    cli.run(&recovery_args, Some(&ordinary_code), 2).await;
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM machines WHERE id=$1")
            .bind(machine)
            .fetch_one(&f.pool)
            .await
            .unwrap(),
        1
    );
    expect(
        call(
            &f.app,
            Method::DELETE,
            &format!(
                "{BROWSER}/organizations/{}/machines/{machine}/credential",
                f.scope.organization_id
            ),
            Value::Null,
            Some(&owner),
        )
        .await,
        StatusCode::NO_CONTENT,
    )
    .await;
    let replacement = issue_enrollment(&f, &owner, Some(machine)).await;
    let result = cli.run(&recovery_args, Some(&replacement), 0).await;
    assert_eq!(result["data"]["machine_id"], machine.to_string());
    let bindings = cli
        .run(&["machine", "bindings", "--profile", ALIAS], None, 0)
        .await;
    assert_eq!(
        bindings["data"]["snapshot"]["machine_id"],
        machine.to_string()
    );
    assert_eq!(
        bindings["data"]["snapshot"]["bindings"][0]["workspace_id"],
        cli.workspace.to_string()
    );
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert!(!journal.exists());
}

#[tokio::test]
async fn pg17_cli_recovers_revoked_enrolled_machine_preserving_profile() {
    let Some(binary) = cli_binary() else { return };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = kanban::fixture(url, pool).await;
    let (origin, _server) = serve(f.app.clone()).await;
    let cli_home = tempfile::tempdir().unwrap();
    let cli = Cli {
        binary,
        home: cli_home.path().join("owlspace"),
        workspace: f.scope.workspace_id,
    };
    let owner = owner(&f).await;

    // Enroll two devices without --profile: first gets `default`, second gets an auto-generated alias.
    let enroll_args = [
        "enroll",
        &origin,
        "--credential-store",
        "file",
        "--token-stdin",
    ];
    let first_code = enrollment_code(&f, &owner).await;
    let first = cli.run(&enroll_args, Some(&first_code), 0).await;
    assert_eq!(first["scope"]["profile"], "default");

    let second_code = enrollment_code(&f, &owner).await;
    let second = cli.run(&enroll_args, Some(&second_code), 0).await;
    let auto_alias = second["scope"]["profile"].as_str().unwrap().to_owned();
    assert_ne!(auto_alias, "default");
    let machine_id = uuid(&second["data"]["machine_id"]);
    let installation_id = second["data"]["installation_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Revoke the second device's credential in Core; bindings fail until recovered.
    let revoke_path = format!(
        "{BROWSER}/organizations/{}/machines/{machine_id}/credential",
        f.scope.organization_id
    );
    expect(
        call(
            &f.app,
            Method::DELETE,
            &revoke_path,
            Value::Null,
            Some(&owner),
        )
        .await,
        StatusCode::NO_CONTENT,
    )
    .await;
    cli.run(&["machine", "bindings", "--profile", &auto_alias], None, 1)
        .await;

    // Wrong explicit --profile is rejected before consuming the recovery code.
    let recovery = issue_enrollment(&f, &owner, Some(machine_id)).await;
    cli.run(
        &[
            "enroll",
            &origin,
            "--profile",
            "default",
            "--recover-enrollment",
            "--token-stdin",
        ],
        Some(&recovery),
        2,
    )
    .await;

    // Omitting --profile auto-matches the non-default alias and preserves machine_id + installation_id.
    let recovered = cli
        .run(
            &["enroll", &origin, "--recover-enrollment", "--token-stdin"],
            Some(&recovery),
            0,
        )
        .await;
    assert_eq!(recovered["scope"]["profile"], auto_alias);
    assert_eq!(recovered["data"]["machine_id"], machine_id.to_string());
    assert_eq!(recovered["data"]["installation_id"], installation_id);

    let bindings = cli
        .run(&["machine", "bindings", "--profile", &auto_alias], None, 0)
        .await;
    assert_eq!(
        bindings["data"]["snapshot"]["machine_id"],
        machine_id.to_string()
    );
    assert_eq!(
        bindings["data"]["snapshot"]["bindings"][0]["workspace_id"],
        cli.workspace.to_string()
    );
}

#[tokio::test]
async fn pg17_cli_discards_confirmed_uncommitted_enrollment() {
    let Some(binary) = cli_binary() else { return };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = kanban::fixture(url, pool).await;
    let attempts = Arc::new(AtomicUsize::new(0));
    let (origin, _server) = serve(f.app.clone().layer(middleware::from_fn_with_state(
        RedemptionFault {
            attempts: attempts.clone(),
            commit_first: false,
        },
        drop_first_redemption_response,
    )))
    .await;
    let cli_home = tempfile::tempdir().unwrap();
    let cli = Cli {
        binary,
        home: cli_home.path().join("owlspace"),
        workspace: f.scope.workspace_id,
    };
    let owner = owner(&f).await;
    let code = enrollment_code(&f, &owner).await;
    let args = enroll_file_args(&origin);
    let failed = cli.run(&args, Some(&code), 4).await;
    assert!(
        failed["next_action"]
            .as_str()
            .unwrap()
            .contains("--discard-pending --yes")
    );
    let pending = uuid(&failed["data"]["machine_id"]);
    let journal = cli
        .home
        .join("profiles")
        .join(ALIAS)
        .join("enrollment.json");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM machines WHERE id=$1")
            .bind(pending)
            .fetch_one(&f.pool)
            .await
            .unwrap(),
        0
    );
    let discard = ["enroll", &origin, "--profile", ALIAS, "--discard-pending"];
    cli.run(&discard, None, 2).await;
    assert!(journal.is_file());
    let mut confirmed = discard.to_vec();
    confirmed.push("--yes");
    let result = cli.run(&confirmed, None, 0).await;
    assert_eq!(result["data"]["discarded_pending"], true);
    assert_eq!(result["data"]["machine_id"], pending.to_string());
    assert!(!journal.exists());
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    let fresh = enrollment_code(&f, &owner).await;
    let enrolled = cli.run(&args, Some(&fresh), 0).await;
    assert_ne!(uuid(&enrolled["data"]["machine_id"]), pending);
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    cli.run(&["machine", "bindings", "--profile", ALIAS], None, 0)
        .await;
}

async fn project_commands(cli: &Cli, f: &Fixture, owner: &Browser, machine: Uuid, scratch: &Path) {
    let root = format!(
        "{BROWSER}/organizations/{}/workspaces/{}",
        f.scope.organization_id, cli.workspace
    );
    let report = format!("{root}/machines/{machine}/project-directories");
    let path = scratch.join("project");
    fs::create_dir(&path).unwrap();
    let path = path.to_str().unwrap();
    cli.scoped(&["project", "add", path, "--name", "cli-project"], None, 0)
        .await;
    let list = cli
        .run(&["project", "list", "--profile", ALIAS], None, 0)
        .await;
    assert_eq!(list["data"][0]["path"], path);
    let dirs = expect(
        call(&f.app, Method::GET, &report, Value::Null, Some(owner)).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(
        dirs["directories"],
        json!([{"name":"cli-project","path":path}])
    );
    let second_dir = scratch.join("second-project");
    fs::create_dir(&second_dir).unwrap();
    let second_path = second_dir.to_str().unwrap();
    cli.scoped(
        &["project", "add", second_path, "--name", "cli-project"],
        None,
        0,
    )
    .await;
    let ambiguous = cli
        .scoped(&["project", "remove", "cli-project"], None, 2)
        .await;
    assert_eq!(ambiguous["reason_codes"], json!(["scope_ambiguous"]));
    cli.scoped(&["project", "remove", second_path], None, 0)
        .await;
    let project = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{root}/projects"),
            json!({"name":"cli-project"}),
            Some(owner),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    let root_id = &project["primary_root_id"];
    let project = project["project_id"].as_str().unwrap();
    expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{root}/projects/{project}/machines/{machine}"),
            json!({"roots":[{"root_id":root_id,"path":path}]}),
            Some(owner),
        )
        .await,
        StatusCode::NO_CONTENT,
    )
    .await;
    cli.scoped(&["project", "remove", project], None, 0).await;
    let dirs = expect(
        call(&f.app, Method::GET, &report, Value::Null, Some(owner)).await,
        StatusCode::OK,
    )
    .await;
    assert_eq!(dirs["directories"], json!([]));
    assert!(
        Path::new(path).is_dir(),
        "project removal must not touch local project data"
    );
}

fn request_file(home: &Path, name: &str, value: &Value) -> PathBuf {
    let path = home.join(name);
    fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
    path
}

async fn create_card(
    cli: &Cli,
    pat: &WorkspaceClient<ScopedPat>,
    board: Uuid,
    category: owlspace_types::kanban::ColumnCategory,
    title: &str,
) -> Value {
    let board = pat.get_board(board).await.unwrap();
    let column = pat
        .list_columns(board.id)
        .await
        .unwrap()
        .into_iter()
        .find(|column| column.category == category && column.is_default_for_category)
        .unwrap();
    let args = [
        "card",
        "create",
        "--board",
        &board.fields.name,
        "--title",
        title,
        "--column",
        &column.id.to_string(),
        "--expected-board-revision",
        &board.revision.to_string(),
        "--expected-column-revision",
        &column.revision.to_string(),
    ];
    cli.scoped(&args, None, 0).await["data"].clone()
}

#[expect(
    clippy::too_many_lines,
    reason = "exercise a single Card's evolving revision through multiple commands"
)]
async fn card_commands(cli: &Cli, f: &Fixture, pat: &WorkspaceClient<ScopedPat>) -> (Uuid, Uuid) {
    use owlspace_types::kanban::ColumnCategory;
    let board_id = f.board("CLI Board").await;
    let created = create_card(cli, pat, board_id, ColumnCategory::Backlog, "Initial Card").await;
    let card = uuid(&created["id"]);
    let number = format!("#{}", created["card_number"]);
    let listed = cli
        .scoped(&["card", "list", "--board", "CLI Board"], None, 0)
        .await;
    assert_eq!(listed["data"][0]["id"], card.to_string());
    let shown = cli.scoped(&["card", "show", &number], None, 0).await;
    assert_eq!(shown["data"]["title"], "Initial Card");
    let edit = request_file(
        &cli.home,
        "card-edit.json",
        &json!({"action":"update","expected_revision":shown["data"]["revision"],"title":"Edited Card"}),
    );
    let args = ["card", "edit", &number, "--request", edit.to_str().unwrap()];
    let edited = cli.scoped(&args, None, 0).await;
    assert_eq!(edited["data"]["title"], "Edited Card");
    let stale = cli.scoped(&args, None, 1).await;
    assert_eq!(stale["reason_codes"], json!(["conflict"]));
    assert_eq!(
        stale["data"]["current_revision"],
        edited["data"]["revision"]
    );
    let board = pat.get_board(board_id).await.unwrap();
    let columns = pat.list_columns(board_id).await.unwrap();
    let from = columns
        .iter()
        .find(|column| column.id == uuid(&edited["data"]["column_id"]))
        .unwrap();
    let to = columns
        .iter()
        .find(|column| column.category == ColumnCategory::Ready && column.is_default_for_category)
        .unwrap();
    let moved = request_file(
        &cli.home,
        "card-move.json",
        &json!({
            "expected_revision":edited["data"]["revision"], "position":0,
            "from":{"board_id":board_id,"column_id":from.id,"expected_board_revision":board.revision,"expected_column_revision":from.revision},
            "to":{"board_id":board_id,"column_id":to.id,"expected_board_revision":board.revision,"expected_column_revision":to.revision},
        }),
    );
    let moved = cli
        .scoped(
            &[
                "card",
                "move",
                &number,
                "--request",
                moved.to_str().unwrap(),
            ],
            None,
            0,
        )
        .await;
    assert_eq!(moved["data"]["category"], "ready");
    let blocked = cli
        .scoped(
            &[
                "card",
                "block",
                &number,
                "--expected-revision",
                &moved["data"]["revision"].to_string(),
                "--reason",
                "Waiting on input",
            ],
            None,
            0,
        )
        .await;
    let gate = blocked["data"]["gate_id"].as_str().unwrap();
    assert_eq!(blocked["data"]["card"]["category"], "blocked");
    let resolved = cli
        .scoped(
            &[
                "card",
                "resolve",
                &number,
                gate,
                "--expected-revision",
                &blocked["data"]["card"]["revision"].to_string(),
                "--destination",
                "ready",
            ],
            None,
            0,
        )
        .await;
    assert_eq!(resolved["data"]["category"], "ready");
    for (command, message) in [
        ("comment", "Status update"),
        ("handoff", "Next: review the test results"),
    ] {
        let current = pat
            .get_card(&card.to_string(), None)
            .await
            .unwrap()
            .card
            .revision;
        cli.scoped(
            &[
                "card",
                command,
                &number,
                "--expected-revision",
                &current.to_string(),
                "--idempotency-key",
                command,
                "--body",
                message,
            ],
            None,
            0,
        )
        .await;
    }
    let comments = pat
        .list_card_comments(
            &card.to_string(),
            &owlspace_types::kanban::CommentListQuery::default(),
        )
        .await
        .unwrap()
        .items;
    assert_eq!(comments.len(), 2);
    assert!(
        comments
            .iter()
            .any(|comment| comment.projection.body.starts_with("Next:"))
    );
    assert_ne!(
        cli.scoped(&["card", "activity", &number], None, 0).await["data"],
        json!([])
    );
    let bindings = cli
        .run(&["machine", "bindings", "--profile", ALIAS], None, 0)
        .await;
    let workspaces = &bindings["data"]["snapshot"]["bindings"];
    let workspace_name = workspaces[0]["workspace_name"].as_str().unwrap();
    let via_name = cli
        .run(
            &[
                "--profile",
                ALIAS,
                "--workspace",
                workspace_name,
                "card",
                "show",
                &number,
            ],
            None,
            0,
        )
        .await;
    assert_eq!(via_name["scope"]["workspace_id"], cli.workspace.to_string());
    (board_id, card)
}

#[expect(
    clippy::too_many_lines,
    reason = "exercise the same Channel thread and message through the command surface"
)]
async fn channel_commands(cli: &Cli, pat: &WorkspaceClient<ScopedPat>, board: Uuid) {
    let listed = cli.scoped(&["channel", "list"], None, 0).await;
    let channel = listed["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|channel| channel["is_default"] == true)
        .unwrap();
    let id = channel["id"].as_str().unwrap();
    let epoch = channel["thread_epoch"].to_string();
    let sent = cli
        .scoped(
            &[
                "channel",
                "send",
                "--channel",
                id,
                "--expected-thread-epoch",
                &epoch,
                "--idempotency-key",
                "cli-channel-send",
                "--body",
                "Original message",
            ],
            None,
            0,
        )
        .await;
    let message = sent["data"]["id"].as_str().unwrap();
    let rev = sent["data"]["revision"].to_string();
    cli.scoped(
        &[
            "channel",
            "edit",
            "--channel",
            id,
            message,
            "--expected-revision",
            &rev,
            "--idempotency-key",
            "cli-channel-edit",
            "--body",
            "Edited message",
        ],
        None,
        0,
    )
    .await;
    let history = cli
        .scoped(&["channel", "history", "--channel", id], None, 0)
        .await;
    assert_eq!(history["data"]["messages"][0]["body"], "Edited message");
    let revision = history["data"]["messages"][0]["revision"].to_string();
    let detail = cli
        .scoped(
            &[
                "channel",
                "message",
                "--channel",
                id,
                message,
                "--expected-revision",
                &revision,
            ],
            None,
            0,
        )
        .await;
    assert_eq!(detail["data"]["body"], "Edited message");
    assert!(detail["data"].get("body_truncated").is_none());
    let board = pat.get_board(board).await.unwrap();
    let column = pat
        .list_columns(board.id)
        .await
        .unwrap()
        .into_iter()
        .find(|column| {
            column.category == owlspace_types::kanban::ColumnCategory::Backlog
                && column.is_default_for_category
        })
        .unwrap();
    let created = cli
        .scoped(
            &[
                "channel",
                "create-card",
                "--channel",
                id,
                message,
                "--board",
                &board.id.to_string(),
                "--title",
                "From Channel",
                "--column",
                &column.id.to_string(),
                "--expected-board-revision",
                &board.revision.to_string(),
                "--expected-column-revision",
                &column.revision.to_string(),
            ],
            None,
            0,
        )
        .await;
    let card = created["data"]["id"].as_str().unwrap();
    let shown = cli.scoped(&["card", "show", card], None, 0).await;
    assert_eq!(shown["data"]["source_channel_message"]["channel_id"], id);
    assert_eq!(
        shown["data"]["source_channel_message"]["message_id"],
        message
    );
    cli.scoped(
        &[
            "channel",
            "reset-thread",
            "--channel",
            id,
            "--expected-thread-epoch",
            &epoch,
        ],
        None,
        0,
    )
    .await;
    let history = cli
        .scoped(&["channel", "history", "--channel", id], None, 0)
        .await;
    assert!(
        history["data"]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["entry_kind"] == "context_divider")
    );
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "verify the full WS admission and HTTP delivery fence across caller types"
)]
async fn gateway_and_delivery(
    cli: &Cli,
    f: &Fixture,
    machine: &owlspace_client::MachineClient,
    pat: &WorkspaceClient<ScopedPat>,
    agent_client: &WorkspaceClient<AgentCredential>,
    agent: Uuid,
    agent_token: &str,
    card_id: Uuid,
) {
    use owlspace_types::dispatch::{
        ClaimDelivery, DeliveryClaim, DeliveryClaimFence, DeliveryOutcome,
    };
    use owlspace_types::ws::{GatewayMachineFrame, MachineWsFrame};
    let machine_id = machine.get_bindings().await.unwrap().machine_id;
    let (mut socket, epoch) = machine
        .connect_ws(cli.workspace, Uuid::new_v4())
        .await
        .unwrap();
    assert!(
        epoch > 0,
        "the Gateway returned a positive x-owlspace-carrier-epoch"
    );
    // Gateway upgrade and Core's durable ws_open are adjacent, but not atomic.
    tokio::time::timeout(IO_TIMEOUT, async {
        loop {
            let open = sqlx::query_scalar::<_, bool>(
                "SELECT state='open' FROM ws_connections WHERE connection_epoch=$1",
            )
            .bind(epoch)
            .fetch_one(&f.pool)
            .await
            .unwrap();
            if open {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let version = machine.get_bindings().await.unwrap().binding_version;
    f.jobs.run_due_jobs(None).await.unwrap();
    assert_eq!(
        tokio::time::timeout(IO_TIMEOUT, socket.receive())
            .await
            .unwrap()
            .unwrap(),
        Some(GatewayMachineFrame::BindingsChanged {
            binding_version: version
        })
    );
    socket
        .send(&MachineWsFrame::BindingAck {
            binding_version: version,
        })
        .await
        .unwrap();
    tokio::time::timeout(IO_TIMEOUT, async {
        loop {
            let acked = sqlx::query_scalar::<_, i64>(
                "SELECT acked_binding_version FROM machines WHERE id=$1",
            )
            .bind(machine_id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
            if acked == version {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    let card = card_id.to_string();
    let agent_id = agent.to_string();
    let current = pat.get_card(&card, None).await.unwrap().card.revision;
    let assigned = cli
        .scoped(
            &[
                "card",
                "assign",
                &card,
                "--expected-revision",
                &current.to_string(),
                "--principal",
                &agent_id,
            ],
            None,
            0,
        )
        .await;
    let dispatch = cli
        .scoped(
            &[
                "card",
                "dispatch",
                &card,
                "--expected-revision",
                &assigned["data"]["revision"].to_string(),
                "--idempotency-key",
                "cli-dispatch",
                "--target-agent",
                &agent_id,
            ],
            None,
            0,
        )
        .await;
    let delivery = uuid(&dispatch["data"]["delivery_id"]);
    f.jobs.run_due_jobs(None).await.unwrap();
    let Some(GatewayMachineFrame::Wakeup(offer)) =
        tokio::time::timeout(IO_TIMEOUT, socket.receive())
            .await
            .unwrap()
            .unwrap()
    else {
        panic!("expected a wakeup offer")
    };
    assert_eq!(offer.delivery_id, delivery);
    assert_eq!(offer.target_agent_id, agent);
    assert_eq!(offer.automation_run_id, None);
    assert!(
        serde_json::to_value(&offer)
            .unwrap()
            .get("automation_run_id")
            .is_none()
    );
    socket
        .send(&MachineWsFrame::Receipt {
            delivery_id: delivery,
            attempt_generation: offer.attempt_generation,
        })
        .await
        .unwrap();
    let claim = agent_client
        .claim_delivery(
            delivery,
            &ClaimDelivery {
                runtime_account_slot: None,
                runtime_account_generation: None,
                attempt_generation: offer.attempt_generation,
                carrier_epoch: epoch,
                applied_binding_version: version,
                project_pin_changed: false,
            },
        )
        .await
        .unwrap();
    let DeliveryClaim::Held { lease, input, .. } = claim else {
        panic!("Agent should own the delivery")
    };
    let args = [
        "connectors",
        "list",
        "--scope",
        "personal",
        "--agent",
        &agent_id,
    ];
    let without = cli.scoped(&args, None, 0).await;
    assert_eq!(without["data"]["structuredContent"]["items"], json!([]));
    let mut args = args.to_vec();
    let delivery_arg = delivery.to_string();
    args.extend(["--delivery", &delivery_arg]);
    let held = cli.scoped(&args, None, 0).await;
    assert_eq!(
        held["data"]["structuredContent"]["items"][0]["slug"],
        "cli-personal"
    );
    let mut read = [
        "delivery",
        "input",
        "--agent",
        &agent_id,
        "--delivery",
        &delivery.to_string(),
        "--attempt-generation",
        &offer.attempt_generation.to_string(),
        "--claim-generation",
        &lease.claim_generation.to_string(),
        "--carrier-epoch",
        &epoch.to_string(),
    ];
    assert_eq!(
        cli.scoped(&read, None, 0).await["data"],
        serde_json::to_value(input).unwrap()
    );
    let wrong = Uuid::new_v4().to_string();
    read[9] = &wrong;
    cli.scoped(&read, None, 1).await;
    let completion = agent_client
        .fail_delivery(
            delivery,
            DeliveryClaimFence {
                attempt_generation: offer.attempt_generation,
                claim_generation: lease.claim_generation,
                carrier_epoch: epoch,
            },
            Uuid::new_v4(),
        )
        .await
        .unwrap();
    assert_eq!(completion.outcome, DeliveryOutcome::Failed);

    let notify = [
        "notify",
        "--card",
        &card,
        "--agent",
        &agent_id,
        "--agent-secret-stdin",
        "--summary",
        "Delivery requires follow-up",
        "--idempotency-key",
        "cli-notify",
    ];
    let first = cli.scoped(&notify, Some(agent_token), 0).await;
    assert_eq!(
        cli.scoped(&notify, Some(agent_token), 0).await["data"],
        first["data"],
        "stable idempotency key replays the notify receipt"
    );
    cli.scoped(
        &[
            "machine",
            "instructions",
            "--agent",
            &agent_id,
            "--agent-secret-stdin",
        ],
        Some(agent_token),
        0,
    )
    .await;

    let board = pat.get_card(&card, None).await.unwrap().card.board_id;
    let second = f
        .create(kanban::human(f.owner), board, "CLI workflow claim")
        .await;
    let second = f
        .move_default(&second, owlspace_server::kanban::Category::Ready)
        .await;
    let second_id = &second.id.to_string();
    let selected = cli
        .scoped(
            &[
                "card",
                "assign",
                second_id,
                "--expected-revision",
                &second.revision.to_string(),
                "--principal",
                &agent_id,
                "--execution-agent",
                &agent_id,
            ],
            None,
            0,
        )
        .await;
    let claimed = cli
        .scoped(
            &[
                "card",
                "claim",
                second_id,
                "--expected-revision",
                &selected["data"]["revision"].to_string(),
                "--agent",
                &agent_id,
                "--agent-secret-stdin",
            ],
            Some(agent_token),
            0,
        )
        .await;
    assert_eq!(claimed["data"]["card"]["category"], "active");
}

async fn connector_commands(cli: &Cli, agent: Uuid, machine: &str) {
    let personal = ["--scope", "personal", "--connector", "cli-personal"];
    let list = cli
        .scoped(&["connectors", "list", "--scope", "personal"], None, 0)
        .await;
    assert_eq!(
        list["data"]["structuredContent"]["items"][0]["slug"],
        "cli-personal"
    );
    let mut selected = vec!["connectors", "describe"];
    selected.extend(personal);
    selected.extend(["--tool", "inspect"]);
    let describe = cli.scoped(&selected, None, 0).await;
    assert_eq!(
        describe["data"]["structuredContent"]["code"],
        "tool_unavailable"
    );
    selected[1] = "call";
    let invalid = cli.scoped(&selected, Some("[null]"), 2).await;
    assert_eq!(invalid["reason_codes"][0], "invalid_tool_arguments");
    let call = cli
        .scoped(&selected, Some(r#"{"request":"fixture"}"#), 1)
        .await;
    assert_eq!(call["reason_codes"][0], "tool_unavailable");
    assert_eq!(call["data"]["structuredContent"]["executed"], false);
    let rejected = cli
        .scoped(
            &[
                "connectors",
                "list",
                "--agent",
                &agent.to_string(),
                "--agent-secret-stdin",
            ],
            Some(machine),
            1,
        )
        .await;
    assert_eq!(rejected["reason_codes"][0], "authorization_failed");
}

async fn first_contact(cli: &Cli, agent: Uuid, member: Uuid) {
    let args = [
        "--agent",
        &agent.to_string(),
        "channel",
        "+send",
        "--dm",
        &member.to_string(),
        "--body",
        "First contact",
        "--idempotency-key",
        "first-contact",
    ];
    let sent = cli.scoped(&args, None, 0).await;
    let replay = cli.scoped(&args, None, 0).await;
    assert!(sent["data"]["message"]["id"].is_string());
    assert_eq!(
        sent["data"]["message"]["id"],
        replay["data"]["message"]["id"]
    );
}

async fn integrate_commands(cli: &Cli, agent: Uuid, secret: &str, machine: &str, pat: &str) {
    let profile = cli.home.join("profiles").join(ALIAS);
    let root = profile.join("integrations");
    let alias = agent.to_string();
    let mut connect = [
        "integrate",
        "connect",
        "--agent",
        &alias,
        "--harness",
        "exec",
        "--channel",
        "exec",
        "--exec-bin",
        "local-adapter",
        "--yes",
        "--agent-secret-stdin",
    ];
    for command in ["diff", "doctor"] {
        let before = cli
            .scoped(&["integrate", command, "--agent", &alias], None, 3)
            .await;
        assert_eq!(before["reason_codes"][0], "integration_missing");
    }
    cli.scoped(
        &["integrate", "uninstall", "--dry-run", "--agent", &alias],
        None,
        3,
    )
    .await;
    assert!(
        !root.exists(),
        "read-only commands created integration state"
    );
    let mut preview = connect.to_vec();
    preview.push("--dry-run");
    let result = cli.scoped(&preview, None, 0).await;
    assert_eq!(result["scope"]["agent_id"], alias);
    assert_eq!(result["data"]["channel"], "exec");
    assert!(!root.exists(), "connect dry-run created integration state");
    let unknown = Uuid::new_v4().to_string();
    connect[3] = &unknown;
    let unregistered = cli.scoped(&connect, Some(secret), 3).await;
    assert_eq!(unregistered["reason_codes"][0], "agent_not_registered");
    connect[3] = &alias;
    for invalid in ["owls_agent_invalid", machine, pat] {
        let refused = cli.scoped(&connect, Some(invalid), 1).await;
        assert_eq!(refused["reason_codes"][0], "authorization_failed");
    }
    assert!(!root.exists());
    assert_eq!(
        fs::read_dir(profile.join("credentials")).unwrap().count(),
        2
    );
    let result = cli.scoped(&connect, Some(secret), 0).await;
    assert_eq!(result["data"]["assets"]["configured"], true);
    assert_eq!(cli.stored_secret("owls_agent_"), secret);
    assert_eq!(cli.stored_secret("owls_machine_"), machine);
    assert_eq!(cli.stored_secret("owls_pat_"), pat);
    let target = root.join(cli.workspace.to_string()).join(&alias);
    let manifest: Value =
        serde_json::from_slice(&fs::read(target.join("integrate.json")).unwrap()).unwrap();
    assert_eq!(manifest["schema_version"], 1);
    assert_eq!(manifest["selection"]["exec"]["executable"], "local-adapter");
    let hook = if cfg!(windows) {
        "hooks/delivery-input.ps1"
    } else {
        "hooks/delivery-input.sh"
    };
    let script = fs::read_to_string(target.join(hook)).unwrap();
    assert!(script.contains(&format!(
        "--profile {ALIAS} --workspace {} --agent {agent}",
        cli.workspace
    )));
    assert!(!script.contains(secret));
    let skill = target.join("skills/owlspace/SKILL.md");
    assert!(
        fs::read_to_string(&skill)
            .unwrap()
            .contains("Blocking Gate")
    );
    fs::write(&skill, "operator edits").unwrap();
    for (command, exit) in [("status", 0), ("doctor", 3)] {
        let result = cli.run(&["--profile", ALIAS, command], None, exit).await;
        assert_eq!(result["data"]["integrations"]["skill_drifted"], true);
    }
}

async fn identity_isolation(
    cli: &Cli,
    deployment: &OwlSpaceClient,
    f: &Fixture,
    machine: &str,
    pat: &str,
    agent: Uuid,
    card: Uuid,
) {
    use owlspace_client::ClientError;
    use owlspace_types::kanban::{CardIdentifier, CardNotifyRequest, NotifyRequest};
    let machine_as_workspace = deployment.workspace_agent(
        f.scope.organization_id,
        cli.workspace,
        AgentCredential::new(machine).unwrap(),
    );
    assert!(matches!(
        machine_as_workspace
            .list_workspace_cards(&owlspace_client::CardListQuery::default())
            .await,
        Err(ClientError::Auth(_))
    ));
    let pat_as_agent = deployment.workspace_agent(
        f.scope.organization_id,
        cli.workspace,
        AgentCredential::new(pat).unwrap(),
    );
    let request = NotifyRequest::Card(CardNotifyRequest {
        card_id: CardIdentifier::Text(card.to_string()),
        title: None,
        summary: "Test the real Agent-only boundary".into(),
    });
    assert!(matches!(
        pat_as_agent.agent_notify("pat-should-fail", &request).await,
        Err(ClientError::Auth(_))
    ));
    cli.scoped(
        &[
            "notify",
            "--card",
            &card.to_string(),
            "--agent",
            &agent.to_string(),
            "--agent-secret-stdin",
            "--summary",
            "rejected",
            "--idempotency-key",
            "rejected",
        ],
        Some(pat),
        1,
    )
    .await;
    assert_eq!(
        cli.run(
            &[
                "--profile",
                ALIAS,
                "channel",
                "send",
                "--channel",
                &Uuid::new_v4().to_string(),
                "--expected-thread-epoch",
                "0",
                "--body",
                "missing workspace"
            ],
            None,
            2
        )
        .await["reason_codes"][0],
        "workspace_required"
    );
    cli.run(
        &[
            "enroll",
            "http://127.0.0.1",
            "--profile",
            ALIAS,
            "owls_pat_synthetic_positional_secret",
        ],
        None,
        2,
    )
    .await;
}

#[expect(
    clippy::too_many_lines,
    reason = "follow one payload across Space and Chat integrity and publication"
)]
async fn file_commands(cli: &Cli, pat: &WorkspaceClient<ScopedPat>, scratch: &Path, card: Uuid) {
    use owlspace_client::{ChatFileUpload, ChatUploadTarget};
    use owlspace_types::kanban::WriteComment;
    use sha2::{Digest as _, Sha256};
    let bytes = b"OwlSpace integration payload\n";
    let hash = hex::encode(Sha256::digest(bytes));
    let local = scratch.join("source.txt");
    fs::write(&local, bytes).unwrap();
    let remote = "cli-space/integration.txt";
    let push = cli
        .scoped(
            &[
                "fs",
                "push",
                local.to_str().unwrap(),
                remote,
                "--expected-revision",
                "0",
                "--operation-id",
                "cli-file-upload",
                "--content-type",
                "text/plain",
            ],
            None,
            0,
        )
        .await;
    assert_eq!(push["data"]["sha256"], hash);
    let ls = cli
        .scoped(&["fs", "ls", "--prefix", "cli-space"], None, 0)
        .await;
    assert_eq!(ls["data"]["paths"][0]["canonical_path"], remote);
    let stat = cli.scoped(&["fs", "stat", remote], None, 0).await;
    assert_eq!(stat["data"]["current_version"]["sha256"], hash);
    let destination = scratch.join("download.txt");
    let path = destination.to_str().unwrap();
    let pull = ["fs", "pull", remote, path];
    cli.scoped(&pull, None, 0).await;
    assert_eq!(fs::read(&destination).unwrap(), bytes);
    cli.scoped(&pull, None, 0).await; // Identical existing content succeeds without clobbering.
    fs::write(&destination, "different file").unwrap();
    assert_eq!(
        cli.scoped(&pull, None, 1).await["reason_codes"][0],
        "target_exists"
    );
    assert_eq!(fs::read(&destination).unwrap(), b"different file");
    cli.scoped(&["fs", "pull", remote, path, "--force"], None, 0)
        .await;
    assert_eq!(fs::read(&destination).unwrap(), bytes);

    // Create real Chat File bytes through the same existing client transport used by the CLI.
    let card = card.to_string();
    let revision = pat.get_card(&card, None).await.unwrap().card.revision;
    let key = "cli-chat-attachment";
    let uploaded = pat
        .upload_chat_file(
            &local,
            &ChatFileUpload {
                target: ChatUploadTarget::Comment {
                    card: &card,
                    comment_id: None,
                    expected_revision: revision,
                },
                idempotency_key: key,
                operation_id: "cli-chat-stage",
                content_type: "text/plain",
            },
        )
        .await
        .unwrap();
    let comment = pat
        .create_card_comment(
            &card,
            key,
            &WriteComment {
                expected_revision: revision,
                body: "File seed".into(),
                mentioned_account_ids: Vec::new(),
                mentioned_agent_ids: Vec::new(),
                card_ids: None,
                card_numbers: None,
                upload_intent_ids: vec![uploaded.intent_id],
                filenames: [(uploaded.intent_id, "seed.txt".into())].into(),
            },
        )
        .await
        .unwrap();
    let attachments = pat
        .list_comment_attachments(&card, comment.id)
        .await
        .unwrap();
    let attachment = attachments[0].id.to_string();
    let listed = cli
        .scoped(
            &[
                "fs",
                "attachments",
                "--owner-kind",
                "card-comment",
                "--limit",
                "1",
            ],
            None,
            0,
        )
        .await;
    assert_eq!(listed["data"]["items"][0]["id"], attachment);
    let chat = scratch.join("chat.txt");
    let chat_path = chat.to_str().unwrap();
    let wrong_digest = "0".repeat(64);
    assert_eq!(
        cli.scoped(
            &[
                "fs",
                "chat",
                "download",
                &attachment,
                chat_path,
                "--sha256",
                &wrong_digest
            ],
            None,
            1
        )
        .await["reason_codes"][0],
        "file_integrity_failed"
    );
    assert!(!chat.exists());
    cli.scoped(&["fs", "chat", "download", &attachment, chat_path], None, 0)
        .await;
    assert_eq!(fs::read(&chat).unwrap(), bytes);
    cli.scoped(
        &[
            "fs",
            "chat",
            "download",
            &attachment,
            chat_path,
            "--sha256",
            &hash,
        ],
        None,
        0,
    )
    .await;
    let promoted = cli
        .scoped(
            &[
                "fs",
                "chat",
                "promote",
                &attachment,
                "cli-space/promoted.txt",
                "--expected-revision",
                "0",
                "--operation-id",
                "cli-promote",
            ],
            None,
            0,
        )
        .await;
    assert_eq!(promoted["data"]["sha256"], hash);
    scoped_file_commands(cli, &attachment, &hash).await;
}

#[expect(
    clippy::too_many_lines,
    reason = "exercise drive flags and URI routing on the same files"
)]
async fn scoped_file_commands(cli: &Cli, attachment: &str, hash: &str) {
    let private = "space://personal/cli-space/private.txt";
    let shared = "space://org/cli-space/shared.txt";
    cli.scoped(&["fs", "ls", "--scope", "org"], None, 2).await;
    cli.scoped(
        &[
            "fs",
            "promote",
            private,
            shared,
            "--target-scope",
            "org",
            "--expected-revision",
            "0",
            "--operation-id",
            "invalid-alias",
        ],
        None,
        2,
    )
    .await;
    let published = cli
        .scoped(
            &[
                "fs",
                "chat",
                "promote",
                attachment,
                private,
                "--target-scope",
                "personal",
                "--expected-revision",
                "0",
                "--operation-id",
                "cli-chat-to-personal",
            ],
            None,
            0,
        )
        .await;
    assert_eq!(published["data"]["sha256"], hash);
    let copied = cli
        .scoped(
            &[
                "fs",
                "promote",
                private,
                shared,
                "--scope",
                "personal",
                "--target-scope",
                "organization",
                "--expected-revision",
                "0",
                "--operation-id",
                "cli-personal-to-org",
            ],
            None,
            0,
        )
        .await;
    assert_eq!(copied["data"]["sha256"], hash);
    let copied = cli
        .scoped(
            &[
                "fs",
                "chat",
                "promote",
                attachment,
                "space://org/cli-space/chat.txt",
                "--expected-revision",
                "0",
                "--operation-id",
                "cli-chat-to-org",
            ],
            None,
            0,
        )
        .await;
    assert_eq!(copied["data"]["sha256"], hash);
    let listed = cli
        .scoped(
            &[
                "fs",
                "ls",
                "--scope",
                "organization",
                "--prefix",
                "cli-space",
            ],
            None,
            0,
        )
        .await;
    assert_eq!(listed["data"]["paths"].as_array().unwrap().len(), 2);
    let removed = cli
        .scoped(&["fs", "rm", shared, "--expected-revision", "1"], None, 0)
        .await;
    assert_eq!(removed["data"]["revision"], 2);
    let tombstone = cli.scoped(&["fs", "stat", shared], None, 0).await;
    assert!(tombstone["data"]["current_version"].is_null());
}

async fn automation_commands(cli: &Cli, scratch: &Path, agent: Uuid) {
    let definitions = [
        (
            "schedule",
            json!({"name":"CLI schedule", "timing":{"kind":"interval","interval_seconds":120}, "timezone":"UTC", "prompt":"Run a CLI check", "target_agent_ids":[agent]}),
        ),
        (
            "trigger",
            json!({"name":"CLI trigger", "event_type":"card.created", "instructions":"Run a CLI check", "target_agent_ids":[agent]}),
        ),
    ];
    for (family, mut definition) in definitions {
        let request = request_file(scratch, &format!("{family}.json"), &definition);
        let created = cli
            .scoped(
                &[
                    family,
                    "create",
                    "--request",
                    request.to_str().unwrap(),
                    "--idempotency-key",
                    "cli-create",
                ],
                None,
                0,
            )
            .await;
        let id = created["data"]["id"].as_str().unwrap();
        assert_eq!(
            cli.scoped(&[family, "list"], None, 0).await["data"][0]["id"],
            id
        );
        assert_eq!(
            cli.scoped(&[family, "show", id], None, 0).await["data"]["name"],
            definition["name"]
        );
        definition["name"] = json!(format!("Edited {family}"));
        definition["expected_revision"] = created["data"]["revision"].clone();
        let request = request_file(scratch, &format!("{family}-update.json"), &definition);
        let updated = cli
            .scoped(
                &[
                    family,
                    "update",
                    id,
                    "--request",
                    request.to_str().unwrap(),
                    "--idempotency-key",
                    "cli-update",
                ],
                None,
                0,
            )
            .await;
        let mut revision = updated["data"]["revision"].to_string();
        for (action, state) in [("pause", "paused"), ("resume", "active")] {
            let result = cli
                .scoped(
                    &[
                        family,
                        action,
                        id,
                        "--expected-revision",
                        &revision,
                        "--idempotency-key",
                        action,
                    ],
                    None,
                    0,
                )
                .await;
            revision = result["data"]["revision"].to_string();
            assert_eq!(
                cli.scoped(&[family, "show", id], None, 0).await["data"]["state"],
                state
            );
        }
        assert!(cli.scoped(&[family, "runs", id], None, 0).await["data"]["runs"].is_array());
        cli.scoped(
            &[
                family,
                "delete",
                id,
                "--expected-revision",
                &revision,
                "--idempotency-key",
                "cli-delete",
            ],
            None,
            0,
        )
        .await;
        assert_eq!(
            cli.scoped(&[family, "list"], None, 0).await["data"],
            json!([])
        );
    }
}

async fn runtime_config_commands(cli: &Cli, agent: Uuid) {
    let profile = cli.home.join("profiles").join(ALIAS);
    let local = profile.join("agents.local.toml");
    let synced = profile.join("agents.synced.toml");
    // Seed the daemon-owned projection with the same private permissions as the exported file.
    // The runtime daemon that writes it over WS is a later phase.
    fs::copy(&local, &synced).unwrap();
    let workspace = cli.workspace;
    let snapshot = format!(
        "schema_version = 1\nbinding_version = 1\n[workspace_names]\n\"{workspace}\" = \"CLI Runtime\"\n[workspaces.\"{workspace}\".\"{agent}\"]\nharness = \"codex\"\nmodel = \"remote-model\"\n"
    );
    fs::write(&synced, snapshot).unwrap();
    let show = [
        "config",
        "show",
        "--profile",
        ALIAS,
        "--workspace",
        "CLI Runtime",
    ];
    let remote = cli.run(&show, None, 0).await;
    assert_eq!(
        remote["data"]["agents"][0]["config_source"],
        "remote_desired"
    );
    cli.run(
        &["config", "export", "--profile", ALIAS, "--force"],
        None,
        0,
    )
    .await;
    assert!(fs::read_to_string(&local).unwrap().contains("remote-model"));
    let override_file = format!(
        "schema_version = 1\n[workspaces.\"{workspace}\".\"{agent}\"]\nmodel = \"local-model\"\n"
    );
    fs::write(&local, override_file).unwrap();
    let effective = cli.run(&show, None, 0).await;
    assert_eq!(
        effective["data"]["agents"][0]["config_source"],
        "local_override"
    );
    assert_eq!(
        effective["data"]["agents"][0]["effective"]["model"],
        "local-model"
    );
    assert_eq!(
        effective["data"]["agents"][0]["effective"]["harness"],
        "codex"
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "keep the coherence of the end-to-end fixture and assertions"
)]
async fn pg17_cli_shortcut_resolves_identity_and_stops_on_ambiguity_or_conflict() {
    use owlspace_types::kanban::ColumnCategory;

    let Some(binary) = cli_binary() else { return };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, _) = kanban::server_fixture(url, pool, None).await;
    let scratch = tempfile::tempdir().unwrap();
    let cli = Cli {
        binary,
        home: scratch.path().join("cli-home"),
        workspace: f.scope.workspace_id,
    };
    let writes = Arc::new(AtomicUsize::new(0));
    let counter = writes.clone();
    let db = f.pool.clone();
    let (origin, _server) = serve(f.app.clone().layer(middleware::from_fn(
        move |request: Request, next: Next| {
            let counter = counter.clone();
            let db = db.clone();
            async move {
                if request.method() == Method::PUT
                    && let Some((_, tail)) = request.uri().path().split_once("/cards/")
                    && let Some(card) = tail.strip_suffix("/assignees")
                {
                    let card: Uuid = card.parse().unwrap();
                    if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                        sqlx::query("UPDATE cards SET revision=revision+1 WHERE id=$1")
                            .bind(card)
                            .execute(&db)
                            .await
                            .unwrap();
                    }
                }
                next.run(request).await
            }
        },
    )))
    .await;
    let owner = owner(&f).await;
    let (machine, pat) = setup_profiles(&cli, &f, &owner, &origin).await;
    let identity = cli.run(&["+whoami", "--profile", ALIAS], None, 0).await;
    assert_eq!(identity["data"]["actor_kind"], "human");
    assert!(identity["scope"]["workspace_id"].is_null());
    let (first, token) = register_agent(&f, &owner, machine).await;
    let (second, _) = register_agent(&f, &owner, machine).await;
    let agent = cli
        .run(
            &[
                "+whoami",
                "--profile",
                ALIAS,
                "--agent",
                &first.to_string(),
                "--agent-secret-stdin",
            ],
            Some(&token),
            0,
        )
        .await;
    assert_eq!(agent["data"]["agent"]["agent_id"], json!(first));
    let board = f.board("Shortcut Board").await;
    let client = OwlSpaceClient::new(&origin)
        .unwrap()
        .workspace_pat(
            f.scope.organization_id,
            cli.workspace,
            ScopedPat::new(&cli.stored_secret("owls_pat_"), &pat).unwrap(),
        )
        .unwrap();
    let card = create_card(
        &cli,
        &client,
        board,
        ColumnCategory::Backlog,
        "Assignment fences",
    )
    .await;
    let card_id = card["id"].as_str().unwrap();
    let ambiguous = cli
        .scoped(&["card", "+assign", card_id, "--add", "CLI Agent"], None, 2)
        .await;
    assert_eq!(ambiguous["reason_codes"], json!(["scope_ambiguous"]));
    assert_eq!(writes.load(Ordering::SeqCst), 0);
    let latest = cli
        .scoped(
            &["card", "+assign", card_id, "--add", &first.to_string()],
            None,
            1,
        )
        .await;
    assert_eq!(latest["reason_codes"], json!(["revision_conflict"]));
    assert_eq!(
        latest["data"]["current_state"]["revision"],
        latest["data"]["current_revision"]
    );
    assert!(latest["data"]["current_revision"].is_i64());
    assert_eq!(
        writes.load(Ordering::SeqCst),
        1,
        "do not retry an automatically fenced write"
    );
    let card = client.get_card(card_id, Some(true)).await.unwrap();
    assert_eq!(card.assignee_principal_ids, [] as [Uuid; 0]);
    assert_ne!(first, second);
    repeated_channel_shortcut_posts(&cli, &client).await;
}

async fn repeated_channel_shortcut_posts(cli: &Cli, client: &WorkspaceClient<ScopedPat>) {
    let channels = client.list_channels().await.unwrap();
    let channel = channels
        .iter()
        .find(|entry| entry.channel.is_default)
        .unwrap()
        .channel
        .id
        .to_string();
    let args = [
        "channel",
        "+send",
        "--channel",
        &channel,
        "--body",
        "Same text",
    ];
    let first = cli.scoped(&args, None, 0).await;
    let second = cli.scoped(&args, None, 0).await;
    assert_eq!(
        second["data"]["message"]["seq"].as_i64().unwrap(),
        first["data"]["message"]["seq"].as_i64().unwrap() + 1
    );
    let mut args = args.to_vec();
    args.extend(["--idempotency-key", "retry-the-same-operation"]);
    let sent = cli.scoped(&args, None, 0).await;
    let replay = cli.scoped(&args, None, 0).await;
    assert_eq!(
        sent["data"]["message"]["seq"].as_i64().unwrap(),
        second["data"]["message"]["seq"].as_i64().unwrap() + 1
    );
    assert_eq!(
        sent["data"]["message"]["id"],
        replay["data"]["message"]["id"]
    );
}
