//! Core application services for Organization and Workspace authority.
//!
//! Authentication adapters supply verified callers and own transaction commit or rollback.
//! These services perform no network I/O or HTTP admission.

use std::{future::Future, pin::Pin, sync::Arc};

pub use authorize::{
    AuthorizedHuman, Authorizer, ByoDispatchCandidate, DispatchAction, ManageableWorkspace,
    OrgAction, WorkspaceAction,
};
pub(crate) use authorize::{
    DispatchTarget, WorkspaceAdmission, dispatch_target_owner, group_machine_grant,
    group_machine_grants, human_reader_sql, workspace_authority_sql,
};
pub(crate) use fleet::{
    attach_binding, attach_bindings, bump_machine_bindings, bump_workspace_bindings,
    detach_binding, mark_agents_removed, revoke_agents,
};
pub use invites::{InviteBounds, InviteMint, InviteRedemption, MintedInvite};
pub use membership::{GroupChange, WorkspaceLifecycle, WorkspaceLifecycleEffects};
pub use owlspace_types::fleet::OwnershipMode;
use owlspace_types::{TenancyMode, administration as dto, auth::QuotaExceeded, fleet::MachineKind};
use sqlx::{PgConnection, Postgres, Transaction};
use thiserror::Error;
use uuid::Uuid;

pub use crate::presence::Changes as PresenceChanges;

use records::{AuditOutcome, audit};

/// Error from an authority use case. Roll back the transaction on error.
#[derive(Debug, Error)]
pub enum AuthorityError {
    #[error("access denied")]
    Denied,
    #[error("organization_suspended")]
    OrganizationSuspended,
    #[error("quota_exceeded: {}", .details.metric)]
    AccountQuotaExceeded { details: Box<QuotaExceeded> },
    #[error("quota_exceeded: {}", .details.metric)]
    QuotaExceeded {
        organization_id: Uuid,
        details: Box<QuotaExceeded>,
    },
    #[error("operation is not allowed in this tenancy mode")]
    Tenancy,
    #[error("fixed organization is already initialized")]
    AlreadyBootstrapped,
    #[error("organization must retain an active owner")]
    LastOrgOwner,
    #[error("invalid, expired, revoked or exhausted invite")]
    InvalidInvite,
    #[error("idempotency key was already used for another request")]
    IdempotencyConflict,
    #[error("invalid authority request: {0}")]
    Invalid(&'static str),
    #[error("invite entropy unavailable")]
    Entropy,
    #[error("authority database operation failed")]
    Database(#[from] sqlx::Error),
}

type Result<T> = std::result::Result<T, AuthorityError>;

/// Authenticated human identity asserted by a trusted in-process adapter.
#[derive(Clone, Copy, Debug)]
pub struct HumanCaller {
    pub account_id: Uuid,
}

/// Scope supplied to Core; the authorizer validates the complete scope in PostgreSQL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceScope {
    pub organization_id: Uuid,
    pub workspace_id: Uuid,
}

/// Target of an invitation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InviteScope {
    Organization(Uuid),
    Workspace(WorkspaceScope),
}

impl InviteScope {
    const fn ids(self) -> (Uuid, Option<Uuid>) {
        match self {
            Self::Organization(org) => (org, None),
            Self::Workspace(scope) => (scope.organization_id, Some(scope.workspace_id)),
        }
    }
}

/// A persisted Organization and its built-in default Workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct Organization {
    pub organization_id: Uuid,
    pub default_workspace_id: Uuid,
}

macro_rules! text_enum {
    ($(#[$doc:meta])* pub enum $name:ident { $($variant:ident),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, sqlx::Type)]
        #[serde(rename_all = "snake_case")]
        #[sqlx(type_name = "text", rename_all = "snake_case")]
        pub enum $name { $($variant),+ }

        impl From<dto::$name> for $name {
            fn from(value: dto::$name) -> Self {
                match value { $(dto::$name::$variant => Self::$variant),+ }
            }
        }

        impl From<$name> for dto::$name {
            fn from(value: $name) -> Self {
                match value { $($name::$variant => Self::$variant),+ }
            }
        }
    };
}

text_enum! {
    /// Organization role in ascending authority order.
    pub enum OrgRole { Viewer, Member, Admin, Owner }
}
text_enum! {
    /// Workspace role in ascending authority order; `owner` is Organization-only.
    pub enum WorkspaceRole { Viewer, Member, Admin }
}
text_enum! {
    /// Baseline data access for Organization members.
    pub enum DefaultAccess { None, Read, Write }
}

mod administration;
mod authorize;
mod fleet;
mod invites;
mod membership;
pub(crate) use membership::{ensure_other_org_owner, org_role, put_org_member};
pub(crate) mod records;

/// Future returned by a transaction-local policy or lifecycle hook.
pub type AuthorityFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;

/// Effective Organization limits. `None` means unlimited.
#[derive(Clone, Debug)]
pub struct AuthorityLimits {
    pub billable_seats: Option<i64>,
    pub workspaces: Option<i64>,
    pub max_machines: Option<i64>,
    pub max_agents: Option<i64>,
    pub max_connectors_per_namespace: Option<i64>,
    pub max_webhooks_per_namespace: Option<i64>,
    pub max_skill_bytes_per_namespace: Option<i64>,
    pub replay_retention_days: u32,
    pub audit_retention_days: Option<u32>,
    pub manage_url: Option<String>,
}

impl Default for AuthorityLimits {
    fn default() -> Self {
        Self {
            billable_seats: None,
            workspaces: None,
            max_machines: None,
            max_agents: None,
            max_connectors_per_namespace: None,
            max_webhooks_per_namespace: None,
            max_skill_bytes_per_namespace: None,
            replay_retention_days: 30,
            audit_retention_days: None,
            manage_url: None,
        }
    }
}

impl AuthorityLimits {
    pub(crate) fn rejection(
        &self,
        organization_id: Uuid,
        metric: &str,
        limit: i64,
        current: Option<i64>,
    ) -> AuthorityError {
        self.namespace_rejection(organization_id, "organization", metric, limit, current)
    }

    pub(crate) fn namespace_rejection(
        &self,
        organization_id: Uuid,
        scope: &str,
        metric: &str,
        limit: i64,
        current: Option<i64>,
    ) -> AuthorityError {
        AuthorityError::QuotaExceeded {
            organization_id,
            details: Box::new(QuotaExceeded {
                scope: scope.into(),
                metric: metric.into(),
                limit,
                current,
                manage_url: self.manage_url.clone(),
            }),
        }
    }
}

/// Prospective active fleet resource, evaluated before the Workspace lock.
#[derive(Clone, Copy, Debug)]
pub enum FleetAddition {
    Machine {
        machine_id: Uuid,
        kind: MachineKind,
        ownership_mode: OwnershipMode,
    },
    Agent {
        workspace_id: Uuid,
        agent_id: Uuid,
        kind: MachineKind,
        ownership_mode: OwnershipMode,
    },
}

/// Ownership scope for Organization fleet limits and usage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FleetQuotaScope {
    #[default]
    All,
    /// Local and managed fleet owned by customers; Workspace-owned fleet is exempt.
    CustomerOwned,
}

