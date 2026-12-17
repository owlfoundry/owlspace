//! Local process and control checks, independent of a deployment or service manager.

#![cfg(unix)]

use std::{path::Path, process::Stdio, time::Duration};

use owlspace_cli::{
    daemon::{
        DaemonStatus,
        ipc::{self, Request, Response},
    },
    state::StateHome,
};
use tokio::{
    io::AsyncReadExt as _,
    net::TcpListener,
    process::{Child, Command},
    time,
};

static ACCOUNT_TEST: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn daemon_command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_owlspace"));
    command.arg("daemon").kill_on_drop(true);
    command
}

fn isolated_daemon(root: &Path) -> Command {
    let mut command = daemon_command();
    command.env("OWLSPACE_HOME", root);
    command
}

async fn daemon_status(home: &StateHome) -> DaemonStatus {
    time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(Response::Status { daemon }) =
                ipc::call(home, &Request::Status {}).await.unwrap()
            {
                return daemon;
            }
            time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap()
}

fn assert_locked(status: std::process::ExitStatus, stderr: &[u8]) {
    let stderr = String::from_utf8_lossy(stderr);
    assert!(!status.success(), "{stderr}");
    assert!(
        stderr.contains("local state is locked by another operation"),
        "{stderr}"
    );
}

async fn assert_startup_locked(mut command: Command) {
    let refused = time::timeout(Duration::from_secs(5), command.output())
        .await
        .unwrap()
        .unwrap();
    assert_locked(refused.status, &refused.stderr);
}

