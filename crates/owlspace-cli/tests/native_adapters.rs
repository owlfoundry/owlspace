//! Native adapter capability trials run only against isolated deterministic fixtures.
use std::{
    env, fs,
    fs::{File, FileTimes},
    io::Write as _,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

use serde_json::Value;

#[path = "fixtures/build.rs"]
mod fixture;

fn run(home: &Path, bin: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_owlspace"))
        .env("PATH", bin)
        .env("OWLSPACE_HOME", home)
        .args(["--json", "--non-interactive", "integrate"])
        .args(args)
        .output()
        .unwrap();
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
fn synthetic_trials_qualify_protocol_evidence_and_exclude_openclaw_gateway() {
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
        assert_eq!(evidence["live_steer"], false);
        assert_eq!(evidence["confirmed_stop"], true);
        assert_eq!(evidence["qualified_for_unattended"], true);
    }
    let pty = qualify(&state, &bin, "claude", "interactive-pty");
    assert_eq!(pty["status"], "qualified", "{pty}");
    assert_eq!(pty["native_resume"], false);
    assert_eq!(pty["live_steer"], false);
    assert_eq!(pty["confirmed_stop"], true);
    assert_eq!(pty["qualified_for_unattended"], true);
    install(&bin, "openclaw");
    for channel in ["gateway-ws", "one-shot"] {
        let evidence = qualify(&state, &bin, "openclaw", channel);
        assert_eq!(evidence["status"], "failed", "{channel}: {evidence}");
        assert_eq!(evidence["confirmed_stop"], false);
        assert_eq!(evidence["qualified_for_unattended"], false);
        assert_eq!(
            evidence["reasons"][0],
            "openclaw_remote_writer_quiescence_unproven"
        );
    }
    let discovered = discover(&state, &bin, "openclaw");
    for item in discovered["qualifications"].as_array().unwrap() {
        assert_eq!(item["evidence"]["status"], "failed", "{item}");
        assert_eq!(
            item["evidence"]["reasons"][0],
            "openclaw_remote_writer_quiescence_unproven"
        );
    }
}
