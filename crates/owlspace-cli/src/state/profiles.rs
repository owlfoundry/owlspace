use std::fs;

use owlspace_client::MachineClient;
use owlspace_types::fleet::{DiscoveredFolder, FolderInventory};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    DaemonStartupGuard, Lock, Profile, ProfileAlias, ProfileState, StateError, StateHome,
    StateResult,
    storage::{self, Format},
};

const PROJECTS: &str = "projects.json";
const REMOVAL: &str = "profile-removal.json";
const PROFILE_DATA: &[&str] = &[
    "pats.json",
    "native-keys.json",
    PROJECTS,
    "agents.synced.toml",
    "ledger.json",
    "threads.json",
    "enrollment.json",
];

/// Maximum number of discovered folders in one Machine report.
pub use owlspace_types::fleet::MAX_MACHINE_FOLDERS;

#[derive(Deserialize, Serialize)]
struct RemovalMarker {
    installation_id: Uuid,
    operation_id: Uuid,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LocalFolder {
    #[serde(flatten)]
    pub directory: DiscoveredFolder,
}

#[derive(Default, Deserialize, Serialize)]
struct FolderIndex {
    // The original index is retained so manual discovery entries survive the upgrade.
    #[serde(rename = "projects")]
    folders: Vec<LocalFolder>,
}

impl StateHome {
    /// Return sorted, activated profile aliases without modifying local state.
    /// # Errors
    /// Rejects invalid or unsafe profile state.
    pub fn profiles(&self) -> StateResult<Vec<ProfileAlias>> {
        let dir = self.root.join("profiles");
        if !self.exists()? || !storage::directory_exists(&dir)? {
            return Ok(Vec::new());
        }
        let mut aliases = Vec::new();
        for entry in fs::read_dir(dir)? {
            if let Ok(alias) = entry?.file_name().to_string_lossy().parse::<ProfileAlias>()
                && self.profile_path(&alias).active_profile()?.is_some()
            {
                aliases.push(alias);
            }
        }
        aliases.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
        Ok(aliases)
    }

    /// Select the implicit CLI profile, or clear the selection. The daemon still loads all profiles.
    /// # Errors
    /// Rejects inactive profiles, lock contention and invalid configuration.
    pub fn set_active_profile(&self, alias: Option<&ProfileAlias>) -> StateResult<Option<Profile>> {
        if alias.is_none() && !self.exists()? {
            return Ok(None);
        }
        let _root_lock = self.lock()?;
        let profile = alias
            .map(|alias| self.profile(alias)?.profile())
            .transpose()?;
        let mut config = self.config()?;
        let active = alias.map(ToString::to_string);
        if config.active_profile != active {
            config.active_profile = active;
            storage::save(&self.root.join("config.toml"), Format::Toml, &config, true)?;
        }
        Ok(profile)
    }

    // Unlike the interactive profile list, enumerate candidates without opening them:
    // one malformed profile must not prevent other profiles from running.
    pub(crate) fn daemon_profile_candidates(&self) -> StateResult<Vec<ProfileAlias>> {
        let mut aliases = Vec::new();
        for entry in fs::read_dir(self.root.join("profiles"))? {
            if let Ok(alias) = entry?.file_name().to_string_lossy().parse::<ProfileAlias>() {
                aliases.push(alias);
            }
        }
        aliases.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
        Ok(aliases)
    }

    /// Remove a profile while excluding concurrent daemon startup.
    /// # Errors
    /// Rejects a live daemon, pending recovery, or stale/unsafe profile state.
    pub fn remove_stopped_profile(
        &self,
        alias: &ProfileAlias,
        installation: Uuid,
        purge_data: bool,
    ) -> StateResult<Profile> {
        let _daemon = self.daemon_lock()?;
        self.remove_profile(alias, installation, purge_data)
    }
}

/// A validated local purge, fenced until cleanup finishes or the caller aborts.
pub struct PreparedPurge<'a> {
    home: &'a StateHome,
    candidates: Vec<PurgeCandidate>,
    _root_lock: Lock,
}

struct PurgeCandidate {
    alias: ProfileAlias,
    state: ProfileState,
    profile: Option<Profile>,
    _lock: Lock,
    _enrollment: Lock,
    _project_report: Lock,
}