/// Active quota counts, with Machines deduplicated across Workspace bindings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveOrganizationFleet {
    pub machines: i64,
    pub agents: i64,
}

/// Effective Workspace automation limits. `None` means no active-count cap.
#[derive(Clone, Copy, Debug)]
pub struct AutomationLimits {
    pub max_active_schedules: Option<u32>,
    pub min_schedule_interval_seconds: u64,
    pub max_active_event_triggers: Option<u32>,
    pub automation_run_retention_days: u32,
}

impl Default for AutomationLimits {
    fn default() -> Self {
        Self {
            max_active_schedules: None,
            min_schedule_interval_seconds: 0,
            max_active_event_triggers: None,
            automation_run_retention_days: 30,
        }
    }
}

/// Deployment policy evaluated on Core's active transaction connection.
/// Policy methods read state on this connection and perform no external I/O.
/// [`Self::check_organization_owner`] can also record a new Owner grant.
///
/// Writers of effective quota or suspension state take an exclusive lock on the
/// owning Organization in the same transaction before changing that state.
/// Preserve the account → Organization → Workspace lock order so policy updates
/// serialize with Core admission under READ COMMITTED.
pub trait QuotaPolicy: Send + Sync + 'static {
    /// Check admission with the active creator's account locked.
    fn check_organization_creation<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _account_id: Uuid,
    ) -> AuthorityFuture<'a, ()> {
        Box::pin(std::future::ready(Ok(())))
    }

    /// Check a new Owner grant in an existing Organization with the target account
    /// and Organization already locked. An unchanged Owner role skips this check.
    /// A policy may record deployment-owned state needed for the grant on `db`,
    /// without acquiring earlier authority locks. Core commits or rolls back those
    /// writes together with the role change.
    ///
    /// Core clears `current` and `manage_url` from `AccountQuotaExceeded` when the
    /// caller is promoting another account; a self-directed change retains both fields.
    fn check_organization_owner<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _org_id: Uuid,
        _target_account_id: Uuid,
    ) -> AuthorityFuture<'a, ()> {
        Box::pin(std::future::ready(Ok(())))
    }

    /// Check write admission before any Workspace authority lock is taken.
    fn check_write_access<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _org: Uuid,
    ) -> AuthorityFuture<'a, ()> {
        Box::pin(std::future::ready(Ok(())))
    }

    /// Project Organization suspension in a read-only snapshot, without taking write locks.
    fn organization_suspended<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _org: Uuid,
    ) -> AuthorityFuture<'a, bool> {
        Box::pin(std::future::ready(Ok(false)))
    }

    /// Resolve automation policy for the selected Workspace in the admission transaction.
    fn automation_limits<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _scope: WorkspaceScope,
    ) -> AuthorityFuture<'a, AutomationLimits> {
        Box::pin(std::future::ready(Ok(AutomationLimits::default())))
    }

    /// Select the ownership scope shared by default fleet admission and Organization usage.
    fn fleet_quota_scope(&self) -> FleetQuotaScope {
        FleetQuotaScope::All
    }

    /// Return the quota-charged count for this prospective addition, or `None` when exempt.
    fn fleet_quota_count<'a>(
        &'a self,
        db: &'a mut PgConnection,
        org: Uuid,
        addition: FleetAddition,
    ) -> AuthorityFuture<'a, Option<i64>> {
        let scope = self.fleet_quota_scope();
        Box::pin(async move {
            let mode = match addition {
                FleetAddition::Machine { ownership_mode, .. }
                | FleetAddition::Agent { ownership_mode, .. } => ownership_mode,
            };
            if scope == FleetQuotaScope::CustomerOwned && mode == OwnershipMode::WorkspaceShared {
                return Ok(None);
            }
            let count = match addition {
                FleetAddition::Machine { .. } => active_machines(db, org, scope).await?,
                FleetAddition::Agent { .. } => active_agents(db, org, scope).await?,
            };
            Ok(Some(count))
        })
    }

    /// Check a prospective Agent name under the Workspace write lock.
    /// `name` is trimmed and Unicode case-folded. Exclude `agent_id` when checking
    /// for collisions; Core does not migrate or reject existing duplicate names.
    fn check_agent_name<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _scope: WorkspaceScope,
        _agent_id: Uuid,
        _mode: OwnershipMode,
        _name: &'a str,
    ) -> AuthorityFuture<'a, ()> {
        Box::pin(std::future::ready(Ok(())))
    }

    /// Resolve storage limits before taking Workspace locks.
    fn file_limits<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _org: Uuid,
    ) -> AuthorityFuture<'a, crate::files::FileLimits> {
        Box::pin(std::future::ready(Ok(crate::files::FileLimits::default())))
    }

    /// Resolve limits before any Workspace authority lock is taken.
    fn limits<'a>(
        &'a self,
        db: &'a mut PgConnection,
        org: Uuid,
    ) -> AuthorityFuture<'a, AuthorityLimits>;
}

