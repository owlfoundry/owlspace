use std::io;

use serde_json::{Value, json};
use tokio::time;
use uuid::Uuid;

use super::{
    ActiveInvocation, InvocationRef, PinnedTurn, RuntimeAdapter, SteerResult, TurnOutcome,
    native::{Driver, Launch, STOP_GRACE, explicit, intervention, invalid, required_str},
    rpc::{Rpc, result, server_request},
    stdio::{START, Stdio},
};

pub(super) struct Acp(pub Launch);

impl RuntimeAdapter for Acp {
    fn probe(&self) -> Option<String> {
        self.0.identity()
    }

    fn start(&self, turn: PinnedTurn) -> io::Result<ActiveInvocation> {
        let io = Stdio::spawn(self.0.command(&turn)?)?;
        let (active, driver) = Driver::open(&turn);
        let (model, effort) = (self.0.model.clone(), self.0.effort.clone());
        tokio::spawn(own(Rpc::new(io, true), turn, driver, model, effort));
        Ok(active)
    }

    fn reconcile(&self, _: &InvocationRef, _: Uuid) -> SteerResult {
        SteerResult::Unknown
    }
}

fn decline(method: &str) -> Option<Value> {
    match method {
        "session/request_permission" => Some(json!({"outcome":{"outcome":"cancelled"}})),
        _ => None,
    }
}

async fn call(rpc: &mut Rpc, method: &str, params: Value) -> io::Result<Value> {
    let id = rpc.request(method, params).await?;
    rpc.reply(id, decline).await
}

fn session_method(initialized: &Value, resume: bool) -> io::Result<&'static str> {
    if initialized["protocolVersion"].as_u64() != Some(1) {
        return Err(invalid());
    }
    if !resume {
        Ok("session/new")
    } else if initialized["agentCapabilities"]["sessionCapabilities"]["resume"].is_object() {
        Ok("session/resume")
    } else if initialized["agentCapabilities"]["loadSession"].as_bool() == Some(true) {
        Ok("session/load")
    } else {
        Err(io::ErrorKind::Unsupported.into())
    }
}

async fn setup(
    rpc: &mut Rpc,
    turn: &PinnedTurn,
    model: Option<String>,
    effort: Option<String>,
) -> io::Result<String> {
    let initialized = call(rpc, "initialize", json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"owlspace","version":env!("CARGO_PKG_VERSION")}})).await?;
    let method = session_method(&initialized, turn.input.resume_thread.is_some())?;
    let mut params = json!({"cwd":turn.cwd.to_str().ok_or_else(invalid)?,"mcpServers":[]});
    if initialized["agentCapabilities"]["mcpCapabilities"]["http"] == true
        && let Some(remote) = &turn.remote_mcp
        && let Some(server) = remote.for_acp(&turn.fetched).await
    {
        params["mcpServers"] = json!([server]);
    }
    if let Some(id) = &turn.input.resume_thread {
        params["sessionId"] = json!(id);
    }
    let mut session = call(rpc, method, params).await?;
    let id = match &turn.input.resume_thread {
        Some(id)
            if session.is_object()
                && session
                    .get("sessionId")
                    .is_none_or(|s| s.as_str() == Some(id)) =>
        {
            id.clone()
        }
        Some(_) => return Err(invalid()),
        None => required_str(&session["sessionId"])?.to_owned(),
    };
    for (category, requested) in [("model", model), ("thought_level", effort)] {
        if let Some(requested) = requested {
            let option = session["configOptions"]
                .as_array()
                .and_then(|options| {
                    options
                        .iter()
                        .find(|option| option["category"] == category && option["type"] == "select")
                })
                .ok_or(io::ErrorKind::Unsupported)?;
            if option["currentValue"].as_str() != Some(&requested) {
                let option_id = required_str(&option["id"])?;
                let changed = call(
                    rpc,
                    "session/set_config_option",
                    json!({"sessionId":id,"configId":option_id,"value":requested}),
                )
                .await?;
                if !changed["configOptions"].as_array().is_some_and(|options| {
                    options
                        .iter()
                        .any(|o| o["id"] == option_id && o["currentValue"] == requested)
                }) {
                    return Err(invalid());
                }
                session = changed;
            }
        }
    }
    Ok(id)
}

async fn own(
    mut rpc: Rpc,
    turn: PinnedTurn,
    mut driver: Driver,
    model: Option<String>,
    effort: Option<String>,
) {
    let setup = tokio::select! {
        () = driver.stop() => None,
        result = time::timeout(START, setup(&mut rpc, &turn, model, effort)) => Some(result),
    };
    let outcome = match setup {
        Some(Ok(Ok(session))) => prompt(&mut rpc, &turn, &mut driver, &session)
            .await
            .unwrap_or(TurnOutcome::Uncertain),
        None => TurnOutcome::Interrupted,
        _ => intervention("acp_session_unavailable"),
    };
    driver.finish(outcome, rpc.finish().await).await;
}

