use std::collections::HashSet;

use owlspace_types::cloud_agents::{
    CloudCatalog, CloudConnection, CloudConnectionCreate, CloudConnectionUpdate,
    CloudProviderCatalog, CloudProviderKind, CloudWorkspaceScope,
};
use sqlx::{PgConnection, Postgres, Transaction, types::Json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::sync::OnceCell;
use uuid::Uuid;

use super::{
    FleetEffects, Machine, ManagedMachineRegistration, agents::agent_delta, check_text, denied,
    enrollment::attach_workspaces, lock_machine,
};
use crate::{
    auth::{AuthError, AuthService, Result, VerifiedSession},
    authority::{
        InviteScope, OrgAction, OrgRole, WorkspaceScope,
        records::{AuditOutcome, audit},
    },
    cloud_agents::{
        self, CloudAgentDriver, CloudDriverError, DecryptedCloudConnection, EncryptionKey, Purpose,
        SecretScope,
    },
    config::SecretValue,
    dispatch::{AgentPresence, managed_presence, online_presence},
};

type Tx<'a> = Transaction<'a, Postgres>;

#[derive(sqlx::FromRow)]
pub(super) struct ConnectionCredentialRow {
    organization_id: Uuid,
    machine_id: Uuid,
    provider_kind: String,
    base_url: String,
    external_scope_id: Option<String>,
    encrypted_api_key: Vec<u8>,
    key_version: i16,
    catalog_refreshed_at: Option<OffsetDateTime>,
    pub configuration_revision: i64,
    workspace_scope: String,
}

#[derive(sqlx::FromRow)]
pub(super) struct ConnectionRecord {
    #[sqlx(flatten)]
    pub credentials: ConnectionCredentialRow,
    pub catalog_json: Option<Json<CloudProviderCatalog>>,
}

#[derive(sqlx::FromRow)]
struct ConnectionPublicRow {
    machine_id: Uuid,
    provider_kind: String,
    base_url: String,
    external_scope_id: Option<String>,
    catalog_refreshed_at: Option<OffsetDateTime>,
    workspace_scope: String,
    workspace_ids: Vec<Uuid>,
    owner_account_id: Uuid,
    name: String,
    webhook_secret_configured: bool,
}

const CREDENTIAL_COLUMNS: &str = "c.organization_id,c.machine_id,c.provider_kind,c.base_url,
    c.external_scope_id,c.encrypted_api_key,c.key_version,c.catalog_refreshed_at,
    c.configuration_revision,c.workspace_scope";
const LIVE_CONNECTION: &str = "FROM cloud_service_connections c
    WHERE (c.organization_id,c.machine_id)=($1,$2) AND c.disconnected_at IS NULL";
const PUBLIC_CONNECTIONS: &str = "SELECT c.machine_id,c.provider_kind,c.base_url,c.external_scope_id,
    c.catalog_refreshed_at,c.workspace_scope,m.owner_account_id,m.name,
    c.encrypted_webhook_secret IS NOT NULL AS webhook_secret_configured,
    ARRAY(SELECT b.workspace_id FROM workspace_machines b JOIN workspaces w
      ON (w.organization_id,w.id)=(b.organization_id,b.workspace_id)
      WHERE (b.organization_id,b.machine_id)=(c.organization_id,c.machine_id)
        AND b.detached_at IS NULL AND w.status <> 'deleted' ORDER BY b.workspace_id) AS workspace_ids
    FROM cloud_service_connections c
    JOIN machines m ON (m.organization_id, m.id) = (c.organization_id, c.machine_id)
    WHERE c.disconnected_at IS NULL";

pub(super) fn provider_kind(value: &str) -> Result<CloudProviderKind> {
    match value {
        "a13n_service" => Ok(CloudProviderKind::A13nService),
        "anthropic_managed" => Ok(CloudProviderKind::AnthropicManaged),
        "openai_agents" => Ok(CloudProviderKind::OpenaiAgents),
        _ => Err(AuthError::Internal),
    }
}

pub(super) fn workspace_scope(value: &str) -> Result<CloudWorkspaceScope> {
    match value {
        "all_workspaces" => Ok(CloudWorkspaceScope::AllWorkspaces),
        "selected_workspaces" => Ok(CloudWorkspaceScope::SelectedWorkspaces),
        _ => Err(AuthError::Internal),
    }
}

impl ConnectionCredentialRow {
    pub(super) fn kind(&self) -> Result<CloudProviderKind> {
        provider_kind(&self.provider_kind)
    }

    pub(super) fn secret_scope(&self) -> Result<SecretScope<'_>> {
        Ok(SecretScope {
            org: self.organization_id,
            machine: self.machine_id,
            kind: self.kind()?,
            base_url: &self.base_url,
            key_version: self.key_version,
        })
    }

    pub(super) fn provider(&self, key: &EncryptionKey) -> Result<DecryptedCloudConnection> {
        let api_key = key.open(
            &self.secret_scope()?,
            Purpose::ApiKey,
            &self.encrypted_api_key,
        )?;
        Ok(DecryptedCloudConnection {
            organization_id: self.organization_id,
            machine_id: self.machine_id,
            provider_kind: self.kind()?,
            base_url: self.base_url.clone(),
            external_scope_id: self.external_scope_id.clone(),
            api_key: SecretValue::new(String::from_utf8(api_key).map_err(|_| AuthError::Internal)?),
        })
    }
}

