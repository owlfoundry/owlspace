use crate::state::skills::MaterializedSkills;
use std::sync::Arc;

use std::{fs, path::Path, time::Duration};

use owlspace_types::dispatch::DeliveryOutcome;
use serde_json::json;
use tokio::{sync::oneshot, time};
use uuid::Uuid;

use super::{
    ActiveInvocation, Command, Event, InvocationRef, PinnedTurn, RuntimeAdapter, SteerResult,
    StopEvidence, TurnInput, TurnOutcome, acp::Acp, claude::Claude, codex::Codex, native::Launch,
    openclaw::OpenClaw, pi::Pi,
};
use crate::{daemon::ipc::DeliveryInputFetched, harnesses};

#[path = "../../../tests/fixtures/process.rs"]
mod test_process;

#[path = "../../../tests/fixtures/build.rs"]
mod fixture;
mod multi_root;

#[tokio::test]
async fn acp_options_are_ordered_and_rejected_resets_never_prompt() {
    use owlspace_types::fleet::WorkspaceDirectoryMode;

    for reset in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let mode = if reset {
            "acp-options-reset"
        } else {
            "acp-options"
        };
        let mut adapter = acp("a13n-harness-ui", mode);
        adapter.0.harness = "a13n-harness-ui";
        adapter.0.model = Some("next".into());
        adapter.0.effort = Some("high".into());
        let defaults = adapter.0.identity().unwrap();
        adapter.0.workspace_directory_mode = Some(WorkspaceDirectoryMode::Isolated);
        let isolated = adapter.0.identity().unwrap();
        assert_ne!(defaults, isolated);
        adapter.0.acp_config_options = [
            ("fast".into(), "on".into()),
            ("reasoning_mode".into(), "pro".into()),
        ]
        .into();
        assert_ne!(adapter.0.identity().unwrap(), isolated);

        let mut active = adapter.start(turn(&adapter, root.path(), None)).unwrap();
        if reset {
            assert!(matches!(
                event(&mut active).await,
                Event::Finished {
                    stop: StopEvidence::Quiescent,
                    ..
                }
            ));
        } else {
            assert!(
                matches!(event(&mut active).await, Event::Adopted { native_thread_id } if native_thread_id == "options-session")
            );
            let progress = event(&mut active).await;
            assert!(
                matches!(progress, Event::Running { .. }),
                "unexpected progress: {progress:?}"
            );
            settled(&mut active, DeliveryOutcome::Succeeded).await;
        }
        assert!(root.path().join("options-applied-in-order").is_file());
        assert_eq!(root.path().join("options-prompted").exists(), !reset);
    }
}

#[test]
fn production_adapter_windows() {
    assert_eq!(super::setup_timeout(false), Duration::from_secs(60));
    assert_eq!(super::setup_timeout(true), Duration::from_secs(300));
    assert_eq!(super::FIRST_ACTIVITY_TIMEOUT, Duration::from_secs(300));
    assert_eq!(super::stdio::WRITE, Duration::from_secs(10));
    assert_eq!(super::STEER_TIMEOUT, Duration::from_secs(15));
    assert_eq!(super::native::STOP_GRACE, Duration::from_secs(10));
}

pub(super) fn fixture_bin() -> &'static Path {
    fixture::native(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/native.rs"
    )))
}

pub(super) fn launch(mode: &str, channel: &str) -> Launch {
    fixture_launch(
        mode,
        harnesses::HARNESSES
            .iter()
            .find_map(|spec| spec.channel(channel))
            .unwrap(),
    )
}

fn fixture_launch(mode: &str, channel: &'static harnesses::ChannelSpec) -> Launch {
    static CANDIDATES: std::sync::OnceLock<[&str; 1]> = std::sync::OnceLock::new();
    Launch {
        harness: "fixture",
        channel,
        candidates: CANDIDATES.get_or_init(|| [fixture_bin().to_str().unwrap()]),
        installation: None,
        args: vec![mode.to_owned()],
        model: None,
        effort: None,
        workspace_directory_mode: None,
        acp_config_options: std::collections::BTreeMap::new(),
    }
}

fn acp(harness: &str, mode: &str) -> Acp {
    Acp(fixture_launch(
        mode,
        harnesses::find(harness).unwrap().channel("acp").unwrap(),
    ))
}

pub(super) fn turn(
    adapter: &impl RuntimeAdapter,
    cwd: &Path,
    resume_thread: Option<String>,
) -> PinnedTurn {
    let fetched = DeliveryInputFetched {
        alias: "fixture".parse().unwrap(),
        installation_id: Uuid::new_v4(),
        workspace_id: Uuid::new_v4(),
        agent_id: Uuid::new_v4(),
        delivery_id: Uuid::new_v4(),
        attempt_generation: 1,
        claim_generation: Uuid::new_v4(),
        carrier_epoch: 2,
    };
    PinnedTurn {
        account: None,
        observed_usage: None,
        session_options: None,
        cwd: cwd.canonicalize().unwrap(),
        additional_dirs: Vec::new(),
        state_root: None,
        invocation: InvocationRef { id: Uuid::new_v4() },
        runtime_identity: adapter.probe().unwrap(),
        remote_mcp: None,
        input: TurnInput {
            input_id: Uuid::new_v4(),
            delivery_id: fetched.delivery_id,
            attempt_generation: fetched.attempt_generation,
            claim_generation: fetched.claim_generation,
            carrier_epoch: fetched.carrier_epoch,
            run_fence: None,
            resume_thread,
            tool: vec!["owlspace".into(), "--profile".into(), "fixture".into()],
            skills: MaterializedSkills::default(),
            skill_catalog: Arc::from([]),
            skill_delivery_id: None,
            input: json!({"fixture":"delivery"}),
        },
        fetched,
    }
}

fn start(adapter: &impl RuntimeAdapter, root: &Path) -> ActiveInvocation {
    adapter.start(turn(adapter, root, None)).unwrap()
}

