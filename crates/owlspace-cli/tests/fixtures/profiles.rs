use std::{
    fs,
    io::Write as _,
    os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _},
};

use owlspace_cli::state::{CredentialIdentity, Secret, StateHome};
use uuid::Uuid;

pub fn seed(home: &StateHome, alias: &str, origin: &str, org: Uuid, machine: Uuid) -> Uuid {
    let profile_dir = home
        .run_dir()
        .parent()
        .unwrap()
        .join("profiles")
        .join(alias);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&profile_dir)
        .unwrap();
    let installation = Uuid::new_v4();
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(profile_dir.join("profile.toml"))
        .unwrap();
    writeln!(
        file,
        r#"schema_version = 1
origin = "{origin}"
organization_id = "{org}"
machine_id = "{machine}"
installation_id = "{installation}"
kind = "local_daemon"
name = "CLI test fixture"
credential_backend = "file""#
    )
    .unwrap();
    let profile = home.profile(&alias.parse().unwrap()).unwrap();
    let identity = profile.profile().unwrap();
    profile
        .credentials_for(&identity)
        .put(
            CredentialIdentity::Machine,
            Secret::new("owls_machine_cli_fixture".into()),
        )
        .unwrap();
    installation
}