impl DaemonStartupGuard {
    /// Validate all local profile state before deregistering the service or purging data.
    /// # Errors
    /// Rejects a pending enrollment, an unreadable/unsettled profile, or lock contention.
    pub fn prepare_purge(&self) -> StateResult<PreparedPurge<'_>> {
        let home = &self.home;
        let root_lock = home.try_lock()?;
        // This explicit exclusive operation keeps preflight valid through service
        // deregistration and cleanup. All acquisitions are fail-fast: root state,
        // then each profile's enrollment operation, project report, and state.
        let mut candidates = Vec::new();
        for alias in home.purge_candidates()? {
            let state = home.profile_path(&alias);
            let inspected = (|| {
                let enrollment = state.try_lock_enrollment()?;
                let project_report = state.try_lock_folder_report()?;
                let lock = state.try_lock()?;
                if let Some(profile) = home.purge_pending_enrollment(&alias)? {
                    return Err(StateError::PendingEnrollment {
                        alias: alias.clone(),
                        machine_id: profile.machine_id,
                        origin: profile.origin().to_owned(),
                    });
                }
                let profile = state.active_profile()?;
                state.check_removal_ledger()?;
                if profile.is_none() {
                    state.check_retired_profile()?;
                }
                Ok((lock, enrollment, project_report, profile))
            })();
            let (lock, enrollment, project_report, profile) =
                inspected.map_err(|error| purge_profile_error(&alias, error))?;
            candidates.push(PurgeCandidate {
                alias,
                state,
                profile,
                _lock: lock,
                _enrollment: enrollment,
                _project_report: project_report,
            });
        }
        Ok(PreparedPurge {
            home,
            candidates,
            _root_lock: root_lock,
        })
    }
}

impl PreparedPurge<'_> {
    /// Purge the validated inactive state, retaining lock files and unrelated directories.
    /// # Errors
    /// Returns credential store or filesystem failures.
    pub fn purge_data(self) -> StateResult<Vec<(ProfileAlias, Profile)>> {
        for candidate in &self.candidates {
            let removal = if candidate.profile.is_some() {
                self.home
                    .remove_profile_locked(&candidate.state, true, None)
            } else {
                storage::remove(&candidate.state.dir.join("agents.local.toml"))
            };
            removal.map_err(|error| purge_profile_error(&candidate.alias, error))?;
        }
        for name in [
            "run/daemon-log.json",
            "run/ipc.json",
            "config.toml",
            "upgrade.json",
        ] {
            storage::remove(&self.home.root.join(name))?;
        }
        Ok(self
            .candidates
            .into_iter()
            .filter_map(|candidate| candidate.profile.map(|profile| (candidate.alias, profile)))
            .collect())
    }
}

impl StateHome {
    /// Remove local profile state and credentials after checking the recovery ledger.
    /// User runtime overrides remain unless explicitly purged. The lock inode remains.
    /// # Errors
    /// Rejects pending recovery, an unreadable ledger, lock contention, and storage failures.
    pub fn remove_profile(
        &self,
        alias: &ProfileAlias,
        installation_id: Uuid,
        purge_data: bool,
    ) -> StateResult<Profile> {
        self.remove_profile_inner(alias, installation_id, purge_data, None)
    }

    /// Remove the profile only while an exact IPC drain operation owns its marker.
    /// # Errors
    /// Rejects an abandoned or superseded drain and any ordinary removal errors.
    pub fn remove_drained_profile(
        &self,
        alias: &ProfileAlias,
        installation_id: Uuid,
        operation_id: Uuid,
        purge_data: bool,
    ) -> StateResult<Profile> {
        self.remove_profile_inner(alias, installation_id, purge_data, Some(operation_id))
    }

    fn remove_profile_inner(
        &self,
        alias: &ProfileAlias,
        installation_id: Uuid,
        purge_data: bool,
        operation_id: Option<Uuid>,
    ) -> StateResult<Profile> {
        // Use the same fail-fast order as purge before validating the installation.
        let _root_lock = self.try_lock()?;
        let state = self.profile(alias)?;
        let _enrollment = state.try_lock_enrollment()?;
        let _project_report = state.try_lock_folder_report()?;
        let _profile_lock = state.try_lock()?;
        let profile = state.profile()?;
        if profile.installation_id != installation_id
            || (operation_id.is_some() && state.drain_owner(installation_id)? != operation_id)
        {
            return Err(StateError::InvalidState);
        }
        state.check_removal_ledger()?;
        self.remove_profile_locked(&state, purge_data, Some(alias))?;
        Ok(profile)
    }