impl ConnectionPublicRow {
    fn public(self) -> Result<CloudConnection> {
        Ok(CloudConnection {
            workspace_scope: workspace_scope(&self.workspace_scope)?,
            workspace_ids: self.workspace_ids,
            provider_kind: provider_kind(&self.provider_kind)?,
            machine_id: self.machine_id,
            owner_account_id: self.owner_account_id,
            name: self.name,
            base_url: self.base_url,
            external_scope_id: self.external_scope_id,
            api_key_configured: true,
            webhook_secret_configured: self.webhook_secret_configured,
            catalog_refreshed_at: timestamp(self.catalog_refreshed_at)?,
        })
    }
}

impl ConnectionRecord {
    pub(super) fn kind(&self) -> Result<CloudProviderKind> {
        self.credentials.kind()
    }

    fn catalog(self) -> Result<CloudCatalog> {
        Ok(CloudCatalog {
            machine_id: self.credentials.machine_id,
            refreshed_at: timestamp(self.credentials.catalog_refreshed_at)?,
            catalog: self.catalog_json.map(|data| data.0),
        })
    }
}

pub(super) fn timestamp(date: Option<OffsetDateTime>) -> Result<Option<String>> {
    date.map(|date| date.format(&Rfc3339).map_err(|_| AuthError::Internal))
        .transpose()
}

pub(super) async fn connection(
    db: &mut PgConnection,
    key: Machine,
    lock: bool,
) -> Result<ConnectionRecord> {
    let suffix = if lock { " FOR NO KEY UPDATE OF c" } else { "" };
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {CREDENTIAL_COLUMNS}, c.catalog_json {LIVE_CONNECTION}{suffix}"
    )))
    .bind(key.organization_id)
    .bind(key.id)
    .fetch_optional(db)
    .await?
    .ok_or(AuthError::NotFound)
}

pub(super) async fn connection_credentials(
    db: &mut PgConnection,
    key: Machine,
    lock: bool,
) -> Result<ConnectionCredentialRow> {
    let suffix = if lock { " FOR NO KEY UPDATE OF c" } else { "" };
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {CREDENTIAL_COLUMNS} {LIVE_CONNECTION}{suffix}"
    )))
    .bind(key.organization_id)
    .bind(key.id)
    .fetch_optional(db)
    .await?
    .ok_or(AuthError::NotFound)
}

async fn public_connection(db: &mut PgConnection, key: Machine) -> Result<CloudConnection> {
    sqlx::query_as::<_, ConnectionPublicRow>(sqlx::AssertSqlSafe(format!(
        "{PUBLIC_CONNECTIONS} AND (c.organization_id,c.machine_id)=($1,$2)"
    )))
    .bind(key.organization_id)
    .bind(key.id)
    .fetch_optional(db)
    .await?
    .ok_or(AuthError::NotFound)?
    .public()
}

pub(super) async fn connection_state(db: &mut PgConnection, key: Machine) -> Result<Option<bool>> {
    Ok(sqlx::query_scalar(
        "SELECT disconnected_at IS NULL FROM cloud_service_connections
        WHERE (organization_id,machine_id)=($1,$2)",
    )
    .bind(key.organization_id)
    .bind(key.id)
    .fetch_optional(db)
    .await?)
}

