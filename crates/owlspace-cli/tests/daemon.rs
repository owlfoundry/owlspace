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
