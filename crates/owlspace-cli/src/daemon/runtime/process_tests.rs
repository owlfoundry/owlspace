use std::{env, fs, path::Path};

#[cfg(unix)]
use tokio::io::AsyncReadExt;
use tokio::io::BufReader;

use super::{
    super::{StopEvidence, exec::drain_tree},
    *,
};

const FIXTURE_MODE: &str = "OWLSPACE_PROCESS_TREE_FIXTURE_MODE";
const FIXTURE_DIR: &str = "OWLSPACE_PROCESS_TREE_FIXTURE_DIR";
const FIXTURE_TEST: &str = "daemon::runtime::process::tests::process_tree_fixture";

fn fixture(mode: &str, directory: &Path) -> Command {
    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args(["--exact", FIXTURE_TEST, "--nocapture"])
        .env(FIXTURE_MODE, mode)
        .env(FIXTURE_DIR, directory);
    command
}

#[tokio::test]
async fn process_tree_fixture() {
    let Ok(mode) = env::var(FIXTURE_MODE) else {
        return;
    };
    let dir = env::var_os(FIXTURE_DIR).unwrap();
    let dir = Path::new(&dir);
    if mode.ends_with("leaf") {
        // Keep stdout and stderr inherited and open. TERM alone must not
        // release them, so the test exercises forced tree escalation.
        #[cfg(unix)]
        let _terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
        fs::write(dir.join("ready"), "ready").unwrap();
        let _ = time::timeout(Duration::from_secs(12), async {
            while !dir.join("release").exists() {
                time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        if mode == "silent-leaf" {
            fs::write(dir.join("wrote"), "writer remained active").unwrap();
        }
    } else {
        let silent = mode.ends_with("silent");
        let mut grandchild = fixture(if silent { "silent-leaf" } else { "leaf" }, dir);
        if silent {
            use std::process::Stdio;
            grandchild
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
        }
        #[cfg(unix)]
        if mode.starts_with("detached") {
            use std::os::unix::process::CommandExt;
            grandchild.as_std_mut().process_group(0);
        }
        let mut child = grandchild.spawn().unwrap();
        if silent {
            // Exit the leader once its child exists, without waiting for it.
            wait_for(&dir.join("ready")).await;
        } else {
            child.wait().await.unwrap();
        }
    }
}

async fn started(mode: &str, dir: &Path) -> (Tree, ChildStdout, ChildStderr) {
    let command = fixture(mode, dir);
    let mut tree = Tree::spawn(command, true).unwrap();
    let (_, stdout, stderr) = tree.pipes();
    wait_for(&dir.join("ready")).await;
    (tree, stdout, stderr)
}

async fn wait_for(path: &Path) {
    time::timeout(Duration::from_secs(6), async {
        while !path.exists() {
            time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

#[cfg(unix)]
async fn silent_tree_stop(mode: &str, dir: &Path) -> StopEvidence {
    let (mut tree, stdout, mut stderr) = started(mode, dir).await;
    let mut stdout = BufReader::new(stdout);
    // EOF means the leader has dropped its standard streams; the lingering
    // child redirected its own at spawn and still has the writer witness.
    let mut bytes = Vec::new();
    time::timeout(Duration::from_secs(3), stdout.read_to_end(&mut bytes))
        .await
        .unwrap()
        .unwrap();
    drain_tree(&mut tree, &mut stdout, &mut stderr, None).await
}

#[cfg(unix)]
#[tokio::test]
async fn exited_leader_still_owns_cleanup_of_its_silent_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let stopped = silent_tree_stop("owned-silent", dir.path()).await;
    fs::write(dir.path().join("release"), "release").unwrap();
    assert_eq!(stopped, StopEvidence::Quiescent);
    assert!(!dir.path().join("wrote").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn detached_writer_with_redirected_standard_streams_keeps_the_stop_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let stopped = silent_tree_stop("detached-silent", dir.path()).await;
    fs::write(dir.path().join("release"), "release").unwrap();
    wait_for(&dir.path().join("wrote")).await;
    assert_eq!(stopped, StopEvidence::Unknown);
}

#[tokio::test]
async fn escalation_kills_grandchild_and_closes_inherited_pipes() {
    let dir = tempfile::tempdir().unwrap();
    let (mut tree, stdout, mut stderr) = started("owned", dir.path()).await;
    assert_eq!(
        drain_tree(&mut tree, &mut BufReader::new(stdout), &mut stderr, None).await,
        StopEvidence::Quiescent
    );
}

#[cfg(unix)]
#[tokio::test]
async fn empty_group_does_not_prove_quiescence_when_a_detached_writer_remains() {
    let dir = tempfile::tempdir().unwrap();
    let (mut tree, stdout, mut stderr) = started("detached", dir.path()).await;
    let mut stdout = BufReader::new(stdout);
    let evidence = drain_tree(&mut tree, &mut stdout, &mut stderr, None).await;
    fs::write(dir.path().join("release"), "release").unwrap();
    assert_eq!(
        evidence,
        StopEvidence::Unknown,
        "writer outliving the group is not stop evidence"
    );
    let mut out = Vec::new();
    time::timeout(Duration::from_secs(3), stdout.read_to_end(&mut out))
        .await
        .unwrap()
        .unwrap();
}

#[cfg(unix)]
#[test]
fn owner_cannot_execute_a_file_with_only_other_execute_permission() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("runtime");
    fs::write(&program, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o641)).unwrap();
    // Root can execute any regular file with at least one execute bit.
    if !rustix::process::geteuid().is_root() {
        assert_eq!(
            require_executable(program.as_os_str()).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
    fs::set_permissions(&program, fs::Permissions::from_mode(0o741)).unwrap();
    require_executable(program.as_os_str()).unwrap();
}
