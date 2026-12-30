use std::{collections::HashSet, io, path::Path};

use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    ActiveInvocation, InvocationRef, MultiRootSupport, PinnedTurn, RuntimeAdapter, SteerResult,
    TurnInput, TurnOutcome, accounts,
    native::{Driver, Launch, MultiRootUnsupported, explicit, intervention, invalid, required_str},
    rpc::{Rpc, result, server_request},
    setup_timeout,
    stdio::Stdio,
    supervisor::{self, TurnEvent, TurnLoop},
};

pub(super) struct Codex(pub Launch);

impl RuntimeAdapter for Codex {
    fn probe(&self) -> Option<String> {
        self.0.identity()
    }

    fn codex_account_program(&self) -> Option<std::path::PathBuf> {
        self.0.program()
    }

    fn start(&self, turn: PinnedTurn) -> io::Result<ActiveInvocation> {
        let mut command = self.0.command(&turn)?;
        if let Some(account) = &turn.account {
            if account.provider.harness() != "codex" {
                return Err(invalid());
            }
            command.current_dir(&account.home);
            accounts::codex::isolated(&mut command, &account.home);
        }
        let io = Stdio::spawn(command)?;
        let (active, driver) = Driver::open(&turn);
        let (model, effort) = (self.0.model.clone(), self.0.effort.clone());
        tokio::spawn(own(Rpc::new(io, false), turn, driver, model, effort));
        Ok(active)
    }

    fn multi_root_support(&self) -> MultiRootSupport {
        MultiRootSupport::Resume
    }

    fn reconcile(&self, _: &InvocationRef, _: Uuid) -> SteerResult {
        SteerResult::Unknown
    }
}

fn decline(method: &str) -> Option<Value> {
    Some(match method {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            json!({"decision":"decline"})
        }
        "applyPatchApproval" | "execCommandApproval" => json!({"decision":"abort"}),
        "item/permissions/requestApproval" => json!({"permissions":{},"scope":"turn"}),
        "item/tool/requestUserInput" => json!({"answers":{}}),
        "mcpServer/elicitation/request" => json!({"action":"decline","content":null}),
        _ => return None,
    })
}

async fn setup(rpc: &mut Rpc, turn: &PinnedTurn) -> io::Result<String> {
    let multi = !turn.additional_dirs.is_empty();
    accounts::codex::initialize(rpc, multi).await?;
    if let Some(account) = &turn.account
        && accounts::codex::fingerprint(rpc).await? != account.fingerprint
    {
        return Err(invalid());
    }
    let mut params = json!({"cwd":turn.cwd.to_str().ok_or_else(invalid)?});
    let roots = std::iter::once(turn.cwd.as_path())
        .chain(turn.additional_dirs.iter().map(std::path::PathBuf::as_path));
    if multi {
        params["runtimeWorkspaceRoots"] = json!(roots.clone().collect::<Vec<_>>());
    }
    let method = if let Some(thread) = &turn.input.resume_thread {
        params["threadId"] = json!(thread);
        "thread/resume"
    } else {
        "thread/start"
    };
    let id = rpc.request(method, params).await?;
    let response = rpc.reply(id, decline).await?;
    if multi {
        let mismatch = MultiRootUnsupported::error;
        let echoed = response["runtimeWorkspaceRoots"]
            .as_array()
            .ok_or_else(mismatch)?;
        let actual: HashSet<_> = echoed
            .iter()
            .map(|value| verified_dir(value).ok_or_else(mismatch))
            .collect::<io::Result<_>>()?;
        if echoed.len() != actual.len()
            || actual.len() != turn.additional_dirs.len() + 1
            || !roots.clone().all(|root| actual.contains(root))
            || verified_dir(&response["cwd"]).as_deref() != Some(turn.cwd.as_path())
        {
            return Err(mismatch());
        }
    }
    let thread = &response["thread"];
    let thread_id = required_str(&thread["id"])?;
    if turn
        .input
        .resume_thread
        .as_deref()
        .is_some_and(|id| id != thread_id)
        || Path::new(required_str(&thread["cwd"])?).canonicalize()? != turn.cwd
        || thread["status"]["type"] == "active"
    {
        return Err(invalid());
    }
    Ok(thread_id.to_owned())
}

