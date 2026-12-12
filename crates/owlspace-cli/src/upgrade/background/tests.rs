use super::*;
use owlspace_cli::state::UpgradeMode;
use tokio::net::TcpListener;

#[tokio::test]
async fn no_upgrade_requests_without_profiles_or_with_policy_off() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap().join("state");
    let home = StateHome::open(root.clone()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mirror = format!("http://{}", listener.local_addr().unwrap());
    home.update_config(|config| config.upgrade.base_url = Some(mirror))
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
    home.update_config(|config| config.upgrade.mode = UpgradeMode::Off)
        .unwrap();
    cycle(&home, true)
        .await
        .unwrap_or_else(|failure| panic!("{}", failure.message));
    assert!(!home.run_dir().join("upgrade.lock").exists());
    assert!(
        time::timeout(Duration::from_millis(30), listener.accept())
            .await
            .is_err()
    );
}