async fn event(active: &mut ActiveInvocation) -> Event {
    time::timeout(Duration::from_secs(6), active.events.recv())
        .await
        .unwrap()
        .unwrap()
}

async fn adopted(active: &mut ActiveInvocation, steer: bool) -> String {
    let Event::Adopted { native_thread_id } = event(active).await else {
        panic!("missing adoption");
    };
    assert!(
        matches!(event(active).await, Event::Running { steer: can_steer, confirmed_input: Some(_), .. } if steer == can_steer)
    );
    native_thread_id
}

async fn settled(active: &mut ActiveInvocation, expected: DeliveryOutcome) {
    let end = event(active).await;
    assert!(
        matches!(end, Event::Finished { outcome: TurnOutcome::ExplicitResult { outcome, .. }, stop: StopEvidence::Quiescent } if outcome == expected),
        "unexpected terminal event: {end:?}"
    );
}

#[tokio::test]
async fn claude_reads_usage_from_the_actual_turn_without_relaying_identity() {
    use super::accounts::{AccountTarget, observed::Observed};
    use owlspace_types::runtime_accounts::{ReportRuntimeAccounts, RuntimeAccountProvider};

    let root = tempfile::tempdir().unwrap();
    let adapter = Claude(launch("claude-account", "headless-stream"));
    let mut pinned = turn(&adapter, root.path(), None);
    let target = AccountTarget {
        workspace_id: pinned.fetched.workspace_id,
        agent_id: pinned.fetched.agent_id,
        model: None,
        slot_id: None,
        program: fixture_bin().to_path_buf(),
        runtime_identity: pinned.runtime_identity.clone(),
    };
    let observation = Observed::default();
    pinned.observed_usage = Some(observation.sink(
        RuntimeAccountProvider::Claude,
        crate::state::AgentKey {
            workspace_id: target.workspace_id,
            agent_id: target.agent_id,
        },
        2,
        pinned.runtime_identity.clone(),
    ));
    let mut active = adapter.start(pinned).unwrap();
    adopted(&mut active, false).await;
    settled(&mut active, DeliveryOutcome::Succeeded).await;
    let mut report = ReportRuntimeAccounts {
        local_registrations: Vec::new(),
        unregistered_slots: Vec::new(),
        binding_version: 3,
        sequence: 1,
        device_login_providers: Vec::new(),
        enabled: true,
        accounts: Vec::new(),
        links: Vec::new(),
        unconfirmed_slots: Vec::new(),
    };
    let targets = [target];
    observation.report(RuntimeAccountProvider::Claude, &targets, &mut report);
    assert_eq!(report.accounts.len(), 0);
    report.binding_version = 2;
    observation.report(RuntimeAccountProvider::Claude, &targets, &mut report);
    assert_eq!(report.accounts[0].usage.windows[0].used_percent, Some(56.0));
    assert_eq!(report.links[0].agent_id, targets[0].agent_id);
    assert!(
        !serde_json::to_string(&report)
            .unwrap()
            .contains("fixture-account")
    );
    let [mut target] = targets;
    target.runtime_identity.push_str("-changed-model");
    report.accounts.clear();
    report.links.clear();
    observation.report(RuntimeAccountProvider::Claude, &[target], &mut report);
    assert!(report.accounts.is_empty() && report.links.is_empty());
}

