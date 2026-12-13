use owlspace_types::fleet::{
    AgentCredentialIssued, AgentPermission, AgentRegistrationRequest, DeliveryPurpose, MachineKind,
};
use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    FleetEffects, Machine, MachineKindExt, attached, bump_bindings, check_text, denied,
    load_machine, lock_machine,
};
use crate::{
    auth::{AuthError, AuthService, Result, Secret, StepUpProof, VerifiedSession, matches_digest},
    authority::{
        AuthorityError, DispatchAction, FleetAddition, HumanCaller, InviteScope, OrgRole, StepUp,
        WorkspaceAction, WorkspaceScope, lock_accounts, lock_workspace,
        records::{AuditOutcome, audit},
    },
};

pub(in crate::auth) const AGENT_PREFIX: &str = "owls_agent_";
pub(super) const LOCAL_PURPOSES: &[DeliveryPurpose] = &[
    DeliveryPurpose::Work,
    DeliveryPurpose::Attention,
    DeliveryPurpose::Automation,
];

/// A managed Agent uses the same owner, attached Machine, permissions, and credential fences.
/// A wrapper establishes the trusted human caller before invoking the registration seam.
pub struct ManagedAgentRegistration {
    pub scope: WorkspaceScope,
    pub machine_id: Uuid,
    pub agent: AgentRegistrationRequest,
    pub delivery_purposes: Vec<DeliveryPurpose>,
}

/// Authentication result for a Workspace Agent; its owner is not the acting principal.
#[derive(Clone, Copy, Debug)]
pub struct AgentAuthority {
    pub agent_id: Uuid,
    pub principal_id: Uuid,
    pub machine_id: Uuid,
    pub owner_account_id: Uuid,
}

fn permission(permission: AgentPermission) -> &'static str {
    match permission {
        AgentPermission::Read => "read",
        AgentPermission::Write => "write",
        AgentPermission::AutomationWrite => "automation_write",
        AgentPermission::Dispatch => "dispatch",
    }
}

pub(super) fn purpose(purpose: DeliveryPurpose) -> &'static str {
    match purpose {
        DeliveryPurpose::Work => "work",
        DeliveryPurpose::Attention => "attention",
        DeliveryPurpose::Automation => "automation",
    }
}

pub(super) fn fresh(caller: HumanCaller) -> Result<()> {
    if caller.step_up != StepUp::Fresh {
        return Err(AuthorityError::StepUpRequired.into());
    }
    Ok(())
}

impl AuthService {
    /// Register a managed Agent under a Machine owned by an already-authorized, freshly
    /// verified human. The wrapper owns the transaction. Return the secret and arm
    /// `FleetEffects::next_wake_at` only after commit.
    /// # Errors
    /// Rejects stale authority, invalid bindings or purposes, and database failures.
    pub async fn register_managed_agent(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        input: &ManagedAgentRegistration,
    ) -> Result<(AgentCredentialIssued, FleetEffects)> {
        fresh(caller)?;
        lock_accounts(tx, &[caller.account_id]).await?;
        self.authority
            .lock_org(tx, input.scope.organization_id)
            .await?;
        let (credential, wake) = self
            .register_agent(tx, caller, input, MachineKind::ManagedService, false)
            .await?;
        Ok((
            credential,
            FleetEffects::new(Some(wake), Some(agent_delta(input.scope, 1))),
        ))
    }

