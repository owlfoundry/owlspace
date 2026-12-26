use super::*;

fn update(version: &str) -> Update {
    Update {
        version: Version::parse(version).unwrap(),
        breaking: false,
        min_from: None,
    }
}

#[test]
fn automatic_policy_applies_only_to_a_new_stable_eligible_installation() {
    let current = Version::new(1, 0, 0);
    let stable = update("2.0.0");
    assert_eq!(
        effective_mode(Mode::Auto, true, &current, &stable),
        Mode::Auto
    );
    assert_eq!(
        effective_mode(Mode::Auto, false, &current, &stable),
        Mode::Notify
    );
    assert_eq!(
        effective_mode(Mode::Notify, true, &current, &stable),
        Mode::Notify
    );
    assert_eq!(
        effective_mode(Mode::Off, true, &current, &stable),
        Mode::Off
    );
    for release in [
        update("2.0.0-rc.1"),
        Update {
            breaking: true,
            ..stable.clone()
        },
        Update {
            min_from: Some(Version::new(1, 1, 0)),
            ..stable.clone()
        },
    ] {
        assert_eq!(
            effective_mode(Mode::Auto, true, &current, &release),
            Mode::Notify
        );
        assert!(!want_archive(
            &current,
            &release,
            Mode::Auto,
            true,
            true,
            false,
            None
        ));
    }
    assert!(!want_archive(
        &current,
        &update("1.0.0"),
        Mode::Auto,
        true,
        true,
        false,
        None
    ));
    assert!(!want_archive(
        &current,
        &update("0.8.0"),
        Mode::Auto,
        true,
        true,
        false,
        None
    ));
}

#[test]
fn breaker_defers_only_failed_version_and_manual_retry_still_checks_archive() {
    let current = Version::new(1, 0, 0);
    let failed = Version::new(2, 0, 0);
    let latest = update("2.0.0");
    let next = update("2.0.1");
    assert!(!want_archive(
        &current,
        &latest,
        Mode::Auto,
        true,
        true,
        false,
        Some(&failed)
    ));
    assert!(want_archive(
        &current,
        &next,
        Mode::Auto,
        true,
        true,
        false,
        Some(&failed)
    ));
    assert!(want_archive(
        &current,
        &latest,
        Mode::Off,
        false,
        false,
        false,
        Some(&failed)
    ));
    assert!(!want_archive(
        &current,
        &latest,
        Mode::Off,
        false,
        false,
        true,
        Some(&failed)
    ));
}

#[test]
fn recording_installed_source_changes_only_provenance() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap().join("state");
    let home = StateHome::open(root.clone()).unwrap();
    home.update_config(|config| config.upgrade.mode = Some(Mode::Off))
        .unwrap();
    let config = fs::read(root.join("config.toml")).unwrap();
    let tx = UpgradeTransaction {
        id: Uuid::new_v4(),
        phase: UpgradePhase::Swapping,
        executable: root.join("owlspace"),
        version: Version::new(2, 0, 0),
        previous_version: Version::new(1, 0, 0),
        installed_source: Some(Source::Github),
        off_policy: false,
        old_sha256: [1; 32],
        new_sha256: [2; 32],
        restart_service: true,
        daemon_generation: Some(Uuid::new_v4()),
    };
    let state = UpgradeState {
        available: Some(update("2.0.0")),
        failed_version: Some(Version::new(2, 0, 0)),
        interrupted_swap: Some(tx),
        ..UpgradeState::default()
    };
    home.lock_upgrade().unwrap().save(&state).unwrap();
    let mut expected = serde_json::to_value(state).unwrap();
    for (arg, source) in [
        (InstalledSourceArg::Cdn, "cdn"),
        (InstalledSourceArg::Github, "github"),
    ] {
        if let Err(failure) = record_installed_source(&home, arg) {
            panic!("could not record {source}: {}", failure.message);
        }
        expected["installed_source"] = json!(source);
        assert_eq!(
            serde_json::to_value(home.upgrade().unwrap().unwrap()).unwrap(),
            expected
        );
        assert_eq!(fs::read(root.join("config.toml")).unwrap(), config);
    }
}

#[cfg(unix)]
#[test]
fn symlinked_standalone_path_cannot_schedule_automatic_replacement_of_external_binary() {
    use std::os::unix::fs::symlink;

    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap();
    let custom = root.join("custom/owlspace");
    let default = root.join(".local/bin/owlspace");
    fs::create_dir_all(custom.parent().unwrap()).unwrap();
    fs::create_dir_all(default.parent().unwrap()).unwrap();
    fs::write(&custom, b"external executable").unwrap();
    symlink(&custom, &default).unwrap();
    assert_eq!(default.canonicalize().unwrap(), custom);

    let installation = daemon_command::installation(&custom, &default);
    assert_eq!(installation, Installation::Unknown);
    let eligible = installation == Installation::Standalone;
    let current = Version::new(1, 0, 0);
    let release = update("2.0.0");
    assert_eq!(
        effective_mode(Mode::Auto, eligible, &current, &release),
        Mode::Notify
    );
    assert!(!want_archive(
        &current,
        &release,
        Mode::Auto,
        true,
        eligible,
        false,
        None
    ));
    assert_eq!(fs::read(&custom).unwrap(), b"external executable");
    assert!(fs::symlink_metadata(&default).unwrap().is_symlink());
}
