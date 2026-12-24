use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use owlspace_types::runtime_accounts::{
    RuntimeAccountProvider, RuntimeAccountRegistration, RuntimeAccountReportReceipt,
    RuntimeLoginProvider, valid_runtime_account_alias,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    ProfileState, StateError, StateResult,
    storage::{self, Format},
};

const OPT_IN: &str = "runtime-accounts.toml";
const ROOT: &str = "runtime-accounts";
const IDENTITY: &str = "owlspace-account.json";
const INTENT: &str = "owlspace-account-setup.json";

#[derive(Serialize, Deserialize)]
struct AccountPolicy {
    enabled: bool,
    #[serde(default)]
    shared_slots: BTreeMap<RuntimeAccountProvider, Uuid>,
}

#[derive(Default, Serialize, Deserialize)]
struct ReportSequence {
    sequence: i64,
}

#[derive(Serialize, Deserialize)]
struct AccountSetup {
    provider: RuntimeAccountProvider,
}

#[derive(Serialize, Deserialize)]
struct AccountIdentity {
    provider: RuntimeAccountProvider,
    #[serde(default)]
    local_order: Option<i64>,
    // Only a local identity comparison. This value is never published to Core.
    fingerprint: String,
    #[serde(default)]
    alias: Option<String>,
    #[serde(default)]
    publication: AccountPublication,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AccountPublication {
    #[default]
    Pending,
    Confirmed,
    Rejected,
    Unregistering,
    Unregistered,
}

impl AccountPublication {
    fn active(self) -> bool {
        matches!(self, Self::Pending | Self::Confirmed)
    }
}

pub(crate) struct NativeAccount {
    pub provider: RuntimeAccountProvider,
    pub home: PathBuf,
    pub fingerprint: String,
    pub alias: Option<String>,
}

pub(crate) struct PendingNativeAccount {
    source: PathBuf,
    target: PathBuf,
}

impl PendingNativeAccount {
    pub(crate) fn publish(self) -> StateResult<()> {
        fs::rename(self.source, self.target)?;
        Ok(())
    }
}

impl ProfileState {
    pub(crate) fn runtime_accounts_enabled(&self) -> StateResult<bool> {
        Ok(
            storage::load::<AccountPolicy>(&self.dir.join(OPT_IN), Format::Toml)?
                .is_some_and(|policy| policy.enabled),
        )
    }

    pub(crate) fn runtime_accounts_configured(&self) -> bool {
        matches!(
            storage::load::<AccountPolicy>(&self.dir.join(OPT_IN), Format::Toml),
            Ok(Some(_)) | Err(_)
        )
    }

    /// Set the local opt-in policy for this enrolled profile.
    ///
    /// # Errors
    /// Returns profile validation, lock, or private storage errors.
    pub fn set_runtime_accounts(&self, enabled: bool) -> StateResult<()> {
        let _lock = self.lock()?;
        self.profile()?;
        let path = self.dir.join(OPT_IN);
        let previous: Option<AccountPolicy> = storage::load(&path, Format::Toml)?;
        let mut shared_slots = previous.map_or_else(BTreeMap::new, |policy| policy.shared_slots);
        if enabled {
            for provider in [
                RuntimeAccountProvider::Codex,
                RuntimeAccountProvider::Claude,
                RuntimeAccountProvider::Antigravity,
                RuntimeAccountProvider::KimiCode,
                RuntimeAccountProvider::GrokBuild,
                RuntimeAccountProvider::Copilot,
                RuntimeAccountProvider::Qoder,
                RuntimeAccountProvider::Kiro,
            ] {
                shared_slots.entry(provider).or_insert_with(Uuid::new_v4);
            }
        }
        storage::save(
            &path,
            Format::Toml,
            &AccountPolicy {
                enabled,
                shared_slots,
            },
            true,
        )
    }

    pub(crate) fn next_runtime_account_sequence(&self) -> StateResult<i64> {
        let _lock = self.lock()?;
        self.increment_account_sequence()
    }

    fn increment_account_sequence(&self) -> StateResult<i64> {
        let path = self.dir.join("runtime-account-report.json");
        let previous: ReportSequence = storage::load(&path, Format::Json)?.unwrap_or_default();
        let sequence = previous
            .sequence
            .checked_add(1)
            .ok_or(StateError::InvalidState)?;
        storage::save(&path, Format::Json, &ReportSequence { sequence }, true)?;
        Ok(sequence)
    }

