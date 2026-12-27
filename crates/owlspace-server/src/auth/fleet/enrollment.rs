use owlspace_types::fleet::{
    EnrollmentApproval, EnrollmentIssued, EnrollmentReceipt, EnrollmentRedemption,
    EnrollmentRequest, MachineCredentialIssued, MachineKind, MachineRegistration,
};
use sqlx::{PgConnection, Postgres, Transaction};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

use super::{
    FleetEffects, Machine, MachineKindExt, bump_bindings, check_text, denied, load_machine,
    lock_machine, machine_registrations,
};
use crate::{
    auth::{AuthError, AuthService, Result, Secret, VerifiedSession, matches_digest},
    authority::{
        AuthorityError, AuthorizedHuman, FleetAddition, HumanCaller, InviteScope, OrgAction,
        OrgRole, OwnershipMode, WorkspaceAction, WorkspaceAdmission, lock_accounts,
        lock_workspace_set,
        records::{AuditOutcome, audit},
        workspace_authority_sql,
    },
};

/// Identity and initial Workspace bindings for an owned managed Machine.
pub struct ManagedMachineRegistration {
    pub organization_id: Uuid,
    pub machine_id: Uuid,
    pub installation_id: Uuid,
    pub name: String,
    pub workspace_ids: Vec<Uuid>,
}

const ENROLLMENT_PREFIX: &str = "owls_enroll_";
const MAX_INITIAL_BINDINGS: usize = 1024;

#[derive(sqlx::FromRow)]
struct Enrollment {
    organization_id: Uuid,
    account_id: Uuid,
    recovery_machine_id: Option<Uuid>,
    kind: String,
    verifier: Vec<u8>,
}

async fn load_enrollment(db: &mut PgConnection, secret: &Secret, lock: bool) -> Result<Enrollment> {
    macro_rules! lookup {
        ($locking:literal) => { concat!("SELECT e.organization_id, e.account_id, e.recovery_machine_id, e.kind, e.verifier FROM enrollments e
            JOIN accounts a ON a.id = e.account_id AND a.status = 'active'
            WHERE e.id = $1 AND e.consumed_at IS NULL AND e.expires_at > clock_timestamp()", $locking) };
    }
    let row: Enrollment = sqlx::query_as(if lock {
        lookup!(" FOR UPDATE OF e")
    } else {
        lookup!("")
    })
    .bind(secret.id)
    .fetch_optional(db)
    .await?
    .ok_or(AuthError::Unauthorized)?;
    if !matches_digest(&row.verifier, &secret.verifier()) {
        return Err(AuthError::Unauthorized);
    }
    Ok(row)
}

async fn approved_workspaces(
    db: &mut PgConnection,
    org: Uuid,
    enrollment_id: Uuid,
) -> Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar(
        "SELECT workspace_id FROM enrollment_workspaces
        WHERE (organization_id, enrollment_id) = ($1, $2) ORDER BY workspace_id",
    )
    .bind(org)
    .bind(enrollment_id)
    .fetch_all(db)
    .await?)
}

impl AuthService {
    async fn authorize_attachments(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        org: Uuid,
        workspace_ids: &[Uuid],
    ) -> Result<()> {
        if workspace_ids.is_empty() {
            return Ok(());
        }
        lock_workspace_set(tx, org, workspace_ids).await?;
        let admissions: Vec<WorkspaceAdmission> = sqlx::query_as(workspace_authority_sql!(@select
            "$3", "$4", "", " AND w.organization_id=$1 AND w.id=ANY($2)"
        ))
        .bind(org)
        .bind(workspace_ids)
        .bind(caller.account_id)
        .bind(self.authority.authorizer().single_organization())
        .fetch_all(&mut **tx)
        .await?;
        if admissions.len() != workspace_ids.len() {
            return Err(denied());
        }
        for admission in admissions {
            admission.authorize(caller.account_id, WorkspaceAction::Write)?;
        }
        Ok(())
    }

