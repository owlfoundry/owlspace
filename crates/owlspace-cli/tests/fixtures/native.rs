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

fn sibling(name: &str) -> String {
    q(env::current_dir().unwrap().parent().unwrap().join(name)
        .canonicalize().unwrap().to_str().unwrap())
}

fn reply(request: &str, result: &str) {
    let id = field(request, "id");
    send(format!(
        r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#
    ));
}

fn trae_account(args: &[String]) {
    assert_eq!(&args[1..], &["app-server", "--listen", "stdio://", "--session-source", "acp"]);
    let init = read();
    expect(&init, &[r#""method":"initialize""#]);
    reply(&init, r#"{"userAgent":"traecli-fixture"}"#);
    expect(&read(), &[r#""method":"initialized""#]);
    let config = read();
    expect(&config, &[r#""method":"config/read""#, &format!(r#""cwd":{}"#, cwd())]);
    reply(&config, r#"{"config":{"model_provider":null}}"#);
    let account = r#"{"requiresAuth":true,"account":{"type":"trae","accountKind":"personal","userId":"private-trae","displayName":"private-trae"}}"#;
    let who = read();
    expect(&who, &[r#""method":"account/read""#, r#""refreshToken":false"#]);
    reply(&who, account);
    let limits = read();
    expect(&limits, &[r#""method":"account/rateLimits/read""#]);
    reply(&limits, r#"{"personalPlan":{"type":"active","remainingPercent":82,"endsAt":1900000000},"rateLimits":{"credits":{"hasCredits":true,"unlimited":false,"balance":"100"}}}"#);
    let who = read();
    expect(&who, &[r#""method":"account/read""#, r#""refreshToken":false"#]);
    reply(&who, account);
}

fn grok_account(args: &[String]) {
    assert_eq!(&args[1..3], &["agent", "stdio"]);
    let socket = argument(args, "--leader-socket").unwrap();
    assert_eq!(Path::new(socket).parent().unwrap().canonicalize().unwrap(), env::current_dir().unwrap().canonicalize().unwrap());
    let initialize = read();
    expect(&initialize, &["\"method\":\"initialize\"", "\"protocolVersion\":1"]);
    reply(&initialize, r#"{"protocolVersion":1,"_meta":{"modelState":{"currentModelId":"grok-fixture","availableModels":[{"modelId":"grok-fixture","_meta":{"agentType":"grok-build-plan"}}]}}}"#);
    let auth = read();
    expect(&auth, &["\"method\":\"_x.ai/auth/info\""]);
    reply(&auth, r#"{"methodId":"grok.com","email":"fake@example.test"}"#);
    let bill = read();
    expect(&bill, &["\"method\":\"_x.ai/billing\""]);
    reply(&bill, r#"{"config":{"creditUsagePercent":40.5}}"#);
}

fn kiro_account(args: &[String]) {
    assert_eq!(&args[1..], &["acp", "--agent-engine", "v3", "--auth-method", "cli", "--workspace-trust", "untrusted"]);
    let request = read();
    expect(&request, &[r#""method":"initialize""#, r#""protocolVersion":1"#]);
    reply(&request, r#"{"protocolVersion":1,"agentInfo":{"name":"Kiro CLI Agent","version":"3.13.0"}}"#);
    let request = read();
    expect(&request, &[r#""method":"_kiro/account/getUsage""#]);
    reply(&request, r#"{"success":true,"data":{"planName":"fixture-plan","isEnterprise":false,"billingCycleReset":"2027-01-02","usageBreakdowns":[{"resourceType":"CREDIT","used":28.75,"limit":100,"hasLimit":true,"overageCharges":926,"currency":"USD"}],"addOnCredits":[{"used":2,"total":8,"isActive":true}]}}"#);
}

fn kimi_web(args: &[String]) {
    use std::{io::Read, net::TcpListener};

    assert_eq!(&args[1..], &["web", "--host", "127.0.0.1", "--port", "0", "--json", "--no-open"]);
    let home = std::path::PathBuf::from(env::var_os("KIMI_CODE_HOME").expect("fixture home"));
    let exe = env::current_exe().unwrap();
    let sandbox = exe.parent().unwrap().parent().unwrap();
    assert!(home.starts_with(sandbox), "fixture must use its scratch directory: {home:?}");
    let auth = home.join("fixture-kimi-auth");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    send(format!(r#"{{"origin":"http://{}","token":"native_fixture_token_only","kimi_agent_protocol_version":"0.5.0"}}"#, listener.local_addr().unwrap()));
    let flow = |status: &str, page: &str| format!(r#"{{"flow_id":"fixture-kimi-flow","provider":"managed:kimi-code","status":"{status}","verification_uri":"{page}","verification_uri_complete":"{page}?user_code=KIMI-0365","user_code":"KIMI-0365","expires_in":1800,"interval":2,"expires_at":"2027-01-01T06:00:00Z"}}"#);
    let page = "https://www.kimi.ai/code/authorize_device";
    let mut started = false;
    for stream in listener.incoming() {
        let mut stream = stream.unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        let mut input = io::BufReader::new(&mut stream);
        let mut request = String::new();
        input.read_line(&mut request).unwrap();
        let mut length = 0;
        let mut authorised = false;
        loop {
            let mut header = String::new();
            if input.read_line(&mut header).unwrap() == 0 || header == "\r\n" { break; }
            let (name, value) = header.split_once(':').unwrap();
            if name.eq_ignore_ascii_case("content-length") { length = value.trim().parse().unwrap(); }
            if name.eq_ignore_ascii_case("authorization") { authorised = value.trim() == "Bearer native_fixture_token_only"; }
        }
        assert!(authorised);
        let mut body = vec![0; length];
        input.read_exact(&mut body).unwrap();
        let route = request.trim_end().strip_suffix(" HTTP/1.1").unwrap();
        let data = match route {
            "GET /api/v1/config" if auth.is_file() => r#"{"default_model":"kimi-code/fixture","providers":{"managed:kimi-code":{"type":"kimi","base_url":"https://api.kimi.ai/coding/v1","has_api_key":true}},"models":{"kimi-code/fixture":{"provider":"managed:kimi-code","model":"fixture","has_api_key":false}}}"#.into(),
            "GET /api/v1/config" => r#"{"providers":{},"models":{}}"#.into(),
            "GET /api/v1/auth" if auth.is_file() => r#"{"models_ready":true,"managed_provider":{"name":"managed:kimi-code","status":"authenticated","email":"private-kimi@example.test"}}"#.into(),
            "GET /api/v1/auth" => r#"{"models_ready":false,"managed_provider":{"name":"managed:kimi-code","status":"unauthenticated"}}"#.into(),
            "GET /api/v1/oauth/userinfo?provider=managed%3Akimi-code" if auth.is_file() => r#"{"kind":"ok","userInfo":{"userId":"private-kimi-fixture-id","nickname":"fixture-private","status":"active","region":"global","userLevel":1,"userLevelName":"fixture","domain":0,"domainName":"personal","email":"private-kimi@example.test"}}"#.into(),
            "GET /api/v1/oauth/userinfo?provider=managed%3Akimi-code" => r#"{"kind":"error","status":401,"message":"No token for \"kimi-code\". Run /login to authenticate."}"#.into(),
            "GET /api/v1/oauth/usage?provider=managed%3Akimi-code" => {
                assert!(auth.is_file());
                if sandbox.join("fixture-kimi-quota-unavailable").is_file() {
                    continue; // Drop only this HTTP response; native identity still works.
                }
                r#"{"kind":"ok","quota":{"usages":{"limit5h":{"usedRatio":0.375,"resetAt":"2027-01-01T06:00:00Z"}}}}"#.into()
            }
            "POST /api/v1/oauth/login" => {
                assert!(!started && !auth.is_file());
                assert_eq!(body, br#"{"provider":"managed:kimi-code"}"#);
                started = true;
                let page = if sandbox.join("fixture-kimi-invalid-device-page").exists() {
                    "https://evil.example.test/code/authorize_device"
                } else { page };
                flow("pending", page)
            }
            "GET /api/v1/oauth/login?provider=managed%3Akimi-code" => {
                assert!(started);
                if !sandbox.join("fixture-kimi-approve").is_file() { flow("pending", page) } else {
                    fs::write(home.join("config.toml"), r#"default_model = "kimi-code/fixture"
[providers."managed:kimi-code"]
type = "kimi"
base_url = "https://api.kimi.ai/coding/v1"
api_key = ""
[providers."managed:kimi-code".oauth]
storage = "file"
key = "kimi-code"
oauth_host = "https://auth.kimi.ai"
[models."kimi-code/fixture"]
provider = "managed:kimi-code"
model = "fixture"
"#).unwrap();
                    fs::write(&auth, "fixture account only").unwrap();
                    flow("authenticated", page)
                }
            }
            _ => panic!("unexpected native Kimi route: {route}"),
        };
        let response = format!(r#"{{"code":0,"data":{data},"request_id":"fixture"}}"#);
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()).unwrap();
    }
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
    if mode == "claude-account" {
        let init = read();
        expect(&init, &[r#""subtype":"initialize""#]);
        send(format!(r#"{{"type":"control_response","response":{{"subtype":"success","request_id":{},"response":{{"account":{{"apiProvider":"firstParty","email":"fixture-account@example.test"}}}}}}}}"#, field(&init, "request_id")));
    }
    let line = read();
    expect(
        &line,
        &[r#""type":"user""#, &format!(r#""session_id":"{id}""#)],
    );
    if mode == "claude-account" {
        let usage = read();
        expect(&usage, &[r#""subtype":"get_usage""#, r#""skip_behaviors":true"#]);
        send(format!(r#"{{"type":"control_response","response":{{"subtype":"success","request_id":{},"response":{{"subscription_type":"max","rate_limits_available":true,"rate_limits":{{"five_hour":{{"utilization":56}}}}}}}}}}"#, field(&usage, "request_id")));
    }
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
        if Path::new(".fixture-hold").exists() {
            // The daemon waits for real assistant activity before releasing this turn.
            send(format!(
                r#"{{"type":"assistant","session_id":"{id}","parent_tool_use_id":null}}"#
            ));
        }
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
    if mode.starts_with("acp-options") {
        acp_options(&init, mode);
        return;
    }
    let configured_request = fs::read_to_string(".fixture-request").ok();
    let request = configured_request.as_deref().unwrap_or("session/request_permission");
    if mode == "acp-interactive-setup" {
        acp_interaction(request);
        assert!(read().is_empty(), "setup continued after decline");
        return;
    }
    let a13n = mode.starts_with("acp-a13n");
    let multi = mode.starts_with("acp-roots") || mode.starts_with("acp-a13n-roots");
    let capability = multi && !mode.ends_with("-unadvertised");
    let kimi = mode == "acp-roots-kimi";
    let resume = a13n || matches!(mode, "acp-scoped" | "acp-kimi-account" | "acp-roots-resume" | "acp-roots-kimi");
    let http = (resume && !a13n) || matches!(mode,
        "acp-http" | "acp-http-rejected" | "acp-a13n-roots-http" | "acp-a13n-roots-unadvertised"
    );
    let mut session_caps = Vec::new();
    if resume { session_caps.push(r#""resume":{}"#); }
    if capability { session_caps.push(r#""additionalDirectories":{}"#); }
    let info = if kimi { r#", "agentInfo":{"name":"Kimi Code CLI"}"# } else { "" };
    let caps = session_caps.join(",");
    if multi {
        fs::write("acp-capabilities-sent", "ok").unwrap();
    }
    reply(
        &init,
        &format!(
            r#"{{"protocolVersion":1,"agentCapabilities":{{"loadSession":true,"sessionCapabilities":{{{caps}}},"mcpCapabilities":{{"http":{http}}}}}{info}}}"#,
        ),
    );
    let establish = read();
    if multi && (establish.is_empty() || !capability) {
        assert!(establish.is_empty(), "opened a session without multi-root support");
        return;
    }
    if multi {
        expect(&establish, &[&format!(r#""additionalDirectories":[{}]"#, sibling("backend"))]);
        if kimi { expect(&establish, &["session/new"]); }
    }
    expect(&establish, &[&format!(r#""cwd":{}"#, cwd())]);
    let resumed = !establish.contains("session/new");
    if resumed {
        expect(&establish, &[if resume { "session/resume" } else { "session/load" }]);
    }
    if matches!(mode, "acp-http" | "acp-a13n-roots-http") {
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
    if mode == "acp-setup-error" {
        acp_fixture_error(&establish);
        assert!(read().is_empty(), "a rejected session must not prompt");
        return;
    }
    let id = session("acp", resumed.then(|| field(&establish, "sessionId")));
    if resumed {
        if !resume {
            acp_update(&id, "replayed");
        }
        reply(&establish, "{}");
    } else if mode == "acp-opencode-account" {
        reply(&establish, &format!(r#"{{"sessionId":"{id}","configOptions":[{{"id":"model","category":"model","type":"select","currentValue":"opencode-go/fixture"}}]}}"#));
    } else if mode == "acp-kimi-account" {
        fs::write("account-kimi-session", &establish).unwrap();
        reply(&establish, &format!(r#"{{"sessionId":"{id}","configOptions":[{{"id":"model","category":"model","type":"select","currentValue":"kimi-code/fixture","options":[{{"value":"kimi-code/fixture","name":"Fixture model"}}]}}]}}"#));
    } else if mode.starts_with("acp-qwen-") {
        let auth_type = if mode == "acp-qwen-byok" { "openai" } else { "qwen-subscription" };
        reply(&establish, &format!(r#"{{"sessionId":"{id}","configOptions":[{{"id":"model","category":"model","type":"select","currentValue":"fixture({auth_type})"}}]}}"#));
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
    if mode == "acp-prompt-error" {
        acp_fixture_error(&prompt);
    } else if matches!(mode, "acp-malformed-prompt-before-start" | "acp-malformed-prompt-after-start") {
        if mode == "acp-malformed-prompt-after-start" {
            acp_update(&id, "working");
        }
        reply(&prompt, "{}");
    } else if mode == "acp-writer" {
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
    } else if mode.starts_with("acp-qwen-") {
        let quota = r#"{"code":-32603,"message":"fixture quota","data":{"subscriptionQuota":{"type":"subscription_quota","memberType":"plus","resetAt":1900000000,"requestId":"private-qwen-request"}}}"#;
        send(format!(r#"{{"jsonrpc":"2.0","id":97,"error":{quota}}}"#));
        let id = field(&prompt, "id");
        if mode == "acp-qwen-stale" {
            reply(&prompt, r#"{"stopReason":"refusal"}"#);
        } else {
            send(format!(r#"{{"jsonrpc":"2.0","id":{id},"error":{quota}}}"#));
        }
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

fn acp_fixture_error(request: &str) {
    let error = fs::read_to_string(".fixture-rpc-error").unwrap();
    send(format!(r#"{{"jsonrpc":"2.0","id":{},"error":{error}}}"#, field(request, "id")));
}

fn acp_options(init: &str, mode: &str) {
    reply(init, r#"{"protocolVersion":1,"agentCapabilities":{"sessionCapabilities":{"options":{}}}}"#);
    let catalog = |model, effort, reasoning, fast| {
        let select = |id, category, current, first, second| format!(r#"{{"type":"select","id":"{id}","name":"{id}","category":"{category}","currentValue":"{current}","options":[{{"value":"{first}","name":"{first}"}},{{"value":"{second}","name":"{second}"}}]}}"#);
        format!(r#"{{"sessionId":"options-session","configOptions":[{},{},{},{}]}}"#,
            select("depth", "thought_level", effort, "medium", if model == "next" { "high" } else { "low" }),
            select("reasoning_mode", "inference", reasoning, "standard", "pro"),
            select("fast", "inference", fast, "off", "on"),
            select("provider_model", "model", model, "base", "next"))
    };
    let establish = read();
    if mode == "acp-options-preview" {
        expect(&establish, &["session/options"]);
        fs::write("preview-options", "enumerated").unwrap();
        reply(&establish, &catalog("next", "medium", "standard", "off"));
        if read().contains("session/new") {
            fs::write("preview-created-session", "unexpected").unwrap();
        }
        return;
    }
    expect(&establish, &["session/new"]);
    reply(&establish, &catalog("base", "medium", "standard", "off"));
    let model = read();
    expect(&model, &["session/set_config_option", r#""configId":"provider_model""#, r#""value":"next""#]);
    reply(&model, &catalog("next", "medium", "standard", "off"));
    let effort = read();
    expect(&effort, &["session/set_config_option", r#""configId":"depth""#, r#""value":"high""#]);
    reply(&effort, &catalog("next", "high", "standard", "off"));
    let reasoning = read();
    expect(&reasoning, &["session/set_config_option", r#""configId":"reasoning_mode""#, r#""value":"pro""#]);
    reply(&reasoning, &catalog("next", "high", "pro", "off"));
    let fast = read();
    expect(&fast, &["session/set_config_option", r#""configId":"fast""#, r#""value":"on""#]);
    fs::write("options-applied-in-order", "ok").unwrap();
    reply(&fast, &catalog("next", if mode == "acp-options-reset" { "medium" } else { "high" }, "pro", "on"));
    let prompt = read();
    if prompt.contains("session/prompt") {
        fs::write("options-prompted", "ok").unwrap();
        acp_update("options-session", "fixture response");
        reply(&prompt, r#"{"stopReason":"end_turn"}"#);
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
        "acp-a13n-steer-unknown" => reply(&steer, r#"{"delivery":"unknown"}"#),
        "acp-a13n-steer-not-delivered" => reply(&steer, r#"{"delivery":"not_delivered"}"#),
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
    let multi = mode.starts_with("codex-roots");
    if multi { expect(&init, &[r#""experimentalApi":true"#]); }
    reply(&init, r#"{"userAgent":"fixture"}"#);
    expect(&read(), &[r#""method":"initialized""#]);
    let mut establish = read();
    if establish.contains("account/login/start") {
        expect(&establish, &[r#""type":"chatgptDeviceCode""#]);
        let home = env::var_os("CODEX_HOME").unwrap();
        assert_eq!(Path::new(&home), env::current_dir().unwrap());
        reply(&establish, r#"{"type":"chatgptDeviceCode","loginId":"fdea6f0e-e7cb-4d8e-8eca-fad2c97a35d4","verificationUrl":"https://auth.openai.com/codex/device","userCode":"FKE1-ME43"}"#);
        let fixture = Path::new(&env::var_os("HOME").unwrap()).join("approve-codex");
        wait_for(fixture.to_str().unwrap());
        fs::write(Path::new(&home).join("fixture-auth"), fs::read(&fixture).unwrap()).unwrap();
        send(r#"{"method":"account/login/completed","params":{"loginId":"fdea6f0e-e7cb-4d8e-8eca-fad2c97a35d4","success":true}}"#);
        return;
    }
    let mut default_auth = false;
    let home = env::var_os("HOME").map(std::path::PathBuf::from);
    let native_marker = |name: &str| home.as_ref().is_some_and(|dir| dir.join(name).is_file());
    if establish.contains("config/read") {
        if native_marker("fixture-codex-custom-route") {
            reply(&establish, r#"{"config":{"model_provider":"fixture-custom"}}"#);
            assert!(read().is_empty());
            return;
        }
        reply(&establish, r#"{"config":{"model_provider":"openai"},"origins":{},"layers":null}"#);
        establish = read();
        default_auth = true;
    }
    while establish.contains("account/read") || establish.contains("account/rateLimits/read") {
        assert!(env::var_os("OPENAI_API_KEY").is_none());
        let alternate = fs::read_to_string("fixture-auth").is_ok_and(|value| value == "alternate");
        if establish.contains("account/read") {
            expect(&establish, &[r#""refreshToken":false"#]);
            if default_auth && native_marker("fixture-codex-signed-out") {
                reply(&establish, r#"{"account":null,"requiresOpenaiAuth":true}"#);
                assert!(read().is_empty());
                return;
            }
            let email = if default_auth { "fixture-default@example.test" } else if alternate { "fixture-alternate@example.test" } else { "fixture-account@example.test" };
            reply(&establish, &format!(r#"{{"account":{{"type":"chatgpt","email":"{email}"}}}}"#));
        } else if default_auth {
            if native_marker("fixture-codex-no-quota") {
                send(format!(r#"{{"id":{},"error":{{"code":-32000,"message":"fixture quota unavailable"}}}}"#, field(&establish, "id")));
            } else {
                reply(&establish, r#"{"rateLimits":{"limitId":"codex","primary":{"usedPercent":61,"windowDurationMins":300}}}"#);
            }
        } else if alternate {
            reply(&establish, r#"{"rateLimits":{"limitId":"codex","primary":{"usedPercent":82,"windowDurationMins":300},"secondary":{"usedPercent":52,"windowDurationMins":10080}}}"#);
        } else {
            reply(&establish, r#"{"rateLimits":{"limitId":"codex","primary":{"usedPercent":23.5,"windowDurationMins":300}}}"#);
        }
        establish = read();
        if establish.is_empty() {
            return;
        }
        if establish.contains("thread/") {
            let home = env::var_os("CODEX_HOME").unwrap();
            assert_eq!(Path::new(&home), env::current_dir().unwrap());
            assert!(Path::new(&home).join("fixture-auth").is_file());
            // app-server is launched from the account home, but thread/start
            // supplies the work directory used by the new conversation.
            let project = Path::new(&env::var_os("HOME").unwrap()).join("fixture-project");
            env::set_current_dir(&project).unwrap();
            fs::write("account-thread-request", &establish).unwrap();
        }
    }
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
    let echo = if multi {
        let parent = cwd();
        let backend = sibling("backend");
        expect(&establish, &[&format!(r#""runtimeWorkspaceRoots":[{parent},{backend}]"#)]);
        match mode {
            "codex-roots-missing" => String::new(),
            "codex-roots-extra" => format!(r#", "cwd":{parent}, "runtimeWorkspaceRoots":[{backend},{parent},{}]"#, sibling("unrelated")),
            _ => format!(r#", "cwd":{parent}, "runtimeWorkspaceRoots":[{backend},{parent}]"#),
        }
    } else if let Some((_, roots)) = establish.split_once(r#""runtimeWorkspaceRoots":["#) {
        // Integration fixtures use canonical temp paths with plain directory names.
        let (roots, _) = roots.split_once(']').unwrap();
        fs::write(".fixture-codex-roots", format!("[{roots}]")).unwrap();
        format!(r#", "cwd":{}, "runtimeWorkspaceRoots":[{roots}]"#, cwd())
    } else { String::new() };
    if multi {
        fs::write(format!("{mode}-roots-checked"), "ok").unwrap();
    }
    reply(
        &establish,
        &format!(
            r#"{{"thread":{{"id":"{id}","cwd":{},"status":{{"type":"idle"}}}}{echo}}}"#,
            cwd()
        ),
    );
    let start = read();
    if matches!(mode, "codex-roots-missing" | "codex-roots-extra") {
        assert!(start.is_empty(), "sent input with unverified roots");
        return;
    }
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
            wait_for(".fixture-release");
            fs::write(".fixture-released", "").unwrap();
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
        wait_for(".fixture-release");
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
    if program == "kimi" && args.get(1).is_some_and(|arg| arg == "web") {
        kimi_web(&args);
        return;
    }
    if program == "claude" && args[1..] == ["auth", "status"] {
        let home = std::path::PathBuf::from(env::var_os("HOME").unwrap());
        if let Some(override_home) = env::var_os("CLAUDE_CONFIG_DIR") {
            assert!(Path::new(&override_home).starts_with(home.parent().unwrap()));
            send(format!(r#"{{"loggedIn":true,"authMethod":"claude.ai","configDirectory":{}}}"#, q(override_home.to_str().unwrap())));
        } else if home.join("fixture-claude-signed-in").is_file() {
            assert_eq!(env::var("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC").unwrap(), "1");
            send(format!(r#"{{"loggedIn":true,"authMethod":"claude.ai","configDirectory":{},"email":"private-claude@example.test"}}"#, q(home.to_str().unwrap())));
        } else {
            send(r#"{"loggedIn":false,"authMethod":"none"}"#);
            std::process::exit(1);
        }
        return;
    }
    if program == "codex" && args[1..] == ["login", "status"] {
        let home = Path::new(&args[0]).parent().unwrap().parent().unwrap();
        if home.join("fixture-codex-signed-out").is_file() {
            eprintln!("Not logged in");
            std::process::exit(1);
        }
        eprintln!("Logged in using ChatGPT");
        return;
    }
    let scoped_acp = !args.get(1).is_some_and(|arg| arg == "writer-child")
        && acp_installation(program, &args[1..]);
    if args[1..] == ["--version", "--fixture-timeout"] {
        let home = env::var_os("HOME").unwrap();
        assert_eq!(Path::new(&home), env::current_dir().unwrap().canonicalize().unwrap());
        fs::write(Path::new(&home).join("version-cache"), "initialized").unwrap();
        send("ready");
        loop {
            thread::park();
        }
    }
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
            "oversized" => {
                let home = env::var("HOME").unwrap();
                fs::write(Path::new(&args[0]).with_extension("probe-home"), home).unwrap();
                send(format!("{program} 9.8.7 {}", "x".repeat(16 * 1024)));
                // Keep the working directory in use until the probe kills and reaps us.
                thread::sleep(Duration::from_secs(10));
            }
            _ => send(format!("{program} {version}")),
        }
        return;
    }
    if argument(&args, "--agent-engine") == Some("v3") {
        kiro_account(&args);
        return;
    }
    if argument(&args, "--session-source") == Some("acp") {
        trae_account(&args);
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
            if Path::new(&args[0]).with_extension("options-preview").is_file() {
                "acp-options-preview"
            } else {
                "acp-a13n"
            }
        }
        "agy" if args.get(1).is_some_and(|arg| arg == "usage") => "agy-usage",
        "agy" | "opencode" | "gemini" | "cursor-agent" => "acp",
        "kimi" if env::var_os("KIMI_CODE_HOME").is_some_and(|home| Path::new(&home).join("fixture-kimi-auth").is_file()) => "acp-kimi-account",
        _ if scoped_acp => "acp-scoped",
        _ if args.get(1..4).is_some_and(|args| args == ["app-server", "--listen", "stdio://"]) => {
            let home = env::var_os("CODEX_HOME").unwrap();
            assert_eq!(Path::new(&home).canonicalize().unwrap(), env::current_dir().unwrap().canonicalize().unwrap());
            "codex"
        }
        _ => args.get(1).map_or("", String::as_str),
    };
    match mode {
        "claude" | "claude-error" | "claude-lost" | "claude-pty" | "claude-permission"
        | "claude-writer" | "claude-skills" | "claude-account" => claude(mode, &args),
        "codex" | "codex-steer" | "codex-permission" => codex(mode),
        _ if mode.starts_with("codex-roots") => codex(mode),
        "agy-usage" => {
            assert_eq!(&args[1..], &["usage", "--json"]);
            send(r#"{"command":{"data":{"groups":[{"buckets":[{"id":"gemini-weekly","remaining_fraction":0.25}]}]}}}"#);
        }
        _ if mode == "acp" || mode.starts_with("acp-") => acp(mode),
        "pi" | "pi-steer" | "pi-end-on-stop" => pi(mode),
        "agent" => grok_account(&args),
        "api" => {
            assert_eq!(args.len(), 5);
            assert_eq!(args[2], "get");
            assert_eq!(args[4], "--standalone");
            let (route, query) = args[3].split_once('?').unwrap();
            assert!(query.starts_with("location%5Bdirectory%5D="));
            assert!(query.ends_with("Project+with+spaces"));
            assert_eq!(env::current_dir().unwrap().file_name().unwrap(), "Project with spaces");
            let response = match route {
                "/api/provider/opencode-go" => r#"{"id":"opencode-go","integrationID":"opencode","activation":"enabled"}"#,
                "/api/experimental/usage/limits" => r#"{"workspace":{"id":"fake-opencode-workspace","usageURL":"https://opencode.ai/fake-opencode-workspace/activity/overview"},"go":{"weekly":{"percent":61,"resetsAt":1797811200000}}}"#,
                _ => panic!("unexpected native usage route"),
            };
            send(format!(r#"{{"location":{{"directory":{}}},"data":{response}}}"#, cwd()));
        }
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