#[tokio::test]
async fn opencode_reads_console_limits_in_the_effective_acp_directory() {
    use super::accounts::{AccountTarget, observed::Observed};
    use owlspace_types::runtime_accounts::{
        ReportRuntimeAccounts, RuntimeAccountProvider, RuntimeQuotaBucket,
    };

    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("Project with spaces");
    fs::create_dir(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let mut adapter = acp("opencode", "acp-opencode-account");
    adapter.0.harness = "opencode";
    let mut pinned = turn(&adapter, &project, None);
    let target = AccountTarget {
        workspace_id: pinned.fetched.workspace_id,
        agent_id: pinned.fetched.agent_id,
        model: None,
        slot_id: None,
        program: fixture_bin().to_path_buf(),
        runtime_identity: pinned.runtime_identity.clone(),
    };
    let observation = Observed::default();
    pinned.observed_usage = Some(observation.sink(
        RuntimeAccountProvider::OpenCode,
        crate::state::AgentKey {
            workspace_id: target.workspace_id,
            agent_id: target.agent_id,
        },
        5,
        pinned.runtime_identity.clone(),
    ));
    let mut active = adapter.start(pinned).unwrap();
    adopted(&mut active, false).await;
    settled(&mut active, DeliveryOutcome::Succeeded).await;
    let mut report = ReportRuntimeAccounts {
        local_registrations: Vec::new(),
        unregistered_slots: Vec::new(),
        binding_version: 5,
        sequence: 1,
        device_login_providers: Vec::new(),
        enabled: true,
        accounts: Vec::new(),
        links: Vec::new(),
        unconfirmed_slots: Vec::new(),
    };
    let targets = [target];
    time::timeout(Duration::from_secs(5), async {
        loop {
            observation.report(RuntimeAccountProvider::OpenCode, &targets, &mut report);
            if !report.accounts.is_empty() {
                break;
            }
            time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let window = &report.accounts[0].usage.windows[0];
    assert_eq!(window.used_percent, Some(61.0));
    assert_eq!(window.bucket, Some(RuntimeQuotaBucket::OpenCodeWeekly));
    assert_eq!(report.links[0].agent_id, targets[0].agent_id);
    assert!(
        !serde_json::to_string(&report)
            .unwrap()
            .contains("fake-opencode-workspace")
    );
}

#[tokio::test]
async fn qwen_reports_only_the_bound_subscription_prompt_error() {
    use super::accounts::{AccountTarget, observed::Observed};
    use owlspace_types::runtime_accounts::{
        ReportRuntimeAccounts, RuntimeAccountProvider, RuntimeQuotaBucket,
    };

    let root = tempfile::tempdir().unwrap();
    let observed = Observed::default();
    for (mode, expected) in [
        ("acp-qwen-exhausted", true),
        ("acp-qwen-byok", false),
        ("acp-qwen-stale", false),
    ] {
        let mut adapter = acp("qwen-code", mode);
        adapter.0.harness = "qwen-code";
        let mut pinned = turn(&adapter, root.path(), None);
        let target = AccountTarget {
            workspace_id: pinned.fetched.workspace_id,
            agent_id: pinned.fetched.agent_id,
            model: None,
            slot_id: None,
            program: fixture_bin().to_path_buf(),
            runtime_identity: pinned.runtime_identity.clone(),
        };
        let provider = RuntimeAccountProvider::QwenCode;
        pinned.observed_usage = Some(observed.sink(
            provider,
            crate::state::AgentKey {
                workspace_id: target.workspace_id,
                agent_id: target.agent_id,
            },
            5,
            pinned.runtime_identity.clone(),
        ));
        let mut active = adapter.start(pinned).unwrap();
        assert!(matches!(event(&mut active).await, Event::Finished { .. }));
        let mut report = ReportRuntimeAccounts {
            local_registrations: Vec::new(),
            unregistered_slots: Vec::new(),
            binding_version: 5,
            sequence: 1,
            device_login_providers: Vec::new(),
            enabled: true,
            accounts: Vec::new(),
            links: Vec::new(),
            unconfirmed_slots: Vec::new(),
        };
        let targets = [target];
        observed.report(provider, &targets, &mut report);
        if expected {
            assert_eq!(report.accounts.len(), 1);
            let account = &report.accounts[0];
            assert!(!account.selectable);
            let window = &account.usage.windows[0];
            assert_eq!(window.bucket, Some(RuntimeQuotaBucket::QwenPlan));
            assert_eq!(window.used_percent, None);
            assert_eq!(report.links[0].agent_id, targets[0].agent_id);
            assert!(
                !serde_json::to_string(&report)
                    .unwrap()
                    .contains("private-qwen-request")
            );
        } else {
            assert!(report.accounts.is_empty() && report.links.is_empty());
        }
    }
}

#[tokio::test]
async fn codex_rejects_changed_slot_identity_before_resuming_a_thread() {
    let root = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let adapter = Codex(launch("codex", "app-server"));
    let mut pinned = turn(&adapter, root.path(), Some("previous-slot-thread".into()));
    pinned.account = Some(crate::state::NativeAccount {
        provider: owlspace_types::runtime_accounts::RuntimeAccountProvider::Codex,
        home: home.path().to_path_buf(),
        alias: None,
        fingerprint: "other-account".into(),
    });
    let mut active = adapter.start(pinned).unwrap();
    assert!(matches!(
        event(&mut active).await,
        Event::Finished {
            outcome: TurnOutcome::Intervention { .. },
            ..
        }
    ));
    assert!(!home.path().join("account-thread-request").exists());
}

#[tokio::test]
async fn acp_negotiates_and_declines_permission() {
    let root = tempfile::tempdir().unwrap();
    let mut active = start(&acp("opencode", "acp-permission"), root.path());
    let end = event(&mut active).await;
    assert!(
        matches!(
            &end,
            Event::Finished {
                outcome: TurnOutcome::AcpFailure(
                    owlspace_types::dispatch::DeliveryFailureReason::AcpInteractiveRequestDeclined
                ),
                stop: StopEvidence::Quiescent
            }
        ),
        "{end:?}: {:?}",
        fs::read_to_string(root.path().join(".fixture-error"))
    );
    assert_eq!(
        fs::read_to_string(root.path().join("trace")).unwrap(),
        "verified"
    );
}

#[tokio::test]
async fn acp_diagnostics_use_structured_error_codes_in_setup_and_prompt() {
    use owlspace_types::dispatch::DeliveryFailureReason as Reason;
    for (mode, code, data_code, expected) in [
        (
            "acp-setup-error",
            -32600,
            "acp_native_agent_required",
            Reason::AcpNativeAgentRequired,
        ),
        (
            "acp-setup-error",
            -32000,
            "vendor",
            Reason::AcpAuthenticationRequired,
        ),
        (
            "acp-prompt-error",
            -32000,
            "vendor",
            Reason::AcpAuthenticationRequired,
        ),
        (
            "acp-prompt-error",
            -32600,
            "authentication_required",
            Reason::AcpAuthenticationRequired,
        ),
        (
            "acp-prompt-error",
            -32600,
            "acp_native_agent_required",
            Reason::AcpNativeAgentRequired,
        ),
        (
            "acp-setup-error",
            -32603,
            "/private/local/path",
            Reason::AcpSessionUnavailable,
        ),
        (
            "acp-prompt-error",
            -32603,
            "/private/local/path",
            Reason::AcpPromptStartUnconfirmed,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join(".fixture-rpc-error"), json!({"code":code,"message":"acp_native_agent_required /home/private", "data":{"code":data_code}}).to_string()).unwrap();
        let mut active = start(&acp("opencode", mode), root.path());
        let end = event(&mut active).await;
        assert!(
            matches!(end, Event::Finished {outcome: TurnOutcome::AcpFailure(reason), stop: StopEvidence::Quiescent} if reason == expected),
            "{mode}: {end:?}"
        );
    }
}

#[tokio::test]
async fn malformed_prompt_completion_distinguishes_unconfirmed_start_from_uncertain_result() {
    let root = tempfile::tempdir().unwrap();
    let mut active = start(
        &acp("opencode", "acp-malformed-prompt-before-start"),
        root.path(),
    );
    assert!(matches!(
        event(&mut active).await,
        Event::Finished {
            outcome: TurnOutcome::AcpFailure(
                owlspace_types::dispatch::DeliveryFailureReason::AcpPromptStartUnconfirmed
            ),
            stop: StopEvidence::Quiescent
        }
    ));
    let mut active = start(
        &acp("opencode", "acp-malformed-prompt-after-start"),
        root.path(),
    );
    adopted(&mut active, false).await;
    assert!(matches!(
        event(&mut active).await,
        Event::Finished {
            outcome: TurnOutcome::Uncertain,
            stop: StopEvidence::Quiescent
        }
    ));
}

#[tokio::test]
async fn acp_declines_interactive_requests_during_setup_prompt_and_cancel() {
    for phase in ["setup", "prompt", "cancel"] {
        for request in [
            "session/request_permission",
            "elicitation/create",
            "cursor/ask_question",
            "ask_user_question",
            "fixture/unknown_request",
        ] {
            let root = tempfile::tempdir().unwrap();
            fs::write(root.path().join(".fixture-request"), request).unwrap();
            let adapter = acp("cursor", &format!("acp-interactive-{phase}"));
            let mut active = start(&adapter, root.path());
            if phase == "cancel" {
                adopted(&mut active, false).await;
                active.commands.send(Command::Stop(None)).await.unwrap();
            }
            let end = event(&mut active).await;
            assert!(
                matches!(&end, Event::Finished { outcome: TurnOutcome::AcpFailure(owlspace_types::dispatch::DeliveryFailureReason::AcpInteractiveRequestDeclined), stop: StopEvidence::Quiescent }),
                "{phase} {request}: {end:?}, fixture: {:?}",
                fs::read_to_string(root.path().join(".fixture-error"))
            );
            if phase != "setup" {
                assert_eq!(
                    fs::read_to_string(root.path().join("trace")).unwrap(),
                    "verified"
                );
            }
        }
    }
}

pub(super) async fn fixture_ready(root: &Path, name: &str) {
    time::timeout(Duration::from_secs(4), async {
        while !root.join(name).is_file() {
            time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "no {name}; fixture: {:?}",
            fs::read_to_string(root.join(".fixture-error"))
        )
    });
}

#[tokio::test]
async fn acp_load_replay_cannot_adopt_start_or_complete_the_current_turn() {
    let root = tempfile::tempdir().unwrap();
    let cwd = root.path();
    fs::write(cwd.join("fixture-resume"), "session").unwrap();
    fs::write(cwd.join(".fixture-hold"), "").unwrap();
    let adapter = acp("opencode", "acp-load-replay");
    let mut active = adapter
        .start(turn(&adapter, cwd, Some("fixture-resume".into())))
        .unwrap();
    fixture_ready(cwd, ".fixture-prompted").await;
    assert!(
        active.events.try_recv().is_err(),
        "replay proved current activity"
    );
    fs::write(cwd.join(".fixture-release"), "").unwrap();
    // The fixture replies with a failed terminal result and no current-turn updates.
    // Adopted or Running before Finished would have come from the replay.
    settled(&mut active, DeliveryOutcome::Failed).await;
}

#[tokio::test]
async fn acp_loads_exact_session_in_pinned_project() {
    let root = tempfile::tempdir().unwrap();
    let adapter = acp("opencode", "acp");
    let mut active = start(&adapter, root.path());
    let id = adopted(&mut active, false).await;
    settled(&mut active, DeliveryOutcome::Succeeded).await;
    let mut resumed = adapter
        .start(turn(&adapter, root.path(), Some(id.clone())))
        .unwrap();
    assert_eq!(adopted(&mut resumed, false).await, id);
    settled(&mut resumed, DeliveryOutcome::Succeeded).await;
}

async fn acp_mcp_trial(harness: &str, mode: &str, same_origin: bool) {
    use tokio::{
        io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
        net::TcpListener,
    };

    let root = tempfile::tempdir().unwrap();
    let (cwd, additional_dirs) = if mode.starts_with("acp-a13n-roots-") {
        let primary = root.path().join("frontend");
        let additional = root.path().join("backend");
        for path in [&primary, &additional] {
            fs::create_dir(path).unwrap();
        }
        (
            primary.canonicalize().unwrap(),
            vec![additional.canonicalize().unwrap()],
        )
    } else {
        (root.path().to_owned(), Vec::new())
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let mcp_url = if same_origin {
        format!("{origin}/api/mcp")
    } else {
        "https://other-origin.invalid/api/mcp".to_owned()
    };
    fs::write(cwd.join(".fixture-mcp-url"), &mcp_url).unwrap();
    let accepted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = accepted.clone();
    let (settled_tx, mut settled_rx) = oneshot::channel();
    let core = tokio::spawn(async move {
        let stream = match tokio::select! {
            biased;
            accepted = listener.accept() => Some(accepted),
            _ = &mut settled_rx => None,
        } {
            Some(stream) => stream.unwrap().0,
            None => return,
        };
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut stream = BufReader::new(stream);
        let mut request = String::new();
        stream.read_line(&mut request).await.unwrap();
        assert_eq!(request, "GET /api/machine/capabilities HTTP/1.1\r\n");
        loop {
            let mut header = String::new();
            assert_ne!(stream.read_line(&mut header).await.unwrap(), 0);
            if header == "\r\n" {
                break;
            }
            assert!(!header.to_ascii_lowercase().starts_with("authorization:"));
        }
        let response = json!({"tenancy_mode":"single_organization","auth_local_password":true,
            "auth_owlauth":false,"api_capabilities":[],"mcp_url":mcp_url})
        .to_string();
        stream.get_mut().write_all(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
            response.len()
        ).as_bytes()).await.unwrap();
    });
    let adapter = acp(harness, mode);
    let mut pinned = turn(&adapter, &cwd, None);
    pinned.additional_dirs = additional_dirs;
    let credentials = crate::state::tests::testing_credentials(pinned.cwd.join("owlspace-state"));
    credentials
        .put(
            crate::state::CredentialIdentity::Agent {
                workspace_id: pinned.fetched.workspace_id,
                agent_id: pinned.fetched.agent_id,
            },
            crate::state::Secret::new("owls_agent_fixture".into()),
        )
        .unwrap();
    pinned.remote_mcp = Some(super::RemoteMcp {
        origin,
        credentials,
    });
    let mut active = adapter.start(pinned).unwrap();
    if mode == "acp-a13n-roots-unadvertised" {
        settled(&mut active, DeliveryOutcome::MultiRootUnsupported).await;
        assert!(cwd.join("acp-capabilities-sent").is_file());
    } else {
        adopted(&mut active, harness == "a13n-harness-ui").await;
        settled(&mut active, DeliveryOutcome::Succeeded).await;
    }
    let _ = settled_tx.send(());
    time::timeout(Duration::from_secs(2), core)
        .await
        .expect("capabilities listener finished after invocation settled")
        .unwrap();
    assert_eq!(
        accepted.load(std::sync::atomic::Ordering::Relaxed),
        usize::from(matches!(
            mode,
            "acp-http" | "acp-http-rejected" | "acp-a13n-roots-http"
        )),
        "unexpected HTTP MCP capabilities connection from {harness} ({mode})"
    );
}

#[tokio::test]
async fn acp_negotiates_only_same_origin_http_mcp() {
    acp_mcp_trial("opencode", "acp-http", true).await;
    acp_mcp_trial("opencode", "acp-http-rejected", false).await;
}

#[tokio::test]
async fn a13n_acp_negotiates_additional_directories_and_authenticated_http_mcp() {
    for mode in [
        "acp-a13n-roots-http",
        "acp-a13n-roots-no-http",
        "acp-a13n-roots-unadvertised",
    ] {
        acp_mcp_trial("a13n-harness-ui", mode, true).await;
    }
}

#[tokio::test]
async fn acp_scoped_child_does_not_offer_http_mcp() {
    acp_mcp_trial("qwen-code", "acp-scoped", true).await;
}

#[tokio::test]
async fn a13n_acp_steer_waits_for_exact_acceptance_not_the_rpc_ack() {
    let root = tempfile::tempdir().unwrap();
    let (mut active, id, mut reply) = a13n_steer(root.path(), "acp-a13n-steer").await;
    fixture_ready(root.path(), ".fixture-steer-ack").await;
    assert!(
        time::timeout(Duration::from_millis(120), &mut reply)
            .await
            .is_err()
    );
    fs::write(root.path().join("incorporate"), "ready").unwrap();
    assert_eq!(
        time::timeout(Duration::from_secs(3), reply)
            .await
            .unwrap()
            .unwrap(),
        SteerResult::Incorporated(id)
    );
    stop_acp(&mut active).await;
}

#[tokio::test]
async fn a13n_acp_steer_returns_the_negative_disposition() {
    for (mode, expected) in [
        (
            "acp-a13n-steer-not-delivered",
            SteerResult::NotIncorporatedNoLateArrival,
        ),
        ("acp-a13n-steer-unknown", SteerResult::Unknown),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (mut active, _, reply) = a13n_steer(root.path(), mode).await;
        assert_eq!(
            time::timeout(Duration::from_secs(3), reply)
                .await
                .unwrap()
                .unwrap(),
            expected,
            "{mode}"
        );
        stop_acp(&mut active).await;
    }
}

#[tokio::test]
async fn a13n_acp_steer_reports_unknown_on_timeout_error_and_disconnect() {
    for mode in [
        "acp-a13n-steer-timeout",
        "acp-a13n-steer-error",
        "acp-a13n-steer-disconnect",
    ] {
        let root = tempfile::tempdir().unwrap();
        let (mut active, _, reply) = a13n_steer(root.path(), mode).await;
        assert_eq!(
            time::timeout(Duration::from_secs(3), reply)
                .await
                .unwrap()
                .unwrap(),
            SteerResult::Unknown,
            "{mode}"
        );
        if mode == "acp-a13n-steer-disconnect" {
            assert!(matches!(
                event(&mut active).await,
                Event::Finished {
                    outcome: TurnOutcome::Uncertain,
                    stop: StopEvidence::Quiescent
                }
            ));
        } else {
            stop_acp(&mut active).await;
        }
    }
}

async fn a13n_steer(
    cwd: &Path,
    mode: &str,
) -> (ActiveInvocation, Uuid, oneshot::Receiver<SteerResult>) {
    let adapter = acp("a13n-harness-ui", mode);
    let pinned = turn(&adapter, cwd, None);
    fs::write(
        cwd.join(".fixture-input-id"),
        pinned.input.input_id.to_string(),
    )
    .unwrap();
    let input_id = Uuid::new_v4();
    let followup = TurnInput {
        input_id,
        ..pinned.input.clone()
    };
    let mut active = adapter.start(pinned).unwrap();
    adopted(&mut active, true).await;
    let (tx, rx) = oneshot::channel();
    active
        .commands
        .send(Command::Steer(Box::new(followup), tx))
        .await
        .unwrap();
    (active, input_id, rx)
}

async fn stop_acp(active: &mut ActiveInvocation) {
    active.commands.send(Command::Stop(None)).await.unwrap();
    assert!(matches!(
        event(active).await,
        Event::Finished {
            outcome: TurnOutcome::Interrupted,
            stop: StopEvidence::Quiescent
        }
    ));
}

#[tokio::test]
async fn codex_checks_exact_turn_steer_and_interrupt() {
    let root = tempfile::tempdir().unwrap();
    let adapter = Codex(launch("codex-steer", "app-server"));
    let pinned = turn(&adapter, root.path(), None);
    let followup = TurnInput {
        input_id: Uuid::new_v4(),
        ..pinned.input.clone()
    };
    let id = followup.input_id;
    let mut active = adapter.start(pinned).unwrap();
    assert_eq!(adopted(&mut active, true).await, "fixture-codex-0");
    let (tx, mut rx) = oneshot::channel();
    active
        .commands
        .send(Command::Steer(Box::new(followup), tx))
        .await
        .unwrap();
    assert!(
        time::timeout(Duration::from_millis(120), &mut rx)
            .await
            .is_err(),
        "ACK and stale turn are not exact incorporation"
    );
    fs::write(root.path().join("incorporate"), "ready").unwrap();
    assert_eq!(
        time::timeout(Duration::from_secs(3), rx)
            .await
            .unwrap()
            .unwrap(),
        SteerResult::Incorporated(id)
    );
    active.commands.send(Command::Stop(None)).await.unwrap();
    assert!(matches!(
        event(&mut active).await,
        Event::Finished {
            outcome: TurnOutcome::Interrupted,
            stop: StopEvidence::Quiescent
        }
    ));
}

#[tokio::test]
async fn codex_ignores_foreign_terminal_event_and_reopens_exact_thread() {
    let root = tempfile::tempdir().unwrap();
    let adapter = Codex(launch("codex", "app-server"));
    let mut active = start(&adapter, root.path());
    let id = adopted(&mut active, true).await;
    settled(&mut active, DeliveryOutcome::Succeeded).await;
    let mut resumed = adapter
        .start(turn(&adapter, root.path(), Some(id.clone())))
        .unwrap();
    assert_eq!(adopted(&mut resumed, true).await, id);
    settled(&mut resumed, DeliveryOutcome::Succeeded).await;
}

#[tokio::test]
async fn codex_approval_is_declined_then_interrupted() {
    let root = tempfile::tempdir().unwrap();
    let mut active = start(
        &Codex(launch("codex-permission", "app-server")),
        root.path(),
    );
    adopted(&mut active, true).await;
    assert!(
        matches!(event(&mut active).await, Event::Finished { outcome: TurnOutcome::Intervention { reason }, stop: StopEvidence::Quiescent } if reason == "codex_interactive_request_declined")
    );
}

#[tokio::test]
async fn claude_stream_requires_exact_terminal_result_and_resumes_exact_session() {
    let root = tempfile::tempdir().unwrap();
    let adapter = Claude(launch("claude", "headless-stream"));
    let mut active = start(&adapter, root.path());
    let id = adopted(&mut active, false).await;
    settled(&mut active, DeliveryOutcome::Succeeded).await;
    let adapter = Claude(launch("claude-error", "headless-stream"));
    let mut resumed = adapter
        .start(turn(&adapter, root.path(), Some(id.clone())))
        .unwrap();
    assert_eq!(adopted(&mut resumed, false).await, id);
    settled(&mut resumed, DeliveryOutcome::Failed).await;
}

#[tokio::test]
async fn claude_crash_after_submission_does_not_prove_execution_or_reconciliation() {
    let root = tempfile::tempdir().unwrap();
    let adapter = Claude(launch("claude-lost", "headless-stream"));
    let mut active = start(&adapter, root.path());
    assert!(matches!(
        event(&mut active).await,
        Event::Finished {
            outcome: TurnOutcome::Uncertain,
            stop: StopEvidence::Quiescent
        }
    ));
    assert_eq!(
        adapter.reconcile(&active.invocation, Uuid::new_v4()),
        SteerResult::Unknown
    );
}

#[tokio::test]
async fn claude_declines_permission_without_running_a_turn() {
    let root = tempfile::tempdir().unwrap();
    let mut active = start(
        &Claude(launch("claude-permission", "headless-stream")),
        root.path(),
    );
    assert!(
        matches!(event(&mut active).await, Event::Finished { outcome: TurnOutcome::Intervention { reason }, stop: StopEvidence::Quiescent } if reason == "claude_interactive_request_declined")
    );
}

#[tokio::test]
async fn pi_checks_session_and_clears_the_queue_before_abort() {
    let root = tempfile::tempdir().unwrap();
    let mut active = start(&Pi(launch("pi", "rpc")), root.path());
    assert!(
        matches!(event(&mut active).await, Event::Finished { outcome: TurnOutcome::Intervention { reason }, stop: StopEvidence::Quiescent } if reason == "pi_extension_ui_declined")
    );
    assert_eq!(
        fs::read_to_string(root.path().join("trace")).unwrap(),
        "verified"
    );
}

#[tokio::test]
async fn pi_waits_for_exact_prompt_steer_and_settled_idle_session() {
    let root = tempfile::tempdir().unwrap();
    let adapter = Pi(launch("pi-steer", "rpc"));
    let pinned = turn(&adapter, root.path(), None);
    let next = TurnInput {
        input_id: Uuid::new_v4(),
        ..pinned.input.clone()
    };
    let id = next.input_id;
    let mut active = adapter.start(pinned).unwrap();
    assert!(
        time::timeout(Duration::from_millis(120), active.events.recv())
            .await
            .is_err()
    );
    fs::write(root.path().join("prompt-active"), "").unwrap();
    assert!(matches!(
        event(&mut active).await,
        Event::Running { steer: true, .. }
    ));
    let (tx, mut rx) = oneshot::channel();
    active
        .commands
        .send(Command::Steer(Box::new(next), tx))
        .await
        .unwrap();
    assert!(
        time::timeout(Duration::from_millis(120), &mut rx)
            .await
            .is_err()
    );
    fs::write(root.path().join("steer-active"), "").unwrap();
    assert_eq!(
        time::timeout(Duration::from_secs(3), rx)
            .await
            .unwrap()
            .unwrap(),
        SteerResult::Incorporated(id)
    );
    let Event::Adopted { native_thread_id } = event(&mut active).await else {
        panic!("Pi session not adopted after idle verification");
    };
    let session: serde_json::Value = serde_json::from_str(&native_thread_id).unwrap();
    assert_eq!(session["id"], "fixture-id");
    settled(&mut active, DeliveryOutcome::Succeeded).await;
}

#[tokio::test]
async fn pi_stop_preserves_verified_natural_completion() {
    let root = tempfile::tempdir().unwrap();
    let mut active = start(&Pi(launch("pi-end-on-stop", "rpc")), root.path());
    assert!(matches!(event(&mut active).await, Event::Running { .. }));
    active.commands.send(Command::Stop(None)).await.unwrap();
    assert!(matches!(event(&mut active).await, Event::Adopted { .. }));
    settled(&mut active, DeliveryOutcome::Succeeded).await;
}

#[cfg(unix)]
#[tokio::test]
async fn pty_ignores_wrong_fence_and_adopts_exact_fetch_before_bounded_stop() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join(".fixture-hold"), "").unwrap();
    let adapter = Claude(launch("claude-pty", "interactive-pty"));
    let pinned = turn(&adapter, root.path(), None);
    let fence = pinned.fetched.clone();
    let mut active = adapter.start(pinned).unwrap();
    let mut wrong = fence.clone();
    wrong.carrier_epoch += 1;
    assert!(!super::observed_fetch(&wrong));
    assert!(
        time::timeout(Duration::from_millis(120), active.events.recv())
            .await
            .is_err()
    );
    assert!(super::observed_fetch(&fence));
    assert!(Uuid::parse_str(&adopted(&mut active, false).await).is_ok());
    active.commands.send(Command::Stop(None)).await.unwrap();
    assert!(matches!(
        event(&mut active).await,
        Event::Finished {
            outcome: TurnOutcome::Interrupted,
            stop: StopEvidence::Quiescent
        }
    ));
}

async fn writer_control(root: &Path) -> tokio::net::TcpListener {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    fs::write(
        root.join(".writer-control"),
        listener.local_addr().unwrap().to_string(),
    )
    .unwrap();
    listener
}

async fn accept_writer(listener: &tokio::net::TcpListener) -> tokio::net::TcpStream {
    time::timeout(Duration::from_secs(5), listener.accept())
        .await
        .expect("grandchild connected to its exclusive control socket")
        .unwrap()
        .0
}

async fn stop_with_writer(
    active: &mut ActiveInvocation,
    root: &Path,
    mut control: tokio::net::TcpStream,
    protocol_reply: bool,
) {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    active.commands.send(Command::Stop(None)).await.unwrap();
    let Event::Finished {
        outcome: TurnOutcome::Interrupted,
        stop,
    } = event(active).await
    else {
        panic!("missing interrupted result");
    };
    if protocol_reply {
        assert!(root.join(".writer-terminal").is_file());
    }
    assert!(matches!(
        stop,
        StopEvidence::Quiescent | StopEvidence::Unknown
    ));

    // A surviving writer acknowledges release before exiting. A writer killed by
    // the adapter instead produces EOF without ever acknowledging the command.
    let _ = control.write_all(b"release").await;
    let mut byte = [0];
    let closed = time::timeout(Duration::from_secs(3), control.read(&mut byte))
        .await
        .expect("owned grandchild closed its control socket");
    assert!(
        matches!(closed, Ok(0))
            || closed.as_ref().is_err_and(|error| {
                matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                )
            }),
        "the owned grandchild survived stop ({stop:?}): {closed:?}"
    );
}

#[tokio::test]
async fn acp_cancel_error_with_live_grandchild_requires_owned_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let control = writer_control(root.path()).await;
    let mut active = start(&acp("opencode", "acp-writer"), root.path());
    adopted(&mut active, false).await;
    stop_with_writer(
        &mut active,
        root.path(),
        accept_writer(&control).await,
        true,
    )
    .await;
}

