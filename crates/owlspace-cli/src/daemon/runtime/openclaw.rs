use std::{
    future::Future,
    io,
    net::{Ipv4Addr, TcpListener},
    path::Path,
    time::Duration,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::{Ed25519KeyPair, KeyPair},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{process::Command, time};
use uuid::Uuid;

use super::{
    ActiveInvocation, InvocationRef, PinnedTurn, RuntimeAdapter, SETUP_TIMEOUT, SteerResult,
    TurnOutcome,
    fetch::FetchNotice,
    native::{Driver, Launch, explicit, intervention, invalid, required_str},
    process::Tree,
    setup_timeout,
    stdio::Stdio,
    supervisor::{self, TurnEvent, TurnLoop},
    websocket::Ws,
};

const GATEWAY_PROTOCOL: u64 = 3;
const SCOPES: [&str; 2] = ["operator.read", "operator.write"];
const AGENT: &str = "main";

pub(super) struct OpenClaw(pub Launch);

impl RuntimeAdapter for OpenClaw {
    fn probe(&self) -> Option<String> {
        if self.0.channel.protocol != crate::harnesses::Protocol::OpenClawOneShot
            && !cfg!(target_os = "linux")
        {
            // No peer-process attestation is implemented on this platform.
            return None;
        }
        self.0.identity()
    }

    fn start(&self, turn: PinnedTurn) -> io::Result<ActiveInvocation> {
        let mut command = self.0.command(&turn)?;
        let (active, driver) = Driver::open(&turn);
        let (model, effort) = (self.0.model.clone(), self.0.effort.clone());
        if self.0.channel.protocol == crate::harnesses::Protocol::OpenClawOneShot {
            tokio::spawn(one_shot(command, turn, driver, effort));
        } else {
            if !cfg!(target_os = "linux") {
                return Err(io::ErrorKind::Unsupported.into());
            }
            let token = gateway_token()?;
            // The installed gateway rejects --port 0. Do not use --force or
            // attach to a preexisting configured gateway if this port is taken.
            let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
                .local_addr()?
                .port();
            command
                .arg("--port")
                .arg(port.to_string())
                .env("OPENCLAW_GATEWAY_TOKEN", &token);
            let tree = Tree::spawn(command, false)?;
            tokio::spawn(gateway(tree, turn, driver, port, token, model, effort));
        }
        Ok(active)
    }

    fn reconcile(&self, _: &InvocationRef, _: Uuid) -> SteerResult {
        SteerResult::Unknown
    }
}

fn gateway_token() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| invalid())?;
    Ok(hex::encode(bytes))
}

fn scope_payload(
    device_id: &str,
    signed_at: i64,
    token: &str,
    nonce: &str,
    platform: &str,
) -> String {
    format!(
        "v3|{device_id}|gateway-client|backend|operator|{}|{signed_at}|{token}|{nonce}|{platform}|",
        SCOPES.join(",")
    )
}

fn connect_params(token: &str, nonce: &str) -> io::Result<Value> {
    if nonce.contains('|') {
        return Err(invalid());
    }
    let rng = SystemRandom::new();
    let doc = Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| invalid())?;
    let key = Ed25519KeyPair::from_pkcs8(doc.as_ref()).map_err(|_| invalid())?;
    let public = key.public_key().as_ref();
    let device = hex::encode(Sha256::digest(public));
    let platform = if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        std::env::consts::OS
    };
    let signed_at =
        i64::try_from(::time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000)
            .map_err(|_| invalid())?;
    let payload = scope_payload(&device, signed_at, token, nonce, platform);
    let signature = key.sign(payload.as_bytes());
    Ok(
        json!({"minProtocol":GATEWAY_PROTOCOL,"maxProtocol":GATEWAY_PROTOCOL,
        "client":{"id":"gateway-client","mode":"backend","version":env!("CARGO_PKG_VERSION"),"platform":platform},
        "role":"operator","scopes":SCOPES,"auth":{"token":token},
        "device":{"id":device,"publicKey":URL_SAFE_NO_PAD.encode(public),"signature":URL_SAFE_NO_PAD.encode(signature.as_ref()),"signedAt":signed_at,"nonce":nonce}}),
    )
}

async fn request(ws: &mut Ws, method: &str, params: Value) -> io::Result<String> {
    let id = Uuid::new_v4().to_string();
    ws.send(&json!({"type":"req","id":id,"method":method,"params":params}))
        .await?;
    Ok(id)
}

