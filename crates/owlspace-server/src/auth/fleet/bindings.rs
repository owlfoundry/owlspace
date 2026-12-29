use owlspace_types::fleet::{
    AgentRegistration, AgentRuntimeConfig, DeliveryPurpose, Instructions, MachineBindingEntry,
    MachineBindingManifest, MachineBindingPage, MachineKind, ObservedAgentRuntimeState,
    WorkspaceMachine,
};
use sqlx::{AssertSqlSafe, PgConnection, Postgres, Transaction, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Machine, MachineKindExt, attached, bump_bindings, check_text, denied};
use crate::{
    auth::{AuthError, AuthService, BearerSurface, McpPrincipal, Result, VerifiedSession},
    authority::{
        AuthorityError, AuthorizedHuman, HumanCaller, InviteScope, OrgAction, OrgRole,
        WorkspaceAction, WorkspaceScope, attach_binding as attach, group_machine_grant,
        lock_accounts, lock_workspace,
        records::{AuditOutcome, audit},
    },
};

type BindingRow = (Uuid, i16, Uuid, Uuid, Json<MachineBindingEntry>);
type BindingCursor = (Option<Uuid>, i16, Uuid, Uuid);

fn parse_binding_cursor(cursor: Option<&str>) -> Result<BindingCursor> {
    let Some(cursor) = cursor else {
        return Ok((None, 0, Uuid::nil(), Uuid::nil()));
    };
    let mut fields = cursor.split(':');
    let mut part = || fields.next().ok_or(AuthError::Invalid);
    let workspace = part()?.parse().map_err(|_| AuthError::Invalid)?;
    let kind = part()?.parse().map_err(|_| AuthError::Invalid)?;
    let id = part()?.parse().map_err(|_| AuthError::Invalid)?;
    let root = part()?.parse().map_err(|_| AuthError::Invalid)?;
    if !matches!(kind, 0..=2) || fields.next().is_some() {
        return Err(AuthError::Invalid);
    }
    Ok((Some(workspace), kind, id, root))
}

