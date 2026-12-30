use std::{collections::BTreeMap, io, path::PathBuf, time::Duration};

use owlspace_types::{
    dispatch::DeliveryFailureReason::{
        self, AcpAuthenticationRequired, AcpInteractiveRequestDeclined, AcpNativeAgentRequired,
        AcpPromptStartUnconfirmed, AcpSessionUnavailable,
    },
    runtime_accounts::RuntimeAccountProvider,
};

use serde_json::{Value, json};
use tokio::time;
use uuid::Uuid;

use crate::harnesses::{AcpDialect, ChannelSpec};

use super::{
    ActiveInvocation, InvocationRef, MultiRootSupport, PinnedTurn, RuntimeAdapter, SteerResult,
    TurnInput, TurnOutcome,
    accounts::{self, acp::UsageEvidence, kimi, observed, opencode, qwen, trae},
    native::{Driver, Launch, MultiRootUnsupported, explicit, invalid, required_str},
    options::{allowed_extra, choices},
    rpc::{InteractiveRequestDeclined, ResponseError, Rpc, result, server_request},
    setup_timeout,
    stdio::Stdio,
    supervisor::{self, TurnEvent, TurnLoop},
};

pub(super) struct Acp(pub Launch);

impl Acp {
    fn account_provider(&self) -> Option<RuntimeAccountProvider> {
        let provider = crate::harnesses::find(self.0.harness)?.acp_account?;
        // OpenCode account evidence assumes its standard, HTTP-capable channel.
        if provider == RuntimeAccountProvider::OpenCode
            && (self.0.channel.acp_dialect != AcpDialect::Standard
                || !self.0.channel.allow_remote_http_mcp)
        {
            return None;
        }
        Some(provider)
    }
}

impl RuntimeAdapter for Acp {
    fn probe(&self) -> Option<String> {
        self.0.identity()
    }

    fn shared_account_program(&self) -> Option<(RuntimeAccountProvider, PathBuf)> {
        let provider = self.account_provider()?;
        self.0.program().map(|program| (provider, program))
    }

    fn start(&self, mut turn: PinnedTurn) -> io::Result<ActiveInvocation> {
        if !turn.additional_dirs.is_empty()
            && self.multi_root_support() == MultiRootSupport::NewOnly
        {
            turn.input.resume_thread = None;
        }
        let mut command = self.0.command(&turn)?;
        let usage_evidence = accounts::acp::prepare(
            self.account_provider(),
            &mut command,
            turn.account.as_ref(),
            || self.0.program(),
        )?;
        let io = Stdio::spawn(command)?;
        let (active, driver) = Driver::open(&turn);
        let settings = AcpSettings {
            harness: self.0.harness,
            model: self.0.model.clone(),
            effort: self.0.effort.clone(),
            extras: self.0.acp_config_options.clone(),
        };
        tokio::spawn(own(
            Rpc::new(io, true),
            turn,
            driver,
            self.0.channel,
            settings,
            usage_evidence,
        ));
        Ok(active)
    }

    fn multi_root_support(&self) -> MultiRootSupport {
        if self.0.harness == "kimi-code" {
            MultiRootSupport::NewOnly
        } else {
            MultiRootSupport::Resume
        }
    }

    fn reconcile(&self, _: &InvocationRef, _: Uuid) -> SteerResult {
        SteerResult::Unknown
    }
}

fn decline(method: &str) -> Option<Value> {
    match method {
        "session/request_permission" => Some(json!({"outcome":{"outcome":"cancelled"}})),
        "elicitation/create" => Some(json!({"action":"decline"})),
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

fn select_option<'a>(session: &'a Value, category: &str) -> Option<&'a Value> {
    session["configOptions"]
        .as_array()?
        .iter()
        .find(|option| option["category"] == category && option["type"] == "select")
}

fn project_directories(initialized: &Value, turn: &PinnedTurn) -> io::Result<Option<Value>> {
    if turn.additional_dirs.is_empty() {
        return Ok(None);
    }
    let capabilities = &initialized["agentCapabilities"]["sessionCapabilities"];
    let reports_kimi = initialized["agentInfo"]["name"]
        .as_str()
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("Kimi Code CLI") || name.eq_ignore_ascii_case("kimi-cli")
        });
    if !capabilities["additionalDirectories"].is_object()
        || (reports_kimi && turn.input.resume_thread.is_some())
    {
        return Err(MultiRootUnsupported::error());
    }
    Ok(Some(json!(turn.additional_dirs)))
}

