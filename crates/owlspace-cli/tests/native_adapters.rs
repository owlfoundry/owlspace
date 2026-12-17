//! Native adapter capability trials run only against isolated deterministic fixtures.
use std::{
    env, fs,
    fs::{File, FileTimes},
    io::Write as _,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use serde_json::Value;

#[path = "fixtures/process.rs"]
mod test_process;

#[path = "fixtures/build.rs"]
mod fixture;

fn run(home: &Path, bin: &Path, args: &[&str]) -> Value {
    let output = fixture::output(
        env!("CARGO_BIN_EXE_owlspace"),
        Duration::from_secs(30),
        |command| {
            command
                .env("PATH", bin)
                .env("OWLSPACE_HOME", home)
                .args(["--json", "--non-interactive", "integrate"])
                .args(args);
        },
    );
    assert!(
        output.status.success(),
        "{:?}: {}\n{}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice::<Value>(&output.stdout).unwrap()["data"].clone()
}

fn install(bin: &Path, name: &str) -> PathBuf {
    let source = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/native.rs"
    ));
    let target = bin.join(format!("{name}{}", env::consts::EXE_SUFFIX));
    fs::copy(fixture::native(source), &target).unwrap();
    target
}

fn qualify(home: &Path, bin: &Path, harness: &str, channel: &str) -> Value {
    run(
        home,
        bin,
        &[
            "qualify",
            "--harness",
            harness,
            "--channel",
            channel,
            "--exercise-turn",
        ],
    )
}

fn discover(home: &Path, bin: &Path, harness: &str) -> Value {
    run(home, bin, &["discover"])["harnesses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|value| value["harness"] == harness)
        .unwrap()
        .clone()
}

#[test]
fn discovery_never_writes_and_qualification_is_bound_to_the_current_binary() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let state = root.join("missing-state");
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    let file = install(&bin, "codex");

    let found = discover(&state, &bin, "codex");
    assert_eq!(found["version"], "9.8.7");
    assert_eq!(
        found["qualifications"][0]["evidence"]["status"],
        "unverified"
    );
    assert!(
        !state.exists(),
        "discovery must not create the state root or lock"
    );

    let check = run(
        &state,
        &bin,
        &["qualify", "--harness", "codex", "--channel", "app-server"],
    );
    assert_eq!(check["status"], "unverified");
    assert_eq!(check["reasons"][0], "trial_required");
    let evidence = qualify(&state, &bin, "codex", "app-server");
    assert_eq!(evidence["status"], "qualified");
    for field in [
        "native_resume",
        "live_steer",
        "confirmed_stop",
        "qualified_for_unattended",
    ] {
        assert_eq!(evidence[field], true, "{evidence}");
    }
    let cache = state.join("qualifications.json");
    let stored = fs::read(&cache).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&stored).unwrap()["schema_version"],
        1
    );
    assert_eq!(
        discover(&state, &bin, "codex")["qualifications"][0]["evidence"],
        evidence
    );
    assert_eq!(fs::read(&cache).unwrap(), stored);

    fs::write(file.with_extension("version"), "9.8.8-beta.1").unwrap();
    let found = discover(&state, &bin, "codex");
    assert_eq!(found["version"], "9.8.8-beta.1");
    assert_eq!(
        found["qualifications"][0]["evidence"]["status"],
        "unverified"
    );
    assert_eq!(
        qualify(&state, &bin, "codex", "app-server")["qualified_for_unattended"],
        true
    );

    let modified = SystemTime::now() - Duration::from_secs(3600);
    File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    assert_eq!(
        discover(&state, &bin, "codex")["qualifications"][0]["evidence"]["status"],
        "unverified"
    );
    assert_eq!(
        qualify(&state, &bin, "codex", "app-server")["qualified_for_unattended"],
        true
    );

    let file = File::options().append(true).open(&file).unwrap();
    (&file).write_all(b"fixture padding").unwrap();
    file.set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    drop(file);
    assert_eq!(
        discover(&state, &bin, "codex")["qualifications"][0]["evidence"]["status"],
        "unverified"
    );

    let second = root.join("other-bin");
    fs::create_dir(&second).unwrap();
    let changed = install(&second, "claude");
    assert_eq!(
        qualify(&state, &second, "claude", "headless-stream")["qualified_for_unattended"],
        true
    );
    fs::rename(
        changed,
        bin.join(format!("claude{}", env::consts::EXE_SUFFIX)),
    )
    .unwrap();
    assert_eq!(
        discover(&state, &bin, "claude")["qualifications"][0]["evidence"]["status"],
        "unverified"
    );
}

