use owlspace_types::TenancyMode;
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use super::{
    AuthorityError, DefaultAccess, HumanCaller, OrgRole, Result, StepUp, WorkspaceRole,
    WorkspaceScope, lock_accounts, lock_workspace,
};

// Human and delegated admission use the same Workspace facts and evaluator.
macro_rules! workspace_authority_sql {
    ($account:literal, $fixed:literal) => { workspace_authority_sql!($account, $fixed, "$2") };
    ($account:literal, $fixed:literal, $workspace:literal) => { workspace_authority_sql!($account, $fixed, $workspace, "$1") };
    ($account:literal, $fixed:literal, $workspace:literal, $organization:literal) => {
        concat!("SELECT p.id AS principal_id, CASE WHEN p.id IS NOT NULL THEN m.role END AS workspace_role, om.role AS org_role, w.status = 'active' AS active, w.default_access
             FROM workspaces w
             JOIN organizations o ON o.id = w.organization_id
             JOIN organization_members om ON om.organization_id = o.id AND om.account_id = ", $account, "
             JOIN accounts a ON a.id = om.account_id
             LEFT JOIN members m ON (m.organization_id, m.workspace_id, m.account_id) = (w.organization_id, w.id, a.id) AND m.active
             LEFT JOIN principals p ON (p.organization_id, p.workspace_id, p.member_id) = (m.organization_id, m.workspace_id, m.id) AND p.kind = 'member'
             WHERE w.organization_id = ", $organization, " AND w.id = ", $workspace, " AND w.status <> 'deleted'
               AND (o.kind = 'fixed') = ", $fixed, " AND om.active AND a.status = 'active'")
    };
}
pub(crate) use workspace_authority_sql;

/// Actions in the Organization permission plane.
#[derive(Clone, Copy, Debug)]
pub enum OrgAction {
    Discover,
    IssueEnrollment,
    RedeemEnrollment,
    ReadUsage,
    ManageWorkspaces,
    DeleteWorkspace,
    ChangeMembership,
    ChangeOwner,
    MintInvite(WorkspaceRole),
    RevokeInvite,
}

/// Workspace authority. Resource-specific actions can refine data admission as targets land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceAction {
    Discover,
    Read,
    Write,
    FileRead,
    FileWrite,
    AutomationWrite,
    FleetCleanup,
    ManageMembers,
    ManagePolicy,
    MintInvite(WorkspaceRole),
    RevokeInvite,
}

/// Select an explicit Agent or resolve the default on the same Workspace binding.
#[derive(Clone, Copy, Debug)]
pub struct DispatchAction {
    pub machine_id: Uuid,
    pub agent_id: Option<Uuid>,
}

/// Live human authority returned by the central evaluator for this transaction.
#[derive(Clone, Copy, Debug)]
pub struct AuthorizedHuman {
    pub account_id: Uuid,
    pub principal_id: Option<Uuid>,
    pub organization_role: OrgRole,
}

impl AuthorizedHuman {
    pub(super) const fn organization(account_id: Uuid, role: OrgRole) -> Self {
        Self {
            account_id,
            principal_id: None,
            organization_role: role,
        }
    }
}

/// Evaluates live scoped authority on the transaction that owns the operation.
/// Use a READ COMMITTED transaction. Mutations must recheck under their governing
/// account and scope locks before applying any changes.
#[derive(Clone, Copy)]
pub struct Authorizer {
    tenancy: TenancyMode,
}

impl Authorizer {
    pub(super) const fn new(tenancy: TenancyMode) -> Self {
        Self { tenancy }
    }

    /// Check an Organization action on the caller's active transaction.
    ///
    /// # Errors
    /// Rejects inactive, mismatched, or insufficient authority, missing step-up, and SQL errors.
    pub async fn organization(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        org: Uuid,
        action: OrgAction,
    ) -> Result<AuthorizedHuman> {
        let role = self.org_role(tx, caller.account_id, org).await?;
        let (minimum, step_up) = match action {
            OrgAction::Discover => (OrgRole::Viewer, false),
            OrgAction::IssueEnrollment => (OrgRole::Member, true),
            OrgAction::RedeemEnrollment => (OrgRole::Member, false),
            OrgAction::DeleteWorkspace => (OrgRole::Admin, true),
            OrgAction::ChangeOwner => (OrgRole::Owner, true),
            OrgAction::MintInvite(WorkspaceRole::Admin) => (OrgRole::Owner, false),
            OrgAction::ReadUsage
            | OrgAction::ManageWorkspaces
            | OrgAction::MintInvite(_)
            | OrgAction::ChangeMembership
            | OrgAction::RevokeInvite => (OrgRole::Admin, false),
        };
        if role < minimum {
            return Err(AuthorityError::Denied);
        }
        if step_up {
            require_step_up(caller)?;
        }
        Ok(AuthorizedHuman::organization(caller.account_id, role))
    }

