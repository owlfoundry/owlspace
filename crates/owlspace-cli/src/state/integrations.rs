use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use owlspace_types::fleet::AutoConnectHarness;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::harnesses;

use super::{
    CredentialIdentity, CredentialStore, Profile, ProfileAlias, ProfileState, Secret, StateError,
    StateHome, StateResult,
    storage::{self, Format},
};

const SKILL_PATH: &str = "skills/owlspace/SKILL.md";
const SKILL: &[u8] = include_bytes!("../../skills/owlspace/SKILL.md");
const HOOK_PATH: &str = if cfg!(windows) {
    "hooks/delivery-input.ps1"
} else {
    "hooks/delivery-input.sh"
};
const MANIFEST: &str = "integrate.json";
const OWNER: &str = ".integrate-owner.json";
const AUTO_CONNECT: &str = ".auto-connect.json";
const WARNINGS: &str = "integration-sync.json";

/// Locally selected native protocol and optional custom executable for an Agent.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegrationSelection {
    pub harness: String,
    pub channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exec: Option<IntegrationExec>,
}

/// A literal local executable and argument list. Neither is sourced from Core.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntegrationExec {
    pub executable: String,
    pub args: Vec<String>,
}

impl IntegrationSelection {
    /// Check that the local selection uses a known channel and a literal custom command.
    /// # Errors
    /// Rejects invalid harness selections and OwlSpace credentials in exec arguments.
    pub fn validate(&self) -> StateResult<()> {
        let harness = harnesses::find(&self.harness).ok_or(StateError::InvalidState)?;
        let valid = match (harness.is_exec(), &self.exec) {
            (true, Some(exec)) => {
                !exec.executable.trim().is_empty()
                    && std::iter::once(&exec.executable)
                        .chain(&exec.args)
                        .all(|item| {
                            !item.contains('\0')
                                && !["owls_agent_", "owls_machine_", "owls_pat_"]
                                    .iter()
                                    .any(|prefix| item.contains(prefix))
                        })
            }
            (true, None) | (false, Some(_)) => false,
            (false, None) => true,
        };
        if valid && harness.channel(&self.channel).is_some() {
            Ok(())
        } else {
            Err(StateError::InvalidState)
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Eq, PartialEq)]
struct Manifest {
    selection: IntegrationSelection,
    #[serde(default)]
    daemon_managed: bool,
    files: BTreeMap<String, String>,
    // Record the new digest before publishing the file. An interrupted install
    // or refresh can then identify precisely the bytes it intended to publish.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pending: BTreeMap<String, String>,
}

#[derive(Deserialize, Serialize)]
struct PendingAutoConnect {
    installation_id: Uuid,
    request_id: Uuid,
    harness: AutoConnectHarness,
    prior_credential: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    issued_credential: Option<String>,
    preparing_until: i64,
}

#[derive(Deserialize, Serialize)]
struct Owner {
    installation_id: Uuid,
}

#[derive(Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetState {
    Missing,
    Current,
    UpdateAvailable,
    Conflict,
    Drifted,
    Installed,
    Refreshed,
    Removed,
}

#[derive(Serialize)]
pub struct AssetObservation {
    pub path: &'static str,
    pub state: AssetState,
}