fn reply<'a>(frame: &'a Value, id: &str) -> Option<io::Result<&'a Value>> {
    if frame["type"] != "res" || frame["id"] != id {
        return None;
    }
    Some(if frame["ok"] == true {
        frame.get("payload").ok_or_else(invalid)
    } else {
        Err(io::ErrorKind::PermissionDenied.into())
    })
}

async fn call(ws: &mut Ws, method: &str, params: Value) -> io::Result<Value> {
    let id = request(ws, method, params).await?;
    loop {
        let frame = ws.next().await?;
        if let Some(result) = reply(&frame, &id) {
            return result.cloned();
        }
    }
}

async fn connect(port: u16, owner: u32, token: &str) -> io::Result<Ws> {
    let ws = loop {
        match Ws::connect(port, owner).await {
            Ok(ws) => break ws,
            Err(err) if err.kind() == io::ErrorKind::ConnectionRefused => {
                time::sleep(Duration::from_millis(75)).await;
            }
            Err(err) => return Err(err),
        }
    };
    handshake(ws, token).await
}

async fn handshake(mut ws: Ws, token: &str) -> io::Result<Ws> {
    let challenge = ws.next().await?;
    if challenge["type"] != "event" || challenge["event"] != "connect.challenge" {
        return Err(invalid());
    }
    let nonce = required_str(&challenge["payload"]["nonce"])?;
    let hello = call(&mut ws, "connect", connect_params(token, nonce)?).await?;
    if hello["type"] != "hello-ok"
        || hello["protocol"] != GATEWAY_PROTOCOL
        || !hello["features"]["methods"]
            .as_array()
            .is_some_and(|methods| {
                [
                    "agents.files.list",
                    "sessions.create",
                    "sessions.resolve",
                    "chat.send",
                    "chat.abort",
                    "agent.wait",
                ]
                .iter()
                .all(|method| {
                    methods
                        .iter()
                        .any(|supported| supported.as_str() == Some(method))
                })
            })
    {
        return Err(invalid());
    }
    Ok(ws)
}

#[derive(Deserialize, Serialize)]
struct Session {
    key: String,
    id: String,
}

async fn session(ws: &mut Ws, turn: &PinnedTurn, model: Option<String>) -> io::Result<Session> {
    let agent = call(ws, "agents.files.list", json!({"agentId":AGENT})).await?;
    if agent["agentId"] != AGENT
        || Path::new(required_str(&agent["workspace"])?).canonicalize()? != turn.cwd
    {
        return Err(invalid());
    }
    if let Some(resume) = &turn.input.resume_thread {
        let stored: Session = serde_json::from_str(resume).map_err(|_| invalid())?;
        let Some(id) = stored.key.strip_prefix("agent:main:owlspace:") else {
            return Err(invalid());
        };
        Uuid::parse_str(id).map_err(|_| invalid())?;
        let resolved = call(
            ws,
            "sessions.resolve",
            json!({"sessionId":stored.id,"agentId":AGENT}),
        )
        .await?;
        if resolved["key"] != stored.key {
            return Err(invalid());
        }
        return Ok(stored);
    }
    let key = format!("agent:{AGENT}:owlspace:{}", Uuid::new_v4());
    let mut params = json!({"key":key,"agentId":AGENT});
    if let Some(model) = model {
        params["model"] = json!(model);
    }
    let created = call(ws, "sessions.create", params).await?;
    if created["key"] != key {
        return Err(invalid());
    }
    Ok(Session {
        key,
        id: required_str(&created["sessionId"])?.to_owned(),
    })
}

async fn gateway(
    mut tree: Tree,
    turn: PinnedTurn,
    mut driver: Driver,
    port: u16,
    token: String,
    model: Option<String>,
    effort: Option<String>,
) {
    let setup = supervisor::setup(
        &mut driver,
        setup_timeout(turn.input.resume_thread.is_some()),
        async {
            let mut ws = connect(port, tree.leader().ok_or_else(invalid)?, &token).await?;
            let session = session(&mut ws, &turn, model).await?;
            Ok((ws, session))
        },
    )
    .await;
    let (outcome, no_active_run) = match setup {
        Some(Ok(Ok((mut ws, session)))) => (
            run(&mut ws, &turn, &mut driver, &session, effort)
                .await
                .unwrap_or(TurnOutcome::Uncertain),
            false,
        ),
        None => (TurnOutcome::Interrupted, true),
        _ => (intervention("openclaw_gateway_unavailable"), true),
    };
    // Some gateway engines start runners outside the gateway's process group.
    // A killed gateway or an abort ACK cannot on its own fence those writers.
    let stop = if tree.finish().await && no_active_run {
        super::StopEvidence::Quiescent
    } else {
        super::StopEvidence::Unknown
    };
    driver.finish(outcome, stop).await;
}

