use std::{
    cell::Cell,
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    thread,
};

use owlspace_types::{
    dispatch::{DeliveryClaimFence, DeliveryOutcome},
    fleet::{
        AgentRuntimeConfig, MachineBinding, MachineBindingAgent, MachineBindingSnapshot,
        RuntimeConfigSource,
    },
};
use serde_json::json;

use super::*;

const ORG: Uuid = Uuid::from_u128(1);
const MACHINE: Uuid = Uuid::from_u128(2);
const INSTALLATION: Uuid = Uuid::from_u128(3);
const WORKSPACE: Uuid = Uuid::from_u128(4);
const AGENT: Uuid = Uuid::from_u128(5);

fn home() -> (tempfile::TempDir, StateHome) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("state");
    let home = StateHome::open(root).unwrap();
    (temp, home)
}

thread_local! {
    pub(super) static ACCOUNT_DEFAULT_LOOKUPS: Cell<usize> = const { Cell::new(0) };
}

#[test]
fn rejected_native_home_releases_capacity_without_removing_credentials() {
    use owlspace_types::runtime_accounts::{RuntimeAccountReportReceipt, RuntimeLoginProvider};

    let (_temp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    state.set_runtime_accounts(true).unwrap();
    let slots: Vec<_> = (0..32).map(|_| Uuid::new_v4()).collect();
    for &slot in &slots {
        let staging = state.create_account_staging().unwrap();
        fs::write(staging.path().join("account/fixture-auth"), "test-only").unwrap();
        state
            .prepare_runtime_account(
                slot,
                RuntimeLoginProvider::Codex,
                &staging,
                "fixture-account".into(),
            )
            .unwrap()
            .publish()
            .unwrap();
    }
    let rejected = slots[0];
    let confirmed = slots[1];
    let abandoned = state.runtime_account(rejected).unwrap().home;
    assert!(state.create_account_staging().is_err());
    state
        .apply_runtime_account_receipt(&slots, &[], RuntimeAccountReportReceipt::default())
        .unwrap();
    assert!(state.create_account_staging().is_err());
    state
        .apply_runtime_account_receipt(
            &slots,
            &[],
            RuntimeAccountReportReceipt {
                confirmed_slots: vec![confirmed],
                rejected_slots: vec![rejected],
                unregistered_slots: Vec::new(),
            },
        )
        .unwrap();
    assert!(state.runtime_account(rejected).is_err());
    assert_eq!(
        fs::read_to_string(abandoned.join("fixture-auth")).unwrap(),
        "test-only"
    );
    assert!(state.create_account_staging().is_ok());
    assert!(
        state
            .runtime_account_slots()
            .unwrap()
            .contains(&(confirmed, false))
    );
    assert!(
        state
            .runtime_account_slots()
            .unwrap()
            .contains(&(slots[2], true))
    );
}

#[test]
fn explicit_state_reads_do_not_resolve_the_os_account_default() {
    let before = ACCOUNT_DEFAULT_LOOKUPS.with(Cell::get);
    let (_temp, opened) = home();
    opened.config().unwrap();
    let read_only = StateHome::read_only(opened.root().to_owned()).unwrap();
    read_only.config().unwrap();
    assert_eq!(ACCOUNT_DEFAULT_LOOKUPS.with(Cell::get), before);
}

#[test]
fn explicit_state_root_classifies_against_the_account_default_not_discovery_environment() {
    let (temp, explicit) = home();
    assert_eq!(explicit.origin, HomeOrigin::Explicit);
    #[cfg(unix)]
    let default = {
        let alias = temp.path().join("account-default");
        std::os::unix::fs::symlink(explicit.root(), &alias).unwrap();
        alias
    };
    #[cfg(windows)]
    let default = temp.path().join("state");
    assert!(explicit.needs_account_lock(|| Ok(default)).unwrap());
    assert!(matches!(
        explicit.needs_account_lock(|| Err(StateError::HomeUnavailable)),
        Err(StateError::HomeUnavailable)
    ));
}

#[test]
fn service_roots_keep_the_account_scope_and_record_it_for_explicit_reopens() {
    let (_temp, isolated) = home();
    let root = isolated.root().to_owned();
    let managed = StateHome::open_service_root(root.clone()).unwrap();
    let unavailable = || Err(StateError::HomeUnavailable);
    assert!(managed.needs_account_lock(unavailable).unwrap());
    // Task Scheduler has no standalone service manifest path to store.
    managed.record_service_registration(None).unwrap();
    assert_eq!(managed.service_manifest().unwrap(), None);
    for registered in [
        &isolated,
        &StateHome::open(root.clone()).unwrap(),
        &StateHome::read_only(root).unwrap(),
    ] {
        assert!(registered.needs_account_lock(unavailable).unwrap());
    }
    managed.clear_service_registration().unwrap();
    assert!(
        !isolated
            .needs_account_lock(|| Ok(managed.root().with_file_name("not-default")))
            .unwrap()
    );
}

#[test]
fn upgrade_replacement_is_exclusive_for_the_target_across_explicit_state_roots() {
    let (scratch, first_home) = home();
    let (_second, second_home) = home();
    let directory = scratch.path().canonicalize().unwrap();
    let target = directory.join("owlspace");
    let other = directory.join("other");
    fs::write(&target, b"binary").unwrap();
    fs::write(&other, b"binary").unwrap();
    let first = first_home.lock_upgrade().unwrap();
    let second = second_home.lock_upgrade().unwrap();
    let replacement = first.lock_replacement(&target).unwrap();
    assert!(matches!(
        second.lock_replacement(&target),
        Err(StateError::Locked)
    ));
    let _different_installation = second.lock_replacement(&other).unwrap();
    // A Windows swap may have moved the old binary aside before recovery starts.
    fs::rename(&target, directory.join("owlspace.old")).unwrap();
    assert!(matches!(
        second.lock_replacement(&target),
        Err(StateError::Locked)
    ));
    drop(replacement);
    assert!(second.lock_replacement(&target).is_ok());
}

fn profile_value(backend: CredentialBackend) -> Profile {
    Profile {
        origin: "https://example.com/".into(),
        organization_id: ORG,
        machine_id: MACHINE,
        installation_id: INSTALLATION,
        kind: MachineKind::LocalDaemon,
        name: "Local test".into(),
        credential_backend: backend,
    }
}

pub(crate) fn write_profile(home: &StateHome, backend: CredentialBackend) -> ProfileState {
    let alias = "test-profile".parse().unwrap();
    let state = home.profile_path(&alias);
    storage::private_dir(&state.dir).unwrap();
    storage::save(
        &state.dir.join("profile.toml"),
        Format::Toml,
        &profile_value(backend),
        false,
    )
    .unwrap();
    home.profile(&alias).unwrap()
}

pub(crate) fn testing_credentials(root: PathBuf) -> CredentialStore {
    let home = StateHome::open(root).unwrap();
    write_profile(&home, CredentialBackend::File)
        .credentials()
        .unwrap()
}

#[test]
fn alias_rejects_paths_device_names_and_casefold_collisions() {
    for alias in [
        "",
        "x/../../a",
        "x\\y",
        "x:y",
        "..",
        ".",
        "a.",
        "a ",
        "Com1",
        "con",
        "nul",
        "aux",
        "prn",
        "com9",
        "lpt1",
        "lpt9",
        "ä",
        &"x".repeat(65),
    ] {
        assert!(
            matches!(alias.parse::<ProfileAlias>(), Err(StateError::InvalidAlias)),
            "{alias}"
        );
    }
    for alias in ["com0", "lpt10", "hello_world-42", "a"] {
        assert!(alias.parse::<ProfileAlias>().is_ok());
    }
    let (_temp, home) = home();
    fs::create_dir(home.root.join("profiles").join("My-Profile")).unwrap();
    assert!(matches!(
        home.check_alias(&"my-profile".parse().unwrap()),
        Err(StateError::AliasCollision)
    ));
}

#[cfg(unix)]
#[test]
fn verifies_each_path_component_and_rejects_links_or_public_permissions() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let (temp, home) = home();
    let root = temp.path().canonicalize().unwrap();
    let alias = "a".parse().unwrap();
    symlink(&home.root, root.join("link")).unwrap();
    assert!(matches!(
        StateHome::open(root.join("link/deep")),
        Err(StateError::UnsafePath)
    ));
    let dir_link = home.profile_path(&alias).dir;
    symlink(&home.root, dir_link).unwrap();
    assert!(matches!(home.profile(&alias), Err(StateError::UnsafePath)));
    let path = home.root.join("config.toml");
    symlink(&path, home.root.join("upgrade.json")).unwrap();
    assert!(matches!(home.upgrade(), Err(StateError::UnsafePath)));
    home.update_config(|config| config.active_profile = Some("test".into()))
        .unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(&home.root).unwrap().permissions().mode() & 0o777,
        0o700
    );
    fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(home.config(), Err(StateError::PrivatePermissions)));
}