    fn remove_profile_locked(
        &self,
        state: &ProfileState,
        purge_data: bool,
        clear_selection: Option<&ProfileAlias>,
    ) -> StateResult<()> {
        state.remove_credentials()?;
        if purge_data {
            storage::remove(&state.dir.join("agents.local.toml"))?;
        }
        for name in PROFILE_DATA {
            storage::remove(&state.dir.join(name))?;
        }
        // A whole-root purge removes config.toml after checking every profile.
        if let Some(alias) = clear_selection {
            let mut config = self.config()?;
            if config.active_profile.as_deref() == Some(alias.as_str()) {
                config.active_profile = None;
                storage::save(&self.root.join("config.toml"), Format::Toml, &config, true)?;
            }
        }
        storage::remove(&state.dir.join("profile.toml"))?;
        // An obsolete marker cannot block a new installation of the same alias.
        let _ = storage::remove(&state.dir.join(REMOVAL));
        Ok(())
    }

    fn purge_candidates(&self) -> StateResult<Vec<ProfileAlias>> {
        let dir = self.root.join("profiles");
        if !storage::directory_exists(&dir)? {
            return Ok(Vec::new());
        }
        let mut aliases = Vec::new();
        for entry in fs::read_dir(dir)? {
            let name = entry?.file_name();
            if let Ok(alias) = name
                .to_string_lossy()
                .to_ascii_lowercase()
                .parse::<ProfileAlias>()
            {
                if name != alias.as_str() {
                    return Err(purge_profile_error(&alias, StateError::InvalidState));
                }
                aliases.push(alias);
            }
        }
        aliases.sort_unstable_by(|a, b| a.as_str().cmp(b.as_str()));
        Ok(aliases)
    }

