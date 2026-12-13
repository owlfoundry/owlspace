use owlspace_types::{
    cloud_agents::{
        CloudAgentBinding, CloudAgentCreate, CloudAgentIssued, CloudBinding, CloudBindingPut,
    },
    fleet::{AgentRegistrationRequest, MachineKind},
};
use sqlx::{PgConnection, Postgres, Transaction, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    Machine, ManagedAgentRegistration,
    agents::agent_delta,
    attached,
    cloud::{self, ConnectionRecord},
    denied, lock_machine,
};
use crate::{
    auth::{AuthError, AuthService, Result, StepUpProof, VerifiedSession},
    authority::{
        AuthorizedHuman, InviteScope, OrgRole, WorkspaceAction, WorkspaceScope, lock_workspace,
        records::{AuditOutcome, audit},
    },
    cloud_agents::{CloudBindingVerification, validate_binding},
};

#[derive(sqlx::FromRow)]
struct CloudAgentRecord {
    machine_id: Uuid,
    owner_account_id: Uuid,
    credential_version: i64,
    credential_active: bool,
    binding_revision: Option<i64>,
    binding_json: Option<Json<CloudAgentBinding>>,
    auto_approve: Option<bool>,
    verified_at: Option<OffsetDateTime>,
}

impl CloudAgentRecord {
    fn machine(&self, scope: WorkspaceScope) -> Machine {
        Machine {
            organization_id: scope.organization_id,
            id: self.machine_id,
        }
    }

    fn project(self, id: Uuid, connection: &ConnectionRecord) -> Result<CloudBinding> {
        Ok(CloudBinding {
            agent_id: id,
            machine_id: self.machine_id,
            provider_kind: connection.kind()?,
            binding: self
                .verified_at
                .and_then(|_| self.binding_json.map(|binding| binding.0)),
            binding_revision: self.binding_revision,
            auto_approve: self.auto_approve.unwrap_or(true),
            verified_at: cloud::timestamp(self.verified_at)?,
        })
    }
}