struct AcpSettings {
    harness: &'static str,
    model: Option<String>,
    effort: Option<String>,
    extras: BTreeMap<String, String>,
}

fn option_by_id<'a>(session: &'a Value, id: &str) -> Option<&'a Value> {
    session["configOptions"]
        .as_array()?
        .iter()
        .find(|option| option["id"] == id && option["type"] == "select")
}

async fn apply_settings(
    rpc: &mut Rpc,
    id: &str,
    session: &mut Value,
    settings: &AcpSettings,
) -> io::Result<()> {
    if !settings
        .extras
        .iter()
        .all(|(id, value)| allowed_extra(settings.harness, id, value))
    {
        return Err(invalid());
    }
    let mut checked = Vec::new();
    for (category, desired) in [
        ("model", settings.model.as_deref()),
        ("thought_level", settings.effort.as_deref()),
    ] {
        if let Some(value) = desired {
            let option = select_option(session, category).ok_or(io::ErrorKind::Unsupported)?;
            let option_id = required_str(&option["id"])?.to_owned();
            set_option(rpc, id, session, &option_id, value).await?;
            checked.push((option_id, value));
        }
    }
    let mut remaining = settings.extras.clone();
    // Each response may add, drop, or reorder controls after a dependent choice.
    while !remaining.is_empty() {
        let option_id = session["configOptions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|option| option["type"] == "select")
            .filter_map(|option| option["id"].as_str())
            .find(|id| remaining.contains_key(*id))
            .ok_or(io::ErrorKind::Unsupported)?
            .to_owned();
        let value = settings.extras.get(&option_id).ok_or_else(invalid)?;
        if checked.iter().any(|(applied, _)| applied == &option_id) {
            return Err(invalid());
        }
        set_option(rpc, id, session, &option_id, value).await?;
        remaining.remove(&option_id);
        checked.push((option_id, value));
    }
    if !checked.iter().all(|(id, value)| {
        option_by_id(session, id).is_some_and(|option| option["currentValue"] == *value)
    }) {
        return Err(invalid());
    }
    Ok(())
}

async fn set_option(
    rpc: &mut Rpc,
    id: &str,
    session: &mut Value,
    option_id: &str,
    value: &str,
) -> io::Result<()> {
    let option = option_by_id(session, option_id).ok_or(io::ErrorKind::Unsupported)?;
    if !choices(option).any(|option| option["value"] == value) {
        return Err(invalid());
    }
    if option["currentValue"] != value {
        *session = call(
            rpc,
            "session/set_config_option",
            json!({"sessionId":id,"configId":option_id,"value":value}),
        )
        .await?;
        if !option_by_id(session, option_id).is_some_and(|option| option["currentValue"] == value) {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(super) async fn preview_options(
    rpc: &mut Rpc,
    cwd: &std::path::Path,
) -> io::Result<Vec<owlspace_types::fleet::RuntimeConfigOption>> {
    let initialized = initialize(rpc).await?;
    if initialized["protocolVersion"] != 1
        || !initialized["agentCapabilities"]["sessionCapabilities"]["options"].is_object()
    {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let payload = call(
        rpc,
        "session/options",
        json!({"cwd": cwd.to_str().ok_or_else(invalid)?}),
    )
    .await?;
    Ok(super::options::acp_catalog("a13n-harness-ui", &payload))
}

async fn initialize(rpc: &mut Rpc) -> io::Result<Value> {
    call(rpc, "initialize", json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"owlspace","version":env!("CARGO_PKG_VERSION")}})).await
}

async fn setup(
    rpc: &mut Rpc,
    turn: &PinnedTurn,
    channel: &ChannelSpec,
    settings: &AcpSettings,
) -> io::Result<(String, Option<String>)> {
    let model = settings.model.as_deref();
    let initialized = initialize(rpc).await?;
    let minimax = turn
        .account
        .as_ref()
        .is_some_and(|account| account.provider == RuntimeAccountProvider::MiniMaxCode);
    if minimax && !super::accounts::minimax::initialized(&initialized) {
        return Err(invalid());
    }
    let grok_model = if let Some(account) = &turn.account
        && account.provider == RuntimeAccountProvider::GrokBuild
    {
        Some(super::accounts::grok::model(&initialized, model)?)
    } else {
        None
    };
    let method = session_method(&initialized, turn.input.resume_thread.is_some())?;
    let mut params = json!({"cwd":turn.cwd.to_str().ok_or_else(invalid)?,"mcpServers":[]});
    if let Some(directories) = project_directories(&initialized, turn)? {
        params["additionalDirectories"] = directories;
    }
    if channel.allow_remote_http_mcp
        && initialized["agentCapabilities"]["mcpCapabilities"]["http"] == true
        && let Some(remote) = &turn.remote_mcp
        && let Some(server) = remote.for_acp(&turn.fetched).await
    {
        params["mcpServers"] = json!([server]);
    }
    if let Some(id) = &turn.input.resume_thread {
        params["sessionId"] = json!(id);
    }
    let mut session = call(rpc, method, params).await?;
    let minimax_model = if minimax {
        Some(super::accounts::minimax::effective_model(&session, model)?)
    } else {
        None
    };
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
    let configured = apply_settings(rpc, &id, &mut session, settings).await;
    if let Some(sink) = &turn.session_options {
        sink.record(settings.harness, &session);
    }
    configured?;
    let effective_model = select_option(&session, "model")
        .and_then(|option| option["currentValue"].as_str())
        .map(ToOwned::to_owned);
    if let Some(expected) = grok_model.as_ref()
        && effective_model
            .as_ref()
            .is_some_and(|actual| actual != expected)
    {
        return Err(invalid());
    }
    if let Some(expected) = minimax_model.as_deref() {
        let effective = effective_model
            .as_deref()
            .or_else(|| session["models"]["currentModelId"].as_str());
        if effective != Some(expected) {
            return Err(invalid());
        }
    }
    Ok((id, effective_model.or(grok_model).or(minimax_model)))
}

#[expect(
    clippy::too_many_lines,
    reason = "one process owner fences setup, prompting and teardown"
)]
async fn own(
    mut rpc: Rpc,
    mut turn: PinnedTurn,
    mut driver: Driver,
    channel: &ChannelSpec,
    settings: AcpSettings,
    usage_evidence: Option<UsageEvidence>,
) {
    let sink = turn.observed_usage.as_ref();
    let qwen_sample = matches!(usage_evidence, Some(UsageEvidence::Qwen(None)))
        && sink.is_some_and(observed::Sink::begin);
    let start = async {
        let verified = if let (Some(UsageEvidence::Kimi(program)), Some(account)) =
            (&usage_evidence, &turn.account)
        {
            let (identity, verified_model) = kimi::inspect(
                program,
                &account.home,
                Some(&turn.cwd),
                settings.model.as_deref(),
            )
            .await?;
            if identity != account.fingerprint {
                return Err(invalid());
            }
            Some(verified_model)
        } else {
            None
        };
        let result = setup(&mut rpc, &turn, channel, &settings).await?;
        if let (Some(UsageEvidence::MiniMax(program)), Some(account)) =
            (&usage_evidence, &turn.account)
        {
            let (region, public) = super::accounts::minimax::region(&account.fingerprint)?;
            if super::accounts::minimax::seat(program, &account.home, region, public).await?
                != account.fingerprint
            {
                return Err(invalid());
            }
        }
        if let Some(UsageEvidence::Grok(_socket)) = &usage_evidence
            && let Some(account) = &turn.account
            && super::accounts::grok::verify(&mut rpc).await?.0 != account.fingerprint
        {
            return Err(invalid());
        }
        if let (Some(UsageEvidence::Qwen(Some(program))), Some(account)) =
            (&usage_evidence, &turn.account)
            && (!qwen::subscription_model(result.1.as_deref())
                || qwen::identity(program, &account.home).await? != account.fingerprint)
        {
            return Err(invalid());
        }
        if let (Some(UsageEvidence::OpenCode(program)), Some(account)) =
            (&usage_evidence, &turn.account)
            && (!result.1.as_deref().is_some_and(opencode::is_go_model)
                || opencode::identity(program, &account.home, &turn.cwd).await?
                    != account.fingerprint)
        {
            return Err(invalid());
        }
        if verified
            .as_ref()
            .is_some_and(|verified| result.1.as_ref() != Some(verified))
        {
            return Err(invalid());
        }
        Ok(result)
    };
    let setup = supervisor::setup(
        &mut driver,
        setup_timeout(turn.input.resume_thread.is_some()),
        start,
    )
    .await;
    let outcome = match setup {
        Some(Ok(Ok((session, model)))) => {
            let quota_sink = match (usage_evidence.as_ref(), turn.observed_usage.take()) {
                (Some(UsageEvidence::OpenCode(program)), Some(sink)) if turn.account.is_none() => {
                    opencode::observe(program.clone(), turn.cwd.clone(), model.as_deref(), sink);
                    None
                }
                (Some(UsageEvidence::Trae(program)), Some(sink)) => {
                    trae::observe(program.clone(), turn.cwd.clone(), sink);
                    None
                }
                (Some(UsageEvidence::Qwen(None)), Some(sink)) => {
                    (qwen_sample && qwen::subscription_model(model.as_deref())).then_some(sink)
                }
                _ => None,
            };
            prompt(
                &mut rpc,
                &turn,
                &mut driver,
                &session,
                (channel.acp_dialect, settings.harness),
                quota_sink.as_ref(),
            )
            .await
            .unwrap_or(TurnOutcome::Uncertain)
        }
        Some(Ok(Err(error))) if MultiRootUnsupported::matches(&error) => {
            MultiRootUnsupported::outcome()
        }
        Some(Ok(Err(error))) => {
            TurnOutcome::AcpFailure(failure_reason(&error).unwrap_or(AcpSessionUnavailable))
        }
        None => TurnOutcome::Interrupted,
        Some(Err(_)) => TurnOutcome::AcpFailure(AcpSessionUnavailable),
    };
    driver.finish(outcome, rpc.finish().await).await;
}

