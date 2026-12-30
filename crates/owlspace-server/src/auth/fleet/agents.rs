use owlspace_types::fleet::{
    AgentAutoConnect, AgentAutoConnectIssued, AgentConnectCodeIssued, AgentCredentialIssued,
    AgentPermission, AgentRegistrationRequest, AgentRuntimeConfig, DeliveryPurpose, MachineKind,
};
use sqlx::{PgConnection, Postgres, Transaction, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    FleetEffects, MACHINE_PREFIX, Machine, MachineKindExt, MachineRow, attached, bump_bindings,
    check_text, denied, load_machine, load_machine_credential, lock_machine, mask_denial,
};
use crate::{
    auth::{AuthError, AuthService, Result, Secret, VerifiedSession, hash, matches_digest},
    authority::{
        AuthorizedHuman, DispatchAction, FleetAddition, HumanCaller, InviteScope, OrgRole,
        OwnershipMode, WorkspaceAction, WorkspaceScope, lock_accounts, lock_workspace,
        records::{AuditOutcome, audit},
    },
};

pub(in crate::auth) const AGENT_PREFIX: &str = "owls_agent_";
const CONNECT_PREFIX: &str = "owls_aconn_";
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

pub(super) async fn insert_agent(
    db: &mut PgConnection,
    input: &ManagedAgentRegistration,
    owner: Option<Uuid>,
    mode: OwnershipMode,
) -> Result<()> {
    let scope = input.scope;
    let id = input.agent.agent_id;
    let name = input.agent.name.trim();
    let mut purposes: Vec<_> = input
        .delivery_purposes
        .iter()
        .copied()
        .map(purpose)
        .collect();
    purposes.sort_unstable();
    purposes.dedup();
    let mut permissions: Vec<_> = input
        .agent
        .permissions
        .iter()
        .copied()
        .map(permission)
        .collect();
    permissions.sort_unstable();
    permissions.dedup();
    let inserted = sqlx::query("INSERT INTO agents (organization_id, workspace_id, machine_id, id, owner_account_id, name, delivery_purposes, permissions, ownership_mode)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) ON CONFLICT (organization_id, workspace_id, id) DO NOTHING")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(input.machine_id).bind(id)
        .bind(owner).bind(name).bind(&purposes).bind(&permissions).bind(mode.as_str()).execute(&mut *db).await?.rows_affected();
    if inserted == 0 {
        return Err(AuthError::Conflict);
    }
    sqlx::query("INSERT INTO principals (organization_id, workspace_id, id, kind, agent_id) VALUES ($1, $2, $3, 'agent', $3)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).execute(&mut *db).await?;
    sqlx::query(
        "INSERT INTO group_principals (organization_id, workspace_id, group_id, principal_id)
        SELECT organization_id, workspace_id, id, $3 FROM groups
        WHERE (organization_id, workspace_id) = ($1, $2) AND name = 'default'",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(id)
    .execute(&mut *db)
    .await?;
    Ok(())
}

impl AuthService {
    /// Register a managed Agent under a Machine owned by an already-authorized
    /// human. The wrapper owns the transaction. Return the secret and arm
    /// `FleetEffects::next_wake_at` only after commit.
    /// # Errors
    /// Rejects stale authority, invalid bindings or purposes, and database failures.
    pub async fn register_managed_agent(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        input: &ManagedAgentRegistration,
    ) -> Result<(AgentCredentialIssued, FleetEffects)> {
        lock_accounts(tx, &[caller.account_id]).await?;
        self.authority
            .lock_org_exclusive(tx, input.scope.organization_id)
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
        scope: WorkspaceScope,
        machine_id: Uuid,
        agent: AgentRegistrationRequest,
    ) -> Result<(AgentCredentialIssued, OffsetDateTime)> {
        let mut tx = self.begin().await?;
        let caller = self
            .fence_organization(&mut tx, session, scope.organization_id, OrgRole::Member)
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
        self.recheck_caller(&mut tx, session).await?;
        tx.commit().await?;
        self.publish_usage(agent_delta(scope, 1)).await;
        Ok(registered)
    }

    pub(super) async fn issue_agent_connect_code(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine_id: Uuid,
        agent: AgentRegistrationRequest,
    ) -> Result<(AgentConnectCodeIssued, OffsetDateTime)> {
        let mut tx = self.begin().await?;
        let caller = self
            .fence_organization(&mut tx, session, scope.organization_id, OrgRole::Member)
            .await?;
        let id = agent.agent_id;
        let input = ManagedAgentRegistration {
            scope,
            machine_id,
            agent,
            delivery_purposes: LOCAL_PURPOSES.to_vec(),
        };
        let wake = match self
            .register_agent_record(
                &mut tx,
                caller,
                &input,
                MachineKind::LocalDaemon,
                false,
                true,
            )
            .await
        {
            Ok(wake) => wake,
            Err(error) => {
                return Err(self
                    .rollback_authority_error(tx, Some(scope.workspace_id), error)
                    .await);
            }
        };
        let issued = mint_connect_code(&mut tx, scope, machine_id, id, caller.account_id).await?;
        self.recheck_caller(&mut tx, session).await?;
        tx.commit().await?;
        self.publish_usage(agent_delta(scope, 1)).await;
        Ok((issued, wake))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one transaction fences registration, renewal, and the committed receipt"
    )]
    pub(super) async fn issue_auto_connect(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        input: AgentAutoConnect,
    ) -> Result<(AgentAutoConnectIssued, Option<OffsetDateTime>)> {
        let mut tx = self.begin().await?;
        let caller = self
            .fence_organization(&mut tx, session, scope.organization_id, OrgRole::Member)
            .await?;
        let agent_id = input.agent.agent_id;
        let harness = input.harness.as_str();
        let intent_id = input.intent_id;
        let renewal_of = input.renewal_of;
        if intent_id.is_some_and(|id| id.is_nil())
            || renewal_of.is_some_and(|previous| {
                previous.is_nil() || intent_id.is_none() || intent_id == Some(previous)
            })
        {
            return Err(AuthError::Invalid);
        }
        let mut initial = input.runtime_config.unwrap_or_default();
        if initial.harness.as_deref().is_some_and(|id| id != harness) {
            return Err(AuthError::Invalid);
        }
        initial.harness = Some(harness.to_owned());
        super::runtime::normalize_config(&mut initial)?;
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM agents WHERE (organization_id, workspace_id, id) = ($1, $2, $3))")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(agent_id).fetch_one(&mut *tx).await?;
        if !exists && renewal_of.is_some() {
            return Err(AuthError::Conflict);
        }
        let (actor, wake) = if exists {
            let actor = self
                .lock_write_workspace(&mut tx, caller, scope, WorkspaceAction::Write)
                .await?;
            (actor, None)
        } else {
            let registration = ManagedAgentRegistration {
                scope,
                machine_id: machine.id,
                agent: input.agent,
                delivery_purposes: LOCAL_PURPOSES.to_vec(),
            };
            let wake = match self
                .register_agent_record(
                    &mut tx,
                    caller,
                    &registration,
                    MachineKind::LocalDaemon,
                    false,
                    true,
                )
                .await
            {
                Ok(wake) => wake,
                Err(error) => {
                    return Err(self
                        .rollback_authority_error(tx, Some(scope.workspace_id), error)
                        .await);
                }
            };
            let actor = self
                .authority
                .authorizer()
                .workspace(&mut tx, caller, scope, WorkspaceAction::Write)
                .await?;
            (actor, Some(wake))
        };
        let machine_row = lock_machine(&mut tx, machine).await?;
        if machine_row.owner_account_id != caller.account_id
            || machine_row.kind != MachineKind::LocalDaemon.as_str()
            || !machine_row.credential_active
        {
            return Err(denied());
        }
        attached(&mut tx, scope, machine.id).await?;
        if exists && let Some(intent_id) = intent_id
            && let Some(Json(receipt)) = sqlx::query_scalar::<_, Json<AgentAutoConnectIssued>>(
                "SELECT receipt FROM agents
                 CROSS JOIN LATERAL (VALUES (initial_auto_connect_receipt->'receipt'),
                                            (initial_auto_connect_receipt->'latest_renewal')) AS result(receipt)
                 WHERE (organization_id,workspace_id,machine_id,id)=($1,$2,$3,$4) AND removed_at IS NULL
                   AND receipt->>'request_id'=$5
                   AND initial_auto_connect_receipt->>'harness'=$6 AND initial_auto_connect_receipt->>'account'=$7",
            ).bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent_id)
                .bind(intent_id.to_string()).bind(harness).bind(caller.account_id.to_string()).fetch_optional(&mut *tx).await?
        {
            return Ok((receipt, None));
        }
        if exists && live_agent_with_credential(&mut tx, scope, machine.id, agent_id).await? {
            return Err(AuthError::Conflict);
        }
        if exists && intent_id.is_none() && let Some((request_id, expires_at)) = sqlx::query_as(
            "SELECT c.auto_request_id, c.expires_at FROM agent_connect_codes c JOIN agents a
             ON (a.organization_id,a.workspace_id,a.machine_id,a.id) = (c.organization_id,c.workspace_id,c.machine_id,c.agent_id)
             WHERE (c.organization_id,c.workspace_id,c.machine_id,c.agent_id,c.issued_by_account_id) = ($1,$2,$3,$4,$5)
               AND c.expected_machine_credential_version = $6 AND c.approved_harness = $7
               AND a.desired_runtime_config->>'harness' = $7 AND c.consumed_at IS NULL AND c.expires_at > clock_timestamp()",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent_id)
            .bind(caller.account_id).bind(machine_row.credential_version).bind(harness).fetch_optional(&mut *tx).await? {
            return Ok((auto_connect_receipt(agent_id, request_id, expires_at)?, None));
        }
        if exists && intent_id.is_some() {
            let can_renew: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM agents a
                 CROSS JOIN LATERAL (SELECT COALESCE(initial_auto_connect_receipt->'latest_renewal',
                                                     initial_auto_connect_receipt->'receipt')) AS prior(receipt)
                 WHERE (organization_id,workspace_id,machine_id,id)=($1,$2,$3,$4)
                   AND removed_at IS NULL AND desired_runtime_config->>'harness'=$5
                   AND desired_runtime_config->>'channel' IS NOT DISTINCT FROM $6
                   AND initial_auto_connect_receipt->>'harness'=$5
                   AND initial_auto_connect_receipt->>'account'=$7
                   AND receipt->>'request_id'=$8 AND (receipt->>'expires_at')::timestamptz <= clock_timestamp()
                   AND NOT EXISTS (SELECT 1 FROM agent_connect_codes c
                                   WHERE (c.organization_id,c.workspace_id,c.machine_id,c.agent_id)=
                                         (a.organization_id,a.workspace_id,a.machine_id,a.id)
                                     AND c.consumed_at IS NULL AND c.expires_at > clock_timestamp()))",
            )
            .bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent_id)
            .bind(harness).bind(initial.channel.as_deref()).bind(caller.account_id.to_string())
            .bind(renewal_of.map(|id| id.to_string())).fetch_one(&mut *tx).await?;
            if !can_renew {
                return Err(AuthError::Conflict);
            }
        }
        invalidate_connect_code(&mut tx, scope, machine.id, agent_id).await?;
        if exists {
            let config = AgentRuntimeConfig {
                harness: Some(harness.to_owned()),
                ..AgentRuntimeConfig::default()
            };
            let updated = sqlx::query("UPDATE agents SET desired_runtime_config = CASE WHEN desired_runtime_config->>'harness' = $5 THEN desired_runtime_config ELSE $6 END,
                         observed_runtime_account = NULL, observed_runtime_state = NULL
                         WHERE (organization_id,workspace_id,machine_id,id) = ($1,$2,$3,$4) AND removed_at IS NULL
                         AND (desired_runtime_config->>'harness' = $5 OR cardinality(workspace_folders) <= $7)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent_id)
                .bind(harness).bind(Json(&config)).bind(i32::try_from(super::folders::settings_folder_limit(Some(&config), None)).map_err(|_| AuthError::Internal)?).execute(&mut *tx).await?;
            if updated.rows_affected() == 0 {
                return Err(AuthError::Conflict);
            }
        } else {
            super::folders::check_initial_folders(&mut tx, machine, &initial, &input.folders)
                .await?;
            sqlx::query(
                "UPDATE agents SET workspace_folders = $5, desired_runtime_config = $6
                         WHERE (organization_id,workspace_id,machine_id,id) = ($1,$2,$3,$4)",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(machine.id)
            .bind(agent_id)
            .bind(input.folders)
            .bind(Json(initial))
            .execute(&mut *tx)
            .await?;
        }
        let issued = mint_auto_connect(
            &mut tx,
            scope,
            machine,
            agent_id,
            &machine_row,
            harness,
            intent_id,
        )
        .await?;
        if renewal_of.is_some() {
            sqlx::query("UPDATE agents SET initial_auto_connect_receipt=jsonb_set(initial_auto_connect_receipt, '{latest_renewal}', $5)
                         WHERE (organization_id,workspace_id,machine_id,id)=($1,$2,$3,$4)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent_id)
                .bind(Json(&issued)).execute(&mut *tx).await?;
        } else if !exists && intent_id.is_some() {
            sqlx::query("UPDATE agents SET initial_auto_connect_receipt=$5 WHERE (organization_id,workspace_id,machine_id,id)=($1,$2,$3,$4)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent_id)
                .bind(Json(serde_json::json!({"receipt": &issued, "harness": harness, "account": caller.account_id})))
                .execute(&mut *tx).await?;
        }
        let wake = match wake {
            Some(wake) => wake,
            None => bump_bindings(&mut tx, machine).await?,
        };
        audit(
            &mut tx,
            InviteScope::Workspace(scope),
            actor,
            agent_id,
            AuditOutcome::Fleet("agent.connect.authorize"),
        )
        .await?;
        self.recheck_caller(&mut tx, session).await?;
        tx.commit().await?;
        if !exists {
            self.publish_usage(agent_delta(scope, 1)).await;
        }
        Ok((issued, Some(wake)))
    }

    pub(super) async fn register_agent(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        input: &ManagedAgentRegistration,
        kind: MachineKind,
        unbound_cloud_agent: bool,
    ) -> Result<(AgentCredentialIssued, OffsetDateTime)> {
        let wake = self
            .register_agent_record(tx, caller, input, kind, unbound_cloud_agent, false)
            .await?;
        let issued = mint_agent_credential(tx, input.scope, input.agent.agent_id).await?;
        Ok((issued, wake))
    }

    async fn register_agent_record(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        input: &ManagedAgentRegistration,
        kind: MachineKind,
        unbound_cloud_agent: bool,
        require_machine_credential: bool,
    ) -> Result<OffsetDateTime> {
        let scope = input.scope;
        let name = input.agent.name.trim();
        check_text(name, 128, false)?;
        if input.delivery_purposes.is_empty() != unbound_cloud_agent {
            return Err(AuthError::Invalid);
        }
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
                    ownership_mode: OwnershipMode::OwnerBound,
                },
            )
            .await?;
        lock_workspace(tx, scope).await?;
        let actor = authorizer
            .workspace(tx, caller, scope, WorkspaceAction::Write)
            .await?;
        let locked = lock_machine(tx, key).await?;
        if require_machine_credential && !locked.credential_active {
            return Err(denied());
        }
        attached(tx, scope, input.machine_id).await?;
        let cloud = super::cloud::connection_state(tx, key).await?;
        if if unbound_cloud_agent {
            cloud != Some(true)
        } else {
            cloud.is_some()
        } {
            return Err(denied());
        }
        self.authority
            .check_agent_name(tx, scope, id, OwnershipMode::OwnerBound, name)
            .await?;
        insert_agent(
            tx,
            input,
            Some(caller.account_id),
            OwnershipMode::OwnerBound,
        )
        .await?;
        audit(
            tx,
            InviteScope::Workspace(scope),
            actor,
            id,
            AuditOutcome::Fleet("agent.register"),
        )
        .await?;
        bump_bindings(tx, key).await
    }

    async fn fence_credential_replacement(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        agent_id: Uuid,
        local_only: bool,
    ) -> Result<AuthorizedHuman> {
        let (caller, _) = self.fleet_session(tx, session, machine).await?;
        let actor = self
            .lock_write_workspace(tx, caller, scope, WorkspaceAction::Write)
            .await?;
        let row = lock_machine(tx, machine).await?;
        if row.owner_account_id != caller.account_id
            || (local_only
                && (row.kind != MachineKind::LocalDaemon.as_str() || !row.credential_active))
        {
            return Err(denied());
        }
        attached(tx, scope, machine.id).await?;
        if live_agent_with_credential(tx, scope, machine.id, agent_id).await? {
            return Err(AuthError::Conflict);
        }
        self.recheck_caller(tx, session).await?;
        Ok(actor)
    }

    pub(super) async fn replace_agent(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        agent_id: Uuid,
    ) -> Result<AgentCredentialIssued> {
        let mut tx = self.begin().await?;
        let actor = self
            .fence_credential_replacement(&mut tx, session, scope, machine, agent_id, false)
            .await?;
        invalidate_connect_code(&mut tx, scope, machine.id, agent_id).await?;
        let issued = mint_agent_credential(&mut tx, scope, agent_id).await?;
        let wake = bump_bindings(&mut tx, machine).await?;
        audit(
            &mut tx,
            InviteScope::Workspace(scope),
            actor,
            agent_id,
            AuditOutcome::Fleet("agent.credential.issue"),
        )
        .await?;
        tx.commit().await?;
        crate::jobs::record_committed_wake(wake);
        Ok(issued)
    }

    pub(super) async fn replace_agent_connect_code(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        machine: Machine,
        agent_id: Uuid,
    ) -> Result<AgentConnectCodeIssued> {
        let mut tx = self.begin().await?;
        let actor = self
            .fence_credential_replacement(&mut tx, session, scope, machine, agent_id, true)
            .await?;
        let (_, invalidated_auto) =
            invalidate_connect_code(&mut tx, scope, machine.id, agent_id).await?;
        let code =
            mint_connect_code(&mut tx, scope, machine.id, agent_id, session.account_id()).await?;
        audit(
            &mut tx,
            InviteScope::Workspace(scope),
            actor,
            agent_id,
            AuditOutcome::Fleet("agent.connect.issue"),
        )
        .await?;
        let wake = if invalidated_auto {
            Some(bump_bindings(&mut tx, machine).await?)
        } else {
            None
        };
        tx.commit().await?;
        if let Some(wake) = wake {
            crate::jobs::record_committed_wake(wake);
        }
        Ok(code)
    }

    pub(super) async fn exchange_agent_connect_code(
        &self,
        scope: WorkspaceScope,
        agent_id: Uuid,
        bearer: &str,
        code: &str,
    ) -> Result<AgentCredentialIssued> {
        Secret::parse(code, CONNECT_PREFIX)?;
        let mut tx = self.begin().await?;
        let (machine, row, actor) = self
            .fence_agent_connection(&mut tx, scope, agent_id, bearer)
            .await?;
        let consumed = sqlx::query("UPDATE agent_connect_codes SET consumed_at = clock_timestamp()
            WHERE code_hash = $1 AND (organization_id, workspace_id, machine_id, agent_id, issued_by_account_id) = ($2,$3,$4,$5,$6)
              AND auto_request_id IS NULL AND consumed_at IS NULL AND expires_at > clock_timestamp()")
            .bind(hash(code.as_bytes()).as_slice()).bind(scope.organization_id).bind(scope.workspace_id)
            .bind(machine.id).bind(agent_id).bind(row.owner_account_id).execute(&mut *tx).await?;
        if consumed.rows_affected() != 1 {
            return Err(AuthError::Unauthorized);
        }
        finish_agent_connection(
            tx,
            scope,
            machine,
            agent_id,
            actor,
            "agent.connect.exchange",
        )
        .await
    }

    pub(super) async fn claim_auto_connect(
        &self,
        scope: WorkspaceScope,
        agent_id: Uuid,
        bearer: &str,
        request_id: Uuid,
    ) -> Result<AgentCredentialIssued> {
        let mut tx = self.begin().await?;
        let (machine, row, actor) = self
            .fence_agent_connection(&mut tx, scope, agent_id, bearer)
            .await?;
        let consumed = sqlx::query("UPDATE agent_connect_codes c SET consumed_at = clock_timestamp() FROM agents a
            WHERE (a.organization_id,a.workspace_id,a.machine_id,a.id) = (c.organization_id,c.workspace_id,c.machine_id,c.agent_id)
              AND c.auto_request_id = $1 AND (c.organization_id,c.workspace_id,c.machine_id,c.agent_id,c.issued_by_account_id) = ($2,$3,$4,$5,$6)
              AND c.expected_machine_credential_version = $7 AND c.approved_harness = a.desired_runtime_config->>'harness'
              AND c.consumed_at IS NULL AND c.expires_at > clock_timestamp()")
            .bind(request_id).bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id)
            .bind(agent_id).bind(row.owner_account_id).bind(row.credential_version).execute(&mut *tx).await?;
        if consumed.rows_affected() != 1 {
            return Err(AuthError::Unauthorized);
        }
        finish_agent_connection(tx, scope, machine, agent_id, actor, "agent.connect.claim").await
    }

    async fn fence_agent_connection(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        agent_id: Uuid,
        bearer: &str,
    ) -> Result<(Machine, MachineRow, AuthorizedHuman)> {
        let key = Secret::parse(bearer, MACHINE_PREFIX)?;
        let machine = self.lock_machine_credential_owner(tx, &key).await?;
        if machine.organization_id != scope.organization_id {
            return Err(AuthError::Unauthorized);
        }
        self.authority
            .lock_org_exclusive(tx, scope.organization_id)
            .await?;
        self.authority
            .check_write_access(tx, scope.organization_id)
            .await?;
        lock_workspace(tx, scope)
            .await
            .map_err(AuthError::from)
            .map_err(mask_connect_denial)?;
        let row = lock_machine(tx, machine)
            .await
            .map_err(mask_connect_denial)?;
        load_machine_credential(tx, &key).await?;
        if row.kind != MachineKind::LocalDaemon.as_str() {
            return Err(AuthError::Unauthorized);
        }
        attached(tx, scope, machine.id)
            .await
            .map_err(mask_connect_denial)?;
        let actor = self
            .authority
            .authorizer()
            .agent_owner(tx, scope, row.owner_account_id, WorkspaceAction::Write)
            .await
            .map_err(AuthError::from)
            .map_err(mask_connect_denial)?;
        if live_agent_with_credential(tx, scope, machine.id, agent_id)
            .await
            .map_err(mask_connect_denial)?
        {
            return Err(AuthError::Unauthorized);
        }
        Ok((machine, row, actor))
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
        let (caller, role) = self.fleet_session(&mut tx, session, machine).await?;
        let wake = self
            .retire_agent_in(
                &mut tx, caller, role, scope, machine.id, agent_id, remove, false,
            )
            .await?;
        tx.commit().await?;
        if remove {
            self.publish_usage(agent_delta(scope, -1)).await;
            self.hint_dm_projection(scope).await;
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
        lock_accounts(tx, &[caller.account_id]).await?;
        self.authority
            .lock_org_exclusive(tx, scope.organization_id)
            .await?;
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
        Ok(FleetEffects::new(wake, Some(agent_delta(scope, -1))).with_dm_projection(scope))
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
        let (invalidated, invalidated_auto) =
            invalidate_connect_code(tx, scope, machine.id, agent_id).await?;
        if active {
            crate::authority::revoke_agents(tx, scope, &[agent_id]).await?;
        }
        if remove {
            crate::authority::mark_agents_removed(tx, scope, &[agent_id]).await?;
            sqlx::query("UPDATE workspace_machines SET default_agent_id = NULL
               WHERE (organization_id, workspace_id, machine_id, default_agent_id) = ($1, $2, $3, $4)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(machine.id).bind(agent_id)
                .execute(&mut **tx).await?;
        }
        let wake = if active || remove || invalidated_auto {
            Some(bump_bindings(tx, machine).await?)
        } else {
            None
        };
        if active || remove || invalidated {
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

    /// Check Workspace Write eligibility on the supplied read-only snapshot, including
    /// the Agent's current Write grant and its owner's authority.
    /// Use [`Self::authorize_agent`] for mutations.
    ///
    /// # Errors
    /// Rejects stale credentials or insufficient current scope or authority.
    pub async fn agent_workspace_write_eligibility(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
        scope: WorkspaceScope,
    ) -> Result<AgentAuthority> {
        self.agent_identity(tx, bearer, scope, WorkspaceAction::Write)
            .await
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

    pub(crate) async fn authorize_workspace_context_agent(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        token: &str,
        scope: WorkspaceScope,
        action: WorkspaceAction,
    ) -> Result<AgentAuthority> {
        if action == WorkspaceAction::Read {
            return self.agent_identity(tx, token, scope, action).await;
        }
        let secret = Secret::parse(token, AGENT_PREFIX)?;
        let owner = load_agent(tx, scope, &secret).await?.owner_account_id;
        lock_accounts(tx, &[owner]).await?;
        let quota = self
            .authority
            .ensure_org_active(tx, scope.organization_id)
            .await;
        lock_workspace(tx, scope).await?;
        let row = load_agent(tx, scope, &secret).await?;
        let agent = self
            .check_agent_grant(tx, scope, row, action, AgentPermission::Write)
            .await?;
        quota?;
        Ok(agent)
    }

    pub(crate) async fn agent_discovery(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        token: &str,
        scope: WorkspaceScope,
    ) -> Result<(
        crate::auth::delegated::AgentDiscovery,
        crate::authority::WorkspaceAdmission,
    )> {
        let row = load_agent(tx, scope, &Secret::parse(token, AGENT_PREFIX)?).await?;
        let admission = self
            .authority
            .authorizer()
            .workspace_admission(
                tx,
                HumanCaller {
                    account_id: row.owner_account_id,
                },
                scope,
            )
            .await?;
        Ok((
            crate::auth::delegated::AgentDiscovery {
                identity: AgentAuthority {
                    agent_id: row.id,
                    principal_id: row.id,
                    machine_id: row.machine_id,
                    owner_account_id: row.owner_account_id,
                },
                permissions: row.permissions,
                automation_enabled: row.automation_enabled,
            },
            admission,
        ))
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
                let accounts: Vec<_> = std::iter::once(row.owner_account_id)
                    .chain(target)
                    .collect();
                lock_accounts(tx, &accounts).await?;
            } else {
                lock_accounts(tx, &[row.owner_account_id]).await?;
            }
            self.authority
                .lock_org_exclusive(tx, scope.organization_id)
                .await?;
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
    automation_enabled: bool,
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
    let row: AgentAdmission = sqlx::query_as("SELECT a.id, a.machine_id, a.permissions, c.verifier, a.owner_account_id,
            'automation'=ANY(a.delivery_purposes) AS automation_enabled
        FROM agent_credentials c
        JOIN agents a ON (a.organization_id, a.workspace_id, a.id, a.credential_version) = (c.organization_id, c.workspace_id, c.agent_id, c.credential_version)
        JOIN workspace_machines b ON (b.organization_id, b.workspace_id, b.machine_id) = (a.organization_id, a.workspace_id, a.machine_id)
        JOIN accounts owner ON owner.id = a.owner_account_id AND owner.status = 'active'
        WHERE c.id = $1 AND (c.organization_id, c.workspace_id) = ($2, $3)
          AND c.revoked_at IS NULL AND a.removed_at IS NULL AND b.detached_at IS NULL")
        .bind(secret.id).bind(scope.organization_id).bind(scope.workspace_id).fetch_optional(db).await?.ok_or(AuthError::Unauthorized)?;
    if !matches_digest(&row.verifier, &secret.verifier()) {
        return Err(AuthError::Unauthorized);
    }
    Ok(row)
}

fn mask_connect_denial(error: AuthError) -> AuthError {
    match error {
        AuthError::NotFound => AuthError::Unauthorized,
        other => mask_denial(other),
    }
}

async fn invalidate_connect_code(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    machine: Uuid,
    id: Uuid,
) -> Result<(bool, bool)> {
    Ok(sqlx::query_as("WITH invalidated AS (
        UPDATE agent_connect_codes SET consumed_at = clock_timestamp()
        WHERE (organization_id, workspace_id, machine_id, agent_id) = ($1,$2,$3,$4) AND consumed_at IS NULL
        RETURNING auto_request_id
    ) SELECT count(*) > 0, count(auto_request_id) > 0 FROM invalidated")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(machine).bind(id)
        .fetch_one(db).await?)
}

async fn mint_auto_connect(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    machine: Machine,
    agent_id: Uuid,
    row: &MachineRow,
    harness: &str,
    intent_id: Option<Uuid>,
) -> Result<AgentAutoConnectIssued> {
    let request_id = intent_id.unwrap_or_else(Uuid::new_v4);
    // The legacy primary key has no redeemable preimage from any API response.
    let expires_at: OffsetDateTime = sqlx::query_scalar("INSERT INTO agent_connect_codes
        (code_hash, organization_id, workspace_id, machine_id, agent_id, issued_by_account_id, expires_at,
         auto_request_id, expected_machine_credential_version, approved_harness)
        VALUES ($1,$2,$3,$4,$5,$6,clock_timestamp() + interval '10 minutes',$7,$8,$9)
        ON CONFLICT (auto_request_id) DO NOTHING RETURNING expires_at")
        .bind(Secret::mint()?.verifier().as_slice()).bind(scope.organization_id).bind(scope.workspace_id)
        .bind(machine.id).bind(agent_id).bind(row.owner_account_id).bind(request_id).bind(row.credential_version).bind(harness)
        .fetch_optional(db).await?.ok_or(AuthError::Conflict)?;
    auto_connect_receipt(agent_id, request_id, expires_at)
}

fn auto_connect_receipt(
    agent_id: Uuid,
    request_id: Uuid,
    expires_at: OffsetDateTime,
) -> Result<AgentAutoConnectIssued> {
    Ok(AgentAutoConnectIssued {
        agent_id,
        request_id,
        expires_at: expires_at
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(|_| AuthError::Internal)?,
    })
}

async fn finish_agent_connection(
    mut tx: Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    machine: Machine,
    agent_id: Uuid,
    actor: AuthorizedHuman,
    action: &'static str,
) -> Result<AgentCredentialIssued> {
    let issued = mint_agent_credential(&mut tx, scope, agent_id).await?;
    let wake = bump_bindings(&mut tx, machine).await?;
    audit(
        &mut tx,
        InviteScope::Workspace(scope),
        actor,
        agent_id,
        AuditOutcome::Fleet(action),
    )
    .await?;
    tx.commit().await?;
    crate::jobs::record_committed_wake(wake);
    Ok(issued)
}

async fn mint_connect_code(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    machine: Uuid,
    id: Uuid,
    account: Uuid,
) -> Result<AgentConnectCodeIssued> {
    let code = Secret::mint()?.encode(CONNECT_PREFIX);
    let expires_at: OffsetDateTime = sqlx::query_scalar("INSERT INTO agent_connect_codes
        (code_hash, organization_id, workspace_id, machine_id, agent_id, issued_by_account_id, expires_at)
        VALUES ($1,$2,$3,$4,$5,$6,clock_timestamp() + interval '10 minutes') RETURNING expires_at")
        .bind(hash(code.as_bytes()).as_slice()).bind(scope.organization_id).bind(scope.workspace_id)
        .bind(machine).bind(id).bind(account).fetch_one(db).await?;
    Ok(AgentConnectCodeIssued {
        agent_id: id,
        code,
        expires_at: expires_at
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(|_| AuthError::Internal)?,
    })
}

async fn mint_agent_credential(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    agent_id: Uuid,
) -> Result<AgentCredentialIssued> {
    let secret = Secret::mint()?;
    insert_credential(db, scope, agent_id, &secret).await?;
    Ok(AgentCredentialIssued {
        agent_id,
        credential: secret.encode(AGENT_PREFIX),
    })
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
