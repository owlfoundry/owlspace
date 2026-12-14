use owlspace_types::fleet::{
    AgentRegistration, AgentRuntimeConfig, DeliveryPurpose, Instructions, MachineBinding,
    MachineBindingSnapshot, MachineKind, MachineRegistration, ObservedAgentRuntimeState,
    WorkspaceMachine,
};
use sqlx::{PgConnection, Postgres, Transaction, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    Machine, MachineKindExt, attached, bump_bindings, check_text, denied, machine_registrations,
};
use crate::{
    auth::{AuthError, AuthService, BearerSurface, McpPrincipal, Result, VerifiedSession},
    authority::{
        AuthorityError, AuthorizedHuman, HumanCaller, InviteScope, OrgAction, OrgRole, StepUp,
        WorkspaceAction, WorkspaceScope, group_machine_grant, lock_accounts, lock_workspace,
        records::{AuditOutcome, audit},
    },
};

pub(super) async fn attach(db: &mut PgConnection, scope: WorkspaceScope, id: Uuid) -> Result<bool> {
    let changed = sqlx::query("INSERT INTO workspace_machines (organization_id, workspace_id, machine_id) VALUES ($1, $2, $3)
        ON CONFLICT (organization_id, workspace_id, machine_id) DO UPDATE SET detached_at = NULL, instructions = ''
        WHERE workspace_machines.detached_at IS NOT NULL")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).execute(&mut *db).await?.rows_affected() != 0;
    if changed {
        // An automatic grant follows the live Workspace policy. Admins can remove it or replace it
        // with an explicit grant that survives a change to `read` or `none`.
        sqlx::query("INSERT INTO group_machines (organization_id, workspace_id, group_id, machine_id, automatic)
            SELECT organization_id, workspace_id, id, $3, true FROM groups
            WHERE (organization_id, workspace_id) = ($1, $2) AND name = 'default'")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).execute(db).await?;
    }
    Ok(changed)
}

impl AuthService {
    /// Attach an owned, active managed Machine under the wrapper's transaction.
    /// Publish the returned scheduler wake only after commit.
    ///
    /// # Errors
    /// Rejects stale authority, suspension, a missing binding scope, or an ineligible Machine.
    pub async fn attach_managed_machine(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        machine_id: Uuid,
    ) -> Result<Option<OffsetDateTime>> {
        super::agents::fresh(caller)?;
        lock_accounts(tx, &[caller.account_id]).await?;
        self.authority.lock_org(tx, scope.organization_id).await?;
        self.fleet_role(tx, caller, scope.organization_id, OrgAction::Discover)
            .await?;
        let actor = self
            .lock_write_workspace(tx, caller, scope, WorkspaceAction::Write)
            .await?;
        let machine = Machine {
            organization_id: scope.organization_id,
            id: machine_id,
        };
        let row = super::lock_machine(tx, machine).await?;
        if row.owner_account_id != caller.account_id
            || row.kind != MachineKind::ManagedService.as_str()
            || !row.credential_active
        {
            return Err(denied());
        }
        if !attach(tx, scope, machine_id).await? {
            return Ok(None);
        }
        audit(
            tx,
            InviteScope::Workspace(scope),
            actor,
            machine_id,
            AuditOutcome::Fleet("machine.attach"),
        )
        .await?;
        Ok(Some(bump_bindings(tx, machine).await?))
    }

    pub(super) async fn change_attachment(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        should_attach: bool,
    ) -> Result<Option<OffsetDateTime>> {
        let mut tx = self.begin().await?;
        let (caller, role) = self.fleet_session(&mut tx, session, None, machine).await?;
        let actor = if should_attach {
            self.lock_write_workspace(&mut tx, caller, scope, WorkspaceAction::Write)
                .await?
        } else {
            lock_workspace(&mut tx, scope).await?;
            self.authority
                .authorizer()
                .workspace(&mut tx, caller, scope, WorkspaceAction::FleetCleanup)
                .await?
        };
        let owner = self
            .lock_owned_machine(&mut tx, machine, caller, role)
            .await?
            .owner_account_id;
        let removed_agents = if should_attach {
            if owner != caller.account_id {
                return Err(denied());
            }
            super::cloud::require_connected(&mut tx, machine).await?;
            attach(&mut tx, scope, machine.id).await?.then_some(0)
        } else {
            crate::authority::detach_binding(&mut tx, scope, machine.id).await?
        };
        let wake = if removed_agents.is_some() {
            let operation = if should_attach {
                "machine.attach"
            } else {
                "machine.detach"
            };
            audit(
                &mut tx,
                InviteScope::Workspace(scope),
                actor,
                machine.id,
                AuditOutcome::Fleet(operation),
            )
            .await?;
            let binding_retry = bump_bindings(&mut tx, machine).await?;
            Some(if should_attach {
                binding_retry
            } else {
                // The inline carrier kick is due even if a binding retry was already backed off.
                binding_retry.min(OffsetDateTime::now_utc())
            })
        } else {
            None
        };
        tx.commit().await?;
        if let Some(removed) = removed_agents.filter(|&count| count > 0) {
            self.publish_usage(super::agents::agent_delta(scope, -removed))
                .await;
        }
        Ok(wake)
    }

    pub(super) async fn change_default_agent(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        agent: Option<Uuid>,
    ) -> Result<Option<OffsetDateTime>> {
        let mut tx = self.begin().await?;
        let (caller, role) = self.fleet_session(&mut tx, session, None, machine).await?;
        let actor = self
            .lock_write_workspace(&mut tx, caller, scope, WorkspaceAction::Write)
            .await?;
        self.lock_owned_machine(&mut tx, machine, caller, role)
            .await?;
        attached(&mut tx, scope, machine.id).await?;
        if let Some(agent) = agent {
            let live: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM agents
                WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $3, $4) AND removed_at IS NULL)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent).fetch_one(&mut *tx).await?;
            if !live {
                return Err(AuthError::NotFound);
            }
        }
        let changed = sqlx::query("UPDATE workspace_machines SET default_agent_id = $4
            WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3) AND default_agent_id IS DISTINCT FROM $4")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent).execute(&mut *tx).await?.rows_affected() != 0;
        let wake = if changed {
            audit(
                &mut tx,
                InviteScope::Workspace(scope),
                actor,
                machine.id,
                AuditOutcome::Fleet("machine.default_agent.set"),
            )
            .await?;
            Some(bump_bindings(&mut tx, machine).await?)
        } else {
            None
        };
        tx.commit().await?;
        Ok(wake)
    }

    pub(super) async fn change_group_machine(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Uuid,
        group: Uuid,
        grant: bool,
    ) -> Result<()> {
        let mut tx = self.begin().await?;
        let caller = self
            .fence_organization(
                &mut tx,
                session,
                None,
                scope.organization_id,
                OrgRole::Member,
            )
            .await?;
        let actor = if grant {
            self.lock_write_workspace(&mut tx, caller, scope, WorkspaceAction::ManagePolicy)
                .await?
        } else {
            lock_workspace(&mut tx, scope).await?;
            self.authority
                .authorizer()
                .workspace(&mut tx, caller, scope, WorkspaceAction::ManagePolicy)
                .await?
        };
        attached(&mut tx, scope, machine).await?;
        let changed = if grant {
            let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM groups WHERE (organization_id, workspace_id, id) = ($1, $2, $3))")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(group).fetch_one(&mut *tx).await?;
            if !exists { return Err(AuthError::NotFound); }
            sqlx::query("INSERT INTO group_machines (organization_id, workspace_id, group_id, machine_id) VALUES ($1, $2, $3, $4)
                ON CONFLICT (organization_id, workspace_id, group_id, machine_id) DO UPDATE SET automatic = false WHERE group_machines.automatic")
        } else {
            sqlx::query("DELETE FROM group_machines WHERE (organization_id, workspace_id, group_id, machine_id) = ($1, $2, $3, $4)")
        }.bind(scope.organization_id).bind(scope.workspace_id).bind(group).bind(machine).execute(&mut *tx).await?.rows_affected() != 0;
        let status_dirty = changed
            && !grant
            && crate::dispatch::supersede_unauthorized(
                &mut tx,
                self.authority.authorizer(),
                scope,
                None,
                Some(machine),
            )
            .await?;
        if changed {
            let operation = if grant {
                "group.machine.grant"
            } else {
                "group.machine.remove"
            };
            audit(
                &mut tx,
                InviteScope::Workspace(scope),
                actor,
                machine,
                AuditOutcome::Fleet(operation),
            )
            .await?;
        }
        tx.commit().await?;
        if status_dirty {
            crate::jobs::record_committed_wake(OffsetDateTime::now_utc());
        }
        Ok(())
    }

    pub(super) async fn binding_snapshot(&self, bearer: &str) -> Result<MachineBindingSnapshot> {
        let mut tx = self.begin_read().await?;
        let machine = self.read_machine_credential(&mut tx, bearer).await?;
        let (binding_version, Json(bindings)): (i64, Json<Vec<MachineBinding>>) = sqlx::query_as("SELECT m.binding_version,
            COALESCE((SELECT jsonb_agg(jsonb_build_object(
                'workspace_id', b.workspace_id, 'workspace_name', w.name, 'default_agent_id', b.default_agent_id,
                'default_project', CASE WHEN p.id IS NULL THEN NULL ELSE jsonb_build_object('project_id', p.id, 'name', p.name) END,
                'project_mappings', COALESCE((SELECT jsonb_agg(jsonb_build_object(
                    'project', jsonb_build_object('project_id', mp.id, 'name', mp.name), 'path', mm.path) ORDER BY mp.id)
                    FROM workspace_project_machines mm JOIN workspace_projects mp
                      ON (mp.organization_id, mp.workspace_id, mp.id) = (mm.organization_id, mm.workspace_id, mm.project_id)
                    WHERE (mm.organization_id, mm.workspace_id, mm.machine_id) = (b.organization_id, b.workspace_id, b.machine_id)), '[]'::jsonb),
                'agents', COALESCE((SELECT jsonb_agg(jsonb_build_object(
                    'agent_id', a.id, 'desired_runtime_config', a.desired_runtime_config) ORDER BY a.id)
                    FROM agents a WHERE (a.organization_id, a.workspace_id, a.machine_id) =
                        (b.organization_id, b.workspace_id, b.machine_id) AND a.removed_at IS NULL), '[]'::jsonb)
                ) ORDER BY b.workspace_id)
                FROM workspace_machines b
                JOIN workspaces w ON (w.organization_id, w.id) = (b.organization_id, b.workspace_id)
                LEFT JOIN workspace_projects p ON (p.organization_id, p.workspace_id, p.id) = (w.organization_id, w.id, w.default_project_id)
                WHERE (b.organization_id, b.machine_id) = (m.organization_id, m.id) AND b.detached_at IS NULL AND w.status <> 'deleted'), '[]'::jsonb)
            FROM machines m WHERE (m.organization_id, m.id) = ($1, $2)")
            .bind(machine.organization_id).bind(machine.id).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(MachineBindingSnapshot {
            organization_id: machine.organization_id,
            machine_id: machine.id,
            binding_version,
            bindings,
        })
    }

    pub(super) async fn fleet_read(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        id: Uuid,
    ) -> Result<AuthorizedHuman> {
        let caller = self.recheck_caller(tx, session, None).await?;
        let authorizer = self.authority.authorizer();
        let actor = authorizer
            .workspace(tx, caller, scope, WorkspaceAction::Read)
            .await?;
        self.fleet_read_actor(tx, scope, id, caller, actor).await?;
        Ok(actor)
    }

    pub(crate) async fn fleet_read_actor(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        id: Uuid,
        caller: crate::authority::HumanCaller,
        actor: AuthorizedHuman,
    ) -> Result<()> {
        let authorizer = self.authority.authorizer();
        attached(tx, scope, id).await?;
        let owner: Uuid = sqlx::query_scalar(
            "SELECT owner_account_id FROM machines WHERE (organization_id, id) = ($1, $2)",
        )
        .bind(scope.organization_id)
        .bind(id)
        .fetch_one(&mut **tx)
        .await?;
        if owner == actor.account_id || actor.organization_role >= OrgRole::Admin {
            return Ok(());
        }
        if group_machine_grant(tx, scope, actor.principal_id, id).await? {
            return Ok(());
        }
        authorizer
            .workspace(tx, caller, scope, WorkspaceAction::ManagePolicy)
            .await?;
        Ok(())
    }

    pub(super) async fn workspace_machines(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
    ) -> Result<Vec<MachineRegistration>> {
        let mut tx = self.begin_read().await?;
        let caller = self.recheck_caller(&mut tx, session, None).await?;
        let actor = self
            .authority
            .authorizer()
            .workspace(&mut tx, caller, scope, WorkspaceAction::Read)
            .await?;
        let machines = machine_registrations(
            &mut tx,
            scope.organization_id,
            None,
            Some(scope.workspace_id),
        )
        .await?;
        let mut visible = Vec::with_capacity(machines.len());
        for machine in machines {
            match self
                .fleet_read_actor(&mut tx, scope, machine.machine_id, caller, actor)
                .await
            {
                Ok(()) => visible.push(machine),
                Err(AuthError::Authority(AuthorityError::Denied)) => (),
                Err(error) => return Err(error),
            }
        }
        tx.commit().await?;
        Ok(visible)
    }

    pub(super) async fn workspace_machine(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        id: Uuid,
        agent: Option<Uuid>,
    ) -> Result<WorkspaceMachine> {
        let mut tx = self.begin_read().await?;
        self.fleet_read(&mut tx, session, scope, id).await?;
        let (name, kind, default_agent_id, owner, byo): (String, String, Option<Uuid>, Uuid, bool) = sqlx::query_as("SELECT m.name, m.kind, b.default_agent_id, m.owner_account_id,
            EXISTS (SELECT 1 FROM cloud_service_connections c WHERE (c.organization_id,c.machine_id)=(m.organization_id,m.id))
            FROM workspace_machines b JOIN machines m ON (m.organization_id, m.id) = (b.organization_id, b.machine_id)
            WHERE (b.organization_id, b.workspace_id, b.machine_id) = ($1, $2, $3)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_one(&mut *tx).await?;
        let owner_can_write = match self
            .authority
            .authorizer()
            .agent_owner(&mut tx, scope, owner, WorkspaceAction::Write)
            .await
        {
            Ok(_) => true,
            Err(AuthorityError::Denied) => false,
            Err(error) => return Err(error.into()),
        };
        let rows = sqlx::query_as::<_, AgentRegistrationRow>(
            "SELECT a.id, a.name, to_jsonb(a.delivery_purposes) AS delivery_purposes, EXISTS
                    (SELECT 1 FROM agent_credentials c WHERE (c.organization_id, c.workspace_id, c.agent_id, c.credential_version) =
                     (a.organization_id, a.workspace_id, a.id, a.credential_version) AND c.revoked_at IS NULL) AS credential_active,
                    a.desired_runtime_config, a.observed_runtime_state
             FROM agents a
             WHERE (a.organization_id, a.workspace_id, a.machine_id) = ($1, $2, $3) AND a.removed_at IS NULL AND ($4::uuid IS NULL OR a.id = $4) ORDER BY a.id")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(agent).fetch_all(&mut *tx).await?;
        let kind = MachineKind::from_text(&kind)?;
        let caller = self.recheck_caller(&mut tx, session, None).await?;
        let admission = self
            .authority
            .authorizer()
            .workspace_admission(&mut tx, caller, scope)
            .await?;
        let reader = crate::channels::Reader::human(caller.account_id, admission);
        let agent_ids = rows.iter().map(|row| row.id).collect::<Vec<_>>();
        let presence = crate::dispatch::binding_presence(
            &mut tx,
            scope,
            reader,
            id,
            kind == MachineKind::ManagedService,
            &agent_ids,
        )
        .await
        .map_err(|error| match error {
            crate::dispatch::DeliveryError::Database(error) => AuthError::from(error),
            _ => AuthError::Internal,
        })?;
        tx.commit().await?;
        let presence = presence
            .resolve(
                self.executor_for(scope, id, kind == MachineKind::ManagedService, byo),
                scope,
                id,
                kind == MachineKind::ManagedService,
                &agent_ids,
            )
            .await;
        let agents = rows
            .into_iter()
            .map(|row| AgentRegistration {
                agent_id: row.id,
                name: row.name,
                delivery_purposes: row.delivery_purposes.0,
                presence: presence[&row.id],
                credential_active: row.credential_active,
                owner_can_write,
                desired_runtime_config: row.desired_runtime_config.map(|value| value.0),
                observed_runtime_state: row.observed_runtime_state.map(|value| value.0),
            })
            .collect();
        Ok(WorkspaceMachine {
            machine_id: id,
            name,
            kind,
            default_agent_id,
            agents,
        })
    }

    pub(super) async fn workspace_instructions(
        &self,
        scope: WorkspaceScope,
        session: Option<&VerifiedSession>,
        bearer: Option<&str>,
    ) -> Result<Instructions> {
        let mut tx = self.begin_read().await?;
        if let Some(session) = session {
            let caller = self.recheck_caller(&mut tx, session, None).await?;
            self.authority
                .authorizer()
                .workspace(&mut tx, caller, scope, WorkspaceAction::Read)
                .await?;
        } else {
            let bearer = bearer.ok_or(AuthError::Unauthorized)?;
            if bearer.starts_with(super::agents::AGENT_PREFIX) {
                self.authorize_agent(&mut tx, bearer, scope, WorkspaceAction::Read)
                    .await?;
            } else {
                self.authorize_bearer(
                    &mut tx,
                    bearer,
                    crate::auth::BearerSurface::Machine,
                    scope,
                    WorkspaceAction::Read,
                )
                .await?;
            }
        }
        let instructions = sqlx::query_scalar(
            "SELECT instructions FROM workspaces WHERE (organization_id, id) = ($1, $2)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Instructions { instructions })
    }

    pub(super) async fn personal_instructions(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
    ) -> Result<Instructions> {
        let mut tx = self.begin_read().await?;
        let caller = self.recheck_caller(&mut tx, session, None).await?;
        self.authority
            .authorizer()
            .workspace(&mut tx, caller, scope, WorkspaceAction::Read)
            .await?;
        let instructions =
            crate::memory::personal_instructions(&mut tx, scope, caller.account_id).await?;
        tx.commit().await?;
        Ok(Instructions { instructions })
    }

    pub(super) async fn fleet_instructions(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Uuid,
        agent: Option<Uuid>,
    ) -> Result<Instructions> {
        let mut tx = self.begin_read().await?;
        self.fleet_read(&mut tx, session, scope, machine).await?;
        let instructions = read_fleet_instructions(&mut tx, scope, machine, agent).await?;
        tx.commit().await?;
        Ok(Instructions { instructions })
    }

    pub(super) async fn bearer_fleet_instructions(
        &self,
        bearer: &str,
        scope: WorkspaceScope,
        machine: Uuid,
        agent: Option<Uuid>,
    ) -> Result<Instructions> {
        let mut tx = self.begin_read().await?;
        let principal = if bearer.starts_with(super::agents::AGENT_PREFIX) {
            McpPrincipal::Agent(
                self.authorize_agent(&mut tx, bearer, scope, WorkspaceAction::Read)
                    .await?,
            )
        } else {
            McpPrincipal::Human(
                self.authorize_bearer(
                    &mut tx,
                    bearer,
                    BearerSurface::Machine,
                    scope,
                    WorkspaceAction::Read,
                )
                .await?,
            )
        };
        let instructions = self
            .fleet_instructions_for(&mut tx, scope, principal, machine, agent)
            .await?;
        tx.commit().await?;
        Ok(Instructions { instructions })
    }

    pub(crate) async fn fleet_instructions_for(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        principal: McpPrincipal,
        machine: Uuid,
        agent: Option<Uuid>,
    ) -> Result<String> {
        match principal {
            McpPrincipal::Human(actor) => {
                self.fleet_read_actor(
                    tx,
                    scope,
                    machine,
                    HumanCaller {
                        account_id: actor.account_id,
                        step_up: StepUp::Absent,
                    },
                    actor,
                )
                .await?;
            }
            McpPrincipal::Agent(actor)
                if actor.machine_id == machine && agent.is_none_or(|id| actor.agent_id == id) => {}
            McpPrincipal::Agent(_) => return Err(AuthError::NotFound),
        }
        read_fleet_instructions(tx, scope, machine, agent).await
    }

    pub(super) async fn set_instructions(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        target: InstructionTarget,
        text: &str,
    ) -> Result<()> {
        check_text(text, 16000, true)?;
        let mut tx = self.begin().await?;
        let (caller, actor) = self
            .lock_settings_workspace(&mut tx, session, scope)
            .await?;
        let (query, target_id, operation) = match target {
            InstructionTarget::Workspace => (
                "UPDATE workspaces SET instructions = $3 WHERE (organization_id, id) = ($1, $2)",
                scope.workspace_id,
                "workspace.instructions.set",
            ),
            InstructionTarget::Personal => (
                "INSERT INTO workspace_personal_instructions (organization_id, workspace_id, instructions, account_id)
                 VALUES ($1, $2, $3, $4) ON CONFLICT (organization_id, workspace_id, account_id)
                 DO UPDATE SET instructions = EXCLUDED.instructions, updated_at = clock_timestamp()",
                caller.account_id,
                "workspace.personal_instructions.set",
            ),
            InstructionTarget::Machine(id) => (
                "UPDATE workspace_machines SET instructions = $3 WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $4) AND detached_at IS NULL",
                id,
                "machine.instructions.set",
            ),
            InstructionTarget::Agent(_, id) => (
                "UPDATE agents SET instructions = $3 WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $4, $5) AND removed_at IS NULL",
                id,
                "agent.instructions.set",
            ),
        };
        let query = sqlx::query(query)
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(text);
        let query = match target {
            InstructionTarget::Workspace => query,
            InstructionTarget::Personal => query.bind(caller.account_id),
            InstructionTarget::Machine(id) | InstructionTarget::Agent(id, _) => {
                self.lock_settings_machine(&mut tx, scope, id, caller, actor.organization_role)
                    .await?;
                if let InstructionTarget::Agent(_, agent) = target {
                    query.bind(id).bind(agent)
                } else {
                    query.bind(id)
                }
            }
        };
        if query.execute(&mut *tx).await?.rows_affected() == 0 {
            return Err(AuthError::NotFound);
        }
        audit(
            &mut tx,
            InviteScope::Workspace(scope),
            actor,
            target_id,
            AuditOutcome::Fleet(operation),
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
    pub(super) async fn lock_settings_workspace(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        scope: WorkspaceScope,
    ) -> Result<(HumanCaller, AuthorizedHuman)> {
        let caller = self
            .fence_organization(tx, session, None, scope.organization_id, OrgRole::Member)
            .await?;
        let actor = self
            .lock_write_workspace(tx, caller, scope, WorkspaceAction::Write)
            .await?;
        Ok((caller, actor))
    }

    pub(super) async fn lock_settings_machine(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        id: Uuid,
        caller: HumanCaller,
        role: OrgRole,
    ) -> Result<Machine> {
        let machine = Machine {
            organization_id: scope.organization_id,
            id,
        };
        self.lock_owned_machine(tx, machine, caller, role).await?;
        attached(tx, scope, id).await?;
        Ok(machine)
    }
}

#[derive(sqlx::FromRow)]
struct AgentRegistrationRow {
    id: Uuid,
    name: String,
    delivery_purposes: Json<Vec<DeliveryPurpose>>,
    credential_active: bool,
    desired_runtime_config: Option<Json<AgentRuntimeConfig>>,
    observed_runtime_state: Option<Json<ObservedAgentRuntimeState>>,
}

#[derive(Clone, Copy)]
pub(super) enum InstructionTarget {
    Workspace,
    Personal,
    Machine(Uuid),
    Agent(Uuid, Uuid),
}

async fn read_fleet_instructions(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    machine: Uuid,
    agent: Option<Uuid>,
) -> Result<String> {
    let (query, agent) = match agent {
        Some(agent) => (
            "SELECT instructions FROM agents WHERE (organization_id, workspace_id, machine_id, id) = ($1, $2, $3, $4) AND removed_at IS NULL",
            Some(agent),
        ),
        None => (
            "SELECT instructions FROM workspace_machines WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3)",
            None,
        ),
    };
    let query = sqlx::query_scalar(query)
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(machine);
    let query = if let Some(agent) = agent {
        query.bind(agent)
    } else {
        query
    };
    let instructions = query.fetch_optional(db).await?.ok_or(AuthError::NotFound)?;
    Ok(instructions)
}