fn verified_dir(value: &Value) -> Option<std::path::PathBuf> {
    let path = Path::new(value.as_str()?);
    path.is_absolute()
        .then(|| super::super::pinning::canonical_dir(path))
        .flatten()
}

async fn own(
    mut rpc: Rpc,
    turn: PinnedTurn,
    mut driver: Driver,
    model: Option<String>,
    effort: Option<String>,
) {
    let setup = supervisor::setup(
        &mut driver,
        setup_timeout(turn.input.resume_thread.is_some()),
        setup(&mut rpc, &turn),
    )
    .await;
    let outcome = match setup {
        Some(Ok(Ok(thread))) => run(&mut rpc, &turn, &mut driver, &thread, model, effort)
            .await
            .unwrap_or(TurnOutcome::Uncertain),
        Some(Ok(Err(error))) if MultiRootUnsupported::matches(&error) => {
            MultiRootUnsupported::outcome()
        }
        None => TurnOutcome::Interrupted,
        _ => intervention("codex_thread_unavailable"),
    };
    driver.finish(outcome, rpc.finish().await).await;
}

fn input(input: &TurnInput) -> Value {
    json!([{"type":"text","text":input.prompt(),"text_elements":[]}])
}

fn turn_event<'a>(frame: &'a Value, thread: &str, turn: &str, method: &str) -> Option<&'a Value> {
    let params = &frame["params"];
    (frame["method"] == method && params["threadId"] == thread && params["turn"]["id"] == turn)
        .then_some(&params["turn"])
}

fn observed_input(frame: &Value, thread: &str, turn: &str, input: Uuid) -> bool {
    let params = &frame["params"];
    frame["method"] == "item/completed"
        && params["threadId"] == thread
        && params["turnId"] == turn
        && params["item"]["type"] == "userMessage"
        && params["item"]["clientId"]
            .as_str()
            .and_then(|id| Uuid::parse_str(id).ok())
            == Some(input)
}

fn terminal(turn: &Value) -> TurnOutcome {
    let status = turn["status"].as_str();
    match status {
        Some("completed") if turn.get("error").is_none_or(Value::is_null) => explicit(true),
        Some("failed") => explicit(false),
        Some("interrupted") => TurnOutcome::Interrupted,
        _ => TurnOutcome::Uncertain,
    }
}