#[derive(Serialize)]
pub struct IntegrationReport {
    pub configured: bool,
    pub workspace_id: Uuid,
    pub agent_id: Uuid,
    pub files: Vec<AssetObservation>,
    pub skill_drifted: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct IntegrationWarning {
    pub profile: Option<String>,
    pub workspace_id: Option<Uuid>,
    pub agent_id: Option<Uuid>,
    pub reason: String,
}

#[derive(Default, Deserialize, Serialize)]
struct SyncWarnings {
    warnings: Vec<IntegrationWarning>,
}

#[derive(Default, Serialize)]
pub struct IntegrationHealth {
    pub skill_drifted: bool,
    pub drift: Vec<IntegrationReport>,
    pub warnings: Vec<IntegrationWarning>,
}

impl IntegrationWarning {
    fn new(
        profile: Option<&ProfileAlias>,
        workspace_id: Option<Uuid>,
        agent_id: Option<Uuid>,
        error: &StateError,
    ) -> Self {
        let reason = match error {
            StateError::UnsafePath | StateError::PrivatePermissions => "integration_unsafe_path",
            StateError::FutureSchema { .. } => "integration_future_schema",
            StateError::Locked => "integration_locked",
            StateError::InvalidState => "integration_invalid_state",
            _ => "integration_sync_failed",
        };
        Self {
            profile: profile.map(ToString::to_string),
            workspace_id,
            agent_id,
            reason: reason.into(),
        }
    }
}

/// Scope path built solely from an activated profile and typed UUIDs.
pub struct AgentIntegration<'a> {
    profile: &'a ProfileState,
    alias: &'a ProfileAlias,
    installation_id: Uuid,
    workspace: Uuid,
    agent: Uuid,
}

#[derive(Clone, Copy)]
enum Action<'a> {
    Inspect,
    Install(Option<&'a IntegrationSelection>, bool),
    Sync,
    Uninstall,
}

impl ProfileState {
    #[must_use]
    pub fn integration<'a>(
        &'a self,
        alias: &'a ProfileAlias,
        installation_id: Uuid,
        workspace: Uuid,
        agent: Uuid,
    ) -> AgentIntegration<'a> {
        AgentIntegration {
            profile: self,
            alias,
            installation_id,
            workspace,
            agent,
        }
    }
}