async fn agent(db: &mut PgConnection, scope: WorkspaceScope, id: Uuid) -> Result<CloudAgentRecord> {
    sqlx::query_as("SELECT a.machine_id,a.owner_account_id,a.credential_version,b.binding_revision,
            b.binding_json,b.auto_approve,b.verified_at, EXISTS (SELECT 1 FROM agent_credentials credential
                WHERE (credential.organization_id,credential.workspace_id,credential.agent_id,credential.credential_version)
                    =(a.organization_id,a.workspace_id,a.id,a.credential_version)
                    AND credential.revoked_at IS NULL) AS credential_active
        FROM agents a
        JOIN cloud_service_connections c USING (organization_id,machine_id)
        JOIN workspace_machines wm USING (organization_id,workspace_id,machine_id)
        LEFT JOIN cloud_agent_bindings b
            ON (b.organization_id,b.workspace_id,b.agent_id)=(a.organization_id,a.workspace_id,a.id)
        WHERE (a.organization_id,a.workspace_id,a.id)=($1,$2,$3)
            AND a.removed_at IS NULL AND c.disconnected_at IS NULL AND wm.detached_at IS NULL")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_optional(db).await?.ok_or(AuthError::NotFound)
}

impl AuthService {
    pub(super) async fn create_cloud_agent(
        &self,
        session: &VerifiedSession,
        proof: &StepUpProof,
        scope: WorkspaceScope,
        input: CloudAgentCreate,
    ) -> Result<(CloudAgentIssued, OffsetDateTime)> {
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
        let registration = ManagedAgentRegistration {
            scope,
            machine_id: input.machine_id,
            delivery_purposes: vec![],
            agent: AgentRegistrationRequest {
                agent_id: input.agent_id,
                name: input.name,
                permissions: input.permissions,
            },
        };
        let (issued, wake) = match self
            .register_agent(
                &mut tx,
                caller,
                &registration,
                MachineKind::ManagedService,
                true,
            )
            .await
        {
            Ok(result) => result,
            Err(error) => {
                return Err(self
                    .rollback_authority_error(tx, Some(scope.workspace_id), error)
                    .await);
            }
        };
        self.recheck_caller(&mut tx, session, Some(proof)).await?;
        tx.commit().await?;
        self.publish_usage(agent_delta(scope, 1)).await;
        Ok((
            CloudAgentIssued {
                agent_id: issued.agent_id,
                credential: issued.credential,
                mcp_url: self.mcp_resource(),
            },
            wake,
        ))
    }

    pub(super) async fn read_cloud_binding(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        id: Uuid,
    ) -> Result<CloudBinding> {
        let mut tx = self.begin_read().await?;
        let caller = self.recheck_caller(&mut tx, session, None).await?;
        self.authority
            .authorizer()
            .workspace(&mut tx, caller, scope, WorkspaceAction::Read)
            .await?;
        let row = agent(&mut tx, scope, id).await?;
        self.fleet_read(&mut tx, session, scope, row.machine_id)
            .await?;
        let connection = cloud::connection(&mut tx, row.machine(scope), false).await?;
        tx.commit().await?;
        row.project(id, &connection)
    }

    pub(super) async fn put_cloud_binding(
        &self,
        session: &VerifiedSession,
        proof: &StepUpProof,
        scope: WorkspaceScope,
        id: Uuid,
        input: CloudBindingPut,
    ) -> Result<CloudBinding> {
        let mut snapshot = self.begin_read().await?;
        let caller = self
            .recheck_caller(&mut snapshot, session, Some(proof))
            .await?;
        self.authority
            .authorizer()
            .workspace(&mut snapshot, caller, scope, WorkspaceAction::Write)
            .await?;
        let expected = agent(&mut snapshot, scope, id).await?;
        if caller.account_id != expected.owner_account_id {
            return Err(denied());
        }
        if !expected.credential_active {
            return Err(AuthError::Conflict);
        }
        self.authority
            .check_write_access(&mut snapshot, scope.organization_id)
            .await?;
        let machine = expected.machine(scope);
        let before = cloud::connection(&mut snapshot, machine, false).await?;
        snapshot.commit().await?;
        check_binding(&input.binding, &before)?;
        let provider = before.provider(self.cloud_key()?)?;
        let verifier = self
            .cloud_catalog
            .as_ref()
            .ok_or(AuthError::CloudAgentsUnconfigured)?;
        let mcp_url = self.mcp_resource();
        let verification = CloudBindingVerification {
            scope,
            agent_id: id,
            mcp_url: &mcp_url,
            binding: &input.binding,
        };
        tokio::time::timeout(
            std::time::Duration::from_secs(20),
            verifier.verify_binding(&provider, verification),
        )
        .await
        .map_err(|_| AuthError::CloudProviderRejected)?
        .map_err(cloud::provider_error)?;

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
        let actor = self
            .lock_write_workspace(&mut tx, caller, scope, WorkspaceAction::Write)
            .await?;
        lock_machine(&mut tx, machine).await?;
        attached(&mut tx, scope, machine.id).await?;
        let current = agent(&mut tx, scope, id).await?;
        if caller.account_id != current.owner_account_id {
            return Err(denied());
        }
        let connection = cloud::connection(&mut tx, machine, true).await?;
        if !current.credential_active
            || current.credential_version != expected.credential_version
            || current.binding_revision != expected.binding_revision
            || current.verified_at != expected.verified_at
            || connection.configuration_revision != before.configuration_revision
        {
            return Err(AuthError::Conflict);
        }
        // A concurrent Refresh can replace the catalog while the provider verifies Remote MCP.
        check_binding(&input.binding, &connection)?;
        self.recheck_caller(&mut tx, session, Some(proof)).await?;
        save_binding(&mut tx, scope, id, machine.id, actor, input).await?;
        let projected = agent(&mut tx, scope, id).await?.project(id, &connection)?;
        tx.commit().await?;
        Ok(projected)
    }

    pub(super) async fn delete_cloud_binding(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
        id: Uuid,
    ) -> Result<OffsetDateTime> {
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
        lock_workspace(&mut tx, scope).await?;
        let actor = self
            .authority
            .authorizer()
            .workspace(&mut tx, caller, scope, WorkspaceAction::FleetCleanup)
            .await?;
        let row = agent(&mut tx, scope, id).await?;
        if row.owner_account_id != caller.account_id {
            return Err(denied());
        }
        lock_machine(&mut tx, row.machine(scope)).await?;
        crate::authority::revoke_agents(&mut tx, scope, &[id]).await?;
        audit(
            &mut tx,
            InviteScope::Workspace(scope),
            actor,
            id,
            AuditOutcome::Fleet("agent.cloud.unbind"),
        )
        .await?;
        tx.commit().await?;
        Ok(OffsetDateTime::now_utc())
    }
}

fn check_binding(binding: &CloudAgentBinding, connection: &ConnectionRecord) -> Result<()> {
    if binding.provider_kind() != connection.kind()? {
        return Err(AuthError::Invalid);
    }
    let catalog = connection
        .catalog_json
        .as_ref()
        .ok_or(AuthError::Conflict)?;
    validate_binding(binding, &catalog.0)
}

async fn save_binding(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    id: Uuid,
    machine: Uuid,
    actor: AuthorizedHuman,
    input: CloudBindingPut,
) -> Result<()> {
    sqlx::query("INSERT INTO cloud_agent_bindings (organization_id,workspace_id,agent_id,machine_id,binding_json,auto_approve,verified_at)
        VALUES ($1,$2,$3,$4,$5,$6,statement_timestamp())
        ON CONFLICT (organization_id,workspace_id,agent_id) DO UPDATE SET
            binding_revision=cloud_agent_bindings.binding_revision+1,binding_json=EXCLUDED.binding_json,
            auto_approve=EXCLUDED.auto_approve,verified_at=EXCLUDED.verified_at,updated_at=EXCLUDED.verified_at")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(machine)
        .bind(Json(input.binding)).bind(input.auto_approve).execute(&mut **tx).await?;
    sqlx::query(
        "UPDATE agents SET delivery_purposes=ARRAY['work','attention','automation']::text[]
        WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(id)
    .execute(&mut **tx)
    .await?;
    audit(
        tx,
        InviteScope::Workspace(scope),
        actor,
        id,
        AuditOutcome::Fleet("agent.cloud.bind"),
    )
    .await?;
    Ok(())
}