    pub(crate) fn shared_account_slot(&self, provider: RuntimeAccountProvider) -> Option<Uuid> {
        let path = self.dir.join(OPT_IN);
        let enabled_policy = || {
            storage::load::<AccountPolicy>(&path, Format::Toml)
                .ok()
                .flatten()
                .filter(|policy| policy.enabled)
        };
        if let Some(slot) = enabled_policy()?.shared_slots.get(&provider) {
            return Some(*slot);
        }
        let _lock = self.lock().ok()?;
        let mut policy = enabled_policy()?;
        let slot = *policy
            .shared_slots
            .entry(provider)
            .or_insert_with(Uuid::new_v4);
        storage::save(&path, Format::Toml, &policy, true).ok()?;
        Some(slot)
    }

    pub(crate) fn create_account_staging(&self) -> StateResult<tempfile::TempDir> {
        if !self.runtime_accounts_enabled()? || self.runtime_account_slots()?.len() >= 32 {
            return Err(StateError::InvalidState);
        }
        let root = self.dir.join(ROOT);
        storage::private_dir(&root)?;
        let staging = tempfile::Builder::new()
            .prefix("sign-in-")
            .tempdir_in(root)?;
        storage::private_dir(&staging.path().join("account"))?;
        Ok(staging)
    }

    pub(crate) fn prepare_runtime_account(
        &self,
        slot: Uuid,
        provider: RuntimeLoginProvider,
        staging: &tempfile::TempDir,
        fingerprint: String,
    ) -> StateResult<PendingNativeAccount> {
        let _lock = self.lock()?;
        if !self.runtime_accounts_enabled()? {
            return Err(StateError::InvalidState);
        }
        let root = self.dir.join(ROOT);
        let target = root.join(slot.to_string());
        if storage::directory_exists(&target)? {
            return Err(StateError::InvalidState);
        }
        let source = staging.path().join("account");
        storage::save(
            &source.join(IDENTITY),
            Format::Json,
            &AccountIdentity {
                provider: provider.account(),
                local_order: None,
                fingerprint,
                alias: None,
                publication: AccountPublication::Pending,
            },
            false,
        )?;
        Ok(PendingNativeAccount { source, target })
    }

    pub(crate) fn prepare_local_account(
        &self,
        provider: RuntimeAccountProvider,
    ) -> StateResult<(Uuid, PathBuf)> {
        let _lock = self.lock()?;
        self.profile()?;
        if !self.runtime_accounts_enabled()? || self.runtime_account_slots()?.len() >= 32 {
            return Err(StateError::InvalidState);
        }
        let root = self.dir.join(ROOT);
        storage::private_dir(&root)?;
        // Local slots and legacy/web device operation IDs have disjoint namespaces.
        let slot = uuid::Builder::from_custom_bytes(*Uuid::new_v4().as_bytes()).into_uuid();
        let home = root.join(slot.to_string());
        if storage::directory_exists(&home)? {
            return Err(StateError::InvalidState);
        }
        storage::private_dir(&home)?;
        let home = home.canonicalize()?;
        storage::save(
            &home.join(INTENT),
            Format::Json,
            &AccountSetup { provider },
            false,
        )?;
        Ok((slot, home))
    }

    pub(crate) fn local_account_setup(
        &self,
        slot: Uuid,
    ) -> StateResult<(RuntimeAccountProvider, PathBuf)> {
        self.profile()?;
        let root = self.dir.join(ROOT);
        let home = root.join(slot.to_string());
        if !self.runtime_accounts_enabled()?
            || slot.get_version_num() != 8
            || !storage::directory_exists(&root)?
            || !storage::directory_exists(&home)?
        {
            return Err(StateError::InvalidState);
        }
        let home = home.canonicalize()?;
        let setup: AccountSetup =
            storage::load(&home.join(INTENT), Format::Json)?.ok_or(StateError::InvalidState)?;
        Ok((setup.provider, home))
    }

    pub(crate) fn local_account_operation(
        &self,
        slot: Uuid,
        login: bool,
    ) -> StateResult<(RuntimeAccountProvider, PathBuf, super::Lock)> {
        let (provider, home) = self.local_account_setup(slot)?;
        let lock = storage::lock(&home.join("owlspace-account-setup.lock"))?;
        if login && storage::load::<AccountIdentity>(&home.join(IDENTITY), Format::Json)?.is_some()
        {
            return Err(StateError::InvalidState);
        }
        Ok((provider, home, lock))
    }