impl AgentIntegration<'_> {
    pub(super) fn root(&self, create: bool) -> StateResult<Option<PathBuf>> {
        let mut root = self.profile.dir.clone();
        for name in [
            "integrations".into(),
            self.workspace.to_string(),
            self.agent.to_string(),
        ] {
            root.push(name);
            if create {
                storage::private_dir(&root)?;
            } else if !storage::directory_exists(&root)? {
                return Ok(None);
            }
        }
        Ok(Some(root))
    }

    fn manifest(&self, root: &Path) -> StateResult<Option<Manifest>> {
        let mut manifest: Option<Manifest> = storage::load(&root.join(MANIFEST), Format::Json)?;
        if let Some(manifest) = &mut manifest {
            let owner: Option<Owner> = storage::load(&root.join(OWNER), Format::Json)?;
            if owner.is_none_or(|owner| owner.installation_id != self.installation_id) {
                return Err(StateError::InvalidState);
            }
            // Normalize previously persisted selections at the disk boundary only.
            if manifest.selection.harness == "agy" {
                manifest.selection.harness = "antigravity".into();
            }
            if manifest.selection.harness == "openclaw" && manifest.selection.channel == "gateway" {
                manifest.selection.channel = "gateway-ws".into();
            }
            manifest.selection.validate()?;
            if !manifest
                .files
                .iter()
                .chain(&manifest.pending)
                .all(|(path, hash)| {
                    matches!(path.as_str(), SKILL_PATH | HOOK_PATH)
                        && hash.len() == 64
                        && hash
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                })
            {
                return Err(StateError::InvalidState);
            }
        }
        Ok(manifest)
    }

    fn assets(&self) -> [(&'static str, Vec<u8>); 2] {
        let scope = format!(
            "--profile {} --workspace {} --agent {}",
            self.alias, self.workspace, self.agent
        );
        // Selectors contain only alias grammar and UUIDs. The adapter passes the claim fence as arguments.
        let hook = if cfg!(windows) {
            format!(
                "& owlspace {scope} --non-interactive --json delivery input @args\r\nexit $LASTEXITCODE\r\n"
            )
        } else {
            format!(
                "#!/bin/sh\nexec owlspace {scope} --non-interactive --json delivery input \"$@\"\n"
            )
        };
        [(SKILL_PATH, SKILL.to_vec()), (HOOK_PATH, hook.into_bytes())]
    }

    /// Inspect managed paths without creating directories or opening a write lock.
    /// # Errors
    /// Rejects unsafe paths and invalid integration state.
    pub fn inspect(&self) -> StateResult<IntegrationReport> {
        self.apply(Action::Inspect)
    }

    /// Read local runtime selection for this Agent without modifying state.
    /// # Errors
    /// Rejects unsafe paths and invalid integration state.
    pub fn selection(&self) -> StateResult<Option<IntegrationSelection>> {
        self.root(false)?
            .map(|root| self.manifest(&root))
            .transpose()
            .map(|manifest| manifest.flatten().map(|m| m.selection))
    }

    pub(crate) fn local_selection(&self) -> StateResult<Option<IntegrationSelection>> {
        Ok(self
            .root(false)?
            .map(|root| self.manifest(&root))
            .transpose()?
            .flatten()
            .filter(|manifest| !manifest.daemon_managed)
            .map(|manifest| manifest.selection))
    }

    fn credential_identity(&self) -> CredentialIdentity {
        CredentialIdentity::Agent {
            workspace_id: self.workspace,
            agent_id: self.agent,
        }
    }

    pub(crate) fn prepare_auto_connect(
        &self,
        profile: &Profile,
        request_id: Uuid,
        harness: AutoConnectHarness,
        expires_at: OffsetDateTime,
    ) -> StateResult<()> {
        auto_connect_selection(harness)?;
        let _lock = self.profile.lock()?;
        self.check_installation()?;
        let store = self.profile.credentials_for(profile);
        store.verify_replaceable_locked(self.credential_identity())?;
        let root = self.root(true)?.ok_or(StateError::InvalidState)?;
        self.manifest(&root)?;
        for (asset, _) in self.assets() {
            current_digest(&root, asset)?;
        }
        let path = root.join(AUTO_CONNECT);
        if let Some(previous) = self.auto_connect_journal(&root)?
            && previous.request_id == request_id
        {
            return Ok(());
        }
        let prior_credential = credential_fingerprint(&store, self.credential_identity())?;
        storage::save(
            &path,
            Format::Json,
            &PendingAutoConnect {
                installation_id: self.installation_id,
                request_id,
                harness,
                prior_credential,
                issued_credential: None,
                preparing_until: expires_at
                    .max(OffsetDateTime::now_utc() + time::Duration::seconds(45))
                    .unix_timestamp(),
            },
            true,
        )
    }

    pub(crate) fn has_pending_auto_connect(&self) -> StateResult<bool> {
        let Some(root) = self.root(false)? else {
            return Ok(false);
        };
        Ok(self.auto_connect_journal(&root)?.is_some())
    }

    pub(crate) fn auto_connect_preparing(&self) -> StateResult<bool> {
        let Some(root) = self.root(false)? else {
            return Ok(false);
        };
        Ok(self.auto_connect_journal(&root)?.is_some_and(|pending| {
            pending.preparing_until > OffsetDateTime::now_utc().unix_timestamp()
        }))
    }

    /// Write the issued credential only into the slot we observed before contacting Core.
    pub(crate) fn store_auto_connect(
        &self,
        profile: &Profile,
        request_id: Uuid,
        credential: &Secret,
    ) -> StateResult<bool> {
        let _lock = self.profile.lock()?;
        self.check_installation()?;
        let root = self.root(false)?.ok_or(StateError::InvalidState)?;
        let Some(mut pending) = self
            .auto_connect_journal(&root)?
            .filter(|pending| pending.request_id == request_id)
        else {
            return Ok(false);
        };
        let store = self.profile.credentials_for(profile);
        let identity = self.credential_identity();
        let current = credential_fingerprint(&store, identity)?;
        let issued = digest(credential.expose().as_bytes());
        if current.as_deref() == Some(&issued) && pending.issued_credential == current {
            return Ok(true);
        }
        if current != pending.prior_credential {
            return Ok(false);
        }
        if pending.issued_credential.as_deref() != Some(&issued) {
            // Journal the response fingerprint first: a manual connection is not proof of this claim.
            pending.issued_credential = Some(issued);
            storage::save(&root.join(AUTO_CONNECT), Format::Json, &pending, true)?;
        }
        store.put_indexed_locked(identity, Secret::new(credential.expose().to_owned()))?;
        Ok(true)
    }

    // None: no interrupted claim. Some(false): Core issued a credential that is not here.
    pub(crate) fn recover_auto_connect(&self, profile: &Profile) -> StateResult<Option<bool>> {
        let Some(root) = self.root(false)? else {
            return Ok(None);
        };
        if self.auto_connect_journal(&root)?.is_none() {
            return Ok(None);
        }
        let _lock = self.profile.lock()?;
        self.check_installation()?;
        let Some(pending) = self.auto_connect_journal(&root)? else {
            return Ok(None);
        };
        let store = self.profile.credentials_for(profile);
        let current = credential_fingerprint(&store, self.credential_identity())?;
        if current.is_none() || current == pending.prior_credential {
            return Ok(Some(false));
        }
        if current == pending.issued_credential {
            let selection = auto_connect_selection(pending.harness)?;
            self.apply_assets(Action::Install(Some(&selection), true))?;
        }
        storage::remove(&root.join(AUTO_CONNECT))?;
        Ok(Some(true))
    }

    fn auto_connect_journal(&self, root: &Path) -> StateResult<Option<PendingAutoConnect>> {
        let pending: Option<PendingAutoConnect> =
            storage::load(&root.join(AUTO_CONNECT), Format::Json)?;
        if pending
            .as_ref()
            .is_some_and(|intent| intent.installation_id != self.installation_id)
        {
            return Err(StateError::InvalidState);
        }
        Ok(pending)
    }

    fn check_installation(&self) -> StateResult<()> {
        if self.profile.profile()?.installation_id != self.installation_id {
            return Err(StateError::InvalidState);
        }
        Ok(())
    }

    /// Materialize the configured assets and optionally record a new local selection.
    /// # Errors
    /// Rejects unsafe paths, invalid state, and concurrent writers.
    pub fn install(
        &self,
        selection: Option<&IntegrationSelection>,
    ) -> StateResult<IntegrationReport> {
        self.apply(Action::Install(selection, false))
    }

    /// Refresh only recorded assets that still match their ownership digest.
    /// # Errors
    /// Rejects unsafe paths, invalid state, and concurrent writers.
    pub fn sync(&self) -> StateResult<IntegrationReport> {
        self.apply(Action::Sync)
    }

    /// Remove only recorded assets that still match their ownership digest.
    /// # Errors
    /// Rejects unsafe paths, invalid state, and concurrent writers.
    pub fn uninstall(&self) -> StateResult<IntegrationReport> {
        self.apply(Action::Uninstall)
    }

    fn apply(&self, action: Action<'_>) -> StateResult<IntegrationReport> {
        let writer = !matches!(action, Action::Inspect);
        let _profile_lock = writer.then(|| self.profile.lock()).transpose()?;
        if writer {
            self.check_installation()?;
        }
        self.apply_assets(action)
    }

    fn apply_assets(&self, action: Action<'_>) -> StateResult<IntegrationReport> {
        let writer = !matches!(action, Action::Inspect);
        let chosen = if let Action::Install(Some(selection), daemon_managed) = action {
            selection.validate()?;
            Some((selection, daemon_managed))
        } else {
            None
        };
        let root = self.root(chosen.is_some())?;
        let mut report = IntegrationReport {
            configured: false,
            workspace_id: self.workspace,
            agent_id: self.agent,
            files: Vec::new(),
            skill_drifted: false,
        };
        let Some(root) = root else {
            report
                .files
                .extend(self.assets().map(|(path, _)| AssetObservation {
                    path,
                    state: AssetState::Missing,
                }));
            return Ok(report);
        };
        let manifest_path = root.join(MANIFEST);
        let old = self.manifest(&root)?;
        let mut manifest = old.clone();
        if let Some((selection, daemon_managed)) = chosen
            && (!daemon_managed || old.as_ref().is_none_or(|manifest| manifest.daemon_managed))
        {
            let manifest = manifest.get_or_insert_with(|| Manifest {
                selection: selection.clone(),
                daemon_managed,
                files: BTreeMap::new(),
                pending: BTreeMap::new(),
            });
            manifest.selection = selection.clone();
            manifest.daemon_managed = daemon_managed;
        }
        report.configured = manifest.is_some();
        // Inspect every managed file before touching any asset or its ownership record.
        let mut observations = Vec::new();
        for (asset, desired) in self.assets() {
            let actual = current_digest(&root, asset)?;
            let desired_digest = digest(&desired);
            let state = asset_state(manifest.as_ref(), asset, actual.as_deref(), &desired_digest);
            observations.push((asset, desired, desired_digest, actual, state));
        }
        let mut persisted = old;
        if writer && manifest.is_some() {
            let owner_path = root.join(OWNER);
            let owner: Option<Owner> = storage::load(&owner_path, Format::Json)?;
            if owner.is_none() {
                storage::save(
                    &owner_path,
                    Format::Json,
                    &Owner {
                        installation_id: self.installation_id,
                    },
                    false,
                )?;
            } else if owner.is_some_and(|owner| owner.installation_id != self.installation_id) {
                return Err(StateError::InvalidState);
            }
        }
        for (asset, desired, desired_digest, actual, state) in observations {
            let state = match &mut manifest {
                Some(manifest) if writer => update_asset(
                    action,
                    &root,
                    manifest,
                    &mut persisted,
                    asset,
                    &desired,
                    desired_digest,
                    actual.as_deref(),
                    state,
                )?,
                _ => state,
            };
            report.skill_drifted |= matches!(state, AssetState::Conflict | AssetState::Drifted);
            report.files.push(AssetObservation { path: asset, state });
        }
        match (action, manifest) {
            (Action::Uninstall, Some(_)) => {
                storage::remove(&manifest_path)?;
                storage::remove(&root.join(OWNER))?;
            }
            (Action::Install(_, _) | Action::Sync, Some(manifest)) => {
                save_manifest(&root, &manifest, &mut persisted)?;
            }
            _ => (),
        }
        Ok(report)
    }
}

