//! Per-user, private, schema-versioned state. Writers hold a fixed lock across each transaction.

mod credentials;
mod enrollment;
mod ledger;
mod profiles;
mod runtime;
mod storage;
#[cfg(any(windows, test))]
mod windows_acl;

#[cfg(test)]
mod tests;

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    str::FromStr,
};

use owlspace_client::{ClientError, deployment_origin};
use owlspace_types::fleet::MachineKind;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

pub use credentials::{
    CredentialBackend, CredentialIdentity, CredentialStore, CredentialStoreMode, Secret, StoredPat,
};
pub use enrollment::EnrollmentOptions;
pub use ledger::{
    Attempt, AttemptKey, DeliveryLedger, InvocationIntent, PendingOutcome, RoutePin, ThreadKey,
    ThreadMap,
};
pub use profiles::LocalProject;
pub use runtime::{
    AgentConfigs, AgentKey, BindingConfig, EffectiveRuntimeConfig, merge_runtime_config,
};
use storage::{Format, Lock};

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
    #[error("profile is missing or not activated")]
    ProfileMissing,
    #[error("profile removal is blocked by unsettled delivery recovery records")]
    ProfileRecoveryPending,
    #[error("profile removal is blocked because its delivery ledger cannot be read safely")]
    ProfileLedgerUnreadable,
    #[error("native credential storage is unavailable")]
    CredentialStoreUnavailable,
    #[error("native credential storage operation failed")]
    CredentialStoreFailed,
    #[error(
        "file credential storage requires explicit consent; choose the file backend explicitly"
    )]
    FileConsentRequired,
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
    #[error("the project selection is missing, invalid, or ambiguous")]
    ProjectSelection,
    #[error("Core accepted the project directory report, but local state could not be saved")]
    ProjectReportCommitted,
    #[error("delivery attempt does not match its durable fence")]
    AttemptMismatch,
    #[error(transparent)]
    Client(#[from] ClientError),
}

impl From<io::Error> for StateError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.kind())
    }
}

/// A validated, portable local profile directory identifier.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileAlias(String);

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

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct UpgradeState {
    pub version: String,
    pub previous_version: Option<String>,
}

/// One per-user state root, with global state separate from each profile.
#[derive(Clone, Debug)]
pub struct StateHome {
    root: PathBuf,
}

impl StateHome {
    /// Resolve `OWLSPACE_HOME`, or the current OS user's default. Creates private state directories.
    /// # Errors
    /// Rejects unsafe paths, unavailable home directories and invalid permissions.
    pub fn discover() -> StateResult<Self> {
        let root = Self::discover_path()?;
        if std::env::var_os("OWLSPACE_HOME").is_none() {
            storage::ensure_parents(root.parent().ok_or(StateError::UnsafePath)?)?;
        }
        Self::open(root)
    }

    /// Locate local state without creating directories or acquiring locks.
    /// # Errors
    /// Rejects an unavailable home or unsafe existing state.
    pub fn discover_read_only() -> StateResult<Self> {
        let root = Self::discover_path()?;
        let home = Self { root };
        home.exists()?;
        Ok(home)
    }

    fn exists(&self) -> StateResult<bool> {
        match storage::directory_exists(&self.root) {
            Err(StateError::Io(io::ErrorKind::NotFound)) => Ok(false),
            result => result,
        }
    }

    fn discover_path() -> StateResult<PathBuf> {
        if let Some(root) = std::env::var_os("OWLSPACE_HOME") {
            return Ok(root.into());
        }
        #[cfg(target_os = "windows")]
        let root =
            PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(StateError::HomeUnavailable)?)
                .join("OwlSpace");
        #[cfg(target_os = "macos")]
        let root = user_home()?.join("Library/Application Support/OwlSpace");
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let root =
            match std::env::var_os("XDG_STATE_HOME").filter(|path| Path::new(path).is_absolute()) {
                Some(path) => PathBuf::from(path).join("owlspace"),
                None => user_home()?.join(".local/state/owlspace"),
            };
        Ok(root)
    }

    /// Open an explicit state root. Its parent must exist and contain no symlinks/reparse points.
    /// # Errors
    /// Rejects unsafe paths and inaccessible or insufficiently private directories.
    pub fn open(root: PathBuf) -> StateResult<Self> {
        storage::private_dir(&root)?;
        storage::private_dir(&root.join("profiles"))?;
        storage::private_dir(&root.join("run"))?;
        Ok(Self { root })
    }

    #[must_use]
    pub fn run_dir(&self) -> PathBuf {
        self.root.join("run")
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
        storage::load(&self.root.join("upgrade.json"), Format::Json)
    }

    /// Record upgrade state under the root lock.
    /// # Errors
    /// Returns lock contention and storage/validation errors.
    pub fn save_upgrade(&self, upgrade: &UpgradeState) -> StateResult<()> {
        let _lock = self.lock()?;
        self.upgrade()?;
        storage::save(&self.root.join("upgrade.json"), Format::Json, upgrade, true)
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

#[cfg(not(windows))]
fn user_home() -> StateResult<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or(StateError::HomeUnavailable)
}

/// Private storage for one profile. Root and profile locks are never unlinked.
#[derive(Clone, Debug)]
pub struct ProfileState {
    dir: PathBuf,
}

impl ProfileState {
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
        storage::lock(&self.dir.join(".state.lock"))
    }
}