    /// Check a human Workspace action on the caller's active transaction.
    ///
    /// # Errors
    /// Rejects inactive, mismatched, or insufficient authority, missing step-up, and SQL errors.
    pub async fn workspace(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        action: WorkspaceAction,
    ) -> Result<AuthorizedHuman> {
        self.workspace_admission(tx, caller, scope)
            .await?
            .authorize(caller.account_id, action)
    }

    pub(crate) async fn workspace_admission(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
    ) -> Result<WorkspaceAdmission> {
        // Resolve the active human, optional local principal, and explicit membership in one snapshot.
        sqlx::query_as(workspace_authority_sql!("$3", "$4"))
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(caller.account_id)
            .bind(self.tenancy == TenancyMode::SingleOrganization)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or(AuthorityError::Denied)
    }

    /// Admission for a durable reminder in an already scoped Workspace transaction.
    /// A source mutation has admitted the Workspace; a background worker supplies deployment tenancy.
    pub(crate) async fn notification_admission(
        db: &mut PgConnection,
        account: Uuid,
        scope: WorkspaceScope,
        deployment: Option<Self>,
    ) -> Result<WorkspaceAdmission> {
        sqlx::query_as(workspace_authority_sql!(
            "$3",
            "COALESCE($4, (o.kind = 'fixed'))"
        ))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(account)
        .bind(deployment.map(|auth| auth.tenancy == TenancyMode::SingleOrganization))
        .fetch_optional(db)
        .await?
        .ok_or(AuthorityError::Denied)
    }

    /// Lock the caller, target owner, and Workspace, then resolve an authorized dispatch target.
    /// Delivery and claim also check the selected Agent's purpose and operation fences.
    /// # Errors
    /// Rejects missing grants, inactive bindings and Agents, or insufficient authority.
    pub async fn dispatch(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        action: DispatchAction,
    ) -> Result<Uuid> {
        let owner = dispatch_target_owner(tx, scope, action.machine_id).await?;
        lock_accounts(tx, &[caller.account_id, owner]).await?;
        lock_workspace(tx, scope).await?;
        self.dispatch_locked(tx, caller, scope, action).await
    }

    // The requesting and target owner accounts and the Workspace are locked by the caller.
    pub(crate) async fn dispatch_locked(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        action: DispatchAction,
    ) -> Result<Uuid> {
        Ok(self
            .dispatch_target_locked(tx, caller, scope, action)
            .await?
            .id)
    }

    pub(crate) async fn dispatch_target_locked(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        action: DispatchAction,
    ) -> Result<DispatchTarget> {
        let actor = self
            .workspace(tx, caller, scope, WorkspaceAction::Write)
            .await?;
        self.check_dispatch_group(tx, scope, actor.principal_id, action.machine_id)
            .await?;
        let target: DispatchTarget = sqlx::query_as("SELECT a.id, a.owner_account_id, a.permissions FROM workspace_machines b
            JOIN agents a ON (a.organization_id, a.workspace_id, a.machine_id, a.id) =
                (b.organization_id, b.workspace_id, b.machine_id, COALESCE($4, b.default_agent_id))
            WHERE (b.organization_id, b.workspace_id, b.machine_id) = ($1, $2, $3)
              AND b.detached_at IS NULL AND a.removed_at IS NULL
              AND EXISTS (SELECT 1 FROM agent_credentials c WHERE
                  (c.organization_id, c.workspace_id, c.agent_id, c.credential_version) = (a.organization_id, a.workspace_id, a.id, a.credential_version)
                  AND c.revoked_at IS NULL)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(action.machine_id).bind(action.agent_id)
            .fetch_optional(&mut **tx).await?.ok_or(AuthorityError::Denied)?;
        self.agent_owner(tx, scope, target.owner_account_id, WorkspaceAction::Write)
            .await?;
        Ok(target)
    }

    // Agent authority is capped by the same live Workspace policy as its human owner.
    // A local Member principal is optional; Organization viewers can never own Agents.
    pub(crate) async fn agent_owner(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        owner: Uuid,
        action: WorkspaceAction,
    ) -> Result<AuthorizedHuman> {
        let caller = HumanCaller {
            account_id: owner,
            step_up: StepUp::Absent,
        };
        let owner = self.workspace(tx, caller, scope, action).await?;
        if owner.organization_role < OrgRole::Member {
            return Err(AuthorityError::Denied);
        }
        Ok(owner)
    }

    pub(crate) async fn check_dispatch_group(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        principal: Option<Uuid>,
        machine: Uuid,
    ) -> Result<()> {
        if !group_machine_grant(tx, scope, principal, machine).await? {
            return Err(AuthorityError::Denied);
        }
        Ok(())
    }

    pub(crate) const fn single_organization(self) -> bool {
        matches!(self.tenancy, TenancyMode::SingleOrganization)
    }

    async fn org_role(&self, db: &mut PgConnection, account: Uuid, org: Uuid) -> Result<OrgRole> {
        sqlx::query_scalar(
            "SELECT om.role FROM organization_members om
             JOIN accounts a ON a.id = om.account_id
             JOIN organizations o ON o.id = om.organization_id
             WHERE om.organization_id = $1 AND om.account_id = $2 AND om.active AND a.status = 'active'
               AND (o.kind = 'fixed') = $3",
        ).bind(org).bind(account).bind(self.tenancy == TenancyMode::SingleOrganization)
            .fetch_optional(db).await?.ok_or(AuthorityError::Denied)
    }
}

#[derive(sqlx::FromRow)]
pub(crate) struct DispatchTarget {
    pub id: Uuid,
    owner_account_id: Uuid,
    pub permissions: Vec<String>,
}

#[derive(Clone, Copy, sqlx::FromRow)]
pub(crate) struct WorkspaceAdmission {
    pub principal_id: Option<Uuid>,
    pub workspace_role: Option<WorkspaceRole>,
    pub org_role: OrgRole,
    pub active: bool,
    pub default_access: DefaultAccess,
}

impl WorkspaceAdmission {
    pub(crate) fn administrator(self) -> bool {
        self.org_role >= OrgRole::Admin
            || (self.org_role != OrgRole::Viewer
                && self.workspace_role == Some(WorkspaceRole::Admin))
    }