async fn stop_daemon(home: &StateHome, daemon: &mut Child) {
    assert!(matches!(
        ipc::call(home, &Request::Stop {}).await.unwrap(),
        Some(Response::Stopped { .. })
    ));
    assert!(
        time::timeout(Duration::from_secs(5), daemon.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
}

#[tokio::test]
async fn unconfigured_process_stays_offline_and_accepts_local_control() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("state");
    let home = StateHome::open(root.clone()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let mut daemon = isolated_daemon(&root)
        .env("HTTP_PROXY", &proxy)
        .env("HTTPS_PROXY", &proxy)
        .env("ALL_PROXY", &proxy)
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy")
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let status = daemon_status(&home).await;
    assert_eq!(Some(status.pid), daemon.id());
    assert_eq!(status.profiles.len(), 0);
    let response = ipc::call(
        &home,
        &Request::Reload {
            cancel_removal: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(response, Some(Response::Reload { profiles }) if profiles.is_empty()));
    assert!(
        time::timeout(Duration::from_millis(150), listener.accept())
            .await
            .is_err()
    );
    stop_daemon(&home, &mut daemon).await;
}

#[tokio::test]
async fn explicit_daemons_coexist_only_with_distinct_state_homes() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let first_root = base.join("first");
    let second_root = base.join("second");
    let first_home = StateHome::open(first_root.clone()).unwrap();
    let second_home = StateHome::open(second_root.clone()).unwrap();
    let mut first = isolated_daemon(&first_root).spawn().unwrap();
    let mut second = isolated_daemon(&second_root).spawn().unwrap();
    assert_eq!(Some(daemon_status(&first_home).await.pid), first.id());
    assert_eq!(Some(daemon_status(&second_home).await.pid), second.id());
    assert_startup_locked(isolated_daemon(&first_root)).await;
    stop_daemon(&first_home, &mut first).await;
    stop_daemon(&second_home, &mut second).await;
}

#[tokio::test]
async fn default_daemons_share_the_account_lock_across_state_homes() {
    let _account = ACCOUNT_TEST.lock().await;
    // Keep the macOS Unix socket path short, including its default state suffix.
    let temp = tempfile::tempdir_in(Path::new("/tmp").canonicalize().unwrap()).unwrap();
    let default_daemon = |name: &str| {
        let base = temp.path().join(name);
        let home = base.join("home");
        let xdg = base.join("state");
        #[cfg(target_os = "macos")]
        let root = home.join("Library/Application Support/OwlSpace");
        #[cfg(not(target_os = "macos"))]
        let root = xdg.join("owlspace");
        let mut command = daemon_command();
        command
            .env_remove("OWLSPACE_HOME")
            .env("HOME", home)
            .env("XDG_STATE_HOME", xdg)
            .env("XDG_RUNTIME_DIR", base.join("runtime"));
        (command, root)
    };
    let (mut command, first_root) = default_daemon("a");
    let first_home = StateHome::read_only(first_root.clone()).unwrap();
    let mut first = command.stderr(Stdio::piped()).spawn().unwrap();
    let started = tokio::select! {
        status = daemon_status(&first_home) => {
            assert_eq!(Some(status.pid), first.id());
            true
        }
        exit = first.wait() => {
            // A developer's running service can already hold the account lock.
            let mut stderr = Vec::new();
            first.stderr.take().unwrap().read_to_end(&mut stderr).await.unwrap();
            assert_locked(exit.unwrap(), &stderr);
            false
        }
    };
    let (second, _) = default_daemon("b");
    assert_startup_locked(second).await;
    let mut managed = isolated_daemon(&temp.path().join("unrelated"));
    managed
        .arg("--service-root")
        .arg(temp.path().join("service"));
    assert_startup_locked(managed).await;
    if started {
        // An explicit override pointing at the default state still shares its state lock.
        assert_startup_locked(isolated_daemon(&first_root)).await;
        stop_daemon(&first_home, &mut first).await;
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn force_stop_uses_the_owned_supervisor_after_ipc_version_mismatch() {
    use std::{fs, os::unix::fs::PermissionsExt as _};

    use sha2::{Digest, Sha256};
    use tokio::{
        io::{AsyncReadExt as _, AsyncWriteExt as _},
        net::UnixListener,
    };

    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("state");
    let home = StateHome::open(root.clone()).unwrap();
    let config = base.join("config");
    let unit = config.join("systemd/user/owlspace.service");
    fs::create_dir_all(unit.parent().unwrap()).unwrap();
    fs::write(
        &unit,
        format!(
            "[Unit]\nDescription=OwlSpace user daemon [{}]\n",
            hex::encode(Sha256::digest(root.as_os_str().as_encoded_bytes()))
        ),
    )
    .unwrap();
    let marker = base.join("supervisor-stopped");
    let systemctl = base.join("systemctl");
    fs::write(
        &systemctl,
        r#"#!/bin/sh
case "$*" in
  '--user show --property=ActiveState --value owlspace.service')
    if [ -e "$STOP_MARKER" ]; then echo inactive; else echo active; fi ;;
  '--user stop owlspace.service') : > "$STOP_MARKER" ;;
  *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o700)).unwrap();
    let socket = home.run_dir().join("daemon.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600)).unwrap();
    let server_marker = marker.clone();
    let server = tokio::spawn(async move {
        let wrong = serde_json::to_vec(
            &serde_json::json!({"type":"hello", "protocol_version":ipc::VERSION + 1}),
        )
        .unwrap();
        while !server_marker.exists() {
            let Ok(Ok((mut stream, _))) =
                time::timeout(Duration::from_millis(20), listener.accept()).await
            else {
                continue;
            };
            let mut hello = vec![0; usize::try_from(stream.read_u32().await.unwrap()).unwrap()];
            stream.read_exact(&mut hello).await.unwrap();
            stream
                .write_u32(u32::try_from(wrong.len()).unwrap())
                .await
                .unwrap();
            stream.write_all(&wrong).await.unwrap();
            assert_eq!(
                stream.read_u8().await.unwrap_err().kind(),
                std::io::ErrorKind::UnexpectedEof,
                "the newer client must not send a stop after a mismatched hello"
            );
        }
    });
    let stop = |flags: &'static [&'static str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_owlspace"));
        command
            .args(["daemon", "stop"])
            .args(flags)
            .env("OWLSPACE_HOME", &root)
            .env("XDG_CONFIG_HOME", &config)
            .env("PATH", &base)
            .env("STOP_MARKER", &marker)
            .kill_on_drop(true);
        async move {
            time::timeout(Duration::from_secs(5), command.output())
                .await
                .unwrap()
                .unwrap()
        }
    };
    let graceful = stop(&[]).await;
    assert!(!graceful.status.success());
    assert!(String::from_utf8_lossy(&graceful.stderr).contains("incompatible"));
    assert!(!marker.exists());
    // The same IPC response cannot authorize fallback without owned registration.
    fs::rename(&unit, unit.with_extension("saved")).unwrap();
    assert!(!stop(&["--force"]).await.status.success());
    assert!(!marker.exists());
    fs::rename(unit.with_extension("saved"), &unit).unwrap();
    let forced = stop(&["--force"]).await;
    assert!(
        forced.status.success(),
        "{}",
        String::from_utf8_lossy(&forced.stderr)
    );
    assert!(String::from_utf8_lossy(&forced.stdout).contains("stop_unknown"));
    assert!(marker.exists());
    server.await.unwrap();
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one fixture follows the same installation through refused and successful removal"
)]
async fn uninstall_respects_ownership_recovery_and_cross_root_replacement() {
    use owlspace_cli::state::{UpgradePhase, UpgradeState, UpgradeTransaction};
    use serde_json::Value;
    use sha2::{Digest, Sha256};
    use std::{fs, os::unix::fs::PermissionsExt as _, path::PathBuf};
    use uuid::Uuid;

    let _account = ACCOUNT_TEST.lock().await;

    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let state = base.join("state");
    let configuration = base.join("config");
    let unit = configuration.join("systemd/user/owlspace.service");
    let standalone = base.join(".local/bin/owlspace");
    let cargo = base.join(".cargo/bin/owlspace");
    for install in [&standalone, &cargo] {
        fs::create_dir_all(install.parent().unwrap()).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_owlspace"), install).unwrap();
    }
    let run = |exe: PathBuf, args: &'static [&'static str]| {
        let mut command = Command::new(exe);
        command
            .args(["uninstall", "--non-interactive", "--json"])
            .args(args)
            .env("HOME", &base)
            .env("XDG_CONFIG_HOME", &configuration)
            .env("OWLSPACE_HOME", &state)
            .env("PATH", &base)
            .env("STOP_MARKER", base.join("stop"))
            .kill_on_drop(true);
        async move {
            let output = time::timeout(Duration::from_secs(5), command.output())
                .await
                .unwrap()
                .unwrap();
            let report = serde_json::from_slice::<Value>(&output.stdout)
                .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
            (output.status.success(), report)
        }
    };

    // Another root's updater fences even an uninstall that has no state directory.
    let other = StateHome::open(base.join("other")).unwrap();
    let writer = other.lock_upgrade().unwrap();
    let replacement = writer.lock_replacement(&standalone).unwrap();
    let (ok, _) = run(standalone.clone(), &["--yes"]).await;
    assert!(!ok);
    assert!(!state.exists());
    assert!(standalone.exists());
    drop(replacement);
    drop(writer);

    let home = StateHome::open(state.clone()).unwrap();
    let interrupted = UpgradeTransaction {
        id: Uuid::new_v4(),
        phase: UpgradePhase::Prepared,
        executable: standalone.clone(),
        version: "1.0.0".parse().unwrap(),
        previous_version: "0.0.0-dev".parse().unwrap(),
        installed_source: None,
        old_sha256: [1; 32],
        new_sha256: [2; 32],
        restart_service: false,
        daemon_generation: None,
    };
    home.lock_upgrade()
        .unwrap()
        .save(&UpgradeState {
            interrupted_swap: Some(interrupted),
            ..UpgradeState::default()
        })
        .unwrap();
    let (ok, report) = run(standalone.clone(), &["--yes", "--purge-data"]).await;
    assert!(!ok);
    assert_eq!(report["reason_codes"][0], "upgrade_interrupted");
    assert!(home.upgrade().unwrap().unwrap().interrupted_swap.is_some());
    home.lock_upgrade()
        .unwrap()
        .save(&UpgradeState::default())
        .unwrap();

    // A missing confirmation and a foreign registration both preserve all files.
    fs::create_dir_all(unit.parent().unwrap()).unwrap();
    fs::write(&unit, "foreign service").unwrap();
    let (ok, report) = run(cargo.clone(), &[]).await;
    assert!(!ok);
    assert_eq!(report["reason_codes"][0], "confirmation_required");
    let (ok, report) = run(cargo.clone(), &["--yes"]).await;
    assert!(!ok);
    assert_eq!(report["reason_codes"][0], "user_service_failed");
    assert_eq!(fs::read_to_string(&unit).unwrap(), "foreign service");
    assert!(cargo.exists());

    // Simulate a service in systemd's no-PID restart window. Uninstall must
    // cancel the pending restart before dropping the registration.
    let manifest = format!(
        "[Unit]\nDescription=OwlSpace user daemon [{}]\n",
        hex::encode(Sha256::digest(state.as_os_str().as_encoded_bytes()))
    );
    fs::write(&unit, &manifest).unwrap();
    let systemctl = base.join("systemctl");
    fs::write(
        &systemctl,
        r#"#!/bin/sh
case "$*" in
  '--user show --property=ActiveState --value owlspace.service')
    if [ -e "$STOP_MARKER" ]; then echo inactive; else echo activating; fi ;;
  '--user show --property=SubState --value owlspace.service') echo auto-restart ;;
  '--user stop owlspace.service') : > "$STOP_MARKER" ;;
  '--user disable owlspace.service') test -e "$STOP_MARKER" ;;
  '--user daemon-reload') ;;
  *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o700)).unwrap();
    let (ok, report) = run(cargo.clone(), &["--yes"]).await;
    assert!(ok, "{report}");
    assert_eq!(report["data"]["state"], "package_managed");
    assert!(cargo.exists());
    assert!(!unit.exists());
    assert!(base.join("stop").exists());

    let mut foreground = Command::new(&standalone)
        .arg("daemon")
        .env("OWLSPACE_HOME", &state)
        .kill_on_drop(true)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let before = daemon_status(&home).await;
    let (ok, report) = run(cargo.clone(), &["--yes"]).await;
    assert!(
        !ok,
        "a package-managed uninstall must not stop a foreground daemon: {report}"
    );
    assert_eq!(daemon_status(&home).await.generation, before.generation);

    // Standalone removal can drain this exact executable even with an inactive registration.
    fs::write(&unit, manifest).unwrap();
    home.update_config(|config| config.active_profile = Some("profile".into()))
        .unwrap();
    let (ok, report) = run(standalone.clone(), &["--yes", "--purge-data"]).await;
    assert!(ok, "{report}");
    assert_eq!(report["data"]["state"], "removed");
    assert!(
        time::timeout(Duration::from_secs(5), foreground.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
    assert!(!unit.exists());
    assert!(!standalone.exists());
    assert!(!state.join("config.toml").exists());
    assert!(!state.join("upgrade.json").exists());
    assert!(state.join("run/upgrade.lock").exists());

    fs::remove_dir_all(&state).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_owlspace"), &standalone).unwrap();
    let (ok, report) = run(standalone.clone(), &["--yes"]).await;
    assert!(ok, "{report}");
    assert!(!state.exists());
    assert!(!standalone.exists());
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "the fixture exercises successive attempts against one registration"
)]
async fn launchd_refresh_retries_in_order_and_manual_stop_cancels_backoff() {
    use sha2::{Digest as _, Sha256};
    use std::{fs, os::unix::fs::PermissionsExt as _};

    let _account = ACCOUNT_TEST.lock().await;

    let temp = tempfile::tempdir_in(Path::new("/tmp").canonicalize().unwrap()).unwrap();
    let base = temp.path();
    let root = base.join("state");
    StateHome::open(root.clone()).unwrap();
    let plist = base.join("Library/LaunchAgents/app.owlspace.daemon.plist");
    fs::create_dir_all(plist.parent().unwrap()).unwrap();
    let previous = format!(
        "OwlSpace user daemon [{}]\nOld definition\n",
        hex::encode(Sha256::digest(root.as_os_str().as_encoded_bytes()))
    );
    fs::write(&plist, &previous).unwrap();
    let loaded = base.join("loaded");
    fs::write(&loaded, []).unwrap();
    let journal = base.join("calls");
    let launchctl = base.join("launchctl");
    let domain = format!("gui/{}", rustix::process::geteuid().as_raw());
    fs::write(
        &launchctl,
        r#"#!/bin/sh
case "$*" in
  "print $DOMAIN/app.owlspace.daemon")
    if [ "$FAULT" = query ] || { [ "$FAULT" = readiness ] && [ -e "$LOADED" ]; }; then
      echo 'Operation not permitted' >&2; exit 1
    fi
    if [ -e "$LOADED" ]; then echo 'state = waiting'; else echo 'Could not find service' >&2; exit 113; fi ;;
  "bootout $DOMAIN/app.owlspace.daemon")
    echo bootout >> "$CALLS"
    if [ "$FAULT" = bootout ]; then exit 1; fi
    /bin/rm "$LOADED" ;;
  "bootstrap $DOMAIN $PLIST")
    echo bootstrap >> "$CALLS"
    if [ "$FAULT" = bootstrap ]; then exit 1; fi
    [ -f "$PLIST" ] || exit 1
    : > "$LOADED" ;;
  "bootout $DOMAIN/app.owlspace.upgrade."*) echo "$2" >> "$CALLS" ;;
  *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&launchctl, fs::Permissions::from_mode(0o700)).unwrap();
    let command = |fault| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_owlspace"));
        command
            .env("HOME", base)
            .env("OWLSPACE_HOME", &root)
            .env("PATH", base)
            .env("DOMAIN", &domain)
            .env("CALLS", &journal)
            .env("PLIST", &plist)
            .env("LOADED", &loaded)
            .env("FAULT", fault)
            .kill_on_drop(true);
        command
    };
    let run = |operation, fault| {
        let mut child = command(fault);
        child.args(["daemon", operation]);
        async move {
            let output = time::timeout(Duration::from_secs(5), child.output())
                .await
                .unwrap()
                .unwrap();
            (
                output.status.success(),
                String::from_utf8_lossy(&output.stderr).into_owned(),
            )
        }
    };
    let (ok, error) = run("uninstall", "query").await;
    assert!(!ok && error.contains("Cannot determine"), "{error}");
    assert!(!journal.exists());
    assert_eq!(fs::read_to_string(&plist).unwrap(), previous);
    let (ok, error) = run("install", "bootout").await;
    assert!(!ok && error.contains("rejected"), "{error}");
    assert_eq!(fs::read_to_string(&journal).unwrap(), "bootout\n");
    assert_eq!(fs::read_to_string(&plist).unwrap(), previous);
    assert!(loaded.exists());
    let (ok, error) = run("install", "bootstrap").await;
    assert!(!ok && error.contains("rejected"), "{error}");
    assert_eq!(
        fs::read_to_string(&journal).unwrap(),
        "bootout\nbootout\nbootstrap\n"
    );
    let refreshed = fs::read_to_string(&plist).unwrap();
    assert!(refreshed.contains("<key>SuccessfulExit</key><false/>"));
    assert!(!loaded.exists());
    let (ok, error) = run("install", "readiness").await;
    assert!(!ok && error.contains("Cannot determine"), "{error}");
    assert!(loaded.exists());
    assert_eq!(fs::read_to_string(&plist).unwrap(), refreshed);
    let (ok, error) = run("stop", "").await;
    assert!(ok, "{error}");
    assert!(!loaded.exists());
    assert_eq!(fs::read_to_string(&plist).unwrap(), refreshed);
    let (ok, error) = run("uninstall", "").await;
    assert!(ok, "{error}");
    assert!(!plist.exists());
    assert_eq!(
        fs::read_to_string(&journal).unwrap(),
        "bootout\nbootout\nbootstrap\nbootstrap\nbootout\n"
    );

    let job = uuid::Uuid::new_v4();
    let invalid_root = base.join("not-a-directory");
    fs::write(&invalid_root, []).unwrap();
    let worker = time::timeout(
        Duration::from_secs(5),
        command("")
            .args(["upgrade", "--automatic", &job.to_string(), "--state-root"])
            .arg(invalid_root)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(!worker.status.success());
    assert_eq!(
        fs::read_to_string(journal).unwrap().lines().last().unwrap(),
        format!("{domain}/app.owlspace.upgrade.{job}")
    );
}