type WorkspaceMachineRow = (
    String,
    String,
    Option<Uuid>,
    Option<Uuid>,
    Option<String>,
    Option<String>,
);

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
        lock_accounts(tx, &[caller.account_id]).await?;
        self.authority
            .lock_org_exclusive(tx, scope.organization_id)
            .await?;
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
        let (caller, role) = self.fleet_session(&mut tx, session, machine).await?;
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
            self.hint_dm_projection(scope).await;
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
        let (caller, role) = self.fleet_session(&mut tx, session, machine).await?;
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
            .fence_organization(&mut tx, session, scope.organization_id, OrgRole::Member)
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

    pub(super) async fn binding_manifest(&self, bearer: &str) -> Result<MachineBindingManifest> {
        let mut tx = self.begin_read().await?;
        let machine = self.read_machine_credential(&mut tx, bearer).await?;
        let (binding_version, workspace_count, credential_version) = sqlx::query_as(
            "SELECT m.binding_version, (SELECT count(*) FROM workspace_machines b
                JOIN workspaces w ON (w.organization_id,w.id)=(b.organization_id,b.workspace_id)
                WHERE (b.organization_id,b.machine_id)=(m.organization_id,m.id)
                    AND b.detached_at IS NULL AND w.status<>'deleted'), m.credential_version
             FROM machines m WHERE (m.organization_id,m.id)=($1,$2) AND m.retired_at IS NULL",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .fetch_one(&mut *tx)
        .await?;
        let runtime_option_catalog_request =
            super::runtime_catalog::pending_catalog(&mut tx, machine, credential_version).await?;
        tx.commit().await?;
        Ok(MachineBindingManifest {
            organization_id: machine.organization_id,
            machine_id: machine.id,
            binding_version,
            workspace_count,
            runtime_option_catalog_request,
        })
    }

    pub(super) async fn binding_page(
        &self,
        bearer: &str,
        version: i64,
        cursor: Option<&str>,
    ) -> Result<MachineBindingPage> {
        const LIMIT: usize = 128;
        let (workspace, kind, id, root) = parse_binding_cursor(cursor)?;
        let mut tx = self.begin_read().await?;
        let machine = self.read_machine_credential(&mut tx, bearer).await?;
        let (current, machine_kind): (i64, String) = sqlx::query_as(
            "SELECT binding_version, kind FROM machines WHERE (organization_id,id)=($1,$2) AND retired_at IS NULL",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .fetch_one(&mut *tx)
        .await?;
        if current != version {
            return Err(AuthError::Conflict);
        }
        let rows: Vec<BindingRow> = sqlx::query_as(
            "WITH bindings AS NOT MATERIALIZED (
                SELECT b.*, w.name, w.default_project_id FROM workspace_machines b
                JOIN workspaces w ON (w.organization_id,w.id)=(b.organization_id,b.workspace_id)
                WHERE (b.organization_id,b.machine_id)=($1,$2) AND b.detached_at IS NULL AND w.status<>'deleted'
            ), page AS (
                (SELECT b.workspace_id, 0::smallint AS kind, '00000000-0000-0000-0000-000000000000'::uuid AS id, '00000000-0000-0000-0000-000000000000'::uuid AS root,
                    jsonb_build_object('kind','workspace','workspace_id',b.workspace_id,
                      'name',b.name,'default_agent_id',b.default_agent_id,'default_project_id',b.default_project_id) AS entry
                 FROM bindings b
                 WHERE $3::uuid IS NULL OR (b.workspace_id,0) > ($3,$4::smallint)
                 ORDER BY b.workspace_id LIMIT $8)
                UNION ALL
                (SELECT a.workspace_id, 1::smallint, a.id, '00000000-0000-0000-0000-000000000000'::uuid,
                    jsonb_build_object('kind','agent','workspace_id',a.workspace_id,'agent',jsonb_build_object(
                        'agent_id',a.id,'name',a.name,
                        'desired_runtime_config',CASE WHEN jsonb_typeof(a.desired_runtime_config) = 'object' THEN jsonb_build_object(
                            'harness',a.desired_runtime_config->'harness','channel',a.desired_runtime_config->'channel',
                            'model',a.desired_runtime_config->'model','reasoning_effort',a.desired_runtime_config->'reasoning_effort',
                            'max_concurrent_turns',a.desired_runtime_config->'max_concurrent_turns') END,
                        'desired_workspace_directory_mode',a.desired_runtime_config->'workspace_directory_mode',
                        'desired_acp_config_options',a.desired_runtime_config->'acp_config_options',
                        'auto_connect_request_id',intent.auto_request_id,'auto_connect_expires_at',intent.expires_at,
                        'auto_connect_harness',intent.approved_harness,
                        'desired_runtime_account',a.desired_runtime_account,'runtime_account_generation',a.runtime_account_generation,
                        'runtime_account_policy_revision',CASE WHEN a.allowed_runtime_accounts IS NOT NULL THEN a.runtime_account_policy_revision END,
                        'runtime_account_eligible',EXISTS (SELECT 1 FROM agent_credentials c WHERE c.revoked_at IS NULL AND
                            (c.organization_id,c.workspace_id,c.agent_id,c.credential_version) =
                            (a.organization_id,a.workspace_id,a.id,a.credential_version))))
                 FROM bindings b JOIN agents a USING (organization_id,workspace_id,machine_id)
                 JOIN machines m ON (m.organization_id,m.id) = (b.organization_id,b.machine_id)
                 LEFT JOIN LATERAL (
                    SELECT c.auto_request_id, c.expires_at, c.approved_harness FROM agent_connect_codes c
                    WHERE (c.organization_id,c.workspace_id,c.machine_id,c.agent_id,c.issued_by_account_id) =
                          (a.organization_id,a.workspace_id,a.machine_id,a.id,m.owner_account_id)
                      AND c.expected_machine_credential_version = m.credential_version
                      AND c.approved_harness = a.desired_runtime_config->>'harness'
                      AND c.consumed_at IS NULL AND c.expires_at > statement_timestamp()
                    ORDER BY c.created_at DESC LIMIT 1
                 ) intent ON true
                 WHERE a.removed_at IS NULL AND ($3 IS NULL OR (a.workspace_id,1,a.id) > ($3,$4,$5::uuid))
                 ORDER BY a.workspace_id,a.id LIMIT $8)
                UNION ALL
                (SELECT r.workspace_id, 2::smallint, r.project_id, r.id,
                    jsonb_build_object('kind','project_root','workspace_id',r.workspace_id,'project_id',r.project_id,
                        'primary_root_id',p.primary_root_id,'position',r.position,'path',mm.path,
                        'root',jsonb_build_object('root_id',r.id,'logical_name',r.logical_name,'match_name',r.match_name))
                 FROM bindings b JOIN workspace_project_roots r USING (organization_id,workspace_id)
                 JOIN workspace_projects p ON (p.organization_id,p.workspace_id,p.id)=(r.organization_id,r.workspace_id,r.project_id)
                 LEFT JOIN workspace_project_machines mm
                    ON (mm.organization_id,mm.workspace_id,mm.project_id,mm.machine_id,mm.root_id)
                     = (r.organization_id,r.workspace_id,r.project_id,b.machine_id,r.id)
                 WHERE $7 AND ($3 IS NULL OR (r.workspace_id,2,r.project_id,r.id) > ($3,$4,$5,$6::uuid))
                 ORDER BY r.workspace_id,r.project_id,r.id LIMIT $8)
            ) SELECT * FROM page ORDER BY workspace_id,kind,id,root LIMIT $8",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .bind(workspace)
        .bind(kind)
        .bind(id)
        .bind(root)
        .bind(machine_kind == MachineKind::LocalDaemon.as_str())
        .bind(i64::try_from(LIMIT + 1).unwrap())
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        let next_cursor = (rows.len() > LIMIT).then(|| {
            let (workspace, kind, id, root, _) = &rows[LIMIT - 1];
            format!("{workspace}:{kind}:{id}:{root}")
        });
        Ok(MachineBindingPage {
            binding_version: version,
            entries: rows.into_iter().take(LIMIT).map(|row| row.4.0).collect(),
            next_cursor,
        })
    }

    pub(super) async fn fleet_read(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        id: Uuid,
    ) -> Result<AuthorizedHuman> {
        let caller = self.recheck_caller(tx, session).await?;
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
        let owner: Option<Uuid> = sqlx::query_scalar(
            "SELECT owner_account_id FROM machines WHERE (organization_id, id) = ($1, $2) AND retired_at IS NULL",
        )
        .bind(scope.organization_id)
        .bind(id)
        .fetch_one(&mut **tx)
        .await?;
        if owner == Some(actor.account_id) || actor.organization_role >= OrgRole::Admin {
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

    pub(super) async fn workspace_machine(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        id: Uuid,
        agent: Option<Uuid>,
    ) -> Result<WorkspaceMachine> {
        let mut tx = self.begin_read().await?;
        self.fleet_read(&mut tx, session, scope, id).await?;
        let (name, kind, default_agent_id, owner, provider_kind, workspace_scope): WorkspaceMachineRow = sqlx::query_as("SELECT m.name, m.kind, b.default_agent_id, m.owner_account_id, c.provider_kind, c.workspace_scope
            FROM workspace_machines b JOIN machines m ON (m.organization_id, m.id) = (b.organization_id, b.machine_id)
            LEFT JOIN cloud_service_connections c ON (c.organization_id, c.machine_id) = (m.organization_id, m.id)
            WHERE (b.organization_id, b.workspace_id, b.machine_id) = ($1, $2, $3) AND m.retired_at IS NULL")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_one(&mut *tx).await?;
        let byo = provider_kind.is_some();
        let organization_suspended = self
            .authority
            .organization_suspended(&mut tx, scope.organization_id)
            .await?;
        let owner_can_write = match self
            .authority
            .authorizer()
            .agent_ceiling(&mut tx, scope, owner, WorkspaceAction::Write)
            .await
        {
            Ok(()) if owner.is_none() => !organization_suspended,
            Ok(()) => true,
            Err(AuthorityError::Denied) => false,
            Err(error) => return Err(error.into()),
        };
        let rows = sqlx::query_as::<_, AgentRegistrationRow>(AssertSqlSafe(format!(
            "SELECT {AGENT_REGISTRATION_COLUMNS} FROM agents a
             WHERE (a.organization_id, a.workspace_id, a.machine_id) = ($1, $2, $3) AND a.removed_at IS NULL AND ($4::uuid IS NULL OR a.id = $4) ORDER BY a.id")))
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(agent).fetch_all(&mut *tx).await?;
        let kind = MachineKind::from_text(&kind)?;
        let caller = self.recheck_caller(&mut tx, session).await?;
        let admission = self
            .authority
            .authorizer()
            .workspace_admission(&mut tx, caller, scope)
            .await?;
        let can_dispatch = owner_can_write
            && admission
                .authorize(caller.account_id, WorkspaceAction::Write)
                .is_ok()
            && group_machine_grant(&mut tx, scope, admission.principal_id, id).await?;
        let reader = crate::channels::Reader::human(caller.account_id, admission);
        let agent_ids = rows
            .iter()
            .filter(|row| owner.is_some() || row.credential_active)
            .map(|row| row.id)
            .collect::<Vec<_>>();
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
            .map(|row| {
                let state = presence
                    .get(&row.id)
                    .copied()
                    .unwrap_or(owlspace_types::fleet::AgentPresence::Offline);
                let admits_write = owner_can_write
                    && (owner.is_some() || row.credential_active && row.can_respond);
                row.registration(can_dispatch, admits_write, organization_suspended, state)
            })
            .collect();
        Ok(WorkspaceMachine {
            provider_kind: provider_kind
                .as_deref()
                .map(super::cloud::provider_kind)
                .transpose()?,
            workspace_scope: workspace_scope
                .as_deref()
                .map(super::cloud::workspace_scope)
                .transpose()?,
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
        bearer: &str,
    ) -> Result<Instructions> {
        let mut tx = self.begin_read().await?;
        if bearer.starts_with(super::agents::AGENT_PREFIX) {
            self.authorize_agent(&mut tx, bearer, scope, WorkspaceAction::Read)
                .await?;
        } else {
            self.authorize_bearer(
                &mut tx,
                bearer,
                BearerSurface::Machine,
                scope,
                WorkspaceAction::Read,
            )
            .await?;
        }
        let instructions = crate::instructions::render_layer(
            &mut tx,
            scope.organization_id,
            crate::memory::Owner::Workspace(scope.workspace_id),
        )
        .await?;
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
        check_text(text, owlspace_types::fleet::MAX_INSTRUCTION_CHARS, true)?;
        let mut tx = self.begin().await?;
        let (caller, actor) = self
            .lock_settings_workspace(&mut tx, session, scope)
            .await?;
        let (query, target_id, operation) = match target {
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
        let machine = match target {
            InstructionTarget::Machine(machine) | InstructionTarget::Agent(machine, _) => machine,
        };
        self.lock_settings_machine(&mut tx, scope, machine, caller, actor.organization_role)
            .await?;
        let query = query.bind(machine);
        let query = match target {
            InstructionTarget::Machine(_) => query,
            InstructionTarget::Agent(_, agent) => query.bind(agent),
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
            .fence_organization(tx, session, scope.organization_id, OrgRole::Member)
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

pub(super) const AGENT_REGISTRATION_COLUMNS: &str = "a.id, a.name, to_jsonb(a.delivery_purposes) AS delivery_purposes,
    ((a.ownership_mode='workspace_shared' AND a.disabled_at IS NULL) OR EXISTS
        (SELECT 1 FROM agent_credentials credential
         WHERE (credential.organization_id, credential.workspace_id, credential.agent_id, credential.credential_version) =
              (a.organization_id, a.workspace_id, a.id, a.credential_version) AND credential.revoked_at IS NULL)) AS credential_active,
    a.permissions @> ARRAY['read'] AS can_read,
    a.permissions @> ARRAY['read','write'] AS can_respond,
    a.desired_runtime_config, a.observed_runtime_state, a.default_project_id";

#[derive(sqlx::FromRow)]
pub(super) struct AgentRegistrationRow {
    pub(super) id: Uuid,
    name: String,
    delivery_purposes: Json<Vec<DeliveryPurpose>>,
    pub(super) credential_active: bool,
    can_read: bool,
    pub(super) can_respond: bool,
    default_project_id: Option<Uuid>,
    desired_runtime_config: Option<Json<AgentRuntimeConfig>>,
    observed_runtime_state: Option<Json<ObservedAgentRuntimeState>>,
}

impl AgentRegistrationRow {
    pub(super) fn registration(
        self,
        can_dispatch: bool,
        owner_can_write: bool,
        organization_suspended: bool,
        presence: owlspace_types::fleet::AgentPresence,
    ) -> AgentRegistration {
        let eligible = can_dispatch && self.credential_active;
        let purposes = self.delivery_purposes.0;
        AgentRegistration {
            agent_id: self.id,
            default_project_id: self.default_project_id,
            name: self.name,
            dm_eligible: eligible && self.can_read && !organization_suspended,
            response_eligible: eligible
                && self.can_respond
                && purposes.contains(&DeliveryPurpose::Attention),
            dispatch_eligible: eligible && purposes.contains(&DeliveryPurpose::Automation),
            delivery_purposes: purposes,
            presence,
            credential_active: self.credential_active,
            owner_can_write,
            desired_runtime_config: self.desired_runtime_config.map(|value| value.0),
            observed_runtime_state: self.observed_runtime_state.map(|value| value.0),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum InstructionTarget {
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
