//! Local process and control checks, independent of a deployment or service manager.

#![cfg(unix)]

use std::{process::Stdio, time::Duration};

use owlspace_cli::{
    daemon::ipc::{self, Request, Response},
    state::StateHome,
};
use tokio::{net::TcpListener, process::Command, time};

#[tokio::test]
async fn unconfigured_process_stays_offline_and_accepts_local_control() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("state");
    let home = StateHome::open(root.clone()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let mut daemon = Command::new(env!("CARGO_BIN_EXE_owlspace"))
        .arg("daemon")
        .env("OWLSPACE_HOME", root)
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
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let status = time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(Response::Status { daemon }) =
                ipc::call(&home, &Request::Status {}).await.unwrap()
            {
                break daemon;
            }
            time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let other_root = home
        .run_dir()
        .parent()
        .unwrap()
        .with_file_name("other-state");
    let other_home = StateHome::open(other_root.clone()).unwrap();
    let other = Command::new(env!("CARGO_BIN_EXE_owlspace"))
        .arg("daemon")
        .env("OWLSPACE_HOME", &other_root)
        .env("HOME", &other_root)
        .env("XDG_RUNTIME_DIR", &other_root)
        .kill_on_drop(true)
        .output();
    let refused = time::timeout(Duration::from_secs(5), other)
        .await
        .unwrap()
        .unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("locked"));
    assert!(
        ipc::call(&other_home, &Request::Status {})
            .await
            .unwrap()
            .is_none()
    );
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
    assert!(matches!(
        ipc::call(&home, &Request::Stop {}).await.unwrap(),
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
