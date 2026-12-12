//! Real Core/Gateway/daemon boundaries; only the installed harness executable is replaced.
use std::time::SystemTime;

use super::*;

#[path = "../../../../../owlspace-cli/tests/fixtures/build.rs"]
mod fixture;

#[derive(Clone, Copy)]
pub(super) struct Channel {
    harness: &'static str,
    channel: &'static str,
}

const CLAUDE: Channel = Channel {
    harness: "claude",
    channel: "headless-stream",
};
const CODEX: Channel = Channel {
    harness: "codex",
    channel: "app-server",
};
const ACP: Channel = Channel {
    harness: "a13n-harness-ui",
    channel: "acp",
};
const PTY: Channel = Channel {
    harness: "claude",
    channel: "interactive-pty",
};

impl Channel {
    pub(super) async fn connect(self, cli: &Cli, agent: Uuid, secret: &str) {
        let bin = cli.home.parent().unwrap().join("fixture-bin");
        fs::create_dir(&bin).unwrap();
        let source = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../owlspace-cli/tests/fixtures/native.rs"
        ));
        let executable = bin.join(self.harness);
        fs::copy(fixture::native(source), &executable).unwrap();
        fs::copy(fixture::native(source), bin.join("openclaw")).unwrap();
        let agent = agent.to_string();
        let mut args = vec![
            "integrate",
            "connect",
            "--harness",
            self.harness,
            "--channel",
            self.channel,
            "--agent",
            &agent,
            "--yes",
            "--agent-secret-stdin",
        ];
        if self.channel == PTY.channel {
            // Bootstrap this controlled fixture as an already qualified installation.
            // PTY trials need a real claim and cannot qualify from synthetic probe turns.
            let executable = executable.canonicalize().unwrap();
            let metadata = executable.metadata().unwrap();
            let mut cache = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(cli.home.join("qualifications.json"))
                .unwrap();
            serde_json::to_writer(&mut cache, &json!({"schema_version":1, "records":[{
                "installation": {"harness":self.harness,"channel":self.channel,"binary_canonical_path":executable,
                  "binary_fingerprint":{"size":metadata.len(),"mtime":metadata.modified().unwrap(),"version":"claude 9.8.7"}},
                "qualified_at": SystemTime::now(),
                "evidence":{"native_resume":false,"live_steer":false,"confirmed_stop":true,"qualified_for_unattended":true,"reasons":[]}
            }]})).unwrap();
        } else {
            args.push("--exercise-turn");
        }
        let result = cli.scoped(&args, Some(secret), 0).await;
        assert_eq!(
            result["data"]["qualification"]["confirmed_stop"], true,
            "{result}"
        );
        assert_eq!(
            result["data"]["qualification"]["native_resume"],
            self.channel != PTY.channel
        );
        assert_eq!(
            result["data"]["qualification"]["live_steer"],
            self.channel == CODEX.channel
        );
    }

    async fn check_projection(self, h: &Harness) {
        let snapshot = h.machine.get_bindings().await.unwrap();
        let machine_path = format!(
            "{BROWSER}/organizations/{}/machines/{}",
            h.f.scope.organization_id, snapshot.machine_id
        );
        let agent_path = format!("/machines/{}/agents/{}", snapshot.machine_id, h.agent);
        let harnesses = eventually(async || {
            let machine = expect(
                call(
                    &h.f.app,
                    Method::GET,
                    &machine_path,
                    Value::Null,
                    Some(&h.owner),
                )
                .await,
                StatusCode::OK,
            )
            .await;
            machine["observed_runtime_capabilities"]["harnesses"]
                .as_array()
                .cloned()
        })
        .await;
        assert!(harnesses.contains(&json!({"harness":self.harness,"available_channels":[self.channel],"version":"9.8.7"})), "{harnesses:?}");
        assert!(
            harnesses
                .contains(&json!({"harness":"openclaw","available_channels":[],"version":"9.8.7"})),
            "{harnesses:?}"
        );
        let agent = h
            .browser(Method::GET, &agent_path, Value::Null, StatusCode::OK)
            .await;
        let state = &agent["observed_runtime_state"];
        assert_eq!(state["effective"]["harness"], self.harness);
        assert_eq!(state["effective"]["channel"], self.channel);
        assert_eq!(state["config_source"], "local_override");
    }
}

