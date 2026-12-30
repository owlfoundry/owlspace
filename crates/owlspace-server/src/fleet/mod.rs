//! Fleet operations share human session admission without sharing credential authority.

pub(super) mod accounts;
pub(super) mod agents;
mod bindings;
mod cloud;
mod cloud_binding;
pub(super) mod cloud_http;
mod cloud_webhook;
mod connectors;
mod context;
mod device_login;
pub(crate) mod directory;
mod enrollment;
mod folders;
pub(super) mod http;
mod instructions;
mod listing;
mod memory;
mod retirement;
mod runtime;
mod runtime_catalog;
mod skills;
mod workspace_managed;

use owlspace_types::fleet::{MachineKind, MachineRegistration, ObservedMachineRuntimeCapabilities};
use sqlx::{PgConnection, Postgres, Transaction, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::auth::{AuthError, AuthService, Result, Secret, VerifiedSession, matches_digest};
use crate::authority::{
    AuthorityError, AuthorizedHuman, HumanCaller, OrgAction, OrgRole, WorkspaceAction,
    WorkspaceScope, lock_accounts, lock_workspace,
};

pub use agents::{AgentAuthority, ManagedAgentRegistration};
pub use enrollment::ManagedMachineRegistration;

/// Effects owned by the caller of a managed Fleet transaction.
#[must_use = "publish effects only after the transaction commits"]
pub struct FleetEffects {
    pub next_wake_at: Option<OffsetDateTime>,
    usage: Option<crate::UsageEvent>,
    dm_projection: Option<WorkspaceScope>,
}

impl FleetEffects {
    const fn new(next_wake_at: Option<OffsetDateTime>, usage: Option<crate::UsageEvent>) -> Self {
        Self {
            next_wake_at,
            usage,
            dm_projection: None,
        }
    }

    fn with_dm_projection(mut self, scope: WorkspaceScope) -> Self {
        self.dm_projection = Some(scope);
        self
    }

    /// Publish the committed resource change. Arm `next_wake_at` on the wrapper's scheduler.
    pub async fn publish(self, auth: &AuthService) {
        if let Some(event) = self.usage {
            auth.publish_usage(event).await;
        }
        if let Some(scope) = self.dm_projection {
            auth.hint_dm_projection(scope).await;
        }
    }
}

const MACHINE_PREFIX: &str = "owls_machine_";

#[derive(Clone, Copy)]
struct Machine {
    organization_id: Uuid,
    id: Uuid,
}

#[derive(sqlx::FromRow)]
struct MachineRow {
    owner_account_id: Uuid,
    kind: String,
    installation_id: Uuid,
    credential_active: bool,
    credential_version: i64,
}

impl MachineKindExt for MachineKind {
    fn as_str(&self) -> &'static str {
        match self {
            Self::LocalDaemon => "local_daemon",
            Self::ManagedService => "managed_service",
        }
    }

    fn from_text(value: &str) -> Result<Self> {
        match value {
            "local_daemon" => Ok(Self::LocalDaemon),
            "managed_service" => Ok(Self::ManagedService),
            _ => Err(AuthError::Internal),
        }
    }
}
trait MachineKindExt: Sized {
    fn as_str(&self) -> &'static str;
    fn from_text(value: &str) -> Result<Self>;
}

fn denied() -> AuthError {
    AuthorityError::Denied.into()
}

fn check_text(value: &str, max: usize, allow_empty: bool) -> Result<()> {
    if (allow_empty || !value.trim().is_empty())
        && !value.contains('\0')
        && value.chars().count() <= max
    {
        Ok(())
    } else {
        Err(AuthError::Invalid)
    }
}

async fn lock_machine(db: &mut PgConnection, machine: Machine) -> Result<MachineRow> {
    load_machine(db, machine, true).await
}

