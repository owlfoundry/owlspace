use std::{collections::BTreeMap, fs, path::PathBuf};

use owlspace_types::runtime_accounts::{
    RuntimeAccountProvider, RuntimeAccountReportReceipt, RuntimeLoginProvider,
    valid_runtime_account_alias,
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
struct AccountIdentity {
    provider: RuntimeLoginProvider,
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
}

pub(crate) struct NativeAccount {
    pub provider: RuntimeLoginProvider,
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
        storage::load::<AccountPolicy>(&self.dir.join(OPT_IN), Format::Toml)
            .ok()
            .flatten()
            .filter(|policy| policy.enabled)
            .and_then(|policy| policy.shared_slots.get(&provider).copied())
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
                provider,
                fingerprint,
                alias: None,
                publication: AccountPublication::Pending,
            },
            false,
        )?;
        Ok(PendingNativeAccount { source, target })
    }

    pub(crate) fn runtime_account(&self, slot: Uuid) -> StateResult<NativeAccount> {
        if !self.runtime_accounts_enabled()? {
            return Err(StateError::InvalidState);
        }
        let home = self.dir.join(ROOT).join(slot.to_string());
        let stored: AccountIdentity =
            storage::load(&home.join(IDENTITY), Format::Json)?.ok_or(StateError::InvalidState)?;
        if stored.publication == AccountPublication::Rejected || !storage::directory_exists(&home)?
        {
            return Err(StateError::InvalidState);
        }
        Ok(NativeAccount {
            provider: stored.provider,
            home,
            fingerprint: stored.fingerprint,
            alias: stored.alias,
        })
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
        let slot = if let Ok(slot) = Uuid::parse_str(key) {
            slot
        } else if key.len() == 8 && key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            let suffix = key.to_ascii_lowercase();
            let matches = self
                .runtime_account_slots()?
                .into_iter()
                .map(|(slot, _)| slot)
                .filter(|id| id.to_string().ends_with(&suffix))
                .collect::<Vec<_>>();
            let [slot] = matches.as_slice() else {
                return Err(StateError::InvalidState);
            };
            *slot
        } else {
            return Err(StateError::InvalidState);
        };
        let account = self.runtime_account(slot)?;
        let path = account.home.join(IDENTITY);
        let mut identity: AccountIdentity =
            storage::load(&path, Format::Json)?.ok_or(StateError::InvalidState)?;
        identity.alias = Some(alias.to_owned());
        storage::save(&path, Format::Json, &identity, true)?;
        Ok(slot)
    }

    pub(crate) fn apply_runtime_account_receipt(
        &self,
        requested: &[Uuid],
        receipt: RuntimeAccountReportReceipt,
    ) -> StateResult<()> {
        if receipt.confirmed_slots.is_empty() && receipt.rejected_slots.is_empty() {
            return Ok(());
        }
        let _lock = self.lock()?;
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
                && account.publication != AccountPublication::Rejected
            {
                slots.push((slot, account.publication == AccountPublication::Pending));
            }
        }
        slots.sort_unstable();
        Ok(slots)
    }
}