    pub(crate) fn viewer(self) -> bool {
        !self.administrator()
            && (self.org_role == OrgRole::Viewer
                || self.workspace_role == Some(WorkspaceRole::Viewer))
    }

    pub(crate) fn authorize(
        self,
        account_id: Uuid,
        action: WorkspaceAction,
    ) -> Result<AuthorizedHuman> {
        let Self {
            principal_id,
            workspace_role: role,
            org_role,
            active,
            default_access: baseline,
        } = self;
        if !active
            && matches!(
                action,
                WorkspaceAction::Write
                    | WorkspaceAction::FileWrite
                    | WorkspaceAction::AutomationWrite
                    | WorkspaceAction::MintInvite(_)
            )
        {
            return Err(AuthorityError::Denied);
        }
        if !self.administrator() {
            let local = match role {
                None => DefaultAccess::None,
                Some(WorkspaceRole::Viewer) => DefaultAccess::Read,
                Some(WorkspaceRole::Member | WorkspaceRole::Admin) => DefaultAccess::Write,
            };
            let effective = baseline.max(local);
            let effective = if self.viewer() {
                effective.min(DefaultAccess::Read)
            } else {
                effective
            };
            match action {
                WorkspaceAction::Discover | WorkspaceAction::Read | WorkspaceAction::FileRead
                    if effective >= DefaultAccess::Read => {}
                WorkspaceAction::Write
                | WorkspaceAction::FileWrite
                | WorkspaceAction::AutomationWrite
                | WorkspaceAction::FleetCleanup
                    if effective == DefaultAccess::Write => {}
                _ => return Err(AuthorityError::Denied),
            }
        }
        Ok(AuthorizedHuman {
            account_id,
            principal_id,
            organization_role: org_role,
        })
    }
}

pub(crate) async fn dispatch_target_owner(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    machine: Uuid,
) -> Result<Uuid> {
    sqlx::query_scalar(
        "SELECT owner_account_id FROM machines WHERE (organization_id, id) = ($1, $2)",
    )
    .bind(scope.organization_id)
    .bind(machine)
    .fetch_optional(db)
    .await?
    .ok_or(AuthorityError::Denied)
}

pub(crate) async fn group_machine_grant(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    principal: Option<Uuid>,
    machine: Uuid,
) -> Result<bool> {
    // Explicit Members and Agents follow their recorded Group membership. Humans with
    // baseline access only use the default Group when the Workspace is open.
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM group_machines gm
        JOIN groups g ON (g.organization_id, g.workspace_id, g.id) = (gm.organization_id, gm.workspace_id, gm.group_id)
        JOIN workspaces w ON (w.organization_id, w.id) = (gm.organization_id, gm.workspace_id)
        JOIN workspace_machines b ON (b.organization_id, b.workspace_id, b.machine_id) = (gm.organization_id, gm.workspace_id, gm.machine_id)
        LEFT JOIN group_principals gp ON (gp.organization_id, gp.workspace_id, gp.group_id, gp.principal_id) =
            (gm.organization_id, gm.workspace_id, gm.group_id, $4)
        WHERE (gm.organization_id, gm.workspace_id, gm.machine_id) = ($1, $2, $3) AND b.detached_at IS NULL
          AND ((gp.principal_id IS NOT NULL AND (NOT gm.automatic OR w.default_access = 'write'))
            OR ($4::uuid IS NULL AND w.default_access = 'write' AND g.name = 'default')))")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(machine).bind(principal).fetch_one(db).await?)
}

fn require_step_up(caller: HumanCaller) -> Result<()> {
    if caller.step_up != StepUp::Fresh {
        return Err(AuthorityError::StepUpRequired);
    }
    Ok(())
}