#[test]
fn file_lock_distinguishes_contention_and_io_and_never_unlinks() {
    let (_temp, home) = home();
    let path = home.root.join(".state.lock");
    let lock = home.lock().unwrap();
    assert!(matches!(home.try_lock(), Err(StateError::Locked)));
    drop(lock);
    assert!(path.is_file());
    assert!(home.lock().is_ok());
    assert!(matches!(
        storage::lock(&home.root.join("missing-dir/lock")),
        Err(StateError::Io(io::ErrorKind::NotFound) | StateError::UnsafePath)
    ));
}

#[test]
fn atomic_state_updates_schema_and_refuses_future_versions() {
    let (_temp, home) = home();
    let path = home.root.join("config.toml");
    home.update_config(|config| config.active_profile = Some("first".into()))
        .unwrap();
    home.update_config(|config| config.active_profile = Some("second".into()))
        .unwrap();
    assert_eq!(
        home.config().unwrap().active_profile.as_deref(),
        Some("second")
    );
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .starts_with("schema_version = 1")
    );
    assert!(matches!(
        storage::write(&path, b"versionless", false),
        Err(StateError::AlreadyExists)
    ));
    let future = b"schema_version = 9\nnew_data = 'preserve me'\n";
    storage::write(&path, future, true).unwrap();
    assert!(matches!(
        home.update_config(|_| panic!("future state must not reach update")),
        Err(StateError::FutureSchema { version: 9 })
    ));
    assert_eq!(fs::read(path).unwrap(), future);
    storage::write(
        &home.root.join("upgrade.json"),
        br#"{"schema_version":10,"new_data":true}"#,
        true,
    )
    .unwrap();
    assert!(matches!(
        home.upgrade(),
        Err(StateError::FutureSchema { version: 10 })
    ));
}