#[test]
fn synthetic_trials_qualify_protocol_evidence() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let state = root.join("home");
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    for (binary, harness, channel) in [
        ("claude", "claude", "headless-stream"),
        ("a13n-harness-ui", "a13n-harness-ui", "acp"),
        ("opencode", "opencode", "acp"),
        ("gemini", "gemini", "acp"),
        ("cursor-agent", "cursor", "acp"),
        ("agy", "antigravity", "acp"),
    ] {
        install(&bin, binary);
        let evidence = qualify(&state, &bin, harness, channel);
        assert_eq!(evidence["native_resume"], true, "{evidence}");
        assert_eq!(evidence["live_steer"], harness == "a13n-harness-ui");
        assert_eq!(evidence["confirmed_stop"], true);
        assert_eq!(evidence["qualified_for_unattended"], true);
    }
    let pty = qualify(&state, &bin, "claude", "interactive-pty");
    assert_eq!(pty["status"], "qualified", "{pty}");
    assert_eq!(pty["native_resume"], false);
    assert_eq!(pty["live_steer"], false);
    assert_eq!(pty["confirmed_stop"], true);
    assert_eq!(pty["qualified_for_unattended"], true);
}

fn assert_extended_acp_installations(installations: &[(&str, &str)]) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let state = root.join("state");
    let mut qualified = Vec::new();
    for &(harness, binary) in installations {
        let path = install(&root, binary);
        let evidence = qualify(&state, &root, harness, "acp");
        assert_eq!(evidence["status"], "qualified", "{harness}: {evidence}");
        assert_eq!(evidence["native_resume"], true, "{harness}: {evidence}");
        assert_eq!(evidence["confirmed_stop"], true, "{harness}: {evidence}");
        assert_eq!(evidence["live_steer"], false);
        qualified.push((harness, path, evidence));
    }
    // Discovery scans all candidates. Read the catalog once after every qualification in this group.
    let inventory = run(&state, &root, &["discover"]);
    let catalog = inventory["harnesses"].as_array().unwrap();
    for (harness, path, evidence) in qualified {
        let found = catalog
            .iter()
            .find(|entry| entry["harness"] == harness)
            .unwrap();
        assert_eq!(found["entry_point"], serde_json::json!(path));
        assert_eq!(found["qualifications"][0]["evidence"], evidence);
    }
}

#[test]
fn extended_acp_installations_for_qwen_kimi_and_codebuddy() {
    assert_extended_acp_installations(&[
        ("qwen-code", "qwen"),
        ("kimi-code", "kimi"),
        ("codebuddy", "codebuddy"),
        ("qwenpaw", "qwenpaw"),
    ]);
}

#[test]
fn extended_acp_installations_for_trae_qoder_minimax_and_deepseek() {
    assert_extended_acp_installations(&[
        ("trae", "traecli"),
        ("qoder", "qodercn"),
        ("minimax-code", "mcode"),
        ("deepseek-harness", "dsh"),
    ]);
}

#[test]
fn extended_acp_installations_for_grok_copilot_and_kiro() {
    assert_extended_acp_installations(&[
        ("grok-build", "grok"),
        ("copilot", "copilot"),
        ("kiro", "kiro-cli"),
    ]);
}

#[test]
fn qoder_prefers_cn_and_requires_new_evidence_after_a_candidate_swap() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let state = root.join("state");
    let cn_bin = root.join("cn-bin");
    fs::create_dir(&cn_bin).unwrap();
    let search_path = PathBuf::from(env::join_paths([&root, &cn_bin]).unwrap());
    let global = install(&root, "qodercli");
    assert_eq!(
        qualify(&state, &search_path, "qoder", "acp")["status"],
        "qualified"
    );
    let candidate = |expected: &Path, status| {
        let found = discover(&state, &search_path, "qoder");
        assert_eq!(found["entry_point"], serde_json::json!(expected));
        assert_eq!(found["qualifications"][0]["evidence"]["status"], status);
    };
    candidate(&global, "qualified");
    let cn = install(&cn_bin, "qodercn");
    candidate(&cn, "unverified");
    assert_eq!(
        qualify(&state, &search_path, "qoder", "acp")["status"],
        "qualified"
    );
    candidate(&cn, "qualified");
    fs::remove_file(&cn).unwrap();
    candidate(&global, "unverified");
}

