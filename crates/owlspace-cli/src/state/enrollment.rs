use std::{collections::BTreeSet, fs};

use owlspace_client::{ClientError, OwlSpaceClient, deployment_origin};
use owlspace_types::fleet::{
    EnrollmentApproval, EnrollmentInspection, EnrollmentRedemption, MachineKind,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    CredentialIdentity, CredentialStore, CredentialStoreMode, Profile, ProfileAlias, ProfileState,
    Secret, StateError, StateHome, StateResult,
    storage::{self, Format},
};

const JOURNAL: &str = "enrollment.json";

/// User-confirmed enrollment target. The one-time code is passed separately as a `Secret`.
pub struct EnrollmentOptions<'a> {
    pub alias: &'a ProfileAlias,
    /// An alias chosen for a new enrollment without an explicit --profile.
    pub automatic_alias: bool,
    pub origin: &'a str,
    pub organization_id: Option<Uuid>,
    pub name: &'a str,
    pub backend: CredentialStoreMode,
    pub file_consent: bool,
    /// A fresh recovery code for this pending, remotely reconciled Machine.
    pub recovery_machine_id: Option<Uuid>,
}

#[derive(Deserialize, Serialize)]
struct EnrollmentJournal {
    intended: Profile,
    // Core mints high-entropy one-time codes. Store only their irreversible fingerprints so
    // that an operator cannot accidentally resend a previously attempted recovery code.
    #[serde(default)]
    attempted_codes: BTreeSet<String>,
}

impl StateHome {
    /// Select a new profile alias before inspecting the enrollment code.
    /// # Errors
    /// Returns pending enrollment evidence or unreadable local state.
    pub fn enrollment_alias(&self, origin: &str, code: &Secret) -> StateResult<ProfileAlias> {
        let origin = deployment_origin(origin)?;
        let occupied = self.enrollment_slots(origin.as_str(), &fingerprint(code), None, true)?;
        choose_alias(origin.host_str().unwrap_or_default(), &occupied)
    }

    fn enrollment_slots(
        &self,
        origin: &str,
        fingerprint: &str,
        explicit: Option<&ProfileAlias>,
        automatic: bool,
    ) -> StateResult<BTreeSet<String>> {
        let mut occupied = BTreeSet::new();
        let profiles = self.root.join("profiles");
        if !self.exists()? || !storage::directory_exists(&profiles)? {
            return Ok(occupied);
        }
        for entry in fs::read_dir(profiles)? {
            let entry = entry?;
            let name = entry.file_name();
            let folded = name.to_string_lossy().to_ascii_lowercase();
            let Ok(alias) = folded.parse::<ProfileAlias>() else {
                continue;
            };
            if name != folded.as_str() {
                occupied.insert(folded);
                continue;
            }
            if explicit == Some(&alias) && !automatic {
                continue; // The selected explicit slot has its own recovery checks.
            }
            let state = self.profile_path(&alias);
            if let Some(journal) = state.pending_enrollment()? {
                let intended = journal.intended;
                if journal.attempted_codes.contains(fingerprint)
                    || (automatic && intended.origin() == origin)
                {
                    return Err(StateError::PendingEnrollment {
                        alias,
                        machine_id: intended.machine_id,
                        origin: intended.origin().to_owned(),
                    });
                }
                occupied.insert(folded);
            } else if automatic && state.active_profile()?.is_some() {
                occupied.insert(folded);
            }
        }
        Ok(occupied)
    }

    /// Inspect and redeem a Machine enrollment. Once the journal is durable, a lost outcome
    /// stops the flow until `recover_enrollment` or remote registration reconciliation.
    /// # Errors
    /// Returns validation, storage and request failures. An unknown redemption is never replayed.
    pub async fn enroll(
        &self,
        options: &EnrollmentOptions<'_>,
        code: &Secret,
    ) -> StateResult<ProfileState> {
        self.enroll_from_code(options, code, |_| {}).await
    }