#[test]
fn credential_backends_and_profile_key_dimensions_are_persisted() {
    let (_temp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    let credentials = state.credentials().unwrap();
    let agent = CredentialIdentity::Agent {
        workspace_id: WORKSPACE,
        agent_id: AGENT,
    };
    credentials
        .put(agent, Secret::new("opaque-example".into()))
        .unwrap();
    let loaded = StateHome::open(home.root)
        .unwrap()
        .profile(&"test-profile".parse().unwrap())
        .unwrap()
        .credentials()
        .unwrap();
    assert_eq!(loaded.backend(), CredentialBackend::File);
    assert_eq!(loaded.get(agent).unwrap().expose(), "opaque-example");
    assert_eq!(
        format!("{:?}", loaded.get(agent).unwrap()),
        "Secret([REDACTED])"
    );
    assert!(matches!(
        loaded.get(CredentialIdentity::Machine),
        Err(StateError::CredentialMissing)
    ));
    let pat = CredentialIdentity::Pat {
        workspace_id: WORKSPACE,
        pat_id: AGENT,
    };
    let other_workspace = CredentialIdentity::Agent {
        workspace_id: ORG,
        agent_id: AGENT,
    };
    assert_ne!(loaded.key(agent), loaded.key(pat));
    assert_ne!(loaded.key(agent), loaded.key(other_workspace));
    let mut other = state.profile().unwrap();
    other.installation_id = ORG;
    assert_ne!(
        loaded.key(agent),
        CredentialStore::with_profile(&state, &other).key(agent)
    );
}

#[test]
fn credential_lookup_cannot_cross_deployments_after_alias_reuse() {
    use owlspace_types::auth::{PatMetadata, PatScope, PatSurface, PatWorkspace};

    let (_temp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    let alias = "test-profile".parse().unwrap();
    let original = state.profile().unwrap();
    let machine = CredentialIdentity::Machine;
    let agent = CredentialIdentity::Agent {
        workspace_id: WORKSPACE,
        agent_id: AGENT,
    };
    state
        .credentials_for(&original)
        .put(machine, Secret::new("original-machine".into()))
        .unwrap();
    home.remove_profile(&alias, original.installation_id, false)
        .unwrap();

    let replacement = Profile {
        origin: "https://another.example/".into(),
        machine_id: Uuid::new_v4(),
        installation_id: Uuid::new_v4(),
        ..original.clone()
    };
    storage::save(
        &state.dir.join("profile.toml"),
        Format::Toml,
        &replacement,
        false,
    )
    .unwrap();
    let replacement_store = state.credentials().unwrap();
    replacement_store
        .put(machine, Secret::new("replacement-machine".into()))
        .unwrap();
    replacement_store
        .put(agent, Secret::new("replacement-agent".into()))
        .unwrap();
    state
        .save_pat(
            replacement.installation_id,
            StoredPat {
                metadata: PatMetadata {
                    id: Uuid::new_v4(),
                    organization_id: ORG,
                    workspaces: vec![PatWorkspace {
                        workspace_id: WORKSPACE,
                        scope: PatScope::Read,
                    }],
                    label: "Replacement PAT".into(),
                    surface: PatSurface::All,
                    expires_at: None,
                    setup_id: None,
                },
                backend: CredentialBackend::File,
            },
            Secret::new("replacement-pat".into()),
        )
        .unwrap();
    let pat = state.pats().unwrap().pop().unwrap();
    assert_eq!(
        state.pat_secret(&replacement, &pat).unwrap().expose(),
        "replacement-pat"
    );

    // The old endpoint still uses the old identity, even if the replacement has matching scopes.
    let original_store = state.credentials_for(&original);
    assert_eq!(original.origin(), "https://example.com/");
    for identity in [machine, agent] {
        assert!(matches!(
            original_store.get(identity),
            Err(StateError::CredentialMissing)
        ));
    }
    assert!(matches!(
        state.pat_secret(&original, &pat),
        Err(StateError::CredentialMissing)
    ));
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[test]
fn auto_selects_private_files_without_falling_back_on_os_reads() {
    let (_temp, home) = home();
    let state = write_profile(&home, CredentialBackend::Os);
    assert!(matches!(
        CredentialStore::select(&state, CredentialStoreMode::Os),
        Err(StateError::CredentialStoreUnavailable)
    ));
    assert!(!state.dir.join("credentials").exists());
    assert_eq!(
        CredentialStore::select(&state, CredentialStoreMode::Auto).unwrap(),
        CredentialBackend::File
    );
    CredentialStore::with_profile(&state, &profile_value(CredentialBackend::File))
        .put(
            CredentialIdentity::Machine,
            Secret::new("file value".into()),
        )
        .unwrap();
    let os = state.credentials().unwrap();
    assert_eq!(os.backend(), CredentialBackend::Os);
    assert!(matches!(
        os.get(CredentialIdentity::Machine),
        Err(StateError::CredentialStoreUnavailable)
    ));
}

fn binding_snapshot(version: i64, model: &str) -> MachineBindingSnapshot {
    MachineBindingSnapshot {
        runtime_option_catalog_request: None,
        organization_id: ORG,
        machine_id: MACHINE,
        binding_version: version,
        bindings: vec![MachineBinding {
            workspace_id: WORKSPACE,
            workspace_name: "Test".into(),
            default_agent_id: Some(AGENT),
            agents: vec![MachineBindingAgent {
                auto_connect_request_id: None,
                auto_connect_expires_at: None,
                auto_connect_harness: None,
                agent_id: AGENT,
                name: "Test Agent".into(),
                desired_runtime_account: None,
                runtime_account_policy_revision: None,
                runtime_account_generation: 0,
                runtime_account_eligible: true,
                desired_runtime_config: Some(owlspace_types::fleet::AgentRuntimeConfig {
                    model: Some(model.into()),
                    max_concurrent_turns: Some(2),
                    acp_config_options: [("fast".into(), "on".into())].into(),
                    ..Default::default()
                }),
            }],
        }],
    }
}

#[test]
fn runtime_config_export_is_fenced_to_the_selected_installation() {
    let (_temp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    let alias = "test-profile".parse().unwrap();
    home.remove_profile(&alias, INSTALLATION, true).unwrap();
    assert!(matches!(
        state.export_local_agents_pinned(INSTALLATION, true),
        Err(StateError::ProfileMissing)
    ));
    let mut replacement = profile_value(CredentialBackend::File);
    replacement.installation_id = Uuid::new_v4();
    storage::save(
        &state.dir.join("profile.toml"),
        Format::Toml,
        &replacement,
        false,
    )
    .unwrap();
    assert!(matches!(
        state.export_local_agents_pinned(INSTALLATION, true),
        Err(StateError::InvalidState)
    ));
    assert!(state.local_agents().unwrap().is_none());
}

#[test]
fn legacy_local_and_synced_runtime_configs_ignore_only_the_retired_directory_mode() {
    let (_temp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    let key = AgentKey {
        workspace_id: WORKSPACE,
        agent_id: AGENT,
    };
    let mut config = json!({ "harness": "codex", "workspace_directory_mode": "isolated" });
    let local = state.dir.join("agents.local.toml");
    let synced = state.dir.join("agents.synced.toml");
    let write = |config: &serde_json::Value| {
        let mut document =
            json!({ "workspaces": { (WORKSPACE.to_string()): { (AGENT.to_string()): config } } });
        storage::save(&local, Format::Toml, &document, true).unwrap();
        document["binding_version"] = json!(7);
        storage::save(&synced, Format::Toml, &document, true).unwrap();
    };
    write(&config);
    assert_eq!(
        state
            .local_agents()
            .unwrap()
            .unwrap()
            .get(key)
            .unwrap()
            .harness
            .as_deref(),
        Some("codex")
    );
    let cached = state.synced_agents().unwrap().unwrap();
    assert_eq!(cached.binding_version, 7);
    assert_eq!(
        cached.configs.get(key).unwrap().harness.as_deref(),
        Some("codex")
    );
    config["unknown_future_key"] = json!(true);
    write(&config);
    assert!(matches!(
        state.local_agents(),
        Err(StateError::InvalidState)
    ));
    assert!(matches!(
        state.synced_agents(),
        Err(StateError::InvalidState)
    ));
}

#[test]
fn runtime_config_is_fieldwise_and_sync_never_touches_local_overrides() {
    let (_temp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    assert!(state.sync_agents(&binding_snapshot(2, "remote")).unwrap());
    assert!(!state.sync_agents(&binding_snapshot(1, "stale")).unwrap());
    state.export_local_agents(false).unwrap();
    assert!(matches!(
        state.export_local_agents(false),
        Err(StateError::AlreadyExists)
    ));
    let key = AgentKey {
        workspace_id: WORKSPACE,
        agent_id: AGENT,
    };
    let mut local = AgentConfigs::default();
    local.workspaces.entry(WORKSPACE).or_default().insert(
        AGENT,
        AgentRuntimeConfig {
            harness: Some("preferred".into()),
            ..Default::default()
        },
    );
    let path = state.dir.join("agents.local.toml");
    storage::save(&path, Format::Toml, &local, true).unwrap();
    let owned = fs::read(&path).unwrap();
    assert!(
        state
            .sync_agents(&binding_snapshot(3, "updated-remote"))
            .unwrap()
    );
    assert_eq!(fs::read(&path).unwrap(), owned);
    let detected = AgentRuntimeConfig {
        channel: Some("detected".into()),
        model: Some("detected-model".into()),
        ..Default::default()
    };
    let effective = state.effective_runtime(key, &detected).unwrap();
    assert_eq!(effective.source, RuntimeConfigSource::LocalOverride);
    assert_eq!(effective.config.harness.as_deref(), Some("preferred"));
    assert_eq!(effective.config.channel.as_deref(), Some("detected"));
    assert_eq!(effective.config.model.as_deref(), Some("updated-remote"));
    assert_eq!(effective.config.max_concurrent_turns, Some(2));
    let empty = AgentRuntimeConfig::default();
    assert_eq!(
        merge_runtime_config(Some(&empty), Some(&empty), &detected).source,
        RuntimeConfigSource::AutoDetected
    );
    assert_eq!(
        merge_runtime_config(None, Some(&detected), &empty).source,
        RuntimeConfigSource::RemoteDesired
    );
}

#[test]
fn ledger_preserves_attempt_generation_and_current_carrier() {
    let (_temp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    let one = AttemptKey {
        workspace_id: WORKSPACE,
        delivery_id: MACHINE,
        attempt_generation: 1,
    };
    let two = AttemptKey {
        attempt_generation: 2,
        ..one
    };
    let receipt = || Attempt::receipt(AGENT, "2026-12-12T20:00:00Z".into());
    let fence = |attempt_generation, carrier_epoch| DeliveryClaimFence {
        attempt_generation,
        claim_generation: INSTALLATION,
        carrier_epoch,
    };
    let outcome = PendingOutcome {
        operation_id: ORG,
        outcome: DeliveryOutcome::Failed,
        failure_reason: Some(
            owlspace_types::dispatch::DeliveryFailureReason::AcpNativeAgentRequired,
        ),
    };
    state
        .update_ledger(|ledger| {
            assert!(ledger.record_receipt(one, receipt())?);
            assert!(!ledger.record_receipt(one, receipt())?);
            assert!(ledger.attempt(two).is_none());
            assert!(matches!(
                ledger.record_receipt(two, receipt()),
                Err(StateError::AttemptMismatch)
            ));
            ledger.record_claim(one, fence(1, 10), None)?;
            ledger.record_invocation(one, &fence(1, 10), AGENT)?;
            ledger.queue_outcome(one, &fence(1, 10), outcome)?;
            ledger.record_claim(one, fence(1, 11), None)?;
            assert_eq!(
                ledger.attempt(one).unwrap().pending_outcome(),
                Some(outcome)
            );
            assert!(matches!(
                ledger.record_claim(one, fence(1, 10), None),
                Err(StateError::AttemptMismatch)
            ));
            ledger.queue_outcome(one, &fence(1, 11), outcome)?;
            Ok(())
        })
        .unwrap();
    let ledger = state.ledger().unwrap();
    assert_eq!(
        ledger.attempt(one).unwrap().fence().unwrap().carrier_epoch,
        11
    );
    assert_eq!(
        ledger.attempt(one).unwrap().pending_outcome(),
        Some(outcome)
    );
    assert!(ledger.attempt(two).is_none());
    state
        .update_ledger(|ledger| {
            ledger.settle(one)?;
            assert!(ledger.record_receipt(two, receipt())?);
            assert!(matches!(
                ledger.record_claim(two, fence(1, 11), None),
                Err(StateError::AttemptMismatch)
            ));
            ledger.record_claim(two, fence(2, 11), None)?;
            assert_eq!(ledger.invocation(two).unwrap().attempt_generation, 1);
            assert!(matches!(
                ledger.record_invocation(two, &fence(2, 11), AGENT),
                Err(StateError::AttemptMismatch)
            ));
            Ok(())
        })
        .unwrap();
}

fn read_mock_request(socket: &mut TcpStream) -> (String, serde_json::Value) {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        socket.read_exact(&mut byte).unwrap();
        head.extend_from_slice(&byte);
    }
    let head = String::from_utf8(head).unwrap();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .unwrap()
        .parse::<usize>()
        .unwrap();
    let mut bytes = vec![0; length];
    socket.read_exact(&mut bytes).unwrap();
    (
        head.lines().next().unwrap().to_owned(),
        serde_json::from_slice(&bytes).unwrap(),
    )
}

#[tokio::test]
async fn enrollment_unknown_commit_preserves_identity_and_recovers_existing_secret() {
    let (_temp, home) = home();
    let alias = "recovery".parse().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let journal = home.profile_path(&alias).dir.join("enrollment.json");
    let observed = journal.clone();
    let server = thread::spawn(move || {
        let (mut inspect, _) = listener.accept().unwrap();
        let (route, _) = read_mock_request(&mut inspect);
        assert_eq!(route, "POST /api/machine/enrollments/inspect HTTP/1.1");
        let body = json!({"organization_id":ORG,"kind":"local_daemon","workspace_ids":[WORKSPACE],"recovery_machine_id":null}).to_string();
        write!(
            inspect,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let (mut redeem, _) = listener.accept().unwrap();
        let (route, submitted) = read_mock_request(&mut redeem);
        assert_eq!(route, "POST /api/machine/enrollments/redeem HTTP/1.1");
        let journal = fs::read_to_string(observed).unwrap();
        assert!(!journal.contains("enrollment-code"));
        let saved: serde_json::Value = serde_json::from_str(&journal).unwrap();
        assert_eq!(saved["intended"]["machine_id"], submitted["machine_id"]);
        assert_eq!(
            saved["intended"]["installation_id"],
            submitted["installation_id"]
        );
    });
    let options = EnrollmentOptions {
        alias: &alias,
        automatic_alias: false,
        origin: &origin,
        organization_id: Some(ORG),
        name: "Test",
        backend: CredentialStoreMode::File,
        recovery_machine_id: None,
    };
    let secret = Secret::new("enrollment-code".into());
    let Err(StateError::EnrollmentUncertain { machine_id }) = home.enroll(&options, &secret).await
    else {
        panic!("lost result must preserve pending enrollment");
    };
    server.join().unwrap();
    assert!(
        matches!(home.enroll(&options, &secret).await, Err(StateError::EnrollmentUncertain { machine_id: id }) if id == machine_id)
    );
    let recovery = EnrollmentOptions {
        recovery_machine_id: Some(machine_id),
        ..options
    };
    assert!(
        matches!(home.enroll(&recovery, &secret).await, Err(StateError::EnrollmentUncertain { machine_id: id }) if id == machine_id)
    );
    assert!(
        matches!(home.recover_enrollment(&alias), Err(StateError::EnrollmentUncertain { machine_id: id }) if id == machine_id)
    );
    let state = home.profile_path(&alias);
    let payload: serde_json::Value = storage::load(&journal, Format::Json).unwrap().unwrap();
    let profile: Profile = serde_json::from_value(payload["intended"].clone()).unwrap();
    {
        // Simulate interruption after redemption persisted the credential but before activation.
        let _lock = state.lock().unwrap();
        CredentialStore::with_profile(&state, &profile)
            .put_locked(
                CredentialIdentity::Machine,
                Secret::new("machine-credential".into()),
            )
            .unwrap();
    }
    assert!(matches!(
        home.discard_uncommitted_enrollment(&alias, machine_id),
        Err(StateError::EnrollmentUncertain { .. })
    ));
    let recovered = home.recover_enrollment(&alias).unwrap();
    assert_eq!(recovered.profile().unwrap().machine_id, machine_id);
    assert_eq!(
        recovered
            .credentials()
            .unwrap()
            .get(CredentialIdentity::Machine)
            .unwrap()
            .expose(),
        "machine-credential"
    );
    assert!(!journal.exists());
}

fn seed_pending_enrollment(home: &StateHome, origin: &str) -> ProfileAlias {
    use sha2::{Digest, Sha256};

    let alias = "pending".parse().unwrap();
    let state = home.profile_path(&alias);
    storage::private_dir(&state.dir).unwrap();
    let intended = Profile {
        origin: origin.into(),
        ..profile_value(CredentialBackend::File)
    };
    let prior = hex::encode(Sha256::digest(b"attempted-code"));
    storage::save(
        &state.dir.join("enrollment.json"),
        Format::Json,
        &json!({"intended":intended,"attempted_codes":[prior]}),
        false,
    )
    .unwrap();
    alias
}

fn mock_enrollment_reply(socket: &mut TcpStream, body: &serde_json::Value) {
    let payload = body.to_string();
    write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    )
    .unwrap();
}

#[tokio::test]
async fn enrollment_replacement_checks_pinned_organization_and_machine() {
    let (_temp, home) = home();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}/", listener.local_addr().unwrap());
    let alias = seed_pending_enrollment(&home, &origin);
    let pending = home.pending_enrollment_profile(&alias).unwrap();
    let options = EnrollmentOptions {
        alias: &alias,
        automatic_alias: false,
        origin: &origin,
        organization_id: Some(pending.organization_id),
        name: &pending.name,
        backend: CredentialStoreMode::Auto,
        recovery_machine_id: Some(pending.machine_id),
    };
    assert!(
        matches!(home.enroll(&options, &Secret::new("attempted-code".into())).await, Err(StateError::EnrollmentUncertain { machine_id }) if machine_id == MACHINE)
    );
    let server = thread::spawn(move || {
        for (organization, machine) in [(WORKSPACE, MACHINE), (ORG, AGENT), (ORG, MACHINE)] {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let (route, _) = read_mock_request(&mut socket);
            assert_eq!(route, "POST /api/machine/enrollments/inspect HTTP/1.1");
            mock_enrollment_reply(
                &mut socket,
                &json!({"organization_id":organization,"kind":"local_daemon","workspace_ids":[WORKSPACE],"recovery_machine_id":machine}),
            );
        }
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let (route, request) = read_mock_request(&mut socket);
        assert_eq!(route, "POST /api/machine/enrollments/redeem HTTP/1.1");
        assert_eq!(request["organization_id"], ORG.to_string());
        assert_eq!(request["machine_id"], MACHINE.to_string());
        assert_eq!(request["installation_id"], INSTALLATION.to_string());
        mock_enrollment_reply(
            &mut socket,
            &json!({"organization_id":ORG,"machine_id":MACHINE,"credential":"replacement-machine"}),
        );
    });
    for code in ["wrong-organization", "wrong-machine"] {
        assert!(matches!(
            home.enroll(&options, &Secret::new(code.into())).await,
            Err(StateError::EnrollmentMismatch)
        ));
    }
    let state = home
        .enroll(&options, &Secret::new("fresh-replacement".into()))
        .await
        .unwrap();
    server.join().unwrap();
    assert_eq!(state.profile().unwrap().installation_id, INSTALLATION);
    assert_eq!(
        state
            .credentials()
            .unwrap()
            .get(CredentialIdentity::Machine)
            .unwrap()
            .expose(),
        "replacement-machine"
    );
    assert!(matches!(
        home.pending_enrollment_profile(&alias),
        Err(StateError::ProfileMissing)
    ));
}

#[test]
fn discard_uncommitted_enrollment_checks_the_pending_machine() {
    let (_temp, home) = home();
    let alias = seed_pending_enrollment(&home, "https://example.com/");
    assert!(matches!(
        home.discard_uncommitted_enrollment(&alias, AGENT),
        Err(StateError::EnrollmentMismatch)
    ));
    assert_eq!(
        home.pending_enrollment_profile(&alias).unwrap().machine_id,
        MACHINE
    );
    home.discard_uncommitted_enrollment(&alias, MACHINE)
        .unwrap();
    assert!(matches!(
        home.pending_enrollment_profile(&alias),
        Err(StateError::ProfileMissing)
    ));
}

#[test]
fn profile_removal_only_completes_under_the_current_drain_operation() {
    let (_temp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    let alias = "test-profile".parse().unwrap();
    let first = Uuid::new_v4();
    let next = Uuid::new_v4();
    state.mark_drained(INSTALLATION, first, true).unwrap();
    state.mark_drained(INSTALLATION, next, true).unwrap();
    assert!(matches!(
        state.mark_drained(INSTALLATION, first, false),
        Err(StateError::InvalidState)
    ));
    assert!(matches!(
        home.remove_drained_profile(&alias, INSTALLATION, first, false),
        Err(StateError::InvalidState)
    ));
    assert_eq!(state.drain_owner(INSTALLATION).unwrap(), Some(next));
    home.remove_drained_profile(&alias, INSTALLATION, next, false)
        .unwrap();
    assert!(matches!(
        home.profile(&alias),
        Err(StateError::ProfileMissing)
    ));
    assert_eq!(state.drain_owner(INSTALLATION).unwrap(), None);
}

#[tokio::test]
async fn graceful_daemon_stop_preserves_a_receipt_without_a_claim() {
    use crate::daemon::{
        StopDisposition,
        ipc::{self, Request, Response},
    };

    let (_temp, home) = home();
    let profile = write_profile(&home, CredentialBackend::File);
    let key = AttemptKey {
        workspace_id: WORKSPACE,
        delivery_id: Uuid::new_v4(),
        attempt_generation: 1,
    };
    profile
        .update_ledger(|ledger| {
            ledger.record_receipt(
                key,
                Attempt::receipt(AGENT, "2030-01-01T00:00:00Z".to_owned()),
            )
        })
        .unwrap();
    let (running, _) = ipc::start_test_daemon(&home, false).await;
    assert!(matches!(
        ipc::call(&home, &Request::Stop {}).await.unwrap(),
        Some(Response::Stopped {
            disposition: StopDisposition::Drained
        })
    ));
    running.await.unwrap().unwrap();
    assert!(
        profile
            .ledger()
            .unwrap()
            .attempt(key)
            .is_some_and(|attempt| !attempt.is_settled())
    );
}

#[tokio::test]
async fn upgrade_stop_defers_active_claim_but_preserves_pending_receipts() {
    use crate::daemon::ipc::{self, Request, Response};

    let (_tmp, home) = home();
    let profile = write_profile(&home, CredentialBackend::File);
    let key = AttemptKey {
        workspace_id: WORKSPACE,
        delivery_id: Uuid::new_v4(),
        attempt_generation: 1,
    };
    let pending = AttemptKey {
        delivery_id: Uuid::new_v4(),
        ..key
    };
    profile
        .update_ledger(|ledger| {
            for key in [key, pending] {
                ledger
                    .record_receipt(key, Attempt::receipt(AGENT, "2030-01-01T00:00:00Z".into()))?;
            }
            ledger.record_claim(
                key,
                DeliveryClaimFence {
                    attempt_generation: 1,
                    carrier_epoch: 1,
                    claim_generation: Uuid::new_v4(),
                },
                None,
            )?;
            Ok(())
        })
        .unwrap();
    let (running, status) = ipc::start_test_daemon(&home, true).await;
    let generation = status.generation;
    let request = Request::StopForUpgrade {
        generation,
        automatic: true,
    };
    assert!(matches!(
        ipc::call(&home, &request).await.unwrap(),
        Some(Response::RecoveryPending)
    ));
    assert!(matches!(
        ipc::call(&home, &Request::Status {}).await.unwrap(),
        Some(Response::Status { .. })
    ));
    profile.update_ledger(|ledger| ledger.settle(key)).unwrap();
    assert!(matches!(
        ipc::call(&home, &request).await.unwrap(),
        Some(Response::Stopped { .. })
    ));
    running.await.unwrap().unwrap();
    assert!(
        profile
            .ledger()
            .unwrap()
            .attempt(pending)
            .is_some_and(|attempt| !attempt.is_settled())
    );
}

#[tokio::test]
async fn upgrade_stop_cannot_cross_an_unresolved_claim_request() {
    use crate::daemon::ipc::{self, Request, Response};

    let (_tmp, home) = home();
    let profile = write_profile(&home, CredentialBackend::File);
    let key = AttemptKey {
        workspace_id: WORKSPACE,
        delivery_id: Uuid::new_v4(),
        attempt_generation: 1,
    };
    profile
        .update_ledger(|ledger| {
            ledger.record_receipt(key, Attempt::receipt(AGENT, "2030-01-01T00:00:00Z".into()))?;
            ledger.set_evidence(key, Evidence::ClaimUnknown)
        })
        .unwrap();
    assert!(!home.stopped_daemon_upgrade_idle().unwrap());
    let (running, status) = ipc::start_test_daemon(&home, true).await;
    let stop = Request::StopForUpgrade {
        generation: status.generation,
        automatic: true,
    };
    assert!(matches!(
        ipc::call(&home, &stop).await.unwrap(),
        Some(Response::RecoveryPending)
    ));
    profile.update_ledger(|ledger| ledger.settle(key)).unwrap();
    assert!(matches!(
        ipc::call(&home, &stop).await.unwrap(),
        Some(Response::Stopped { .. })
    ));
    running.await.unwrap().unwrap();
}

#[tokio::test]
async fn corrupt_profile_blocks_graceful_drain_and_force_preserves_its_claim() {
    let (_tmp, home) = home();
    let profile = write_profile(&home, CredentialBackend::File);
    let key = AttemptKey {
        workspace_id: WORKSPACE,
        delivery_id: Uuid::new_v4(),
        attempt_generation: 1,
    };
    profile
        .update_ledger(|ledger| {
            ledger.record_receipt(key, Attempt::receipt(AGENT, "2030-01-01T00:00:00Z".into()))?;
            ledger.record_claim(
                key,
                DeliveryClaimFence {
                    attempt_generation: 1,
                    carrier_epoch: 1,
                    claim_generation: Uuid::new_v4(),
                },
                None,
            )
        })
        .unwrap();
    let path = profile.dir.join("ledger.json");
    let before = fs::read(&path).unwrap();
    storage::write(
        &profile.dir.join("profile.toml"),
        b"not valid TOML = [",
        true,
    )
    .unwrap();

    assert_untrusted_drain_blocks(&home).await;
    assert_eq!(fs::read(path).unwrap(), before);
    assert!(
        profile
            .ledger()
            .unwrap()
            .attempt(key)
            .is_some_and(|attempt| !attempt.is_settled())
    );
    let _guard = home.guard_daemon_startup().unwrap();
    assert!(matches!(
        home.stopped_daemon_upgrade_idle(),
        Err(StateError::ProfileLedgerUnreadable)
    ));
}

#[tokio::test]
async fn corrupt_global_config_blocks_graceful_drain_after_failed_startup_reload() {
    let (_tmp, home) = home();
    storage::write(&home.root.join("config.toml"), b"not valid TOML = [", false).unwrap();
    assert_untrusted_drain_blocks(&home).await;
}

async fn assert_untrusted_drain_blocks(home: &StateHome) {
    use crate::daemon::{
        StopDisposition,
        ipc::{self, Request, Response},
    };

    let (running, status) = ipc::start_test_daemon(home, true).await;
    let generation = status.generation;
    for request in [
        Request::Stop {},
        Request::StopForUpgrade {
            generation,
            automatic: false,
        },
        Request::StopForUpgrade {
            generation,
            automatic: true,
        },
    ] {
        assert!(matches!(
            ipc::call(home, &request).await.unwrap(),
            Some(Response::LedgerUnreadable)
        ));
        assert!(
            matches!(ipc::call(home, &Request::Status {}).await.unwrap(), Some(Response::Status { daemon }) if daemon.generation == generation)
        );
    }
    assert!(matches!(
        ipc::call(home, &Request::StopForce {}).await.unwrap(),
        Some(Response::Stopped {
            disposition: StopDisposition::StopUnknown
        })
    ));
    running.await.unwrap().unwrap();
}

const TEST_SKILL: &str = "skills/owlspace/SKILL.md";
const TEST_HOOK: &str = if cfg!(windows) {
    "hooks/delivery-input.ps1"
} else {
    "hooks/delivery-input.sh"
};

fn integration_selection() -> integrations::IntegrationSelection {
    integrations::IntegrationSelection {
        harness: "claude".into(),
        channel: "headless-stream".into(),
        exec: None,
    }
}

fn integration_root(state: &ProfileState, agent: Uuid) -> PathBuf {
    state
        .dir
        .join("integrations")
        .join(WORKSPACE.to_string())
        .join(agent.to_string())
}

#[test]
fn integration_assets_remain_owned_only_while_their_digest_matches() {
    use integrations::AssetState;
    let (_tmp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    let alias = "test-profile".parse().unwrap();
    let target = state.integration(&alias, INSTALLATION, WORKSPACE, AGENT);
    let root = integration_root(&state, AGENT);
    assert!(!target.inspect().unwrap().configured);
    assert!(!state.dir.join("integrations").exists());
    assert!(!state.dir.join(".state.lock").exists());
    let installed = target.install(Some(&integration_selection())).unwrap();
    assert!(
        installed
            .files
            .iter()
            .all(|asset| asset.state == AssetState::Installed)
    );
    let skill = root.join(TEST_SKILL);
    let hook = root.join(TEST_HOOK);
    assert!(
        fs::read_to_string(&skill)
            .unwrap()
            .contains("Blocking Gate")
    );
    assert!(fs::read_to_string(&hook).unwrap().contains(&format!(
        "--profile {alias} --workspace {WORKSPACE} --agent {AGENT}"
    )));
    let manifest = root.join("integrate.json");
    let original = fs::read(&manifest).unwrap();
    let before = fs::metadata(&manifest).unwrap().modified().unwrap();
    assert!(
        target
            .sync()
            .unwrap()
            .files
            .iter()
            .all(|asset| asset.state == AssetState::Current)
    );
    assert_eq!(fs::read(&manifest).unwrap(), original);
    assert_eq!(fs::metadata(&manifest).unwrap().modified().unwrap(), before);
    fs::write(&skill, [0xff, 0xfe]).unwrap();
    assert!(target.install(None).unwrap().skill_drifted);
    assert!(target.sync().unwrap().skill_drifted);
    assert!(target.uninstall().unwrap().skill_drifted);
    assert_eq!(fs::read(&skill).unwrap(), [0xff, 0xfe]);
    assert!(!hook.exists());
    assert!(!manifest.exists());
}

#[test]
fn auto_connect_recovers_a_persisted_credential_without_taking_local_override_ownership() {
    use owlspace_types::fleet::AutoConnectHarness;
    let (_tmp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    let profile = state.profile().unwrap();
    let alias = "test-profile".parse().unwrap();
    let target = state.integration(&alias, INSTALLATION, WORKSPACE, AGENT);
    let credentials = state.credentials().unwrap();
    let slot = CredentialIdentity::Agent {
        workspace_id: WORKSPACE,
        agent_id: AGENT,
    };
    let expires = time::OffsetDateTime::now_utc() + time::Duration::minutes(10);
    credentials
        .put(slot, Secret::new("old-test-credential".into()))
        .unwrap();
    let intent = Uuid::new_v4();
    target
        .prepare_auto_connect(&profile, intent, AutoConnectHarness::Codex, expires)
        .unwrap();
    assert_eq!(target.recover_auto_connect(&profile).unwrap(), Some(false));
    assert!(target.selection().unwrap().is_none());
    assert!(
        target
            .store_auto_connect(
                &profile,
                intent,
                &Secret::new("issued-test-credential".into())
            )
            .unwrap()
    ); // interrupt after credential storage, before install
    target
        .prepare_auto_connect(&profile, intent, AutoConnectHarness::Codex, expires)
        .unwrap();
    assert_eq!(target.recover_auto_connect(&profile).unwrap(), Some(true));
    assert_eq!(target.selection().unwrap().unwrap().harness, "codex");
    assert!(target.local_selection().unwrap().is_none());
    assert_eq!(target.recover_auto_connect(&profile).unwrap(), None);
    let late = Uuid::new_v4();
    let secret = Secret::new("replacement-test-credential".into());
    target
        .prepare_auto_connect(&profile, late, AutoConnectHarness::Pi, expires)
        .unwrap();
    credentials
        .put(slot, Secret::new("new-manual-credential".into()))
        .unwrap();
    assert!(!target.store_auto_connect(&profile, late, &secret).unwrap());
    assert_eq!(target.recover_auto_connect(&profile).unwrap(), Some(true));
    assert_eq!(
        credentials.get(slot).unwrap().expose(),
        "new-manual-credential"
    );
    assert_eq!(target.selection().unwrap().unwrap().harness, "codex");
    let explicit = integration_selection();
    target.install(Some(&explicit)).unwrap();
    let replacement = Uuid::new_v4();
    target
        .prepare_auto_connect(&profile, replacement, AutoConnectHarness::Pi, expires)
        .unwrap();
    assert!(
        target
            .store_auto_connect(&profile, replacement, &secret)
            .unwrap()
    );
    assert_eq!(target.recover_auto_connect(&profile).unwrap(), Some(true));
    assert_eq!(
        credentials.get(slot).unwrap().expose(),
        "replacement-test-credential"
    );
    assert_eq!(target.local_selection().unwrap(), Some(explicit));
}

#[test]
fn integration_rejects_unowned_files_traversal_future_schema_and_installation_reuse() {
    let (_tmp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    let alias = "test-profile".parse().unwrap();
    let target = state.integration(&alias, INSTALLATION, WORKSPACE, AGENT);
    let root = integration_root(&state, AGENT);
    let skill = root.join(TEST_SKILL);
    storage::ensure_parents(skill.parent().unwrap()).unwrap();
    storage::write(
        &skill,
        include_bytes!("../../skills/owlspace/SKILL.md"),
        false,
    )
    .unwrap();
    assert!(
        target
            .install(Some(&integration_selection()))
            .unwrap()
            .skill_drifted
    );
    let manifest = root.join("integrate.json");
    let mut doc: serde_json::Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    assert!(
        doc["files"].get(TEST_SKILL).is_none(),
        "never adopt an unowned file, even when its bytes are canonical"
    );
    let different_installation = state.integration(&alias, Uuid::new_v4(), WORKSPACE, AGENT);
    assert!(matches!(
        different_installation.selection(),
        Err(StateError::InvalidState)
    ));
    doc["files"]["../../foreign"] = json!("a".repeat(64));
    fs::write(&manifest, serde_json::to_vec(&doc).unwrap()).unwrap();
    assert!(matches!(target.inspect(), Err(StateError::InvalidState)));
    doc["schema_version"] = json!(2);
    fs::write(&manifest, serde_json::to_vec(&doc).unwrap()).unwrap();
    assert!(matches!(
        target.inspect(),
        Err(StateError::FutureSchema { version: 2 })
    ));
    assert!(skill.is_file());
}

#[cfg(unix)]
#[test]
fn integration_rejects_symlink_components_without_writing_other_assets() {
    use std::os::unix::fs::symlink;
    let (tmp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    let alias = "test-profile".parse().unwrap();
    let target = state.integration(&alias, INSTALLATION, WORKSPACE, AGENT);
    let root = integration_root(&state, AGENT);
    storage::ensure_parents(&root).unwrap();
    symlink(tmp.path(), root.join("hooks")).unwrap();
    assert!(matches!(target.inspect(), Err(StateError::UnsafePath)));
    assert!(matches!(
        target.install(Some(&integration_selection())),
        Err(StateError::UnsafePath)
    ));
    assert!(!root.join(TEST_SKILL).exists());
    assert!(!root.join("integrate.json").exists());
    assert!(!tmp.path().join("delivery-input.sh").exists());
}

#[test]
fn post_upgrade_sync_refreshes_owned_bytes_and_keeps_edits_and_diagnostics() {
    use sha2::{Digest, Sha256};
    let (_tmp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    let alias = "test-profile".parse().unwrap();
    let target = state.integration(&alias, INSTALLATION, WORKSPACE, AGENT);
    target.install(Some(&integration_selection())).unwrap();
    let root = integration_root(&state, AGENT);
    let skill = root.join(TEST_SKILL);
    let hook = root.join(TEST_HOOK);
    let manifest = root.join("integrate.json");
    let canonical = fs::read(&skill).unwrap();
    let old = b"previous OwlSpace release";
    let mut doc: serde_json::Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let original_digest = doc["files"][TEST_SKILL].clone();
    doc["files"][TEST_SKILL] = json!(hex::encode(Sha256::digest(old)));
    fs::write(&manifest, serde_json::to_vec(&doc).unwrap()).unwrap();
    fs::write(&skill, old).unwrap();
    fs::write(&hook, b"operator edit").unwrap();

    let other = Uuid::from_u128(6);
    let other_target = state.integration(&alias, INSTALLATION, WORKSPACE, other);
    other_target
        .install(Some(&integration_selection()))
        .unwrap();
    let other_manifest = integration_root(&state, other).join("integrate.json");
    let original_other = fs::read(&other_manifest).unwrap();
    fs::write(&other_manifest, br#"{"schema_version":42}"#).unwrap();

    let upgrade = home.sync_integrations().unwrap();
    assert!(upgrade.skill_drifted);
    assert_eq!(upgrade.warnings.len(), 1);
    assert_eq!(fs::read(&skill).unwrap(), canonical);
    assert_eq!(fs::read(&hook).unwrap(), b"operator edit");
    // An interrupted refresh has both digests recorded when the new bytes land.
    doc["pending"] = json!({TEST_SKILL: original_digest});
    fs::write(&manifest, serde_json::to_vec(&doc).unwrap()).unwrap();
    assert!(
        target
            .sync()
            .unwrap()
            .files
            .iter()
            .any(|file| file.path == TEST_SKILL && file.state == integrations::AssetState::Current)
    );
    let persisted: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    assert!(persisted.get("pending").is_none());
    fs::write(&other_manifest, original_other).unwrap();
    let health = home.integration_health(Some(&alias));
    assert!(health.skill_drifted);
    assert_eq!(health.warnings[0].reason, "integration_future_schema");
    assert!(home.sync_integrations().unwrap().warnings.is_empty());
    assert!(home.integration_health(Some(&alias)).warnings.is_empty());
}

#[test]
fn automatic_profiles_use_portable_aliases_across_deployments_and_organizations() {
    let (_temp, home) = home();
    let durable_profile = |alias: &str, origin: &str| {
        let state = home.profile_path(&alias.parse().unwrap());
        storage::private_dir(&state.dir).unwrap();
        storage::save(
            &state.dir.join("profile.toml"),
            Format::Toml,
            &Profile {
                origin: origin.into(),
                organization_id: Uuid::new_v4(),
                ..profile_value(CredentialBackend::File)
            },
            false,
        )
        .unwrap();
    };
    let alias = |origin| {
        home.enrollment_alias(origin, &Secret::new("unused-code".into()))
            .unwrap()
    };
    let self_host = "https://space.example.test/";
    let cloud = "https://owlspace.app/";
    assert_eq!(alias(self_host).as_str(), "default");
    durable_profile("default", self_host);
    assert_eq!(alias(cloud).as_str(), "owlspace-app");
    durable_profile("owlspace-app", cloud);
    assert_eq!(alias(cloud).as_str(), "owlspace-app-2");
    durable_profile("owlspace-app-2", cloud);
    assert_eq!(alias(cloud).as_str(), "owlspace-app-3");
    assert_eq!(alias("http://[::1]:8080/").as_str(), "1");
    assert_eq!(alias("https://con/").as_str(), "instance-con");
    let host = format!("https://{}.example.test/", "x".repeat(63));
    let first = alias(&host);
    durable_profile(first.as_str(), &host);
    let second = alias(&host);
    assert_eq!(second.as_str().len(), 64);
    assert!(second.as_str().ends_with("-2"));
}

#[tokio::test]
async fn enrollment_checks_pending_journals_before_inspect_and_again_before_redeem() {
    let (_temp, home) = home();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}/", listener.local_addr().unwrap());
    let different_origin = "https://owlspace.app/";
    let code = Secret::new("attempted-code".into());
    let alias = home.enrollment_alias(&origin, &code).unwrap();
    let options = EnrollmentOptions {
        alias: &alias,
        automatic_alias: true,
        origin: &origin,
        organization_id: None,
        name: "Local test",
        backend: CredentialStoreMode::File,
        recovery_machine_id: None,
    };
    let server = thread::spawn(move || {
        let (mut inspect, _) = listener.accept().unwrap();
        let (route, _) = read_mock_request(&mut inspect);
        assert_eq!(route, "POST /api/machine/enrollments/inspect HTTP/1.1");
        mock_enrollment_reply(
            &mut inspect,
            &json!({"organization_id":ORG,"kind":"local_daemon","workspace_ids":[WORKSPACE],"recovery_machine_id":null}),
        );
        listener
    });
    // Model a different enrollment reserving this code while the first is inspecting it.
    let result = home
        .enroll_from_code(&options, &code, |_| {
            let _lock = home.lock().unwrap();
            seed_pending_enrollment(&home, different_origin);
        })
        .await;
    assert!(
        matches!(result, Err(StateError::PendingEnrollment { alias, machine_id: MACHINE, origin }) if alias.as_str() == "pending" && origin == different_origin)
    );
    assert!(
        !home
            .profile_path(&alias)
            .dir
            .join("enrollment.json")
            .exists()
    );
    assert!(matches!(
        home.enrollment_alias(different_origin, &Secret::new("new-code".into())),
        Err(StateError::PendingEnrollment {
            machine_id: MACHINE,
            ..
        })
    ));
    assert!(matches!(
        home.enroll(&options, &code).await,
        Err(StateError::PendingEnrollment {
            machine_id: MACHINE,
            ..
        })
    ));
    let listener = server.join().unwrap();
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
}

#[test]
fn profile_removal_excludes_contention_and_clears_selection() {
    let (_temp, home) = home();
    let alias = "test-profile".parse().unwrap();
    assert!(matches!(
        home.set_active_profile(Some(&alias)),
        Err(StateError::ProfileMissing)
    ));
    let _profile = write_profile(&home, CredentialBackend::File);
    let root_lock = home.lock().unwrap();
    assert!(matches!(
        home.remove_profile(&alias, INSTALLATION, false),
        Err(StateError::Locked)
    ));
    drop(root_lock);
    home.set_active_profile(Some(&alias)).unwrap();
    assert_eq!(
        home.config().unwrap().active_profile.as_deref(),
        Some(alias.as_str())
    );
    home.set_active_profile(None).unwrap();
    assert!(home.config().unwrap().active_profile.is_none());
    home.set_active_profile(Some(&alias)).unwrap();
    home.remove_profile(&alias, INSTALLATION, false).unwrap();
    assert!(home.config().unwrap().active_profile.is_none());
    assert!(matches!(
        home.set_active_profile(Some(&alias)),
        Err(StateError::ProfileMissing)
    ));
}

#[tokio::test]
async fn purge_serializes_with_enrollment_reservation_and_in_flight_redemption() {
    let (_temp, home) = home();
    let guard = home.guard_daemon_startup().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}/", listener.local_addr().unwrap());
    let alias = "reserved".parse().unwrap();
    let code = Secret::new("purge-race-code".into());
    let options = EnrollmentOptions {
        alias: &alias,
        automatic_alias: false,
        origin: &origin,
        organization_id: None,
        name: "Purge race",
        backend: CredentialStoreMode::File,
        recovery_machine_id: None,
    };
    let (redeeming, entered) = tokio::sync::oneshot::channel();
    let (finish, finish_redeem) = tokio::sync::oneshot::channel();
    let server = thread::spawn(move || {
        let (mut inspect, _) = listener.accept().unwrap();
        assert_eq!(
            read_mock_request(&mut inspect).0,
            "POST /api/machine/enrollments/inspect HTTP/1.1"
        );
        mock_enrollment_reply(
            &mut inspect,
            &json!({
                "organization_id": ORG, "kind": "local_daemon", "workspace_ids": [WORKSPACE], "recovery_machine_id": null,
            }),
        );
        let (mut redeem, _) = listener.accept().unwrap();
        assert_eq!(
            read_mock_request(&mut redeem).0,
            "POST /api/machine/enrollments/redeem HTTP/1.1"
        );
        redeeming.send(()).unwrap();
        let _ = finish_redeem.blocking_recv();
        // Closing this connection leaves the enrollment journal for reconciliation.
    });
    let enrollment = home.enroll_from_code(&options, &code, |_| {
        // Simulate the concurrent operator attempting purge during the reservation lock.
        let _reservation = home.lock().unwrap();
        assert!(matches!(guard.prepare_purge(), Err(StateError::Locked)));
    });
    tokio::pin!(enrollment);
    tokio::select! {
        entered = entered => entered.unwrap(),
        result = &mut enrollment => panic!("enrollment returned before redemption: {result:?}"),
        () = tokio::time::sleep(std::time::Duration::from_secs(5)) => panic!("enrollment did not reach redemption"),
    }
    // Redemption holds neither state lock, but the enrollment operation remains fenced.
    drop(home.try_lock().unwrap());
    drop(home.profile_path(&alias).try_lock().unwrap());
    assert!(matches!(
        home.recover_enrollment(&alias),
        Err(StateError::Locked)
    ));
    assert!(matches!(
        home.discard_uncommitted_enrollment(&alias, MACHINE),
        Err(StateError::Locked)
    ));
    assert!(
        matches!(guard.prepare_purge(), Err(StateError::PurgeProfile { alias: blocked, source })
        if blocked == alias && matches!(*source, StateError::Locked))
    );
    let journal = home.profile_path(&alias).dir.join("enrollment.json");
    assert!(journal.exists());
    finish.send(()).unwrap();
    assert!(matches!(
        enrollment.await,
        Err(StateError::EnrollmentUncertain { .. })
    ));
    server.join().unwrap();
    assert!(
        matches!(guard.prepare_purge(), Err(StateError::PurgeProfile { alias: blocked, source })
        if blocked == alias && matches!(*source, StateError::PendingEnrollment { .. }))
    );
    assert!(journal.exists());
}

#[tokio::test]
async fn folder_report_releases_state_lock_and_preserves_a_concurrent_legacy_edit() {
    let (temp, home) = home();
    let alias = "test-profile".parse().unwrap();
    let state = write_profile(&home, CredentialBackend::File);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}/", listener.local_addr().unwrap());
    let machine = owlspace_client::OwlSpaceClient::new(&origin)
        .unwrap()
        .machine(owlspace_client::MachineCredential::new("machine-credential").unwrap());
    let (received, entered) = tokio::sync::oneshot::channel();
    let (finish, resume) = tokio::sync::oneshot::channel();
    let folder = temp.path().join("fixture");
    std::fs::create_dir(&folder).unwrap();
    let folder = folder.canonicalize().unwrap().to_str().unwrap().to_owned();
    let expected = json!({"name":"fixture","path":folder});
    let server = thread::spawn(move || {
        let (mut request, _) = listener.accept().unwrap();
        let (route, body) = read_mock_request(&mut request);
        assert_eq!(route, "PUT /api/machine/folders/v2 HTTP/1.1");
        assert!(body["directories"].as_array().unwrap().contains(&expected));
        received.send(()).unwrap();
        resume.blocking_recv().unwrap();
        write!(
            request,
            "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
    });
    let report = state.update_folders(&machine, INSTALLATION, |projects| {
        projects.push(LocalFolder {
            directory: owlspace_types::fleet::DiscoveredFolder {
                name: "fixture".into(),
                path: folder,
            },
        });
        Ok(())
    });
    tokio::pin!(report);
    tokio::select! {
        result = &mut report => panic!("folder report returned before PUT: {result:?}"),
        entered = entered => entered.unwrap(),
        () = tokio::time::sleep(std::time::Duration::from_secs(5)) => panic!("folder report did not reach PUT"),
    }
    drop(state.try_lock().unwrap());
    state.set_runtime_accounts(true).unwrap();
    assert!(matches!(
        state
            .stage_folders(INSTALLATION, |_| panic!("concurrent edit ran"))
            .await,
        Err::<(), _>(StateError::Locked)
    ));
    assert!(matches!(
        home.remove_profile(&alias, INSTALLATION, false),
        Err(StateError::Locked)
    ));
    // Simulate a previously started CLI which only takes the old state lock.
    {
        let _state = state.try_lock().unwrap();
        storage::save(
            &state.dir.join("projects.json"),
            Format::Json,
            &json!({"projects": [{"name": "legacy", "path": "/legacy"}]}),
            true,
        )
        .unwrap();
    }
    finish.send(()).unwrap();
    assert!(matches!(
        report.await,
        Err(StateError::FolderReportCommitted)
    ));
    server.join().unwrap();
    assert_eq!(state.folders().unwrap()[0].directory.name, "legacy");
    assert!(state.runtime_accounts_enabled().unwrap());
}

#[test]
fn short_account_references_cover_setup_and_registered_slots_without_allowing_relogin() {
    use owlspace_types::runtime_accounts::RuntimeAccountProvider;

    let (_temp, home) = home();
    let state = write_profile(&home, CredentialBackend::File);
    state.set_runtime_accounts(true).unwrap();
    let provider = RuntimeAccountProvider::OpenCode;
    let (slot, dir) = state.prepare_local_account(provider).unwrap();
    let suffix = &slot.to_string()[28..];
    assert_eq!(
        state
            .resolve_runtime_account_slot(&suffix.to_ascii_uppercase())
            .unwrap(),
        slot
    );
    let (_, _, login_guard) = state.local_account_operation(slot, true).unwrap();
    assert!(matches!(
        state.local_account_operation(slot, false),
        Err(StateError::Locked)
    ));
    drop(login_guard);
    let proof = || state.confirm_local_account(slot, provider, &dir, "fixture identity".into());
    proof().unwrap();
    assert_eq!(state.resolve_runtime_account_slot(suffix).unwrap(), slot);
    assert!(state.local_account_operation(slot, true).is_err());
    proof().unwrap();
    let collision = Uuid::from_u128(slot.as_u128() ^ (1_u128 << 124));
    fs::create_dir(dir.parent().unwrap().join(collision.to_string())).unwrap();
    assert!(state.resolve_runtime_account_slot(suffix).is_err());
    assert_eq!(
        state
            .resolve_runtime_account_slot(&slot.to_string())
            .unwrap(),
        slot
    );
    state.unregister_runtime_account(slot).unwrap();
    assert!(state.local_account_operation(slot, true).is_err());
    assert!(proof().is_err());
}

fn seed_active_profile(
    home: &StateHome,
    origin: &str,
    alias: &ProfileAlias,
    machine_id: Uuid,
    installation_id: Uuid,
    credential: &str,
) -> ProfileState {
    let state = home.profile_path(alias);
    storage::private_dir(&state.dir).unwrap();
    let profile = Profile {
        origin: origin.into(),
        organization_id: ORG,
        machine_id,
        installation_id,
        kind: MachineKind::LocalDaemon,
        name: format!("Machine-{alias}"),
        credential_backend: CredentialBackend::File,
    };
    storage::save(
        &state.dir.join("profile.toml"),
        Format::Toml,
        &profile,
        false,
    )
    .unwrap();
    state
        .credentials_for(&profile)
        .put(CredentialIdentity::Machine, Secret::new(credential.into()))
        .unwrap();
    state
}

fn spawn_active_recovery_server(
    listener: TcpListener,
    machine_b: Uuid,
    install_b: Uuid,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        for recovery_id in [Some(machine_b), None] {
            let (mut socket, _) = listener.accept().unwrap();
            let (route, _) = read_mock_request(&mut socket);
            assert_eq!(route, "POST /api/machine/enrollments/inspect HTTP/1.1");
            mock_enrollment_reply(
                &mut socket,
                &json!({"organization_id": ORG, "kind": "local_daemon", "workspace_ids": [], "recovery_machine_id": recovery_id}),
            );
        }
        let (mut socket, _) = listener.accept().unwrap();
        assert_eq!(
            read_mock_request(&mut socket).0,
            "POST /api/machine/enrollments/inspect HTTP/1.1"
        );
        mock_enrollment_reply(
            &mut socket,
            &json!({"organization_id": ORG, "kind": "local_daemon", "workspace_ids": [], "recovery_machine_id": machine_b}),
        );
        let (mut redeem, _) = listener.accept().unwrap();
        let (route, body) = read_mock_request(&mut redeem);
        assert_eq!(route, "POST /api/machine/enrollments/redeem HTTP/1.1");
        assert_eq!(body["organization_id"], ORG.to_string());
        assert_eq!(body["machine_id"], machine_b.to_string());
        assert_eq!(body["installation_id"], install_b.to_string());
        mock_enrollment_reply(
            &mut redeem,
            &json!({"organization_id": ORG, "machine_id": machine_b, "credential": "owls_machine_new_b"}),
        );
        let (mut socket, _) = listener.accept().unwrap();
        assert_eq!(
            read_mock_request(&mut socket).0,
            "POST /api/machine/enrollments/inspect HTTP/1.1"
        );
        mock_enrollment_reply(
            &mut socket,
            &json!({"organization_id": ORG, "kind": "local_daemon", "workspace_ids": [], "recovery_machine_id": machine_b}),
        );
        let (mut redeem, _) = listener.accept().unwrap();
        assert_eq!(
            read_mock_request(&mut redeem).0,
            "POST /api/machine/enrollments/redeem HTTP/1.1"
        );
        drop(redeem);
    })
}

fn stored_secret(state: &ProfileState, identity: CredentialIdentity) -> String {
    state
        .credentials()
        .unwrap()
        .get(identity)
        .unwrap()
        .expose()
        .to_owned()
}

#[tokio::test]
async fn active_profile_recovery_replaces_only_machine_credential_and_matches_aliases() {
    let (_temp, home) = home();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}/", listener.local_addr().unwrap());
    let default_alias: ProfileAlias = "default".parse().unwrap();
    let second_alias: ProfileAlias = "work".parse().unwrap();
    let (machine_a, install_a) = (Uuid::new_v4(), Uuid::new_v4());
    let (machine_b, install_b) = (Uuid::new_v4(), Uuid::new_v4());
    let state_a = seed_active_profile(
        &home,
        &origin,
        &default_alias,
        machine_a,
        install_a,
        "owls_machine_old_a",
    );
    let state_b = seed_active_profile(
        &home,
        &origin,
        &second_alias,
        machine_b,
        install_b,
        "owls_machine_old_b",
    );
    let agent_id = CredentialIdentity::Agent {
        workspace_id: WORKSPACE,
        agent_id: AGENT,
    };
    state_b
        .credentials()
        .unwrap()
        .put(agent_id, Secret::new("owls_agent_keep".into()))
        .unwrap();
    storage::save(
        &state_b.dir.join("projects.json"),
        Format::Json,
        &json!({"projects": [{"name": "repo", "path": "/repo"}]}),
        false,
    )
    .unwrap();

    let ordinary_opts = EnrollmentOptions {
        alias: &second_alias,
        automatic_alias: false,
        origin: &origin,
        organization_id: None,
        name: "Overwrite",
        backend: CredentialStoreMode::File,
        recovery_machine_id: None,
    };
    assert!(matches!(
        home.enroll(&ordinary_opts, &Secret::new("owls_enroll_new".into()))
            .await,
        Err(StateError::AliasCollision)
    ));

    let server = spawn_active_recovery_server(listener, machine_b, install_b);
    let recover = |alias, code: &str| {
        let secret = Secret::new(code.into());
        let origin = origin.clone();
        let home = &home;
        async move {
            home.recover_machine_from_code(alias, &origin, &secret, |_, _| {})
                .await
        }
    };
    assert!(matches!(
        recover(Some(&default_alias), "owls_enroll_rec_1").await,
        Err(StateError::EnrollmentMismatch)
    ));
    assert_eq!(
        stored_secret(&state_a, CredentialIdentity::Machine),
        "owls_machine_old_a"
    );
    assert!(matches!(
        recover(None, "owls_enroll_ordinary").await,
        Err(StateError::EnrollmentMismatch)
    ));

    let (matched, recovered) = recover(None, "owls_enroll_rec_2").await.unwrap();
    assert_eq!(matched, second_alias);
    assert_eq!(recovered.profile().unwrap().installation_id, install_b);
    assert_eq!(
        stored_secret(&recovered, CredentialIdentity::Machine),
        "owls_machine_new_b"
    );
    assert_eq!(stored_secret(&recovered, agent_id), "owls_agent_keep");
    assert_eq!(recovered.folders().unwrap()[0].directory.name, "repo");

    assert!(matches!(
        recover(Some(&second_alias), "owls_enroll_rec_3").await,
        Err(StateError::CredentialRecoveryUncertain { machine_id }) if machine_id == machine_b
    ));
    server.join().unwrap();
    assert_eq!(
        stored_secret(&state_b, CredentialIdentity::Machine),
        "owls_machine_new_b"
    );
    assert_eq!(stored_secret(&state_b, agent_id), "owls_agent_keep");
}

#[tokio::test]
async fn active_profile_recovery_validates_file_slot_before_redeem() {
    let (_temp, home) = home();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}/", listener.local_addr().unwrap());
    let alias: ProfileAlias = "default".parse().unwrap();
    let (machine_id, installation_id) = (Uuid::new_v4(), Uuid::new_v4());
    let state = seed_active_profile(
        &home,
        &origin,
        &alias,
        machine_id,
        installation_id,
        "owls_machine_old",
    );
    let slot_path = state.dir.join("credentials").join(format!(
        "{}.json",
        state
            .credentials()
            .unwrap()
            .key(CredentialIdentity::Machine)
    ));
    let same_code = "owls_enroll_slot_check";

    let server = thread::spawn(move || {
        // Two rejected attempts (corrupt JSON, future schema) must stop at inspect without redeeming.
        for _ in 0..2 {
            let (mut socket, _) = listener.accept().unwrap();
            assert_eq!(
                read_mock_request(&mut socket).0,
                "POST /api/machine/enrollments/inspect HTTP/1.1"
            );
            mock_enrollment_reply(
                &mut socket,
                &json!({"organization_id": ORG, "kind": "local_daemon", "workspace_ids": [], "recovery_machine_id": machine_id}),
            );
        }
        // After removing the damaged slot, the exact same code proceeds to inspect + redeem.
        let (mut socket, _) = listener.accept().unwrap();
        assert_eq!(
            read_mock_request(&mut socket).0,
            "POST /api/machine/enrollments/inspect HTTP/1.1"
        );
        mock_enrollment_reply(
            &mut socket,
            &json!({"organization_id": ORG, "kind": "local_daemon", "workspace_ids": [], "recovery_machine_id": machine_id}),
        );
        let (mut redeem, _) = listener.accept().unwrap();
        assert_eq!(
            read_mock_request(&mut redeem).0,
            "POST /api/machine/enrollments/redeem HTTP/1.1"
        );
        mock_enrollment_reply(
            &mut redeem,
            &json!({"organization_id": ORG, "machine_id": machine_id, "credential": "owls_machine_recovered"}),
        );
    });

    let corrupt = b"{truncated-json";
    fs::write(&slot_path, corrupt).unwrap();
    assert!(matches!(
        home.recover_machine_from_code(
            Some(&alias),
            &origin,
            &Secret::new(same_code.into()),
            |_, _| {}
        )
        .await,
        Err(StateError::InvalidState)
    ));
    assert_eq!(fs::read(&slot_path).unwrap(), corrupt);

    let future = br#"{"schema_version":999,"secret":"owls_machine_future"}"#;
    fs::write(&slot_path, future).unwrap();
    assert!(matches!(
        home.recover_machine_from_code(
            Some(&alias),
            &origin,
            &Secret::new(same_code.into()),
            |_, _| {}
        )
        .await,
        Err(StateError::FutureSchema { version: 999 })
    ));
    assert_eq!(fs::read(&slot_path).unwrap(), future);

    // Missing file slot is allowed; the exact same unconsumed code now succeeds.
    fs::remove_file(&slot_path).unwrap();
    let (matched, recovered) = home
        .recover_machine_from_code(
            Some(&alias),
            &origin,
            &Secret::new(same_code.into()),
            |_, _| {},
        )
        .await
        .unwrap();
    server.join().unwrap();
    assert_eq!(matched, alias);
    assert_eq!(
        stored_secret(&recovered, CredentialIdentity::Machine),
        "owls_machine_recovered"
    );
}