#[tokio::test]
async fn claude_interrupt_result_with_live_grandchild_requires_owned_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let control = writer_control(root.path()).await;
    let mut active = start(
        &Claude(launch("claude-writer", "headless-stream")),
        root.path(),
    );
    adopted(&mut active, false).await;
    stop_with_writer(
        &mut active,
        root.path(),
        accept_writer(&control).await,
        true,
    )
    .await;
}

#[tokio::test]
async fn openclaw_one_shot_stop_with_live_grandchild_requires_owned_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let control = writer_control(root.path()).await;
    fs::write(root.path().join(".fixture-writer"), "").unwrap();
    let adapter = OpenClaw(launch("openclaw-one-shot", "one-shot"));
    let pinned = turn(&adapter, root.path(), None);
    let fence = pinned.fetched.clone();
    let mut active = adapter.start(pinned).unwrap();
    let writer = accept_writer(&control).await;
    assert!(
        super::observed_fetch(&fence),
        "one-shot registered the fetch fence before launching"
    );
    assert!(matches!(event(&mut active).await, Event::Running { .. }));
    stop_with_writer(&mut active, root.path(), writer, false).await;
}

#[tokio::test]
async fn openclaw_one_shot_requires_fenced_fetch_and_matching_terminal_document() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join(".fixture-hold"), "").unwrap();
    let adapter = OpenClaw(launch("openclaw-one-shot", "one-shot"));
    let pinned = turn(&adapter, root.path(), None);
    let fence = pinned.fetched.clone();
    let mut active = adapter.start(pinned).unwrap();
    time::timeout(Duration::from_secs(4), async {
        while !super::observed_fetch(&fence) {
            time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(matches!(
        event(&mut active).await,
        Event::Running { steer: false, .. }
    ));
    fs::write(root.path().join(".fixture-release"), "").unwrap();
    settled(&mut active, DeliveryOutcome::Succeeded).await;
}

#[tokio::test]
async fn claude_stream_receives_only_the_materialized_scope_roots() {
    let root = tempfile::tempdir().unwrap();
    let adapter = Claude(launch("claude-skills", "headless-stream"));
    let organization = root.path().join("organization");
    let workspace = root.path().join("workspace");
    let personal = root.path().join("personal");
    for (has_organization, has_personal) in
        [(true, true), (true, false), (false, true), (false, false)]
    {
        let mut pinned = turn(&adapter, root.path(), None);
        pinned.input.skills = MaterializedSkills {
            organization_dir: has_organization.then(|| organization.clone()),
            workspace_dir: Some(workspace.clone()),
            personal_dir: has_personal.then(|| personal.clone()),
            ..MaterializedSkills::default()
        };
        let prompt = pinned.input.prompt();
        assert_eq!(prompt.contains("organization_dir"), has_organization);
        assert!(prompt.contains("workspace_dir"));
        assert_eq!(prompt.contains("personal_dir"), has_personal);
        let mut active = adapter.start(pinned).unwrap();
        assert_eq!(active.personal_skills_mounted, has_personal);
        adopted(&mut active, false).await;
        settled(&mut active, DeliveryOutcome::Succeeded).await;
        let trace = fs::read_to_string(root.path().join("skill-launch")).unwrap();
        let org = organization.display();
        let ws = workspace.display();
        let pv = personal.display();
        assert_eq!(
            trace,
            match (has_organization, has_personal) {
                (true, true) => format!("{pv}|{ws}|{org}\n{org}\n{ws}\n{pv}"),
                (true, false) => format!("{ws}|{org}\n{org}\n{ws}\n"),
                (false, false) => format!("{ws}\n\n{ws}\n"),
                (false, true) => format!("{pv}|{ws}\n\n{ws}\n{pv}"),
            }
        );
    }
}

#[tokio::test]
async fn claude_stream_still_runs_after_skill_service_failure() {
    use crate::state::{Secret, StateHome, skills::SkillSource};
    use owlspace_client::OwlSpaceClient;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            request.push(socket.read_u8().await.unwrap());
        }
        assert!(
            String::from_utf8(request)
                .unwrap()
                .contains("/skills HTTP/1.1")
        );
        socket
            .write_all(
                b"HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
    });
    let root = tempfile::tempdir().unwrap();
    let adapter = Claude(launch("claude-skills", "headless-stream"));
    let mut pinned = turn(&adapter, root.path(), None);
    let home = StateHome::open(root.path().canonicalize().unwrap().join("state")).unwrap();
    let alias = pinned.fetched.alias.clone();
    let workspace = pinned.fetched.workspace_id;
    let agent = pinned.fetched.agent_id;
    let org = Uuid::new_v4();
    let profile = home
        .create_trial_profile(
            &alias,
            &origin,
            org,
            workspace,
            agent,
            Secret::new("owls_agent_fixture".into()),
        )
        .unwrap();
    let state = home.profile(&alias).unwrap();
    let integration = state.integration(&alias, profile.installation_id, workspace, agent);
    pinned.input.input = json!({"context":{"skills":[{
        "scope":"personal","slug":"fixture","digest":"expected","description":"fixture"
    }]}});
    pinned.input.skill_catalog =
        serde_json::from_value::<Vec<_>>(pinned.input.input["context"]["skills"].clone())
            .unwrap()
            .into();
    pinned.input.skills =
        crate::daemon::skills::launch(&integration, &pinned.input.skill_catalog, || {
            Ok(SkillSource {
                client: OwlSpaceClient::new(&origin).unwrap(),
                org,
                workspace,
                token: Secret::new("owls_machine_fixture".into()),
                delivery_id: None,
            })
        })
        .await;
    server.await.unwrap();
    assert!(pinned.input.skills.is_empty());
    let prompt = pinned.input.prompt();
    assert!(!prompt.contains("organization_dir"));
    assert!(!prompt.contains("workspace_dir"));
    assert!(!prompt.contains("personal_dir"));
    assert!(prompt.contains(&format!(
        "skills read --delivery {}",
        pinned.input.delivery_id
    )));
    let mut active = adapter.start(pinned).unwrap();
    assert!(!active.personal_skills_mounted);
    adopted(&mut active, false).await;
    settled(&mut active, DeliveryOutcome::Succeeded).await;
    assert_eq!(
        fs::read_to_string(root.path().join("skill-launch")).unwrap(),
        "\n\n\n"
    );
}