    /// Enroll with the Organization obtained from an inspected code. Report that target before redemption.
    /// # Errors
    /// Returns validation, storage, or request failures. An unknown redemption is never replayed.
    pub async fn enroll_from_code(
        &self,
        options: &EnrollmentOptions<'_>,
        code: &Secret,
        report: impl FnOnce(&EnrollmentApproval),
    ) -> StateResult<ProfileState> {
        let origin = deployment_origin(options.origin)?;
        let state = self.profile_path(options.alias);
        let fingerprint = fingerprint(code);
        if state.active_profile()?.is_some() {
            return Err(StateError::AliasCollision);
        }
        check_recovery(
            state.pending_enrollment()?.as_ref(),
            options,
            origin.as_str(),
            &fingerprint,
        )?;
        self.enrollment_slots(
            origin.as_str(),
            &fingerprint,
            Some(options.alias),
            options.automatic_alias,
        )?;
        if options.name.trim().is_empty() || options.name.chars().count() > 128 {
            return Err(StateError::EnrollmentMismatch);
        }
        let client = OwlSpaceClient::new(origin.as_str())?;
        let approval = client
            .inspect_enrollment(&EnrollmentInspection {
                code: code.expose().into(),
            })
            .await?;
        if options
            .organization_id
            .is_some_and(|id| id != approval.organization_id)
            || approval.kind != MachineKind::LocalDaemon
            || approval.recovery_machine_id != options.recovery_machine_id
        {
            return Err(StateError::EnrollmentMismatch);
        }
        report(&approval);
        let root_lock = self.lock()?;
        self.check_alias(options.alias)?;
        // A competing enrollment may have reserved a different alias during inspect.
        self.enrollment_slots(
            origin.as_str(),
            &fingerprint,
            Some(options.alias),
            options.automatic_alias,
        )?;
        storage::private_dir(&state.dir)?;
        // Root state -> enrollment operation -> profile state. The fail-fast
        // operation lock stays held across redemption; neither state lock does.
        let _operation = state.try_lock_enrollment()?;
        let profile_lock = state.lock()?;
        if state.active_profile()?.is_some() {
            return Err(StateError::AliasCollision);
        }
        let journal = state.pending_enrollment()?;
        check_recovery(journal.as_ref(), options, origin.as_str(), &fingerprint)?;
        let repairing = journal.is_some();
        let mut journal = if let Some(journal) = journal {
            let profile = &journal.intended;
            match CredentialStore::with_profile(&state, profile).get(CredentialIdentity::Machine) {
                Ok(_) => {
                    return Err(StateError::EnrollmentUncertain {
                        machine_id: profile.machine_id,
                    });
                }
                Err(StateError::CredentialMissing) => (),
                Err(error) => return Err(error),
            }
            journal
        } else {
            EnrollmentJournal {
                intended: Profile {
                    origin: origin.into(),
                    organization_id: approval.organization_id,
                    machine_id: Uuid::new_v4(),
                    installation_id: Uuid::new_v4(),
                    kind: approval.kind,
                    name: options.name.into(),
                    credential_backend: CredentialStore::select(
                        &state,
                        options.backend,
                        options.file_consent,
                    )?,
                },
                attempted_codes: BTreeSet::new(),
            }
        };
        journal.attempted_codes.insert(fingerprint);
        storage::save(&state.dir.join(JOURNAL), Format::Json, &journal, repairing)?;
        drop(profile_lock);
        drop(root_lock);
        state
            .redeem_and_save(&client, &journal, code, repairing)
            .await?;
        Ok(state)
    }

