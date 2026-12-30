//! Real Core/Gateway/daemon boundaries; only the installed harness executable is replaced.
use super::*;

#[path = "../../../../../owlspace-cli/tests/fixtures/build.rs"]
mod fixture;

use crate::process as test_process;

#[derive(Clone, Copy)]
pub(super) struct Channel {
    harness: &'static str,
    id: &'static str,
    binary: &'static str,
}

const CLAUDE: Channel = Channel {
    harness: "claude",
    binary: "claude",
    id: "headless-stream",
};
pub(super) const CODEX: Channel = Channel {
    harness: "codex",
    binary: "codex",
    id: "app-server",
};
const ACP: Channel = Channel {
    harness: "a13n-harness-ui",
    binary: "a13n-harness-ui",
    id: "acp",
};
const PTY: Channel = Channel {
    harness: "claude",
    binary: "claude",
    id: "interactive-pty",
};

const ANTIGRAVITY: Channel = Channel {
    harness: "antigravity",
    binary: "agy",
    id: "acp",
};

const KIMI: Channel = Channel {
    harness: "kimi-code",
    binary: "kimi",
    id: "acp",
};

const QWEN: Channel = Channel {
    harness: "qwen-code",
    binary: "qwen",
    id: "acp",
};

fn install(bin: &Path, binary: &str) {
    let source = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../owlspace-cli/tests/fixtures/native.rs"
    ));
    fs::copy(fixture::native(source), bin.join(binary)).unwrap();
}

impl Channel {
    pub(super) async fn connect(self, cli: &Cli, agent: Uuid, secret: &str) {
        let bin = cli.home.parent().unwrap().join("fixture-bin");
        fs::create_dir_all(&bin).unwrap();
        for program in [self.binary, "openclaw"] {
            if !bin.join(program).exists() {
                install(&bin, program);
            }
        }
        let agent = agent.to_string();
        let args = [
            "integrate",
            "connect",
            "--harness",
            self.harness,
            "--channel",
            self.id,
            "--agent",
            &agent,
            "--yes",
            "--agent-secret-stdin",
            "--exercise-turn",
        ];
        let result = cli.scoped(&args, Some(secret), 0).await;
        assert_eq!(
            result["data"]["qualification"]["confirmed_stop"], true,
            "{result}"
        );
        assert_eq!(
            result["data"]["qualification"]["native_resume"],
            self.id != PTY.id
        );
        assert_eq!(
            result["data"]["qualification"]["live_steer"],
            matches!(self.harness, "codex" | "a13n-harness-ui")
        );
    }

    async fn check_projection(self, h: &Harness) -> Vec<Value> {
        let snapshot = h.machine.get_bindings().await.unwrap();
        let machine_path = format!(
            "{BROWSER}/organizations/{}/machines/{}",
            h.f.scope.organization_id, snapshot.machine_id
        );
        let agent_path = format!("/machines/{}/agents/{}", snapshot.machine_id, h.agent);
        let harnesses = eventually(async || {
            let machine = expect(
                call(
                    &h.f.app,
                    Method::GET,
                    &machine_path,
                    Value::Null,
                    Some(&h.owner),
                )
                .await,
                StatusCode::OK,
            )
            .await;
            machine["observed_runtime_capabilities"]["harnesses"]
                .as_array()
                .cloned()
        })
        .await;
        assert!(
            harnesses.contains(
                &json!({"harness":self.harness,"available_channels":[self.id],"version":"9.8.7"})
            ),
            "{harnesses:?}"
        );
        assert!(
            harnesses
                .contains(&json!({"harness":"openclaw","available_channels":[],"version":"9.8.7"})),
            "{harnesses:?}"
        );
        let agent = h
            .browser(Method::GET, &agent_path, Value::Null, StatusCode::OK)
            .await;
        let state = &agent["observed_runtime_state"];
        assert_eq!(state["effective"]["harness"], self.harness);
        assert_eq!(state["effective"]["channel"], self.id);
        assert_eq!(state["config_source"], "local_override");
        harnesses
    }
}

async fn finish_dm(
    h: &Harness,
    project: &Path,
    dm: Uuid,
    epoch: i64,
    previous: &[Uuid],
) -> (Uuid, String) {
    h.post(dm, epoch, "Deterministic native turn").await;
    let delivery = h.channel_delivery(dm, epoch, previous).await;
    let (claim, _, _, generation) = h.running(delivery).await;
    let attempt = h.attempt(delivery, generation);
    assert_eq!(attempt["fence"]["claim_generation"], json!(claim));
    assert_eq!(attempt["plan"]["pin"]["cwd"], json!(project));
    assert!(attempt["invocation_ref"]["id"].is_string());
    fs::write(project.join(".fixture-release"), "").unwrap();
    h.succeeded(delivery).await;
    fs::remove_file(project.join(".fixture-release")).unwrap();
    let path = h.profile_dir().join("threads.json");
    let map: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let active = map["current"].as_array().unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0]["scope"]["scope"]["channel_id"], json!(dm));
    assert_eq!(active[0]["scope"]["scope"]["thread_epoch"], epoch);
    (
        delivery,
        active[0]["native_thread_id"].as_str().unwrap().to_owned(),
    )
}

