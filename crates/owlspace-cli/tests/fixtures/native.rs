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
    let mut writer = Command::new(env::current_exe().unwrap())
        .arg("writer-child")
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !Path::new(".writer-ready").exists() {
        assert!(writer.try_wait().unwrap().is_none());
        assert!(std::time::Instant::now() < deadline, "writer did not start");
        thread::sleep(Duration::from_millis(10));
    }
    writer
}

fn writer_child() {
    fs::write(".writer-ready", "ready").unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if Path::new(".writer-release").exists() {
            fs::write(".writer-continued", "writer survived stop").unwrap();
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn claude(mode: &str, args: &[String]) {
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
    let http = matches!(mode, "acp-http" | "acp-http-rejected");
    reply(
        &init,
        &format!(
            r#"{{"protocolVersion":1,"agentCapabilities":{{"loadSession":true,"mcpCapabilities":{{"http":{http}}}}}}}"#
        ),
    );
    let establish = read();
    expect(&establish, &[&format!(r#""cwd":{}"#, cwd())]);
    let load = establish.contains("session/load");
    expect(
        &establish,
        &[if load { "session/load" } else { "session/new" }],
    );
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
    }
    let id = session("acp", load.then(|| field(&establish, "sessionId")));
    if load {
        send(format!(
            r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"{id}","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"replayed"}}}}}}}}"#
        ));
    }
    reply(&establish, &format!(r#"{{"sessionId":"{id}"}}"#));
    let prompt = read();
    expect(
        &prompt,
        &["session/prompt", &format!(r#""sessionId":"{id}""#)],
    );
    if mode == "acp-writer" {
        let mut writer = spawn_writer();
        send(format!(
            r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"{id}","update":{{"sessionUpdate":"agent_message_chunk"}}}}}}"#
        ));
        expect(&read(), &["session/cancel", &id]);
        fs::write(".writer-terminal", "error while writer is live").unwrap();
        send(format!(
            r#"{{"jsonrpc":"2.0","id":{},"error":{{"code":-32800,"message":"cancelled"}}}}"#,
            field(&prompt, "id")
        ));
        writer.wait().unwrap();
    } else if mode == "acp-permission" {
        send(format!(
            r#"{{"jsonrpc":"2.0","id":"permission","method":"session/request_permission","params":{{"sessionId":"{id}"}}}}"#
        ));
        expect(
            &read(),
            &[r#""id":"permission""#, r#""outcome":"cancelled""#],
        );
        expect(&read(), &["session/cancel", &id]);
        fs::write("trace", "verified").unwrap();
        reply(&prompt, r#"{"stopReason":"cancelled"}"#);
    } else if mode == "acp-immediate-end" {
        reply(&prompt, r#"{"stopReason":"end_turn"}"#);
    } else {
        send(format!(
            r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"{id}","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"working"}}}}}}}}"#
        ));
        if cancel_trial(&prompt) {
            expect(&read(), &["session/cancel", &id]);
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
    let state = |request: &str| {
        expect(request, &["get_state"]);
        send(format!(
            r#"{{"type":"response","command":"get_state","id":{},"success":true,"data":{{"sessionId":"fixture-id","sessionFile":{},"isStreaming":false,"isCompacting":false,"pendingMessageCount":0}}}}"#,
            field(request, "id"),
            q(path.to_str().unwrap())
        ));
    };
    let request = read();
    if request.contains("switch_session") {
        expect(
            &request,
            &[&format!(
                "\"sessionPath\":{}",
                q(path.canonicalize().unwrap().to_str().unwrap())
            )],
        );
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
    let parts = message[start..].split_whitespace().collect::<Vec<_>>();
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

fn hold() {
    if Path::new(".fixture-hold").exists() {
        let started = std::time::Instant::now();
        while !Path::new(".fixture-release").exists() && started.elapsed() < Duration::from_secs(10)
        {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

fn main() {
    std::panic::set_hook(Box::new(|failure| {
        let _ = fs::write(".fixture-error", failure.to_string());
    }));
    let args = env::args().collect::<Vec<_>>();
    let program = Path::new(&args[0]).file_stem().unwrap().to_str().unwrap();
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
        "a13n-harness-ui" | "agy" | "opencode" | "gemini" | "cursor-agent" => "acp",
        _ => args.get(1).map_or("", String::as_str),
    };
    match mode {
        "claude" | "claude-error" | "claude-lost" | "claude-pty" | "claude-permission"
        | "claude-writer" => claude(mode, &args),
        "codex" | "codex-steer" | "codex-permission" => codex(mode),
        "acp" | "acp-permission" | "acp-http" | "acp-http-rejected" | "acp-writer"
        | "acp-immediate-end" => acp(mode),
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
            fs::write(".pty-child-ready", "ready").unwrap();
            hold();
        }
        "hold" => {
            send("fixture PTY output");
            thread::sleep(Duration::from_secs(10));
        }
        _ => panic!("unknown fixture mode {mode:?}"),
    }
}
