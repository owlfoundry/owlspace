//! Per-user, private, schema-versioned state. Writers hold a fixed lock across each transaction.

mod accounts;
mod credentials;
mod enrollment;
pub mod integrations;
mod ledger;
mod profiles;
pub(crate) mod qualifications;
mod runtime;
pub mod skills;
mod storage;
#[cfg(any(windows, test))]
mod windows_acl;

#[cfg(test)]
pub(crate) mod tests;

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    str::FromStr,
};

use owlspace_client::{ClientError, deployment_origin};
use owlspace_types::fleet::MachineKind;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use uuid::Uuid;

pub(crate) use accounts::NativeAccount;
pub use credentials::{
    CredentialBackend, CredentialIdentity, CredentialStore, CredentialStoreMode, Secret, StoredPat,
};
pub use enrollment::EnrollmentOptions;
pub use ledger::{
    Attempt, AttemptKey, DeliveryLedger, InvocationIntent, PendingOutcome, ThreadMap,
};
pub(crate) use ledger::{
    AttemptPlan, CurrentThread, Evidence, InvocationRef, ScopeKey, ThreadScope, WorkspacePin,
};
pub use profiles::{LocalFolder, MAX_MACHINE_FOLDERS, PreparedPurge};
pub(crate) use runtime::AccountSelection;
pub use runtime::{
    AgentConfigs, AgentKey, BindingConfig, EffectiveRuntimeConfig, merge_runtime_config,
};
use storage::Format;
pub(crate) use storage::Lock;

pub type StateResult<T> = Result<T, StateError>;

#[derive(Debug, Error)]
pub enum StateError {
    #[error("state path is unsafe or not an ordinary file or directory")]
    UnsafePath,
    #[error("cannot establish private state permissions for the current user")]
    PrivatePermissions,
    #[error("could not locate the current user's state directory")]
    HomeUnavailable,
    #[error(
        "invalid profile alias: use 1–64 lowercase ASCII letters, digits, hyphens or underscores, excluding device names"
    )]
    InvalidAlias,
    #[error("a profile already uses this alias")]
    AliasCollision,
    #[error("a state file already exists")]
    AlreadyExists,
    #[error("local state is locked by another operation")]
    Locked,
    #[error("state I/O failed ({0:?})")]
    Io(io::ErrorKind),
    #[error(
        "local state uses future schema version {version}; upgrade OwlSpace before reading or writing it"
    )]
    FutureSchema { version: u32 },
    #[error("invalid local state document")]
    InvalidState,
    #[error(
        "pending v2 delivery recovery: drain this profile with the previous CLI before upgrading; do not delete its ledger"
    )]
    ExecutionUpgradePending,
    #[error("profile is missing or not activated")]
    ProfileMissing,
    #[error("profile is drained pending local removal")]
    ProfileDrained,
    #[error("profile removal is blocked by unsettled delivery recovery records")]
    ProfileRecoveryPending,
    #[error("profile removal is blocked because its delivery ledger cannot be read safely")]
    ProfileLedgerUnreadable,
    #[error("cannot purge profile '{alias}': {source}")]
    PurgeProfile {
        alias: ProfileAlias,
        source: Box<StateError>,
    },
    #[error("native credential storage is unavailable")]
    CredentialStoreUnavailable,
    #[error("native credential storage operation failed")]
    CredentialStoreFailed,
    #[error("credential is missing")]
    CredentialMissing,
    #[error(
        "enrollment does not match the requested Organization, Machine kind or recovery Machine"
    )]
    EnrollmentMismatch,
    #[error(
        "Machine {machine_id} may already have been enrolled; recover the saved credential or reconcile the registration before using a fresh code"
    )]
    EnrollmentUncertain { machine_id: Uuid },
    #[error(
        "Machine {machine_id} credential replacement outcome is unknown; verify its credential status in the PWA before issuing a fresh recovery code"
    )]
    CredentialRecoveryUncertain { machine_id: Uuid },
    #[error("Machine {machine_id} has a pending enrollment under profile '{alias}' at {origin}")]
    PendingEnrollment {
        alias: ProfileAlias,
        machine_id: Uuid,
        origin: String,
    },
    #[error("the project selection is missing, invalid, or ambiguous")]
    FolderSelection,
    #[error("Core accepted the project directory report, but local state could not be saved")]
    FolderReportCommitted,
    #[error("delivery attempt does not match its durable fence")]
    AttemptMismatch,
    #[error("the profile has reached its unresolved delivery ledger limit")]
    DeliveryLedgerFull,
    #[error(transparent)]
    Client(#[from] ClientError),
}