impl QuotaPolicy for AuthorityLimits {
    fn limits<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _org: Uuid,
    ) -> AuthorityFuture<'a, AuthorityLimits> {
        Box::pin(std::future::ready(Ok(self.clone())))
    }
}

impl QuotaPolicy for AutomationLimits {
    fn limits<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _org: Uuid,
    ) -> AuthorityFuture<'a, AuthorityLimits> {
        Box::pin(std::future::ready(Ok(AuthorityLimits::default())))
    }

    fn automation_limits<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _scope: WorkspaceScope,
    ) -> AuthorityFuture<'a, AutomationLimits> {
        Box::pin(std::future::ready(Ok(*self)))
    }
}

/// In-transaction handoff for a downstream Organization extension.
pub trait OrganizationCreated: Send + Sync + 'static {
    /// Initialize extension-owned state through `db`. Failure aborts Organization creation.
    fn created<'a>(
        &'a self,
        db: &'a mut PgConnection,
        organization: Organization,
        creator_account_id: Uuid,
    ) -> AuthorityFuture<'a, ()>;
}

/// In-transaction handoff for a downstream Workspace extension.
pub trait WorkspaceDeleted: Send + Sync + 'static {
    /// Retire extension-owned state through `db`. Failure aborts Workspace deletion.
    fn deleted<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
    ) -> AuthorityFuture<'a, ()>;
}

/// The in-process Core service. Begin a READ COMMITTED transaction, call the service,
/// and commit only on success. Adapters must select this isolation explicitly, for example
/// with `pool.begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")`. After waiting for a
/// lock, the next statement must observe the previous writer's committed state.
#[derive(Clone)]
pub struct Authority {
    tenancy: TenancyMode,
    quota: Arc<dyn QuotaPolicy>,
    audit_retention_days: Option<u32>,
    pub(crate) usage: crate::usage::UsageReporter,
    created: Option<Arc<dyn OrganizationCreated>>,
    workspace_deleted: Option<Arc<dyn WorkspaceDeleted>>,
}

/// Organization fences acquired after account locks and before Workspace locks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum OrganizationWrite {
    Active,
    /// Fence changes to policy while allowing cleanup in suspended Organizations.
    Policy,
    Unfenced,
}

impl From<bool> for OrganizationWrite {
    fn from(active: bool) -> Self {
        if active { Self::Active } else { Self::Unfenced }
    }
}

impl OrganizationWrite {
    pub(crate) async fn lock(
        self,
        authority: &Authority,
        db: &mut PgConnection,
        org: Uuid,
    ) -> Result<()> {
        match self {
            Self::Active => authority.ensure_org_active(db, org).await,
            Self::Policy => authority.lock_org_shared(db, org).await,
            Self::Unfenced => Ok(()),
        }
    }
}

impl Authority {
    /// Build the Core authority with permissive OSS limits.
    #[must_use]
    pub fn new(tenancy: TenancyMode) -> Self {
        Self {
            tenancy,
            quota: Arc::new(AuthorityLimits::default()),
            audit_retention_days: None,
            usage: crate::usage::UsageReporter::default(),
            created: None,
            workspace_deleted: None,
        }
    }

    /// Select an Organization quota policy.
    #[must_use]
    pub fn with_quota_policy(mut self, quota: impl QuotaPolicy) -> Self {
        self.quota = Arc::new(quota);
        self
    }

    pub(crate) fn with_audit_retention(mut self, days: Option<u32>) -> Self {
        self.audit_retention_days = days;
        self
    }

    pub(crate) async fn organization_fleet_usage(
        &self,
        db: &mut PgConnection,
        org: Uuid,
    ) -> Result<ActiveOrganizationFleet> {
        Ok(active_organization_fleet(db, org, self.quota.fleet_quota_scope()).await?)
    }

