use std::{env, fs, path::Path, process::Stdio};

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
    if mode == "leaf" {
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
    } else {
        let mut grandchild = fixture("leaf", dir);
        #[cfg(unix)]
        if mode == "detached" {
            use std::os::unix::process::CommandExt;
            grandchild.as_std_mut().process_group(0);
        }
        let mut child = grandchild.spawn().unwrap();
        child.wait().await.unwrap();
    }
}

async fn started(mode: &str, dir: &Path) -> (Tree, ChildStdout, ChildStderr) {
    let mut command = fixture(mode, dir);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut tree = Tree::spawn(command).unwrap();
    let (_, stdout, stderr) = tree.pipes();
    time::timeout(Duration::from_secs(6), async {
        while !dir.join("ready").exists() {
            time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    (tree, stdout, stderr)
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