impl From<io::Error> for StateError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.kind())
    }
}

/// Validate metadata obtained without following the final path component.
/// # Errors
/// Rejects anything other than a regular file, including Windows reparse points.
pub fn verify_regular_file(metadata: &fs::Metadata) -> StateResult<()> {
    storage::reject_link(metadata)?;
    if !metadata.is_file() {
        return Err(StateError::UnsafePath);
    }
    Ok(())
}

/// A validated, portable local profile directory identifier.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProfileAlias(String);

impl TryFrom<String> for ProfileAlias {
    type Error = StateError;

    fn try_from(value: String) -> StateResult<Self> {
        value.parse()
    }
}

impl From<ProfileAlias> for String {
    fn from(value: ProfileAlias) -> Self {
        value.0
    }
}

impl FromStr for ProfileAlias {
    type Err = StateError;

    fn from_str(value: &str) -> StateResult<Self> {
        let device = matches!(value, "con" | "prn" | "aux" | "nul")
            || value
                .strip_prefix("com")
                .or_else(|| value.strip_prefix("lpt"))
                .is_some_and(|suffix| matches!(suffix.as_bytes(), [b'1'..=b'9']));
        if device
            || value.is_empty()
            || value.len() > 64
            || !value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        {
            return Err(StateError::InvalidAlias);
        }
        Ok(Self(value.into()))
    }
}

impl ProfileAlias {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProfileAlias {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Config {
    pub active_profile: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scan_roots: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runtime_search_dirs: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "UpgradeSettings::is_default")]
    pub upgrade: UpgradeSettings,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Profile {
    origin: String,
    pub organization_id: Uuid,
    pub machine_id: Uuid,
    pub installation_id: Uuid,
    pub kind: MachineKind,
    pub name: String,
    pub credential_backend: CredentialBackend,
}

impl Profile {
    #[must_use]
    pub fn origin(&self) -> &str {
        &self.origin
    }