pub(super) fn provider_error(error: CloudDriverError) -> AuthError {
    match error {
        CloudDriverError::Unavailable => AuthError::CloudAgentsUnconfigured,
        CloudDriverError::Rejected | CloudDriverError::Absent => AuthError::CloudProviderRejected,
    }
}

fn scope_id(value: Option<&str>) -> Result<Option<&str>> {
    if let Some(id) = value
        && (id.is_empty() || id.len() > 512 || !id.bytes().all(|byte| byte.is_ascii_graphic()))
    {
        return Err(AuthError::Invalid);
    }
    Ok(value)
}

#[derive(sqlx::FromRow)]
pub(super) struct CloudPresenceRow {
    #[sqlx(flatten)]
    credentials: ConnectionCredentialRow,
    enabled_agents: Vec<Uuid>,
}

pub(super) async fn cloud_presence_rows(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    agents: &[Uuid],
) -> Result<Vec<CloudPresenceRow>> {
    if agents.is_empty() {
        return Ok(Vec::new());
    }
    // Like the single-target probe, require a verified binding and at least one delivery purpose.
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {CREDENTIAL_COLUMNS}, enabled.agent_ids AS enabled_agents
         FROM (
            SELECT b.machine_id, array_agg(a.id) AS agent_ids
            FROM cloud_agent_bindings b JOIN agents a
              ON (a.organization_id,a.workspace_id,a.machine_id,a.id)
               = (b.organization_id,b.workspace_id,b.machine_id,b.agent_id)
            WHERE (b.organization_id,b.workspace_id)=($1,$2) AND a.id=ANY($3)
              AND b.verified_at IS NOT NULL AND cardinality(a.delivery_purposes)>0
            GROUP BY b.machine_id
         ) enabled JOIN cloud_service_connections c ON (c.organization_id,c.machine_id)=($1,enabled.machine_id)
         WHERE c.disconnected_at IS NULL"
    )))
    .bind(scope.organization_id).bind(scope.workspace_id).bind(agents).fetch_all(db).await?)
}

pub(super) struct CloudPresenceProbe<'a> {
    connection: DecryptedCloudConnection,
    driver: &'a dyn CloudAgentDriver,
    enabled_agents: HashSet<Uuid>,
    health: OnceCell<AgentPresence>,
}

impl CloudPresenceRow {
    pub(super) fn probe(self, auth: &AuthService) -> Option<(Uuid, CloudPresenceProbe<'_>)> {
        let connection = self.credentials.provider(auth.cloud_key().ok()?).ok()?;
        let driver = auth.state.cloud_drivers.get(connection.provider_kind)?;
        Some((
            connection.machine_id,
            CloudPresenceProbe {
                connection,
                driver,
                enabled_agents: self.enabled_agents.into_iter().collect(),
                health: OnceCell::new(),
            },
        ))
    }
}

impl CloudPresenceProbe<'_> {
    pub(super) async fn presence(&self, agent_id: Uuid, busy: bool) -> AgentPresence {
        if !self.enabled_agents.contains(&agent_id) {
            return AgentPresence::Offline;
        }
        let health = *self
            .health
            .get_or_init(|| managed_presence(self.driver.check_health(&self.connection), false))
            .await;
        if health == AgentPresence::Online {
            online_presence(busy)
        } else {
            health
        }
    }
}

