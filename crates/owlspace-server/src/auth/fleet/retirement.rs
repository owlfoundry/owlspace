use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Machine, agents::agent_delta, denied, enrollment::machine_delta};
use crate::auth::{AuthError, AuthService, Result, VerifiedSession};
use crate::authority::{
    AuthorityError, InviteScope, OrgAction, OrgRole, WorkspaceScope,
    records::{AuditOutcome, audit},
};

impl AuthService {
    pub(super) async fn retire_machine(
        &self,
        session: &VerifiedSession,
        machine: Machine,
    ) -> Result<Option<OffsetDateTime>> {
        let org = machine.organization_id;
        let id = machine.id;
        let mut tx = self.begin().await?;
        let owner: Uuid = sqlx::query_scalar(
            "SELECT owner_account_id FROM machines WHERE (organization_id, id) = ($1, $2)
              AND kind = 'local_daemon' AND ownership_mode = 'owner_bound'",
        )
        .bind(org)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AuthError::NotFound)?;
        self.authority
            .fence_organization_write(&mut tx, org, &[session.account_id(), owner])
            .await
            .map_err(mask_foreign_scope)?;
        let caller = self.recheck_caller(&mut tx, session).await?;
        let actor = self
            .authority
            .authorizer()
            .organization(&mut tx, caller, org, OrgAction::Discover)
            .await
            .map_err(mask_foreign_scope)?;
        let role = actor.organization_role;
        if role < OrgRole::Member || (caller.account_id != owner && role < OrgRole::Admin) {
            return Err(denied());
        }

        let workspaces = lock_retirement_scope(&mut tx, machine).await?;
        let (retired, active): (bool, bool) = sqlx::query_as(
            "SELECT m.retired_at IS NOT NULL, EXISTS (SELECT 1 FROM machine_credentials c
              WHERE (c.organization_id, c.machine_id, c.credential_version) = (m.organization_id, m.id, m.credential_version)
                AND c.revoked_at IS NULL)
            FROM machines m WHERE (m.organization_id, m.id, m.owner_account_id) = ($1, $2, $3)
              AND m.kind = 'local_daemon' AND m.ownership_mode = 'owner_bound'
              AND NOT EXISTS (SELECT 1 FROM cloud_service_connections c
                WHERE (c.organization_id, c.machine_id) = (m.organization_id, m.id))
            FOR UPDATE OF m",
        )
        .bind(org)
        .bind(id)
        .bind(owner)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AuthError::NotFound)?;
        if retired {
            return Ok(None);
        }

        clear_machine_runtime(&mut tx, machine).await?;

        let mut binding_changed = false;
        let mut usage = Vec::new();
        let mut dm_projections = Vec::new();
        if active {
            usage.push(machine_delta(org, -1));
        }
        for workspace_id in workspaces {
            let scope = WorkspaceScope {
                organization_id: org,
                workspace_id,
            };
            if let Some(counted) = retire_attachment(&mut tx, scope, id).await? {
                binding_changed = true;
                if counted > 0 {
                    usage.push(agent_delta(scope, -counted));
                    dm_projections.push(scope);
                }
            }
        }
        sqlx::query("UPDATE machines SET retired_at = clock_timestamp(),
            credential_version = credential_version + 1,
            binding_version = binding_version + $3::boolean::int,
            binding_retry_at = NULL, binding_lease_until = NULL, observed_runtime_capabilities = NULL
            WHERE (organization_id, id) = ($1, $2)")
            .bind(org).bind(id).bind(binding_changed).execute(&mut *tx).await?;
        audit(
            &mut tx,
            InviteScope::Organization(org),
            actor,
            id,
            AuditOutcome::Fleet("machine.retire"),
        )
        .await?;
        tx.commit().await?;
        for event in usage {
            self.publish_usage(event).await;
        }
        for scope in dm_projections {
            self.hint_dm_projection(scope).await;
        }
        Ok(Some(OffsetDateTime::now_utc()))
    }
}

async fn lock_retirement_scope(db: &mut PgConnection, machine: Machine) -> Result<Vec<Uuid>> {
    let org = machine.organization_id;
    let id = machine.id;
    let workspaces: Vec<Uuid> = sqlx::query_scalar(
        "SELECT w.id FROM workspaces w JOIN workspace_machines b
              ON (w.organization_id, w.id) = (b.organization_id, b.workspace_id)
            WHERE (b.organization_id, b.machine_id) = ($1, $2) AND b.detached_at IS NULL
            ORDER BY w.id FOR UPDATE OF w",
    )
    .bind(org)
    .bind(id)
    .fetch_all(&mut *db)
    .await?;
    sqlx::query(
        "SELECT id FROM enrollments WHERE (organization_id, recovery_machine_id) = ($1, $2)
              AND consumed_at IS NULL ORDER BY id FOR UPDATE",
    )
    .bind(org)
    .bind(id)
    .fetch_all(&mut *db)
    .await?;
    Ok(workspaces)
}

async fn clear_machine_runtime(db: &mut PgConnection, machine: Machine) -> Result<()> {
    let org = machine.organization_id;
    let id = machine.id;
    sqlx::query(
        "UPDATE machine_credentials SET revoked_at = clock_timestamp()
            WHERE (organization_id, machine_id) = ($1, $2) AND revoked_at IS NULL",
    )
    .bind(org)
    .bind(id)
    .execute(&mut *db)
    .await?;
    for statement in [
        "DELETE FROM enrollments WHERE (organization_id, recovery_machine_id) = ($1, $2) AND consumed_at IS NULL",
        "DELETE FROM agent_connect_codes WHERE (organization_id, machine_id) = ($1, $2)",
        "DELETE FROM machine_project_directories WHERE (organization_id, machine_id) = ($1, $2)",
        "DELETE FROM machine_runtime_observations WHERE (organization_id, machine_id) = ($1, $2)",
        "UPDATE machine_runtime_slots SET unregistered_at = clock_timestamp()
                WHERE (organization_id, machine_id) = ($1, $2) AND unregistered_at IS NULL",
    ] {
        sqlx::query(statement)
            .bind(org)
            .bind(id)
            .execute(&mut *db)
            .await?;
    }
    super::device_login::cancel_live(db, machine).await?;
    crate::carriers::kick_machine(db, org, id, None, None).await?;

    Ok(())
}

fn mask_foreign_scope(error: AuthorityError) -> AuthError {
    match error {
        AuthorityError::Denied => AuthError::NotFound,
        other => other.into(),
    }
}

async fn retire_attachment(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Uuid,
) -> Result<Option<i64>> {
    // Disabled Agents and Agents in deleted Workspaces were already removed from usage.
    let counted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM agents a JOIN workspaces w
          ON (w.organization_id, w.id) = (a.organization_id, a.workspace_id)
        WHERE (a.organization_id, a.workspace_id, a.machine_id) = ($1, $2, $3)
          AND a.removed_at IS NULL AND a.disabled_at IS NULL AND w.status <> 'deleted'",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(id)
    .fetch_one(&mut *db)
    .await?;
    Ok(crate::authority::detach_binding(db, scope, id)
        .await?
        .map(|_| counted))
}