fn scoped_chat<'a>(frame: &'a Value, session: &str, run: &str) -> Option<&'a str> {
    let data = &frame["payload"];
    (frame["type"] == "event"
        && frame["event"] == "chat"
        && data["sessionKey"] == session
        && data["runId"] == run)
        .then(|| data["state"].as_str())
        .flatten()
}

fn scoped_lifecycle<'a>(frame: &'a Value, session: &str, run: &str) -> Option<&'a Value> {
    let data = &frame["payload"];
    (frame["type"] == "event"
        && frame["event"] == "agent"
        && data["stream"] == "lifecycle"
        && data["sessionKey"] == session
        && data["runId"] == run)
        .then_some(&data["data"])
}

async fn settled(ws: &mut Ws, run: &str) -> io::Result<Value> {
    let state = call(ws, "agent.wait", json!({"runId":run,"timeoutMs":300})).await?;
    if state["runId"] == run {
        Ok(state)
    } else {
        Err(invalid())
    }
}

async fn run(
    ws: &mut Ws,
    turn: &PinnedTurn,
    driver: &mut Driver,
    session: &Session,
    effort: Option<String>,
) -> io::Result<TurnOutcome> {
    let run = turn.input.input_id.to_string();
    let mut params = json!({"sessionKey":session.key,"message":turn.input.prompt(),"idempotencyKey":run,"deliver":false});
    if let Some(effort) = effort {
        params["thinking"] = json!(effort);
    }
    let id = request(ws, "chat.send", params).await?;
    let mut state = TurnLoop::<()>::new();
    let mut disposition = None;
    let outcome = loop {
        let frame = match state.next(driver, false, ws.next()).await? {
            TurnEvent::Frame(frame) => frame,
            TurnEvent::Stop => break TurnOutcome::Interrupted,
            TurnEvent::StartTimedOut => break intervention("openclaw_run_start_unconfirmed"),
            TurnEvent::Steer(..) => unreachable!("OpenClaw does not support live steer"),
        };
        if let Some(result) = reply(&frame, &id)
            && result?["runId"] != run
        {
            return Err(invalid());
        }
        if let Some(event) = scoped_lifecycle(&frame, &session.key, &run) {
            match event["phase"].as_str() {
                Some("start") => {
                    if !state.running() {
                        driver.adopt(serde_json::to_string(session).map_err(|_| invalid())?)?;
                        driver.running(&turn.input, false)?;
                        state.mark_running();
                    }
                    disposition = None;
                }
                Some("end") if state.running() => disposition = Some(normal_gateway_end(event)),
                Some("error") if state.running() => disposition = Some(false),
                _ => (),
            }
        }
        if let Some(state @ ("final" | "aborted" | "error")) =
            scoped_chat(&frame, &session.key, &run)
        {
            let verified = supervisor::with_stop_grace(settled(ws, &run)).await?;
            return Ok(gateway_outcome(state, disposition, &verified));
        }
    };
    let _ = supervisor::with_stop_grace(async {
        call(
            ws,
            "chat.abort",
            json!({"sessionKey":session.key,"runId":run}),
        )
        .await?;
        settled(ws, &run).await
    })
    .await;
    Ok(outcome)
}

fn normal_gateway_end(event: &Value) -> bool {
    event["aborted"] != true
        && event["replayInvalid"] != true
        && (event["stopReason"].is_null()
            || matches!(event["stopReason"].as_str(), Some("stop" | "end_turn")))
}

fn gateway_outcome(state: &str, disposition: Option<bool>, snapshot: &Value) -> TurnOutcome {
    // A completed chat dedupe entry supplies endedAt but may omit startedAt.
    // The exact run's lifecycle, not the dedupe entry, proves it executed.
    let terminal = snapshot["endedAt"].is_number();
    match (state, disposition, snapshot["status"].as_str()) {
        ("final", Some(true), Some("ok")) if terminal => explicit(true),
        ("error", Some(false), Some("error")) if terminal => explicit(false),
        ("aborted", _, _) => TurnOutcome::Interrupted,
        _ => TurnOutcome::Uncertain,
    }
}

