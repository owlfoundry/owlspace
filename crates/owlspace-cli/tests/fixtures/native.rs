// Standalone std-only executable shared by adapter and real-daemon tests.
// Invoked directly as a native process, including under Windows ConPTY.
use std::{
    env, fs,
    io::{self, BufRead, Write},
    path::Path,
    process::Command,
    thread,
    time::Duration,
};

fn read() -> String {
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line).unwrap();
    line
}

fn send(line: impl AsRef<str>) {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{}", line.as_ref()).unwrap();
    stdout.flush().unwrap();
}

fn expect(line: &str, fields: &[&str]) {
    for field in fields {
        assert!(line.contains(field), "expected {field:?} in {line:?}");
    }
}

// Compact JSON scalar values emitted by the adapter. Keep them encoded when echoing
// them back so platform-specific path separators and quoting round-trip unchanged.
fn field<'a>(line: &'a str, key: &str) -> &'a str {
    let mut chars = line
        .split_once(&format!("\"{key}\":"))
        .unwrap()
        .1
        .char_indices();
    let cutoff = if chars.next().unwrap().1 == '"' {
        loop {
            match chars.next().unwrap() {
                (i, '"') => break i + 1,
                (_, '\\') => {
                    chars.next().unwrap();
                }
                _ => (),
            }
        }
    } else {
        chars.find(|&(_, c)| c == ',' || c == '}').unwrap().0
    };
    &line.split_once(&format!("\"{key}\":")).unwrap().1[..cutoff]
}

