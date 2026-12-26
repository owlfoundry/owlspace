use super::*;
use owlspace_cli::state::UpgradeMode;
use tokio::net::TcpListener;

#[test]
fn launchd_worker_is_a_one_shot_with_literal_arguments() {
    let job = Uuid::new_v4();
    let label = job_name(job);
    let plist = crate::daemon_command::manifest::launchd_upgrade_plist(
        Path::new("/home/users/a&b/owlspace"),
        Path::new("/home/users/a b/<state>"),
        job,
        &label,
    )
    .unwrap_or_else(|error| panic!("{}", error.message));
    assert!(plist.contains(&format!("<key>Label</key><string>{label}</string>")));
    assert!(plist.contains(&format!("<string>/home/users/a&amp;b/owlspace</string><string>upgrade</string><string>--automatic</string><string>{job}</string><string>--state-root</string><string>/home/users/a b/&lt;state&gt;</string>")));
    assert!(plist.contains("<key>RunAtLoad</key><true/>"));
    assert!(!plist.contains("KeepAlive"));
}

#[tokio::test]
async fn no_upgrade_requests_without_profiles_or_with_policy_off() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap().join("state");
    let home = StateHome::open(root.clone()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mirror = format!("http://{}", listener.local_addr().unwrap());
    home.update_config(|config| {
        config.upgrade.base_url = Some(mirror);
        config.upgrade.mode = Some(UpgradeMode::Auto);
    })
    .unwrap();
    cycle(&home, true)
        .await
        .unwrap_or_else(|failure| panic!("{}", failure.message));
    assert!(!home.run_dir().join("upgrade.lock").exists());

    // The off gate must short-circuit even when profiles are present. A malformed
    // record makes an accidental profile or network check observable as failure.
    let alias = root.join("profiles/test");
    std::fs::create_dir(&alias).unwrap();
    std::fs::write(alias.join("profile.toml"), "bad state").unwrap();
    for mode in [None, Some(UpgradeMode::Off)] {
        home.update_config(|config| config.upgrade.mode = mode)
            .unwrap();
        cycle(&home, true)
            .await
            .unwrap_or_else(|failure| panic!("{}", failure.message));
    }
    assert!(!home.run_dir().join("upgrade.lock").exists());
    assert!(
        time::timeout(Duration::from_millis(30), listener.accept())
            .await
            .is_err()
    );
}