fn one_shot_terminal(result: &Value, session: Uuid) -> bool {
    result["meta"]["agentMeta"]["sessionId"] == session.to_string()
        && result["meta"]["aborted"] == false
        && matches!(
            result["meta"]["stopReason"].as_str(),
            Some("stop" | "end_turn")
        )
        && result["payloads"]
            .as_array()
            .is_some_and(|payloads| !payloads.iter().any(|payload| payload["isError"] == true))
}

async fn one_shot(
    mut command: Command,
    turn: PinnedTurn,
    mut driver: Driver,
    effort: Option<String>,
) {
    let outcome = if turn.input.resume_thread.is_some() {
        intervention("openclaw_one_shot_resume_unavailable")
    } else {
        let mut config = Command::new(command.as_std().get_program());
        config
            .current_dir(&turn.cwd)
            .args(["config", "get", "agents", "--json"]);
        super::native::scrub(&mut config);
        if let Some(path) = command
            .as_std()
            .get_envs()
            .find_map(|(key, value)| (key == "PATH").then_some(value).flatten())
        {
            config.env("PATH", path);
        }
        let verified = supervisor::setup(
            &mut driver,
            SETUP_TIMEOUT,
            one_shot_project(config, &turn.cwd),
        )
        .await;
        match verified {
            None => TurnOutcome::Interrupted,
            Some(Ok(Ok(()))) => {
                let session = Uuid::new_v4();
                // With --agent the native CLI selects agent:main:main and
                // only overwrites its session ID. A standalone UUID instead
                // creates agent:main:explicit:<uuid> without a shared key.
                command.args([
                    "--session-id",
                    &session.to_string(),
                    "--message",
                    &format!(
                        "Fetch and handle this claimed OwlSpace delivery: {}\n{}",
                        turn.input.input_locator(),
                        turn.input.channel_read_hint()
                    ),
                ]);
                if let Some(effort) = effort {
                    command.arg("--thinking").arg(effort);
                }
                if let Ok((_notice, fetched)) = FetchNotice::register(&turn)
                    && let Ok(mut child) = Stdio::spawn(command)
                {
                    let (outcome, terminal) = one_shot_result(
                        child.read_document(),
                        &turn,
                        &mut driver,
                        session,
                        fetched,
                    )
                    .await;
                    // Even a matching result says nothing about the owned writers.
                    let owned_stop = child.finish().await;
                    let stop = if terminal {
                        owned_stop
                    } else {
                        super::StopEvidence::Unknown
                    };
                    driver.finish(outcome, stop).await;
                    return;
                }
                intervention("openclaw_one_shot_unavailable")
            }
            _ => intervention("openclaw_one_shot_project_unverified"),
        }
    };
    driver
        .finish(outcome, super::StopEvidence::NotStarted)
        .await;
}

async fn one_shot_result(
    response: impl Future<Output = io::Result<Value>>,
    turn: &PinnedTurn,
    driver: &mut Driver,
    session: Uuid,
    fetched: tokio::sync::oneshot::Receiver<()>,
) -> (TurnOutcome, bool) {
    let mut incorporated = false;
    // The one-shot command emits JSON only at settlement. The fenced fetch,
    // not the final document, is its startup signal.
    let start = time::sleep_until(supervisor::first_activity_deadline());
    tokio::pin!(start, response, fetched);
    loop {
        tokio::select! {
            biased;
            () = driver.stop() => return (TurnOutcome::Interrupted, false),
            fetched = &mut fetched, if !incorporated => {
                if fetched.is_err() || driver.running(&turn.input, false).is_err() {
                    return (TurnOutcome::Uncertain, false);
                }
                incorporated = true;
            },
            () = &mut start, if !incorporated => return (intervention("openclaw_one_shot_fetch_unconfirmed"), false),
            response = &mut response => return match response {
                Ok(result) if one_shot_terminal(&result, session) && incorporated => (explicit(true), true),
                Ok(result) if one_shot_terminal(&result, session) => (intervention("openclaw_one_shot_fetch_unconfirmed"), true),
                _ => (intervention("openclaw_one_shot_result_unconfirmed"), false),
            },
        }
    }
}