    pub(super) async fn issue_agent(
        &self,
        session: &VerifiedSession,
        proof: &StepUpProof,
        scope: WorkspaceScope,
        machine_id: Uuid,
        agent: AgentRegistrationRequest,
    ) -> Result<(AgentCredentialIssued, OffsetDateTime)> {
        let mut tx = self.begin().await?;
        let caller = self
            .fence_organization(
                &mut tx,
                session,
                Some(proof),
                scope.organization_id,
                OrgRole::Member,
            )
            .await?;
        let input = ManagedAgentRegistration {
            scope,
            machine_id,
            agent,
            delivery_purposes: LOCAL_PURPOSES.to_vec(),
        };
        let registered = match self
            .register_agent(&mut tx, caller, &input, MachineKind::LocalDaemon, false)
            .await
        {
            Ok(credential) => credential,
            Err(error) => {
                return Err(self
                    .rollback_authority_error(tx, Some(scope.workspace_id), error)
                    .await);
            }
        };
        self.recheck_caller(&mut tx, session, Some(proof)).await?;
        tx.commit().await?;
        self.publish_usage(agent_delta(scope, 1)).await;
        Ok(registered)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Keep Agent admission, credential issuance, and audit together"
    )]
    pub(super) async fn register_agent(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        input: &ManagedAgentRegistration,
        kind: MachineKind,
        unbound_cloud_agent: bool,
    ) -> Result<(AgentCredentialIssued, OffsetDateTime)> {
        let scope = input.scope;
        let name = input.agent.name.trim();
        check_text(name, 128, false)?;
        let mut purposes: Vec<_> = input
            .delivery_purposes
            .iter()
            .copied()
            .map(purpose)
            .collect();
        purposes.sort_unstable();
        purposes.dedup();
        if purposes.is_empty() != unbound_cloud_agent {
            return Err(AuthError::Invalid);
        }
        let mut permissions: Vec<_> = input
            .agent
            .permissions
            .iter()
            .copied()
            .map(permission)
            .collect();
        permissions.sort_unstable();
        permissions.dedup();
        let id = input.agent.agent_id;
        if id.is_nil() {
            return Err(AuthError::Invalid);
        }
        let authorizer = self.authority.authorizer();
        if authorizer
            .workspace(tx, caller, scope, WorkspaceAction::Write)
            .await?
            .organization_role
            < OrgRole::Member
        {
            return Err(denied());
        }
        let key = Machine {
            organization_id: scope.organization_id,
            id: input.machine_id,
        };
        let machine = load_machine(tx, key, false).await?;
        if machine.owner_account_id != caller.account_id || machine.kind != kind.as_str() {
            return Err(denied());
        }
        attached(tx, scope, input.machine_id).await?;
        let existing: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM agents WHERE (organization_id, workspace_id, id) = ($1, $2, $3))")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_one(&mut **tx).await?;
        if existing {
            return Err(AuthError::Conflict);
        }
        self.authority
            .check_fleet_addition(
                tx,
                scope.organization_id,
                FleetAddition::Agent {
                    workspace_id: scope.workspace_id,
                    agent_id: id,
                    kind,
                },
            )
            .await?;
        lock_workspace(tx, scope).await?;
        let actor = authorizer
            .workspace(tx, caller, scope, WorkspaceAction::Write)
            .await?;
        lock_machine(tx, key).await?;
        attached(tx, scope, input.machine_id).await?;
        let cloud = super::cloud::connection_state(tx, key).await?;
        if if unbound_cloud_agent {
            cloud != Some(true)
        } else {
            cloud.is_some()
        } {
            return Err(denied());
        }
        let secret = Secret::mint()?;
        let inserted = sqlx::query("INSERT INTO agents (organization_id, workspace_id, machine_id, id, owner_account_id, name, delivery_purposes, permissions)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (organization_id, workspace_id, id) DO NOTHING")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(input.machine_id).bind(id)
            .bind(caller.account_id).bind(name).bind(&purposes).bind(&permissions).execute(&mut **tx).await?.rows_affected();
        if inserted == 0 {
            return Err(AuthError::Conflict);
        }
        sqlx::query("INSERT INTO principals (organization_id, workspace_id, id, kind, agent_id) VALUES ($1, $2, $3, 'agent', $3)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).execute(&mut **tx).await?;
        sqlx::query(
            "INSERT INTO group_principals (organization_id, workspace_id, group_id, principal_id)
            SELECT organization_id, workspace_id, id, $3 FROM groups
            WHERE (organization_id, workspace_id) = ($1, $2) AND name = 'default'",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(id)
        .execute(&mut **tx)
        .await?;
        insert_credential(tx, scope, id, &secret).await?;
        audit(
            tx,
            InviteScope::Workspace(scope),
            actor,
            id,
            AuditOutcome::Fleet("agent.register"),
        )
        .await?;
        let wake = bump_bindings(tx, key).await?;
        Ok((
            AgentCredentialIssued {
                agent_id: id,
                credential: secret.encode(AGENT_PREFIX),
            },
            wake,
        ))
    }

    pub(super) async fn replace_agent(
        &self,
        session: &VerifiedSession,
        proof: &StepUpProof,
        scope: WorkspaceScope,
        machine: Machine,
        agent_id: Uuid,
    ) -> Result<AgentCredentialIssued> {
        let mut tx = self.begin().await?;
        let (caller, _) = self
            .fleet_session(&mut tx, session, Some(proof), machine)
            .await?;
        let actor = self
            .lock_write_workspace(&mut tx, caller, scope, WorkspaceAction::Write)
            .await?;
        if lock_machine(&mut tx, machine).await?.owner_account_id != caller.account_id {
            return Err(denied());
        }
        attached(&mut tx, scope, machine.id).await?;
        let active = live_agent_with_credential(&mut tx, scope, machine.id, agent_id).await?;
        if active {
            return Err(AuthError::Conflict);
        }
        self.recheck_caller(&mut tx, session, Some(proof)).await?;
        let secret = Secret::mint()?;
        insert_credential(&mut tx, scope, agent_id, &secret).await?;
        audit(
            &mut tx,
            InviteScope::Workspace(scope),
            actor,
            agent_id,
            AuditOutcome::Fleet("agent.credential.issue"),
        )
        .await?;
        tx.commit().await?;
        Ok(AgentCredentialIssued {
            agent_id,
            credential: secret.encode(AGENT_PREFIX),
        })
    }

    pub(super) async fn retire_agent(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        agent_id: Uuid,
        remove: bool,
    ) -> Result<Option<OffsetDateTime>> {
        let mut tx = self.begin().await?;
        let (caller, role) = self.fleet_session(&mut tx, session, None, machine).await?;
        let wake = self
            .retire_agent_in(
                &mut tx, caller, role, scope, machine.id, agent_id, remove, false,
            )
            .await?;
        tx.commit().await?;
        if remove {
            self.publish_usage(agent_delta(scope, -1)).await;
        }
        Ok(wake)
    }

    /// Remove a managed Agent and revoke its credentials under the wrapper's transaction.
    /// Publish the optional scheduler wake only after commit.
    ///
    /// # Errors
    /// Rejects stale human authority, a non-managed Machine, or a missing Agent.
    pub async fn disable_agent(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        machine_id: Uuid,
        agent_id: Uuid,
    ) -> Result<FleetEffects> {
        fresh(caller)?;
        lock_accounts(tx, &[caller.account_id]).await?;
        self.authority.lock_org(tx, scope.organization_id).await?;
        let role = self
            .fleet_role(
                tx,
                caller,
                scope.organization_id,
                crate::authority::OrgAction::Discover,
            )
            .await?;
        let wake = self
            .retire_agent_in(tx, caller, role, scope, machine_id, agent_id, true, true)
            .await?;
        Ok(FleetEffects::new(wake, Some(agent_delta(scope, -1))))
    }

    #[allow(clippy::too_many_arguments)]
    async fn retire_agent_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        role: OrgRole,
        scope: WorkspaceScope,
        machine_id: Uuid,
        agent_id: Uuid,
        remove: bool,
        managed_only: bool,
    ) -> Result<Option<OffsetDateTime>> {
        let machine = Machine {
            organization_id: scope.organization_id,
            id: machine_id,
        };
        lock_workspace(tx, scope).await?;
        let actor = self
            .authority
            .authorizer()
            .workspace(tx, caller, scope, WorkspaceAction::FleetCleanup)
            .await?;
        let row = self.lock_owned_machine(tx, machine, caller, role).await?;
        if managed_only && row.kind != MachineKind::ManagedService.as_str() {
            return Err(denied());
        }
        let active = live_agent_with_credential(tx, scope, machine.id, agent_id).await?;
        if active {
            crate::authority::revoke_agents(tx, scope, &[agent_id]).await?;
        }
        let mut wake = active.then(OffsetDateTime::now_utc);
        if remove {
            crate::authority::mark_agents_removed(tx, scope, &[agent_id]).await?;
            sqlx::query("UPDATE workspace_machines SET default_agent_id = NULL
               WHERE (organization_id, workspace_id, machine_id, default_agent_id) = ($1, $2, $3, $4)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent_id)
                .execute(&mut **tx).await?;
            let binding_wake = bump_bindings(tx, machine).await?;
            wake = Some(wake.map_or(binding_wake, |prior| prior.min(binding_wake)));
        }
        if active || remove {
            let operation = if remove {
                "agent.remove"
            } else {
                "agent.credential.revoke"
            };
            audit(
                tx,
                InviteScope::Workspace(scope),
                actor,
                agent_id,
                AuditOutcome::Fleet(operation),
            )
            .await?;
        }
        Ok(wake)
    }

    /// Admit a Workspace-scoped Agent credential and intersect its recorded grant with
    /// the current authority of its owner. The caller applies resource-specific checks
    /// and executes the operation on the same transaction. Use [`Self::begin_read`] for
    /// read-only requests; mutations acquire the write fences before checking live authority.
    /// # Errors
    /// Rejects other credential kinds, stale credentials, and insufficient authority.
    pub async fn authorize_agent(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        scope: WorkspaceScope,
        action: WorkspaceAction,
    ) -> Result<AgentAuthority> {
        let required = match action {
            WorkspaceAction::Discover | WorkspaceAction::Read => AgentPermission::Read,
            WorkspaceAction::Write => AgentPermission::Write,
            WorkspaceAction::AutomationWrite => AgentPermission::AutomationWrite,
            _ => return Err(denied()),
        };
        self.check_agent(tx, bearer, scope, action, required, None)
            .await
    }

    pub(in crate::auth) async fn agent_credential_scope(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        secret: &Secret,
    ) -> Result<WorkspaceScope> {
        let (organization_id, workspace_id) = sqlx::query_as(
            "SELECT organization_id, workspace_id FROM agent_credentials WHERE id = $1",
        )
        .bind(secret.id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(AuthError::Unauthorized)?;
        let scope = WorkspaceScope {
            organization_id,
            workspace_id,
        };
        load_agent(tx, scope, secret).await?;
        Ok(scope)
    }

    // The caller owns mutation locks; use this to discover the owner before locking
    // and to recheck the same credential under the Workspace lock.
    pub(crate) async fn agent_identity(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        scope: WorkspaceScope,
        action: WorkspaceAction,
    ) -> Result<AgentAuthority> {
        let row = load_agent(tx, scope, &Secret::parse(bearer, AGENT_PREFIX)?).await?;
        let required = match action {
            WorkspaceAction::Read | WorkspaceAction::FileRead => AgentPermission::Read,
            WorkspaceAction::Write | WorkspaceAction::FileWrite => AgentPermission::Write,
            WorkspaceAction::AutomationWrite => AgentPermission::AutomationWrite,
            _ => return Err(denied()),
        };
        self.check_agent_grant(tx, scope, row, action, required)
            .await
    }

    pub(crate) async fn agent_channel_reader(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        scope: WorkspaceScope,
    ) -> Result<(Uuid, bool)> {
        let row = load_agent(tx, scope, &Secret::parse(bearer, AGENT_PREFIX)?).await?;
        let owner = self
            .authority
            .authorizer()
            .workspace_admission(
                tx,
                HumanCaller {
                    account_id: row.owner_account_id,
                    step_up: StepUp::Absent,
                },
                scope,
            )
            .await?;
        owner.authorize_agent_owner(row.owner_account_id, WorkspaceAction::Read)?;
        row.require_permission(AgentPermission::Read)?;
        let can_write = owner
            .authorize_agent_owner(row.owner_account_id, WorkspaceAction::Write)
            .is_ok()
            && row.require_permission(AgentPermission::Write).is_ok();
        Ok((row.id, can_write))
    }

    /// Authorize Agent dispatch through both the Agent and its owner's current fleet grants.
    /// # Errors
    /// Rejects stale credentials, absent grants, unavailable targets, and SQL failures.
    pub async fn dispatch_agent(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        scope: WorkspaceScope,
        action: DispatchAction,
    ) -> Result<Uuid> {
        let agent = self
            .check_agent(
                tx,
                bearer,
                scope,
                WorkspaceAction::Write,
                AgentPermission::Dispatch,
                Some(action.machine_id),
            )
            .await?;
        Ok(self
            .agent_dispatch_target(tx, scope, agent, action)
            .await?
            .id)
    }

    /// Resolve a dispatch target for an Agent caller after its account and Workspace fences.
    pub(crate) async fn dispatch_agent_target_locked(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        scope: WorkspaceScope,
        action: DispatchAction,
    ) -> Result<crate::authority::DispatchTarget> {
        let row = load_agent(tx, scope, &Secret::parse(bearer, AGENT_PREFIX)?).await?;
        let agent = self
            .check_agent_grant(
                tx,
                scope,
                row,
                WorkspaceAction::Write,
                AgentPermission::Dispatch,
            )
            .await?;
        self.agent_dispatch_target(tx, scope, agent, action).await
    }

    async fn agent_dispatch_target(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        agent: AgentAuthority,
        action: DispatchAction,
    ) -> Result<crate::authority::DispatchTarget> {
        let caller = HumanCaller {
            account_id: agent.owner_account_id,
            step_up: StepUp::Absent,
        };
        let authorizer = self.authority.authorizer();
        let target = authorizer
            .dispatch_target_locked(tx, caller, scope, action)
            .await?;
        authorizer
            .check_dispatch_group(tx, scope, Some(agent.principal_id), action.machine_id)
            .await?;
        Ok(target)
    }

    async fn check_agent(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        scope: WorkspaceScope,
        action: WorkspaceAction,
        required: AgentPermission,
        target_machine: Option<Uuid>,
    ) -> Result<AgentAuthority> {
        let secret = Secret::parse(bearer, AGENT_PREFIX)?;
        let mut row = load_agent(tx, scope, &secret).await?;
        let quota = if matches!(action, WorkspaceAction::Discover | WorkspaceAction::Read) {
            Ok(())
        } else {
            if let Some(machine) = target_machine {
                let target = crate::authority::dispatch_target_owner(tx, scope, machine).await?;
                lock_accounts(tx, &[row.owner_account_id, target]).await?;
            } else {
                lock_accounts(tx, &[row.owner_account_id]).await?;
            }
            self.authority.lock_org(tx, scope.organization_id).await?;
            let quota = self
                .authority
                .check_write_access(tx, scope.organization_id)
                .await;
            lock_workspace(tx, scope).await?;
            row = load_agent(tx, scope, &secret).await?;
            quota
        };
        let agent = self
            .check_agent_grant(tx, scope, row, action, required)
            .await?;
        quota?;
        Ok(agent)
    }

    async fn check_agent_grant(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        row: AgentAdmission,
        action: WorkspaceAction,
        required: AgentPermission,
    ) -> Result<AgentAuthority> {
        self.authority
            .authorizer()
            .agent_owner(tx, scope, row.owner_account_id, action)
            .await?;
        row.require_permission(required)?;
        Ok(AgentAuthority {
            agent_id: row.id,
            principal_id: row.id,
            machine_id: row.machine_id,
            owner_account_id: row.owner_account_id,
        })
    }
}