fn failure_reason(error: &io::Error) -> Option<DeliveryFailureReason> {
    if matches!(error.get_ref(), Some(source) if source.is::<InteractiveRequestDeclined>()) {
        return Some(AcpInteractiveRequestDeclined);
    }
    let response = ResponseError::get(error)?;
    match response.data_code.as_deref() {
        Some("acp_native_agent_required") => Some(AcpNativeAgentRequired),
        Some("authentication_required" | "acp_authentication_required") => {
            Some(AcpAuthenticationRequired)
        }
        _ if response.code == -32000 => Some(AcpAuthenticationRequired),
        _ => None,
    }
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

fn steer_evidence(
    request_id: u64,
    input_id: Uuid,
    frame: &Value,
    session: &str,
    turn_id: Option<&str>,
) -> Option<SteerResult> {
    match result(frame, request_id) {
        Some(Err(_)) => return Some(SteerResult::Unknown),
        Some(Ok(reply)) => match reply["delivery"].as_str() {
            Some("unknown") => return Some(SteerResult::Unknown),
            Some("not_delivered") => return Some(SteerResult::NotIncorporatedNoLateArrival),
            _ => (),
        },
        None => (),
    }
    // The exact checkpoint can arrive before the RPC reply; a success reply
    // on its own is not evidence that the input reached the running turn.
    let params = &frame["params"];
    (frame["method"] == "_a13n/input_accepted"
        && frame.get("id").is_none()
        && frame.get("result").is_none()
        && frame.get("error").is_none()
        && params["sessionId"] == session
        && turn_id.is_some_and(|turn_id| params["turnId"] == turn_id)
        && params["inputId"] == input_id.to_string())
    .then_some(SteerResult::Incorporated(input_id))
}

enum PromptExit {
    Terminal(TurnOutcome),
    Cancel(TurnOutcome),
}

fn prompt_params(input: &TurnInput, session: &str, turn_id: Option<&str>) -> Value {
    let mut params = json!({"sessionId":session,"prompt":[{"type":"text","text":input.prompt()}]});
    if let Some(turn_id) = turn_id {
        params["_meta"] =
            json!({"dev.a13n.harness-ui":{"turnId":turn_id,"inputIds":[input.input_id]}});
    }
    params
}

async fn prompt(
    rpc: &mut Rpc,
    turn: &PinnedTurn,
    driver: &mut Driver,
    session: &str,
    (dialect, harness): (AcpDialect, &str),
    quota_sink: Option<&observed::Sink>,
) -> io::Result<TurnOutcome> {
    let turn_id = (dialect == AcpDialect::A13nHarnessUi).then(|| Uuid::new_v4().to_string());
    let params = prompt_params(&turn.input, session, turn_id.as_deref());
    let Ok(id) = rpc.request("session/prompt", params).await else {
        return Ok(TurnOutcome::AcpFailure(AcpPromptStartUnconfirmed));
    };
    let mut state = TurnLoop::new();
    let outcome = async {
        loop {
            let frame = match state.next(driver, turn_id.is_some(), rpc.next()).await? {
                TurnEvent::Frame(frame) => frame,
                TurnEvent::Steer(input, reply) => {
                    let turn_id = turn_id.as_deref().expect("only the a13n dialect supports steer");
                    // The subprocess fixture deliberately drops a steer acknowledgement.
                    let deadline = if cfg!(test) {
                        time::Instant::now() + Duration::from_secs(2)
                    } else {
                        supervisor::steer_deadline()
                    };
                    let params = json!({"sessionId":session,"turnId":turn_id,"inputId":input.input_id,"text":input.prompt()});
                    match rpc.request("_a13n/steer", params).await {
                        Ok(request) => state.track_steer(input.input_id, request, reply, deadline),
                        Err(error) => {
                            let _ = reply.send(SteerResult::Unknown);
                            return Err(error);
                        }
                    }
                    continue;
                }
                TurnEvent::Stop => break Ok(PromptExit::Cancel(TurnOutcome::Interrupted)),
                TurnEvent::StartTimedOut => {
                    break Ok(PromptExit::Cancel(TurnOutcome::AcpFailure(AcpPromptStartUnconfirmed)));
                }
            };
            if let Some((id, method)) = server_request(&frame) {
                let _ = rpc.respond(id, decline(method)).await;
                break Ok(PromptExit::Cancel(TurnOutcome::AcpFailure(AcpInteractiveRequestDeclined)));
            }
            if let Some(evidence) = state.pending().and_then(|steer| {
                steer_evidence(steer.evidence, steer.input_id, &frame, session, turn_id.as_deref())
            }) {
                state.resolve_steer(evidence);
            }
            let update = &frame["params"];
            if frame["method"] == "session/update" && update["sessionId"] == session
                && update["update"]["sessionUpdate"] == "config_option_update"
                && let Some(sink) = &turn.session_options
            {
                sink.record(harness, &update["update"]);
            }
            let response = result(&frame, id);
            if !state.running()
                && (activity(&frame, session)
                    || matches!(response.as_ref(), Some(Ok(r)) if r["stopReason"] == "end_turn"))
            {
                state.mark_running();
                driver.adopt(session.to_owned())?;
                driver.running(&turn.input, turn_id.is_some())?;
            }
            if let Some(response) = response {
                if response.is_err()
                    && frame.get("result").is_none()
                    && let Some(sink) = quota_sink
                    && let Some(quota) = qwen::quota(&frame["error"])
                {
                    sink.record_scoped(quota);
                }
                return match response {
                    Ok(response) => Ok(PromptExit::Terminal(terminal(response))),
                    Err(error) => match failure_reason(&error) {
                        Some(reason) => Ok(PromptExit::Terminal(TurnOutcome::AcpFailure(reason))),
                        None => Err(error),
                    },
                };
            }
        }
    }.await;
    state.resolve_steer(SteerResult::Unknown);
    match outcome {
        Err(_) | Ok(PromptExit::Terminal(TurnOutcome::Uncertain)) if !state.running() => {
            Ok(TurnOutcome::AcpFailure(AcpPromptStartUnconfirmed))
        }
        Err(error) => Err(error),
        Ok(PromptExit::Terminal(outcome)) => Ok(outcome),
        Ok(PromptExit::Cancel(outcome)) => {
            let cancellation = cancel_prompt(rpc, session, id).await;
            if matches!(outcome, TurnOutcome::Interrupted)
                || matches!(
                    cancellation,
                    TurnOutcome::AcpFailure(AcpInteractiveRequestDeclined)
                )
            {
                Ok(cancellation)
            } else {
                Ok(outcome)
            }
        }
    }
}

async fn cancel_prompt(rpc: &mut Rpc, session: &str, id: u64) -> TurnOutcome {
    let mut declined = false;
    let response = supervisor::with_stop_grace(async {
        rpc.notify("session/cancel", Some(json!({"sessionId":session})))
            .await?;
        loop {
            let frame = rpc.next().await?;
            if let Some((id, method)) = server_request(&frame) {
                declined = true;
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
    if declined {
        return TurnOutcome::AcpFailure(AcpInteractiveRequestDeclined);
    }
    match response {
        Ok(outcome) => outcome,
        _ => TurnOutcome::Uncertain,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::daemon::runtime::protocol_tests::{fixture_bin, fixture_ready};

    #[test]
    fn only_associated_negative_replies_or_exact_notifications_settle_steer() {
        let input_id = Uuid::new_v4();
        let evidence = |frame: Value| steer_evidence(7, input_id, &frame, "session", Some("turn"));
        assert_eq!(
            evidence(json!({"id":7,"result":{"delivery":"not_delivered"}})),
            Some(SteerResult::NotIncorporatedNoLateArrival)
        );
        assert_eq!(
            evidence(json!({"id":7,"result":{"delivery":"unknown"}})),
            Some(SteerResult::Unknown)
        );
        assert_eq!(
            evidence(json!({"id":7,"error":{"code":-32601}})),
            Some(SteerResult::Unknown)
        );
        assert_eq!(
            evidence(json!({"id":8,"result":{"delivery":"not_delivered"}})),
            None
        );
        assert_eq!(
            evidence(json!({"id":7,"result":{"delivery":"accepted"}})),
            None
        );
        let checkpoint = json!({"method":"_a13n/input_accepted","params":{"sessionId":"session","turnId":"turn","inputId":input_id}});
        let mut malformed = checkpoint.clone();
        malformed["result"] = json!(null);
        assert_eq!(evidence(malformed), None);
        assert_eq!(
            evidence(checkpoint),
            Some(SteerResult::Incorporated(input_id))
        );
    }

    #[tokio::test]
    async fn setup_writes_decline_on_the_wire_before_returning_the_intervention_cause() {
        for request in ["elicitation/create", "cursor/ask_question"] {
            let root = tempfile::tempdir().unwrap();
            std::fs::write(root.path().join(".fixture-request"), request).unwrap();
            let mut command = tokio::process::Command::new(fixture_bin());
            command
                .current_dir(root.path())
                .arg("acp-interactive-setup");
            let mut rpc = Rpc::new(Stdio::spawn(command).unwrap(), true);
            let error = time::timeout(
                Duration::from_secs(5),
                call(&mut rpc, "initialize", json!({"protocolVersion":1})),
            )
            .await
            .unwrap()
            .unwrap_err();
            assert!(error.get_ref().unwrap().is::<InteractiveRequestDeclined>());
            // The production owner stops the subprocess immediately after setup fails.
            // Keep the pipe open here so the fixture can verify the serialized reply.
            fixture_ready(root.path(), "trace").await;
            assert_eq!(
                std::fs::read_to_string(root.path().join("trace")).unwrap(),
                "verified"
            );
            rpc.finish().await;
        }
    }

    #[tokio::test]
    async fn preview_uses_only_initialize_and_session_options() {
        let root = tempfile::tempdir().unwrap();
        let mut command = tokio::process::Command::new(fixture_bin());
        command.current_dir(root.path()).arg("acp-options-preview");
        let mut rpc = Rpc::new(Stdio::spawn(command).unwrap(), true);
        let options = time::timeout(
            Duration::from_secs(5),
            preview_options(&mut rpc, root.path()),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(options.iter().any(|option| option.id == "provider_model"));
        rpc.finish().await;
        assert!(root.path().join("preview-options").is_file());
        assert!(!root.path().join("preview-created-session").exists());
    }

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
