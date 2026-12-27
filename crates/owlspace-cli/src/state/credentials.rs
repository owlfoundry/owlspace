use std::{
    collections::BTreeSet,
    fmt, fs,
    path::{Path, PathBuf},
};

use owlspace_types::auth::{PatMetadata, PatSurface};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    Profile, ProfileState, StateError, StateResult,
    storage::{self, Format},
};

/// A secret whose diagnostics do not reveal its value.
#[derive(Deserialize, Serialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    #[must_use]
    pub fn new(value: String) -> Self {
        Self(value)
    }

    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([REDACTED])")
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialStoreMode {
    #[default]
    Auto,
    Os,
    File,
}

/// Concrete backend persisted on the profile and used for every subsequent lookup.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialBackend {
    Os,
    File,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CredentialIdentity {
    Machine,
    Agent { workspace_id: Uuid, agent_id: Uuid },
    Pat { workspace_id: Uuid, pat_id: Uuid },
}

#[derive(Deserialize, Serialize)]
struct StoredSecret {
    secret: Secret,
}

/// Credential operations for one profile. Scope and backend come from the validated profile.
pub struct CredentialStore {
    state: ProfileState,
    profile: Profile,
}

#[derive(Deserialize, Serialize)]
pub struct StoredPat {
    pub metadata: PatMetadata,
    pub backend: CredentialBackend,
}

#[derive(Default, Deserialize, Serialize)]
struct PatIndex {
    pats: Vec<StoredPat>,
}

#[derive(Default, Deserialize, Serialize)]
struct NativeKeys {
    keys: BTreeSet<String>,
}

impl StoredPat {
    fn identity(&self) -> StateResult<CredentialIdentity> {
        Ok(CredentialIdentity::Pat {
            workspace_id: self
                .metadata
                .workspaces
                .iter()
                .map(|workspace| workspace.workspace_id)
                .min()
                .ok_or(StateError::InvalidState)?,
            pat_id: self.metadata.id,
        })
    }
}

impl ProfileState {
    /// Read the public metadata for locally provisioned PATs.
    /// # Errors
    /// Rejects unsafe or invalid state.
    pub fn pats(&self) -> StateResult<Vec<StoredPat>> {
        Ok(
            storage::load::<PatIndex>(&self.dir.join("pats.json"), Format::Json)?
                .unwrap_or_default()
                .pats,
        )
    }

    /// Verify the selected PAT store before sending a one-time code.
    /// # Errors
    /// Rejects missing consent and unusable stores.
    pub fn pat_backend(
        &self,
        mode: CredentialStoreMode,
        file_consent: bool,
    ) -> StateResult<CredentialBackend> {
        CredentialStore::select(self, mode, file_consent)
    }

    /// Persist an issued PAT and its nonsecret selection metadata for this profile.
    /// # Errors
    /// Rejects mismatched scope or inaccessible local state.
    pub fn save_pat(
        &self,
        installation_id: Uuid,
        pat: StoredPat,
        secret: Secret,
    ) -> StateResult<()> {
        let _lock = self.lock()?;
        let mut profile = self.profile()?;
        if pat.metadata.organization_id != profile.organization_id
            || installation_id != profile.installation_id
        {
            return Err(StateError::InvalidState);
        }
        profile.credential_backend = pat.backend;
        let mut pats = self.pats()?;
        if pats
            .iter()
            .any(|entry| entry.metadata.id == pat.metadata.id)
        {
            return Err(StateError::InvalidState);
        }
        let identity = pat.identity()?;
        pats.push(pat);
        storage::save(
            &self.dir.join("pats.json"),
            Format::Json,
            &PatIndex { pats },
            true,
        )?;
        CredentialStore::with_profile(self, &profile).put_locked(identity, secret)
    }

    /// Load one stored PAT in the credential namespace of the selected profile snapshot.
    /// # Errors
    /// Rejects mismatched metadata and missing credentials.
    pub fn pat_secret(&self, profile: &Profile, pat: &StoredPat) -> StateResult<Secret> {
        let mut profile = profile.clone();
        if pat.metadata.organization_id != profile.organization_id
            || pat.metadata.surface != PatSurface::All
        {
            return Err(StateError::InvalidState);
        }
        profile.credential_backend = pat.backend;
        CredentialStore::with_profile(self, &profile).get(pat.identity()?)
    }

