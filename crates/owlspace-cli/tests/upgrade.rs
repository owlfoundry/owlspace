//! Real executable and release-archive fixtures; no live release service is needed.

use std::{
    fs,
    io::{self, Write as _},
    path::Path,
    process::Command,
    time::Duration,
};

use owlspace_cli::{daemon::ipc, state::StateHome};
use semver::Version;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpListener,
    time,
};

const EXE: &str = if cfg!(windows) {
    "owlspace.exe"
} else {
    "owlspace"
};
const BUILT: &str = env!("CARGO_BIN_EXE_owlspace");

#[test]
fn compiled_binary_verifies_existing_state_read_only_without_credentials_or_network() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap().join("unused-state");
    let version = Command::new(BUILT).arg("--version").output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&version.stdout).trim(),
        concat!("owlspace ", env!("CARGO_PKG_VERSION"))
    );
    let run = |flag| {
        let output = Command::new(BUILT)
            .args(["upgrade", flag, "--json"])
            .env("OWLSPACE_HOME", &root)
            .output()
            .unwrap();
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(output.status.success(), "{report}");
        assert_eq!(report["data"]["ipc_protocol_version"], ipc::VERSION);
        assert_eq!(report["data"]["state"], "verified");
    };
    run("--self-check");
    assert!(!root.exists());
    let home = StateHome::open(root.clone()).unwrap();
    home.update_config(|config| config.upgrade.mode = owlspace_cli::state::UpgradeMode::Notify)
        .unwrap();
    let before = fs::read(root.join("config.toml")).unwrap();
    run("--self-check");
    run("--post-check");
    run("--post-check");
    assert_eq!(fs::read(root.join("config.toml")).unwrap(), before);
    assert!(fs::read_dir(home.run_dir()).unwrap().next().is_none());
}

#[cfg(unix)]
fn compress(path: &Path) -> Vec<u8> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut archive = tar::Builder::new(encoder);
    let image = fs::File::open(path).unwrap();
    let mut header = tar::Header::new_ustar();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_mode(0o755);
    header.set_size(image.metadata().unwrap().len());
    archive.append_data(&mut header, EXE, image).unwrap();
    archive.into_inner().unwrap().finish().unwrap()
}

#[cfg(windows)]
fn compress(path: &Path) -> Vec<u8> {
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};
    let mut archive = ZipWriter::new(io::Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    archive.start_file(EXE, opts).unwrap();
    io::copy(&mut fs::File::open(path).unwrap(), &mut archive).unwrap();
    archive.finish().unwrap().into_inner()
}

fn install_downgraded_binary(install: &Path) -> Vec<u8> {
    fs::copy(BUILT, install).unwrap();
    // Downgrade the version string of the disposable installed copy only. Use
    // equal-length ASCII so both executable formats remain intact and runnable.
    let candidate = fs::read(BUILT).unwrap();
    let mut previous = candidate.clone();
    let replacements: Vec<_> = previous
        .windows(9)
        .enumerate()
        .filter_map(|(i, bytes)| (bytes == b"0.0.0-dev").then_some(i))
        .collect();
    assert_ne!(replacements, [] as [usize; 0]);
    for i in replacements {
        previous[i..i + 9].copy_from_slice(b"0.0.0-aaa");
    }
    let skill = include_bytes!("../skills/owlspace/SKILL.md");
    let offset = previous
        .windows(skill.len())
        .position(|bytes| bytes == skill)
        .unwrap();
    // Give the running updater different embedded guidance from its replacement.
    // Updating with the previous image would install the wrong bytes.
    previous[offset..offset + skill.len()].fill(b'X');
    fs::File::create(install)
        .unwrap()
        .write_all(&previous)
        .unwrap();
    #[cfg(target_os = "macos")]
    assert!(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-"])
            .arg(install)
            .status()
            .unwrap()
            .success()
    );
    candidate
}