fn auto_connect_selection(harness: AutoConnectHarness) -> StateResult<IntegrationSelection> {
    let harness = harnesses::find(harness.as_str()).ok_or(StateError::InvalidState)?;
    let channel = harness.channels.first().ok_or(StateError::InvalidState)?;
    Ok(IntegrationSelection {
        harness: harness.canonical_id.into(),
        channel: channel.canonical_id.into(),
        exec: None,
    })
}

fn credential_fingerprint(
    store: &CredentialStore,
    key: CredentialIdentity,
) -> StateResult<Option<String>> {
    match store.get(key) {
        Ok(secret) => Ok(Some(digest(secret.expose().as_bytes()))),
        Err(StateError::CredentialMissing) => Ok(None),
        Err(error) => Err(error),
    }
}

fn current_digest(root: &Path, asset: &'static str) -> StateResult<Option<String>> {
    if asset_parents(root, asset, false)? {
        Ok(storage::read_bytes(&root.join(asset))?.map(|value| digest(&value)))
    } else {
        Ok(None)
    }
}

fn asset_state(
    manifest: Option<&Manifest>,
    asset: &str,
    actual: Option<&str>,
    desired: &str,
) -> AssetState {
    let Some(actual) = actual else {
        return AssetState::Missing;
    };
    let recorded = manifest.and_then(|manifest| manifest.files.get(asset));
    let pending = manifest.and_then(|manifest| manifest.pending.get(asset));
    if recorded.is_none() && pending.is_none() {
        AssetState::Conflict
    } else if ![recorded, pending]
        .into_iter()
        .flatten()
        .any(|hash| hash == actual)
    {
        AssetState::Drifted
    } else if actual != desired {
        AssetState::UpdateAvailable
    } else {
        AssetState::Current
    }
}