    pub(crate) async fn usage_limits(
        &self,
        db: &mut PgConnection,
        org: Uuid,
    ) -> Result<AuthorityLimits> {
        let mut limits = self.limits(db, org).await?;
        limits.audit_retention_days = limits.audit_retention_days.or(self.audit_retention_days);
        if limits
            .audit_retention_days
            .is_some_and(|days| !crate::config::AUDIT_RETENTION_DAYS.contains(&days))
        {
            return Err(AuthorityError::Invalid(
                "Audit retention must be in 1..=36500 days",
            ));
        }
        Ok(limits)
    }

    /// Register the transactional lifecycle handoff.
    #[must_use]
    pub fn with_organization_created(mut self, hook: impl OrganizationCreated) -> Self {
        self.created = Some(Arc::new(hook));
        self
    }

    pub(crate) fn with_workspace_deleted(mut self, hook: impl WorkspaceDeleted) -> Self {
        self.workspace_deleted = Some(Arc::new(hook));
        self
    }

    /// Create an account after the identity adapter has verified ownership of its identity.
    ///
    /// # Errors
    /// Rejects invalid names, or database failure.
    pub async fn register_account(
        tx: &mut Transaction<'_, Postgres>,
        email: Option<&str>,
        display_name: &str,
    ) -> Result<Uuid> {
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO accounts (id, email, display_name) VALUES ($1, lower($2), $3)")
            .bind(id)
            .bind(email.map(name).transpose()?)
            .bind(name(display_name)?)
            .execute(&mut **tx)
            .await?;
        Ok(id)
    }

    /// Resolve the immutable single-Organization pin. `None` means first boot is pending.
    ///
    /// # Errors
    /// Fails in multi-Organization mode or on database error.
    pub async fn fixed_organization(
        &self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<Option<Organization>> {
        if self.tenancy != TenancyMode::SingleOrganization {
            return Err(AuthorityError::Tenancy);
        }
        Ok(sqlx::query_as("SELECT id AS organization_id, default_workspace_id FROM organizations WHERE kind = 'fixed'")
            .fetch_optional(&mut **tx).await?)
    }

    /// Initialize the deployment's one fixed Organization. Called only after first-boot admission.
    ///
    /// # Errors
    /// Rejects the wrong tenancy mode, a disabled creator, or a second initialization.
    pub async fn bootstrap_single(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        account: Uuid,
        organization_name: &str,
    ) -> Result<Organization> {
        self.bootstrap_single_with_workspace_name(tx, account, organization_name, None)
            .await
    }

    /// Initialize the deployment's fixed Organization with an optional name for its default Workspace.
    /// Omitting the name or passing a blank name uses the Organization name.
    ///
    /// # Errors
    /// Rejects invalid names, unauthorized creation, or database failure.
    pub async fn bootstrap_single_with_workspace_name(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        account: Uuid,
        organization_name: &str,
        workspace_name: Option<&str>,
    ) -> Result<Organization> {
        if self.tenancy != TenancyMode::SingleOrganization {
            return Err(AuthorityError::Tenancy);
        }
        lock_accounts(tx, &[account]).await?;
        active_account(tx, account).await?;
        // There is no Organization row to lock on first boot.
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(0x4f57_4c53_4f52_4731_i64)
            .execute(&mut **tx)
            .await?;
        if self.fixed_organization(tx).await?.is_some() {
            return Err(AuthorityError::AlreadyBootstrapped);
        }
        self.create(tx, account, organization_name, workspace_name, "fixed")
            .await
    }

    /// Create a team Organization and its default Workspace.
    ///
    /// # Errors
    /// Rejects the wrong tenancy mode or an inactive account.
    pub async fn create_organization(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        organization_name: &str,
    ) -> Result<Organization> {
        self.create_organization_with_workspace_name(tx, caller, organization_name, None)
            .await
    }

    /// Create a team Organization with an optional name for its default Workspace.
    /// Omitting the name or passing a blank name uses the Organization name.
    ///
    /// # Errors
    /// Rejects invalid names, unauthorized creation, or database failure.
    pub async fn create_organization_with_workspace_name(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        organization_name: &str,
        workspace_name: Option<&str>,
    ) -> Result<Organization> {
        if self.tenancy != TenancyMode::MultiOrganization {
            return Err(AuthorityError::Tenancy);
        }
        lock_accounts(tx, &[caller.account_id]).await?;
        active_account(tx, caller.account_id).await?;
        self.create(
            tx,
            caller.account_id,
            organization_name,
            workspace_name,
            "team",
        )
        .await
    }

    async fn create(
        &self,
        db: &mut PgConnection,
        account: Uuid,
        organization_name: &str,
        workspace_name: Option<&str>,
        kind: &str,
    ) -> Result<Organization> {
        let scope = WorkspaceScope {
            organization_id: Uuid::new_v4(),
            workspace_id: Uuid::new_v4(),
        };
        self.quota.check_organization_creation(db, account).await?;
        let organization_name = name(organization_name)?;
        if organization_name.contains('\0') {
            return Err(AuthorityError::Invalid("invalid organization name"));
        }
        let workspace_name = match workspace_name
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            Some(value) => {
                let value = name(value)?;
                if value.chars().count() > 128 || value.contains('\0') {
                    return Err(AuthorityError::Invalid("invalid initial workspace name"));
                }
                value
            }
            None => organization_name,
        };
        sqlx::query("INSERT INTO organizations (id, kind, name, default_workspace_id) VALUES ($1, $2, $3, $4)")
            .bind(scope.organization_id).bind(kind).bind(organization_name)
            .bind(scope.workspace_id)
            .execute(&mut *db).await?;
        sqlx::query("INSERT INTO organization_file_usage (organization_id) VALUES ($1)")
            .bind(scope.organization_id)
            .execute(&mut *db)
            .await?;
        let organization = Organization {
            organization_id: scope.organization_id,
            default_workspace_id: scope.workspace_id,
        };
        // Wrappers can install their policy state before the first seat and Workspace are admitted.
        if let Some(hook) = &self.created {
            hook.created(db, organization, account).await?;
        }
        let limits = self.write_limits(db, scope.organization_id).await?;
        check_seat(db, scope.organization_id, &limits).await?;
        check_workspace_limit(db, scope.organization_id, &limits).await?;
        membership::put_org_member(db, scope.organization_id, account, OrgRole::Owner).await?;
        create_workspace_rows(db, scope, workspace_name, DefaultAccess::Write, account).await?;
        audit(
            db,
            InviteScope::Organization(scope.organization_id),
            AuthorizedHuman::organization(account, OrgRole::Owner),
            scope.organization_id,
            AuditOutcome::OrganizationCreated,
        )
        .await?;
        Ok(organization)
    }