#[test]
fn native_and_pty_connector_hints_use_the_original_delivery_when_available() {
    let directory = tempfile::tempdir().unwrap();
    let mut input = turn(&acp("opencode", "acp-http"), directory.path(), None).input;
    let workspace = Uuid::new_v4();
    input
        .tool
        .extend(["--workspace".into(), workspace.to_string()]);
    let original = Uuid::new_v4();
    for render in [TurnInput::prompt, super::pty::launch_prompt] {
        input.input = json!({"context": {"connectors": []}});
        input.skill_delivery_id = None;
        assert!(!render(&input).contains("connectors discover"));
        input.input["context"]["connectors"] = json!([{"slug":"fixture"}]);
        assert!(render(&input).contains(&format!(
            "connectors discover <query> --delivery {}",
            input.delivery_id
        )));
        input.skill_delivery_id = Some(original);
        let prompt = render(&input);
        assert!(prompt.contains(&format!(
            "`workspace_id: {workspace}`, `delivery_id: {original}`"
        )));
        assert!(prompt.contains(&format!(
            "connectors discover <query> --delivery {original}"
        )));
        assert!(prompt.contains(&format!("skills list --delivery {original}")));
    }
}

#[test]
fn channel_prompts_include_a_scoped_visible_send_and_only_reply_to_real_triggers() {
    let directory = tempfile::tempdir().unwrap();
    let mut input = turn(&acp("opencode", "acp-http"), directory.path(), None).input;
    let channel = Uuid::new_v4();
    let parent = Uuid::new_v4();
    for render in [TurnInput::prompt, super::pty::launch_prompt] {
        input.input = json!({"kind":"channel", "channel_id":channel, "thread_epoch":9});
        let dm = render(&input);
        assert!(dm.contains(&format!("--channel {channel} channel send --expected-thread-epoch 9 --idempotency-key reply:{} --body", input.delivery_id)));
        assert!(!dm.contains("--reply-to-message-id"));
        input.input["trigger_ref"] = json!({"id":parent});
        assert!(render(&input).contains(&format!("--reply-to-message-id {parent} --body")));
    }
}