async fn load_machine(db: &mut PgConnection, machine: Machine, lock: bool) -> Result<MachineRow> {
    macro_rules! lookup {
        ($locking:literal) => { concat!("SELECT m.owner_account_id, m.kind, m.installation_id, m.credential_version,
            EXISTS (SELECT 1 FROM machine_credentials c
               WHERE (c.organization_id, c.machine_id, c.credential_version) = (m.organization_id, m.id, m.credential_version)
                 AND c.revoked_at IS NULL) AS credential_active
          FROM machines m WHERE (m.organization_id, m.id) = ($1, $2) AND m.ownership_mode = 'owner_bound' AND m.retired_at IS NULL", $locking) };
    }
    sqlx::query_as(if lock {
        lookup!(" FOR UPDATE OF m")
    } else {
        lookup!("")
    })
    .bind(machine.organization_id)
    .bind(machine.id)
    .fetch_optional(db)
    .await?
    .ok_or(AuthError::NotFound)
}

#[derive(sqlx::FromRow)]
struct MachineRegistrationRow {
    id: Uuid,
    owned_by_me: bool,
    name: String,
    kind: String,
    credential_active: bool,
    workspace_ids: Vec<Uuid>,
    observed_runtime_capabilities: Option<Json<ObservedMachineRuntimeCapabilities>>,
}

async fn machine_registrations(
    db: &mut PgConnection,
    org: Uuid,
    caller: HumanCaller,
    org_admin: bool,
    workspace: Option<Uuid>,
    machine_id: Option<Uuid>,
) -> Result<Vec<MachineRegistration>> {
    let rows: Vec<MachineRegistrationRow> = sqlx::query_as("SELECT m.id, COALESCE(m.owner_account_id = $2, FALSE) AS owned_by_me, m.name, m.kind,
        EXISTS (SELECT 1 FROM machine_credentials c
            WHERE (c.organization_id, c.machine_id, c.credential_version) = (m.organization_id, m.id, m.credential_version)
              AND c.revoked_at IS NULL) AS credential_active, m.observed_runtime_capabilities,
        ARRAY(SELECT b.workspace_id FROM workspace_machines b JOIN workspaces w
          ON (w.organization_id, w.id) = (b.organization_id, b.workspace_id)
          WHERE (b.organization_id, b.machine_id) = (m.organization_id, m.id)
            AND b.detached_at IS NULL AND w.status <> 'deleted'
            AND ($4 OR EXISTS (SELECT 1 FROM members member WHERE
              (member.organization_id, member.workspace_id, member.account_id) = (b.organization_id, b.workspace_id, $2)
              AND member.active)) ORDER BY b.workspace_id) AS workspace_ids
        FROM machines m WHERE m.organization_id = $1 AND m.retired_at IS NULL
          AND ($3::uuid IS NOT NULL OR $4 OR m.owner_account_id = $2)
          AND ($5::uuid IS NULL OR m.id = $5)
          AND ($3::uuid IS NULL OR EXISTS (SELECT 1 FROM workspace_machines b
              WHERE (b.organization_id, b.workspace_id, b.machine_id) = (m.organization_id, $3, m.id)
                AND b.detached_at IS NULL)) ORDER BY m.name, m.id")
        .bind(org).bind(caller.account_id).bind(workspace).bind(org_admin).bind(machine_id).fetch_all(db).await?;
    rows.into_iter()
        .map(|row| {
            Ok(MachineRegistration {
                organization_id: org,
                machine_id: row.id,
                name: row.name,
                kind: MachineKind::from_text(&row.kind)?,
                owned_by_me: row.owned_by_me,
                credential_active: row.credential_active,
                workspace_ids: row.workspace_ids,
                observed_runtime_capabilities: row
                    .observed_runtime_capabilities
                    .map(|value| value.0),
            })
        })
        .collect()
}

async fn bump_bindings(db: &mut PgConnection, machine: Machine) -> Result<OffsetDateTime> {
    Ok(crate::authority::bump_machine_bindings(db, machine.organization_id, machine.id).await?)
}

impl AuthService {
    // Scope-only invalidation: clients never receive a DM identifier or participant.
    async fn hint_dm_projection(&self, scope: WorkspaceScope) {
        let hint = owlspace_types::BrowserWsHint {
            scope: "channels".into(),
            seq: None,
        };
        if let Err(error) = self.push_workspace_hint(scope, hint).await {
            tracing::warn!(%error, "could not publish DM projection invalidation");
        }
    }

    async fn fleet_session(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        session: &VerifiedSession,
        machine: Machine,
    ) -> Result<(HumanCaller, OrgRole)> {
        let caller = self
            .fence_organization(tx, session, machine.organization_id, OrgRole::Member)
            .await?;
        let role = self
            .fleet_role(tx, caller, machine.organization_id, OrgAction::Discover)
            .await?;
        Ok((caller, role))
    }

    async fn fleet_role(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        organization_id: Uuid,
        action: OrgAction,
    ) -> Result<OrgRole> {
        let role = self
            .authority
            .authorizer()
            .organization(tx, caller, organization_id, action)
            .await?
            .organization_role;
        if role < OrgRole::Member {
            return Err(denied());
        }
        Ok(role)
    }

    async fn lock_owned_machine(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        machine: Machine,
        caller: HumanCaller,
        role: OrgRole,
    ) -> Result<MachineRow> {
        let row = lock_machine(tx, machine).await?;
        if row.owner_account_id != caller.account_id && role < OrgRole::Admin {
            return Err(denied());
        }
        Ok(row)
    }

    async fn lock_write_workspace(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        action: WorkspaceAction,
    ) -> Result<AuthorizedHuman> {
        let authorizer = self.authority.authorizer();
        authorizer.workspace(tx, caller, scope, action).await?;
        self.authority
            .check_write_access(tx, scope.organization_id)
            .await?;
        lock_workspace(tx, scope).await?;
        Ok(authorizer.workspace(tx, caller, scope, action).await?)
    }

    pub(crate) async fn machine_ws_admit(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        workspace_id: Uuid,
        bearer: &str,
    ) -> Result<(Uuid, Uuid, i64)> {
        let secret = Secret::parse(bearer, MACHINE_PREFIX)?;
        let (machine, owner) = load_machine_credential(tx, &secret).await?;
        let scope = WorkspaceScope {
            organization_id: machine.organization_id,
            workspace_id,
        };
        let version = self.lock_machine_carrier(tx, scope, machine, owner).await?;
        load_machine_credential(tx, &secret).await?;
        Ok((machine.organization_id, machine.id, version))
    }

    pub(crate) async fn recheck_machine_carrier(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        machine_id: Uuid,
        credential_version: i64,
    ) -> Result<()> {
        let machine = Machine {
            organization_id: scope.organization_id,
            id: machine_id,
        };
        let owner = load_machine(tx, machine, false).await?.owner_account_id;
        let version = self.lock_machine_carrier(tx, scope, machine, owner).await?;
        if version != credential_version {
            return Err(AuthError::Unauthorized);
        }
        Ok(())
    }

    async fn lock_machine_carrier(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        machine: Machine,
        owner: Uuid,
    ) -> Result<i64> {
        lock_accounts(tx, &[owner]).await?;
        self.check_machine_owner(tx, machine, owner).await?;
        crate::authority::lock_workspace(tx, scope).await?;
        let locked = lock_machine(tx, machine).await?;
        if !locked.credential_active {
            return Err(AuthError::Unauthorized);
        }
        let binding_is_live: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM workspace_machines b
            JOIN workspaces w ON (w.organization_id, w.id) = (b.organization_id, b.workspace_id)
            WHERE (b.organization_id, b.workspace_id, b.machine_id) = ($1, $2, $3)
            AND b.detached_at IS NULL AND w.status <> 'deleted')",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(machine.id)
        .fetch_one(&mut **tx)
        .await?;
        if !binding_is_live {
            return Err(denied());
        }
        Ok(locked.credential_version)
    }

    // A Machine credential never enters the Workspace data/action admission paths.
    async fn read_machine_credential(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
    ) -> Result<Machine> {
        let secret = Secret::parse(bearer, MACHINE_PREFIX)?;
        let (machine, owner) = load_machine_credential(tx, &secret).await?;
        self.check_machine_owner(tx, machine, owner).await?;
        Ok(machine)
    }

    async fn fence_machine_credential(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        bearer: &str,
    ) -> Result<Machine> {
        let secret = Secret::parse(bearer, MACHINE_PREFIX)?;
        let machine = self.lock_machine_credential_owner(tx, &secret).await?;
        self.authority
            .lock_org_shared(tx, machine.organization_id)
            .await?;
        lock_machine(tx, machine).await?;
        load_machine_credential(tx, &secret).await?;
        Ok(machine)
    }

    async fn lock_machine_credential_owner(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        secret: &Secret,
    ) -> Result<Machine> {
        let (machine, owner) = load_machine_credential(tx, secret).await?;
        lock_accounts(tx, &[owner]).await?;
        self.check_machine_owner(tx, machine, owner).await?;
        Ok(machine)
    }

    async fn check_machine_owner(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        machine: Machine,
        owner: Uuid,
    ) -> Result<()> {
        let caller = HumanCaller { account_id: owner };
        self.fleet_role(tx, caller, machine.organization_id, OrgAction::Discover)
            .await
            .map_err(mask_denial)?;
        Ok(())
    }
}

async fn load_machine_credential(
    db: &mut PgConnection,
    secret: &Secret,
) -> Result<(Machine, Uuid)> {
    let (organization_id, id, owner, verifier): (Uuid, Uuid, Uuid, Vec<u8>) = sqlx::query_as(
        "SELECT c.organization_id, c.machine_id, m.owner_account_id, c.verifier FROM machine_credentials c
         JOIN machines m ON (m.organization_id, m.id, m.credential_version) = (c.organization_id, c.machine_id, c.credential_version)
         WHERE c.id = $1 AND c.revoked_at IS NULL AND m.retired_at IS NULL",
    ).bind(secret.id).fetch_optional(db).await?.ok_or(AuthError::Unauthorized)?;
    if !matches_digest(&verifier, &secret.verifier()) {
        return Err(AuthError::Unauthorized);
    }
    Ok((
        Machine {
            organization_id,
            id,
        },
        owner,
    ))
}

fn mask_denial(error: AuthError) -> AuthError {
    match error {
        AuthError::Authority(AuthorityError::Denied) => AuthError::Unauthorized,
        other => other,
    }
}

async fn attached(db: &mut PgConnection, scope: WorkspaceScope, machine_id: Uuid) -> Result<()> {
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM workspace_machines
        WHERE (organization_id, workspace_id, machine_id) = ($1, $2, $3) AND detached_at IS NULL)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(machine_id)
    .fetch_one(db)
    .await?;
    if !active {
        return Err(AuthError::NotFound);
    }
    Ok(())
}
