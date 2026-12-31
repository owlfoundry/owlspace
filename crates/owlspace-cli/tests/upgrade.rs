//! Real executable and release-archive fixtures; no live release service is needed.

use std::{fs, path::Path, sync::OnceLock, time::Duration};

use owlspace_cli::{daemon::ipc, state::StateHome};
use semver::Version;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpListener,
    process::Command,
    time::{self, Instant},
};

#[path = "fixtures/process.rs"]
mod test_process;

#[path = "fixtures/build.rs"]
mod fixture;

#[cfg(unix)]
#[path = "fixtures/profiles.rs"]
mod profiles;

const COMMAND_DEADLINE: Duration = Duration::from_secs(20);
// Debug test images take longer to inflate and verify on CPU-limited runners.
const ARCHIVE_DEADLINE: Duration = Duration::from_secs(60);

const EXE: &str = if cfg!(windows) {
    "owlspace.exe"
} else {
    "owlspace"
};
const BUILT: &str = env!("CARGO_BIN_EXE_owlspace");

#[test]
fn compiled_binary_verifies_existing_state_read_only_without_credentials() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap().join("unused-state");
    let version = fixture::output(BUILT, COMMAND_DEADLINE, |command| {
        command.arg("--version");
    });
    assert_eq!(
        String::from_utf8_lossy(&version.stdout).trim(),
        concat!("owlspace ", env!("CARGO_PKG_VERSION"))
    );
    let run = |flag| {
        let output = fixture::output(BUILT, COMMAND_DEADLINE, |command| {
            command
                .args(["upgrade", flag, "--json"])
                .env("OWLSPACE_HOME", &root);
        });
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(output.status.success(), "{report}");
        assert_eq!(report["data"]["ipc_protocol_version"], ipc::VERSION);
        assert_eq!(report["data"]["state"], "verified");
    };
    run("--self-check");
    assert!(!root.exists());
    let home = StateHome::open(root.clone()).unwrap();
    home.update_config(|config| {
        config.upgrade.mode = Some(owlspace_cli::state::UpgradeMode::Notify);
    })
    .unwrap();
    let before = fs::read(root.join("config.toml")).unwrap();
    run("--self-check");
    run("--post-check");
    run("--post-check");
    assert_eq!(fs::read(root.join("config.toml")).unwrap(), before);
    assert!(fs::read_dir(home.run_dir()).unwrap().next().is_none());
}

#[test]
fn upgrade_verification_rejects_a_qualification_without_launch_digest() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap().join("state");
    let home = StateHome::open(root.clone()).unwrap();
    home.update_config(|config| {
        config.upgrade.mode = Some(owlspace_cli::state::UpgradeMode::Notify);
    })
    .unwrap();
    let path = root.join("qualifications.json");
    fs::copy(root.join("config.toml"), &path).unwrap();
    let mut cache = serde_json::json!({"schema_version": 1, "records": [{
        "installation": {
            "harness": "codex", "channel": "app-server", "binary_canonical_path": BUILT,
            "binary_fingerprint": {"size": 1, "mtime": std::time::UNIX_EPOCH, "version": "1.2.3"},
        },
        "evidence": {
            "native_resume": true, "live_steer": false, "confirmed_stop": true,
            "qualified_for_unattended": true, "reasons": [],
        },
        "qualified_at": std::time::UNIX_EPOCH,
    }]});
    let run = |flag| {
        fixture::output(BUILT, COMMAND_DEADLINE, |command| {
            command
                .args(["upgrade", flag, "--json"])
                .env("OWLSPACE_HOME", &root);
        })
    };
    let legacy = serde_json::to_vec(&cache).unwrap();
    fs::write(&path, &legacy).unwrap();
    for flag in ["--self-check", "--post-check"] {
        let output = run(flag);
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(!output.status.success(), "{report}");
        assert_eq!(
            report["reason_codes"],
            serde_json::json!(["local_state_failed"])
        );
    }
    assert_eq!(fs::read(&path).unwrap(), legacy);

    cache["records"][0]["installation"]["launch_digest"] = serde_json::json!("fixture");
    fs::write(&path, serde_json::to_vec(&cache).unwrap()).unwrap();
    for flag in ["--self-check", "--post-check"] {
        assert!(run(flag).status.success());
    }
}