    /// Add a Workspace with a built-in default Group and an initial human administrator.
    ///
    /// # Errors
    /// Rejects insufficient authority, suspension, invalid input, or a Workspace limit.
    pub async fn create_workspace(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        org: Uuid,
        workspace_name: &str,
        default_access: DefaultAccess,
    ) -> Result<WorkspaceScope> {
        let workspace_name = name(workspace_name)?;
        lock_accounts(tx, &[caller.account_id]).await?;
        self.lock_org_exclusive(tx, org).await?;
        let actor = self
            .authorizer()
            .organization(tx, caller, org, OrgAction::ManageWorkspaces)
            .await?;
        let limits = self.write_limits(tx, org).await?;
        check_workspace_limit(tx, org, &limits).await?;
        let scope = WorkspaceScope {
            organization_id: org,
            workspace_id: Uuid::new_v4(),
        };
        create_workspace_rows(tx, scope, workspace_name, default_access, caller.account_id).await?;
        fleet::inherit_cloud_machines(tx, scope).await?;
        audit(
            tx,
            InviteScope::Organization(org),
            actor,
            scope.workspace_id,
            AuditOutcome::WorkspaceCreated,
        )
        .await?;
        Ok(scope)
    }

    /// The central evaluator, bound to this deployment's tenancy.
    #[must_use]
    pub const fn authorizer(&self) -> Authorizer {
        Authorizer::new(self.tenancy)
    }

    /// Fence an Organization-wide extension write in the caller's transaction.
    /// Takes account locks in ascending UUID order, then the exclusive Organization
    /// lock for this deployment's tenancy. Supply every account the operation needs
    /// to lock (including the session actor, affected accounts, and relevant owners)
    /// before acquiring any authority locks. Do not add account locks afterward.
    /// Reacquiring a supplied account lock in the same transaction is safe.
    ///
    /// The fence does not authorize the operation or validate account state. Check
    /// session, scope, and effective authority on this same transaction after locking.
    ///
    /// # Errors
    /// Returns an error on database failure or if the Organization does not exist in
    /// this tenancy. Roll back the transaction on error.
    pub async fn fence_organization_write(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        org: Uuid,
        accounts: &[Uuid],
    ) -> Result<()> {
        lock_accounts(tx, accounts).await?;
        self.lock_org_exclusive(tx, org).await
    }

    /// Fence organization-wide mutations and quota counters. Never upgrade a shared fence.
    pub(crate) async fn lock_org_exclusive(&self, db: &mut PgConnection, org: Uuid) -> Result<()> {
        self.organization_fence(
            db,
            org,
            "SELECT id FROM organizations WHERE id = $1 AND (kind = 'fixed') = $2 FOR UPDATE",
        )
        .await
    }

    /// Share the suspension fence across different Workspace and Personal writers.
    pub(crate) async fn ensure_org_active(&self, db: &mut PgConnection, org: Uuid) -> Result<()> {
        self.lock_org_shared(db, org).await?;
        self.check_write_access(db, org).await
    }

    pub(crate) async fn lock_org_shared(&self, db: &mut PgConnection, org: Uuid) -> Result<()> {
        self.organization_fence(
            db,
            org,
            "SELECT id FROM organizations WHERE id = $1 AND (kind = 'fixed') = $2 FOR SHARE",
        )
        .await
    }

    /// A busy result aborts the transaction; the caller rolls it back before continuing.
    pub(crate) async fn try_lock_org_shared(
        &self,
        db: &mut PgConnection,
        org: Uuid,
    ) -> Result<bool> {
        match self.organization_fence(db, org, "SELECT id FROM organizations WHERE id = $1 AND (kind = 'fixed') = $2 FOR SHARE NOWAIT").await {
            Ok(()) => Ok(true),
            Err(AuthorityError::Database(error)) if lock_busy(&error) => Ok(false),
            Err(error) => Err(error),
        }
    }

    async fn organization_fence(
        &self,
        db: &mut PgConnection,
        org: Uuid,
        sql: &'static str,
    ) -> Result<()> {
        sqlx::query_scalar::<_, Uuid>(sql)
            .bind(org)
            .bind(self.tenancy == TenancyMode::SingleOrganization)
            .fetch_optional(db)
            .await?
            .ok_or(AuthorityError::Denied)?;
        Ok(())
    }

