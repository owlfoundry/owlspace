use std::{collections::HashSet, io, path::PathBuf};

use owlspace_types::runtime_accounts::RuntimeAccountProvider;

use serde_json::{Value, json};
use tokio::time;
use uuid::Uuid;

use super::{
    ActiveInvocation, FIRST_ACTIVITY_TIMEOUT, InvocationRef, MultiRootSupport, PinnedTurn,
    RuntimeAdapter, SteerResult, TurnOutcome,
    accounts::claude::{self, Reader},
    native::{Driver, Launch, MultiRootUnsupported, STOP_GRACE, explicit, intervention, invalid},
    stdio::Stdio,
};

pub(super) struct Claude(pub Launch);

impl RuntimeAdapter for Claude {
    fn probe(&self) -> Option<String> {
        self.0.identity()
    }

    fn shared_account_program(&self) -> Option<(RuntimeAccountProvider, PathBuf)> {
        (self.0.channel.protocol == crate::harnesses::Protocol::ClaudeStream)
            .then(|| self.0.program())
            .flatten()
            .map(|program| (RuntimeAccountProvider::Claude, program))
    }

    fn start(&self, turn: PinnedTurn) -> io::Result<ActiveInvocation> {
        if !turn.additional_dirs.is_empty()
            && self.multi_root_support() == MultiRootSupport::Unsupported
        {
            return Err(MultiRootUnsupported::error());
        }
        let mut command = self.0.command(&turn)?;
        let managed_program = if let Some(account) = &turn.account {
            if account.provider != RuntimeAccountProvider::Claude
                || self.0.channel.protocol != crate::harnesses::Protocol::ClaudeStream
            {
                return Err(invalid());
            }
            claude::isolate(&mut command, &account.home);
            Some(PathBuf::from(command.as_std().get_program()))
        } else {
            None
        };
        // Interactive Claude prompts to trust additional directories. Keep the
        // PTY unattended; it can use the scoped CLI fallback instead.
        if self.0.channel.protocol == crate::harnesses::Protocol::ClaudeStream {
            let mut seen = HashSet::new();
            for root in turn
                .additional_dirs
                .iter()
                .map(PathBuf::as_path)
                .chain(turn.input.skills.roots())
            {
                if seen.insert(root) {
                    command.arg("--add-dir").arg(root);
                }
            }
        }
        let session = if let Some(session) = &turn.input.resume_thread {
            let id = Uuid::parse_str(session).map_err(|_| invalid())?;
            command.arg("--resume").arg(id.to_string());
            id
        } else {
            let id = Uuid::new_v4();
            command.arg("--session-id").arg(id.to_string());
            id
        };
        if self.0.channel.protocol == crate::harnesses::Protocol::ClaudePty {
            return super::pty::start(command, turn, session);
        }
        let io = Stdio::spawn(command)?;
        let (active, driver) = Driver::open(&turn);
        tokio::spawn(own(io, turn, session, driver, managed_program));
        Ok(active)
    }

    fn multi_root_support(&self) -> MultiRootSupport {
        if self.0.channel.protocol == crate::harnesses::Protocol::ClaudeStream {
            MultiRootSupport::Resume
        } else {
            MultiRootSupport::Unsupported
        }
    }

    fn reconcile(&self, _: &InvocationRef, _: Uuid) -> SteerResult {
        SteerResult::Unknown
    }
}

fn matching_result(frame: &Value, session: Uuid, input: Uuid) -> bool {
    fn is_id(value: &Value, id: Uuid) -> bool {
        value.as_str().and_then(|x| Uuid::parse_str(x).ok()) == Some(id)
    }
    frame["type"] == "result"
        && is_id(&frame["session_id"], session)
        && (is_id(&frame["user_message_uuid"], input)
            || frame["user_message_uuids"]
                .as_array()
                .is_some_and(|a| a.iter().any(|value| is_id(value, input))))
}

fn terminal(frame: &Value) -> TurnOutcome {
    if frame["startup_failure_reason"].is_string()
        || frame["permission_denials"]
            .as_array()
            .is_some_and(|denials| !denials.is_empty())
    {
        return intervention("claude_execution_policy_or_login");
    }
    match (
        frame["subtype"].as_str(),
        frame["is_error"].as_bool(),
        frame["terminal_reason"].as_str(),
        frame["stop_reason"].as_str(),
    ) {
        (_, _, Some("aborted_streaming" | "aborted_tools"), _) => TurnOutcome::Interrupted,
        (
            _,
            _,
            Some("hook_stopped" | "stop_hook_prevented" | "tool_deferred" | "background_requested"),
            _,
        ) => intervention("claude_turn_not_settled"),
        (
            Some("success"),
            Some(false),
            None | Some("completed"),
            Some("end_turn" | "stop_sequence"),
        ) if frame["num_turns"].as_u64().is_some_and(|n| n > 0) => explicit(true),
        (
            Some(
                "error_max_turns"
                | "error_during_execution"
                | "error_max_budget_usd"
                | "error_max_structured_output_retries",
            ),
            Some(true),
            _,
            _,
        )
        | (Some("success"), Some(false), _, Some("max_tokens" | "refusal")) => explicit(false),
        _ => TurnOutcome::Uncertain,
    }
}

fn decline(frame: &Value) -> Option<Value> {
    if frame["type"] != "control_request" {
        return None;
    }
    let id = frame["request_id"].as_str()?;
    let response = if frame["request"]["subtype"] == "can_use_tool" {
        json!({"subtype":"success","request_id":id,"response":{"behavior":"deny","message":"No operator is available for approval.","interrupt":true}})
    } else {
        json!({"subtype":"error","request_id":id,"error":"Unsupported unattended request"})
    };
    Some(json!({"type":"control_response","response":response}))
}