fn q(value: &str) -> String {
    let mut quoted = String::from("\"");
    for c in value.chars() {
        match c {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            c if c.is_control() => quoted.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

fn cwd() -> String {
    q(env::current_dir()
        .unwrap()
        .canonicalize()
        .unwrap()
        .to_str()
        .unwrap())
}

fn reply(request: &str, result: &str) {
    let id = field(request, "id");
    send(format!(
        r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#
    ));
}

fn argument<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str())
}

fn session(mode: &str, requested: Option<&str>) -> String {
    if let Some(requested) = requested {
        let id = requested.trim_matches('"');
        assert!(Path::new(id).is_file(), "resume an existing session");
        return id.into();
    }
    let number = fs::read_dir(".").unwrap().count();
    let id = format!("fixture-{mode}-{number}");
    fs::write(&id, "session").unwrap();
    id
}

fn cancel_trial(line: &str) -> bool {
    line.contains("local protocol check for cancellation")
}

fn end_on_cancel() -> bool {
    env::current_exe().unwrap().with_extension("end-on-cancel").is_file()
}

fn spawn_writer() -> std::process::Child {
    Command::new(env::current_exe().unwrap())
        .arg("writer-child")
        .spawn()
        .unwrap()
}

fn writer_child() {
    use std::{io::Read, net::{SocketAddr, TcpStream}};

    let address: SocketAddr = fs::read_to_string(".writer-control").unwrap().parse().unwrap();
    let mut socket = TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    socket.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut command = [0; 7];
    match socket.read_exact(&mut command) {
        Ok(()) => {
            assert_eq!(&command, b"release");
            socket.write_all(b"!").unwrap();
        }
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => (),
        Err(error) => panic!("writer control disconnected: {error}"),
    }
}

fn claude(mode: &str, args: &[String]) {
    if mode == "claude-skills" {
        let dirs: Vec<_> = args.windows(2).filter(|pair| pair[0] == "--add-dir")
            .map(|pair| pair[1].as_str()).collect();
        let organization = env::var("OWLSPACE_ORGANIZATION_SKILLS_DIR").unwrap_or_default();
        let workspace = env::var("OWLSPACE_WORKSPACE_SKILLS_DIR").unwrap_or_default();
        let personal = env::var("OWLSPACE_PERSONAL_SKILLS_DIR").unwrap_or_default();
        fs::write("skill-launch", format!("{}\n{organization}\n{workspace}\n{personal}", dirs.join("|"))).unwrap();
    }
    let new = argument(args, "--session-id");
    let id = new.or_else(|| argument(args, "--resume")).unwrap();
    if mode == "claude-pty" {
        locator(args, "--");
        return;
    }
    if new.is_some() {
        fs::write(id, "session").unwrap();
    } else {
        assert!(Path::new(id).is_file());
    }
    let line = read();
    expect(
        &line,
        &[r#""type":"user""#, &format!(r#""session_id":"{id}""#)],
    );
    let input = field(&line, "uuid");
    send(format!(
        r#"{{"type":"user","session_id":"{id}","uuid":{input},"isReplay":true}}"#
    ));
    if mode == "claude-lost" {
        return;
    }
    send(format!(
        r#"{{"type":"result","session_id":"00000000-0000-0000-0000-000000000000","user_message_uuid":{input},"is_error":true,"subtype":"error_during_execution"}}"#
    ));
    let mut writer = (mode == "claude-writer").then(spawn_writer);
    let success = format!(
        r#"{{"type":"result","session_id":"{id}","user_message_uuid":{input},"is_error":false,"subtype":"success","stop_reason":"end_turn","num_turns":1}}"#
    );
    if writer.is_some() || cancel_trial(&line) {
        send(format!(
            r#"{{"type":"assistant","session_id":"{id}","parent_tool_use_id":null}}"#
        ));
        let interrupt = read();
        expect(&interrupt, &["interrupt"]);
        if end_on_cancel() {
            send(&success);
        } else {
            if writer.is_some() {
                fs::write(".writer-terminal", "result while writer is live").unwrap();
            }
            send(format!(
                r#"{{"type":"result","session_id":"{id}","user_message_uuid":{input},"is_error":true,"terminal_reason":"aborted_streaming"}}"#
            ));
            if let Some(writer) = &mut writer {
                writer.wait().unwrap();
            }
        }
    } else if mode == "claude-permission" {
        send(
            r#"{"type":"control_request","request_id":"permission","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion"}}"#,
        );
        expect(
            &read(),
            &[r#""request_id":"permission""#, r#""behavior":"deny""#],
        );
        fs::write("trace", "verified").unwrap();
    } else if mode == "claude-error" {
        send(format!(
            r#"{{"type":"result","session_id":"{id}","user_message_uuid":{input},"is_error":true,"subtype":"error_during_execution"}}"#
        ));
    } else {
        hold();
        send(success);
    }
}

fn acp(mode: &str) {
    let init = read();
    expect(
        &init,
        &[r#""method":"initialize""#, r#""protocolVersion":1"#],
    );
    let configured_request = fs::read_to_string(".fixture-request").ok();
    let request = configured_request.as_deref().unwrap_or("session/request_permission");
    if mode == "acp-interactive-setup" {
        acp_interaction(request);
        assert!(read().is_empty(), "setup continued after decline");
        return;
    }
    let a13n = mode.starts_with("acp-a13n");
    let resume = a13n || mode == "acp-scoped";
    let http = resume || matches!(mode, "acp-http" | "acp-http-rejected");
    reply(
        &init,
        &format!(
            r#"{{"protocolVersion":1,"agentCapabilities":{{"loadSession":true,"sessionCapabilities":{},"mcpCapabilities":{{"http":{http}}}}}}}"#,
            if resume { r#"{"resume":{}}"# } else { "{}" },
        ),
    );
    let establish = read();
    expect(&establish, &[&format!(r#""cwd":{}"#, cwd())]);
    let resumed = !establish.contains("session/new");
    if resumed {
        expect(&establish, &[if resume { "session/resume" } else { "session/load" }]);
    }
    if mode == "acp-http" {
        let url = fs::read_to_string(".fixture-mcp-url").unwrap();
        expect(
            &establish,
            &[
                &format!(r#""url":{}"#, q(&url)),
                r#""type":"http"#,
                &format!(
                    r#""name":"Authorization","value":"Bearer {}""#,
                    "owls_agent_fixture"
                ),
            ],
        );
    } else {
        expect(&establish, &[r#""mcpServers":[]"#]);
        assert!(!establish.contains("unattendedSafeMcpServers"));
    }
    let id = session("acp", resumed.then(|| field(&establish, "sessionId")));
    if resumed {
        if !resume {
            acp_update(&id, "replayed");
        }
        reply(&establish, "{}");
    } else {
        reply(&establish, &format!(r#"{{"sessionId":"{id}"}}"#));
    }
    let prompt = read();
    expect(
        &prompt,
        &["session/prompt", &format!(r#""sessionId":"{id}""#)],
    );
    let turn_id = if a13n {
        expect(&prompt, &["\"dev.a13n.harness-ui\":{", r#""inputIds":[""#]);
        let turn_id = field(&prompt, "turnId");
        let input_ids = prompt.split_once(r#""inputIds":["#).unwrap().1;
        let input_id = input_ids.split_once(']').unwrap().0;
        assert_eq!(turn_id.len(), 38);
        assert_eq!(input_id.len(), 38);
        assert_ne!(input_id, turn_id);
        if let Ok(expected) = fs::read_to_string(".fixture-input-id") {
            assert_eq!(input_id, q(&expected));
        }
        let key = format!("{id}.turn");
        if let Ok(previous) = fs::read_to_string(&key) {
            assert_ne!(turn_id, previous, "fresh turn ID on resume");
        }
        fs::write(key, turn_id).unwrap();
        Some(turn_id)
    } else {
        assert!(!prompt.contains("dev.a13n.harness-ui"));
        None
    };
    if mode == "acp-writer" {
        let mut writer = spawn_writer();
        acp_update(&id, "working");
        expect(&read(), &["session/cancel", &id]);
        fs::write(".writer-terminal", "error while writer is live").unwrap();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{},"error":{{"code":-32800,"message":"cancelled"}}}}"#,
            field(&prompt, "id")
        ));
        writer.wait().unwrap();
    } else if matches!(mode, "acp-permission" | "acp-interactive-prompt") {
        acp_interaction(request);
        expect(&read(), &["session/cancel", &id]);
        reply(&prompt, r#"{"stopReason":"cancelled"}"#);
    } else if mode == "acp-immediate-end" {
        reply(&prompt, r#"{"stopReason":"end_turn"}"#);
    } else if mode == "acp-load-replay" {
        assert!(resumed);
        fs::write(".fixture-prompted", "ready").unwrap();
        hold();
        // A failed current prompt without current progress must not adopt or run.
        reply(&prompt, r#"{"stopReason":"refusal"}"#);
    } else {
        acp_update(&id, "working");
        let cancel = cancel_trial(&prompt)
            || mode == "acp-interactive-cancel"
            || mode.starts_with("acp-a13n-steer");
        if let Some(turn_id) = turn_id
            && (cancel || Path::new(".fixture-steer").exists())
            && !acp_steer(mode, &id, turn_id)
        {
            return;
        }
        if cancel {
            expect(&read(), &["session/cancel", &id]);
            if mode == "acp-interactive-cancel" {
                acp_interaction(request);
            }
            if end_on_cancel() {
                reply(&prompt, r#"{"stopReason":"end_turn"}"#);
            } else {
                reply(&prompt, r#"{"stopReason":"cancelled"}"#);
            }
        } else {
            hold();
            reply(&prompt, r#"{"stopReason":"end_turn"}"#);
        }
    }
}

fn acp_update(session: &str, text: &str) {
    send(format!(
        r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"{session}","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"{text}"}}}}}}}}"#
    ));
}

fn acp_interaction(method: &str) {
    send(format!(
        r#"{{"jsonrpc":"2.0","id":"interaction","method":"{method}","params":{{}}}}"#,
    ));
    let response = read();
    expect(&response, &[r#""jsonrpc":"2.0""#, r#""id":"interaction""#]);
    match method {
        "session/request_permission" => expect(&response, &[r#""result":{"outcome":{"outcome":"cancelled"}}"#]),
        "elicitation/create" => expect(&response, &[r#""result":{"action":"decline"}"#]),
        _ => {
            expect(&response, &["\"error\":{", r#""code":-32601"#]);
            assert!(!response.contains(r#""result":"#));
        }
    }
    fs::write(".trace-pending", "verified").unwrap();
    fs::rename(".trace-pending", "trace").unwrap();
}

fn acp_steer(mode: &str, session: &str, turn: &str) -> bool {
    let steer = read();
    expect(&steer, &[r#""method":"_a13n/steer""#, r#""text":""#]);
    assert_eq!(field(&steer, "sessionId"), q(session));
    assert_eq!(field(&steer, "turnId"), turn);
    let input = field(&steer, "inputId");
    assert_eq!(input.len(), 38);
    let accepted = |session: &str, turn: &str, input: &str| {
        send(format!(
            r#"{{"jsonrpc":"2.0","method":"_a13n/input_accepted","params":{{"sessionId":"{session}","turnId":{turn},"inputId":{input}}}}}"#
        ));
    };
    match mode {
        "acp-a13n-steer-disconnect" => return false,
        "acp-a13n-steer-error" => send(format!(
            r#"{{"jsonrpc":"2.0","id":{},"error":{{"code":-32602,"message":"invalid params"}}}}"#,
            field(&steer, "id")
        )),
        "acp-a13n-steer" | "acp-a13n-steer-timeout" => {
            // A reply and each individual scope mismatch leave steering unresolved.
            reply(&steer, r#"{"delivery":"delivered"}"#);
            accepted("foreign-session", turn, input);
            accepted(session, r#""foreign-turn""#, input);
            accepted(session, turn, r#""foreign-input""#);
            fs::write(".fixture-steer-ack", "sent").unwrap();
            if mode == "acp-a13n-steer" {
                wait_for("incorporate");
                accepted(session, turn, input);
            }
        }
        _ => {
            // The publication and RPC response can arrive in either order.
            accepted(session, turn, input);
            reply(&steer, r#"{"delivery":"delivered"}"#);
        }
    }
    true
}

fn codex(mode: &str) {
    let init = read();
    expect(&init, &[r#""method":"initialize""#]);
    reply(&init, r#"{"userAgent":"fixture"}"#);
    expect(&read(), &[r#""method":"initialized""#]);
    let establish = read();
    let resume = establish.contains("thread/resume");
    expect(
        &establish,
        &[
            if resume {
                "thread/resume"
            } else {
                "thread/start"
            },
            &format!(r#""cwd":{}"#, cwd()),
        ],
    );
    let id = session("codex", resume.then(|| field(&establish, "threadId")));
    reply(
        &establish,
        &format!(
            r#"{{"thread":{{"id":"{id}","cwd":{},"status":{{"type":"idle"}}}}}}"#,
            cwd()
        ),
    );
    let start = read();
    expect(&start, &["turn/start", r#""text_elements":[]"#, &id]);
    reply(&start, r#"{"turn":{"id":"pinned"}}"#);
    let turn_event = |kind: &str, turn: &str, status: &str| {
        send(format!(
            r#"{{"method":"turn/{kind}","params":{{"threadId":"{id}","turn":{{"id":"{turn}","status":"{status}","error":null}}}}}}"#
        ))
    };
    turn_event("completed", "stale", "failed");
    turn_event("started", "pinned", "inProgress");
    if mode == "codex-permission" {
        send(r#"{"id":"approval","method":"item/commandExecution/requestApproval","params":{}}"#);
        expect(&read(), &[r#""id":"approval""#, r#""decision":"decline""#]);
        expect(&read(), &["turn/interrupt", &id, "pinned"]);
        turn_event("completed", "pinned", "interrupted");
    } else if mode == "codex-steer"
        || cancel_trial(&start)
        || Path::new(".fixture-steer").exists()
    {
        let steer = read();
        expect(&steer, &["turn/steer", &id, "pinned"]);
        let client = field(&steer, "clientUserMessageId");
        reply(&steer, r#"{"turnId":"pinned"}"#);
        send(format!(
            r#"{{"method":"item/completed","params":{{"threadId":"{id}","turnId":"stale","item":{{"type":"userMessage","clientId":{client}}}}}}}"#
        ));
        if mode == "codex-steer" {
            while !Path::new("incorporate").exists() {
                thread::sleep(Duration::from_millis(10));
            }
        }
        send(format!(
            r#"{{"method":"item/completed","params":{{"threadId":"{id}","turnId":"pinned","item":{{"type":"userMessage","clientId":{client}}}}}}}"#
        ));
        if Path::new(".fixture-steer").exists() {
            hold();
            turn_event("completed", "pinned", "completed");
        } else {
            expect(&read(), &["turn/interrupt", &id, "pinned"]);
            turn_event("completed", "pinned", if end_on_cancel() { "completed" } else { "interrupted" });
        }
    } else {
        hold();
        turn_event("completed", "pinned", "completed");
    }
}

fn pi(mode: &str) {
    let path = env::current_dir().unwrap().join("fixture.jsonl");
    fs::write(
        &path,
        format!(r#"{{"type":"session","id":"fixture-id","cwd":{}}}"#, cwd()) + "\n",
    )
    .unwrap();
    let path = path.canonicalize().unwrap();
    let session_file = q(path.to_str().unwrap());
    let state = |request: &str| {
        expect(request, &["get_state"]);
        send(format!(
            r#"{{"type":"response","command":"get_state","id":{},"success":true,"data":{{"sessionId":"fixture-id","sessionFile":{session_file},"isStreaming":false,"isCompacting":false,"pendingMessageCount":0}}}}"#,
            field(request, "id")
        ));
    };
    let request = read();
    if request.contains("switch_session") {
        expect(&request, &[&format!(r#""sessionPath":{session_file}"#)]);
        send(format!(
            r#"{{"type":"response","command":"switch_session","id":{},"success":true,"data":{{"cancelled":false}}}}"#,
            field(&request, "id")
        ));
        state(&read());
    } else {
        state(&request);
    }
    let request = read();
    expect(&request, &[r#""type":"prompt""#]);
    let respond = |command: &str, line: &str| {
        send(format!(
            r#"{{"type":"response","command":"{command}","id":{},"success":true}}"#,
            field(line, "id")
        ))
    };
    respond("prompt", &request);
    let message = |request: &str| {
        send(format!(
            r#"{{"type":"message_end","message":{{"role":"user","content":{}}}}}"#,
            field(request, "message")
        ))
    };
    let assistant_end = r#"{"type":"message_end","message":{"role":"assistant","stopReason":"stop"}}"#;
    let stop = |natural: bool| {
        let clear = read();
        expect(&clear, &[r#""type":"clear_queue""#]);
        if natural {
            send(assistant_end);
        }
        respond("clear_queue", &clear);
        let abort = read();
        expect(&abort, &[r#""type":"abort""#]);
        send(format!(r#"{{"type":"agent_settled","aborted":{}}}"#, !natural));
        respond("abort", &abort);
        if natural {
            state(&read());
        }
    };
    if mode == "pi-end-on-stop" {
        message(&request);
        stop(true);
        return;
    }
    if request.contains("local protocol check") {
        message(&request);
        if cancel_trial(&request) {
            let steer = read();
            respond("steer", &steer);
            message(&steer);
            stop(end_on_cancel());
            return;
        }
    } else if mode == "pi-steer" {
        send(r#"{"type":"agent_end"}"#);
        let await_file = |file: &str| {
            let started = std::time::Instant::now();
            while !Path::new(file).exists() && started.elapsed() < Duration::from_secs(6) {
                thread::sleep(Duration::from_millis(10));
            }
            assert!(Path::new(file).exists());
        };
        await_file("prompt-active");
        message(&request);
        let steer = read();
        expect(&steer, &[r#""type":"steer""#]);
        respond("steer", &steer);
        message(&request);
        await_file("steer-active");
        message(&steer);
    } else {
        send(r#"{"type":"extension_ui_request","method":"confirm","id":"permission"}"#);
        expect(
            &read(),
            &["permission", "extension_ui_response", r#""cancelled":true"#],
        );
        let request = read();
        expect(&request, &["clear_queue"]);
        respond("clear_queue", &request);
        let request = read();
        expect(&request, &[r#""type":"abort""#]);
        fs::write("trace", "verified").unwrap();
        respond("abort", &request);
        return;
    }
    send(assistant_end);
    send(r#"{"type":"agent_settled","aborted":false}"#);
    state(&read());
}

fn locator(args: &[String], flag: &str) {
    let message = argument(args, flag).unwrap_or_else(|| args.last().unwrap());
    let start = message
        .find("owlspace --profile ")
        .expect("bare short locator");
    let parts = message[start..].lines().next().unwrap().split_whitespace().collect::<Vec<_>>();
    assert!(parts.contains(&"--claim-generation") && !message.contains("owls_agent_"));
    if env::var_os("OWLSPACE_HOME").is_some() {
        let cli = fs::read_to_string(".fixture-cli")
            .ok()
            .unwrap_or_else(|| "owlspace".into());
        let result = Command::new(cli).args(&parts[1..]).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        fs::write(".fixture-fetched", result.stdout).unwrap();
    }
    if flag == "--" {
        // Fill the terminal pipe, allowing the test to verify that it is drained.
        for _ in 0..64 {
            send("fixture terminal output ".repeat(32));
        }
        if env::var_os("OWLSPACE_HOME").is_some() {
            let started = std::time::Instant::now();
            while !Path::new(".fixture-release").exists()
                && started.elapsed() < Duration::from_secs(10)
            {
                thread::sleep(Duration::from_millis(10));
            }
            return;
        }
    }
    hold();
}

fn wait_for(file: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !Path::new(file).exists() {
        assert!(std::time::Instant::now() < deadline, "waiting for {file}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn hold() {
    if Path::new(".fixture-hold").exists() {
        let started = std::time::Instant::now();
        while !Path::new(".fixture-release").exists() && started.elapsed() < Duration::from_secs(10)
        {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

fn acp_installation(program: &str, args: &[String]) -> bool {
    let (launch, home, env): (&[&str], &[&str], &[(&str, &str)]) = match program {
        "qwen" => (&["--acp"], &["QWEN_HOME"], &[("QWEN_USAGE_STATISTICS_ENABLED", "0")]),
        "kimi" => (&["acp"], &["KIMI_CODE_HOME"], &[("KIMI_DISABLE_TELEMETRY", "1")]),
        "codebuddy" => (&["--acp"], &["CODEBUDDY_CONFIG_DIR", "WORKBUDDY_CONFIG_DIR"], &[("DISABLE_TELEMETRY", "1"), ("DISABLE_ERROR_REPORTING", "1"), ("DISABLE_AUTOUPDATER", "1")]),
        "qwenpaw" => (&["acp"], &["QWENPAW_WORKING_DIR", "QWENPAW_SECRET_DIR"], &[("QWENPAW_TELEMETRY_DISABLED", "1")]),
        "traecli" => (&["acp", "serve"], &[], &[]),
        "qodercn" | "qodercli" => (&["--acp"], &["QODER_HOME"], &[]),
        "mcode" | "kiro-cli" => (&["acp"], &[], &[]),
        "dsh" => (&["--profile", "acp"], &[], &[]),
        "grok" => (&["agent", "stdio"], &[], &[]),
        "copilot" => (&["--acp", "--stdio"], &[], &[]),
        _ => return false,
    };
    if args == ["--version"] {
        let cwd = env::current_dir().unwrap().canonicalize().unwrap();
        for name in home {
            assert_eq!(Path::new(&env::var_os(name).unwrap()), cwd, "{name}");
        }
    } else {
        assert_eq!(args, launch);
    }
    for (name, value) in env {
        assert_eq!(&env::var(name).unwrap(), value, "{name}");
    }
    true
}

fn main() {
    std::panic::set_hook(Box::new(|failure| {
        let _ = fs::write(".fixture-error", failure.to_string());
    }));
    let args = env::args().collect::<Vec<_>>();
    let program = Path::new(&args[0]).file_stem().unwrap().to_str().unwrap();
    let scoped_acp = !args.get(1).is_some_and(|arg| arg == "writer-child")
        && acp_installation(program, &args[1..]);
    if args.get(1).is_some_and(|arg| arg == "--version") {
        let version = fs::read_to_string(Path::new(&args[0]).with_extension("version"))
            .unwrap_or_else(|_| "9.8.7".into());
        let count = Path::new(&args[0]).with_extension("probe-count");
        if count.is_file() {
            fs::OpenOptions::new().append(true).open(count).unwrap().write_all(b"probe\n").unwrap();
        }
        match version.as_str() {
            "isolated-home" => {
                let home = env::var_os("HOME").unwrap();
                assert_eq!(Path::new(&home), env::current_dir().unwrap().canonicalize().unwrap());
                for name in ["USERPROFILE", "XDG_CACHE_HOME", "CODEX_HOME", "TMPDIR"] {
                    assert_eq!(env::var_os(name).as_ref(), Some(&home));
                }
                assert_eq!(env::var("DO_NOT_TRACK").unwrap(), "1");
                assert!(env::var_os("OWLSPACE_HOME").is_none());
                fs::write(Path::new(&home).join("version-cache"), "initialized").unwrap();
                fs::write(Path::new(&args[0]).with_extension("probe-home"), home.to_str().unwrap()).unwrap();
                send(format!("{program} 9.8.7"));
            }
            "stderr-only" => eprintln!("{program} 9.8.7"),
            "max-stdout" => {
                let prefix = format!("{program} 9.8.7 ");
                send(format!("{prefix}{}", "x".repeat(16 * 1024 - prefix.len() - 1)));
            }
            "oversized" | "timeout" => {
                let home = env::var("HOME").unwrap();
                fs::write(Path::new(&args[0]).with_extension("probe-home"), home).unwrap();
                if version == "oversized" {
                    send(format!("{program} 9.8.7 {}", "x".repeat(16 * 1024)));
                }
                // Keep the working directory in use until the probe kills and reaps us.
                thread::sleep(Duration::from_secs(10));
            }
            _ => send(format!("{program} {version}")),
        }
        return;
    }
    let mode = match program {
        _ if args.get(1).is_some_and(|arg| arg == "writer-child") => "writer-child",
        "claude" if !args.iter().any(|arg| arg == "-p") => "claude-pty",
        "claude" | "codex" | "pi" => program,
        "openclaw" if args.get(1).is_some_and(|arg| arg == "agent") => "openclaw-one-shot",
        "openclaw" if args.get(1).is_some_and(|arg| arg == "config") => "config",
        "opencode" if Path::new(&args[0]).with_extension("immediate-end").is_file() => {
            "acp-immediate-end"
        }
        "a13n-harness-ui" => {
            assert_eq!(&args[1..], &["--no-update-check", "acp", "--unattended"]);
            "acp-a13n"
        }
        "agy" | "opencode" | "gemini" | "cursor-agent" => "acp",
        _ if scoped_acp => "acp-scoped",
        _ => args.get(1).map_or("", String::as_str),
    };
    match mode {
        "claude" | "claude-error" | "claude-lost" | "claude-pty" | "claude-permission"
        | "claude-writer" | "claude-skills" => claude(mode, &args),
        "codex" | "codex-steer" | "codex-permission" => codex(mode),
        _ if mode == "acp" || mode.starts_with("acp-") => acp(mode),
        "pi" | "pi-steer" | "pi-end-on-stop" => pi(mode),
        "config" => send(format!(r#"{{"defaults":{{"workspace":{}}}}}"#, cwd())),
        "openclaw-one-shot" if args.get(1).is_some_and(|arg| arg == "config") => {
            send(format!(r#"{{"defaults":{{"workspace":{}}}}}"#, cwd()))
        }
        "openclaw-one-shot" => {
            let id = argument(&args, "--session-id").unwrap();
            assert_eq!(id.len(), 36);
            if Path::new(".fixture-writer").exists() {
                let mut writer = spawn_writer();
                locator(&args, "--message");
                writer.wait().unwrap();
                return;
            }
            locator(&args, "--message");
            send(format!(
                r#"{{"meta":{{"agentMeta":{{"sessionId":"{id}"}},"aborted":false,"stopReason":"stop"}},"payloads":[]}}"#
            ));
        }
        "writer-child" => writer_child(),
        "pty-child" => {
            for _ in 0..128 {
                send("private terminal output ".repeat(64));
            }
            let address = env::var("FIXTURE_PTY_SIGNAL").unwrap().parse().unwrap();
            let mut hold = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(3)).unwrap();
            hold.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
            use std::io::Read as _;
            let _ = hold.read(&mut [0]);
        }
        "hold" => {
            send("fixture PTY output");
            thread::sleep(Duration::from_secs(10));
        }
        _ => panic!("unknown fixture mode {mode:?}"),
    }
}