async fn dm_lifecycle(channel: Channel, reset_context: bool) {
    let Some(h) = Harness::load_with(false, Some(channel)).await else {
        return;
    };
    let project = h.single_folder().await;
    fs::write(project.join(".fixture-hold"), "").unwrap();
    let (daemon, _) = h.start(0).await;
    channel.check_projection(&h).await;
    let dm = h.dm().await;
    let (first, id) = finish_dm(&h, &project, dm, 1, &[]).await;
    let (_, resumed) = finish_dm(&h, &project, dm, 1, &[first]).await;
    assert_eq!(resumed, id);
    // The daemon selects a thread by channel and epoch before invoking any adapter.
    // Claude covers that reset path; each adapter still starts and resumes a real turn.
    if reset_context {
        let reset = h
            .browser(
                Method::POST,
                &format!("/channels/{dm}/reset-thread"),
                json!({"expected_thread_epoch":1}),
                StatusCode::OK,
            )
            .await;
        assert_eq!(reset["message"]["thread_epoch"], 2);
        let (_, fresh) = finish_dm(&h, &project, dm, 2, &[]).await;
        assert_ne!(fresh, id);
    }
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_native_claude_resumes_and_resets_context() {
    Box::pin(dm_lifecycle(CLAUDE, true)).await;
}

#[tokio::test]
async fn pg17_cli_daemon_native_codex_resumes_context() {
    Box::pin(dm_lifecycle(CODEX, false)).await;
}

#[tokio::test]
async fn pg17_cli_daemon_native_codex_pins_all_folders_and_resumes_only_the_same_set() {
    use std::os::unix::fs::DirBuilderExt as _;

    let Some(h) = Harness::load_with(false, Some(CODEX)).await else {
        return;
    };
    let first = h.folder("first/repo").await;
    let second = h.folder("second/repo").await;
    let third = h.folder("third/repo").await;
    let builtin = h.builtin_workspace().await;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&builtin)
        .unwrap();
    let builtin = builtin.canonicalize().unwrap();
    fs::write(builtin.join(".fixture-hold"), "").unwrap();
    let (daemon, _) = h.start(0).await;
    CODEX.check_projection(&h).await;
    h.set_folders(&[&second, &first, &third]).await;
    let dm = h.dm().await;
    let (one, thread) = finish_dm(&h, &builtin, dm, 1, &[]).await;
    let roots = || -> Value {
        serde_json::from_slice(&fs::read(builtin.join(".fixture-codex-roots")).unwrap()).unwrap()
    };
    assert_eq!(roots(), json!([builtin, first, second, third]));
    assert_eq!(
        h.attempt(one, 1)["plan"]["pin"]["additional_dirs"],
        json!([first, second, third])
    );
    h.set_folders(&[&third, &second, &first]).await;
    let (two, resumed) = finish_dm(&h, &builtin, dm, 1, &[one]).await;
    assert_eq!(resumed, thread);
    h.set_folders(&[&second, &first]).await;
    let (_, fresh) = finish_dm(&h, &builtin, dm, 1, &[one, two]).await;
    assert_ne!(fresh, thread);
    assert_eq!(roots(), json!([builtin, first, second]));
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_native_acp_resumes_context() {
    Box::pin(dm_lifecycle(ACP, false)).await;
}

#[tokio::test]
async fn pg17_cli_daemon_native_reports_full_catalog_and_delivers_through_new_acp_channel() {
    let Some(h) = Harness::load_with(false, Some(QWEN)).await else {
        return;
    };
    let catalog = [
        ("claude", "claude", "headless-stream"),
        ("codex", "codex", "app-server"),
        ("a13n-harness-ui", "a13n-harness-ui", "acp"),
        ("antigravity", "agy", "acp"),
        ("opencode", "opencode", "acp"),
        ("gemini", "gemini", "acp"),
        ("cursor", "cursor-agent", "acp"),
        ("pi", "pi", "rpc"),
        ("kimi-code", "kimi", "acp"),
        ("codebuddy", "codebuddy", "acp"),
        ("qwenpaw", "qwenpaw", "acp"),
        ("trae", "traecli", "acp"),
        ("qoder", "qodercn", "acp"),
        ("minimax-code", "mcode", "acp"),
        ("deepseek-harness", "dsh", "acp"),
        ("grok-build", "grok", "acp"),
        ("copilot", "copilot", "acp"),
        ("kiro", "kiro-cli", "acp"),
    ];
    let bin = h.cli.fixture_path().unwrap();
    for (harness, binary, channel) in catalog {
        install(&bin, binary);
        let result = h
            .cli
            .run(
                &[
                    "integrate",
                    "qualify",
                    "--harness",
                    harness,
                    "--channel",
                    channel,
                    "--exercise-turn",
                ],
                None,
                0,
            )
            .await;
        assert_eq!(result["data"]["status"], "qualified", "{harness}: {result}");
    }
    let project = h.single_folder().await;
    fs::write(project.join(".fixture-hold"), "").unwrap();
    let (daemon, _) = h.start(0).await;
    let reported = QWEN.check_projection(&h).await;
    // All native installations are reported, including ineligible OpenClaw;
    // exec is a local configuration, not an installed binary.
    assert_eq!(reported.len(), catalog.len() + 2);
    for (harness, _, channel) in catalog {
        assert!(
            reported.contains(
                &json!({"harness":harness,"available_channels":[channel],"version":"9.8.7"})
            ),
            "{harness}: {reported:?}"
        );
    }
    let dm = h.dm().await;
    let (first, id) = finish_dm(&h, &project, dm, 1, &[]).await;
    let (_, resumed) = finish_dm(&h, &project, dm, 1, &[first]).await;
    assert_eq!(resumed, id);
    h.stop(daemon).await;
}

async fn runtime_directory(h: &Harness, machine: Uuid) -> Value {
    let org = h.f.scope.organization_id;
    let path = format!("{BROWSER}/organizations/{org}/machines/{machine}/runtime-accounts");
    expect(
        call(&h.f.app, Method::GET, &path, Value::Null, Some(&h.owner)).await,
        StatusCode::OK,
    )
    .await
}

fn device_operation_id() -> Uuid {
    let millis =
        u128::try_from(::time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000)
            .unwrap();
    Uuid::from_u128((millis << 80) | (7 << 76) | (Uuid::new_v4().as_u128() & ((1 << 76) - 1)))
}

fn native_slot(h: &Harness, slot: Uuid) -> PathBuf {
    h.cli
        .home
        .join("profiles")
        .join(ALIAS)
        .join("runtime-accounts")
        .join(slot.to_string())
}

fn local_publication(home: &Path) -> Option<String> {
    let metadata = fs::read(home.join("owlspace-account.json")).ok()?;
    serde_json::from_slice::<Value>(&metadata).ok()?["publication"]
        .as_str()
        .map(str::to_owned)
}

#[tokio::test]
async fn pg17_cli_daemon_discovers_native_sign_in_before_work_without_quota() {
    let Some(h) = Harness::load_with(false, Some(CODEX)).await else {
        return;
    };
    let machine = h.machine.get_bindings().await.unwrap().machine_id;
    let (claude, secret) = register_agent(&h.f, &h.owner, machine).await;
    CLAUDE.connect(&h.cli, claude, &secret).await;
    let (kimi, secret) = register_agent(&h.f, &h.owner, machine).await;
    KIMI.connect(&h.cli, kimi, &secret).await;
    let kimi_home = h.sandbox.join("fixture-default-kimi");
    fs::create_dir(&kimi_home).unwrap();
    fs::write(kimi_home.join("fixture-kimi-auth"), "").unwrap();
    for flag in ["fixture-claude-signed-in", "fixture-codex-no-quota"] {
        fs::write(h.sandbox.join(flag), "").unwrap();
    }
    let configure = |command: &mut tokio::process::Command| {
        command
            .env("CODEX_HOME", h.sandbox.join("fixture-default-codex"))
            .env("KIMI_CODE_HOME", &kimi_home)
            .env_remove("CLAUDE_CONFIG_DIR");
        for key in [
            "OPENAI_API_KEY",
            "CODEX_API_KEY",
            "ANTHROPIC_API_KEY",
            "KIMI_API_KEY",
        ] {
            command.env_remove(key);
        }
    };
    let (daemon, _) = h.start_with(0, configure).await;
    assert_eq!(runtime_directory(&h, machine).await["accounts"], json!([]));
    h.cli
        .run(
            &["daemon", "runtime-accounts", "--profile", ALIAS, "enable"],
            None,
            0,
        )
        .await;
    eventually(async || {
        h.run_jobs().await;
        let report = runtime_directory(&h, machine).await;
        let rows = report["accounts"].as_array()?;
        if rows.len() != 3 {
            return None;
        }
        for provider in ["codex", "claude", "kimi_code"] {
            let row = rows.iter().find(|row| row["provider"] == provider)?;
            if row["native_login"] != "signed_in" {
                return None;
            }
            assert_eq!(row["selectable"], false);
            assert_eq!(row["usage"]["status"], "unavailable");
        }
        assert!(!report.to_string().contains("example.test"));
        assert!(!report.to_string().contains("fixture-default"));
        Some(())
    })
    .await;
    for agent in [h.agent, claude, kimi] {
        let path = format!("/machines/{machine}/agents/{agent}/runtime-usage");
        let summary = h
            .browser(Method::GET, &path, Value::Null, StatusCode::OK)
            .await;
        assert!(summary["account"].is_null());
        assert!(summary["native_login"].is_null());
    }
    h.stop(daemon).await;
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn pg17_cli_daemon_qualified_accounts_reach_browser_and_pin_new_work() {
    let Some(h) = Harness::load_with(false, Some(CODEX)).await else {
        return;
    };
    let machine = h.machine.get_bindings().await.unwrap().machine_id;
    let (agy_agent, secret) = register_agent(&h.f, &h.owner, machine).await;
    ANTIGRAVITY.connect(&h.cli, agy_agent, &secret).await;
    h.cli
        .run(
            &["daemon", "runtime-accounts", "--profile", ALIAS, "enable"],
            None,
            0,
        )
        .await;
    let project = h.single_folder().await;
    fs::write(project.join(".fixture-hold"), "").unwrap();
    let configure = |command: &mut tokio::process::Command| {
        for key in [
            "OPENAI_API_KEY",
            "CODEX_API_KEY",
            "OPENAI_BASE_URL",
            "OPENAI_ORG_ID",
            "OPENAI_PROJECT_ID",
            "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
            "CODEX_CHATGPT_BASE_URL",
            "CODEX_OPENAI_BASE_URL",
            "CODEX_USE_KEYRING",
        ] {
            command.env_remove(key);
        }
        command.env("CODEX_HOME", h.sandbox.join("fixture-default-codex"));
    };
    let (daemon, epoch) = h.start_with(0, configure).await;
    let codex = format!("/machines/{machine}/agents/{}", h.agent);
    let agy = format!("/machines/{machine}/agents/{agy_agent}/runtime-usage");
    let codex_usage = format!("{codex}/runtime-usage");
    eventually_state("native Antigravity and Codex usage", async || {
        h.run_jobs().await;
        let rows = [(&agy, "antigravity", 75.0), (&codex_usage, "codex", 61.0)];
        for (route, provider, used) in rows {
            let body = h
                .browser(Method::GET, route, Value::Null, StatusCode::OK)
                .await;
            if body["account"]["provider"] != provider {
                return Err((provider, body["account"]["provider"].clone()));
            }
            assert_eq!(body["account"]["usage"]["windows"][0]["used_percent"], used);
        }
        Ok(())
    })
    .await;
    let get_directory = || runtime_directory(&h, machine);
    assert_eq!(
        get_directory().await["device_login_providers"],
        json!(["codex"])
    );
    let id = device_operation_id();
    let login = format!("/machines/{machine}/runtime-logins/{id}");
    h.browser(
        Method::POST,
        &login,
        json!({"provider":"codex"}),
        StatusCode::OK,
    )
    .await;
    eventually_state("Codex device challenge", async || {
        h.run_jobs().await;
        let result = h
            .browser(Method::PUT, &login, Value::Null, StatusCode::OK)
            .await;
        (result["challenge"]["user_code"] == "FKE1-ME43")
            .then_some(())
            .ok_or_else(|| (result["status"].clone(), !result["challenge"].is_null()))
    })
    .await;
    assert!(
        !get_directory().await["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["slot_id"] == json!(id))
    );
    h.traffic
        .lose_first_preparation
        .store(true, Ordering::Relaxed);
    h.traffic
        .lose_account_receipts
        .store(true, Ordering::Relaxed);
    fs::write(h.sandbox.join("approve-codex"), "").unwrap();
    time::timeout(WAIT, h.traffic.preparation_committed.notified())
        .await
        .unwrap();
    let committed = h
        .browser(Method::PUT, &login, Value::Null, StatusCode::OK)
        .await;
    assert_eq!(committed["status"], "publishing");
    assert!(committed["challenge"].is_null());
    assert!(
        !get_directory().await["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["slot_id"] == json!(id))
    );
    eventually_state("Codex account published in Core", async || {
        h.run_jobs().await;
        let result = h
            .browser(Method::PUT, &login, Value::Null, StatusCode::OK)
            .await;
        (result["status"] == "succeeded")
            .then_some(())
            .ok_or_else(|| result["status"].clone())
    })
    .await;
    assert_eq!(h.traffic.prepared_logins.load(Ordering::Relaxed), 2);
    time::timeout(WAIT, h.traffic.unconfirmed_report_committed.notified())
        .await
        .unwrap();
    let home = native_slot(&h, id);
    assert_eq!(local_publication(&home).as_deref(), Some("pending"));
    h.stop(daemon).await;
    h.traffic
        .lose_account_receipts
        .store(false, Ordering::Relaxed);
    let (daemon, _) = h.start_with(epoch, configure).await;
    eventually_state("local account publication confirmed", async || {
        let publication = local_publication(&home);
        (publication.as_deref() == Some("confirmed"))
            .then_some(())
            .ok_or(publication)
    })
    .await;
    let published = get_directory().await;
    let slot = published["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["slot_id"] == json!(id))
        .expect("success is paired with a verified directory entry");
    assert_eq!(slot["selectable"], true);
    assert_eq!(slot["usage"]["windows"][0]["used_percent"], 23.5);
    assert!(
        !published
            .to_string()
            .contains("fixture-account@example.test")
    );
    h.browser(
        Method::PUT,
        &format!("{codex}/runtime-account"),
        json!({"expected_revision":0,"choice":{"mode":"managed","provider":"codex","ordered_slot_ids":[id],"selected_slot_id":id}}),
        StatusCode::NO_CONTENT,
    )
    .await;
    eventually_state(
        "managed Codex usage and sign-in-only native row",
        async || {
            h.run_jobs().await;
            let observed = h
                .browser(Method::GET, &codex_usage, Value::Null, StatusCode::OK)
                .await;
            let directory = get_directory().await;
            let native = directory["accounts"].as_array().and_then(|accounts| {
                accounts
                    .iter()
                    .find(|row| row["provider"] == "codex" && row["selectable"] == false)
            });
            let percent = &observed["account"]["usage"]["windows"][0]["used_percent"];
            let native_state = native.map(|row| (&row["native_login"], &row["usage"]["status"]));
            (*percent == 23.5
                && native_state
                    .is_some_and(|(login, usage)| *login == "signed_in" && *usage == "unavailable"))
            .then_some(())
            .ok_or_else(|| {
                (
                    percent.clone(),
                    native_state.map(|(login, usage)| (login.clone(), usage.clone())),
                )
            })
        },
    )
    .await;
    let dm = h.dm().await;
    let (delivery, _) = finish_dm(&h, &project, dm, 1, &[]).await;
    assert_eq!(
        h.attempt(delivery, 1)["plan"]["account"]["slot_id"],
        json!(id)
    );
    assert!(
        fs::read_to_string(project.join("account-thread-request"))
            .unwrap()
            .contains("thread/start")
    );
    h.browser(
        Method::PUT,
        &format!("{codex}/runtime-account"),
        json!({"expected_revision":1,"choice":{"mode":"native_default"}}),
        StatusCode::NO_CONTENT,
    )
    .await;
    eventually_state(
        "native Codex usage after clearing the managed policy",
        async || {
            h.run_jobs().await;
            let observed = h
                .browser(Method::GET, &codex_usage, Value::Null, StatusCode::OK)
                .await;
            let percent = &observed["account"]["usage"]["windows"][0]["used_percent"];
            (*percent == 61.0)
                .then_some(())
                .ok_or_else(|| percent.clone())
        },
    )
    .await;
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_runtime_account_rename_failure_cannot_publish_even_after_restart() {
    let Some(h) = Harness::load_with(false, Some(CODEX)).await else {
        return;
    };
    let machine = h.machine.get_bindings().await.unwrap().machine_id;
    h.cli
        .run(
            &["daemon", "runtime-accounts", "--profile", ALIAS, "enable"],
            None,
            0,
        )
        .await;
    let configure = |command: &mut tokio::process::Command| {
        command.env("CODEX_HOME", h.sandbox.join("fixture-default-codex"));
    };
    let (daemon, epoch) = h.start_with(0, configure).await;
    let get_directory = || runtime_directory(&h, machine);
    eventually(async || {
        (get_directory().await["device_login_providers"] == json!(["codex"])).then_some(())
    })
    .await;
    let id = device_operation_id();
    let login = format!("/machines/{machine}/runtime-logins/{id}");
    h.browser(
        Method::POST,
        &login,
        json!({"provider":"codex"}),
        StatusCode::OK,
    )
    .await;
    eventually(async || {
        h.run_jobs().await;
        let value = h
            .browser(Method::PUT, &login, Value::Null, StatusCode::OK)
            .await;
        (!value["challenge"].is_null()).then_some(())
    })
    .await;
    h.traffic.pause_preparation.store(true, Ordering::Relaxed);
    fs::write(h.sandbox.join("approve-codex"), "").unwrap();
    time::timeout(WAIT, h.traffic.preparation_committed.notified())
        .await
        .unwrap();
    let path = native_slot(&h, id);
    // The destination appears after local preflight, before rename. A populated
    // directory makes replacement fail without changing the staging directory.
    fs::create_dir(&path).unwrap();
    fs::write(path.join("rename-blocker"), "fixture").unwrap();
    h.traffic.pause_preparation.store(false, Ordering::Relaxed);
    h.traffic.release_preparation.notify_one();
    eventually(async || {
        h.run_jobs().await;
        let value = h
            .browser(Method::PUT, &login, Value::Null, StatusCode::OK)
            .await;
        assert_ne!(value["status"], "succeeded");
        (value["status"] == "failed").then_some(())
    })
    .await;
    assert!(!path.join("owlspace-account.json").exists());
    h.stop(daemon).await;
    let sequence = async || {
        sqlx::query_scalar::<_, i64>(
            "SELECT report_sequence FROM machine_runtime_observations WHERE machine_id = $1",
        )
        .bind(machine)
        .fetch_one(&h.f.pool)
        .await
        .unwrap()
    };
    let previous = sequence().await;
    let (daemon, _) = h.start_with(epoch, configure).await;
    eventually(async || (sequence().await > previous).then_some(())).await;
    let value = h
        .browser(Method::PUT, &login, Value::Null, StatusCode::OK)
        .await;
    assert_eq!(value["status"], "failed");
    assert!(
        !get_directory().await["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["slot_id"] == json!(id))
    );
    h.browser(
        Method::PUT,
        &format!("/machines/{machine}/agents/{}/runtime-account", h.agent),
        json!({"expected_revision":0,"choice":{"mode":"managed","provider":"codex","ordered_slot_ids":[id],"selected_slot_id":id}}),
        StatusCode::CONFLICT,
    )
    .await;
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_retires_a_cancelled_renamed_slot_after_a_lost_receipt_and_restart() {
    let Some(h) = Harness::load_with(false, Some(CODEX)).await else {
        return;
    };
    let machine = h.machine.get_bindings().await.unwrap().machine_id;
    h.cli
        .run(
            &["daemon", "runtime-accounts", "--profile", ALIAS, "enable"],
            None,
            0,
        )
        .await;
    let configure = |command: &mut tokio::process::Command| {
        command.env("CODEX_HOME", h.sandbox.join("fixture-default-codex"));
    };
    let (daemon, epoch) = h.start_with(0, configure).await;
    let id = device_operation_id();
    let login = format!("/machines/{machine}/runtime-logins/{id}");
    let accounts = || runtime_directory(&h, machine);
    eventually(async || {
        (accounts().await["device_login_providers"] == json!(["codex"])).then_some(())
    })
    .await;
    h.browser(
        Method::POST,
        &login,
        json!({"provider": "codex"}),
        StatusCode::OK,
    )
    .await;
    eventually(async || {
        h.run_jobs().await;
        let row = h
            .browser(Method::PUT, &login, Value::Null, StatusCode::OK)
            .await;
        (!row["challenge"].is_null()).then_some(())
    })
    .await;
    h.traffic
        .pause_unconfirmed_report
        .store(true, Ordering::Relaxed);
    h.traffic
        .lose_account_receipts
        .store(true, Ordering::Relaxed);
    fs::write(h.sandbox.join("approve-codex"), "").unwrap();
    time::timeout(WAIT, h.traffic.unconfirmed_report_started.notified())
        .await
        .unwrap();
    let home = native_slot(&h, id);
    assert_eq!(local_publication(&home).as_deref(), Some("pending"));
    let native = fs::read(home.join("fixture-auth")).unwrap();
    let terminal = h
        .browser(Method::DELETE, &login, Value::Null, StatusCode::OK)
        .await;
    assert_eq!(terminal["status"], "cancelled");
    h.traffic
        .pause_unconfirmed_report
        .store(false, Ordering::Relaxed);
    h.traffic.release_unconfirmed_report.notify_one();
    time::timeout(WAIT, h.traffic.unconfirmed_report_committed.notified())
        .await
        .unwrap();
    assert_eq!(local_publication(&home).as_deref(), Some("pending"));
    h.stop(daemon).await;
    h.traffic
        .lose_account_receipts
        .store(false, Ordering::Relaxed);
    let (daemon, _) = h.start_with(epoch, configure).await;
    eventually(async || (local_publication(&home).as_deref() == Some("rejected")).then_some(()))
        .await;
    assert_eq!(fs::read(home.join("fixture-auth")).unwrap(), native);
    assert!(
        accounts().await["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["slot_id"] != json!(id))
    );
    h.browser(
        Method::PUT,
        &format!("/machines/{machine}/agents/{}/runtime-account", h.agent),
        json!({"expected_revision":0,"choice":{"mode":"managed","provider":"codex","ordered_slot_ids":[id],"selected_slot_id":id}}),
        StatusCode::CONFLICT,
    )
    .await;
    h.stop(daemon).await;
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn pg17_cli_daemon_kimi_device_account_authorizes_only_official_page_and_pins_new_work() {
    let Some(h) = Harness::load_with(false, Some(KIMI)).await else {
        return;
    };
    let machine = h.machine.get_bindings().await.unwrap().machine_id;
    let route = format!("/machines/{machine}/agents/{}", h.agent);
    let get_directory = || runtime_directory(&h, machine);
    let (daemon, _) = h
        .start_with(0, |command| {
            command.env("KIMI_CODE_HOME", h.sandbox.join("fixture-default-kimi"));
            for key in [
                "KIMI_CODE_BASE_URL",
                "KIMI_CODE_OAUTH_HOST",
                "KIMI_OAUTH_HOST",
                "KIMI_CODE_REGION_MARKER",
                "KIMI_MODEL_NAME",
                "KIMI_MODEL_API_KEY",
                "KIMI_MODEL_BASE_URL",
                "KIMI_BASE_URL",
                "KIMI_API_KEY",
                "MOONSHOT_API_KEY",
            ] {
                command.env_remove(key);
            }
        })
        .await;
    h.cli
        .run(
            &["daemon", "runtime-accounts", "--profile", ALIAS, "enable"],
            None,
            0,
        )
        .await;
    eventually_state(
        "Kimi device login advertised with an unsigned native row",
        async || {
            let report = get_directory().await;
            let providers = &report["device_login_providers"];
            let row = report["accounts"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|row| row["provider"] == "kimi_code");
            (*providers == json!(["kimi_code"])
                && row.is_some_and(|row| {
                    row["native_login"].is_null() && row["usage"]["status"] == "unavailable"
                }))
            .then_some(())
            .ok_or_else(|| {
                (
                    providers.clone(),
                    row.map(|row| (row["native_login"].clone(), row["usage"]["status"].clone())),
                )
            })
        },
    )
    .await;
    let invalid_page = h.sandbox.join("fixture-kimi-invalid-device-page");
    fs::write(&invalid_page, "").unwrap();
    let rejected = format!(
        "/machines/{machine}/runtime-logins/{}",
        device_operation_id()
    );
    h.browser(
        Method::POST,
        &rejected,
        json!({"provider":"kimi_code"}),
        StatusCode::OK,
    )
    .await;
    eventually_state("non-official Kimi device page rejected", async || {
        h.run_jobs().await;
        let value = h
            .browser(Method::PUT, &rejected, Value::Null, StatusCode::OK)
            .await;
        assert!(value["challenge"].is_null());
        (value["status"] == "failed")
            .then_some(())
            .ok_or_else(|| value["status"].clone())
    })
    .await;
    fs::remove_file(invalid_page).unwrap();
    let id = device_operation_id();
    let login = format!("/machines/{machine}/runtime-logins/{id}");
    h.browser(
        Method::POST,
        &login,
        json!({"provider":"kimi_code"}),
        StatusCode::OK,
    )
    .await;
    eventually_state("official Kimi device challenge", async || {
        h.run_jobs().await;
        let value = h
            .browser(Method::PUT, &login, Value::Null, StatusCode::OK)
            .await;
        assert_eq!(value["provider"], "kimi_code");
        if value["challenge"].is_null() {
            return Err(value["status"].clone());
        }
        assert_eq!(
            value["challenge"],
            json!({"page":"kimi_global","user_code":"KIMI-0365"})
        );
        Ok(())
    })
    .await;
    let quota_outage = h.sandbox.join("fixture-kimi-quota-unavailable");
    fs::write(&quota_outage, "").unwrap();
    fs::write(h.sandbox.join("fixture-kimi-approve"), "").unwrap();
    eventually_state("Kimi account published despite quota outage", async || {
        h.run_jobs().await;
        let value = h
            .browser(Method::PUT, &login, Value::Null, StatusCode::OK)
            .await;
        (value["status"] == "succeeded")
            .then_some(())
            .ok_or_else(|| value["status"].clone())
    })
    .await;
    let home = native_slot(&h, id);
    eventually_state("local account publication confirmed", async || {
        let publication = local_publication(&home);
        (publication.as_deref() == Some("confirmed"))
            .then_some(())
            .ok_or(publication)
    })
    .await;
    let directory = get_directory().await;
    let row = directory["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["slot_id"] == json!(id))
        .unwrap();
    assert_eq!(row["provider"], "kimi_code");
    assert_eq!(row["selectable"], true);
    assert_eq!(row["usage"]["status"], "unavailable");
    assert!(!directory.to_string().contains("private-kimi"));
    fs::remove_file(quota_outage).unwrap();
    h.browser(
        Method::PUT,
        &format!("{route}/runtime-config"),
        json!({"model":"kimi-code/fixture","max_concurrent_turns":256}),
        StatusCode::NO_CONTENT,
    )
    .await;
    let reload = h.cli.run(&["daemon", "reload"], None, 0).await;
    assert_eq!(reload["data"]["profiles"][0]["disposition"], "scheduled");
    eventually_state("Kimi slot quota restored after reload", async || {
        h.run_jobs().await;
        let directory = get_directory().await;
        let row = directory["accounts"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["slot_id"] == json!(id));
        let percent = row.map(|row| &row["usage"]["windows"][0]["used_percent"]);
        percent
            .is_some_and(|percent| *percent == 37.5)
            .then_some(())
            .ok_or_else(|| percent.cloned())
    })
    .await;
    h.browser(
        Method::PUT,
        &format!("{route}/runtime-account"),
        json!({"expected_revision":0,"choice":{"mode":"managed","provider":"kimi_code","ordered_slot_ids":[id],"selected_slot_id":id}}),
        StatusCode::NO_CONTENT,
    )
    .await;
    eventually_state(
        "Kimi managed slot, effective model and clamped concurrency",
        async || {
            h.run_jobs().await;
            let agent = h
                .browser(Method::GET, &route, Value::Null, StatusCode::OK)
                .await;
            let effective = &agent["observed_runtime_state"]["effective"];
            let usage = h
                .browser(
                    Method::GET,
                    &format!("{route}/runtime-usage"),
                    Value::Null,
                    StatusCode::OK,
                )
                .await;
            let desired_limit = &agent["desired_runtime_config"]["max_concurrent_turns"];
            let percent = &usage["account"]["usage"]["windows"][0]["used_percent"];
            (*desired_limit == 256
                && effective["model"] == "kimi-code/fixture"
                && effective["max_concurrent_turns"] == 8
                && usage["applied_slot_id"] == json!(id)
                && *percent == 37.5)
                .then_some(())
                .ok_or_else(|| {
                    (
                        desired_limit.clone(),
                        effective["model"].clone(),
                        effective["max_concurrent_turns"].clone(),
                        usage["applied_slot_id"].clone(),
                        percent.clone(),
                    )
                })
        },
    )
    .await;
    let project = h.single_folder().await;
    fs::write(project.join(".fixture-hold"), "").unwrap();
    let dm = h.dm().await;
    let (delivery, _) = finish_dm(&h, &project, dm, 1, &[]).await;
    assert_eq!(
        h.attempt(delivery, 1)["plan"]["account"]["slot_id"],
        json!(id)
    );
    assert!(
        fs::read_to_string(project.join("account-kimi-session"))
            .unwrap()
            .contains("session/new")
    );
    h.stop(daemon).await;
    let label = h
        .cli
        .run(
            &[
                "daemon",
                "runtime-accounts",
                "--profile",
                ALIAS,
                "label",
                "--slot",
                &id.to_string(),
                "--name",
                "Kimi fixture",
            ],
            None,
            0,
        )
        .await;
    assert_eq!(label["data"]["slot_id"], json!(id));
    assert_eq!(label["data"]["alias"], "Kimi fixture");
    let metadata: Value =
        serde_json::from_slice(&fs::read(home.join("owlspace-account.json")).unwrap()).unwrap();
    assert_eq!(metadata["alias"], "Kimi fixture");
}

async fn exact_attention_steer(channel: Channel) {
    let Some(h) = Harness::load_with(false, Some(channel)).await else {
        return;
    };
    let project = h.single_folder().await;
    fs::write(project.join(".fixture-hold"), "").unwrap();
    fs::write(project.join(".fixture-steer"), "").unwrap();
    let (daemon, _) = h.start(0).await;
    let card = h.card().await;
    let work = h.dispatch(card, "native-steer-work").await;
    let (claim, _, _, _) = h.running(work).await;
    let attention = h.attention(card).await;
    h.succeeded(attention).await;
    assert_eq!(h.running(work).await.0, claim);
    fs::write(project.join(".fixture-release"), "").unwrap();
    h.succeeded(work).await;
    h.stop(daemon).await;
}

#[tokio::test]
async fn pg17_cli_daemon_native_codex_steers_exact_attention_claim() {
    Box::pin(exact_attention_steer(CODEX)).await;
}

#[tokio::test]
async fn pg17_cli_daemon_native_a13n_steers_exact_attention_claim() {
    Box::pin(exact_attention_steer(ACP)).await;
}

#[tokio::test]
async fn pg17_cli_daemon_native_pty_adopts_real_fenced_fetch() {
    let Some(h) = Harness::load_with(false, Some(PTY)).await else {
        return;
    };
    let project = h.single_folder().await;
    fs::write(project.join(".fixture-hold"), "").unwrap();
    let (daemon, _) = h.start(0).await;
    let dm = h.dm().await;
    h.post(dm, 1, "Adopt only after the Agent fetches this exact claim")
        .await;
    let delivery = h.channel_delivery(dm, 1, &[]).await;
    h.running(delivery).await; // the PTY adapter reports Running only after IPC confirms adoption
    let fetched: Value = eventually(async || {
        let bytes = fs::read(project.join(".fixture-fetched")).ok()?;
        serde_json::from_slice(&bytes).ok()
    })
    .await;
    assert_eq!(fetched["disposition"], "completed");
    assert_eq!(fetched["data"]["thread_epoch"], 1);
    assert_eq!(h.attempt(delivery, 1)["plan"]["channel"], "interactive-pty");
    // A terminal exit cannot attest business success. The stop path is bounded and
    // must never turn a successful input fetch into a successful delivery result.
    fs::write(project.join(".fixture-release"), "").unwrap();
    eventually(async || {
        h.run_jobs().await;
        let state: String = sqlx::query_scalar("SELECT state FROM deliveries WHERE id=$1")
            .bind(delivery)
            .fetch_one(&h.f.pool)
            .await
            .unwrap();
        assert_ne!(state, "succeeded");
        (state == "failed").then_some(())
    })
    .await;
    assert!(
        project.join(".fixture-released").is_file(),
        "the PTY fixture must have observed release before the terminal exit"
    );
    h.stop(daemon).await;
}

#[cfg(debug_assertions)]
#[tokio::test]
async fn pg17_cli_daemon_periodic_inventory_withdraws_channel_without_fetching_bindings() {
    let Some(h) = Harness::load_with(false, Some(CLAUDE)).await else {
        return;
    };
    let (daemon, _) = h
        .start_with(0, |command| {
            command.env("OWLSPACE_TEST_INVENTORY_INTERVAL_MS", "500");
        })
        .await;
    CLAUDE.check_projection(&h).await;
    let snapshot = h.machine.get_bindings().await.unwrap();
    h.traffic.deny_bindings.store(true, Ordering::Relaxed);
    let binding_reads = h.traffic.binding_reads.load(Ordering::Relaxed);
    let bin = h.cli.fixture_path().unwrap();
    let machine_path = format!(
        "{BROWSER}/organizations/{}/machines/{}",
        h.f.scope.organization_id, snapshot.machine_id
    );
    // A version change invalidates trial evidence but leaves the structured channel available.
    fs::write(bin.join("claude.version"), "9.8.8").unwrap();
    eventually(async || {
        h.run_jobs().await;
        let machine = expect(
            call(
                &h.f.app,
                Method::GET,
                &machine_path,
                Value::Null,
                Some(&h.owner),
            )
            .await,
            StatusCode::OK,
        )
        .await;
        machine["observed_runtime_capabilities"]["harnesses"]
            .as_array()?
            .contains(
                &json!({"harness":"claude","available_channels":[CLAUDE.id],"version":"9.8.8"}),
            )
            .then_some(())
    })
    .await;
    fs::remove_file(bin.join(CLAUDE.binary)).unwrap();
    let path = format!("/machines/{}/agents/{}", snapshot.machine_id, h.agent);
    let state = eventually(async || {
        h.run_jobs().await;
        let agent = h
            .browser(Method::GET, &path, Value::Null, StatusCode::OK)
            .await;
        let state = &agent["observed_runtime_state"];
        state["effective"]["harness"]
            .is_null()
            .then(|| state.clone())
    })
    .await;
    assert_eq!(state["config_source"], "local_override");
    assert!(state["effective"]["channel"].is_null());
    eventually(async || {
        h.run_jobs().await;
        let machine = expect(
            call(
                &h.f.app,
                Method::GET,
                &machine_path,
                Value::Null,
                Some(&h.owner),
            )
            .await,
            StatusCode::OK,
        )
        .await;
        machine["observed_runtime_capabilities"]["harnesses"]
            .as_array()?
            .iter()
            .all(|runtime| runtime["harness"] != CLAUDE.harness)
            .then_some(())
    })
    .await;
    let status = h.cli.run(&["daemon", "status"], None, 0).await;
    assert_eq!(
        status["data"]["profiles"][0]["unavailable_agents"], 1,
        "{status}"
    );
    assert_eq!(
        status["data"]["profiles"][0]["binding_version"],
        snapshot.binding_version
    );
    assert_eq!(
        h.traffic.binding_reads.load(Ordering::Relaxed),
        binding_reads
    );
    h.stop(daemon).await;
}
