use std::fs;

use owlspace_client::MachineClient;
use owlspace_types::fleet::{ProjectDirectories, ProjectDirectory};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Profile, ProfileAlias, ProfileState, StateError, StateHome, StateResult,
    storage::{self, Format},
};

const PROJECTS: &str = "projects.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LocalProject {
    pub workspace_id: Option<Uuid>,
    #[serde(flatten)]
    pub directory: ProjectDirectory,
}

#[derive(Default, Deserialize, Serialize)]
struct ProjectIndex {
    projects: Vec<LocalProject>,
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
        let _root_lock = self.lock()?;
        let state = self.profile(alias)?;
        let _profile_lock = state.lock()?;
        let profile = state.profile()?;
        if profile.installation_id != installation_id {
            return Err(StateError::InvalidState);
        }
        let ledger = state
            .ledger()
            .map_err(|_| StateError::ProfileLedgerUnreadable)?;
        if ledger.has_pending_recovery() {
            return Err(StateError::ProfileRecoveryPending);
        }
        state.remove_credentials()?;
        if purge_data {
            storage::remove(&state.dir.join("agents.local.toml"))?;
        }
        for name in [
            "pats.json",
            "native-keys.json",
            PROJECTS,
            "agents.synced.toml",
            "ledger.json",
            "threads.json",
            "enrollment.json",
        ] {
            storage::remove(&state.dir.join(name))?;
        }
        let mut config = self.config()?;
        if config.active_profile.as_deref() == Some(alias.as_str()) {
            config.active_profile = None;
            storage::save(&self.root.join("config.toml"), Format::Toml, &config, true)?;
        }
        storage::remove(&state.dir.join("profile.toml"))?;
        Ok(profile)
    }
}

impl ProfileState {
    /// Read manually registered projects on this Machine.
    /// # Errors
    /// Rejects invalid or unsafe state.
    pub fn projects(&self) -> StateResult<Vec<LocalProject>> {
        Ok(
            storage::load::<ProjectIndex>(&self.dir.join(PROJECTS), Format::Json)?
                .unwrap_or_default()
                .projects,
        )
    }

    /// Apply and publish a complete local Machine project directory report, without dropping concurrent edits.
    /// # Errors
    /// Returns errors from selection, storage and Core. Uncertain updates require reconciliation.
    pub async fn update_projects<T>(
        &self,
        machine: &MachineClient,
        installation_id: Uuid,
        change: impl FnOnce(&mut Vec<LocalProject>) -> Result<T, StateError>,
    ) -> StateResult<T> {
        let _lock = self.lock()?;
        if self.profile()?.installation_id != installation_id {
            return Err(StateError::InvalidState);
        }
        let mut projects = self.projects()?;
        let output = change(&mut projects)?;
        let directories = projects
            .iter()
            .map(|project| project.directory.clone())
            .collect();
        machine
            .put_project_directories(&ProjectDirectories { directories })
            .await?;
        storage::save(
            &self.dir.join(PROJECTS),
            Format::Json,
            &ProjectIndex { projects },
            true,
        )
        .map_err(|_| StateError::ProjectReportCommitted)?;
        Ok(output)
    }
}