    fn validate(&self) -> StateResult<()> {
        if deployment_origin(&self.origin)?.as_str() != self.origin {
            return Err(StateError::InvalidState);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum UpgradeMode {
    Auto,
    Notify,
    Off,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UpgradeSource {
    #[default]
    Auto,
    Cdn,
    Github,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct UpgradeSettings {
    pub mode: Option<UpgradeMode>,
    pub source: Option<UpgradeSource>,
    pub base_url: Option<String>,
}

impl UpgradeSettings {
    #[must_use]
    pub fn mode(&self) -> UpgradeMode {
        self.mode.unwrap_or(UpgradeMode::Off)
    }

    #[must_use]
    pub fn source(&self) -> UpgradeSource {
        self.source.unwrap_or_default()
    }

    fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: semver::Version,
    pub breaking: bool,
    pub min_from: Option<semver::Version>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UpgradePhase {
    Prepared,
    Swapping,
    Verifying,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct UpgradeTransaction {
    pub id: Uuid,
    pub phase: UpgradePhase,
    pub executable: PathBuf,
    pub version: semver::Version,
    pub previous_version: semver::Version,
    pub installed_source: Option<UpgradeSource>,
    /// A one-off endpoint different from the configured policy cannot trip its breaker.
    #[serde(default)]
    pub off_policy: bool,
    pub old_sha256: [u8; 32],
    pub new_sha256: [u8; 32],
    pub restart_service: bool,
    pub daemon_generation: Option<Uuid>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct UpgradeState {
    pub version: Option<semver::Version>,
    pub previous_version: Option<semver::Version>,
    pub previous_binary_sha256: Option<[u8; 32]>,
    pub installed_source: Option<UpgradeSource>,
    pub available: Option<AvailableUpdate>,
    /// The endpoint that supplied the cached availability and effective mode.
    pub checked_source: Option<UpgradeEndpoint>,
    pub failed_version: Option<semver::Version>,
    pub effective_mode: Option<UpgradeMode>,
    pub interrupted_swap: Option<UpgradeTransaction>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UpgradeEndpoint {
    Github,
    Mirror(String),
}

/// Exclusive upgrade journal writer. Keep it alive across drain, replacement and verification.
pub struct UpgradeLock<'a> {
    home: &'a StateHome,
    _lock: Lock,
}

/// Exclusive replacement and recovery for one installed executable in the OS account.
pub struct UpgradeReplacementGuard {
    _lock: Lock,
}

impl UpgradeLock<'_> {
    /// Lock the canonical installation path across state roots, without waiting.
    /// # Errors
    /// Returns lock contention or storage errors.
    pub fn lock_replacement(&self, executable: &Path) -> StateResult<UpgradeReplacementGuard> {
        UpgradeReplacementGuard::acquire(executable)
    }

    /// Atomically persist state under the fixed upgrade lock.
    /// # Errors
    /// Rejects invalid state or a failed write.
    pub fn save(&self, upgrade: &UpgradeState) -> StateResult<()> {
        storage::save(
            &self.home.root.join("upgrade.json"),
            Format::Json,
            upgrade,
            true,
        )
    }
}

impl UpgradeReplacementGuard {
    /// Lock the executable across all roots, including when uninstall has no local state.
    /// # Errors
    /// Returns lock contention or storage errors.
    pub fn acquire(executable: &Path) -> StateResult<Self> {
        // The executable name is already canonical in the journal. Resolve the
        // parent only: the executable may be temporarily absent during recovery.
        let name = executable.file_name().ok_or(StateError::UnsafePath)?;
        let parent = executable.parent().ok_or(StateError::UnsafePath)?;
        let target = parent.canonicalize()?.join(name);
        let digest = hex::encode(Sha256::digest(target.as_os_str().as_encoded_bytes()));
        let user_dir = daemon_user_lock_dir()?;
        storage::private_dir(&user_dir)?;
        Ok(Self {
            _lock: storage::lock(&user_dir.join(format!("upgrade-{digest}.lock")))?,
        })
    }
}

/// Holds daemon startup admission closed while the installed executable is replaced.
pub struct DaemonStartupGuard {
    home: StateHome,
    _state: Lock,
    _user: Option<Lock>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HomeOrigin {
    DefaultOrManaged,
    Explicit,
}

/// One per-user state root, with global state separate from each profile.
#[derive(Clone, Debug)]
pub struct StateHome {
    root: PathBuf,
    origin: HomeOrigin,
}

impl StateHome {
    #[must_use]
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// Create an isolated, file-backed profile inside a disposable qualification root.
    pub(crate) fn create_trial_profile(
        &self,
        alias: &ProfileAlias,
        origin: &str,
        organization_id: Uuid,
        workspace_id: Uuid,
        agent_id: Uuid,
        secret: Secret,
    ) -> StateResult<Profile> {
        let profile = Profile {
            origin: deployment_origin(origin)?.into(),
            organization_id,
            machine_id: Uuid::new_v4(),
            installation_id: Uuid::new_v4(),
            kind: MachineKind::LocalDaemon,
            name: "qualification".into(),
            credential_backend: CredentialBackend::File,
        };
        let state = self.profile_path(alias);
        storage::private_dir(&self.root.join("profiles"))?;
        storage::private_dir(&state.dir)?;
        storage::save(
            &state.dir.join("profile.toml"),
            Format::Toml,
            &profile,
            true,
        )?;
        state.credentials_for(&profile).put(
            CredentialIdentity::Agent {
                workspace_id,
                agent_id,
            },
            secret,
        )?;
        Ok(profile)
    }

    /// Resolve `OWLSPACE_HOME`, or the current OS user's default. Creates private state directories.
    /// # Errors
    /// Rejects unsafe paths, unavailable home directories and invalid permissions.
    pub fn discover() -> StateResult<Self> {
        if let Some(root) = std::env::var_os("OWLSPACE_HOME") {
            return Self::open(root.into());
        }
        let root = Self::default_path()?;
        storage::ensure_parents(root.parent().ok_or(StateError::UnsafePath)?)?;
        Self::open_with_origin(root, HomeOrigin::DefaultOrManaged)
    }

    /// Locate local state without creating directories or acquiring locks.
    /// # Errors
    /// Rejects an unavailable home or unsafe existing state.
    pub fn discover_read_only() -> StateResult<Self> {
        if let Some(root) = std::env::var_os("OWLSPACE_HOME") {
            return Self::read_only(root.into());
        }
        let home = Self {
            root: Self::default_path()?,
            origin: HomeOrigin::DefaultOrManaged,
        };
        home.exists()?;
        Ok(home)
    }

    /// Validate an explicit state root without creating any files.
    /// # Errors
    /// Rejects an unsafe or inaccessible existing root.
    pub fn read_only(root: PathBuf) -> StateResult<Self> {
        let home = Self {
            root,
            origin: HomeOrigin::Explicit,
        };
        home.exists()?;
        Ok(home)
    }

    fn exists(&self) -> StateResult<bool> {
        match storage::directory_exists(&self.root) {
            Err(StateError::Io(io::ErrorKind::NotFound)) => Ok(false),
            result => result,
        }
    }

    fn default_path() -> StateResult<PathBuf> {
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        if let Some(base) =
            std::env::var_os("XDG_STATE_HOME").filter(|p| Path::new(p).is_absolute())
        {
            return Ok(PathBuf::from(base).join("owlspace"));
        }
        #[cfg(windows)]
        let base =
            PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(StateError::HomeUnavailable)?);
        #[cfg(unix)]
        let base = user_home()?;
        Ok(platform_state_root(&base))
    }

    fn needs_account_lock(
        &self,
        default_root: impl FnOnce() -> StateResult<PathBuf>,
    ) -> StateResult<bool> {
        Ok(self.origin == HomeOrigin::DefaultOrManaged
            || self.has_service_registration()?
            || self.matches_default_root(&default_root()?)?)
    }

    fn has_service_registration(&self) -> StateResult<bool> {
        if !self.daemon_run_exists()? {
            return Ok(false);
        }
        // Reserve the account scope even if a registration record is unreadable.
        match fs::symlink_metadata(self.run_dir().join("service.json")) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    fn matches_default_root(&self, default: &Path) -> StateResult<bool> {
        if self.root == default {
            return Ok(true);
        }
        match self.root.canonicalize() {
            Ok(root) => match default.canonicalize() {
                Ok(default) => Ok(root == default),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
                Err(error) => Err(error.into()),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    /// Open an explicit state root. Its parent must exist and contain no symlinks/reparse points.
    /// # Errors
    /// Rejects unsafe paths and inaccessible or insufficiently private directories.
    pub fn open(root: PathBuf) -> StateResult<Self> {
        Self::open_with_origin(root, HomeOrigin::Explicit)
    }

    /// Open the state root of a daemon launched by its user supervisor.
    /// # Errors
    /// Rejects unsafe paths and inaccessible or insufficiently private directories.
    pub fn open_service_root(root: PathBuf) -> StateResult<Self> {
        Self::open_with_origin(root, HomeOrigin::DefaultOrManaged)
    }

    fn open_with_origin(root: PathBuf, origin: HomeOrigin) -> StateResult<Self> {
        storage::private_dir(&root)?;
        storage::private_dir(&root.join("profiles"))?;
        storage::private_dir(&root.join("run"))?;
        Ok(Self { root, origin })
    }

    #[must_use]
    pub fn run_dir(&self) -> PathBuf {
        self.root.join("run")
    }

    pub(crate) fn daemon_lock(&self) -> StateResult<Lock> {
        storage::lock(&self.run_dir().join("daemon.lock"))
    }

    pub(crate) fn daemon_run_exists(&self) -> StateResult<bool> {
        Ok(self.exists()? && storage::directory_exists(&self.run_dir())?)
    }

    #[cfg(windows)]
    pub(crate) fn publish_pipe_nonce(&self, nonce: Uuid) -> StateResult<()> {
        storage::save(
            &self.run_dir().join("ipc.json"),
            Format::Json,
            &PipeEndpoint { nonce },
            true,
        )
    }

    #[cfg(windows)]
    pub(crate) fn pipe_nonce(&self) -> StateResult<Option<Uuid>> {
        Ok(
            storage::load::<PipeEndpoint>(&self.run_dir().join("ipc.json"), Format::Json)?
                .map(|pipe| pipe.nonce),
        )
    }

    /// Return the manifest path recorded by a prior user service install.
    /// # Errors
    /// Rejects unsafe or invalid local registration state.
    pub fn service_manifest(&self) -> StateResult<Option<PathBuf>> {
        if !self.daemon_run_exists()? {
            return Ok(None);
        }
        Ok(
            storage::load::<ServiceManifest>(&self.run_dir().join("service.json"), Format::Json)?
                .and_then(|m| m.path),
        )
    }

    /// Record a managed registration, with its manifest path on file-based supervisors.
    /// # Errors
    /// Rejects unsafe local registration paths or storage failures.
    pub fn record_service_registration(&self, path: Option<&Path>) -> StateResult<()> {
        storage::save(
            &self.run_dir().join("service.json"),
            Format::Json,
            &ServiceManifest {
                path: path.map(Path::to_owned),
            },
            true,
        )
    }

    /// Clear the managed registration record after uninstall.
    /// # Errors
    /// Rejects unsafe local registration paths or storage failures.
    pub fn clear_service_registration(&self) -> StateResult<()> {
        if self.daemon_run_exists()? {
            storage::remove(&self.run_dir().join("service.json"))?;
        }
        Ok(())
    }

    pub(crate) fn daemon_log(&self) -> StateResult<Vec<String>> {
        if !self.daemon_run_exists()? {
            return Ok(Vec::new());
        }
        Ok(
            storage::load::<DaemonLog>(&self.run_dir().join("daemon-log.json"), Format::Json)?
                .unwrap_or_default()
                .entries,
        )
    }

    pub(crate) fn log_daemon(&self, event: &str) -> StateResult<()> {
        let mut entries = self.daemon_log()?;
        if entries.len() >= 256 {
            entries.drain(..=entries.len() - 256);
        }
        entries.push(event.to_owned());
        storage::save(
            &self.run_dir().join("daemon-log.json"),
            Format::Json,
            &DaemonLog { entries },
            true,
        )
    }

    /// Load global CLI configuration, defaulting when not yet initialized.
    /// # Errors
    /// Rejects unsafe/invalid/future state.
    pub fn config(&self) -> StateResult<Config> {
        if !self.exists()? {
            return Ok(Config::default());
        }
        let config: Config =
            storage::load(&self.root.join("config.toml"), Format::Toml)?.unwrap_or_default();
        if let Some(alias) = &config.active_profile {
            alias.parse::<ProfileAlias>()?;
        }
        Ok(config)
    }

    /// Update global configuration while holding its root lock.
    /// # Errors
    /// Returns lock contention and storage/validation errors.
    pub fn update_config(&self, change: impl FnOnce(&mut Config)) -> StateResult<()> {
        let _lock = self.lock()?;
        let mut config = self.config()?;
        change(&mut config);
        if let Some(alias) = &config.active_profile {
            alias.parse::<ProfileAlias>()?;
        }
        storage::save(&self.root.join("config.toml"), Format::Toml, &config, true)
    }

    /// Load persisted upgrade state if present.
    /// # Errors
    /// Rejects unsafe/invalid/future state.
    pub fn upgrade(&self) -> StateResult<Option<UpgradeState>> {
        if !self.exists()? {
            return Ok(None);
        }
        storage::load(&self.root.join("upgrade.json"), Format::Json)
    }

    /// Open the fixed upgrade journal lock without waiting on another process.
    /// # Errors
    /// Returns lock contention or storage errors.
    pub fn lock_upgrade(&self) -> StateResult<UpgradeLock<'_>> {
        let lock = storage::lock(&self.run_dir().join("upgrade.lock"))?;
        self.upgrade()?;
        Ok(UpgradeLock {
            home: self,
            _lock: lock,
        })
    }

    /// Lock an existing journal for uninstall without initializing a missing state root.
    /// # Errors
    /// Returns lock contention, invalid local state, or storage errors.
    pub fn lock_upgrade_if_present(&self) -> StateResult<Option<UpgradeLock<'_>>> {
        self.ensure_existing_run()?
            .then(|| self.lock_upgrade())
            .transpose()
    }

    /// Exclude daemon startup after the control endpoint has confirmed shutdown.
    /// # Errors
    /// Returns lock contention or storage errors.
    pub fn guard_daemon_startup(&self) -> StateResult<DaemonStartupGuard> {
        self.guard_startup(false)
    }

    /// Exclude daemon startup for uninstall without initializing a missing root.
    /// # Errors
    /// Returns lock contention or storage errors.
    pub fn guard_daemon_startup_if_present(
        &self,
        registered: bool,
    ) -> StateResult<Option<DaemonStartupGuard>> {
        self.ensure_existing_run()?
            .then(|| self.guard_startup(registered))
            .transpose()
    }

    fn ensure_existing_run(&self) -> StateResult<bool> {
        if !self.exists()? {
            return Ok(false);
        }
        storage::private_dir(&self.run_dir())?;
        Ok(true)
    }

    fn guard_startup(&self, registered: bool) -> StateResult<DaemonStartupGuard> {
        let user_lock = if registered || self.needs_account_lock(account_default_state_root)? {
            let dir = daemon_user_lock_dir()?;
            storage::private_dir(&dir)?;
            Some(storage::lock(&dir.join("instance.lock"))?)
        } else {
            None
        };
        Ok(DaemonStartupGuard {
            home: self.clone(),
            _user: user_lock,
            _state: self.daemon_lock()?,
        })
    }

    /// Confirm a stopped daemon has no active claims while holding the startup guard.
    /// # Errors
    /// Rejects untrusted configuration, profiles or ledgers.
    pub fn stopped_daemon_upgrade_idle(&self) -> StateResult<bool> {
        self.daemon_drain_idle(&[])
            .map_err(|_| StateError::ProfileLedgerUnreadable)
    }

    pub(crate) fn daemon_drain_idle(&self, live: &[&ProfileState]) -> StateResult<bool> {
        use std::collections::BTreeSet;

        self.config()?;
        let profiles = self.root.join("profiles");
        if !storage::directory_exists(&profiles)? {
            return Err(StateError::UnsafePath);
        }
        // The loaded set can omit profiles after a failed startup or reload.
        // Retain it as well so a running profile's vanished directory blocks drain.
        let mut dirs: BTreeSet<_> = live.iter().map(|profile| profile.dir.clone()).collect();
        for entry in fs::read_dir(profiles)? {
            let path = entry?.path();
            let metadata = fs::symlink_metadata(&path)?;
            storage::reject_link(&metadata)?;
            if metadata.is_dir() {
                dirs.insert(path);
            }
        }
        let mut pending = false;
        for dir in dirs {
            let profile = ProfileState { dir };
            // An inactive or pending-enrollment directory can still have a ledger.
            // Validate both documents even when the profile is not active.
            profile.active_profile()?;
            match profile.ledger() {
                Ok(ledger) => pending |= ledger.blocks_drain(),
                Err(StateError::ExecutionUpgradePending) => pending = true,
                Err(error) => return Err(error),
            }
        }
        Ok(!pending)
    }

    /// Run the supported forward migration pass for config, profiles and ledgers.
    /// The first on-disk schema is v1, which already has the current shape. Future
    /// versions migrate older documents here before normal startup opens them.
    /// # Errors
    /// Rejects unsafe, invalid or future state.
    pub fn migrate_upgrade_state(&self) -> StateResult<()> {
        self.config()?;
        for alias in self.profiles()? {
            self.profile(&alias)?.ledger()?;
        }
        Ok(())
    }

    /// Open and verify an already enrolled profile by its local alias.
    /// # Errors
    /// Returns an error for missing, unsafe or incompatible state.
    pub fn profile(&self, alias: &ProfileAlias) -> StateResult<ProfileState> {
        if !self.exists()? || !storage::directory_exists(&self.root.join("profiles"))? {
            return Err(StateError::ProfileMissing);
        }
        let state = self.profile_path(alias);
        state.profile()?;
        Ok(state)
    }

    fn lock(&self) -> StateResult<Lock> {
        storage::lock_state(&self.root.join(".state.lock"))
    }

    fn try_lock(&self) -> StateResult<Lock> {
        storage::lock(&self.root.join(".state.lock"))
    }

    fn profile_path(&self, alias: &ProfileAlias) -> ProfileState {
        ProfileState {
            dir: self.root.join("profiles").join(alias.as_str()),
        }
    }

    fn check_alias(&self, alias: &ProfileAlias) -> StateResult<()> {
        let profiles = self.root.join("profiles");
        storage::private_dir(&profiles)?;
        for entry in fs::read_dir(profiles)? {
            let name = entry?.file_name();
            if name.to_string_lossy().eq_ignore_ascii_case(alias.as_str()) && name != alias.as_str()
            {
                return Err(StateError::AliasCollision);
            }
        }
        Ok(())
    }
}

fn platform_state_root(base: &Path) -> PathBuf {
    #[cfg(windows)]
    let suffix = "OwlSpace";
    #[cfg(target_os = "macos")]
    let suffix = "Library/Application Support/OwlSpace";
    #[cfg(not(any(windows, target_os = "macos")))]
    let suffix = ".local/state/owlspace";
    base.join(suffix)
}

fn account_default_state_root() -> StateResult<PathBuf> {
    #[cfg(test)]
    tests::ACCOUNT_DEFAULT_LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
    #[cfg(windows)]
    let base = windows_acl::local_app_data()?;
    #[cfg(unix)]
    let base = account_home(rustix::process::geteuid().as_raw())?;
    Ok(platform_state_root(&base))
}

#[cfg(unix)]
fn daemon_user_lock_dir() -> StateResult<PathBuf> {
    use std::os::unix::fs::MetadataExt as _;

    let uid = rustix::process::geteuid().as_raw();
    // Always use the account database, so foreground runs and user services
    // share one lock even when HOME or XDG_RUNTIME_DIR is absent or overridden.
    let home = account_home(uid)?.canonicalize()?;
    let metadata = home.metadata()?;
    if !metadata.is_dir() || metadata.uid() != uid || metadata.mode() & 0o022 != 0 {
        return Err(StateError::PrivatePermissions);
    }
    Ok(home.join(".owlspace-daemon"))
}

#[cfg(unix)]
fn account_home(uid: u32) -> StateResult<PathBuf> {
    use std::{
        os::unix::ffi::OsStrExt as _,
        process::{Command, Stdio},
    };

    let uid = uid.to_string();
    let lookup = |tool, arguments: &[&str]| {
        Command::new(tool)
            .env_clear()
            .args(arguments)
            .stdin(Stdio::null())
            .output()
    };
    #[cfg(target_os = "macos")]
    let result = lookup("/usr/bin/dscacheutil", &["-q", "user", "-a", "uid", &uid]);
    #[cfg(not(target_os = "macos"))]
    let result = lookup("/usr/bin/getent", &["passwd", &uid]).or_else(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            lookup("/bin/getent", &["passwd", &uid])
        } else {
            Err(error)
        }
    });
    let record = match result {
        Ok(output) if output.status.success() => output.stdout,
        Ok(_) => return Err(StateError::HomeUnavailable),
        #[cfg(not(target_os = "macos"))]
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::read("/etc/passwd")?,
        Err(error) => return Err(error.into()),
    };
    let home = home_from_account_record(&record, &uid).ok_or(StateError::HomeUnavailable)?;
    let home = Path::new(std::ffi::OsStr::from_bytes(home));
    if !home.is_absolute() {
        return Err(StateError::HomeUnavailable);
    }
    Ok(home.to_owned())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn home_from_account_record<'a>(record: &'a [u8], uid: &str) -> Option<&'a [u8]> {
    record
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.trim_ascii_start().starts_with(b"#"))
        .find_map(|line| {
            let mut fields = line.split(|&byte| byte == b':');
            if fields.nth(2)? != uid.as_bytes() {
                return None;
            }
            let home = fields.nth(2)?;
            (fields.next().is_some() && fields.next().is_none()).then_some(home)
        })
}

#[cfg(all(test, unix, not(target_os = "macos")))]
#[test]
fn passwd_lookup_requires_the_exact_uid_and_seven_fields() {
    let passwd = b"\n# bogus:x:100:100::/wrong:/bin/sh\n\
                   other:x:1000:1000::/home/other:/bin/sh\n\n\
                   truncated:x:100:100::/wrong\n\
                   excess:x:100:100::/wrong:/bin/sh:extra\n\
                   account:x:100:100::/home/account:/bin/sh\n";
    assert_eq!(
        home_from_account_record(passwd, "100"),
        Some(b"/home/account".as_slice())
    );
    assert_eq!(
        home_from_account_record(passwd, "1000"),
        Some(b"/home/other".as_slice())
    );
    assert_eq!(home_from_account_record(passwd, "10"), None);
}

#[cfg(target_os = "macos")]
fn home_from_account_record<'a>(record: &'a [u8], uid: &str) -> Option<&'a [u8]> {
    let lines = || record.split(|&byte| byte == b'\n');
    let found = lines().find_map(|line| line.strip_prefix(b"uid: "))?;
    if found != uid.as_bytes() {
        return None;
    }
    lines().find_map(|line| line.strip_prefix(b"dir: "))
}

#[cfg(windows)]
fn daemon_user_lock_dir() -> StateResult<PathBuf> {
    Ok(windows_acl::user_profile()?.join(".owlspace-daemon"))
}

#[cfg(not(windows))]
fn user_home() -> StateResult<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or(StateError::HomeUnavailable)
}

#[cfg(windows)]
#[derive(Deserialize, Serialize)]
struct PipeEndpoint {
    nonce: Uuid,
}

#[derive(Deserialize, Serialize)]
struct ServiceManifest {
    path: Option<PathBuf>,
}

#[derive(Default, Deserialize, Serialize)]
struct DaemonLog {
    entries: Vec<String>,
}

/// Private storage for one profile. Root and profile locks are never unlinked.
#[derive(Clone, Debug)]
pub struct ProfileState {
    dir: PathBuf,
}

impl ProfileState {
    #[must_use]
    pub(crate) fn state_root(&self) -> Option<&Path> {
        self.dir.parent().and_then(Path::parent)
    }

    pub(crate) fn builtin_workspace(
        &self,
        machine: Uuid,
        workspace: Uuid,
        agent: Uuid,
        create: bool,
    ) -> StateResult<PathBuf> {
        let mut path = self
            .state_root()
            .ok_or(StateError::UnsafePath)?
            .canonicalize()?;
        for component in [
            "workspaces",
            &machine.to_string(),
            &workspace.to_string(),
            &agent.to_string(),
            "work",
        ] {
            path.push(component);
            if create {
                storage::private_dir(&path)?;
            } else if !storage::directory_exists(&path)? {
                return Err(StateError::UnsafePath);
            }
        }
        Ok(path)
    }

    /// Read profile identity and its persisted credential backend.
    /// # Errors
    /// Returns missing, unsafe, invalid or future state errors.
    pub fn profile(&self) -> StateResult<Profile> {
        let profile: Profile = self.active_profile()?.ok_or(StateError::ProfileMissing)?;
        Ok(profile)
    }

    fn active_profile(&self) -> StateResult<Option<Profile>> {
        if !storage::directory_exists(&self.dir)? {
            return Ok(None);
        }
        let profile: Option<Profile> = storage::load(&self.dir.join("profile.toml"), Format::Toml)?;
        if let Some(profile) = &profile {
            profile.validate()?;
        }
        Ok(profile)
    }

    fn lock(&self) -> StateResult<Lock> {
        storage::lock_state(&self.dir.join(".state.lock"))
    }

    fn try_lock(&self) -> StateResult<Lock> {
        storage::lock(&self.dir.join(".state.lock"))
    }
}