impl AuthService {
    pub(crate) async fn runtime_cloud_connection(
        &self,
        org: Uuid,
        machine: Uuid,
        allow_disconnected: bool,
    ) -> Result<(DecryptedCloudConnection, i64)> {
        let row: ConnectionCredentialRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {CREDENTIAL_COLUMNS} FROM cloud_service_connections c
             WHERE (c.organization_id,c.machine_id)=($1,$2) AND ($3 OR c.disconnected_at IS NULL)"
        )))
        .bind(org)
        .bind(machine)
        .bind(allow_disconnected)
        .fetch_optional(&self.state.pool)
        .await?
        .ok_or(AuthError::NotFound)?;
        Ok((row.provider(self.cloud_key()?)?, row.configuration_revision))
    }

    pub(super) fn cloud_key(&self) -> Result<&EncryptionKey> {
        self.state
            .cloud_key
            .as_deref()
            .ok_or(AuthError::CloudAgentsUnconfigured)
    }

    pub(super) async fn read_cloud_admin(
        &self,
        tx: &mut Tx<'_>,
        session: &VerifiedSession,
        org: Uuid,
    ) -> Result<()> {
        let caller = self.recheck_caller(tx, session).await?;
        self.authority
            .authorizer()
            .organization(tx, caller, org, OrgAction::ManageWorkspaces)
            .await?;
        Ok(())
    }

    pub(super) async fn list_cloud_connections(
        &self,
        session: &VerifiedSession,
        org: Uuid,
    ) -> Result<Vec<CloudConnection>> {
        let mut tx = self.begin_read().await?;
        self.read_cloud_admin(&mut tx, session, org).await?;
        let rows: Vec<ConnectionPublicRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{PUBLIC_CONNECTIONS} AND c.organization_id=$1 ORDER BY c.created_at,c.machine_id"
        )))
        .bind(org)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        rows.into_iter().map(ConnectionPublicRow::public).collect()
    }

    pub(super) async fn create_cloud_connection(
        &self,
        session: &VerifiedSession,
        org: Uuid,
        input: CloudConnectionCreate,
    ) -> Result<(CloudConnection, Option<OffsetDateTime>)> {
        let mut tx = self.begin().await?;
        let caller = self
            .fence_organization(&mut tx, session, org, OrgRole::Admin)
            .await?;
        let shared = input.workspace_scope == CloudWorkspaceScope::AllWorkspaces;
        if shared && !input.workspace_ids.is_empty() {
            return Err(AuthError::InvalidInput);
        }
        let inherited = if shared {
            lock_cloud_workspaces(&mut tx, org, None, true).await?
        } else {
            Vec::new()
        };
        let machine = Machine {
            organization_id: org,
            id: Uuid::new_v4(),
        };
        let base_url = cloud_agents::base_url(input.provider_kind, input.base_url.as_deref())?;
        let scope = SecretScope {
            org,
            machine: machine.id,
            kind: input.provider_kind,
            base_url: &base_url,
            key_version: cloud_agents::KEY_VERSION,
        };
        let encrypted = self.cloud_key()?.seal(
            &scope,
            Purpose::ApiKey,
            cloud_agents::api_key(&input.api_key)?,
        )?;
        let registration = ManagedMachineRegistration {
            organization_id: org,
            machine_id: machine.id,
            installation_id: Uuid::new_v4(),
            name: input.name,
            workspace_ids: input.workspace_ids,
        };
        let effects = match self
            .register_managed_machine_record(&mut tx, caller, &registration)
            .await
        {
            Ok(effects) => effects,
            Err(error) => return Err(self.rollback_authority_error(tx, None, error).await),
        };
        sqlx::query("INSERT INTO cloud_service_connections
            (organization_id,machine_id,provider_kind,base_url,external_scope_id,encrypted_api_key,key_version,workspace_scope)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8)")
            .bind(org).bind(machine.id).bind(input.provider_kind.as_str()).bind(&base_url)
            .bind(scope_id(input.external_scope_id.as_deref())?).bind(encrypted).bind(cloud_agents::KEY_VERSION)
            .bind(input.workspace_scope.as_str())
            .execute(&mut *tx).await?;
        let wake = attach_workspaces(&mut tx, machine, inherited)
            .await?
            .or(effects.next_wake_at);
        let row = public_connection(&mut tx, machine).await?;
        self.recheck_caller(&mut tx, session).await?;
        tx.commit().await?;
        effects.publish(self).await;
        Ok((row, wake))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Scope and credential changes share the ordered Workspace and Machine locks"
    )]
    pub(super) async fn update_cloud_connection(
        &self,
        session: &VerifiedSession,
        machine: Machine,
        input: CloudConnectionUpdate,
    ) -> Result<(CloudConnection, Option<OffsetDateTime>)> {
        let mut tx = self.begin().await?;
        let caller = self
            .fence_organization(&mut tx, session, machine.organization_id, OrgRole::Admin)
            .await?;
        self.authority
            .check_write_access(&mut tx, machine.organization_id)
            .await?;
        let target_change = input.base_url.is_some()
            || input.external_scope_id.is_some()
            || input.api_key.is_some();
        let make_shared = input.workspace_scope == Some(CloudWorkspaceScope::AllWorkspaces);
        lock_cloud_workspaces(
            &mut tx,
            machine.organization_id,
            target_change.then_some(machine.id),
            make_shared,
        )
        .await?;
        let scopes = if target_change {
            attached_workspaces(&mut tx, machine).await?
        } else {
            Vec::new()
        };
        lock_machine(&mut tx, machine).await?;
        let row = connection_credentials(&mut tx, machine, true).await?;
        let base_url = input.base_url.as_deref().map_or_else(
            || Ok(row.base_url.clone()),
            |url| cloud_agents::base_url(row.kind()?, Some(url)),
        )?;
        let external_scope = scope_id(
            input
                .external_scope_id
                .as_ref()
                .map_or(row.external_scope_id.as_deref(), |scope| scope.as_deref()),
        )?;
        let changed_address =
            base_url != row.base_url || external_scope != row.external_scope_id.as_deref();
        let encrypted_key = encrypt_replacement_key(
            self,
            &row,
            &base_url,
            input.api_key.as_deref(),
            changed_address,
        )?;
        // A different key can select a different tenant or project even at the same URL.
        // A saved scope ID does not prove that both credentials reach the same provider data.
        let mut wake = if encrypted_key.is_some() {
            self.invalidate_cloud_target(&mut tx, machine, &scopes)
                .await?
        } else {
            None
        };
        if make_shared
            && workspace_scope(&row.workspace_scope)? != CloudWorkspaceScope::AllWorkspaces
        {
            let active =
                lock_cloud_workspaces(&mut tx, machine.organization_id, None, true).await?;
            let binding_wake = attach_workspaces(&mut tx, machine, active).await?;
            wake = wake.into_iter().chain(binding_wake).min();
        }
        if let Some(name) = input.name.as_deref() {
            let name = name.trim();
            check_text(name, 128, false)?;
            sqlx::query("UPDATE machines SET name=$3 WHERE (organization_id,id)=($1,$2)")
                .bind(machine.organization_id)
                .bind(machine.id)
                .bind(name)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query(
            "UPDATE cloud_service_connections SET base_url=$3,external_scope_id=$4,
            encrypted_api_key=COALESCE($5,encrypted_api_key),
            encrypted_webhook_secret=CASE WHEN $5 IS NULL THEN encrypted_webhook_secret END,
            catalog_json=CASE WHEN $5 IS NULL THEN catalog_json END,
            catalog_refreshed_at=CASE WHEN $5 IS NULL THEN catalog_refreshed_at END,
            configuration_revision=configuration_revision+CASE WHEN $5 IS NULL THEN 0 ELSE 1 END,
            workspace_scope=COALESCE($6,workspace_scope),
            updated_at=statement_timestamp() WHERE (organization_id,machine_id)=($1,$2)",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .bind(base_url)
        .bind(external_scope)
        .bind(encrypted_key)
        .bind(input.workspace_scope.map(CloudWorkspaceScope::as_str))
        .execute(&mut *tx)
        .await?;
        let actor = self
            .authority
            .authorizer()
            .organization(
                &mut tx,
                caller,
                machine.organization_id,
                OrgAction::ManageWorkspaces,
            )
            .await?;
        audit(
            &mut tx,
            InviteScope::Organization(machine.organization_id),
            actor,
            machine.id,
            AuditOutcome::Fleet("machine.cloud.update"),
        )
        .await?;
        let response = public_connection(&mut tx, machine).await?;
        self.recheck_caller(&mut tx, session).await?;
        tx.commit().await?;
        Ok((response, wake))
    }

    async fn invalidate_cloud_target(
        &self,
        tx: &mut Tx<'_>,
        machine: Machine,
        scopes: &[WorkspaceScope],
    ) -> Result<Option<OffsetDateTime>> {
        // A run needing reconciliation still owns its original provider context.
        let busy: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM cloud_delivery_runs
            WHERE (organization_id,machine_id)=($1,$2) AND stop_confirmed_at IS NULL
            AND state NOT IN ('succeeded','failed','superseded','stopped'))",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .fetch_one(&mut **tx)
        .await?;
        if busy {
            return Err(AuthError::Conflict);
        }
        sqlx::query("DELETE FROM cloud_skill_mappings WHERE (organization_id,machine_id)=($1,$2)")
            .bind(machine.organization_id)
            .bind(machine.id)
            .execute(&mut **tx)
            .await?;
        sqlx::query("UPDATE agents a SET delivery_purposes=ARRAY[]::text[] FROM cloud_agent_bindings b
            WHERE (b.organization_id,b.machine_id)=($1,$2) AND b.verified_at IS NOT NULL
            AND (a.organization_id,a.workspace_id,a.id)=(b.organization_id,b.workspace_id,b.agent_id)")
            .bind(machine.organization_id).bind(machine.id).execute(&mut **tx).await?;
        sqlx::query(
            "UPDATE cloud_agent_bindings SET verified_at=NULL,updated_at=statement_timestamp()
            WHERE (organization_id,machine_id)=($1,$2) AND verified_at IS NOT NULL",
        )
        .bind(machine.organization_id)
        .bind(machine.id)
        .execute(&mut **tx)
        .await?;
        let mut wake = None;
        for scope in scopes {
            if crate::dispatch::supersede_unauthorized(
                tx,
                self.authority.authorizer(),
                *scope,
                None,
                Some(machine.id),
            )
            .await?
            {
                wake = Some(OffsetDateTime::now_utc());
            }
        }
        Ok(wake)
    }

    pub(super) async fn disconnect_cloud_connection(
        &self,
        session: &VerifiedSession,
        machine: Machine,
    ) -> Result<Option<OffsetDateTime>> {
        let mut tx = self.begin().await?;
        let org = machine.organization_id;
        let caller = self
            .fence_organization(&mut tx, session, org, OrgRole::Admin)
            .await?;
        let actor = self
            .authority
            .authorizer()
            .organization(&mut tx, caller, org, OrgAction::ManageWorkspaces)
            .await?;
        let effects = disconnect_in(&mut tx, machine).await?;
        let Some(removed) = effects else {
            return Ok(None);
        };
        audit(
            &mut tx,
            InviteScope::Organization(org),
            actor,
            machine.id,
            AuditOutcome::Fleet("machine.cloud.disconnect"),
        )
        .await?;
        tx.commit().await?;
        for (scope, count) in removed {
            self.publish_usage(agent_delta(scope, -count)).await;
        }
        let wake = OffsetDateTime::now_utc();
        FleetEffects::new(Some(wake), Some(super::enrollment::machine_delta(org, -1)))
            .publish(self)
            .await;
        Ok(Some(wake))
    }

    pub(super) async fn read_cloud_catalog(
        &self,
        session: &VerifiedSession,
        machine: Machine,
    ) -> Result<CloudCatalog> {
        let mut tx = self.begin_read().await?;
        self.read_cloud_admin(&mut tx, session, machine.organization_id)
            .await?;
        let row = connection(&mut tx, machine, false).await?;
        tx.commit().await?;
        row.catalog()
    }

    pub(super) async fn refresh_cloud_catalog(
        &self,
        session: &VerifiedSession,
        machine: Machine,
    ) -> Result<CloudCatalog> {
        let mut snapshot = self.begin_read().await?;
        self.read_cloud_admin(&mut snapshot, session, machine.organization_id)
            .await?;
        self.authority
            .check_write_access(&mut snapshot, machine.organization_id)
            .await?;
        let row = connection_credentials(&mut snapshot, machine, false).await?;
        snapshot.commit().await?;
        let provider = row.provider(self.cloud_key()?)?;
        let fetcher = self
            .state
            .cloud_drivers
            .get(provider.provider_kind)
            .ok_or(AuthError::CloudAgentsUnconfigured)?;
        let catalog = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            fetcher.discover_catalog(&provider),
        )
        .await
        .map_err(|_| AuthError::CloudProviderRejected)?
        .map_err(provider_error)?;
        if provider.provider_kind != catalog.provider_kind() {
            return Err(AuthError::CloudProviderRejected);
        }
        let mut tx = self.begin().await?;
        self.fence_organization(&mut tx, session, machine.organization_id, OrgRole::Admin)
            .await?;
        self.authority
            .check_write_access(&mut tx, machine.organization_id)
            .await?;
        let updated: Option<OffsetDateTime> = sqlx::query_scalar("UPDATE cloud_service_connections
            SET catalog_json=$4,catalog_refreshed_at=statement_timestamp(),updated_at=statement_timestamp()
            WHERE (organization_id,machine_id,configuration_revision)=($1,$2,$3) AND disconnected_at IS NULL
                AND catalog_refreshed_at IS NOT DISTINCT FROM $5 RETURNING catalog_refreshed_at")
            .bind(machine.organization_id).bind(machine.id).bind(row.configuration_revision)
            .bind(Json(&catalog)).bind(row.catalog_refreshed_at).fetch_optional(&mut *tx).await?;
        let updated = updated.ok_or(AuthError::Conflict)?;
        tx.commit().await?;
        Ok(CloudCatalog {
            machine_id: machine.id,
            refreshed_at: timestamp(Some(updated))?,
            catalog: Some(catalog),
        })
    }
}

fn encrypt_replacement_key(
    service: &AuthService,
    row: &ConnectionCredentialRow,
    base_url: &str,
    supplied: Option<&str>,
    changed_address: bool,
) -> Result<Option<Vec<u8>>> {
    let Some(raw) = supplied else {
        return unchanged_key(changed_address);
    };
    let key = service.cloud_key()?;
    let current = row.secret_scope()?;
    let new_secret = cloud_agents::api_key(raw)?;
    if key.open(&current, Purpose::ApiKey, &row.encrypted_api_key)? == new_secret {
        return unchanged_key(changed_address);
    }
    key.seal(
        &SecretScope {
            base_url,
            ..current
        },
        Purpose::ApiKey,
        new_secret,
    )
    .map(Some)
}

fn unchanged_key(changed_address: bool) -> Result<Option<Vec<u8>>> {
    if changed_address {
        Err(AuthError::Invalid)
    } else {
        Ok(None)
    }
}

async fn lock_cloud_workspaces(
    db: &mut PgConnection,
    org: Uuid,
    attached_to: Option<Uuid>,
    all_active: bool,
) -> Result<Vec<Uuid>> {
    if attached_to.is_none() && !all_active {
        return Ok(Vec::new());
    }
    Ok(sqlx::query_scalar(
        "SELECT w.id FROM workspaces w WHERE w.organization_id=$1
        AND (($3 AND w.status = 'active') OR EXISTS (SELECT 1 FROM workspace_machines b
          WHERE (b.organization_id,b.workspace_id,b.machine_id)=(w.organization_id,w.id,$2)
            AND b.detached_at IS NULL)) ORDER BY w.id FOR UPDATE OF w",
    )
    .bind(org)
    .bind(attached_to)
    .bind(all_active)
    .fetch_all(db)
    .await?)
}

async fn attached_workspaces(
    db: &mut PgConnection,
    machine: Machine,
) -> Result<Vec<WorkspaceScope>> {
    let org = machine.organization_id;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT workspace_id FROM workspace_machines
        WHERE (organization_id,machine_id)=($1,$2) AND detached_at IS NULL ORDER BY workspace_id",
    )
    .bind(org)
    .bind(machine.id)
    .fetch_all(db)
    .await?;
    Ok(ids
        .into_iter()
        .map(|workspace_id| WorkspaceScope {
            organization_id: org,
            workspace_id,
        })
        .collect())
}