    /// Register an owned managed Machine and its initial bindings on a wrapper-owned transaction.
    /// Return the credential and publish the optional scheduler wake only after commit.
    ///
    /// # Errors
    /// Rejects stale authority, invalid bindings, conflicts, or quota exhaustion.
    pub async fn register_managed_machine(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        input: &ManagedMachineRegistration,
    ) -> Result<(MachineCredentialIssued, FleetEffects)> {
        let effects = self
            .register_managed_machine_record(tx, caller, input)
            .await?;
        let machine = Machine {
            organization_id: input.organization_id,
            id: input.machine_id,
        };
        let credential = issue_credential(tx, machine).await?;
        Ok((credential, effects))
    }

    pub(super) async fn register_managed_machine_record(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        input: &ManagedMachineRegistration,
    ) -> Result<FleetEffects> {
        let org = input.organization_id;
        let name = input.name.trim();
        check_text(name, 128, false)?;
        if input.workspace_ids.len() > MAX_INITIAL_BINDINGS
            || input.machine_id.is_nil()
            || input.installation_id.is_nil()
        {
            return Err(AuthError::Invalid);
        }
        let mut workspace_ids = input.workspace_ids.clone();
        workspace_ids.sort_unstable();
        workspace_ids.dedup();
        lock_accounts(tx, &[caller.account_id]).await?;
        self.authority.lock_org_exclusive(tx, org).await?;
        let actor = self
            .authority
            .authorizer()
            .organization(tx, caller, org, OrgAction::IssueEnrollment)
            .await?;
        let machine = Machine {
            organization_id: org,
            id: input.machine_id,
        };
        let kind = MachineKind::ManagedService;
        self.check_new_machine(tx, machine, input.installation_id, kind)
            .await?;
        self.authorize_attachments(tx, caller, org, &workspace_ids)
            .await?;
        insert_machine(
            tx,
            machine,
            caller,
            input.installation_id,
            kind.as_str(),
            name,
        )
        .await?;
        let wake = attach_workspaces(tx, machine, workspace_ids).await?;
        audit(
            tx,
            InviteScope::Organization(org),
            actor,
            machine.id,
            AuditOutcome::Fleet("machine.managed.register"),
        )
        .await?;
        Ok(FleetEffects::new(wake, Some(machine_delta(org, 1))))
    }