#[test]
fn install_defaults_do_not_opt_in_or_replace_explicit_user_policy() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap().join("state");
    let invoke = |args: &[&str], success: bool| {
        let output = fixture::output(BUILT, COMMAND_DEADLINE, |command| {
            command
                .args(["upgrade", "--json"])
                .args(args)
                .env("OWLSPACE_HOME", &root);
        });
        assert_eq!(
            output.status.success(),
            success,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    assert_eq!(invoke(&["--configure"], true)["data"]["mode"], "off");
    assert_eq!(
        invoke(&["--apply-install-defaults", "--source", "cdn"], true)["data"]["mode"],
        "off"
    );
    assert_eq!(
        invoke(&["--apply-install-defaults", "--auto-upgrade"], true)["data"]["mode"],
        "auto"
    );
    assert_eq!(
        invoke(
            &[
                "--configure",
                "--mode",
                "off",
                "--source",
                "auto",
                "--base-url",
                "https://updates.example.test/releases"
            ],
            true
        )["data"]["resolved_source"],
        "https://updates.example.test/releases/"
    );
    let before = fs::read(root.join("config.toml")).unwrap();
    invoke(
        &[
            "--apply-install-defaults",
            "--source",
            "github",
            "--base-url",
            "https://other.example.test",
            "--auto-upgrade",
        ],
        true,
    );
    invoke(
        &["--configure", "--base-url", "http://localhost/releases"],
        false,
    );
    invoke(
        &[
            "--configure",
            "--base-url",
            "https://updates.example.test",
            "--clear-base-url",
        ],
        false,
    );
    assert_eq!(fs::read(root.join("config.toml")).unwrap(), before);
    let home = StateHome::open(root.clone()).unwrap();
    let config = home.config().unwrap();
    assert_eq!(
        config.upgrade.mode,
        Some(owlspace_cli::state::UpgradeMode::Off)
    );
    assert_eq!(
        config.upgrade.source,
        Some(owlspace_cli::state::UpgradeSource::Auto)
    );
    assert_eq!(
        invoke(&["--configure", "--clear-base-url"], true)["data"]["resolved_source"],
        "cdn"
    );
    invoke(
        &[
            "--apply-install-defaults",
            "--base-url",
            "https://other.example.test",
        ],
        true,
    );
    assert!(home.config().unwrap().upgrade.base_url.is_none());
}

#[test]
fn install_defaults_set_policy_without_rewriting_cdn_provenance() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap().join("state");
    let home = StateHome::open(root.clone()).unwrap();
    home.lock_upgrade()
        .unwrap()
        .save(&owlspace_cli::state::UpgradeState {
            installed_source: Some(owlspace_cli::state::UpgradeSource::Cdn),
            ..Default::default()
        })
        .unwrap();
    let output = fixture::output(BUILT, COMMAND_DEADLINE, |command| {
        command
            .args([
                "upgrade",
                "--json",
                "--apply-install-defaults",
                "--source",
                "github",
            ])
            .env("OWLSPACE_HOME", &root);
    });
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        home.config().unwrap().upgrade.source,
        Some(owlspace_cli::state::UpgradeSource::Github)
    );
    assert_eq!(
        home.upgrade().unwrap().unwrap().installed_source,
        Some(owlspace_cli::state::UpgradeSource::Cdn)
    );
}

#[cfg(unix)]
fn compress(image: &[u8]) -> Vec<u8> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut archive = tar::Builder::new(encoder);
    let mut header = tar::Header::new_ustar();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_mode(0o755);
    header.set_size(image.len() as u64);
    archive.append_data(&mut header, EXE, image).unwrap();
    archive.into_inner().unwrap().finish().unwrap()
}

#[cfg(windows)]
fn compress(image: &[u8]) -> Vec<u8> {
    use std::io::{self, Write as _};
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};
    let mut archive = ZipWriter::new(io::Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    archive.start_file(EXE, opts).unwrap();
    archive.write_all(image).unwrap();
    archive.finish().unwrap().into_inner()
}

