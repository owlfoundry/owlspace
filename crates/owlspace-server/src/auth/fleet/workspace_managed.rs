//! Lifecycle for fleet principals owned by a single Workspace.

use owlspace_types::fleet::{DeliveryPurpose, MachineKind, OwnershipMode};
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use super::{FleetEffects, ManagedAgentRegistration, agents, check_text, denied, enrollment};
use crate::{
    auth::{AuthError, AuthService, Result},
    authority::{
        AuthorizedHuman, FleetAddition, HumanCaller, InviteScope, WorkspaceAction, WorkspaceScope,
        lock_accounts,
        records::{AuditOutcome, audit},
    },
};

const SHARED: OwnershipMode = OwnershipMode::WorkspaceShared;

impl AuthService {
    async fn lock_managed_workspace(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
    ) -> Result<AuthorizedHuman> {
        lock_accounts(tx, &[caller.account_id]).await?;
        self.authority
            .lock_org_exclusive(tx, scope.organization_id)
            .await?;
        self.lock_write_workspace(tx, caller, scope, WorkspaceAction::ManagePolicy)
            .await
    }

    /// Register and attach a managed Machine in the same transaction. A retry with
    /// the original Machine and installation IDs preserves the binding and its state.
    /// The caller must first fence a verified human session. Publish effects after commit.
    ///
    /// # Errors
    /// Rejects denied authority, quota exhaustion, or a conflicting Machine identity.
    pub async fn register_workspace_machine(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        machine_id: Uuid,
        installation_id: Uuid,
        name: &str,
    ) -> Result<FleetEffects> {
        let name = name.trim();
        check_text(name, 128, false)?;
        if machine_id.is_nil() || installation_id.is_nil() {
            return Err(AuthError::Invalid);
        }
        let actor = self.lock_managed_workspace(tx, caller, scope).await?;
        let existing: Option<(String, Option<Uuid>, Uuid)> = sqlx::query_as(
            "SELECT ownership_mode, shared_workspace_id, installation_id FROM machines
             WHERE (organization_id, id) = ($1, $2)",
        )
        .bind(scope.organization_id)
        .bind(machine_id)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some((mode, workspace, installation)) = existing {
            if mode != SHARED.as_str()
                || workspace != Some(scope.workspace_id)
                || installation != installation_id
            {
                return Err(AuthError::Conflict);
            }
            return Ok(FleetEffects::new(None, None));
        }
        self.authority
            .check_fleet_addition(tx, scope.organization_id, machine_addition(machine_id))
            .await?;
        let installed = sqlx::query(
            "INSERT INTO machines (organization_id, id, installation_id, kind, name, ownership_mode, shared_workspace_id)
             VALUES ($1, $2, $3, 'managed_service', $4, 'workspace_shared', $5) ON CONFLICT DO NOTHING",
        )
        .bind(scope.organization_id).bind(machine_id).bind(installation_id).bind(name)
        .bind(scope.workspace_id).execute(&mut **tx).await?.rows_affected();
        if installed == 0 {
            return Err(AuthError::Conflict);
        }
        sqlx::query("INSERT INTO workspace_machines (organization_id, workspace_id, machine_id, ownership_mode)
            VALUES ($1, $2, $3, 'workspace_shared')")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(machine_id).execute(&mut **tx).await?;
        sqlx::query("INSERT INTO group_machines (organization_id, workspace_id, group_id, machine_id, automatic)
            SELECT organization_id, workspace_id, id, $3, true FROM groups
            WHERE (organization_id, workspace_id, name) = ($1, $2, 'default')")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(machine_id).execute(&mut **tx).await?;
        audit(
            tx,
            InviteScope::Workspace(scope),
            actor,
            machine_id,
            AuditOutcome::Fleet("machine.register"),
        )
        .await?;
        managed_effects(
            tx,
            Some(enrollment::machine_delta(scope.organization_id, 1)),
        )
        .await
    }

    /// Attach a managed Machine to its original Workspace, enabling an existing binding.
    ///
    /// # Errors
    /// Rejects denied authority, an out-of-scope Machine, or quota exhaustion.
    pub async fn attach_workspace_machine(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        machine_id: Uuid,
    ) -> Result<FleetEffects> {
        self.set_workspace_machine_enabled(tx, caller, scope, machine_id, true)
            .await
    }

    /// Enable or disable the managed Machine's binding without revoking grants or
    /// recreating its Agents. Only the original Workspace may make the change.
    ///
    /// # Errors
    /// Rejects denied authority, an out-of-scope Machine, or quota exhaustion.
    pub async fn set_workspace_machine_enabled(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        machine_id: Uuid,
        enabled: bool,
    ) -> Result<FleetEffects> {
        let actor = self.lock_managed_workspace(tx, caller, scope).await?;
        if managed_machine_enabled(tx, scope, machine_id).await? == enabled {
            return Ok(FleetEffects::new(None, None));
        }
        if enabled {
            self.authority
                .check_fleet_addition(tx, scope.organization_id, machine_addition(machine_id))
                .await?;
        }
        sqlx::query("UPDATE workspace_machines SET detached_at = CASE WHEN $4 THEN NULL ELSE statement_timestamp() END,
                default_agent_id = CASE WHEN $4 THEN default_agent_id ELSE NULL END
            WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3) AND ownership_mode = 'workspace_shared'")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(machine_id).bind(enabled)
            .execute(&mut **tx).await?;
        if !enabled {
            let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM agents
                WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3) AND removed_at IS NULL")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(machine_id).fetch_all(&mut **tx).await?;
            crate::dispatch::supersede_revoked(tx, scope, &ids).await?;
        }
        audit(
            tx,
            InviteScope::Workspace(scope),
            actor,
            machine_id,
            AuditOutcome::Fleet(if enabled {
                "machine.enable"
            } else {
                "machine.disable"
            }),
        )
        .await?;
        managed_effects(
            tx,
            Some(enrollment::machine_delta(
                scope.organization_id,
                if enabled { 1 } else { -1 },
            )),
        )
        .await
    }

    /// Register a Workspace-owned Agent with no personal owner or bearer credential.
    ///
    /// # Errors
    /// Rejects denied authority, conflicting identity or name, and unsupported purposes.
    pub async fn register_workspace_agent(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        input: &ManagedAgentRegistration,
    ) -> Result<FleetEffects> {
        let ManagedAgentRegistration {
            scope,
            machine_id,
            agent,
            delivery_purposes,
        } = input;
        let (scope, machine_id, id) = (*scope, *machine_id, agent.agent_id);
        let name = agent.name.trim();
        check_text(name, 128, false)?;
        if id.is_nil()
            || delivery_purposes.is_empty()
            || delivery_purposes.contains(&DeliveryPurpose::Work)
        {
            return Err(AuthError::Invalid);
        }
        let actor = self.lock_managed_workspace(tx, caller, scope).await?;
        if !managed_machine_enabled(tx, scope, machine_id).await? {
            return Err(denied());
        }
        self.authority
            .check_fleet_addition(tx, scope.organization_id, agent_addition(scope, id))
            .await?;
        self.authority
            .check_agent_name(tx, scope, id, SHARED, name)
            .await?;
        agents::insert_agent(tx, input, None, SHARED).await?;
        audit(
            tx,
            InviteScope::Workspace(scope),
            actor,
            id,
            AuditOutcome::Fleet("agent.register"),
        )
        .await?;
        managed_effects(tx, Some(agents::agent_delta(scope, 1))).await
    }

    /// Change only the display name of a Workspace-owned Agent.
    ///
    /// # Errors
    /// Rejects denied authority, missing Agents or invalid or reserved names.
    pub async fn rename_managed_agent(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        machine_id: Uuid,
        agent_id: Uuid,
        name: &str,
    ) -> Result<FleetEffects> {
        let name = name.trim();
        check_text(name, 128, false)?;
        let actor = self.lock_managed_workspace(tx, caller, scope).await?;
        managed_agent_state(tx, scope, machine_id, agent_id).await?;
        self.authority
            .check_agent_name(tx, scope, agent_id, SHARED, name)
            .await?;
        sqlx::query("UPDATE agents SET name = $5 WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $3, $4)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(machine_id).bind(agent_id)
            .bind(name).execute(&mut **tx).await?;
        audit(
            tx,
            InviteScope::Workspace(scope),
            actor,
            agent_id,
            AuditOutcome::Fleet("agent.rename"),
        )
        .await?;
        Ok(FleetEffects::new(None, None))
    }

    /// Disable or reenable a Workspace-owned Agent without replacing its identity,
    /// changing its grants, or removing its conversation history.
    ///
    /// # Errors
    /// Rejects denied authority, missing Agents, and failed name or quota admission.
    pub async fn set_workspace_agent_enabled(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        machine_id: Uuid,
        agent_id: Uuid,
        enabled: bool,
    ) -> Result<FleetEffects> {
        let actor = self.lock_managed_workspace(tx, caller, scope).await?;
        let (name, was_enabled) = managed_agent_state(tx, scope, machine_id, agent_id).await?;
        if enabled == was_enabled {
            return Ok(FleetEffects::new(None, None));
        }
        if enabled {
            if !managed_machine_enabled(tx, scope, machine_id).await? {
                return Err(denied());
            }
            self.authority
                .check_fleet_addition(tx, scope.organization_id, agent_addition(scope, agent_id))
                .await?;
            self.authority
                .check_agent_name(tx, scope, agent_id, SHARED, &name)
                .await?;
        }
        sqlx::query(
            "UPDATE agents SET disabled_at = CASE WHEN $5 THEN NULL ELSE statement_timestamp() END
            WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $3, $4)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(machine_id)
        .bind(agent_id)
        .bind(enabled)
        .execute(&mut **tx)
        .await?;
        if !enabled {
            crate::dispatch::supersede_revoked(tx, scope, &[agent_id]).await?;
        }
        audit(
            tx,
            InviteScope::Workspace(scope),
            actor,
            agent_id,
            AuditOutcome::Fleet(if enabled {
                "agent.enable"
            } else {
                "agent.disable"
            }),
        )
        .await?;
        managed_effects(
            tx,
            Some(agents::agent_delta(scope, if enabled { 1 } else { -1 })),
        )
        .await
    }
}

async fn managed_machine_enabled(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    machine: Uuid,
) -> Result<bool> {
    sqlx::query_scalar("SELECT detached_at IS NULL FROM workspace_machines
        WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3) AND ownership_mode = 'workspace_shared'")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(machine).fetch_optional(db).await?
        .ok_or(AuthError::NotFound)
}

async fn managed_agent_state(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    machine: Uuid,
    agent: Uuid,
) -> Result<(String, bool)> {
    sqlx::query_as(
        "SELECT name, disabled_at IS NULL FROM agents
        WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $3, $4)
          AND ownership_mode = 'workspace_shared' AND removed_at IS NULL",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(machine)
    .bind(agent)
    .fetch_optional(db)
    .await?
    .ok_or(AuthError::NotFound)
}

const fn machine_addition(machine_id: Uuid) -> FleetAddition {
    FleetAddition::Machine {
        machine_id,
        kind: MachineKind::ManagedService,
        ownership_mode: SHARED,
    }
}

const fn agent_addition(scope: WorkspaceScope, agent_id: Uuid) -> FleetAddition {
    FleetAddition::Agent {
        workspace_id: scope.workspace_id,
        agent_id,
        kind: MachineKind::ManagedService,
        ownership_mode: SHARED,
    }
}

async fn managed_effects(
    db: &mut PgConnection,
    usage: Option<crate::UsageEvent>,
) -> Result<FleetEffects> {
    let wake = sqlx::query_scalar("SELECT statement_timestamp()")
        .fetch_one(db)
        .await?;
    Ok(FleetEffects::new(Some(wake), usage))
}
