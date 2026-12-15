//! The real Windows helper drains `ConPTY` inside the owning Job Object.
#![cfg(windows)]

use std::{net::Ipv4Addr, path::Path, process::Stdio, time::Duration};

use process_wrap::tokio::{CommandWrap, JobObject, KillOnDrop};
use tokio::{io::AsyncReadExt as _, time};

#[path = "fixtures/process.rs"]
mod test_process;

#[path = "fixtures/build.rs"]
mod fixture;

#[tokio::test]
async fn job_owned_conpty_drains_terminal_output_without_republishing_it() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path().canonicalize().unwrap();
    let signal = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let source = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/native.rs"
    ));
    let binary = fixture::native(source).canonicalize().unwrap();
    let mut job = CommandWrap::with_new(env!("CARGO_BIN_EXE_owlspace"), |command| {
        command
            .arg("__pty-helper")
            .arg(&binary)
            .arg("pty-child")
            .current_dir(&dir)
            .env(
                "FIXTURE_PTY_SIGNAL",
                signal.local_addr().unwrap().to_string(),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
    });
    job.wrap(KillOnDrop).wrap(JobObject);
    let mut child = job.spawn().unwrap();
    let mut stderr = child.stderr().take().unwrap();
    let _hold = time::timeout(Duration::from_secs(10), async {
        tokio::select! {
            connection = signal.accept() => connection.unwrap().0,
            status = child.wait() => {
                let mut err = String::new();
                let _ = stderr.read_to_string(&mut err).await;
                panic!("__pty-helper exited before ready ({status:?}): {err}");
            }
        }
    })
    .await
    .expect("PTY child did not reach the fixture hold after writing terminal output");
    let mut stdout = child.stdout().take().unwrap();
    child.start_kill().unwrap();
    time::timeout(Duration::from_secs(4), async {
        let mut output = Vec::new();
        let (status, read) = tokio::join!(child.wait(), stdout.read_to_end(&mut output));
        status.unwrap();
        read.unwrap();
        assert_eq!(output, [] as [u8; 0]);
    })
    .await
    .unwrap();
}
