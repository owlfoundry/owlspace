use owlspace_types::fleet::{
    EnrollmentApproval, EnrollmentIssued, EnrollmentRedemption, EnrollmentRequest,
    MachineCredentialIssued, MachineKind, MachineRegistration,
};
use sqlx::{PgConnection, Postgres, Transaction};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

use super::{
    Machine, MachineKindExt, bump_bindings, check_text, denied, load_machine, lock_machine,
};
use crate::{
    auth::{AuthError, AuthService, Result, Secret, StepUpProof, VerifiedSession, matches_digest},
    authority::{
        AuthorizedHuman, HumanCaller, InviteScope, OrgAction, OrgRole, StepUp, WorkspaceScope,
        lock_accounts, lock_workspace,
        records::{AuditOutcome, audit},
    },
};

const ENROLLMENT_PREFIX: &str = "owls_enroll_";
const MAX_INITIAL_BINDINGS: usize = 64;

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
        ($locking:literal) => { concat!("SELECT organization_id, account_id, recovery_machine_id, kind, verifier FROM enrollments
            WHERE id = $1 AND consumed_at IS NULL AND expires_at > clock_timestamp()", $locking) };
    }
    let row: Enrollment = sqlx::query_as(if lock {
        lookup!(" FOR UPDATE")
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
        for &workspace_id in workspace_ids {
            let scope = WorkspaceScope {
                organization_id: org,
                workspace_id,
            };
            lock_workspace(tx, scope).await?;
            self.authorize_attachment(tx, caller, scope).await?;
        }
        Ok(())
    }

    pub(super) async fn issue_enrollment(
        &self,
        session: &VerifiedSession,
        proof: &StepUpProof,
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
            .fence_organization(&mut tx, session, Some(proof), org, OrgRole::Member)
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
            if machine.credential_active {
                return Err(AuthError::Conflict);
            }
        }
        self.recheck_caller(&mut tx, session, Some(proof)).await?;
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
            expires_at,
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
            step_up: StepUp::Absent,
        };
        lock_accounts(&mut tx, &[caller.account_id]).await?;
        self.authority.lock_org(&mut tx, organization_id).await?;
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
        // Workspace locks precede credential and Machine writes; approval is immutable.
        let workspace_ids = approved_workspaces(&mut tx, organization_id, secret.id).await?;
        self.authorize_attachments(&mut tx, caller, organization_id, &workspace_ids)
            .await?;
        let row = load_enrollment(&mut tx, &secret, true).await?;
        let machine = Machine {
            organization_id,
            id: request.machine_id,
        };
        prepare_machine(&mut tx, machine, caller, &row, &request).await?;
        let credential = Secret::mint()?;
        sqlx::query("INSERT INTO machine_credentials (id, organization_id, machine_id, verifier, credential_version)
            SELECT $3, organization_id, id, $4, credential_version FROM machines WHERE (organization_id, id) = ($1, $2)")
            .bind(organization_id).bind(machine.id).bind(credential.id).bind(credential.verifier().as_slice()).execute(&mut *tx).await?;
        let mut changed = false;
        for workspace_id in workspace_ids {
            changed |= super::bindings::attach(
                &mut tx,
                WorkspaceScope {
                    organization_id,
                    workspace_id,
                },
                machine.id,
            )
            .await?;
        }
        let wake = if changed {
            Some(bump_bindings(&mut tx, machine).await?)
        } else {
            None
        };
        let consumed = sqlx::query("UPDATE enrollments SET consumed_at = clock_timestamp()
            WHERE (organization_id, id) = ($1, $2) AND expires_at > clock_timestamp() AND consumed_at IS NULL")
            .bind(organization_id).bind(secret.id).execute(&mut *tx).await?.rows_affected();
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
        Ok((
            MachineCredentialIssued {
                organization_id,
                machine_id: machine.id,
                credential: credential.encode(super::MACHINE_PREFIX),
            },
            wake,
        ))
    }

    pub(super) async fn machine_registration(
        &self,
        session: &VerifiedSession,
        machine: Machine,
    ) -> Result<MachineRegistration> {
        let mut tx = self.begin_read().await?;
        let caller = self.recheck_caller(&mut tx, session, None).await?;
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
        tx.commit().await?;
        Ok(MachineRegistration {
            organization_id: machine.organization_id,
            machine_id: machine.id,
            name: row.name,
            kind: MachineKind::from_text(&row.kind)?,
            credential_active: row.credential_active,
        })
    }

    pub(super) async fn revoke_machine(
        &self,
        session: &VerifiedSession,
        machine: Machine,
    ) -> Result<()> {
        let mut tx = self.begin().await?;
        let (caller, role) = self.fleet_session(&mut tx, session, None, machine).await?;
        if self
            .lock_owned_machine(&mut tx, machine, caller, role)
            .await?
            .credential_active
        {
            sqlx::query(
                "UPDATE machine_credentials SET revoked_at = clock_timestamp()
                WHERE (organization_id, machine_id) = ($1, $2) AND revoked_at IS NULL",
            )
            .bind(machine.organization_id)
            .bind(machine.id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE machines SET credential_version = credential_version + 1
                WHERE (organization_id, id) = ($1, $2)",
            )
            .bind(machine.organization_id)
            .bind(machine.id)
            .execute(&mut *tx)
            .await?;
            crate::carriers::kick_machine(&mut tx, machine.organization_id, machine.id, None, None)
                .await?;
            audit(
                &mut tx,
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
        }
        tx.commit().await?;
        Ok(())
    }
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
        let inserted = sqlx::query("INSERT INTO machines (organization_id, id, owner_account_id, installation_id, kind, name)
                VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING")
                .bind(machine.organization_id).bind(machine.id).bind(caller.account_id).bind(request.installation_id)
                .bind(&row.kind).bind(request.name.trim()).execute(db).await?.rows_affected();
        if inserted == 0 {
            return Err(AuthError::Conflict);
        }
    }
    Ok(())
}