struct BuiltImage {
    bytes: Vec<u8>,
    version_offsets: Vec<usize>,
}

impl BuiltImage {
    const VERSION: &'static [u8] = b"0.0.0-dev";

    fn shared() -> &'static Self {
        static IMAGE: OnceLock<BuiltImage> = OnceLock::new();
        IMAGE.get_or_init(|| {
            let bytes = fs::read(BUILT).unwrap();
            let version_offsets: Vec<_> = bytes
                .windows(Self::VERSION.len())
                .enumerate()
                .filter_map(|(offset, bytes)| (bytes == Self::VERSION).then_some(offset))
                .collect();
            assert_ne!(
                version_offsets,
                [] as [usize; 0],
                "the built CLI contains no version marker"
            );
            Self {
                bytes,
                version_offsets,
            }
        })
    }

    fn with_version(&self, version: &[u8]) -> Vec<u8> {
        // Equal-length ASCII keeps both executable formats intact and runnable.
        assert_eq!(version.len(), Self::VERSION.len());
        let mut bytes = self.bytes.clone();
        for &offset in &self.version_offsets {
            bytes[offset..offset + version.len()].copy_from_slice(version);
        }
        bytes
    }
}

fn install_downgraded_binary(image: &BuiltImage, install: &Path) {
    let mut previous = image.with_version(b"0.0.0-aaa");
    let skill = include_bytes!("../skills/owlspace/SKILL.md");
    let offset = previous
        .windows(skill.len())
        .position(|bytes| bytes == skill)
        .unwrap();
    // Give the running updater different embedded guidance from its replacement.
    // Updating with the previous image would install the wrong bytes.
    previous[offset..offset + skill.len()].fill(b'X');
    fs::write(install, &previous).unwrap();
    fs::set_permissions(install, fs::metadata(BUILT).unwrap().permissions()).unwrap();
    #[cfg(target_os = "macos")]
    assert!(
        fixture::output("/usr/bin/codesign", COMMAND_DEADLINE, |command| {
            command.args(["--force", "--sign", "-"]).arg(install);
        })
        .status
        .success()
    );
}

#[cfg(unix)]
fn seed_integration_drift(state: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    use owlspace_cli::state::integrations::IntegrationSelection;
    use uuid::Uuid;

    let home = StateHome::open(state.to_owned()).unwrap();
    let [org, machine, workspace, agent] = std::array::from_fn(|_| Uuid::new_v4());
    let installation = profiles::seed(
        &home,
        "upgrade-fixture",
        "https://example.com/",
        org,
        machine,
    );
    let alias = "upgrade-fixture".parse().unwrap();
    let profile = home.profile(&alias).unwrap();
    let selection = IntegrationSelection {
        harness: "claude".into(),
        channel: "headless-stream".into(),
        exec: None,
    };
    profile
        .integration(&alias, installation, workspace, agent)
        .install(Some(&selection))
        .unwrap();
    let target = state
        .join("profiles/upgrade-fixture/integrations")
        .join(workspace.to_string())
        .join(agent.to_string());
    let skill = target.join("skills/owlspace/SKILL.md");
    let hook = target.join("hooks/delivery-input.sh");
    let manifest = target.join("integrate.json");
    let old_skill = b"Previous release skill";
    let mut doc: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    doc["files"]["skills/owlspace/SKILL.md"] = json!(hex::encode(Sha256::digest(old_skill)));
    fs::write(manifest, serde_json::to_vec(&doc).unwrap()).unwrap();
    fs::write(&skill, old_skill).unwrap();
    fs::write(&hook, "operator edited hook").unwrap();
    (skill, hook)
}

