use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{
    sync::oneshot,
    time::{self, Instant},
};
use uuid::Uuid;

use super::{
    ActiveInvocation, Command, FIRST_ACTIVITY_TIMEOUT, InvocationRef, PinnedTurn, RuntimeAdapter,
    STEER_TIMEOUT, SteerResult, TurnOutcome,
    native::{Driver, Launch, STOP_GRACE, explicit, intervention, invalid, required_str},
    setup_timeout,
    stdio::Stdio,
};

pub(super) struct Pi(pub Launch);

impl RuntimeAdapter for Pi {
    fn probe(&self) -> Option<String> {
        self.0.identity()
    }

    fn start(&self, turn: PinnedTurn) -> io::Result<ActiveInvocation> {
        let mut command = self.0.command(&turn)?;
        for root in turn.input.skills.roots() {
            command
                .arg("--skill")
                .arg(root.join(crate::state::skills::SKILL_DIR));
        }
        let io = Stdio::spawn(command)?;
        let (active, driver) = Driver::open(&turn);
        let effort = self.0.effort.clone();
        tokio::spawn(own(io, turn, driver, effort));
        Ok(active)
    }

    fn reconcile(&self, _: &InvocationRef, _: Uuid) -> SteerResult {
        SteerResult::Unknown
    }
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Session {
    id: String,
    path: PathBuf,
}

fn reported_session(state: &Value) -> io::Result<Session> {
    let id = required_str(&state["sessionId"])?.to_owned();
    let path = PathBuf::from(required_str(&state["sessionFile"])?);
    if !path.is_absolute() {
        return Err(invalid());
    }
    Ok(Session { id, path })
}

fn verify_project(session: &Session, cwd: &Path) -> io::Result<()> {
    if !session.path.is_file() {
        return Err(invalid());
    }
    // Verify the persisted session's owning project, not just the launch cwd.
    let mut file = BufReader::new(File::open(&session.path)?).take(16 * 1024);
    let mut bytes = Vec::new();
    file.read_until(b'\n', &mut bytes)?;
    if bytes.last() != Some(&b'\n') {
        return Err(invalid());
    }
    let header: Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if header["type"] != "session"
        || header["id"] != session.id
        || Path::new(required_str(&header["cwd"])?).canonicalize()? != cwd
    {
        return Err(invalid());
    }
    Ok(())
}

fn decline(frame: &Value) -> Option<Value> {
    let id = frame["id"].as_str()?;
    (frame["type"] == "extension_ui_request"
        && matches!(
            frame["method"].as_str(),
            Some("select" | "confirm" | "input" | "editor")
        ))
    .then(|| json!({"id":id,"type":"extension_ui_response","cancelled":true}))
}

async fn request(io: &mut Stdio, command: &'static str, mut frame: Value) -> io::Result<Uuid> {
    let id = Uuid::new_v4();
    frame["id"] = json!(id);
    frame["type"] = json!(command);
    io.send(&frame).await?;
    Ok(id)
}

fn response(frame: &Value, command: &str, id: Uuid) -> Option<bool> {
    if frame["type"] != "response"
        || frame["command"] != command
        || frame["id"].as_str().and_then(|id| Uuid::parse_str(id).ok()) != Some(id)
    {
        return None;
    }
    frame["success"].as_bool()
}

async fn next(io: &mut Stdio) -> io::Result<Value> {
    io.next().await?.ok_or(io::ErrorKind::UnexpectedEof.into())
}

async fn call(io: &mut Stdio, command: &'static str, params: Value) -> io::Result<Value> {
    call_observing(io, command, params, |_| {}).await
}

async fn call_observing(
    io: &mut Stdio,
    command: &'static str,
    params: Value,
    mut observe: impl FnMut(&Value),
) -> io::Result<Value> {
    let id = request(io, command, params).await?;
    loop {
        let frame = next(io).await?;
        observe(&frame);
        if let Some(reply) = decline(&frame) {
            io.send(&reply).await?;
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if let Some(success) = response(&frame, command, id) {
            return if success {
                Ok(frame["data"].clone())
            } else {
                Err(invalid())
            };
        }
    }
}

fn idle(state: &Value) -> bool {
    state["isStreaming"] == false
        && state["isCompacting"] == false
        && state["pendingMessageCount"].as_u64() == Some(0)
}

async fn setup(io: &mut Stdio, turn: &PinnedTurn, effort: Option<String>) -> io::Result<Session> {
    let expected = turn
        .input
        .resume_thread
        .as_ref()
        .map(|id| serde_json::from_str::<Session>(id).map_err(|_| invalid()))
        .transpose()?;
    if let Some(expected) = &expected {
        verify_project(expected, &turn.cwd)?;
        if call(io, "switch_session", json!({"sessionPath":expected.path})).await?["cancelled"]
            != false
        {
            return Err(invalid());
        }
    }
    if let Some(effort) = &effort {
        call(io, "set_thinking_level", json!({"level":effort})).await?;
    }
    let state = call(io, "get_state", json!({})).await?;
    let session = reported_session(&state)?;
    // Pi may defer persisting a fresh session until its first assistant message.
    if session.path.exists() {
        verify_project(&session, &turn.cwd)?;
    }
    if !idle(&state)
        || expected.is_some_and(|expected| expected != session)
        || effort.is_some_and(|effort| state["thinkingLevel"] != effort)
    {
        return Err(invalid());
    }
    Ok(session)
}

async fn own(mut io: Stdio, turn: PinnedTurn, mut driver: Driver, effort: Option<String>) {
    let setup = tokio::select! {
        () = driver.stop() => None,
        result = time::timeout(setup_timeout(turn.input.resume_thread.is_some()), setup(&mut io, &turn, effort)) => Some(result),
    };
    let outcome = match setup {
        Some(Ok(Ok(session))) => run(&mut io, &turn, &mut driver, &session)
            .await
            .unwrap_or(TurnOutcome::Uncertain),
        None => TurnOutcome::Interrupted,
        _ => intervention("pi_session_unavailable"),
    };
    driver.finish(outcome, io.finish().await).await;
}

fn user_content(frame: &Value) -> Option<&str> {
    if frame["type"] != "message_end" || frame["message"]["role"] != "user" {
        return None;
    }
    let content = &frame["message"]["content"];
    content.as_str().or_else(|| {
        let parts = content.as_array()?;
        (parts.len() == 1 && parts[0]["type"] == "text")
            .then(|| parts[0]["text"].as_str())
            .flatten()
    })
}

struct Pending {
    input_id: Uuid,
    digest: [u8; 32],
    reply: oneshot::Sender<SteerResult>,
    deadline: Instant,
}

#[derive(Clone, Copy)]
enum Settled {
    Aborted,
    Completed,
    Unknown,
}

#[derive(Default)]
struct Settlement {
    reason: Option<TurnOutcome>,
    settled: Option<Settled>,
}

impl Settlement {
    fn observe(&mut self, frame: &Value) {
        if self.settled.is_some() {
            return;
        }
        if frame["type"] == "message_end" && frame["message"]["role"] == "assistant" {
            self.reason = match frame["message"]["stopReason"].as_str() {
                Some("stop") => Some(explicit(true)),
                Some("error" | "length") => Some(explicit(false)),
                _ => None,
            };
        }
        if frame["type"] == "agent_settled" {
            self.settled = Some(match frame["aborted"].as_bool() {
                Some(true) => Settled::Aborted,
                Some(false) => Settled::Completed,
                None => Settled::Unknown,
            });
        }
    }

    async fn after_stop<T>(
        mut self,
        io: &mut T,
        outcome: TurnOutcome,
        running: bool,
        abort: impl AsyncFnOnce(&mut T, &mut Self) -> io::Result<()>,
        verify: impl AsyncFnOnce(&mut T, Self) -> io::Result<TurnOutcome>,
    ) -> io::Result<TurnOutcome> {
        let deadline = Instant::now() + STOP_GRACE;
        let _ = time::timeout_at(deadline, abort(io, &mut self)).await;
        if !matches!(outcome, TurnOutcome::Interrupted) {
            return Ok(outcome);
        }
        match self.settled {
            Some(Settled::Aborted) => Ok(TurnOutcome::Interrupted),
            Some(Settled::Completed) if running && self.reason.is_some() => {
                // An abort RPC can already have used the whole budget.
                if Instant::now() >= deadline {
                    return Ok(TurnOutcome::Uncertain);
                }
                time::timeout_at(deadline, verify(io, self)).await?
            }
            _ => Ok(TurnOutcome::Uncertain),
        }
    }

    async fn verify(
        self,
        io: &mut Stdio,
        turn: &PinnedTurn,
        driver: &Driver,
        session: &Session,
    ) -> io::Result<TurnOutcome> {
        let state = call(io, "get_state", json!({})).await?;
        if !idle(&state) || &reported_session(&state)? != session {
            return Ok(TurnOutcome::Uncertain);
        }
        verify_project(session, &turn.cwd)?;
        driver.adopt(serde_json::to_string(session).map_err(|_| invalid())?)?;
        Ok(match self.settled {
            Some(Settled::Aborted) => TurnOutcome::Interrupted,
            Some(Settled::Completed) => self.reason.unwrap_or(TurnOutcome::Uncertain),
            Some(Settled::Unknown) | None => TurnOutcome::Uncertain,
        })
    }
}

async fn run(
    io: &mut Stdio,
    turn: &PinnedTurn,
    driver: &mut Driver,
    session: &Session,
) -> io::Result<TurnOutcome> {
    let message = turn.input.prompt();
    let input_digest: [u8; 32] = Sha256::digest(message.as_bytes()).into();
    let prompt = request(io, "prompt", json!({"message":message})).await?;
    let mut running = false;
    let mut pending = None::<Pending>;
    let mut settlement = Settlement::default();
    let deadline = time::sleep(FIRST_ACTIVITY_TIMEOUT);
    tokio::pin!(deadline);
    let outcome = loop {
        let pending_until = pending.as_ref().map(|p| p.deadline);
        let frame = tokio::select! {
            command = Command::recv(&mut driver.commands) => match command {
                Some(Command::Steer(input, reply)) => {
                    if running && pending.is_none() {
                        let message = input.prompt();
                        let digest = Sha256::digest(message.as_bytes()).into();
                        if request(io, "steer", json!({"message":message})).await.is_err() {
                            let _ = reply.send(SteerResult::Unknown);
                            break TurnOutcome::Uncertain;
                        }
                        pending = Some(Pending { input_id:input.input_id, digest, reply, deadline: Instant::now() + STEER_TIMEOUT });
                    } else { let _ = reply.send(SteerResult::NotIncorporatedNoLateArrival); }
                    continue;
                }
                Some(Command::Stop(_)) | None => break TurnOutcome::Interrupted,
            },
            () = &mut deadline, if !running => break intervention("pi_prompt_start_unconfirmed"),
            () = async { if let Some(at) = pending_until { time::sleep_until(at).await; } }, if pending_until.is_some() => {
                if let Some(pending) = pending.take() { let _ = pending.reply.send(SteerResult::Unknown); }
                continue;
            }
            frame = next(io) => frame?,
        };
        if let Some(reply) = decline(&frame) {
            io.send(&reply).await?;
            break intervention("pi_extension_ui_declined");
        }
        if response(&frame, "prompt", prompt) == Some(false)
            || (response(&frame, "prompt", prompt) == Some(true)
                && frame["data"]["disposition"] == "handled")
        {
            break intervention("pi_prompt_not_started");
        }
        if let Some(content) = user_content(&frame) {
            let digest: [u8; 32] = Sha256::digest(content.as_bytes()).into();
            if !running && digest == input_digest {
                driver.running(&turn.input, true)?;
                running = true;
            }
            if pending.as_ref().is_some_and(|p| p.digest == digest) {
                let pending = pending.take().expect("matching steer");
                let _ = pending
                    .reply
                    .send(SteerResult::Incorporated(pending.input_id));
            }
        }
        if running {
            settlement.observe(&frame);
            if settlement.settled.is_some() {
                return time::timeout(STOP_GRACE, settlement.verify(io, turn, driver, session))
                    .await?;
            }
        }
    };
    settlement
        .after_stop(io, outcome, running, abort, async |io, settlement| {
            settlement.verify(io, turn, driver, session).await
        })
        .await
}

async fn abort(io: &mut Stdio, settlement: &mut Settlement) -> io::Result<()> {
    call_observing(io, "clear_queue", json!({}), |frame| {
        settlement.observe(frame);
    })
    .await?;
    call_observing(io, "abort", json!({}), |frame| settlement.observe(frame)).await?;
    // Acknowledgements confirm the RPCs, not that the active turn was aborted.
    while settlement.settled.is_none() {
        let frame = next(io).await?;
        if let Some(reply) = decline(&frame) {
            io.send(&reply).await?;
        }
        settlement.observe(&frame);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{io, time::Duration};

    use serde_json::json;
    use tokio::time::{self, Instant};
    use uuid::Uuid;

    use super::{STOP_GRACE, Settlement, TurnOutcome};

    #[tokio::test(start_paused = true)]
    async fn natural_completion_during_abort_shares_the_budget_with_get_state() {
        for (verify_delay, expired) in [(1, false), (4, true)] {
            let started = Instant::now();
            let result = Settlement::default().after_stop(
                &mut (), TurnOutcome::Interrupted, true,
                async |(), settlement| {
                    settlement.observe(&json!({"type":"message_end","message":{"role":"assistant","stopReason":"stop"}}));
                    settlement.observe(&json!({"type":"agent_settled","aborted":false}));
                    // Natural completion arrives before the delayed abort acknowledgement.
                    time::sleep(Duration::from_secs(8)).await;
                    Ok(())
                },
                async |(), mut settlement| {
                    time::sleep(Duration::from_secs(verify_delay)).await;
                    Ok(settlement.reason.take().unwrap())
                },
            ).await;
            if expired {
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
                assert_eq!(started.elapsed(), STOP_GRACE);
            } else {
                assert!(matches!(
                    result.unwrap(),
                    TurnOutcome::ExplicitResult { .. }
                ));
                assert_eq!(started.elapsed(), Duration::from_secs(9));
            }
        }
    }

    #[test]
    fn submit_ack_and_agent_end_are_not_message_incorporation() {
        let id = Uuid::new_v4();
        let ack = json!({"id":id,"type":"response","command":"steer","success":true});
        assert_eq!(super::response(&ack, "steer", id), Some(true));
        assert!(super::user_content(&ack).is_none());
        assert!(super::user_content(&json!({"type":"agent_end"})).is_none());
    }

    #[test]
    fn cancels_extension_questions_but_not_notifications() {
        assert_eq!(
            super::decline(&json!({"type":"extension_ui_request","id":"q","method":"confirm"})),
            Some(json!({"type":"extension_ui_response","id":"q","cancelled":true}))
        );
        assert!(
            super::decline(&json!({"type":"extension_ui_request","id":"q","method":"notify"}))
                .is_none()
        );
    }
}