#[test]
fn discovery_probes_the_antigravity_alias_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let agy = install(&root, "agy");
    let count = agy.with_extension("probe-count");
    fs::write(&count, "").unwrap();
    let found = run(&root.join("state"), &root, &["discover"]);
    let harnesses = found["harnesses"].as_array().unwrap();
    assert!(!harnesses.iter().any(|item| item["harness"] == "agy"));
    let canonical = harnesses
        .iter()
        .find(|item| item["harness"] == "antigravity")
        .unwrap();
    assert_eq!(
        canonical["entry_point"],
        serde_json::json!(agy.canonicalize().unwrap())
    );
    assert_eq!(fs::read_to_string(count).unwrap(), "probe\n");
}

#[test]
fn version_probe_uses_a_writable_disposable_home_and_only_bounded_stdout() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let state = root.join("state");
    let codex = install(&root, "codex");
    let version = codex.with_extension("version");
    fs::write(&version, "isolated-home").unwrap();
    assert_eq!(discover(&state, &root, "codex")["version"], "9.8.7");
    let temp_home = fs::read_to_string(codex.with_extension("probe-home")).unwrap();
    assert!(
        !Path::new(&temp_home).exists(),
        "version home was not removed"
    );
    fs::write(&version, "max-stdout").unwrap();
    assert_eq!(discover(&state, &root, "codex")["version"], "9.8.7");
    for invalid in ["stderr-only", "oversized"] {
        fs::remove_file(codex.with_extension("probe-home")).ok();
        fs::write(&version, invalid).unwrap();
        let found = discover(&state, &root, "codex");
        assert_eq!(found["installed"], true);
        assert!(found["version"].is_null(), "{invalid}: {found}");
        assert_eq!(
            found["qualifications"][0]["evidence"]["reasons"][0],
            "version_unverified"
        );
        if invalid != "stderr-only" {
            let temp_home = fs::read_to_string(codex.with_extension("probe-home")).unwrap();
            assert!(
                !Path::new(&temp_home).exists(),
                "{invalid} probe home survived"
            );
        }
    }
}

#[test]
fn cache_without_a_launch_digest_remains_readable_but_unverified() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let state = root.join("state");
    install(&root, "codex");
    assert_eq!(
        qualify(&state, &root, "codex", "app-server")["status"],
        "qualified"
    );

    let cache = state.join("qualifications.json");
    let mut legacy: Value = serde_json::from_slice(&fs::read(&cache).unwrap()).unwrap();
    legacy["records"][0]["installation"]
        .as_object_mut()
        .unwrap()
        .remove("launch_digest")
        .unwrap();
    fs::write(&cache, serde_json::to_vec(&legacy).unwrap()).unwrap();
    let found = discover(&state, &root, "codex");
    assert_eq!(
        found["qualifications"][0]["evidence"]["status"],
        "unverified"
    );
}

#[test]
fn openclaw_channels_do_not_reuse_cached_positive_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let state = root.join("state");
    install(&root, "openclaw");
    for channel in ["gateway-ws", "one-shot"] {
        let evidence = qualify(&state, &root, "openclaw", channel);
        assert_eq!(evidence["status"], "failed", "{channel}: {evidence}");
        assert_eq!(evidence["confirmed_stop"], false);
        assert_eq!(evidence["qualified_for_unattended"], false);
        assert_eq!(
            evidence["reasons"][0],
            "openclaw_remote_writer_quiescence_unproven"
        );
    }
    // Preserve the exact current launch and binary keys but replace both outcomes.
    let path = state.join("qualifications.json");
    let mut cache: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for record in cache["records"].as_array_mut().unwrap() {
        record["evidence"]["confirmed_stop"] = Value::Bool(true);
        record["evidence"]["qualified_for_unattended"] = Value::Bool(true);
        record["evidence"]["reasons"] = serde_json::json!([]);
    }
    fs::write(path, serde_json::to_vec(&cache).unwrap()).unwrap();
    let found = discover(&state, &root, "openclaw");
    let qualifications = found["qualifications"].as_array().unwrap();
    assert_eq!(qualifications.len(), 2, "both OpenClaw channel records");
    for item in qualifications {
        assert_eq!(item["evidence"]["status"], "unverified", "{item}");
        assert_eq!(
            item["evidence"]["qualified_for_unattended"], false,
            "{item}"
        );
    }
    for channel in ["gateway-ws", "one-shot"] {
        let check = run(
            &state,
            &root,
            &["qualify", "--harness", "openclaw", "--channel", channel],
        );
        assert_eq!(check["qualified_for_unattended"], false, "{check}");
        assert_eq!(
            check["reasons"][0],
            "openclaw_remote_writer_quiescence_unproven"
        );
    }
}