    /// Replace a pending or already-enrolled Machine credential using a recovery code.
    /// When `explicit_alias` is `None`, selects the unique local profile whose origin,
    /// Organization, and Machine ID match the inspected recovery code.
    /// # Errors
    /// Rejects non-recovery codes, mismatched or ambiguous profiles, drained profiles,
    /// unavailable credential backends, and uncertain redemptions without corrupting local state.
    #[expect(
        clippy::too_many_lines,
        reason = "Recovery coordinates pre-network checks, read-only inspect, target matching, locking, and atomic replacement"
    )]
    pub async fn recover_machine_from_code(
        &self,
        explicit_alias: Option<&ProfileAlias>,
        origin: &str,
        code: &Secret,
        report: impl FnOnce(&ProfileAlias, &EnrollmentApproval),
    ) -> StateResult<(ProfileAlias, ProfileState)> {
        let origin = deployment_origin(origin)?;
        let fp = fingerprint(code);
        if let Some(alias) = explicit_alias {
            let state = self.profile_path(alias);
            let active = state.active_profile()?;
            let pending = state.pending_enrollment()?;
            if let Some(journal) = &pending
                && journal.attempted_codes.contains(&fp)
            {
                return Err(StateError::EnrollmentUncertain {
                    machine_id: journal.intended.machine_id,
                });
            }
            if let Some(profile) = &active {
                if profile.origin() != origin.as_str() || profile.kind != MachineKind::LocalDaemon {
                    return Err(StateError::EnrollmentMismatch);
                }
                if state.drain_owner(profile.installation_id)?.is_some() {
                    return Err(StateError::ProfileDrained);
                }
            } else if let Some(journal) = &pending {
                if journal.intended.origin() != origin.as_str()
                    || journal.intended.kind != MachineKind::LocalDaemon
                {
                    return Err(StateError::EnrollmentMismatch);
                }
                match CredentialStore::with_profile(&state, &journal.intended)
                    .get(CredentialIdentity::Machine)
                {
                    Ok(_) => {
                        return Err(StateError::EnrollmentUncertain {
                            machine_id: journal.intended.machine_id,
                        });
                    }
                    Err(StateError::CredentialMissing) => (),
                    Err(error) => return Err(error),
                }
            } else {
                return Err(StateError::ProfileMissing);
            }
            self.enrollment_slots(origin.as_str(), &fp, Some(alias), false)?;
        } else {
            self.enrollment_slots(origin.as_str(), &fp, None, false)?;
            if !self.has_recovery_candidate(origin.as_str())? {
                return Err(StateError::EnrollmentMismatch);
            }
        }
        let client = OwlSpaceClient::new(origin.as_str())?;
        let approval = client
            .inspect_enrollment(&EnrollmentInspection {
                code: code.expose().into(),
            })
            .await?;
        let Some(recovery_machine_id) = approval.recovery_machine_id else {
            return Err(StateError::EnrollmentMismatch);
        };
        if approval.kind != MachineKind::LocalDaemon {
            return Err(StateError::EnrollmentMismatch);
        }
        let (alias, is_pending) = self.resolve_recovery_target(
            explicit_alias,
            origin.as_str(),
            approval.organization_id,
            recovery_machine_id,
        )?;
        report(&alias, &approval);
        let root_lock = self.lock()?;
        self.check_alias(&alias)?;
        let state = self.profile_path(&alias);
        let _operation = state.try_lock_enrollment()?;
        let profile_lock = state.lock()?;
        if is_pending {
            if state.active_profile()?.is_some() {
                return Err(StateError::AliasCollision);
            }
            let Some(mut journal) = state.pending_enrollment()? else {
                return Err(StateError::ProfileMissing);
            };
            let options = EnrollmentOptions {
                alias: &alias,
                automatic_alias: false,
                origin: origin.as_str(),
                organization_id: Some(approval.organization_id),
                name: &journal.intended.name.clone(),
                backend: CredentialStoreMode::Auto,
                file_consent: false,
                recovery_machine_id: Some(recovery_machine_id),
            };
            check_recovery(Some(&journal), &options, origin.as_str(), &fp)?;
            match CredentialStore::with_profile(&state, &journal.intended)
                .get(CredentialIdentity::Machine)
            {
                Ok(_) => {
                    return Err(StateError::EnrollmentUncertain {
                        machine_id: journal.intended.machine_id,
                    });
                }
                Err(StateError::CredentialMissing) => (),
                Err(error) => return Err(error),
            }
            journal.attempted_codes.insert(fp);
            storage::save(&state.dir.join(JOURNAL), Format::Json, &journal, true)?;
            drop(profile_lock);
            drop(root_lock);
            state.redeem_and_save(&client, &journal, code, true).await?;
            return Ok((alias, state));
        }
        let Some(profile) = state.active_profile()? else {
            return Err(StateError::ProfileMissing);
        };
        if !matches_recovery_identity(
            &profile,
            origin.as_str(),
            approval.organization_id,
            recovery_machine_id,
        ) {
            return Err(StateError::EnrollmentMismatch);
        }
        if state.drain_owner(profile.installation_id)?.is_some() {
            return Err(StateError::ProfileDrained);
        }
        CredentialStore::with_profile(&state, &profile)
            .verify_replaceable_locked(CredentialIdentity::Machine)?;
        drop(profile_lock);
        drop(root_lock);
        state
            .redeem_and_replace_machine_credential(&client, &profile, code)
            .await?;
        Ok((alias, state))
    }

    fn has_recovery_candidate(&self, origin: &str) -> StateResult<bool> {
        let profiles = self.root.join("profiles");
        if !self.exists()? || !storage::directory_exists(&profiles)? {
            return Ok(false);
        }
        for entry in fs::read_dir(profiles)? {
            let entry = entry?;
            let name = entry.file_name();
            let folded = name.to_string_lossy().to_ascii_lowercase();
            let Ok(alias) = folded.parse::<ProfileAlias>() else {
                continue;
            };
            if name != folded.as_str() {
                continue;
            }
            let state = self.profile_path(&alias);
            if let Some(profile) = state.active_profile()? {
                if profile.origin() == origin && profile.kind == MachineKind::LocalDaemon {
                    return Ok(true);
                }
            } else if let Some(journal) = state.pending_enrollment()?
                && journal.intended.origin() == origin
                && journal.intended.kind == MachineKind::LocalDaemon
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn resolve_recovery_target(
        &self,
        explicit_alias: Option<&ProfileAlias>,
        origin: &str,
        organization_id: Uuid,
        machine_id: Uuid,
    ) -> StateResult<(ProfileAlias, bool)> {
        if let Some(alias) = explicit_alias {
            let state = self.profile_path(alias);
            if let Some(profile) = state.active_profile()? {
                if !matches_recovery_identity(&profile, origin, organization_id, machine_id) {
                    return Err(StateError::EnrollmentMismatch);
                }
                return Ok((alias.clone(), false));
            }
            if let Some(journal) = state.pending_enrollment()? {
                if !matches_recovery_identity(
                    &journal.intended,
                    origin,
                    organization_id,
                    machine_id,
                ) {
                    return Err(StateError::EnrollmentMismatch);
                }
                return Ok((alias.clone(), true));
            }
            return Err(StateError::ProfileMissing);
        }
        let profiles = self.root.join("profiles");
        if !self.exists()? || !storage::directory_exists(&profiles)? {
            return Err(StateError::EnrollmentMismatch);
        }
        let mut matched = Vec::new();
        for entry in fs::read_dir(profiles)? {
            let entry = entry?;
            let name = entry.file_name();
            let folded = name.to_string_lossy().to_ascii_lowercase();
            let Ok(alias) = folded.parse::<ProfileAlias>() else {
                continue;
            };
            if name != folded.as_str() {
                continue;
            }
            let state = self.profile_path(&alias);
            if let Some(profile) = state.active_profile()? {
                if matches_recovery_identity(&profile, origin, organization_id, machine_id) {
                    matched.push((alias, false));
                }
            } else if let Some(journal) = state.pending_enrollment()?
                && matches_recovery_identity(&journal.intended, origin, organization_id, machine_id)
            {
                matched.push((alias, true));
            }
        }
        if matched.len() == 1 {
            Ok(matched.remove(0))
        } else {
            Err(StateError::EnrollmentMismatch)
        }
    }

    /// Discard a credential-less journal after confirming remotely that its registration did not
    /// commit. For a committed and revoked Machine, reuse its journal and a fresh recovery code.
    /// # Errors
    /// Rejects an active profile, a mismatched Machine ID or a recoverable credential.
    pub fn discard_uncommitted_enrollment(
        &self,
        alias: &ProfileAlias,
        machine_id: Uuid,
    ) -> StateResult<()> {
        let state = self.profile_path(alias);
        if !storage::directory_exists(&state.dir)? {
            return Err(StateError::ProfileMissing);
        }
        let _operation = state.try_lock_enrollment()?;
        let _lock = state.lock()?;
        if state.active_profile()?.is_some() {
            return Err(StateError::AliasCollision);
        }
        let journal = state
            .pending_enrollment()?
            .ok_or(StateError::ProfileMissing)?;
        if journal.intended.machine_id != machine_id {
            return Err(StateError::EnrollmentMismatch);
        }
        match CredentialStore::with_profile(&state, &journal.intended)
            .get(CredentialIdentity::Machine)
        {
            Err(StateError::CredentialMissing) => storage::remove(&state.dir.join(JOURNAL)),
            Ok(_) => Err(StateError::EnrollmentUncertain { machine_id }),
            Err(error) => Err(error),
        }
    }

    /// Load the pending Machine identity without contacting Core.
    /// # Errors
    /// Rejects a missing or invalid enrollment journal.
    pub fn pending_enrollment_profile(&self, alias: &ProfileAlias) -> StateResult<Profile> {
        self.profile_path(alias)
            .pending_enrollment()?
            .map(|journal| journal.intended)
            .ok_or(StateError::ProfileMissing)
    }

    /// Return the origin of an existing or pending enrollment without contacting Core.
    /// # Errors
    /// Returns invalid state or an unknown alias.
    pub fn enrollment_origin(&self, alias: &ProfileAlias) -> StateResult<String> {
        let state = self.profile_path(alias);
        state
            .active_profile()?
            .or(state.pending_enrollment()?.map(|journal| journal.intended))
            .map(|profile| profile.origin().to_owned())
            .ok_or(StateError::ProfileMissing)
    }

    /// Complete local activation from a saved Machine secret, without contacting Core or redeeming.
    /// # Errors
    /// Reports uncertain enrollment when the journal exists but the credential did not reach its store.
    pub fn recover_enrollment(&self, alias: &ProfileAlias) -> StateResult<ProfileState> {
        let state = self.profile_path(alias);
        if !storage::directory_exists(&state.dir)? {
            return Err(StateError::ProfileMissing);
        }
        let _operation = state.try_lock_enrollment()?;
        let _lock = state.lock()?;
        if state.active_profile()?.is_some() {
            if state.pending_enrollment()?.is_some() {
                storage::remove(&state.dir.join(JOURNAL))?;
            }
            return Ok(state);
        }
        let journal = state
            .pending_enrollment()?
            .ok_or(StateError::ProfileMissing)?;
        let profile = &journal.intended;
        match CredentialStore::with_profile(&state, profile).get(CredentialIdentity::Machine) {
            Ok(secret) => {
                owlspace_client::MachineCredential::new(secret.expose())?;
            }
            Err(StateError::CredentialMissing) => {
                return Err(StateError::EnrollmentUncertain {
                    machine_id: profile.machine_id,
                });
            }
            Err(error) => return Err(error),
        }
        state.commit_profile(profile)?;
        Ok(state)
    }
}

fn fingerprint(code: &Secret) -> String {
    hex::encode(Sha256::digest(code.expose().as_bytes()))
}

fn choose_alias(host: &str, occupied: &BTreeSet<String>) -> StateResult<ProfileAlias> {
    if !occupied.contains("default") {
        return "default".parse();
    }
    let slug: String = host
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    let slug = if slug.is_empty() {
        "instance".to_owned()
    } else {
        slug
    };
    let short = slug[..slug.len().min(64)].trim_end_matches('-');
    let slug = if short.parse::<ProfileAlias>().is_err() {
        format!("instance-{short}")
    } else {
        slug
    };
    for index in 1..=occupied.len() + 1 {
        let suffix = if index == 1 {
            String::new()
        } else {
            format!("-{index}")
        };
        let base = slug[..slug.len().min(64 - suffix.len())].trim_end_matches('-');
        let candidate = format!("{base}{suffix}");
        if !occupied.contains(&candidate) {
            return candidate.parse();
        }
    }
    Err(StateError::AliasCollision)
}

fn matches_recovery_identity(
    profile: &Profile,
    origin: &str,
    organization_id: Uuid,
    machine_id: Uuid,
) -> bool {
    profile.origin() == origin
        && profile.organization_id == organization_id
        && profile.machine_id == machine_id
        && profile.kind == MachineKind::LocalDaemon
}

fn check_recovery(
    journal: Option<&EnrollmentJournal>,
    options: &EnrollmentOptions<'_>,
    origin: &str,
    fingerprint: &str,
) -> StateResult<()> {
    if let Some(journal) = journal
        && journal.attempted_codes.contains(fingerprint)
    {
        return Err(StateError::EnrollmentUncertain {
            machine_id: journal.intended.machine_id,
        });
    }
    match (journal, options.recovery_machine_id) {
        (None, None) => Ok(()),
        (Some(journal), Some(id))
            if journal.intended.machine_id == id
                && options.organization_id == Some(journal.intended.organization_id)
                && journal.intended.origin() == origin =>
        {
            Ok(())
        }
        (Some(journal), None) => Err(StateError::EnrollmentUncertain {
            machine_id: journal.intended.machine_id,
        }),
        _ => Err(StateError::EnrollmentMismatch),
    }
}

impl ProfileState {
    pub(super) fn try_lock_enrollment(&self) -> StateResult<super::Lock> {
        storage::lock(&self.dir.join("enrollment.lock"))
    }

    async fn redeem_and_save(
        &self,
        client: &OwlSpaceClient,
        journal: &EnrollmentJournal,
        code: &Secret,
        repairing: bool,
    ) -> StateResult<()> {
        let profile = &journal.intended;
        let uncertain = || StateError::EnrollmentUncertain {
            machine_id: profile.machine_id,
        };
        let issued = client
            .redeem_enrollment(&EnrollmentRedemption {
                code: code.expose().into(),
                organization_id: profile.organization_id,
                machine_id: profile.machine_id,
                installation_id: profile.installation_id,
                name: profile.name.clone(),
            })
            .await;
        if matches!(
            issued,
            Err(ClientError::Transport | ClientError::UnknownCommit | ClientError::HttpStatus(_))
        ) {
            return Err(uncertain());
        }
        let _profile_lock = self.lock().map_err(|_| uncertain())?;
        // Guard against a different journal or activation, even if another CLI
        // version did not take the operation lock.
        if self.active_profile().map_err(|_| uncertain())?.is_some()
            || !self
                .pending_enrollment()
                .map_err(|_| uncertain())?
                .is_some_and(|pending| {
                    pending.intended.installation_id == profile.installation_id
                        && pending.attempted_codes == journal.attempted_codes
                })
        {
            return Err(uncertain());
        }
        let issued = match issued {
            Ok(issued) => issued,
            Err(error) => {
                if !repairing {
                    storage::remove(&self.dir.join(JOURNAL))?;
                }
                return Err(error.into());
            }
        };
        if issued.organization_id != profile.organization_id
            || issued.machine_id != profile.machine_id
        {
            return Err(uncertain());
        }
        let save = || -> StateResult<()> {
            owlspace_client::MachineCredential::new(&issued.credential)?;
            CredentialStore::with_profile(self, profile)
                .put_locked(CredentialIdentity::Machine, Secret::new(issued.credential))?;
            self.commit_profile(profile)
        };
        save().map_err(|_| uncertain())
    }

    async fn redeem_and_replace_machine_credential(
        &self,
        client: &OwlSpaceClient,
        profile: &Profile,
        code: &Secret,
    ) -> StateResult<()> {
        let uncertain = || StateError::CredentialRecoveryUncertain {
            machine_id: profile.machine_id,
        };
        let issued = client
            .redeem_enrollment(&EnrollmentRedemption {
                code: code.expose().into(),
                organization_id: profile.organization_id,
                machine_id: profile.machine_id,
                installation_id: profile.installation_id,
                name: profile.name.clone(),
            })
            .await;
        if matches!(
            issued,
            Err(ClientError::Transport | ClientError::UnknownCommit | ClientError::HttpStatus(_))
        ) {
            return Err(uncertain());
        }
        let issued = issued?;
        if issued.organization_id != profile.organization_id
            || issued.machine_id != profile.machine_id
        {
            return Err(uncertain());
        }
        let _profile_lock = self.lock().map_err(|_| uncertain())?;
        let current = self.active_profile().map_err(|_| uncertain())?;
        if !current.is_some_and(|current| {
            current.origin() == profile.origin()
                && current.organization_id == profile.organization_id
                && current.machine_id == profile.machine_id
                && current.installation_id == profile.installation_id
                && current.kind == profile.kind
                && current.credential_backend == profile.credential_backend
        }) || self
            .drain_owner(profile.installation_id)
            .map_err(|_| uncertain())?
            .is_some()
        {
            return Err(uncertain());
        }
        let save = || -> StateResult<()> {
            owlspace_client::MachineCredential::new(&issued.credential)?;
            CredentialStore::with_profile(self, profile)
                .put_locked(CredentialIdentity::Machine, Secret::new(issued.credential))
        };
        save().map_err(|_| uncertain())
    }

    fn pending_enrollment(&self) -> StateResult<Option<EnrollmentJournal>> {
        if !storage::directory_exists(&self.dir)? {
            return Ok(None);
        }
        let pending: Option<EnrollmentJournal> =
            storage::load(&self.dir.join(JOURNAL), Format::Json)?;
        if let Some(journal) = &pending {
            journal.intended.validate()?;
        }
        Ok(pending)
    }

    fn commit_profile(&self, profile: &Profile) -> StateResult<()> {
        storage::save(&self.dir.join("profile.toml"), Format::Toml, profile, false)?;
        storage::remove(&self.dir.join(JOURNAL))
    }
}