    pub(crate) async fn admit_local_member(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        org: Uuid,
        account: Uuid,
    ) -> Result<()> {
        lock_accounts(tx, &[account]).await?;
        self.lock_org_exclusive(tx, org).await?;
        let limits = self.write_limits(tx, org).await?;
        check_seat(tx, org, &limits).await?;
        put_org_member(tx, org, account, OrgRole::Member).await
    }

    pub(crate) async fn check_write_access(&self, db: &mut PgConnection, org: Uuid) -> Result<()> {
        self.quota.check_write_access(db, org).await
    }

    pub(crate) async fn organization_suspended(
        &self,
        db: &mut PgConnection,
        org: Uuid,
    ) -> Result<bool> {
        self.quota.organization_suspended(db, org).await
    }

    /// Resolve the selected Workspace's effective automation policy.
    ///
    /// # Errors
    /// Returns an error from the configured policy provider.
    pub async fn automation_limits(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
    ) -> Result<AutomationLimits> {
        self.quota.automation_limits(db, scope).await
    }

    /// Resolve the replay retention on the active transaction before locking any Workspace.
    ///
    /// # Errors
    /// Returns a policy error or rejects a nonpositive retention window.
    pub async fn workspace_replay_ttl(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
    ) -> Result<time::Duration> {
        let ttl = time::Duration::days(i64::from(
            self.limits(db, scope.organization_id)
                .await?
                .replay_retention_days,
        ));
        if ttl < time::Duration::microseconds(1) {
            return Err(AuthorityError::Invalid(
                "Workspace replay TTL must be positive",
            ));
        }
        Ok(ttl)
    }

    pub(crate) async fn file_limits(
        &self,
        db: &mut PgConnection,
        org: Uuid,
    ) -> Result<crate::files::FileLimits> {
        self.quota.file_limits(db, org).await
    }

    pub(crate) async fn limits(&self, db: &mut PgConnection, org: Uuid) -> Result<AuthorityLimits> {
        self.quota.limits(db, org).await
    }

    pub(crate) async fn check_agent_name(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        agent_id: Uuid,
        mode: OwnershipMode,
        name: &str,
    ) -> Result<()> {
        let folded = unicase::UniCase::new(name.trim()).to_folded_case();
        self.quota
            .check_agent_name(db, scope, agent_id, mode, &folded)
            .await
    }

    pub(crate) async fn check_fleet_addition(
        &self,
        db: &mut PgConnection,
        org: Uuid,
        addition: FleetAddition,
    ) -> Result<()> {
        self.check_write_access(db, org).await?;
        let limits = self.limits(db, org).await?;
        let (limit, metric) = match addition {
            FleetAddition::Machine { .. } => (limits.max_machines, "max_machines"),
            FleetAddition::Agent { .. } => (limits.max_agents, "max_agents"),
        };
        if let Some(limit) = limit
            && let Some(current) = self.quota.fleet_quota_count(db, org, addition).await?
            && current >= limit
        {
            return Err(limits.rejection(org, metric, limit, None));
        }
        Ok(())
    }

    pub(crate) async fn check_organization_owner(
        &self,
        db: &mut PgConnection,
        org: Uuid,
        account: Uuid,
    ) -> Result<()> {
        self.quota.check_organization_owner(db, org, account).await
    }

    async fn write_limits(&self, db: &mut PgConnection, org: Uuid) -> Result<AuthorityLimits> {
        self.quota.check_write_access(db, org).await?;
        self.quota.limits(db, org).await
    }
}

fn name(input: &str) -> Result<&str> {
    let input = input.trim();
    if input.is_empty() {
        return Err(AuthorityError::Invalid("empty name"));
    }
    Ok(input)
}

pub(crate) async fn active_account(db: &mut PgConnection, account: Uuid) -> Result<()> {
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = $1 AND status = 'active')",
    )
    .bind(account)
    .fetch_one(db)
    .await?;
    if !active {
        return Err(AuthorityError::Denied);
    }
    Ok(())
}

pub(crate) fn lock_busy(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .as_deref()
        == Some("55P03")
}

pub(crate) async fn lock_accounts(db: &mut PgConnection, accounts: &[Uuid]) -> sqlx::Result<()> {
    // Serialize authority changes without blocking FK checks against immutable account IDs.
    sqlx::query("SELECT id FROM accounts WHERE id = ANY($1) ORDER BY id FOR NO KEY UPDATE")
        .bind(accounts)
        .execute(db)
        .await?;
    Ok(())
}

/// A busy result aborts the transaction; the caller rolls it back before continuing.
pub(crate) async fn try_lock_accounts(
    db: &mut PgConnection,
    accounts: &[Uuid],
) -> sqlx::Result<bool> {
    match sqlx::query(
        "SELECT id FROM accounts WHERE id = ANY($1) ORDER BY id FOR NO KEY UPDATE NOWAIT",
    )
    .bind(accounts)
    .execute(db)
    .await
    {
        Ok(_) => Ok(true),
        Err(error) if lock_busy(&error) => Ok(false),
        Err(error) => Err(error),
    }
}