    pub(super) fn remove_credentials(&self) -> StateResult<()> {
        let profile = self.profile()?;
        let store = CredentialStore::with_profile(self, &profile);
        if store.backend() == CredentialBackend::Os {
            native::remove(&store.key(CredentialIdentity::Machine))?;
        }
        let index: NativeKeys =
            storage::load(&self.dir.join("native-keys.json"), Format::Json)?.unwrap_or_default();
        for key in index.keys {
            native::remove(&key)?;
        }
        for pat in self.pats()? {
            if pat.backend == CredentialBackend::Os {
                let key = store.key(pat.identity()?);
                native::remove(&key)?;
            }
        }
        let dir = self.dir.join("credentials");
        if storage::directory_exists(&dir)? {
            for entry in fs::read_dir(dir)? {
                storage::remove(&entry?.path())?;
            }
        }
        Ok(())
    }

    /// Open the backend already selected for this profile. File fallback is never attempted.
    /// # Errors
    /// Rejects invalid profile state.
    pub fn credentials(&self) -> StateResult<CredentialStore> {
        Ok(self.credentials_for(&self.profile()?))
    }

    /// Pin the backend and credential namespace to the same snapshot used for the origin.
    /// An alias reused by another installation cannot change that namespace.
    #[must_use]
    pub fn credentials_for(&self, profile: &Profile) -> CredentialStore {
        CredentialStore::with_profile(self, profile)
    }
}

impl CredentialStore {
    pub(super) fn with_profile(state: &ProfileState, profile: &Profile) -> Self {
        Self {
            state: state.clone(),
            profile: profile.clone(),
        }
    }

    pub(super) fn probe_backend(
        state: &ProfileState,
        backend: CredentialBackend,
    ) -> StateResult<()> {
        match backend {
            CredentialBackend::Os => native::probe(),
            CredentialBackend::File => {
                let dir = state.dir.join("credentials");
                storage::private_dir(&dir)?;
                let path = dir.join(format!(".probe-{}", Uuid::new_v4()));
                storage::write(&path, b"owlspace credential store probe", false)?;
                storage::remove(&path)
            }
        }
    }

    pub(super) fn select(
        state: &ProfileState,
        mode: CredentialStoreMode,
        file_consent: bool,
    ) -> StateResult<CredentialBackend> {
        let backend = match mode {
            CredentialStoreMode::File => CredentialBackend::File,
            CredentialStoreMode::Os => {
                native::probe()?;
                return Ok(CredentialBackend::Os);
            }
            CredentialStoreMode::Auto => match native::probe() {
                Ok(()) => return Ok(CredentialBackend::Os),
                Err(StateError::CredentialStoreUnavailable) if file_consent => {
                    CredentialBackend::File
                }
                Err(StateError::CredentialStoreUnavailable) => {
                    return Err(StateError::FileConsentRequired);
                }
                Err(error) => return Err(error),
            },
        };
        Self::probe_backend(state, backend)?;
        Ok(backend)
    }

    #[must_use]
    pub fn backend(&self) -> CredentialBackend {
        self.profile.credential_backend
    }

    /// Read from the persisted backend only.
    /// # Errors
    /// Returns backend errors or `CredentialMissing`; never tries an alternate backend.
    pub fn get(&self, identity: CredentialIdentity) -> StateResult<Secret> {
        let key = self.key(identity);
        match self.backend() {
            CredentialBackend::Os => native::get(&key),
            CredentialBackend::File => {
                let dir = self.state.dir.join("credentials");
                if !storage::directory_exists(&dir)? {
                    return Err(StateError::CredentialMissing);
                }
                storage::load::<StoredSecret>(&credential_path(&dir, &key), Format::Json)?
                    .map(|value| value.secret)
                    .ok_or(StateError::CredentialMissing)
            }
        }
    }

    /// Write to the persisted backend while holding the profile lock.
    /// # Errors
    /// Returns lock contention or a storage/backend error.
    pub fn put(&self, identity: CredentialIdentity, secret: Secret) -> StateResult<()> {
        let _lock = self.state.lock()?;
        if self.state.profile()?.installation_id != self.profile.installation_id {
            return Err(StateError::InvalidState);
        }
        if self.backend() == CredentialBackend::Os && identity != CredentialIdentity::Machine {
            let path = self.state.dir.join("native-keys.json");
            let mut index: NativeKeys = storage::load(&path, Format::Json)?.unwrap_or_default();
            if index.keys.insert(self.key(identity)) {
                storage::save(&path, Format::Json, &index, true)?;
            }
        }
        self.put_locked(identity, secret)
    }