#[cfg(unix)]
fn seed_integration_drift(state: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    use owlspace_cli::state::{CredentialIdentity, Secret, integrations::IntegrationSelection};
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    use uuid::Uuid;

    let home = StateHome::open(state.to_owned()).unwrap();
    let alias = "upgrade-fixture".parse().unwrap();
    let profile_dir = state.join("profiles/upgrade-fixture");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&profile_dir)
        .unwrap();
    let [org, machine, installation, workspace, agent] =
        std::array::from_fn::<_, 5, _>(|_| Uuid::new_v4());
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(profile_dir.join("profile.toml"))
        .unwrap();
    writeln!(
        file,
        r#"schema_version = 1
origin = "https://example.com/"
organization_id = "{org}"
machine_id = "{machine}"
installation_id = "{installation}"
kind = "local_daemon"
name = "Upgrade fixture"
credential_backend = "file""#
    )
    .unwrap();
    let profile = home.profile(&alias).unwrap();
    let identity = profile.profile().unwrap();
    profile
        .credentials_for(&identity)
        .put(
            CredentialIdentity::Machine,
            Secret::new("owls_machine_upgrade_fixture".into()),
        )
        .unwrap();
    let selection = IntegrationSelection {
        harness: "claude".into(),
        channel: "headless-stream".into(),
        exec: None,
    };
    profile
        .integration(&alias, installation, workspace, agent)
        .install(Some(&selection))
        .unwrap();
    let target = profile_dir
        .join("integrations")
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
        let output = Command::new(install)
            .args([command, "--json", "--profile", "upgrade-fixture"])
            .env("OWLSPACE_HOME", state)
            .output()
            .unwrap();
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

#[tokio::test]
async fn manual_upgrade_replaces_executable_and_verifies_real_candidate_with_fixture_server() {
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    let install = base.join(EXE);
    let state = base.join("state");
    #[cfg(unix)]
    let assets = seed_integration_drift(&state);
    let archive = compress(Path::new(BUILT));
    let version = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    assert_eq!(version.to_string(), "0.0.0-dev");
    let candidate = install_downgraded_binary(&install);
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
        &json!({"version":version, "archive_name":file, "target":target, "sha256":hash}),
    )
    .unwrap();
    let mut exchange = [
        ("release-manifest.json", manifest),
        ("SHA256SUMS", format!("{hash}  {file}\n").into_bytes()),
        (file.as_str(), archive),
    ];
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = async {
        for (name, body) in &mut exchange {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
                assert!(request.len() < 8192);
            }
            assert!(
                String::from_utf8_lossy(&request).starts_with(&format!("GET /{name} HTTP/1.1\r\n"))
            );
            let headers = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(headers.as_bytes()).await.unwrap();
            stream.write_all(body).await.unwrap();
        }
        io::Result::Ok(())
    };
    let command = tokio::process::Command::new(&install)
        .args([
            "upgrade",
            "--yes",
            "--json",
            "--base-url",
            &format!("http://{addr}"),
        ])
        .env("OWLSPACE_HOME", &state)
        .kill_on_drop(true)
        .output();
    let (output, ()) = time::timeout(Duration::from_secs(75), async {
        tokio::try_join!(command, server)
    })
    .await
    .unwrap()
    .unwrap();
    let report: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
    assert!(
        output.status.success(),
        "{report} / {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(report["data"]["state"], "upgraded");
    assert_eq!(report["data"]["service_restarted"], false);
    assert_eq!(fs::read(&install).unwrap(), candidate);
    #[cfg(unix)]
    verify_integration_after_upgrade(&install, &state, &assets);
    let home = StateHome::read_only(state).unwrap();
    let journal = home.upgrade().unwrap().unwrap();
    assert_eq!(journal.version, Some(version));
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
        let output = Command::new(&executable)
            .args([command, "--json", "--yes"])
            .env("OWLSPACE_HOME", &root)
            .output()
            .unwrap();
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