pub(crate) async fn lock_personal_member(
    db: &mut PgConnection,
    org: Uuid,
    account: Uuid,
) -> Result<()> {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT account_id FROM organization_members WHERE (organization_id, account_id) = ($1, $2) AND active FOR NO KEY UPDATE",
    )
    .bind(org)
    .bind(account)
    .fetch_optional(db)
    .await?
    .ok_or(AuthorityError::Denied)?;
    Ok(())
}

/// System maintenance follows all persisted scopes and has no caller tenancy to validate.
pub(crate) async fn try_lock_maintenance_org(
    db: &mut PgConnection,
    org: Uuid,
) -> sqlx::Result<bool> {
    match sqlx::query_scalar::<_, Uuid>("SELECT id FROM organizations WHERE id=$1 FOR SHARE NOWAIT")
        .bind(org)
        .fetch_optional(db)
        .await
    {
        Ok(row) => Ok(row.is_some()),
        Err(error) if lock_busy(&error) => Ok(false),
        Err(error) => Err(error),
    }
}

pub(crate) async fn lock_workspace(db: &mut PgConnection, scope: WorkspaceScope) -> Result<()> {
    workspace_fence(
        db,
        scope,
        "SELECT id FROM workspaces WHERE (organization_id, id) = ($1, $2) FOR UPDATE",
    )
    .await
}

pub(crate) async fn lock_workspace_set(
    db: &mut PgConnection,
    org: Uuid,
    ids: &[Uuid],
) -> Result<()> {
    let locked: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM workspaces
        WHERE organization_id=$1 AND id=ANY($2) ORDER BY id FOR UPDATE",
    )
    .bind(org)
    .bind(ids)
    .fetch_all(db)
    .await?;
    if locked.len() != ids.len() {
        return Err(AuthorityError::Denied);
    }
    Ok(())
}

/// Stabilize Workspace admission for Personal Context without serializing its writers.
pub(crate) async fn share_workspace_admission(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<()> {
    workspace_fence(
        db,
        scope,
        "SELECT id FROM workspaces WHERE (organization_id, id) = ($1, $2) FOR SHARE",
    )
    .await
}

/// Do not wait on a busy Workspace. Roll the transaction back on a busy result.
pub(crate) async fn try_lock_workspace(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<bool> {
    match workspace_fence(
        db,
        scope,
        "SELECT id FROM workspaces WHERE (organization_id, id) = ($1, $2) FOR UPDATE NOWAIT",
    )
    .await
    {
        Ok(()) => Ok(true),
        Err(AuthorityError::Database(error)) if lock_busy(&error) => Ok(false),
        Err(error) => Err(error),
    }
}

async fn workspace_fence(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    sql: &'static str,
) -> Result<()> {
    sqlx::query_scalar::<_, Uuid>(sql)
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .fetch_optional(db)
        .await?
        .ok_or(AuthorityError::Denied)?;
    Ok(())
}

/// Resource predicate after Workspace Read admission. The supplied columns belong to the row
/// being authorized. Downstream domain owners add their current resource ACLs here.
pub(crate) fn visible_workspace_resource(
    kind: &str,
    id: &str,
    caller_id: &str,
    caller_kind: &str,
) -> String {
    let channel_read = crate::channels::read_sql("ch", caller_id, caller_kind);
    let automation_anchor = |table: &str, anchor_kind: &str| {
        let joins = crate::automation::CARD_BOARD_JOINS;
        let visible = crate::automation::CARD_BOARD_VISIBLE;
        format!(
            "({kind} = '{anchor_kind}' AND EXISTS (SELECT 1 FROM {table} r {joins}
         WHERE (r.organization_id,r.workspace_id,r.id)=($1,$2,{id}) AND {visible}))"
        )
    };
    let schedule = automation_anchor("schedules", "schedule");
    let schedule_run = automation_anchor("schedule_runs", "schedule_run");
    let trigger_run = automation_anchor("trigger_runs", "trigger_run");
    format!(
        "(({kind} = 'workspace' AND {id} = $2) OR
        ({kind} = 'space_file' AND EXISTS (SELECT 1 FROM space_paths f
         WHERE (f.organization_id, f.workspace_id, f.path_id) = ($1, $2, {id}))) OR
        ({kind} = 'board' AND EXISTS (SELECT 1 FROM boards b
         WHERE (b.organization_id, b.workspace_id, b.id) = ($1, $2, {id}))) OR
        ({kind} = 'card' AND EXISTS (SELECT 1 FROM cards c JOIN boards b
         ON (b.organization_id, b.workspace_id, b.id) = (c.organization_id, c.workspace_id, c.board_id)
         WHERE (c.organization_id, c.workspace_id, c.id) = ($1, $2, {id}))) OR
        ({kind} = 'comment' AND EXISTS (SELECT 1 FROM card_comments m JOIN cards c
         ON (c.organization_id, c.workspace_id, c.id) = (m.organization_id, m.workspace_id, m.card_id)
         JOIN boards b ON (b.organization_id, b.workspace_id, b.id) = (c.organization_id, c.workspace_id, c.board_id)
         WHERE (m.organization_id, m.workspace_id, m.id) = ($1, $2, {id}))) OR
        {schedule} OR {schedule_run} OR {trigger_run} OR
        ({kind} = 'event_trigger' AND EXISTS (SELECT 1 FROM event_triggers t
         LEFT JOIN boards b ON (b.organization_id,b.workspace_id,b.id)=(t.organization_id,t.workspace_id,t.board_id)
         LEFT JOIN columns c ON (c.organization_id,c.workspace_id,c.board_id,c.id)=
             (t.organization_id,t.workspace_id,t.board_id,t.to_column_id)
         WHERE (t.organization_id,t.workspace_id,t.id)=($1,$2,{id})
           AND (t.board_id IS NULL OR (b.id IS NOT NULL AND b.archived_at IS NULL))
           AND (t.to_column_id IS NULL OR (c.id IS NOT NULL AND c.archived_at IS NULL)))) OR
        ({kind} = 'channel' AND EXISTS (SELECT 1 FROM channels ch
         WHERE (ch.organization_id, ch.workspace_id, ch.id) = ($1, $2, {id}) AND {channel_read})) OR
        ({kind} = 'channel_message' AND EXISTS (SELECT 1 FROM channel_messages m JOIN channels ch
         ON (ch.organization_id, ch.workspace_id, ch.id) = (m.organization_id, m.workspace_id, m.channel_id)
         WHERE (m.organization_id, m.workspace_id, m.id) = ($1, $2, {id}) AND {channel_read})))"
    )
}

