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