#[cfg(unix)]
fn verify_integration_after_upgrade(
    install: &Path,
    state: &Path,
    assets: &(std::path::PathBuf, std::path::PathBuf),
) {
    assert_eq!(
        fs::read(&assets.0).unwrap(),
        include_bytes!("../skills/owlspace/SKILL.md")
    );
    assert_eq!(fs::read(&assets.1).unwrap(), b"operator edited hook");
    for (command, exit) in [("status", 0), ("doctor", 3)] {
        let output = fixture::output(install, COMMAND_DEADLINE, |child| {
            child
                .args([command, "--json", "--profile", "upgrade-fixture"])
                .env("OWLSPACE_HOME", state);
        });
        assert_eq!(
            output.status.code(),
            Some(exit),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["data"]["integrations"]["skill_drifted"], true);
    }
}

fn release_exchange(version: &Version, archive: Vec<u8>) -> [(String, Vec<u8>); 3] {
    let target_os = if cfg!(windows) {
        "pc-windows-msvc"
    } else if cfg!(target_os = "macos") {
        "apple-darwin"
    } else {
        "unknown-linux-musl"
    };
    let target = format!("{}-{target_os}", std::env::consts::ARCH);
    let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
    let file = format!("owlspace-{version}-{target}.{ext}");
    let hash = hex::encode(Sha256::digest(&archive));
    let manifest = serde_json::to_vec(
        &json!({"version":version, "targets":[{"archive_name":file, "target":target, "sha256":hash}]}),
    )
    .unwrap();
    [
        ("latest/release-manifest.json".to_owned(), manifest),
        (
            format!("v{version}/SHA256SUMS"),
            format!("{hash}  {file}\n").into_bytes(),
        ),
        (format!("v{version}/{file}"), archive),
    ]
}

#[tokio::test]
async fn one_shot_mirror_check_keeps_global_recommendation_and_reports_ahead() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap().join("state");
    let home = StateHome::open(root.clone()).unwrap();
    let regular = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let other = TcpListener::bind("127.0.0.1:0").await.unwrap();
    home.update_config(|config| {
        config.upgrade.base_url = Some(format!("http://{}", regular.local_addr().unwrap()));
    })
    .unwrap();
    let other_url = format!("http://{}", other.local_addr().unwrap());
    let other_source = ["--base-url", other_url.as_str()];
    for (listener, version, args) in [
        (&regular, "1.0.0", [].as_slice()),
        (&regular, "1.0.0", ["--source", "auto"].as_slice()),
        (&other, "2.0.0", other_source.as_slice()),
        (&other, "0.0.0-aaa", other_source.as_slice()),
    ] {
        let mut check = Command::new(BUILT);
        check
            .args(["upgrade", "--check", "--json"])
            .args(args)
            .env("OWLSPACE_HOME", &root);
        let exchange = release_exchange(&Version::parse(version).unwrap(), Vec::new());
        let output = drive_upgrade(check, listener, &exchange[..2]).await;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["data"]["release_version"], version);
        assert_eq!(
            report["data"]["state"],
            if version.starts_with('0') {
                "ahead"
            } else {
                "available"
            }
        );
        assert_eq!(
            home.upgrade().unwrap().unwrap().available.unwrap().version,
            Version::new(1, 0, 0)
        );
    }
}

async fn drive_upgrade(
    command: Command,
    listener: &TcpListener,
    exchange: &[(String, Vec<u8>)],
) -> std::process::Output {
    let output = fixture::command_output(command, ARCHIVE_DEADLINE);
    tokio::pin!(output);
    let mut journal = Vec::new();
    let deadline = Instant::now() + ARCHIVE_DEADLINE;
    for (name, body) in exchange {
        let serve = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
                assert!(request.len() < 8192);
            }
            journal.push(
                String::from_utf8_lossy(&request)
                    .lines()
                    .next()
                    .unwrap()
                    .to_owned(),
            );
            assert_eq!(journal.last().unwrap(), &format!("GET /{name} HTTP/1.1"));
            let headers = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(headers.as_bytes()).await.unwrap();
            stream.write_all(body).await.unwrap();
        };
        // Poll the fixture first so an exit concurrent with the last write is
        // accepted only after the corresponding request was recorded and served.
        tokio::select! {
            biased;
            Ok(()) = time::timeout_at(deadline, serve) => {}
            early = &mut output => panic!("upgrade exited before serving {name}; requests: {journal:?}; status: {}; stdout: {}; stderr: {}", early.status, String::from_utf8_lossy(&early.stdout), String::from_utf8_lossy(&early.stderr)),
            () = time::sleep_until(deadline) => panic!("upgrade did not finish requesting {name}; requests: {journal:?}"),
        }
    }
    time::timeout_at(deadline, output)
        .await
        .unwrap_or_else(|_| panic!("upgrade did not exit; requests: {journal:?}"))
}