async fn finish_dm(
    h: &Harness,
    project: &Path,
    dm: Uuid,
    epoch: i64,
    previous: &[Uuid],
) -> (Uuid, String) {
    h.post(dm, epoch, "Deterministic native turn").await;
    let delivery = h.channel_delivery(dm, epoch, previous).await;
    let (claim, _, _) = h.running(delivery).await;
    let attempt = h.attempt(delivery, 1);
    assert_eq!(attempt["fence"]["claim_generation"], json!(claim));
    assert_eq!(attempt["plan"]["cwd"], json!(project));
    assert!(attempt["invocation_ref"]["id"].is_string());
    fs::write(project.join(".fixture-release"), "").unwrap();
    h.succeeded(delivery).await;
    fs::remove_file(project.join(".fixture-release")).unwrap();
    let path = h.profile_dir().join("threads.json");
    let map: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let active = map["current"].as_array().unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0]["scope"]["scope"]["channel_id"], json!(dm));
    assert_eq!(active[0]["scope"]["scope"]["thread_epoch"], epoch);
    (
        delivery,
        active[0]["native_thread_id"].as_str().unwrap().to_owned(),
    )
}

async fn dm_lifecycle(channel: Channel) {
    let Some(h) = Harness::load_with(false, Some(channel)).await else {
        return;
    };
    let project = h.project_fallback().await;
    fs::write(project.join(".fixture-hold"), "").unwrap();
    let (daemon, _) = h.start(0).await;
    channel.check_projection(&h).await;
    let dm = h.dm().await;
    let (first, id) = finish_dm(&h, &project, dm, 1, &[]).await;
    let (_, resumed) = finish_dm(&h, &project, dm, 1, &[first]).await;
    assert_eq!(resumed, id);
    let reset = h
        .browser(
            Method::POST,
            &format!("/channels/{dm}/reset-thread"),
            json!({"expected_thread_epoch":1}),
            StatusCode::OK,
        )
        .await;
    assert_eq!(reset["message"]["thread_epoch"], 2);
    let (_, fresh) = finish_dm(&h, &project, dm, 2, &[]).await;
    assert_ne!(fresh, id);
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_native_claude_resumes_and_resets_context() {
    Box::pin(dm_lifecycle(CLAUDE)).await;
}

#[tokio::test]
async fn pg17_cli_daemon_native_codex_resumes_and_resets_context() {
    Box::pin(dm_lifecycle(CODEX)).await;
}

#[tokio::test]
async fn pg17_cli_daemon_native_acp_resumes_and_resets_context() {
    Box::pin(dm_lifecycle(ACP)).await;
}

#[tokio::test]
async fn pg17_cli_daemon_native_codex_steers_exact_attention_claim() {
    let Some(h) = Harness::load_with(false, Some(CODEX)).await else {
        return;
    };
    let project = h.project_fallback().await;
    fs::write(project.join(".fixture-hold"), "").unwrap();
    fs::write(project.join(".fixture-steer"), "").unwrap();
    let (daemon, _) = h.start(0).await;
    let card = h.card().await;
    let work = h.dispatch(card, "native-codex-work").await;
    let (claim, _, _) = h.running(work).await;
    let attention = h.attention(card).await;
    h.succeeded(attention).await;
    assert_eq!(h.running(work).await.0, claim);
    fs::write(project.join(".fixture-release"), "").unwrap();
    h.succeeded(work).await;
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_native_pty_adopts_real_fenced_fetch() {
    let Some(h) = Harness::load_with(false, Some(PTY)).await else {
        return;
    };
    let project = h.project_fallback().await;
    fs::write(project.join(".fixture-hold"), "").unwrap();
    fs::write(project.join(".fixture-cli"), h.cli.binary.to_str().unwrap()).unwrap();
    fs::write(project.join(".fixture-home"), h.cli.home.to_str().unwrap()).unwrap();
    let (daemon, _) = h.start(0).await;
    let dm = h.dm().await;
    h.post(dm, 1, "Adopt only after the Agent fetches this exact claim")
        .await;
    let delivery = h.channel_delivery(dm, 1, &[]).await;
    h.running(delivery).await; // the PTY adapter reports Running only after IPC confirms adoption
    let fetched: Value = eventually(async || {
        let bytes = fs::read(project.join(".fixture-fetched")).ok()?;
        serde_json::from_slice(&bytes).ok()
    })
    .await;
    assert_eq!(fetched["disposition"], "completed");
    assert_eq!(fetched["data"]["thread_epoch"], 1);
    assert_eq!(h.attempt(delivery, 1)["plan"]["channel"], "interactive-pty");
    // A terminal exit cannot attest business success. The stop path is bounded and
    // must never turn a successful input fetch into a successful delivery result.
    fs::write(project.join(".fixture-release"), "").unwrap();
    eventually(async || {
        h.run_jobs().await;
        let state: String = sqlx::query_scalar("SELECT state FROM deliveries WHERE id=$1")
            .bind(delivery)
            .fetch_one(&h.f.pool)
            .await
            .unwrap();
        assert_ne!(state, "succeeded");
        (state == "failed").then_some(())
    })
    .await;
    h.stop(daemon).await;
}

#[cfg(debug_assertions)]
#[tokio::test]
async fn pg17_cli_daemon_periodic_inventory_withdraws_channel_without_fetching_bindings() {
    let Some(h) = Harness::load_with(false, Some(CLAUDE)).await else {
        return;
    };
    let (daemon, _) = h
        .start_with(0, |command| {
            command.env("OWLSPACE_TEST_INVENTORY_INTERVAL_MS", "500");
        })
        .await;
    CLAUDE.check_projection(&h).await;
    let snapshot = h.machine.get_bindings().await.unwrap();
    h.traffic.deny_bindings.store(true, Ordering::Relaxed);
    let binding_reads = h.traffic.binding_reads.load(Ordering::Relaxed);
    fs::write(
        h.cli.fixture_path().unwrap().join("claude.version"),
        "9.8.8",
    )
    .unwrap();
    let path = format!("/machines/{}/agents/{}", snapshot.machine_id, h.agent);
    let state = eventually(async || {
        h.run_jobs().await;
        let agent = h
            .browser(Method::GET, &path, Value::Null, StatusCode::OK)
            .await;
        let state = &agent["observed_runtime_state"];
        state["effective"]["harness"]
            .is_null()
            .then(|| state.clone())
    })
    .await;
    assert_eq!(state["config_source"], "local_override");
    assert!(state["effective"]["channel"].is_null());
    let path = format!(
        "{BROWSER}/organizations/{}/machines/{}",
        h.f.scope.organization_id, snapshot.machine_id
    );
    let machine = expect(
        call(&h.f.app, Method::GET, &path, Value::Null, Some(&h.owner)).await,
        StatusCode::OK,
    )
    .await;
    assert!(
        machine["observed_runtime_capabilities"]["harnesses"]
            .as_array()
            .unwrap()
            .contains(&json!({"harness":"claude","available_channels":[],"version":"9.8.8"}))
    );
    let status = h.cli.run(&["daemon", "status"], None, 0).await;
    assert_eq!(
        status["data"]["profiles"][0]["unavailable_agents"], 1,
        "{status}"
    );
    assert_eq!(
        status["data"]["profiles"][0]["binding_version"],
        snapshot.binding_version
    );
    assert_eq!(
        h.traffic.binding_reads.load(Ordering::Relaxed),
        binding_reads
    );
    h.stop(daemon).await;
}