pub(super) fn agent_delta(scope: WorkspaceScope, delta: i64) -> crate::UsageEvent {
    crate::UsageEvent::ResourceDelta {
        organization_id: scope.organization_id,
        workspace_id: Some(scope.workspace_id),
        resource: crate::UsageResource::Agent,
        delta,
    }
}

#[derive(sqlx::FromRow)]
struct AgentAdmission {
    id: Uuid,
    machine_id: Uuid,
    permissions: Vec<String>,
    verifier: Vec<u8>,
    owner_account_id: Uuid,
}

impl AgentAdmission {
    fn require_permission(&self, required: AgentPermission) -> Result<()> {
        if self
            .permissions
            .iter()
            .any(|grant| grant == permission(required))
        {
            Ok(())
        } else {
            Err(denied())
        }
    }
}

async fn load_agent(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    secret: &Secret,
) -> Result<AgentAdmission> {
    let row: AgentAdmission = sqlx::query_as("SELECT a.id, a.machine_id, a.permissions, c.verifier, a.owner_account_id
        FROM agent_credentials c
        JOIN agents a ON (a.organization_id, a.workspace_id, a.id, a.credential_version) = (c.organization_id, c.workspace_id, c.agent_id, c.credential_version)
        JOIN workspace_machines b ON (b.organization_id, b.workspace_id, b.machine_id) = (a.organization_id, a.workspace_id, a.machine_id)
        WHERE c.id = $1 AND (c.organization_id, c.workspace_id) = ($2, $3)
          AND c.revoked_at IS NULL AND a.removed_at IS NULL AND b.detached_at IS NULL")
        .bind(secret.id).bind(scope.organization_id).bind(scope.workspace_id).fetch_optional(db).await?.ok_or(AuthError::Unauthorized)?;
    if !matches_digest(&row.verifier, &secret.verifier()) {
        return Err(AuthError::Unauthorized);
    }
    Ok(row)
}

async fn insert_credential(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Uuid,
    secret: &Secret,
) -> Result<()> {
    sqlx::query("INSERT INTO agent_credentials (id, organization_id, workspace_id, agent_id, verifier, credential_version)
        SELECT $4, organization_id, workspace_id, id, $5, credential_version FROM agents
        WHERE (organization_id, workspace_id, id) = ($1, $2, $3)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(secret.id).bind(secret.verifier().as_slice())
        .execute(db).await?;
    Ok(())
}

async fn live_agent_with_credential(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    machine: Uuid,
    id: Uuid,
) -> Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM agent_credentials c WHERE
        (c.organization_id, c.workspace_id, c.agent_id, c.credential_version) = (a.organization_id, a.workspace_id, a.id, a.credential_version)
         AND c.revoked_at IS NULL) FROM agents a WHERE (a.organization_id, a.workspace_id, a.machine_id, a.id) = ($1, $2, $3, $4)
         AND a.removed_at IS NULL")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(machine).bind(id).fetch_optional(db).await?.ok_or(AuthError::NotFound)
}
