use std::collections::BTreeSet;

use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Result, WorkspaceScope};

pub(crate) async fn attach_binding(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Uuid,
) -> Result<bool> {
    Ok(
        !attach_bindings(db, scope.organization_id, &[scope.workspace_id], &[id])
            .await?
            .is_empty(),
    )
}

/// Call with the relevant Organization and sorted Workspace fences already held.
pub(crate) async fn attach_bindings(
    db: &mut PgConnection,
    org: Uuid,
    workspaces: &[Uuid],
    machines: &[Uuid],
) -> Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar("WITH attached AS MATERIALIZED (
            INSERT INTO workspace_machines (organization_id,workspace_id,machine_id)
            SELECT $1,b.workspace_id,b.machine_id FROM unnest($2::uuid[],$3::uuid[]) b(workspace_id,machine_id)
            ORDER BY b.workspace_id,b.machine_id
            ON CONFLICT (organization_id,workspace_id,machine_id) DO UPDATE SET detached_at=NULL,instructions=''
                WHERE workspace_machines.detached_at IS NOT NULL
            RETURNING organization_id,workspace_id,machine_id
         ), grants AS (
            INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id,automatic)
            SELECT b.organization_id,b.workspace_id,g.id,b.machine_id,true FROM attached b
            JOIN groups g ON (g.organization_id,g.workspace_id)=(b.organization_id,b.workspace_id) AND g.name='default'
            ORDER BY b.workspace_id,b.machine_id
         ) SELECT DISTINCT machine_id FROM attached ORDER BY machine_id")
        .bind(org).bind(workspaces).bind(machines).fetch_all(db).await?)
}