    fn purge_pending_enrollment(&self, alias: &ProfileAlias) -> StateResult<Option<Profile>> {
        match self.pending_enrollment_profile(alias) {
            Ok(profile) => Ok(Some(profile)),
            Err(StateError::ProfileMissing) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

fn purge_profile_error(alias: &ProfileAlias, source: StateError) -> StateError {
    StateError::PurgeProfile {
        alias: alias.clone(),
        source: Box::new(source),
    }
}

impl ProfileState {
    fn check_removal_ledger(&self) -> StateResult<()> {
        match self.ledger() {
            Ok(ledger) if !ledger.has_pending_recovery() => Ok(()),
            Ok(_) | Err(StateError::ExecutionUpgradePending) => {
                Err(StateError::ProfileRecoveryPending)
            }
            Err(_) => Err(StateError::ProfileLedgerUnreadable),
        }
    }

    fn check_retired_profile(&self) -> StateResult<()> {
        // A removed profile can keep its lock, integration assets and runtime overrides.
        // State requiring an installation identity is not safe to clear without that identity.
        for name in PROFILE_DATA {
            match fs::symlink_metadata(self.dir.join(name)) {
                Ok(_) => return Err(StateError::InvalidState),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(error) => return Err(error.into()),
            }
        }
        let credentials = self.dir.join("credentials");
        if storage::directory_exists(&credentials)? && fs::read_dir(credentials)?.next().is_some() {
            return Err(StateError::InvalidState);
        }
        Ok(())
    }

    pub(crate) fn drain_owner(&self, installation_id: Uuid) -> StateResult<Option<Uuid>> {
        Ok(
            storage::load::<RemovalMarker>(&self.dir.join(REMOVAL), Format::Json)?
                .filter(|marker| marker.installation_id == installation_id)
                .map(|marker| marker.operation_id),
        )
    }

    pub(crate) fn mark_drained(
        &self,
        installation_id: Uuid,
        operation_id: Uuid,
        drained: bool,
    ) -> StateResult<()> {
        let _lock = self.lock()?;
        if self.profile()?.installation_id != installation_id {
            return Err(StateError::InvalidState);
        }
        if drained {
            storage::save(
                &self.dir.join(REMOVAL),
                Format::Json,
                &RemovalMarker {
                    installation_id,
                    operation_id,
                },
                true,
            )
        } else if self.drain_owner(installation_id)? == Some(operation_id) {
            storage::remove(&self.dir.join(REMOVAL))
        } else {
            Err(StateError::InvalidState)
        }
    }

    /// Read manually registered folders on this Machine.
    /// # Errors
    /// Rejects invalid or unsafe state.
    pub fn folders(&self) -> StateResult<Vec<LocalFolder>> {
        Ok(
            storage::load::<FolderIndex>(&self.dir.join(PROJECTS), Format::Json)?
                .unwrap_or_default()
                .folders,
        )
    }

    /// Read the same discovered inventory that the daemon publishes.
    /// # Errors
    /// Rejects invalid or unsafe profile and discovery configuration.
    pub async fn discover_folders(&self) -> StateResult<FolderInventory> {
        self.scan_folders(self.folders()?).await
    }

    async fn scan_folders(&self, manual: Vec<LocalFolder>) -> StateResult<FolderInventory> {
        let root = self.state_root().ok_or(StateError::UnsafePath)?;
        let roots = StateHome::read_only(root.to_owned())?.config()?.scan_roots;
        Ok(
            crate::daemon::folders::discover(manual, roots, root.join("workspaces"))
                .await
                .content,
        )
    }

    /// Apply and publish a complete local Machine folder inventory, without dropping concurrent edits.
    /// # Errors
    /// Returns errors from selection, storage and Core. Uncertain updates require reconciliation.
    pub async fn update_folders<T>(
        &self,
        machine: &MachineClient,
        installation_id: Uuid,
        change: impl FnOnce(&mut Vec<LocalFolder>) -> Result<T, StateError>,
    ) -> StateResult<T> {
        self.edit_folders(Some(machine), installation_id, change)
            .await
    }

    /// Save a manual discovery entry when the running daemon owns publication of the full directory set.
    /// # Errors
    /// Rejects stale installation identity, lock contention, and invalid local state.
    pub async fn stage_folders<T>(
        &self,
        installation_id: Uuid,
        change: impl FnOnce(&mut Vec<LocalFolder>) -> Result<T, StateError>,
    ) -> StateResult<T> {
        self.edit_folders(None, installation_id, change).await
    }

    async fn edit_folders<T>(
        &self,
        machine: Option<&MachineClient>,
        installation_id: Uuid,
        change: impl FnOnce(&mut Vec<LocalFolder>) -> Result<T, StateError>,
    ) -> StateResult<T> {
        // Both edit paths take the fail-fast report lock before profile state.
        // Keep edits and removal serialized while allowing unrelated state writes
        // during the complete inventory PUT.
        let _report = self.try_lock_folder_report()?;
        let lock = self.lock()?;
        if self.profile()?.installation_id != installation_id {
            return Err(StateError::InvalidState);
        }
        let mut folders = self.folders()?;
        let previous = machine.map(|_| folders.clone());
        let output = change(&mut folders)?;
        let _lock = if let Some((machine, previous)) = machine.zip(previous) {
            drop(lock);
            let report = self.scan_folders(folders.clone()).await?;
            machine.put_folder_inventory(&report).await?;
            let lock = self.lock().map_err(|_| StateError::FolderReportCommitted)?;
            // Older CLIs may edit the index without the report lock. Do not
            // overwrite their committed local change with this older snapshot.
            if self.profile().map(|profile| profile.installation_id).ok() != Some(installation_id)
                || self
                    .folders()
                    .map_err(|_| StateError::FolderReportCommitted)?
                    != previous
            {
                return Err(StateError::FolderReportCommitted);
            }
            lock
        } else {
            lock
        };
        storage::save(
            &self.dir.join(PROJECTS),
            Format::Json,
            &FolderIndex { folders },
            true,
        )
        .map_err(|error| {
            if machine.is_some() {
                StateError::FolderReportCommitted
            } else {
                error
            }
        })?;
        Ok(output)
    }

    fn try_lock_folder_report(&self) -> StateResult<Lock> {
        storage::lock(&self.dir.join("project-report.lock"))
    }
}