#[tokio::test]
async fn manual_upgrade_replaces_executable_and_verifies_real_candidate_with_fixture_server() {
    use owlspace_cli::state::{UpgradeSource, UpgradeState};

    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    let install = base.join(EXE);
    let state = base.join("state");
    #[cfg(unix)]
    let assets = seed_integration_drift(&state);
    let version = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    assert_eq!(version.to_string(), "0.0.0-dev");
    let image = BuiltImage::shared();
    let exchange = release_exchange(&version, compress(&image.bytes));
    install_downgraded_binary(image, &install);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = StateHome::open(state.clone()).unwrap();
    let journal = UpgradeState {
        installed_source: Some(UpgradeSource::Cdn),
        ..Default::default()
    };
    home.lock_upgrade().unwrap().save(&journal).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let command = |args: [&str; 2]| {
        let mut command = Command::new(&install);
        command
            .args(["upgrade", "--yes", "--json"])
            .args(args)
            .env("OWLSPACE_HOME", &state)
            .env("OWLSPACE_TEST_UPGRADE_NO_WINDOWS_SERVICE", "1");
        command
    };
    let invalid = release_exchange(&version, b"not an archive".to_vec());
    let output = drive_upgrade(command(["--base-url", &url]), &listener, &invalid).await;
    assert!(!output.status.success());
    assert!(home.upgrade().unwrap().unwrap().failed_version.is_none());
    home.update_config(|config| {
        config.upgrade.source = Some(UpgradeSource::Auto);
        config.upgrade.base_url = Some(url.clone());
    })
    .unwrap();
    let output = drive_upgrade(command(["--source", "auto"]), &listener, &exchange).await;
    let report: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
    assert!(
        output.status.success(),
        "{report} / {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(report["data"]["state"], "upgraded");
    assert_eq!(report["data"]["service_restarted"], false);
    assert_eq!(fs::read(&install).unwrap(), image.bytes);
    #[cfg(unix)]
    verify_integration_after_upgrade(&install, &state, &assets);
    let home = StateHome::read_only(state).unwrap();
    let journal = home.upgrade().unwrap().unwrap();
    assert_eq!(journal.version, Some(version));
    assert_eq!(journal.installed_source, Some(UpgradeSource::Cdn));
    assert!(journal.interrupted_swap.is_none());
}

#[test]
fn recovery_recognizes_an_already_promoted_image_and_completes_local_verification() {
    use owlspace_cli::state::{UpgradePhase, UpgradeState, UpgradeTransaction};
    use uuid::Uuid;

    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    let root = base.join("state");
    let executable = base.join(EXE);
    let home = StateHome::open(root.clone()).unwrap();
    fs::copy(BUILT, &executable).unwrap();
    let version = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    let tx = UpgradeTransaction {
        id: Uuid::new_v4(),
        phase: UpgradePhase::Swapping,
        executable: executable.clone(),
        version: version.clone(),
        previous_version: Version::parse("0.0.0-aaa").unwrap(),
        installed_source: None,
        off_policy: false,
        old_sha256: [4; 32],
        new_sha256: Sha256::digest(fs::read(&executable).unwrap()).into(),
        restart_service: false,
        daemon_generation: Some(Uuid::new_v4()),
    };
    let stage = base.join(format!(".owlspace-upgrade-{}", tx.id));
    fs::create_dir(&stage).unwrap();
    home.lock_upgrade()
        .unwrap()
        .save(&UpgradeState {
            interrupted_swap: Some(tx),
            ..UpgradeState::default()
        })
        .unwrap();
    let status = |command: &str| {
        let output = fixture::output(&executable, COMMAND_DEADLINE, |child| {
            child
                .args([command, "--json", "--yes"])
                .env("OWLSPACE_HOME", &root);
        });
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(
            output.status.success(),
            "{report} / {}",
            String::from_utf8_lossy(&output.stderr)
        );
        report
    };
    assert_eq!(
        status("status")["data"]["upgrade"]["interrupted_swap"]["phase"],
        "swapping"
    );
    assert_eq!(status("upgrade")["data"]["state"], "upgraded");
    let journal = home.upgrade().unwrap().unwrap();
    assert_eq!(journal.version, Some(version));
    assert!(journal.interrupted_swap.is_none());
    assert!(!stage.exists());
}

#[cfg(target_os = "linux")]
mod automatic {
    use super::*;
    use owlspace_cli::{daemon::DaemonStatus, state::UpgradeMode};
    use std::{os::unix::fs::PermissionsExt as _, path::PathBuf, process::Stdio};
    use uuid::Uuid;

    struct ManagedFixture {
        base: PathBuf,
        exe: PathBuf,
        home: StateHome,
    }

    impl ManagedFixture {
        fn new(base: PathBuf, mirror: &TcpListener) -> Self {
            let exe = base.join(".local/bin/owlspace");
            fs::create_dir_all(exe.parent().unwrap()).unwrap();
            fs::copy(BUILT, &exe).unwrap();
            let home = StateHome::open(base.join("state")).unwrap();
            profiles::seed(
                &home,
                "local",
                "http://127.0.0.1:9/",
                Uuid::new_v4(),
                Uuid::new_v4(),
            );
            home.update_config(|config| {
                config.upgrade.mode = Some(UpgradeMode::Auto);
                config.upgrade.base_url = Some(format!("http://{}", mirror.local_addr().unwrap()));
            })
            .unwrap();
            let unit_dir = base.join("config/systemd/user");
            fs::create_dir_all(&unit_dir).unwrap();
            fs::write(
                unit_dir.join("owlspace.service"),
                format!(
                    "[Unit]\nDescription=OwlSpace user daemon [{}]\n",
                    hex::encode(Sha256::digest(
                        home.run_dir()
                            .parent()
                            .unwrap()
                            .as_os_str()
                            .as_encoded_bytes()
                    ))
                ),
            )
            .unwrap();
            let systemctl = base.join("systemctl");
            fs::write(
                &systemctl,
                r#"#!/bin/sh
case "$*" in
  '--user show --property=ActiveState --value owlspace.service')
    : > "$SERVICE_PROBE"
    if [ -S "$OWLSPACE_SOCKET" ]; then
      echo active
    else
      if [ -n "$CORRUPT_STAGE" ]; then
        for candidate in "$STAGING_BASE"/.owlspace-upgrade-*/owlspace; do
          if [ -f "$candidate" ]; then : > "$candidate"; fi
        done
      fi
      echo inactive
    fi ;;
  '--user start owlspace.service') : > "$START_REQUEST" ;;
  *) exit 1 ;;
esac
"#,
            )
            .unwrap();
            fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o700)).unwrap();
            Self { base, exe, home }
        }

        fn command(&self) -> Command {
            let mut command = Command::new(&self.exe);
            command
                .env("HOME", &self.base)
                .env("NO_PROXY", "127.0.0.1")
                .env("no_proxy", "127.0.0.1")
                .env("PATH", &self.base)
                .env("XDG_CONFIG_HOME", self.base.join("config"))
                .env("OWLSPACE_SOCKET", self.home.run_dir().join("daemon.sock"))
                .env("STAGING_BASE", self.exe.parent().unwrap())
                .env("START_REQUEST", self.base.join("start"))
                .env("SERVICE_PROBE", self.base.join("probed"));
            command
        }

        fn worker(&self) -> Command {
            let mut command = self.command();
            command
                .args([
                    "upgrade",
                    "--json",
                    "--automatic",
                    &Uuid::new_v4().to_string(),
                    "--state-root",
                ])
                .arg(self.home.run_dir().parent().unwrap());
            command
        }

        fn start_daemon(&self) -> tokio::process::Child {
            self.command()
                .args(["daemon", "--service-root"])
                .arg(self.home.run_dir().parent().unwrap())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .unwrap()
        }

        async fn ready(&self) -> DaemonStatus {
            time::timeout(COMMAND_DEADLINE, async {
                loop {
                    if let Ok(Some(ipc::Response::Status { daemon })) =
                        ipc::call(&self.home, &ipc::Request::Status {}).await
                    {
                        assert!(daemon.service_managed);
                        return daemon;
                    }
                    time::sleep(Duration::from_millis(25)).await;
                }
            })
            .await
            .expect("fixture daemon did not become ready")
        }
    }

    #[tokio::test]
    async fn late_worker_and_current_off_policy_do_not_contact_the_mirror() {
        let scratch = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fixture = ManagedFixture::new(scratch.path().canonicalize().unwrap(), &listener);
        let check_offline = || async {
            let output = tokio::select! {
                biased;
                incoming = listener.accept() => panic!("unexpected mirror request: {incoming:?}"),
                output = fixture::command_output(fixture.worker(), COMMAND_DEADLINE) => output,
            };
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(report["data"]["state"], "offline");
            assert!(fixture.home.upgrade().unwrap().is_none());
        };
        let manifest = fixture.base.join("config/systemd/user/owlspace.service");
        let contents = fs::read(&manifest).unwrap();
        fs::remove_file(&manifest).unwrap();
        check_offline().await;
        fs::write(&manifest, contents).unwrap();
        fixture
            .home
            .update_config(|config| config.upgrade.mode = Some(UpgradeMode::Off))
            .unwrap();
        check_offline().await;
        assert!(!fixture.base.join("probed").exists());
    }

    #[tokio::test]
    async fn automatic_upgrade_restarts_the_replacement_or_the_old_image_before_promotion() {
        let scratch = tempfile::tempdir().unwrap();
        let base = scratch.path().canonicalize().unwrap();
        let image = BuiltImage::shared();
        let version = Version::parse("100.0.100").unwrap();
        let candidate = image.with_version(version.to_string().as_bytes());
        let exchange = release_exchange(&version, compress(&candidate));
        for corrupt in [true, false] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let fixture = ManagedFixture::new(
                base.join(if corrupt { "rollback" } else { "success" }),
                &listener,
            );
            let mut first = fixture.start_daemon();
            let before = fixture.ready().await;
            let mut worker = fixture.worker();
            if corrupt {
                worker.env("CORRUPT_STAGE", "1");
            }
            let restart = async {
                time::timeout(ARCHIVE_DEADLINE, async {
                    while !fixture.base.join("start").exists() {
                        time::sleep(Duration::from_millis(25)).await;
                    }
                })
                .await
                .expect("fixture supervisor did not get a start request");
                assert!(first.wait().await.unwrap().success());
                fixture.start_daemon()
            };
            let (output, mut daemon) =
                tokio::join!(drive_upgrade(worker, &listener, &exchange), restart);
            let after = fixture.ready().await;
            assert_ne!(after.generation, before.generation);
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(output.status.success(), !corrupt, "{report}");
            let journal = fixture.home.upgrade().unwrap().unwrap();
            assert!(journal.interrupted_swap.is_none());
            if corrupt {
                assert_eq!(fs::read(&fixture.exe).unwrap(), image.bytes);
                assert_eq!(journal.failed_version.as_ref(), Some(&version));
                let again = drive_upgrade(fixture.worker(), &listener, &exchange[..2]).await;
                let report: Value = serde_json::from_slice(&again.stdout).unwrap();
                assert!(again.status.success(), "{report}");
                assert_eq!(report["data"]["state"], "available");
                assert_eq!(fixture.ready().await.generation, after.generation);
            } else {
                assert_eq!(report["data"]["state"], "upgraded");
                assert_eq!(report["data"]["service_restarted"], true);
                assert_eq!(fs::read(&fixture.exe).unwrap(), candidate);
                assert_eq!(journal.version.as_ref(), Some(&version));
            }
            daemon.kill().await.unwrap();
        }
    }
}
