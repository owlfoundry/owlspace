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
use crate::daemon::ipc::DeliveryInputFetched;

#[path = "../../../tests/fixtures/build.rs"]
mod fixture;

pub(super) fn fixture_bin() -> &'static Path {
    fixture::native(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/native.rs"
    )))
}

pub(super) fn launch(mode: &str, channel: &str) -> Launch {
    static CANDIDATES: std::sync::OnceLock<[&str; 1]> = std::sync::OnceLock::new();
    Launch {
        harness: "fixture",
        channel: crate::harnesses::HARNESSES
            .iter()
            .find_map(|spec| spec.channel(channel))
            .unwrap(),
        candidates: CANDIDATES.get_or_init(|| [fixture_bin().to_str().unwrap()]),
        installation: None,
        args: vec![mode.to_owned()],
        model: None,
        effort: None,
    }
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
        cwd: cwd.canonicalize().unwrap(),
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
async fn acp_negotiates_and_declines_permission() {
    let root = tempfile::tempdir().unwrap();
    let mut active = start(&Acp(launch("acp-permission", "acp")), root.path());
    let end = event(&mut active).await;
    assert!(
        matches!(&end, Event::Finished { outcome: TurnOutcome::Intervention { reason }, stop: StopEvidence::Quiescent } if reason == "acp_interactive_request_declined"),
        "{end:?}: {:?}",
        fs::read_to_string(root.path().join(".fixture-error"))
    );
    assert_eq!(
        fs::read_to_string(root.path().join("trace")).unwrap(),
        "verified"
    );
}

#[tokio::test]
async fn acp_loads_exact_session_in_pinned_project() {
    let root = tempfile::tempdir().unwrap();
    let adapter = Acp(launch("acp", "acp"));
    let mut active = start(&adapter, root.path());
    let id = adopted(&mut active, false).await;
    settled(&mut active, DeliveryOutcome::Succeeded).await;
    let mut resumed = adapter
        .start(turn(&adapter, root.path(), Some(id.clone())))
        .unwrap();
    assert_eq!(adopted(&mut resumed, false).await, id);
    settled(&mut resumed, DeliveryOutcome::Succeeded).await;
}

async fn acp_mcp_trial(same_origin: bool) {
    use tokio::{
        io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
        net::TcpListener,
    };

    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let mcp_url = if same_origin {
        format!("{origin}/api/mcp")
    } else {
        "https://other-origin.invalid/api/mcp".to_owned()
    };
    fs::write(root.path().join(".fixture-mcp-url"), &mcp_url).unwrap();
    let core = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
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
    let mode = if same_origin {
        "acp-http"
    } else {
        "acp-http-rejected"
    };
    let adapter = Acp(launch(mode, "acp"));
    let mut pinned = turn(&adapter, root.path(), None);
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
    adopted(&mut active, false).await;
    settled(&mut active, DeliveryOutcome::Succeeded).await;
    time::timeout(Duration::from_secs(2), core)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn acp_negotiates_only_same_origin_http_mcp() {
    acp_mcp_trial(true).await;
    acp_mcp_trial(false).await;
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
        .send(Command::Steer(followup, tx))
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
        .send(Command::Steer(next, tx))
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

async fn stop_with_writer(active: &mut ActiveInvocation, root: &Path, protocol_reply: bool) {
    assert!(root.join(".writer-ready").is_file());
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
    // If the writer survived, unblock it so it can leave evidence and exit.
    // This also cleans up a writer when a platform cannot verify its stop.
    fs::write(root.join(".writer-release"), "release").unwrap();
    assert!(
        time::timeout(Duration::from_millis(350), async {
            while !root.join(".writer-continued").is_file() {
                time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .is_err(),
        "the owned grandchild survived stop ({stop:?})"
    );
}

#[tokio::test]
async fn acp_cancel_error_with_live_grandchild_requires_owned_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let mut active = start(&Acp(launch("acp-writer", "acp")), root.path());
    adopted(&mut active, false).await;
    stop_with_writer(&mut active, root.path(), true).await;
}

#[tokio::test]
async fn claude_interrupt_result_with_live_grandchild_requires_owned_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let mut active = start(
        &Claude(launch("claude-writer", "headless-stream")),
        root.path(),
    );
    adopted(&mut active, false).await;
    stop_with_writer(&mut active, root.path(), true).await;
}

#[tokio::test]
async fn openclaw_one_shot_stop_with_live_grandchild_requires_owned_cleanup() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join(".fixture-writer"), "").unwrap();
    let adapter = OpenClaw(launch("openclaw-one-shot", "one-shot"));
    let pinned = turn(&adapter, root.path(), None);
    let fence = pinned.fetched.clone();
    let mut active = adapter.start(pinned).unwrap();
    time::timeout(Duration::from_secs(5), async {
        while !root.path().join(".writer-ready").is_file() || !super::observed_fetch(&fence) {
            time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(matches!(event(&mut active).await, Event::Running { .. }));
    stop_with_writer(&mut active, root.path(), false).await;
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