    pub(crate) fn confirm_local_account(
        &self,
        slot: Uuid,
        provider: RuntimeAccountProvider,
        home: &Path,
        fingerprint: String,
    ) -> StateResult<()> {
        let _lock = self.lock()?;
        if self.local_account_setup(slot)? != (provider, home.to_path_buf()) {
            return Err(StateError::InvalidState);
        }
        let path = home.join(IDENTITY);
        if let Some(previous) = storage::load::<AccountIdentity>(&path, Format::Json)? {
            return if previous.provider == provider
                && previous.fingerprint == fingerprint
                && previous.publication.active()
            {
                Ok(())
            } else {
                Err(StateError::InvalidState)
            };
        }
        if self.runtime_account_slots()?.len() >= 32 {
            return Err(StateError::InvalidState);
        }
        let local_order = Some(self.increment_account_sequence()?);
        storage::save(
            &path,
            Format::Json,
            &AccountIdentity {
                provider,
                local_order,
                fingerprint,
                alias: None,
                publication: AccountPublication::Pending,
            },
            false,
        )
    }

    pub(crate) fn pending_local_registrations(
        &self,
        pending: &[Uuid],
    ) -> Vec<RuntimeAccountRegistration> {
        let mut registrations: Vec<_> = pending
            .iter()
            .filter_map(|slot| {
                let path = self.dir.join(ROOT).join(slot.to_string()).join(IDENTITY);
                let account = storage::load::<AccountIdentity>(&path, Format::Json).ok()??;
                Some((
                    account.local_order?,
                    RuntimeAccountRegistration {
                        slot_id: *slot,
                        provider: account.provider,
                    },
                ))
            })
            .collect();
        registrations.sort_unstable_by_key(|(order, _)| *order);
        registrations
            .into_iter()
            .map(|(_, registration)| registration)
            .collect()
    }

    pub(crate) fn runtime_account(&self, slot: Uuid) -> StateResult<NativeAccount> {
        if !self.runtime_accounts_enabled()? {
            return Err(StateError::InvalidState);
        }
        let root = self.dir.join(ROOT);
        let home = root.join(slot.to_string());
        if !storage::directory_exists(&root)? || !storage::directory_exists(&home)? {
            return Err(StateError::InvalidState);
        }
        let stored: AccountIdentity =
            storage::load(&home.join(IDENTITY), Format::Json)?.ok_or(StateError::InvalidState)?;
        if !stored.publication.active() {
            return Err(StateError::InvalidState);
        }
        Ok(NativeAccount {
            provider: stored.provider,
            home: home.canonicalize()?,
            fingerprint: stored.fingerprint,
            alias: stored.alias,
        })
    }

    /// Resolve a full slot UUID or an unambiguous suffix among the private slot directories.
    /// # Errors
    /// Rejects an invalid, missing or ambiguous short reference or inaccessible state.
    pub fn resolve_runtime_account_slot(&self, key: &str) -> StateResult<Uuid> {
        if let Ok(slot) = Uuid::parse_str(key) {
            return Ok(slot);
        }
        let root = self.dir.join(ROOT);
        if key.len() != 8
            || !key.bytes().all(|b| b.is_ascii_hexdigit())
            || !storage::directory_exists(&root)?
        {
            return Err(StateError::InvalidState);
        }
        let suffix = key.to_ascii_lowercase();
        let mut slot = None;
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            if let Some(name) = entry.file_name().to_str()
                && name.ends_with(&suffix)
                && let Ok(id) = Uuid::parse_str(name)
                && entry.file_type()?.is_dir()
                && slot.replace(id).is_some()
            {
                return Err(StateError::InvalidState);
            }
        }
        slot.ok_or(StateError::InvalidState)
    }

    /// Label a verified local native slot by its UUID or its unique displayed suffix.
    ///
    /// # Errors
    /// Returns an error for invalid labels, a missing or ambiguous slot, or private storage errors.
    pub fn set_runtime_account_alias(&self, key: &str, alias: &str) -> StateResult<Uuid> {
        if !valid_runtime_account_alias(alias) {
            return Err(StateError::InvalidState);
        }
        let _lock = self.lock()?;
        self.profile()?;
        let slot = self.resolve_runtime_account_slot(key)?;
        let account = self.runtime_account(slot)?;
        let path = account.home.join(IDENTITY);
        let mut identity: AccountIdentity =
            storage::load(&path, Format::Json)?.ok_or(StateError::InvalidState)?;
        identity.alias = Some(alias.to_owned());
        storage::save(&path, Format::Json, &identity, true)?;
        Ok(slot)
    }