    async fn check_new_machine(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        machine: Machine,
        installation_id: Uuid,
        kind: MachineKind,
    ) -> Result<()> {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM machines WHERE organization_id = $1 AND (id = $2 OR installation_id = $3))")
            .bind(machine.organization_id).bind(machine.id).bind(installation_id).fetch_one(&mut **tx).await?;
        if exists {
            return Err(AuthError::Conflict);
        }
        self.authority
            .check_fleet_addition(
                tx,
                machine.organization_id,
                FleetAddition::Machine {
                    machine_id: machine.id,
                    kind,
                    ownership_mode: OwnershipMode::OwnerBound,
                },
            )
            .await?;
        Ok(())
    }

    pub(super) async fn issue_enrollment(
        &self,
        session: &VerifiedSession,
        org: Uuid,
        mut request: EnrollmentRequest,
    ) -> Result<EnrollmentIssued> {
        if request.workspace_ids.len() > MAX_INITIAL_BINDINGS {
            return Err(AuthError::Invalid);
        }
        request.workspace_ids.sort_unstable();
        request.workspace_ids.dedup();
        let mut tx = self.begin().await?;
        let caller = self
            .fence_organization(&mut tx, session, org, OrgRole::Member)
            .await?;
        let actor = self
            .authority
            .authorizer()
            .organization(&mut tx, caller, org, OrgAction::IssueEnrollment)
            .await?;
        self.authority.check_write_access(&mut tx, org).await?;
        self.authorize_attachments(&mut tx, caller, org, &request.workspace_ids)
            .await?;
        if let Some(id) = request.recovery_machine_id {
            let machine = lock_machine(
                &mut tx,
                Machine {
                    organization_id: org,
                    id,
                },
            )
            .await?;
            if machine.owner_account_id != caller.account_id
                || machine.kind != request.kind.as_str()
            {
                return Err(denied());
            }
            if machine.credential_active
                || super::cloud::connection_state(
                    &mut tx,
                    Machine {
                        organization_id: org,
                        id,
                    },
                )
                .await?
                .is_some()
            {
                return Err(AuthError::Conflict);
            }
        }
        self.recheck_caller(&mut tx, session).await?;
        let secret = Secret::mint()?;
        let expires: OffsetDateTime = sqlx::query_scalar("INSERT INTO enrollments
            (id, organization_id, account_id, recovery_machine_id, kind, verifier, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6, clock_timestamp() + interval '10 minutes') RETURNING expires_at")
            .bind(secret.id).bind(org).bind(caller.account_id).bind(request.recovery_machine_id)
            .bind(request.kind.as_str()).bind(secret.verifier().as_slice()).fetch_one(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO enrollment_workspaces (organization_id, enrollment_id, workspace_id)
            SELECT $1, $2, workspace_id FROM unnest($3::uuid[]) AS workspace_id",
        )
        .bind(org)
        .bind(secret.id)
        .bind(&request.workspace_ids)
        .execute(&mut *tx)
        .await?;
        audit(
            &mut tx,
            InviteScope::Organization(org),
            actor,
            secret.id,
            AuditOutcome::Fleet("machine.enrollment.issue"),
        )
        .await?;
        let expires_at = expires.format(&Rfc3339).map_err(|_| AuthError::Internal)?;
        tx.commit().await?;
        Ok(EnrollmentIssued {
            code: secret.encode(ENROLLMENT_PREFIX),
            setup_id: secret.id,
            expires_at,
        })
    }

    pub(super) async fn enrollment_receipt(
        &self,
        session: &VerifiedSession,
        org: Uuid,
        setup_id: Uuid,
    ) -> Result<EnrollmentReceipt> {
        let mut tx = self.begin_read().await?;
        let caller = self.recheck_caller(&mut tx, session).await?;
        match self
            .fleet_role(&mut tx, caller, org, OrgAction::IssueEnrollment)
            .await
        {
            Ok(_) => {}
            Err(AuthError::Authority(
                AuthorityError::Denied | AuthorityError::OrganizationSuspended,
            )) => {
                return Err(AuthError::NotFound);
            }
            Err(error) => return Err(error),
        }
        let (expires_at, redeemed_machine_id): (OffsetDateTime, Option<Uuid>) = sqlx::query_as(
            "SELECT e.expires_at, e.redeemed_machine_id FROM enrollments e
                WHERE (e.organization_id,e.id,e.account_id) = ($1,$2,$3)
                  AND e.kind = 'local_daemon' AND e.expires_at > clock_timestamp()
                  AND (e.consumed_at IS NULL OR EXISTS (
                    SELECT 1 FROM machines m WHERE (m.organization_id,m.id,m.owner_account_id)
                        = (e.organization_id,e.redeemed_machine_id,e.account_id)
                    AND m.retired_at IS NULL))",
        )
        .bind(org)
        .bind(setup_id)
        .bind(caller.account_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AuthError::NotFound)?;
        tx.commit().await?;
        Ok(EnrollmentReceipt {
            setup_id,
            expires_at: expires_at
                .format(&Rfc3339)
                .map_err(|_| AuthError::Internal)?,
            redeemed_machine_id,
        })
    }

    pub(super) async fn inspect_enrollment(&self, code: &str) -> Result<EnrollmentApproval> {
        let secret = Secret::parse(code, ENROLLMENT_PREFIX)?;
        let mut tx = self.begin_read().await?;
        let row = load_enrollment(&mut tx, &secret, false).await?;
        let workspace_ids = approved_workspaces(&mut tx, row.organization_id, secret.id).await?;
        tx.commit().await?;
        Ok(EnrollmentApproval {
            organization_id: row.organization_id,
            kind: MachineKind::from_text(&row.kind)?,
            workspace_ids,
            recovery_machine_id: row.recovery_machine_id,
        })
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Redemption validates the code, Machine, and target under one lock sequence"
    )]
    pub(super) async fn redeem_enrollment(
        &self,
        request: EnrollmentRedemption,
    ) -> Result<(MachineCredentialIssued, Option<OffsetDateTime>)> {
        let secret = Secret::parse(&request.code, ENROLLMENT_PREFIX)?;
        let name = request.name.trim();
        check_text(name, 128, false)?;
        if request.machine_id.is_nil() || request.installation_id.is_nil() {
            return Err(AuthError::Invalid);
        }
        let mut tx = self.begin().await?;
        let initial = load_enrollment(&mut tx, &secret, false).await?;
        let organization_id = initial.organization_id;
        if organization_id != request.organization_id
            || initial
                .recovery_machine_id
                .is_some_and(|id| id != request.machine_id)
        {
            return Err(denied());
        }
        let caller = HumanCaller {
            account_id: initial.account_id,
        };
        lock_accounts(&mut tx, &[caller.account_id]).await?;
        self.authority
            .lock_org_exclusive(&mut tx, organization_id)
            .await?;
        let role = self
            .fleet_role(
                &mut tx,
                caller,
                organization_id,
                OrgAction::RedeemEnrollment,
            )
            .await?;
        self.authority
            .check_write_access(&mut tx, organization_id)
            .await?;
        let machine = Machine {
            organization_id,
            id: request.machine_id,
        };
        // A competing redemption may have consumed this same code while we waited for the Org.
        let initial = load_enrollment(&mut tx, &secret, false).await?;
        let kind = MachineKind::from_text(&initial.kind)?;
        let admission = if initial.recovery_machine_id.is_none() {
            self.check_new_machine(&mut tx, machine, request.installation_id, kind)
                .await
        } else {
            let row = load_machine(&mut tx, machine, false).await?;
            if row.owner_account_id != caller.account_id
                || row.installation_id != request.installation_id
                || row.kind != initial.kind
                || row.credential_active
                || super::cloud::connection_state(&mut tx, machine)
                    .await?
                    .is_some()
            {
                return Err(AuthError::Conflict);
            }
            // Reactivation adds one active Machine, just like an initial credential. A live
            // Machine attaching to another Workspace has no new Organization charge.
            self.authority
                .check_fleet_addition(
                    &mut tx,
                    organization_id,
                    FleetAddition::Machine {
                        machine_id: machine.id,
                        kind,
                        ownership_mode: OwnershipMode::OwnerBound,
                    },
                )
                .await
                .map_err(AuthError::from)
        };
        if let Err(error) = admission {
            return Err(self.rollback_authority_error(tx, None, error).await);
        }
        // Workspace locks precede credential and Machine writes; approval is immutable.
        let workspace_ids = approved_workspaces(&mut tx, organization_id, secret.id).await?;
        self.authorize_attachments(&mut tx, caller, organization_id, &workspace_ids)
            .await?;
        let row = load_enrollment(&mut tx, &secret, true).await?;
        prepare_machine(&mut tx, machine, caller, &row, &request).await?;
        let credential = issue_credential(&mut tx, machine).await?;
        let wake = attach_workspaces(&mut tx, machine, workspace_ids).await?;
        let consumed = sqlx::query("UPDATE enrollments SET consumed_at = clock_timestamp(), redeemed_machine_id = $3
            WHERE (organization_id, id) = ($1, $2) AND expires_at > clock_timestamp() AND consumed_at IS NULL")
            .bind(organization_id).bind(secret.id).bind(machine.id).execute(&mut *tx).await?.rows_affected();
        if consumed == 0 {
            return Err(AuthError::Unauthorized);
        }
        audit(
            &mut tx,
            InviteScope::Organization(organization_id),
            AuthorizedHuman {
                account_id: caller.account_id,
                principal_id: None,
                organization_role: role,
            },
            machine.id,
            AuditOutcome::Fleet("machine.enrollment.redeem"),
        )
        .await?;
        tx.commit().await?;
        self.publish_usage(machine_delta(organization_id, 1)).await;
        Ok((credential, wake))
    }

    pub(super) async fn organization_machines(
        &self,
        session: &VerifiedSession,
        org: Uuid,
    ) -> Result<Vec<MachineRegistration>> {
        let mut tx = self.begin_read().await?;
        let caller = self.recheck_caller(&mut tx, session).await?;
        let role = self
            .fleet_role(&mut tx, caller, org, OrgAction::Discover)
            .await?;
        let machines =
            machine_registrations(&mut tx, org, caller, role >= OrgRole::Admin, None, None).await?;
        tx.commit().await?;
        Ok(machines)
    }

    pub(super) async fn machine_registration(
        &self,
        session: &VerifiedSession,
        machine: Machine,
    ) -> Result<MachineRegistration> {
        let mut tx = self.begin_read().await?;
        let caller = self.recheck_caller(&mut tx, session).await?;
        let role = self
            .fleet_role(
                &mut tx,
                caller,
                machine.organization_id,
                OrgAction::Discover,
            )
            .await?;
        let row = load_machine(&mut tx, machine, false).await?;
        if row.owner_account_id != caller.account_id && role < OrgRole::Admin {
            return Err(denied());
        }
        let registration = machine_registrations(
            &mut tx,
            machine.organization_id,
            caller,
            role >= OrgRole::Admin,
            None,
            Some(machine.id),
        )
        .await?
        .pop()
        .ok_or(AuthError::NotFound)?;
        tx.commit().await?;
        Ok(registration)
    }

    pub(super) async fn revoke_machine(
        &self,
        session: &VerifiedSession,
        machine: Machine,
    ) -> Result<()> {
        let mut tx = self.begin().await?;
        let (caller, role) = self.fleet_session(&mut tx, session, machine).await?;
        let changed = self
            .revoke_machine_in(&mut tx, caller, role, machine, false)
            .await?;
        tx.commit().await?;
        if changed.is_some() {
            self.publish_usage(machine_delta(machine.organization_id, -1))
                .await;
        }
        Ok(())
    }

    /// Disable a managed Machine's credential and kick its current carriers.
    /// Publish the optional scheduler wake only after committing the wrapper's transaction.
    ///
    /// # Errors
    /// Rejects stale authority or a Machine that is not managed.
    pub async fn disable_managed_machine(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        org: Uuid,
        machine_id: Uuid,
    ) -> Result<FleetEffects> {
        lock_accounts(tx, &[caller.account_id]).await?;
        self.authority.lock_org_exclusive(tx, org).await?;
        let role = self
            .fleet_role(tx, caller, org, OrgAction::Discover)
            .await?;
        let wake = self
            .revoke_machine_in(
                tx,
                caller,
                role,
                Machine {
                    organization_id: org,
                    id: machine_id,
                },
                true,
            )
            .await?;
        Ok(FleetEffects::new(
            wake,
            wake.map(|_| machine_delta(org, -1)),
        ))
    }

    async fn revoke_machine_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        role: OrgRole,
        machine: Machine,
        managed_only: bool,
    ) -> Result<Option<OffsetDateTime>> {
        let row = self.lock_owned_machine(tx, machine, caller, role).await?;
        if managed_only && row.kind != MachineKind::ManagedService.as_str() {
            return Err(denied());
        }
        if !row.credential_active {
            return Ok(None);
        }
        sqlx::query(
            "UPDATE machine_credentials SET revoked_at = clock_timestamp()
            WHERE (organization_id, machine_id) = ($1, $2) AND revoked_at IS NULL",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .execute(&mut **tx)
        .await?;
        sqlx::query(
            "UPDATE machines SET credential_version = credential_version + 1
            WHERE (organization_id, id) = ($1, $2)",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .execute(&mut **tx)
        .await?;
        super::device_login::cancel_live(tx, machine).await?;
        crate::carriers::kick_machine(tx, machine.organization_id, machine.id, None, None).await?;
        audit(
            tx,
            InviteScope::Organization(machine.organization_id),
            AuthorizedHuman {
                account_id: caller.account_id,
                principal_id: None,
                organization_role: role,
            },
            machine.id,
            AuditOutcome::Fleet("machine.credential.revoke"),
        )
        .await?;
        Ok(Some(OffsetDateTime::now_utc()))
    }
}

pub(super) fn machine_delta(org: Uuid, delta: i64) -> crate::UsageEvent {
    crate::UsageEvent::ResourceDelta {
        organization_id: org,
        workspace_id: None,
        resource: crate::UsageResource::Machine,
        delta,
    }
}

async fn issue_credential(
    db: &mut PgConnection,
    machine: Machine,
) -> Result<MachineCredentialIssued> {
    let secret = Secret::mint()?;
    sqlx::query("INSERT INTO machine_credentials (id, organization_id, machine_id, verifier, credential_version)
        SELECT $3, organization_id, id, $4, credential_version FROM machines WHERE (organization_id, id) = ($1, $2)")
        .bind(machine.organization_id).bind(machine.id).bind(secret.id).bind(secret.verifier().as_slice()).execute(db).await?;
    Ok(MachineCredentialIssued {
        organization_id: machine.organization_id,
        machine_id: machine.id,
        credential: secret.encode(super::MACHINE_PREFIX),
    })
}

pub(super) async fn attach_workspaces(
    db: &mut PgConnection,
    machine: Machine,
    mut workspace_ids: Vec<Uuid>,
) -> Result<Option<OffsetDateTime>> {
    if workspace_ids.is_empty() {
        return Ok(None);
    }
    workspace_ids.sort_unstable();
    workspace_ids.dedup();
    let machines = vec![machine.id; workspace_ids.len()];
    let changed =
        !crate::authority::attach_bindings(db, machine.organization_id, &workspace_ids, &machines)
            .await?
            .is_empty();
    Ok(if changed {
        Some(bump_bindings(db, machine).await?)
    } else {
        None
    })
}

async fn insert_machine(
    db: &mut PgConnection,
    machine: Machine,
    caller: HumanCaller,
    installation_id: Uuid,
    kind: &str,
    name: &str,
) -> Result<()> {
    let inserted = sqlx::query(
        "INSERT INTO machines (organization_id, id, owner_account_id, installation_id, kind, name)
        VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
    )
    .bind(machine.organization_id)
    .bind(machine.id)
    .bind(caller.account_id)
    .bind(installation_id)
    .bind(kind)
    .bind(name)
    .execute(db)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Err(AuthError::Conflict);
    }
    Ok(())
}

async fn prepare_machine(
    db: &mut PgConnection,
    machine: Machine,
    caller: HumanCaller,
    row: &Enrollment,
    request: &EnrollmentRedemption,
) -> Result<()> {
    if row.recovery_machine_id.is_some() {
        let existing = lock_machine(db, machine).await?;
        if existing.owner_account_id != caller.account_id
            || existing.installation_id != request.installation_id
            || existing.kind != row.kind
            || existing.credential_active
        {
            return Err(AuthError::Conflict);
        }
    } else {
        insert_machine(
            db,
            machine,
            caller,
            request.installation_id,
            &row.kind,
            request.name.trim(),
        )
        .await?;
    }
    Ok(())
}