async fn run(
    rpc: &mut Rpc,
    pinned: &PinnedTurn,
    driver: &mut Driver,
    thread: &str,
    model: Option<String>,
    effort: Option<String>,
) -> io::Result<TurnOutcome> {
    let id = rpc.request("turn/start", json!({"threadId":thread,"clientUserMessageId":pinned.input.input_id,"input":input(&pinned.input),"model":model,"effort":effort})).await?;
    let mut native = None::<String>;
    let mut started = None::<String>;
    let mut completed = None::<(String, TurnOutcome)>;
    let mut state = TurnLoop::new();
    let outcome = loop {
        let frame = match state.next(driver, native.is_some(), rpc.next()).await? {
            TurnEvent::Frame(frame) => frame,
            TurnEvent::Steer(turn, reply) => {
                let native = native.as_deref().expect("steer requires a native turn");
                match rpc.request("turn/steer", json!({"threadId":thread,"expectedTurnId":native,"clientUserMessageId":turn.input_id,"input":input(&turn)})).await {
                    Ok(request) => state.track_steer(turn.input_id, request, reply, supervisor::steer_deadline()),
                    Err(error) => { let _ = reply.send(SteerResult::Unknown); return Err(error); }
                }
                continue;
            }
            TurnEvent::Stop => break TurnOutcome::Interrupted,
            TurnEvent::StartTimedOut => break intervention("codex_turn_start_unconfirmed"),
        };
        if let Some((id, method)) = server_request(&frame) {
            rpc.respond(id, decline(method)).await?;
            break intervention("codex_interactive_request_declined");
        }
        if let Some(response) = result(&frame, id) {
            let response = response?;
            native = Some(required_str(&response["turn"]["id"])?.to_owned());
        }
        if frame["params"]["threadId"] == thread {
            if frame["method"] == "turn/started" {
                started = Some(required_str(&frame["params"]["turn"]["id"])?.to_owned());
            }
            if frame["method"] == "turn/completed" {
                let turn = &frame["params"]["turn"];
                completed = Some((required_str(&turn["id"])?.to_owned(), terminal(turn)));
            }
        }
        if let Some(native) = native.as_deref() {
            if !state.running()
                && (started.as_deref() == Some(native)
                    || completed.as_ref().is_some_and(|(id, _)| id == native))
            {
                driver.adopt(thread.to_owned())?;
                driver.running(&pinned.input, true)?;
                state.mark_running();
            }
            if let Some(steer) = state.pending() {
                if observed_input(&frame, thread, native, steer.input_id) {
                    state.resolve_steer(SteerResult::Incorporated(steer.input_id));
                } else if let Some(response) = result(&frame, steer.evidence)
                    && !matches!(response, Ok(response) if response["turnId"] == native)
                {
                    state.resolve_steer(SteerResult::Unknown);
                }
            }
            if completed.as_ref().is_some_and(|(id, _)| id == native) {
                return Ok(completed.expect("matching completion").1);
            }
        }
    };
    let terminal = match native {
        Some(native) => supervisor::stop_outcome(interrupt(rpc, thread, &native)).await,
        None => TurnOutcome::Uncertain,
    };
    if matches!(outcome, TurnOutcome::Interrupted) {
        Ok(terminal)
    } else {
        Ok(outcome)
    }
}

async fn interrupt(rpc: &mut Rpc, thread: &str, turn: &str) -> io::Result<TurnOutcome> {
    rpc.request("turn/interrupt", json!({"threadId":thread,"turnId":turn}))
        .await?;
    loop {
        let frame = rpc.next().await?;
        if let Some((id, method)) = server_request(&frame) {
            rpc.respond(id, decline(method)).await?;
        }
        if let Some(turn) = turn_event(&frame, thread, turn, "turn/completed") {
            return Ok(terminal(turn));
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uuid::Uuid;

    use super::{decline, observed_input, turn_event};

    #[test]
    fn steer_ack_is_not_incorporation_and_other_turns_are_ignored() {
        let input = Uuid::new_v4();
        assert!(!observed_input(
            &json!({"id":7,"result":{"turnId":"turn"}}),
            "thread",
            "turn",
            input
        ));
        let frame = json!({"method":"item/completed","params":{"threadId":"thread","turnId":"turn","item":{"type":"userMessage","clientId":input}}});
        assert!(!observed_input(&frame, "thread", "other", input));
        assert!(observed_input(&frame, "thread", "turn", input));
        assert!(
            turn_event(
                &json!({"id":8,"result":{}}),
                "thread",
                "turn",
                "turn/completed"
            )
            .is_none()
        );
    }

    #[test]
    fn declines_permissions_without_broadening_runtime_policy() {
        assert_eq!(
            decline("item/commandExecution/requestApproval"),
            Some(json!({"decision":"decline"}))
        );
        assert_eq!(
            decline("item/permissions/requestApproval"),
            Some(json!({"permissions":{},"scope":"turn"}))
        );
        assert_eq!(
            decline("item/tool/requestUserInput"),
            Some(json!({"answers":{}}))
        );
    }
}