#[test]
fn acp_natural_end_turn_cannot_prove_stop() {
    for mode in ["immediate-end", "end-on-cancel"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let binary = install(&root, "opencode");
        fs::write(binary.with_extension(mode), "").unwrap();
        let evidence = qualify(&root.join("state"), &root, "opencode", "acp");
        assert_eq!(evidence["status"], "failed", "{mode}: {evidence}");
        assert_eq!(evidence["native_resume"], true, "{mode}: {evidence}");
        assert_eq!(evidence["confirmed_stop"], false, "{mode}: {evidence}");
        assert!(
            evidence["reasons"]
                .as_array()
                .unwrap()
                .contains(&Value::from("confirmed_stop_unproven"))
        );
    }
}

#[test]
fn native_stop_trials_reject_normal_settlement_during_cancellation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let state = root.join("state");
    for (harness, channel) in [
        ("claude", "headless-stream"),
        ("codex", "app-server"),
        ("pi", "rpc"),
    ] {
        let binary = install(&root, harness);
        let interrupted = qualify(&state, &root, harness, channel);
        assert_eq!(
            interrupted["confirmed_stop"], true,
            "{harness}: {interrupted}"
        );
        fs::write(binary.with_extension("end-on-cancel"), "").unwrap();
        let natural = qualify(&state, &root, harness, channel);
        assert_eq!(natural["status"], "failed", "{harness}: {natural}");
        assert_eq!(natural["native_resume"], true, "{harness}: {natural}");
        assert_eq!(natural["confirmed_stop"], false, "{harness}: {natural}");
    }
}

#[cfg(unix)]
#[path = "fixtures/profiles.rs"]
mod profiles;

#[cfg(unix)]
#[test]
fn connect_machine_selects_a_local_profile_before_using_the_network() {
    use owlspace_cli::state::StateHome;
    use std::{io::ErrorKind, net::TcpListener};
    use uuid::Uuid;

    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("state");
    let home = StateHome::open(root.clone()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let origin = format!("{proxy}/");
    let [local, cloud, missing, local_org, cloud_org, second_org] =
        std::array::from_fn(|_| Uuid::new_v4());
    profiles::seed(&home, "default", &origin, local_org, local);
    profiles::seed(&home, "cloud", "https://owlspace.app/", cloud_org, cloud);
    home.update_config(|config| config.active_profile = Some("cloud".to_owned()))
        .unwrap();
    let config = fs::read(root.join("config.toml")).unwrap();
    let check = |machine: Uuid, explicit: Option<&str>, reason: &str| {
        let output = fixture::output(
            env!("CARGO_BIN_EXE_owlspace"),
            Duration::from_secs(5),
            |command| {
                command
                    .env("OWLSPACE_HOME", &root)
                    .env("HTTPS_PROXY", &proxy)
                    .env("https_proxy", &proxy)
                    .env_remove("NO_PROXY")
                    .env_remove("no_proxy")
                    .args([
                        "--json",
                        "--non-interactive",
                        "integrate",
                        "connect",
                        "--harness",
                        "codex",
                        "--dry-run",
                        "--machine",
                        &machine.to_string(),
                    ]);
                if let Some(alias) = explicit {
                    command.args(["--profile", alias]);
                }
            },
        );
        assert_eq!(output.status.code(), Some(2));
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["reason_codes"][0], reason, "{report}");
        report["scope"].clone()
    };
    let scope = check(local, None, "agent_required");
    assert_eq!(scope["profile"], "default");
    assert_eq!(scope["machine_id"], local.to_string());
    assert_eq!(scope["organization_id"], local_org.to_string());
    home.update_config(|config| config.active_profile = Some("default".to_owned()))
        .unwrap();
    assert_eq!(check(cloud, None, "agent_required")["profile"], "cloud");
    home.update_config(|config| config.active_profile = Some("cloud".to_owned()))
        .unwrap();
    check(missing, None, "machine_profile_missing");
    check(local, Some("cloud"), "machine_profile_mismatch");
    profiles::seed(&home, "another-org", &origin, second_org, local);
    check(local, None, "machine_profile_ambiguous");
    let scope = check(local, Some("another-org"), "agent_required");
    assert_eq!(scope["profile"], "another-org");
    assert_eq!(scope["organization_id"], second_org.to_string());
    assert_eq!(fs::read(root.join("config.toml")).unwrap(), config);
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}