#[cfg(target_os = "linux")]
#[path = "fixtures/profiles.rs"]
mod profiles;

#[cfg(target_os = "linux")]
mod purge {
    use super::*;
    use owlspace_cli::state::{
        Attempt, AttemptKey, CredentialIdentity, ProfileAlias, RoutePin, UpgradeState,
    };
    use serde_json::{Value, json};
    use sha2::{Digest as _, Sha256};
    use std::{fs, os::unix::fs::PermissionsExt as _, path::PathBuf};
    use uuid::Uuid;

    struct Fixture {
        _temp: tempfile::TempDir,
        base: PathBuf,
        root: PathBuf,
        home: StateHome,
        exe: PathBuf,
        package: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let base = temp.path().canonicalize().unwrap();
            let root = base.join("state");
            let home = StateHome::open(root.clone()).unwrap();
            let exe = base.join(".local/bin/owlspace");
            let package = base.join(".cargo/bin/owlspace");
            for path in [&exe, &package] {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::copy(env!("CARGO_BIN_EXE_owlspace"), path).unwrap();
            }
            Self {
                _temp: temp,
                base,
                root,
                home,
                exe,
                package,
            }
        }

        async fn uninstall(&self, exe: &Path) -> (bool, Value) {
            let output = time::timeout(
                Duration::from_secs(5),
                Command::new(exe)
                    .args(["uninstall", "--json", "--yes", "--purge-data"])
                    .env("HOME", &self.base)
                    .env("XDG_CONFIG_HOME", self.base.join("config"))
                    .env("OWLSPACE_HOME", &self.root)
                    .env("PATH", &self.base)
                    .kill_on_drop(true)
                    .output(),
            )
            .await
            .unwrap()
            .unwrap();
            let report = serde_json::from_slice(&output.stdout)
                .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
            (output.status.success(), report)
        }
    }

    #[tokio::test]
    async fn purge_refuses_a_pending_only_enrollment_and_preserves_its_credential() {
        let _account = ACCOUNT_TEST.lock().await;
        let fixture = Fixture::new();
        let service = fixture.base.join("config/systemd/user/owlspace.service");
        fs::create_dir_all(service.parent().unwrap()).unwrap();
        fs::write(
            &service,
            format!(
                "[Unit]\nDescription=OwlSpace user daemon [{}]\n",
                hex::encode(Sha256::digest(fixture.root.as_os_str().as_encoded_bytes()))
            ),
        )
        .unwrap();
        fixture
            .home
            .record_service_registration(Some(&service))
            .unwrap();
        let systemctl = fixture.base.join("systemctl");
        fs::write(&systemctl, "#!/bin/sh\ncase \"$*\" in\n  '--user show --property=ActiveState --value owlspace.service') echo inactive ;;\n  '--user stop owlspace.service') ;;\n  *) exit 1 ;;\nesac\n").unwrap();
        fs::set_permissions(systemctl, fs::Permissions::from_mode(0o700)).unwrap();
        let alias = "awaiting".parse().unwrap();
        let machine = Uuid::new_v4();
        profiles::seed(
            &fixture.home,
            "awaiting",
            "https://example.test/",
            Uuid::new_v4(),
            machine,
        );
        let profile = fixture.home.profile(&alias).unwrap();
        let identity = profile.profile().unwrap();
        let dir = fixture.root.join("profiles/awaiting");
        // Reuse the private file so the pending document has the profile's ACL/mode.
        let journal = dir.join("enrollment.json");
        fs::rename(dir.join("profile.toml"), &journal).unwrap();
        let pending = serde_json::to_vec(
            &json!({"schema_version": 1, "intended": identity, "attempted_codes": []}),
        )
        .unwrap();
        fs::write(&journal, &pending).unwrap();
        assert_eq!(fixture.home.profiles().unwrap(), [] as [ProfileAlias; 0]);
        let (ok, report) = fixture.uninstall(&fixture.exe).await;
        assert!(!ok, "{report}");
        assert_eq!(report["reason_codes"][0], "unknown_commit", "{report}");
        assert_eq!(report["data"]["affected_profiles"][0]["alias"], "awaiting");
        assert_eq!(report["data"]["machine_id"], machine.to_string());
        assert!(
            report["next_action"]
                .as_str()
                .unwrap()
                .contains("--recover-local")
        );
        assert!(fixture.exe.exists());
        assert!(service.exists());
        assert_eq!(fixture.home.service_manifest().unwrap(), Some(service));
        assert_eq!(fs::read(journal).unwrap(), pending);
        assert_eq!(
            profile
                .credentials_for(&identity)
                .get(CredentialIdentity::Machine)
                .unwrap()
                .expose(),
            "owls_machine_cli_fixture"
        );
    }

    #[tokio::test]
    async fn purge_recovers_missing_runtime_locks_checks_all_ledgers_and_reports_both_installations()
     {
        let fixture = Fixture::new();
        let home = &fixture.home;
        let org = Uuid::new_v4();
        let machine = Uuid::new_v4();
        for alias in ["clear", "unsettled"] {
            profiles::seed(home, alias, "https://example.test/", org, machine);
        }
        let key = AttemptKey {
            workspace_id: Uuid::new_v4(),
            delivery_id: Uuid::new_v4(),
            attempt_generation: 1,
        };
        let profile = home.profile(&"unsettled".parse().unwrap()).unwrap();
        profile
            .update_ledger(|ledger| {
                ledger.record_receipt(
                    key,
                    Attempt::receipt(
                        Uuid::new_v4(),
                        RoutePin::Greenfield,
                        "2030-01-01T00:00:00Z".into(),
                    ),
                )
            })
            .unwrap();
        home.update_config(|config| config.active_profile = Some("clear".into()))
            .unwrap();
        home.lock_upgrade()
            .unwrap()
            .save(&UpgradeState::default())
            .unwrap();
        fs::remove_dir_all(home.run_dir()).unwrap();

        let (ok, report) = fixture.uninstall(&fixture.exe).await;
        assert!(!ok, "{report}");
        assert_eq!(report["reason_codes"][0], "profile_recovery_pending");
        assert_eq!(report["data"]["affected_profiles"][0]["alias"], "unsettled");
        assert!(home.run_dir().join("upgrade.lock").exists());
        assert!(home.run_dir().join("daemon.lock").exists());
        assert!(fixture.exe.exists());
        assert!(fixture.root.join("config.toml").exists());
        assert!(fixture.root.join("upgrade.json").exists());
        assert_eq!(home.profiles().unwrap().len(), 2);
        profile.update_ledger(|ledger| ledger.settle(key)).unwrap();
        fs::remove_dir_all(home.run_dir()).unwrap();

        let check_report = |report: &Value, state: &str, first: &str| {
            assert_eq!(report["data"]["state"], state);
            assert_eq!(
                report["data"]["affected_profiles"][0],
                json!({"alias": first, "origin": "https://example.test/", "organization_id": org, "machine_id": machine})
            );
            assert_eq!(report["data"]["local_profiles"], "purged");
            assert_eq!(report["data"]["remote_revocation"], "not_attempted");
            assert!(
                report["data"]["pwa_revocation"]
                    .as_str()
                    .unwrap()
                    .contains("PWA, open Machines")
            );
            assert_eq!(
                report["data"]["completion"],
                "Removed locally; server revocation unverified"
            );
        };
        let (ok, report) = fixture.uninstall(&fixture.package).await;
        assert!(ok, "{report}");
        check_report(&report, "package_managed", "clear");
        assert_eq!(
            report["data"]["affected_profiles"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert!(fixture.package.exists());
        assert_eq!(home.profiles().unwrap(), [] as [ProfileAlias; 0]);
        assert!(!fixture.root.join("config.toml").exists());
        assert!(!fixture.root.join("upgrade.json").exists());

        profiles::seed(home, "fresh", "https://example.test/", org, machine);
        let (ok, report) = fixture.uninstall(&fixture.exe).await;
        assert!(ok, "{report}");
        check_report(&report, "removed", "fresh");
        assert!(!fixture.exe.exists());
    }
}