    /// Verify that this profile's configured backend is writable and that any existing file
    /// credential slot is readable and schema-compatible before redeeming a one-time code.
    /// Missing slots are allowed; corrupt or future-schema slots fail without modifying them.
    pub(super) fn verify_replaceable_locked(
        &self,
        identity: CredentialIdentity,
    ) -> StateResult<()> {
        Self::probe_backend(&self.state, self.backend())?;
        if self.backend() == CredentialBackend::File {
            let path = credential_path(&self.state.dir.join("credentials"), &self.key(identity));
            storage::load::<StoredSecret>(&path, Format::Json)?;
        }
        Ok(())
    }

    pub(super) fn put_locked(
        &self,
        identity: CredentialIdentity,
        secret: Secret,
    ) -> StateResult<()> {
        let key = self.key(identity);
        match self.backend() {
            CredentialBackend::Os => native::put(&key, &secret),
            CredentialBackend::File => {
                let dir = self.state.dir.join("credentials");
                storage::private_dir(&dir)?;
                let path = credential_path(&dir, &key);
                // Never overwrite a future credential document from a newer CLI.
                storage::load::<StoredSecret>(&path, Format::Json)?;
                storage::save(&path, Format::Json, &StoredSecret { secret }, true)
            }
        }
    }

    pub(super) fn key(&self, identity: CredentialIdentity) -> String {
        let mut hash = Sha256::new();
        hash.update(b"owlspace-credential-v1\0");
        hash.update(self.profile.origin.as_bytes());
        hash.update(b"\0");
        for id in [
            self.profile.organization_id,
            self.profile.machine_id,
            self.profile.installation_id,
        ] {
            hash.update(id.as_bytes());
        }
        match identity {
            CredentialIdentity::Machine => hash.update([0]),
            CredentialIdentity::Agent {
                workspace_id,
                agent_id,
            } => {
                hash.update([1]);
                hash.update(workspace_id.as_bytes());
                hash.update(agent_id.as_bytes());
            }
            CredentialIdentity::Pat {
                workspace_id,
                pat_id,
            } => {
                hash.update([2]);
                hash.update(workspace_id.as_bytes());
                hash.update(pat_id.as_bytes());
            }
        }
        hex::encode(hash.finalize())
    }
}

fn credential_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}.json"))
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod native {
    use keyring::{Entry, Error};
    use uuid::Uuid;

    use super::{Secret, StateError, StateResult};

    fn entry(key: &str) -> StateResult<Entry> {
        Entry::new("org.owlfoundry.owlspace", key).map_err(map_error)
    }

    fn map_error(error: Error) -> StateError {
        match error {
            Error::NoEntry => StateError::CredentialMissing,
            Error::NoStorageAccess(_) => StateError::CredentialStoreUnavailable,
            _ => StateError::CredentialStoreFailed,
        }
    }

    pub(super) fn probe() -> StateResult<()> {
        let entry = entry(&format!("probe-{}", Uuid::new_v4()))?;
        entry
            .set_password("owlspace backend probe")
            .map_err(map_error)?;
        entry.delete_credential().map_err(map_error)
    }

    pub(super) fn get(key: &str) -> StateResult<Secret> {
        entry(key)?
            .get_password()
            .map(Secret::new)
            .map_err(map_error)
    }

    pub(super) fn put(key: &str, value: &Secret) -> StateResult<()> {
        entry(key)?.set_password(value.expose()).map_err(map_error)
    }

    pub(super) fn remove(key: &str) -> StateResult<()> {
        match entry(key)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(map_error(error)),
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod native {
    use super::{Secret, StateError, StateResult};

    pub(super) fn probe() -> StateResult<()> {
        Err(StateError::CredentialStoreUnavailable)
    }
    pub(super) fn get(_key: &str) -> StateResult<Secret> {
        Err(StateError::CredentialStoreUnavailable)
    }
    pub(super) fn put(_key: &str, _value: &Secret) -> StateResult<()> {
        Err(StateError::CredentialStoreUnavailable)
    }
    pub(super) fn remove(_key: &str) -> StateResult<()> {
        Err(StateError::CredentialStoreUnavailable)
    }
}