// Cloud Machines are carrierless. The connection’s disconnected_at is their retirement fence.
// Creation holds the Organization lock; disconnect and scope changes use the same fence.
pub(super) async fn inherit_cloud_machines(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<()> {
    let machines: Vec<Uuid> = sqlx::query_scalar(
        "SELECT m.id FROM machines m JOIN cloud_service_connections c
        ON (c.organization_id, c.machine_id) = (m.organization_id, m.id)
        WHERE m.organization_id = $1 AND c.disconnected_at IS NULL
          AND c.workspace_scope = 'all_workspaces' ORDER BY m.id FOR UPDATE OF m",
    )
    .bind(scope.organization_id)
    .fetch_all(&mut *db)
    .await?;
    if !machines.is_empty() {
        let workspaces = vec![scope.workspace_id; machines.len()];
        let changed = attach_bindings(db, scope.organization_id, &workspaces, &machines).await?;
        sqlx::query(
            "UPDATE machines SET binding_version=binding_version+1,
            binding_retry_at=statement_timestamp(), binding_retry_count=0, binding_lease_until=NULL
            WHERE organization_id=$1 AND id=ANY($2)",
        )
        .bind(scope.organization_id)
        .bind(changed)
        .execute(db)
        .await?;
    }
    Ok(())
}

// Lock Machine peers in UUID order. The caller already owns the Workspace lock.
pub(crate) async fn bump_workspace_bindings(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<Option<OffsetDateTime>> {
    Ok(sqlx::query_scalar("WITH affected AS MATERIALIZED (
        SELECT m.organization_id, m.id FROM machines m JOIN workspace_machines b
          ON (m.organization_id, m.id) = (b.organization_id, b.machine_id)
        WHERE (b.organization_id, b.workspace_id) = ($1, $2) AND b.detached_at IS NULL
          AND m.ownership_mode='owner_bound' ORDER BY m.id FOR UPDATE OF m
    ), deadlines AS (
        UPDATE machines m SET binding_version = m.binding_version + 1, binding_retry_at = clock_timestamp(),
            binding_retry_count=0, binding_lease_until=NULL
        FROM affected a WHERE (m.organization_id, m.id) = (a.organization_id, a.id) RETURNING m.binding_retry_at
    ) SELECT min(binding_retry_at) FROM deadlines")
        .bind(scope.organization_id).bind(scope.workspace_id).fetch_one(db).await?)
}

/// Return the number of removed Agents, or `None` if the binding was already detached.
pub(crate) async fn detach_binding(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Uuid,
) -> Result<Option<i64>> {
    let changed = sqlx::query(
        "UPDATE workspace_machines SET detached_at = clock_timestamp(), default_agent_id = NULL
        WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3) AND detached_at IS NULL",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(id)
    .execute(&mut *db)
    .await?
    .rows_affected()
        != 0;
    if changed {
        sqlx::query("UPDATE runtime_device_logins SET status = 'cancelled', user_code = NULL, verification_page = NULL
            WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3) AND status IN ('pending', 'running', 'publishing')")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).execute(&mut *db).await?;
        crate::carriers::kick_machine(
            db,
            scope.organization_id,
            id,
            Some(scope.workspace_id),
            None,
        )
        .await?;
        let agents: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM agents
            WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3) AND removed_at IS NULL ORDER BY id")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_all(&mut *db).await?;
        revoke_agents(db, scope, &agents).await?;
        let removed = mark_agents_removed(db, scope, &agents).await?;
        sqlx::query("DELETE FROM group_machines WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).execute(&mut *db).await?;
        sqlx::query("DELETE FROM workspace_project_machines WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).execute(db).await?;
        return Ok(Some(removed));
    }
    Ok(None)
}

pub(crate) async fn revoke_agents(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    ids: &[Uuid],
) -> Result<()> {
    sqlx::query("WITH revoked AS (UPDATE agent_credentials SET revoked_at = clock_timestamp()
        WHERE (organization_id, workspace_id) = ($1, $2) AND agent_id = ANY($3) AND revoked_at IS NULL RETURNING agent_id)
        UPDATE agents SET credential_version = credential_version + 1, observed_runtime_account = NULL
        WHERE (organization_id, workspace_id) = ($1, $2) AND id IN (SELECT agent_id FROM revoked)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(ids).execute(&mut *db).await?;
    crate::dispatch::supersede_revoked(db, scope, ids).await?;
    sqlx::query("WITH deactivated AS (UPDATE cloud_agent_bindings SET verified_at=NULL,updated_at=statement_timestamp()
        WHERE (organization_id,workspace_id)=($1,$2) AND agent_id=ANY($3) AND verified_at IS NOT NULL RETURNING agent_id)
        UPDATE agents SET delivery_purposes=ARRAY[]::text[] WHERE (organization_id,workspace_id)=($1,$2)
        AND id IN (SELECT agent_id FROM deactivated)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(ids).execute(&mut *db).await?;
    crate::cloud_agents::stop_agents(db, scope, ids).await?;
    Ok(())
}

pub(crate) async fn mark_agents_removed(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    ids: &[Uuid],
) -> Result<i64> {
    sqlx::query("DELETE FROM group_principals WHERE (organization_id, workspace_id) = ($1, $2) AND principal_id = ANY($3)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(ids).execute(&mut *db).await?;
    Ok(sqlx::query_scalar(
        "WITH removed AS (
            UPDATE agents SET removed_at = clock_timestamp()
            WHERE (organization_id, workspace_id) = ($1, $2) AND id = ANY($3) AND removed_at IS NULL
            RETURNING id
        ) SELECT count(*) FROM removed",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(ids)
    .fetch_one(db)
    .await?)
}

pub(crate) async fn bump_machine_bindings(
    db: &mut PgConnection,
    organization_id: Uuid,
    machine_id: Uuid,
) -> Result<OffsetDateTime> {
    Ok(sqlx::query_scalar(
        "UPDATE machines SET binding_version = binding_version + 1,
        binding_retry_at = clock_timestamp(), binding_retry_count=0, binding_lease_until=NULL
        WHERE (organization_id, id) = ($1, $2) RETURNING binding_retry_at",
    )
    .bind(organization_id)
    .bind(machine_id)
    .fetch_one(db)
    .await?)
}

// Account and Organization authority are already locked. Lock every affected Workspace
// in one ordered pass before fencing membership or touching fleet and credentials.
pub(super) async fn lock_member_workspaces(
    db: &mut PgConnection,
    org: Uuid,
    account: Uuid,
) -> Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar("SELECT w.id FROM workspaces w WHERE w.organization_id = $1 AND (
        EXISTS (SELECT 1 FROM members m WHERE (m.organization_id, m.workspace_id, m.account_id) = (w.organization_id, w.id, $2) AND m.active)
        OR EXISTS (SELECT 1 FROM workspace_machines b JOIN machines m ON (m.organization_id, m.id) = (b.organization_id, b.machine_id)
            WHERE (b.organization_id, b.workspace_id, m.owner_account_id) = (w.organization_id, w.id, $2) AND b.detached_at IS NULL)
        OR EXISTS (SELECT 1 FROM ws_connections c WHERE (c.organization_id, c.workspace_id, c.account_id) = (w.organization_id, w.id, $2)
            AND c.kind = 'browser' AND c.kick_requested_at IS NULL)
        OR EXISTS (SELECT 1 FROM deliveries d WHERE (d.organization_id,d.workspace_id,d.authorizer_account_id)=(w.organization_id,w.id,$2)
            AND d.state IN ('pending','offered','receipted','claimed','parked'))
        ) ORDER BY w.id FOR UPDATE")
        .bind(org).bind(account).fetch_all(db).await?)
}

// A Machine credential lives at Organization scope. When the owner loses Workspace
// visibility, retire only those attachments; other bindings keep working without rotation.
// The caller owns all affected Workspace locks. Use one new version per affected Machine.
pub(super) async fn detach_inaccessible(
    db: &mut PgConnection,
    org: Uuid,
    workspace: Option<Uuid>,
    owner: Option<Uuid>,
) -> Result<()> {
    let bindings: Vec<(Uuid, Uuid)> = sqlx::query_as("SELECT m.id, b.workspace_id FROM workspace_machines b
        JOIN machines m ON (m.organization_id, m.id) = (b.organization_id, b.machine_id)
        JOIN workspaces w ON (w.organization_id, w.id) = (b.organization_id, b.workspace_id)
        JOIN organization_members om ON (om.organization_id, om.account_id) = (m.organization_id, m.owner_account_id)
        WHERE b.organization_id = $1 AND ($2::uuid IS NULL OR b.workspace_id = $2)
          AND ($3::uuid IS NULL OR m.owner_account_id = $3) AND b.detached_at IS NULL AND (
            NOT om.active OR om.role = 'viewer' OR (
                w.default_access = 'none' AND om.role NOT IN ('owner', 'admin') AND NOT EXISTS (
                    SELECT 1 FROM members owner WHERE (owner.organization_id, owner.workspace_id, owner.account_id) =
                        (m.organization_id, b.workspace_id, m.owner_account_id) AND owner.active)))
        ORDER BY m.id, b.workspace_id FOR UPDATE OF m")
        .bind(org).bind(workspace).bind(owner).fetch_all(&mut *db).await?;
    let mut changed = BTreeSet::new();
    for (machine_id, workspace_id) in bindings {
        let scope = WorkspaceScope {
            organization_id: org,
            workspace_id,
        };
        if detach_binding(db, scope, machine_id).await?.is_some() {
            changed.insert(machine_id);
        }
    }
    for id in changed {
        bump_machine_bindings(db, org, id).await?;
    }
    Ok(())
}

pub(super) async fn revoke_member_agents(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    account: Uuid,
) -> Result<()> {
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM agents WHERE (organization_id, workspace_id, owner_account_id) = ($1, $2, $3) AND removed_at IS NULL ORDER BY id")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(account).fetch_all(&mut *db).await?;
    revoke_agents(db, scope, &ids).await
}