fn activity(frame: &Value, session: &str) -> bool {
    let params = &frame["params"];
    frame["method"] == "session/update"
        && params["sessionId"] == session
        && matches!(
            params["update"]["sessionUpdate"].as_str(),
            Some("agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update")
        )
}

fn terminal(response: &Value) -> TurnOutcome {
    match response["stopReason"].as_str() {
        Some("end_turn") => explicit(true),
        Some("max_tokens" | "max_turn_requests" | "refusal") => explicit(false),
        Some("cancelled") => TurnOutcome::Interrupted,
        _ => TurnOutcome::Uncertain,
    }
}

async fn prompt(
    rpc: &mut Rpc,
    turn: &PinnedTurn,
    driver: &mut Driver,
    session: &str,
) -> io::Result<TurnOutcome> {
    let id = rpc
        .request(
            "session/prompt",
            json!({"sessionId":session,"prompt":[{"type":"text","text":turn.input.prompt()}]}),
        )
        .await?;
    let mut running = false;
    let deadline = time::sleep(START);
    tokio::pin!(deadline);
    let outcome = loop {
        let frame = tokio::select! {
            () = driver.stop() => break TurnOutcome::Interrupted,
            () = &mut deadline, if !running => break intervention("acp_prompt_start_unconfirmed"),
            frame = rpc.next() => frame?,
        };
        if let Some((id, method)) = server_request(&frame) {
            rpc.respond(id, decline(method)).await?;
            break intervention("acp_interactive_request_declined");
        }
        let response = result(&frame, id);
        if !running
            && (activity(&frame, session)
                || matches!(response.as_ref(), Some(Ok(r)) if r["stopReason"] == "end_turn"))
        {
            running = true;
            driver.adopt(session.to_owned())?;
            driver.running(&turn.input, false)?;
        }
        if let Some(response) = response {
            return match response {
                Ok(response) => Ok(terminal(response)),
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    Ok(intervention("acp_authentication_required"))
                }
                Err(error) => Err(error),
            };
        }
    };
    let cancellation = cancel_prompt(rpc, session, id).await;
    if matches!(outcome, TurnOutcome::Interrupted) {
        Ok(cancellation)
    } else {
        Ok(outcome)
    }
}

async fn cancel_prompt(rpc: &mut Rpc, session: &str, id: u64) -> TurnOutcome {
    let response = time::timeout(STOP_GRACE, async {
        rpc.notify("session/cancel", Some(json!({"sessionId":session})))
            .await?;
        loop {
            let frame = rpc.next().await?;
            if let Some((id, method)) = server_request(&frame) {
                rpc.respond(id, decline(method)).await?;
            }
            if let Some(response) = result(&frame, id) {
                // A terminal end_turn can race Stop. Proceed with owned cleanup,
                // but preserve the prompt's actual disposition.
                return Ok::<_, io::Error>(match response {
                    Ok(response) => terminal(response),
                    Err(_) if frame["error"]["code"] == -32800 => TurnOutcome::Interrupted,
                    Err(_) => TurnOutcome::Uncertain,
                });
            }
        }
    })
    .await;
    match response {
        Ok(Ok(outcome)) => outcome,
        _ => TurnOutcome::Uncertain,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{activity, decline, session_method, terminal};
    use crate::daemon::runtime::TurnOutcome;

    #[test]
    fn requires_supported_version_and_exact_resume_capability() {
        assert!(session_method(&json!({"protocolVersion":2}), false).is_err());
        assert!(session_method(&json!({"protocolVersion":1}), true).is_err());
        assert_eq!(
            session_method(
                &json!({"protocolVersion":1,"agentCapabilities":{"loadSession":true}}),
                true
            )
            .unwrap(),
            "session/load"
        );
        assert_eq!(session_method(&json!({"protocolVersion":1,"agentCapabilities":{"sessionCapabilities":{"resume":{}}}}), true).unwrap(), "session/resume");
    }

    #[test]
    fn rejects_permission_and_requires_scoped_progress_or_terminal_response() {
        assert_eq!(
            decline("session/request_permission").unwrap()["outcome"]["outcome"],
            "cancelled"
        );
        let update = json!({"method":"session/update","params":{"sessionId":"other","update":{"sessionUpdate":"agent_message_chunk"}}});
        assert!(!activity(&update, "pinned"));
        assert!(activity(&update, "other"));
        assert!(matches!(terminal(&json!({})), TurnOutcome::Uncertain));
        assert!(matches!(
            terminal(&json!({"stopReason":"cancelled"})),
            TurnOutcome::Interrupted
        ));
    }
}