    /// Stop using a native account without deleting or moving vendor state.
    /// # Errors
    /// Rejects an unknown slot or invalid private storage.
    pub fn unregister_runtime_account(&self, slot: Uuid) -> StateResult<()> {
        let _lock = self.lock()?;
        self.profile()?;
        let root = self.dir.join(ROOT);
        let home = root.join(slot.to_string());
        if !storage::directory_exists(&root)? || !storage::directory_exists(&home)? {
            return Err(StateError::InvalidState);
        }
        let path = home.join(IDENTITY);
        let mut identity = storage::load::<AccountIdentity>(&path, Format::Json)?
            .ok_or(StateError::InvalidState)?;
        if identity.publication.active() {
            identity.publication = AccountPublication::Unregistering;
            storage::save(&path, Format::Json, &identity, true)?;
        }
        Ok(())
    }

    pub(crate) fn unregistering_runtime_accounts(&self) -> StateResult<Vec<Uuid>> {
        Ok(self
            .runtime_account_publications()?
            .into_iter()
            .filter_map(|(id, state)| (state == AccountPublication::Unregistering).then_some(id))
            .take(32)
            .collect())
    }

    pub(crate) fn apply_runtime_account_receipt(
        &self,
        requested: &[Uuid],
        unregistering: &[Uuid],
        receipt: RuntimeAccountReportReceipt,
    ) -> StateResult<()> {
        if receipt.confirmed_slots.is_empty()
            && receipt.rejected_slots.is_empty()
            && receipt.unregistered_slots.is_empty()
        {
            return Ok(());
        }
        let _lock = self.lock()?;
        for slot in receipt
            .unregistered_slots
            .into_iter()
            .filter(|id| unregistering.contains(id))
        {
            let path = self.dir.join(ROOT).join(slot.to_string()).join(IDENTITY);
            if let Some(mut account) = storage::load::<AccountIdentity>(&path, Format::Json)?
                && account.publication == AccountPublication::Unregistering
            {
                account.publication = AccountPublication::Unregistered;
                storage::save(&path, Format::Json, &account, true)?;
            }
        }
        for (slot, publication) in receipt
            .confirmed_slots
            .into_iter()
            .map(|slot| (slot, AccountPublication::Confirmed))
            .chain(
                receipt
                    .rejected_slots
                    .into_iter()
                    .map(|slot| (slot, AccountPublication::Rejected)),
            )
        {
            if !requested.contains(&slot) {
                continue;
            }
            let path = self.dir.join(ROOT).join(slot.to_string()).join(IDENTITY);
            if let Some(mut account) = storage::load::<AccountIdentity>(&path, Format::Json)?
                && account.publication == AccountPublication::Pending
            {
                // Retire only OwlSpace's metadata. Native credential files stay untouched.
                account.publication = publication;
                storage::save(&path, Format::Json, &account, true)?;
            }
        }
        Ok(())
    }

    // Both a locally installed, unconfirmed slot and an active slot reserve capacity.
    // Rejected homes remain on disk but do not participate in probes or eligibility.
    pub(crate) fn runtime_account_slots(&self) -> StateResult<Vec<(Uuid, bool)>> {
        Ok(self
            .runtime_account_publications()?
            .into_iter()
            .filter_map(|(slot, publication)| {
                publication
                    .active()
                    .then_some((slot, publication == AccountPublication::Pending))
            })
            .collect())
    }

    fn runtime_account_publications(&self) -> StateResult<Vec<(Uuid, AccountPublication)>> {
        let root = self.dir.join(ROOT);
        if !storage::directory_exists(&root)? {
            return Ok(Vec::new());
        }
        let mut slots = Vec::new();
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            if let Some(slot) = entry
                .file_name()
                .to_str()
                .and_then(|name| Uuid::parse_str(name).ok())
                && entry.file_type()?.is_dir()
                && let Ok(Some(account)) =
                    storage::load::<AccountIdentity>(&entry.path().join(IDENTITY), Format::Json)
            {
                slots.push((slot, account.publication));
            }
        }
        slots.sort_unstable_by_key(|(slot, _)| *slot);
        Ok(slots)
    }
}