fn save_manifest(
    root: &Path,
    manifest: &Manifest,
    persisted: &mut Option<Manifest>,
) -> StateResult<()> {
    if persisted.as_ref() != Some(manifest) {
        storage::save(
            &root.join(MANIFEST),
            Format::Json,
            manifest,
            persisted.is_some(),
        )?;
        *persisted = Some(manifest.clone());
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "use the exact preflight observation for each asset mutation"
)]
fn update_asset(
    action: Action<'_>,
    root: &Path,
    manifest: &mut Manifest,
    persisted: &mut Option<Manifest>,
    asset: &'static str,
    desired: &[u8],
    desired_digest: String,
    actual: Option<&str>,
    state: AssetState,
) -> StateResult<AssetState> {
    let path = root.join(asset);
    // Final permission/path/content check before replacing or removing owned bytes.
    let recheck = || -> StateResult<bool> { Ok(current_digest(root, asset)?.as_deref() == actual) };
    let refresh = matches!(action, Action::Install(_, _) | Action::Sync);
    if refresh && state == AssetState::Current && manifest.pending.contains_key(asset) {
        manifest.files.insert(asset.into(), desired_digest);
        manifest.pending.remove(asset);
        return Ok(state);
    }
    match (action, state) {
        (Action::Install(_, _), AssetState::Missing) => {
            asset_parents(root, asset, true)?;
            manifest
                .pending
                .insert(asset.into(), desired_digest.clone());
            save_manifest(root, manifest, persisted)?;
            if let Err(error) = storage::write(&path, desired, false) {
                if matches!(error, StateError::AlreadyExists) {
                    manifest.pending.remove(asset);
                    save_manifest(root, manifest, persisted)?;
                    return Ok(AssetState::Conflict);
                }
                return Err(error);
            }
            manifest.files.insert(asset.into(), desired_digest);
            manifest.pending.remove(asset);
            save_manifest(root, manifest, persisted)?;
            Ok(AssetState::Installed)
        }
        (Action::Install(_, _) | Action::Sync, AssetState::UpdateAvailable) => {
            // Preserve the observed digest if completing a refresh interrupted by an older binary.
            manifest.files.insert(
                asset.into(),
                actual.ok_or(StateError::InvalidState)?.to_owned(),
            );
            manifest
                .pending
                .insert(asset.into(), desired_digest.clone());
            save_manifest(root, manifest, persisted)?;
            if !storage::write_checked(&path, desired, true, recheck)? {
                return Ok(AssetState::Drifted);
            }
            manifest.files.insert(asset.into(), desired_digest);
            manifest.pending.remove(asset);
            save_manifest(root, manifest, persisted)?;
            Ok(AssetState::Refreshed)
        }
        (Action::Uninstall, AssetState::UpdateAvailable | AssetState::Current) => {
            if !storage::remove_checked(&path, recheck)? {
                return Ok(AssetState::Drifted);
            }
            Ok(AssetState::Removed)
        }
        _ => Ok(state),
    }
}

