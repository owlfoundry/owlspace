use std::collections::BTreeSet;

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
        let fingerprint = hex::encode(Sha256::digest(code.expose().as_bytes()));
        if state.active_profile()?.is_some() {
            return Err(StateError::AliasCollision);
        }
        check_recovery(
            state.pending_enrollment()?.as_ref(),
            options,
            origin.as_str(),
            &fingerprint,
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
        let _profile_lock = {
            let _root_lock = self.lock()?;
            self.check_alias(options.alias)?;
            storage::private_dir(&state.dir)?;
            state.lock()?
        };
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
        state
            .redeem_and_save(&client, &journal.intended, code, repairing)
            .await?;
        Ok(state)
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
    async fn redeem_and_save(
        &self,
        client: &OwlSpaceClient,
        profile: &Profile,
        code: &Secret,
        repairing: bool,
    ) -> StateResult<()> {
        let issued = client
            .redeem_enrollment(&EnrollmentRedemption {
                code: code.expose().into(),
                organization_id: profile.organization_id,
                machine_id: profile.machine_id,
                installation_id: profile.installation_id,
                name: profile.name.clone(),
            })
            .await;
        let issued = match issued {
            Ok(issued) => issued,
            Err(
                ClientError::Transport | ClientError::UnknownCommit | ClientError::HttpStatus(_),
            ) => {
                return Err(StateError::EnrollmentUncertain {
                    machine_id: profile.machine_id,
                });
            }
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
            return Err(StateError::EnrollmentUncertain {
                machine_id: profile.machine_id,
            });
        }
        let save = || -> StateResult<()> {
            owlspace_client::MachineCredential::new(&issued.credential)?;
            CredentialStore::with_profile(self, profile)
                .put_locked(CredentialIdentity::Machine, Secret::new(issued.credential))?;
            self.commit_profile(profile)
        };
        save().map_err(|_| StateError::EnrollmentUncertain {
            machine_id: profile.machine_id,
        })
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
