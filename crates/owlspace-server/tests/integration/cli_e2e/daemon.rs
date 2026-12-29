//! Exercise a real local daemon against the PG17-backed Core and Rust Gateway.

use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt};

use owlspace_client::MachineClient;
use tokio::time;

use super::*;

mod delivery;

const WAIT: Duration = Duration::from_secs(12);

#[track_caller]
fn eventually<T>(mut probe: impl AsyncFnMut() -> Option<T>) -> impl Future<Output = T> {
    eventually_state("daemon/Core convergence", async move || {
        probe().await.ok_or(())
    })
}

#[track_caller]
fn eventually_state<T, S: std::fmt::Debug>(
    expected: &'static str,
    mut probe: impl AsyncFnMut() -> Result<T, S>,
) -> impl Future<Output = T> {
    let caller = std::panic::Location::caller();
    async move {
        let mut last = None;
        let result = time::timeout(WAIT, async {
            loop {
                match probe().await {
                    Ok(data) => return data,
                    Err(observed) => last = Some(observed),
                }
                time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await;
        result.unwrap_or_else(|_| {
            panic!("{caller}: timed out waiting for {expected}; last observation: {last:?}")
        })
    }
}

async fn set_desired(f: &Fixture, browser: &Browser, agent_path: &str, model: &str) {
    expect(call(&f.app, Method::PUT, &format!("{agent_path}/runtime-config"),
        json!({"harness":"codex", "channel":"app_server", "model":model, "max_concurrent_turns":4}),
        Some(browser)).await, StatusCode::NO_CONTENT).await;
}

async fn wait_for_binding(
    f: &Fixture,
    machine: &MachineClient,
    agent: &str,
    browser: &Browser,
    model: &str,
) -> i64 {
    let snapshot = machine.get_bindings().await.unwrap();
    assert!(snapshot.binding_version > 0);
    let expected = snapshot.binding_version;
    let id = snapshot.machine_id;
    eventually(async || {
        f.jobs.run_due_jobs(None).await.unwrap();
        let ack: i64 = sqlx::query_scalar("SELECT acked_binding_version FROM machines WHERE id=$1")
            .bind(id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
        let response = expect(
            call(&f.app, Method::GET, agent, Value::Null, Some(browser)).await,
            StatusCode::OK,
        )
        .await;
        let observed = &response["observed_runtime_state"];
        (ack == expected
            && response["desired_runtime_config"]["model"] == model
            && observed["effective"]["model"].is_null()
            && observed["effective"]["channel"].is_null()
            && observed["config_source"] == "local_override")
            .then_some(expected)
    })
    .await
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise one daemon lifecycle from initial convergence through refresh, refusal, drain and stop"
)]
async fn pg17_cli_daemon_applies_bindings_and_refuses_wakeup_without_execution_driver() {
    let Some(binary) = cli_binary() else {
        return;
    };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = kanban::fixture(url, pool).await;
    let version: i32 = sqlx::query_scalar("SELECT current_setting('server_version_num')::int")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(version / 10_000, 17);
    let scratch = tempfile::tempdir().unwrap();
    let scratch_path = scratch.path().canonicalize().unwrap();
    let (origin, _server) = serve(f.app.clone()).await;
    let cli = Cli {
        binary,
        home: scratch_path.join("cli-home"),
        workspace: f.scope.workspace_id,
    };
    let browser = owner(&f).await;
    let code = enrollment_code(&f, &browser).await;
    let enrolled = cli.run(&enroll_file_args(&origin), Some(&code), 0).await;
    let machine_id = uuid(&enrolled["data"]["machine_id"]);
    let (agent_id, _) = register_agent(&f, &browser, machine_id).await;
    let api = format!(
        "{BROWSER}/organizations/{}/workspaces/{}",
        f.scope.organization_id, cli.workspace
    );
    let agent_path = format!("{api}/machines/{machine_id}/agents/{agent_id}");
    set_desired(&f, &browser, &agent_path, "startup-version").await;
    let machine = OwlSpaceClient::new(&origin)
        .unwrap()
        .machine(MachineCredential::new(&cli.stored_secret("owls_machine_")).unwrap());

    let profile = cli.home.join("profiles").join(ALIAS);
    let local = profile.join("agents.local.toml");
    let override_text = format!(
        "schema_version = 1\n[workspaces.\"{}\".\"{agent_id}\"]\nchannel = \"exec\"\n",
        cli.workspace
    );
    let mut output = fs::OpenOptions::new()
        .write(true)
        .mode(0o600)
        .create_new(true)
        .open(&local)
        .unwrap();
    output.write_all(override_text.as_bytes()).unwrap();
    drop(output);
    let mut daemon = tokio::process::Command::new(&cli.binary)
        .arg("daemon")
        .env("OWLSPACE_HOME", &cli.home)
        .env("HOME", &scratch_path)
        .env("PATH", &scratch_path)
        .stdout(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let first = wait_for_binding(&f, &machine, &agent_path, &browser, "startup-version").await;
    let synced = profile.join("agents.synced.toml");
    assert!(
        fs::read_to_string(&synced)
            .unwrap()
            .contains("startup-version")
    );
    assert_eq!(fs::read_to_string(&local).unwrap(), override_text);
    assert_eq!(
        fs::metadata(cli.home.join("run/daemon.sock"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    let status = cli.run(&["daemon", "status"], None, 0).await;
    let epoch = status["data"]["profiles"][0]["carriers"][0]["epoch"]
        .as_i64()
        .unwrap();
    assert!(epoch > 0);
    let generation = uuid(&status["data"]["generation"]);
    let carrier = cli.run(&["status", "--profile", ALIAS], None, 0).await;
    assert_eq!(carrier["data"]["daemon"]["generation"], json!(generation));
    assert_eq!(
        carrier["data"]["daemon"]["pid"],
        json!(daemon.id().unwrap())
    );
    cli.run(&["doctor", "--profile", ALIAS], None, 0).await;

    set_desired(&f, &browser, &agent_path, "updated-version").await;
    assert!(wait_for_binding(&f, &machine, &agent_path, &browser, "updated-version").await > first);
    assert!(
        fs::read_to_string(&synced)
            .unwrap()
            .contains("updated-version")
    );
    assert_eq!(fs::read_to_string(&local).unwrap(), override_text);
    let reload = cli.run(&["daemon", "reload"], None, 0).await;
    assert_eq!(reload["data"]["profiles"][0]["disposition"], "scheduled");

    let dm = expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{api}/agent-dms/{agent_id}"),
            Value::Null,
            Some(&browser),
        )
        .await,
        StatusCode::OK,
    )
    .await;
    let channel = uuid(&dm["id"]);
    expect(
        call(
            &f.app,
            Method::POST,
            &format!("{api}/channels/{channel}/messages"),
            json!({"expected_thread_epoch":1, "body":"An offer for the pre-driver daemon"}),
            Some(&browser),
        )
        .await,
        StatusCode::CREATED,
    )
    .await;
    eventually(async || {
        f.jobs.run_due_jobs(None).await.unwrap();
        let refused: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM deliveries WHERE target_agent_id=$1 AND state='failed' AND reason='executor_refused')",
        )
        .bind(agent_id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
        refused.then_some(())
    }).await;
    assert!(
        !profile.join("ledger.json").exists(),
        "no accepted receipt was fabricated"
    );

    let removed = cli
        .run(&["profile", "remove", ALIAS, "--yes"], None, 0)
        .await;
    assert_eq!(removed["data"]["runtime_overrides"], "preserved");
    assert_eq!(fs::read_to_string(&local).unwrap(), override_text);
    assert!(!profile.join("profile.toml").exists());
    assert_eq!(
        cli.run(&["daemon", "status"], None, 0).await["data"]["profiles"],
        json!([])
    );
    eventually(async || {
        let open: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM ws_connections WHERE connection_epoch=$1 AND state='open')")
            .bind(epoch).fetch_one(&f.pool).await.unwrap();
        (!open).then_some(())
    }).await;
    assert_eq!(
        cli.run(&["daemon", "stop"], None, 0).await["data"]["disposition"],
        "drained"
    );
    assert!(
        time::timeout(WAIT, daemon.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    assert_eq!(
        cli.run(&["daemon", "status"], None, 0).await["data"]["state"],
        "not_running"
    );
}