async fn own(
    mut io: Stdio,
    mut turn: PinnedTurn,
    session: Uuid,
    mut driver: Driver,
    managed_program: Option<PathBuf>,
) {
    if let (Some(program), Some(account)) = (managed_program, &turn.account) {
        let proof = time::timeout(std::time::Duration::from_secs(18), async {
            claude::status(&program, &account.home, &turn.cwd).await?;
            claude::verify(&mut io).await
        });
        let failure = tokio::select! {
            () = driver.stop() => Some(TurnOutcome::Interrupted),
            result = proof => match result {
                Ok(Ok(identity)) if identity == account.fingerprint => None,
                _ => Some(intervention("claude_runtime_account_unverified")),
            },
        };
        if let Some(outcome) = failure {
            driver.finish(outcome, io.finish().await).await;
            return;
        }
    }
    let mut reader = if turn.account.is_none()
        && let Some(sink) = turn.observed_usage.take()
    {
        tokio::select! {
            () = driver.stop() => {
                driver.finish(TurnOutcome::Interrupted, io.finish().await).await;
                return;
            }
            reader = Reader::start(&mut io, sink) => reader,
        }
    } else {
        None
    };
    let outcome = run(&mut io, &turn, session, &mut driver, reader.as_mut())
        .await
        .unwrap_or(TurnOutcome::Uncertain);
    driver.finish(outcome, io.finish().await).await;
}

async fn run(
    io: &mut Stdio,
    turn: &PinnedTurn,
    session: Uuid,
    driver: &mut Driver,
    mut reader: Option<&mut Reader>,
) -> io::Result<TurnOutcome> {
    io.send(
        &json!({"type":"user","uuid":turn.input.input_id,"session_id":session,
        "message":{"role":"user","content":turn.input.prompt()},"parent_tool_use_id":null}),
    )
    .await?;
    let mut running = false;
    let deadline = time::sleep(FIRST_ACTIVITY_TIMEOUT);
    tokio::pin!(deadline);
    let session_id = session.to_string();
    loop {
        let frame: Value = tokio::select! {
            () = driver.stop() => {
                return Ok(time::timeout(STOP_GRACE, interrupt(io, session, turn.input.input_id))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or(TurnOutcome::Uncertain));
            }
            () = &mut deadline, if !running => return Ok(intervention("claude_run_start_unconfirmed")),
            frame = io.next() => match frame? { Some(frame) => frame, None => return Ok(TurnOutcome::Uncertain) },
        };
        if let Some(reply) = decline(&frame) {
            io.send(&reply).await?;
            return Ok(intervention("claude_interactive_request_declined"));
        }
        if let Some(reader) = reader.as_deref_mut() {
            reader.observe(io, &frame).await;
        }
        if !running
            && frame["type"] == "result"
            && frame["session_id"] == session_id
            && frame["startup_failure_reason"].is_string()
        {
            return Ok(intervention("claude_execution_policy_or_login"));
        }
        let result = matching_result(&frame, session, turn.input.input_id);
        let activity = frame["session_id"] == session_id
            && frame["type"] == "assistant"
            && frame["parent_tool_use_id"].is_null();
        if !running
            && (activity
                || result && matches!(terminal(&frame), TurnOutcome::ExplicitResult { .. }))
        {
            driver.adopt(session_id.clone())?;
            driver.running(&turn.input, false)?;
            running = true;
        }
        if result {
            return Ok(terminal(&frame));
        }
    }
}

async fn interrupt(io: &mut Stdio, session: Uuid, input: Uuid) -> io::Result<TurnOutcome> {
    let id = Uuid::new_v4();
    io.send(&json!({"type":"control_request","request_id":id,"request":{"subtype":"interrupt"}}))
        .await?;
    while let Some(frame) = io.next::<Value>().await? {
        if let Some(reply) = decline(&frame) {
            io.send(&reply).await?;
        }
        if matching_result(&frame, session, input) {
            return Ok(terminal(&frame));
        }
    }
    Ok(TurnOutcome::Uncertain)
}

#[cfg(test)]
mod tests {
    use crate::daemon::runtime::TurnOutcome;
    use serde_json::json;
    use uuid::Uuid;

    #[test]
    fn unsupported_approval_is_denied_without_a_fabricated_answer() {
        let reply = super::decline(&json!({"type":"control_request","request_id":"exact","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion"}})).unwrap();
        assert_eq!(reply["response"]["request_id"], "exact");
        assert_eq!(reply["response"]["response"]["behavior"], "deny");
        assert_eq!(reply["response"]["response"]["interrupt"], true);
    }

    #[test]
    fn result_requires_the_submitted_input_and_no_hook_short_circuit() {
        let (session, input) = (Uuid::new_v4(), Uuid::new_v4());
        let frame = json!({"type":"result","subtype":"success","session_id":session,"user_message_uuid":input,"num_turns":0,"is_error":false,"stop_reason":null});
        assert!(super::matching_result(&frame, session, input));
        assert!(!super::matching_result(&frame, session, Uuid::new_v4()));
        assert!(matches!(super::terminal(&frame), TurnOutcome::Uncertain));
        assert!(!super::matching_result(
            &json!({"type":"user","session_id":session,"uuid":input}),
            session,
            input
        ));
    }
}