/// Read active Organization fleet counts in the given quota scope. Call on the
/// caller's snapshot when these counts must agree with other usage projections.
///
/// # Errors
/// Returns a database error if either count cannot be read.
pub async fn active_organization_fleet(
    db: &mut PgConnection,
    org: Uuid,
    scope: FleetQuotaScope,
) -> std::result::Result<ActiveOrganizationFleet, sqlx::Error> {
    Ok(ActiveOrganizationFleet {
        machines: active_machines(db, org, scope).await?,
        agents: active_agents(db, org, scope).await?,
    })
}

async fn active_machines(
    db: &mut PgConnection,
    org: Uuid,
    scope: FleetQuotaScope,
) -> std::result::Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM machines m
        WHERE m.organization_id = $1 AND m.retired_at IS NULL
          AND ($2 OR m.ownership_mode <> 'workspace_shared')
          AND (EXISTS (SELECT 1 FROM machine_credentials c
        WHERE (c.organization_id, c.machine_id, c.credential_version) = (m.organization_id, m.id, m.credential_version)
        AND c.revoked_at IS NULL) OR EXISTS (SELECT 1 FROM cloud_service_connections c
        WHERE (c.organization_id,c.machine_id)=(m.organization_id,m.id) AND c.disconnected_at IS NULL)
        OR (m.ownership_mode='workspace_shared' AND EXISTS (SELECT 1 FROM workspace_machines wm
        JOIN workspaces w ON (w.organization_id,w.id)=(wm.organization_id,wm.workspace_id)
        WHERE (wm.organization_id,wm.workspace_id,wm.machine_id)=(m.organization_id,m.shared_workspace_id,m.id)
          AND wm.detached_at IS NULL AND w.status <> 'deleted')))")
        .bind(org).bind(scope == FleetQuotaScope::All).fetch_one(db).await
}

async fn active_agents(
    db: &mut PgConnection,
    org: Uuid,
    scope: FleetQuotaScope,
) -> std::result::Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT count(*) FROM agents a JOIN workspaces w
        ON (w.organization_id, w.id) = (a.organization_id, a.workspace_id)
        WHERE a.organization_id = $1 AND a.removed_at IS NULL AND a.disabled_at IS NULL
          AND ($2 OR a.ownership_mode <> 'workspace_shared') AND w.status <> 'deleted'",
    )
    .bind(org)
    .bind(scope == FleetQuotaScope::All)
    .fetch_one(db)
    .await
}

async fn check_seat(db: &mut PgConnection, org: Uuid, limits: &AuthorityLimits) -> Result<()> {
    if let Some(limit) = limits.billable_seats {
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM organization_members WHERE organization_id = $1 AND active AND role <> 'viewer'")
            .bind(org).fetch_one(db).await?;
        if count >= limit {
            return Err(limits.rejection(org, "billable_seats", limit, None));
        }
    }
    Ok(())
}

async fn check_workspace_limit(
    db: &mut PgConnection,
    org: Uuid,
    limits: &AuthorityLimits,
) -> Result<()> {
    if let Some(limit) = limits.workspaces {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM workspaces WHERE organization_id = $1 AND status <> 'deleted'",
        )
        .bind(org)
        .fetch_one(db)
        .await?;
        if count >= limit {
            return Err(limits.rejection(org, "workspaces", limit, None));
        }
    }
    Ok(())
}

async fn create_workspace_rows(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    workspace_name: &str,
    default_access: DefaultAccess,
    account: Uuid,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO workspaces (organization_id, id, name, default_access) VALUES ($1, $2, $3, $4)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(workspace_name)
    .bind(default_access)
    .execute(&mut *db)
    .await?;
    sqlx::query("INSERT INTO workspace_usage (organization_id, workspace_id) VALUES ($1, $2)")
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .execute(&mut *db)
        .await?;
    crate::channels::provision_general(db, scope).await?;
    crate::events::ensure_head(db, scope).await?;
    sqlx::query("INSERT INTO groups (organization_id, workspace_id, id, name) VALUES ($1, $2, $3, 'default')")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(Uuid::new_v4())
        .execute(&mut *db).await?;
    membership::put_workspace_member(db, scope, account, WorkspaceRole::Admin).await?;
    Ok(())
}
