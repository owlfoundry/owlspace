use super::*;
use owlspace_cli::state::{StateHome, UpgradePhase, UpgradeState};
use semver::Version;

fn transaction(root: &Path) -> UpgradeTransaction {
    let executable = root.join(EXECUTABLE);
    fs::write(&executable, b"old binary").unwrap();
    let id = Uuid::new_v4();
    let staged = stage_dir(&executable, id).unwrap();
    fs::create_dir(&staged).unwrap();
    let candidate = staged.join(EXECUTABLE);
    fs::write(&candidate, b"new binary").unwrap();
    UpgradeTransaction {
        id,
        phase: UpgradePhase::Swapping,
        executable: executable.clone(),
        version: Version::new(2, 0, 0),
        previous_version: Version::new(1, 0, 0),
        installed_source: None,
        off_policy: false,
        old_sha256: image_hash(&executable).unwrap().unwrap(),
        new_sha256: image_hash(&candidate).unwrap().unwrap(),
        restart_service: false,
        daemon_generation: None,
    }
}

#[test]
fn verified_image_replaces_installed_binary_and_reenters_idempotently() {
    let scratch = tempfile::tempdir().unwrap();
    let tx = transaction(scratch.path());
    replace(&tx).unwrap();
    assert_eq!(fs::read(&tx.executable).unwrap(), b"new binary");
    assert!(!staged(&tx).unwrap().exists());
    replace(&tx).unwrap();
    #[cfg(windows)]
    assert_eq!(fs::read(backup(&tx).unwrap()).unwrap(), b"old binary");
}

#[test]
fn journal_is_versioned_and_writer_is_exclusive() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap();
    let home = StateHome::open(root.join("state")).unwrap();
    let tx = transaction(&root);
    let writer = home.lock_upgrade().unwrap();
    assert!(matches!(
        home.lock_upgrade(),
        Err(owlspace_cli::state::StateError::Locked)
    ));
    writer
        .save(&UpgradeState {
            interrupted_swap: Some(tx.clone()),
            ..UpgradeState::default()
        })
        .unwrap();
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("state/upgrade.json")).unwrap()).unwrap();
    assert_eq!(saved["schema_version"], 1);
    assert_eq!(saved["interrupted_swap"]["phase"], "swapping");
    assert_eq!(
        home.upgrade()
            .unwrap()
            .unwrap()
            .interrupted_swap
            .unwrap()
            .id,
        tx.id
    );
    drop(writer);
    assert!(home.lock_upgrade().is_ok());
    assert!(home.run_dir().join("upgrade.lock").is_file());
}

#[test]
fn invalid_staged_bytes_are_never_activated() {
    let scratch = tempfile::tempdir().unwrap();
    let tx = transaction(scratch.path());
    fs::write(staged(&tx).unwrap(), b"wrong image").unwrap();
    assert!(matches!(replace(&tx), Err(Error::Archive)));
    assert_eq!(fs::read(tx.executable).unwrap(), b"old binary");
}

#[cfg(windows)]
#[test]
fn interrupted_rename_aside_resumes_or_restores_the_verified_old_image() {
    for valid_candidate in [false, true] {
        let scratch = tempfile::tempdir().unwrap();
        let tx = transaction(scratch.path());
        fs::rename(&tx.executable, backup(&tx).unwrap()).unwrap();
        if !valid_candidate {
            fs::remove_file(staged(&tx).unwrap()).unwrap();
        }
        let result = replace(&tx);
        assert_eq!(result.is_ok(), valid_candidate);
        assert_eq!(
            fs::read(&tx.executable).unwrap(),
            if valid_candidate {
                b"new binary"
            } else {
                b"old binary"
            }
        );
    }
}

#[cfg(windows)]
#[test]
fn failed_second_rename_restores_the_original_image() {
    let scratch = tempfile::tempdir().unwrap();
    let tx = transaction(scratch.path());
    let old = backup(&tx).unwrap();
    fs::rename(&tx.executable, &old).unwrap();
    let result = promote_or_restore(&tx.executable, &old, || {
        Err(io::ErrorKind::PermissionDenied.into())
    });
    assert!(matches!(result, Err(Error::Io(_))));
    assert_eq!(fs::read(tx.executable).unwrap(), b"old binary");
    assert!(!old.exists());
}