pub(super) async fn disconnect_in(
    tx: &mut Tx<'_>,
    machine: Machine,
) -> Result<Option<Vec<(WorkspaceScope, i64)>>> {
    let org = machine.organization_id;
    if connection_state(tx, machine).await? != Some(true) {
        return Ok(None);
    }
    lock_cloud_workspaces(tx, org, Some(machine.id), false).await?;
    let scopes = attached_workspaces(tx, machine).await?;
    lock_machine(tx, machine).await?;
    sqlx::query("UPDATE cloud_service_connections SET disconnected_at=statement_timestamp(),
        catalog_json=NULL,catalog_refreshed_at=NULL,encrypted_webhook_secret=NULL,updated_at=statement_timestamp()
        WHERE (organization_id,machine_id)=($1,$2)")
        .bind(org).bind(machine.id).execute(&mut **tx).await?;
    let mut removed = Vec::new();
    for scope in scopes {
        if let Some(count) = crate::authority::detach_binding(tx, scope, machine.id)
            .await?
            .filter(|&count| count > 0)
        {
            removed.push((scope, count));
        }
    }
    crate::cloud_agents::stop_machine(tx, org, machine.id).await?;
    Ok(Some(removed))
}

pub(super) async fn require_connected(db: &mut PgConnection, machine: Machine) -> Result<()> {
    if connection_state(db, machine).await? == Some(false) {
        return Err(denied());
    }
    Ok(())
}