fn asset_parents(root: &Path, asset: &'static str, create: bool) -> StateResult<bool> {
    let parents: &[&str] = match asset {
        SKILL_PATH => &["skills", "owlspace"],
        HOOK_PATH => &["hooks"],
        _ => return Err(StateError::UnsafePath),
    };
    let mut path = root.to_owned();
    for component in parents {
        path.push(component);
        if create {
            storage::private_dir(&path)?;
        } else if !storage::directory_exists(&path)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn scopes(dir: &Path) -> StateResult<Vec<Uuid>> {
    if !storage::directory_exists(dir)? {
        return Ok(Vec::new());
    }
    let mut ids = Vec::new();
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        if let Some(name) = name.to_str()
            && let Ok(id) = name.parse::<Uuid>()
            && name == id.to_string()
        {
            ids.push(id);
        }
    }
    ids.sort_unstable();
    Ok(ids)
}

impl StateHome {
    fn scan_integrations(&self, selected: Option<&ProfileAlias>, sync: bool) -> IntegrationHealth {
        let mut health = IntegrationHealth::default();
        let aliases = if let Some(alias) = selected {
            vec![alias.clone()]
        } else {
            if !self.exists().unwrap_or(true) {
                return health;
            }
            match storage::directory_exists(&self.root.join("profiles")) {
                Ok(true) => (),
                Ok(false) => return health,
                Err(error) => {
                    health
                        .warnings
                        .push(IntegrationWarning::new(None, None, None, &error));
                    return health;
                }
            }
            match self.daemon_profile_candidates() {
                Ok(aliases) => aliases,
                Err(StateError::Io(std::io::ErrorKind::NotFound)) => return health,
                Err(error) => {
                    health
                        .warnings
                        .push(IntegrationWarning::new(None, None, None, &error));
                    return health;
                }
            }
        };
        for alias in &aliases {
            let state = self.profile_path(alias);
            let profile = match state.active_profile() {
                Ok(Some(profile)) => profile,
                Ok(None) => continue,
                Err(error) => {
                    health
                        .warnings
                        .push(IntegrationWarning::new(Some(alias), None, None, &error));
                    continue;
                }
            };
            let dir = state.dir.join("integrations");
            let workspaces = match scopes(&dir) {
                Ok(ids) => ids,
                Err(error) => {
                    health
                        .warnings
                        .push(IntegrationWarning::new(Some(alias), None, None, &error));
                    continue;
                }
            };
            for workspace in workspaces {
                let agents = match scopes(&dir.join(workspace.to_string())) {
                    Ok(ids) => ids,
                    Err(error) => {
                        health.warnings.push(IntegrationWarning::new(
                            Some(alias),
                            Some(workspace),
                            None,
                            &error,
                        ));
                        continue;
                    }
                };
                for agent in agents {
                    let target =
                        state.integration(alias, profile.installation_id, workspace, agent);
                    let result = if sync {
                        target.sync()
                    } else {
                        target.inspect()
                    };
                    match result {
                        Ok(report) if report.skill_drifted => health.drift.push(report),
                        Ok(_) => (),
                        Err(error) => health.warnings.push(IntegrationWarning::new(
                            Some(alias),
                            Some(workspace),
                            Some(agent),
                            &error,
                        )),
                    }
                }
            }
        }
        health.skill_drifted = !health.drift.is_empty();
        health
    }

    /// Refresh all configured Agents after a successful upgrade; persist non-fatal failures.
    /// # Errors
    /// Returns an error only if the warning record could not be persisted.
    pub fn sync_integrations(&self) -> StateResult<IntegrationHealth> {
        let health = self.scan_integrations(None, true);
        if self.exists()? {
            let path = self.root.join(WARNINGS);
            if health.warnings.is_empty() {
                storage::remove(&path)?;
            } else {
                storage::save(
                    &path,
                    Format::Json,
                    &SyncWarnings {
                        warnings: health.warnings.clone(),
                    },
                    true,
                )?;
            }
        }
        Ok(health)
    }

    /// Read current asset drift and the last upgrade's non-fatal integration warnings.
    #[must_use]
    pub fn integration_health(&self, selected: Option<&ProfileAlias>) -> IntegrationHealth {
        let mut health = self.scan_integrations(selected, false);
        if self.exists().unwrap_or(true) {
            match storage::load::<SyncWarnings>(&self.root.join(WARNINGS), Format::Json) {
                Ok(Some(saved)) => {
                    for warning in saved.warnings.into_iter().filter(|w| {
                        selected.is_none_or(|alias| {
                            w.profile.as_deref().is_none_or(|p| p == alias.as_str())
                        })
                    }) {
                        if !health.warnings.iter().any(|existing| {
                            existing.profile == warning.profile
                                && existing.workspace_id == warning.workspace_id
                                && existing.agent_id == warning.agent_id
                                && existing.reason == warning.reason
                        }) {
                            health.warnings.push(warning);
                        }
                    }
                }
                Ok(None) => (),
                Err(error) => health
                    .warnings
                    .push(IntegrationWarning::new(None, None, None, &error)),
            }
        }
        health
    }
}