async fn one_shot_project(command: Command, cwd: &Path) -> io::Result<()> {
    // `config get --json` emits pretty JSON in the installed CLI. It is local
    // read-only; use bounded accumulated bytes, not a line-oriented parser.
    let (result, stop) = Stdio::document(command).await?;
    let agents = &result["list"];
    let local = agents
        .as_array()
        .and_then(|agents| agents.iter().find(|agent| agent["id"] == AGENT));
    let workspace = local
        .and_then(|agent| agent.get("workspace"))
        .unwrap_or(&result["defaults"]["workspace"]);
    if stop != super::StopEvidence::Quiescent
        || Path::new(required_str(workspace)?).canonicalize()? != cwd
    {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;
    use tokio::{sync::oneshot, time};

    use super::{Driver, OpenClaw, TurnOutcome, one_shot_result};
    use crate::daemon::runtime::{Event, protocol_tests};

    #[tokio::test(start_paused = true)]
    async fn one_shot_remains_active_after_fetch_until_the_terminal_document() {
        let root = tempfile::tempdir().unwrap();
        let adapter = OpenClaw(protocol_tests::launch("openclaw-one-shot", "one-shot"));
        let turn = protocol_tests::turn(&adapter, root.path(), None);
        let (mut active, mut driver) = Driver::open(&turn);
        let session = uuid::Uuid::new_v4();
        let (signal_fetch, fetched) = oneshot::channel();
        let (send_document, document) = oneshot::channel();
        let running = one_shot_result(
            async { Ok(document.await.unwrap()) },
            &turn,
            &mut driver,
            session,
            fetched,
        );
        let fixture = async {
            time::sleep(Duration::from_secs(90)).await;
            signal_fetch.send(()).unwrap();
            assert!(matches!(
                active.events.recv().await,
                Some(Event::Running { .. })
            ));
            time::sleep(Duration::from_hours(24)).await;
            send_document.send(json!({
                "meta": {"agentMeta": {"sessionId": session}, "aborted": false, "stopReason": "stop"},
                "payloads": []
            })).unwrap();
        };
        let ((outcome, terminal), ()) = time::timeout(Duration::from_hours(25), async {
            tokio::join!(running, fixture)
        })
        .await
        .unwrap();
        assert!(terminal);
        assert!(matches!(outcome, TurnOutcome::ExplicitResult { .. }));
    }

    #[tokio::test(start_paused = true)]
    async fn one_shot_without_fetch_expires_at_the_startup_deadline() {
        let root = tempfile::tempdir().unwrap();
        let adapter = OpenClaw(protocol_tests::launch("openclaw-one-shot", "one-shot"));
        let turn = protocol_tests::turn(&adapter, root.path(), None);
        let (_active, mut driver) = Driver::open(&turn);
        let (_signal_fetch, fetched) = oneshot::channel();
        let start = time::Instant::now();
        let (outcome, terminal) = one_shot_result(
            std::future::pending(),
            &turn,
            &mut driver,
            uuid::Uuid::new_v4(),
            fetched,
        )
        .await;
        assert_eq!(start.elapsed(), super::super::FIRST_ACTIVITY_TIMEOUT);
        assert!(!terminal);
        assert!(
            matches!(outcome, TurnOutcome::Intervention { reason } if reason == "openclaw_one_shot_fetch_unconfirmed")
        );
    }

    #[test]
    fn gateway_activity_is_scoped_and_ack_is_not_activity() {
        let ack =
            json!({"type":"res","id":"req","ok":true,"payload":{"runId":"run","status":"started"}});
        assert!(super::reply(&ack, "req").unwrap().is_ok());
        assert!(super::scoped_chat(&ack, "session", "run").is_none());
        let event = json!({"type":"event","event":"chat","payload":{"sessionKey":"session","runId":"run","state":"final"}});
        assert_eq!(super::scoped_chat(&event, "session", "run"), Some("final"));
        assert!(super::scoped_chat(&event, "session", "wrong").is_none());
        let snapshot = json!({"runId":"run","status":"ok","endedAt":123});
        assert!(matches!(
            super::gateway_outcome("final", Some(true), &snapshot),
            super::TurnOutcome::ExplicitResult { .. }
        ));
        assert!(matches!(
            super::gateway_outcome("final", None, &snapshot),
            super::TurnOutcome::Uncertain
        ));
        assert!(matches!(
            super::gateway_outcome("aborted", Some(true), &snapshot),
            super::TurnOutcome::Interrupted
        ));
    }

    #[test]
    fn one_shot_needs_a_matching_native_session_and_normal_stop_reason() {
        let session = super::Uuid::new_v4();
        let mut output = json!({"meta":{"agentMeta":{"sessionId":session},"aborted":false,"stopReason":"stop"},"payloads":[{"text":"done"}]});
        assert!(super::one_shot_terminal(&output, session));
        assert!(!super::one_shot_terminal(&output, super::Uuid::new_v4()));
        output["meta"]["stopReason"] = json!("tool_calls");
        assert!(!super::one_shot_terminal(&output, session));
        output["meta"]["stopReason"] = json!("end_turn");
        output["payloads"][0]["isError"] = json!(true);
        assert!(!super::one_shot_terminal(&output, session));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn gateway_handshake_uses_the_attested_connection_and_matches_replies() {
        use futures_util::{SinkExt, StreamExt};
        use tokio::net::TcpListener;
        use tokio_tungstenite::{accept_async, tungstenite::Message};

        let listener = TcpListener::bind((super::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = async {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(tcp).await.unwrap();
            ws.send(Message::text(
                json!({"type":"event","event":"connect.challenge","payload":{"nonce":"fixture"}})
                    .to_string(),
            ))
            .await
            .unwrap();
            let req: super::Value =
                serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(req["method"], "connect");
            assert_eq!(req["params"]["device"]["nonce"], "fixture");
            assert_eq!(req["params"]["auth"]["token"], "fixture-only");
            ws.send(Message::text(
                json!({"type":"res","id":"unrelated","ok":false}).to_string(),
            ))
            .await
            .unwrap();
            ws.send(Message::text(json!({"type":"res","id":req["id"],"ok":true,"payload":{"type":"hello-ok","protocol":3,"features":{"methods":["agents.files.list","sessions.create","sessions.resolve","chat.send","chat.abort","agent.wait"]}}}).to_string())).await.unwrap();
        };
        let (connected, ()) = super::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                super::connect(port, std::process::id(), "fixture-only"),
                server
            )
        })
        .await
        .unwrap();
        assert!(connected.is_ok());
    }

    #[tokio::test]
    #[expect(
        clippy::too_many_lines,
        reason = "keep the deterministic gateway protocol transcript together"
    )]
    async fn gateway_wire_requires_scoped_lifecycle_before_wait_without_started_at() {
        use super::{Driver, Value};
        use crate::daemon::runtime::{Event, protocol_tests};
        use futures_util::{SinkExt as _, StreamExt as _};
        use tokio::net::{TcpListener, TcpStream};
        use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

        async fn read(ws: &mut WebSocketStream<TcpStream>, expected: &str) -> Value {
            let line = ws.next().await.unwrap().unwrap();
            let request: Value = serde_json::from_str(line.to_text().unwrap()).unwrap();
            assert_eq!(request["method"], expected);
            request
        }
        async fn write(ws: &mut WebSocketStream<TcpStream>, value: Value) {
            ws.send(Message::text(value.to_string())).await.unwrap();
        }
        async fn answer(ws: &mut WebSocketStream<TcpStream>, request: &Value, payload: Value) {
            write(
                ws,
                json!({"type":"res","ok":true,"id":request["id"],"payload":payload}),
            )
            .await;
        }

        let root = tempfile::tempdir().unwrap();
        let adapter = super::OpenClaw(protocol_tests::launch("openclaw-one-shot", "one-shot"));
        let turn = protocol_tests::turn(&adapter, root.path(), None);
        let input = turn.input.input_id;
        let cwd = turn.cwd.clone();
        let expected_run = input.to_string();
        let listener = TcpListener::bind((super::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let (mut invocation, mut driver) = Driver::open(&turn);
        let server = async {
            let (socket, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(socket).await.unwrap();
            write(
                &mut ws,
                json!({"type":"event","event":"connect.challenge","payload":{"nonce":"test"}}),
            )
            .await;
            let connect = read(&mut ws, "connect").await;
            assert_eq!(connect["params"]["device"]["nonce"], "test");
            answer(&mut ws, &connect, json!({"type":"hello-ok","protocol":3,"features":{"methods":["agents.files.list","sessions.create","sessions.resolve","chat.send","chat.abort","agent.wait"]}})).await;
            let project = read(&mut ws, "agents.files.list").await;
            assert_eq!(project["params"]["agentId"], "main");
            answer(&mut ws, &project, json!({"agentId":"main","workspace":cwd})).await;
            let create = read(&mut ws, "sessions.create").await;
            let key = create["params"]["key"].as_str().unwrap();
            assert!(
                super::Uuid::parse_str(key.strip_prefix("agent:main:owlspace:").unwrap()).is_ok()
            );
            answer(
                &mut ws,
                &create,
                json!({"key":key,"sessionId":"native-session"}),
            )
            .await;
            let chat = read(&mut ws, "chat.send").await;
            assert_eq!(chat["params"]["sessionKey"], key);
            assert_eq!(chat["params"]["idempotencyKey"], expected_run);
            answer(
                &mut ws,
                &chat,
                json!({"runId":expected_run,"status":"started"}),
            )
            .await;
            write(&mut ws, json!({"type":"event","event":"chat","payload":{"sessionKey":"foreign","runId":expected_run,"state":"final"}})).await;
            write(&mut ws, json!({"type":"event","event":"agent","payload":{"sessionKey":key,"runId":expected_run,"stream":"lifecycle","data":{"phase":"start"}}})).await;
            write(&mut ws, json!({"type":"event","event":"agent","payload":{"sessionKey":key,"runId":expected_run,"stream":"lifecycle","data":{"phase":"end","stopReason":"stop"}}})).await;
            write(&mut ws, json!({"type":"event","event":"chat","payload":{"sessionKey":key,"runId":expected_run,"state":"final"}})).await;
            let wait = read(&mut ws, "agent.wait").await;
            assert_eq!(wait["params"]["runId"], expected_run);
            answer(
                &mut ws,
                &wait,
                json!({"runId":expected_run,"status":"ok","endedAt":42}),
            )
            .await;
        };
        let client = async {
            // Test the v3 protocol independently of the Linux-only peer PID gate.
            let ws = super::Ws::loopback_fixture(port).await.unwrap();
            let mut ws = super::handshake(ws, "fixture-token").await.unwrap();
            let session = super::session(&mut ws, &turn, None).await.unwrap();
            super::run(&mut ws, &turn, &mut driver, &session, None)
                .await
                .unwrap()
        };
        let (outcome, ()) = super::time::timeout(Duration::from_secs(5), async {
            tokio::join!(client, server)
        })
        .await
        .unwrap();
        assert!(matches!(
            outcome,
            super::TurnOutcome::ExplicitResult {
                outcome: owlspace_types::dispatch::DeliveryOutcome::Succeeded,
                ..
            }
        ));
        assert!(matches!(
            invocation.events.recv().await,
            Some(Event::Adopted { .. })
        ));
        assert!(
            matches!(invocation.events.recv().await, Some(Event::Running { confirmed_input: Some(id), steer:false }) if id == input)
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn foreign_listener_receives_no_upgrade_or_authentication() {
        use tokio::{io::AsyncReadExt, net::TcpListener};

        let listener = TcpListener::bind((super::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut command =
            super::Command::new(crate::daemon::runtime::protocol_tests::fixture_bin());
        command.arg("hold");
        let mut unrelated = super::Tree::spawn(command, false).unwrap();
        let server = async {
            let (mut tcp, _) = listener.accept().await.unwrap();
            let mut byte = [0];
            assert_eq!(tcp.read(&mut byte).await.unwrap(), 0);
        };
        let (connected, ()) = super::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                super::connect(port, unrelated.leader().unwrap(), "fixture-only"),
                server
            )
        })
        .await
        .unwrap();
        assert!(unrelated.finish().await);
        assert!(
            matches!(connected, Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied)
        );
    }

    #[test]
    fn device_signature_binds_the_scope_token_and_challenge() {
        use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
        use ring::signature::{ED25519, UnparsedPublicKey};
        let params = super::connect_params("token", "nonce").unwrap();
        let device = &params["device"];
        let public = URL_SAFE_NO_PAD
            .decode(device["publicKey"].as_str().unwrap())
            .unwrap();
        let signature = URL_SAFE_NO_PAD
            .decode(device["signature"].as_str().unwrap())
            .unwrap();
        let expected = super::scope_payload(
            device["id"].as_str().unwrap(),
            device["signedAt"].as_i64().unwrap(),
            "token",
            "nonce",
            params["client"]["platform"].as_str().unwrap(),
        );
        assert!(
            UnparsedPublicKey::new(&ED25519, public)
                .verify(expected.as_bytes(), &signature)
                .is_ok()
        );
    }
}
