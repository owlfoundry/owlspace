use std::collections::{HashMap, HashSet};

use owlspace_types::TenancyMode;
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use super::{
    AuthorityError, DefaultAccess, HumanCaller, OrgRole, Result, WorkspaceRole, WorkspaceScope,
    lock_accounts, lock_workspace,
};

// Human and delegated admission use the same Workspace facts and evaluator.
macro_rules! workspace_authority_sql {
    ($account:literal, $fixed:literal) => { workspace_authority_sql!($account, $fixed, "$2") };
    ($account:literal, $fixed:literal, $workspace:literal) => { workspace_authority_sql!($account, $fixed, $workspace, "$1") };
    ($account:literal, $fixed:literal, $workspace:literal, $organization:literal) => {
        workspace_authority_sql!(@select $account, $fixed, "", " AND w.organization_id = ", $organization, " AND w.id = ", $workspace)
    };
    (@select $account:literal, $fixed:literal, $extra:literal, $($filter:literal),+) => {
        concat!("SELECT p.id AS principal_id, CASE WHEN p.id IS NOT NULL THEN m.role END AS workspace_role, om.role AS org_role, w.status = 'active' AS active, w.default_access", $extra, "
             FROM workspaces w
             JOIN organizations o ON o.id = w.organization_id
             JOIN organization_members om ON om.organization_id = o.id AND om.account_id = ", $account, "
             JOIN accounts a ON a.id = om.account_id
             LEFT JOIN members m ON (m.organization_id, m.workspace_id, m.account_id) = (w.organization_id, w.id, a.id) AND m.active
             LEFT JOIN principals p ON (p.organization_id, p.workspace_id, p.member_id) = (m.organization_id, m.workspace_id, m.id) AND p.kind = 'member'
             WHERE w.status <> 'deleted' AND (o.kind = 'fixed') = ", $fixed, " AND om.active AND a.status = 'active'", $($filter),+)
    };
}
pub(crate) use workspace_authority_sql;

// Single-target dispatch and snapshot projections agree on attachment and credential liveness.
macro_rules! dispatch_targets_sql {
    ($target:expr, $filter:literal) => {
        dispatch_targets_sql!(@select "a.id, a.machine_id, a.owner_account_id, a.permissions", $target, $filter)
    };
    (@select $columns:literal, $target:expr, $filter:literal) => {
        concat!("SELECT ", $columns, " FROM workspace_machines b
            JOIN agents a USING (organization_id, workspace_id, machine_id)
            JOIN machines m ON (m.organization_id, m.id) = (b.organization_id, b.machine_id)
            WHERE (b.organization_id, b.workspace_id) = ($1, $2)
              AND b.detached_at IS NULL AND m.retired_at IS NULL AND a.removed_at IS NULL AND a.disabled_at IS NULL
              AND (a.ownership_mode='workspace_shared' OR EXISTS (SELECT 1 FROM agent_credentials c WHERE
                  (c.organization_id, c.workspace_id, c.agent_id, c.credential_version) = (a.organization_id, a.workspace_id, a.id, a.credential_version)
                  AND c.revoked_at IS NULL)) AND ", $target, $filter)
    };
}

/// Actions in the Organization permission plane.
#[derive(Clone, Copy, Debug)]
pub enum OrgAction {
    Discover,
    IssueEnrollment,
    RedeemEnrollment,
    ReadUsage,
    WriteFiles,
    UsePersonalFiles,
    ManageFileQuotas,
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
    /// Rejects inactive, mismatched, or insufficient authority, and SQL errors.
    pub async fn organization(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        org: Uuid,
        action: OrgAction,
    ) -> Result<AuthorizedHuman> {
        let role = self.org_role(tx, caller.account_id, org).await?;
        let minimum = match action {
            OrgAction::Discover => OrgRole::Viewer,
            OrgAction::IssueEnrollment
            | OrgAction::RedeemEnrollment
            | OrgAction::UsePersonalFiles => OrgRole::Member,
            OrgAction::ChangeOwner | OrgAction::MintInvite(WorkspaceRole::Admin) => OrgRole::Owner,
            OrgAction::DeleteWorkspace
            | OrgAction::ReadUsage
            | OrgAction::WriteFiles
            | OrgAction::ManageFileQuotas
            | OrgAction::ManageWorkspaces
            | OrgAction::MintInvite(_)
            | OrgAction::ChangeMembership
            | OrgAction::RevokeInvite => OrgRole::Admin,
        };
        if role < minimum {
            return Err(AuthorityError::Denied);
        }
        Ok(AuthorizedHuman::organization(caller.account_id, role))
    }

    /// Check a human Workspace action on the caller's active transaction.
    ///
    /// # Errors
    /// Rejects inactive, mismatched, or insufficient authority, and SQL errors.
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

    /// Discover active Workspaces where the caller can manage policy. This uses the
    /// same membership facts and evaluator as [`Self::workspace`].
    ///
    /// # Errors
    /// Returns a database error if the Workspace choices cannot be read.
    pub async fn manageable_workspaces(
        &self,
        db: &mut PgConnection,
        caller: HumanCaller,
    ) -> Result<Vec<ManageableWorkspace>> {
        #[derive(sqlx::FromRow)]
        struct Choice {
            #[sqlx(flatten)]
            workspace: ManageableWorkspace,
            #[sqlx(flatten)]
            admission: WorkspaceAdmission,
        }

        let rows: Vec<Choice> = sqlx::query_as(workspace_authority_sql!(@select
            "$1", "$2", ", o.id AS organization_id, w.id AS workspace_id, o.name AS organization, w.name AS workspace",
            " AND w.status = 'active' ORDER BY o.name,o.id,w.name,w.id"
        ))
        .bind(caller.account_id)
        .bind(self.single_organization())
        .fetch_all(db)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                row.admission
                    .authorize(caller.account_id, WorkspaceAction::ManagePolicy)
                    .ok()?;
                Some(row.workspace)
            })
            .collect())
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

    pub(crate) async fn workspace_admissions(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        accounts: &[Uuid],
    ) -> Result<HashMap<Uuid, WorkspaceAdmission>> {
        #[derive(sqlx::FromRow)]
        struct Admission {
            account_id: Uuid,
            #[sqlx(flatten)]
            workspace: WorkspaceAdmission,
        }
        if accounts.is_empty() {
            return Ok(HashMap::new());
        }
        let rows: Vec<Admission> = sqlx::query_as(workspace_authority_sql!(@select
            "ANY($3)", "$4", ", a.id AS account_id", " AND (w.organization_id, w.id) = ($1, $2)"
        ))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(accounts)
        .bind(self.single_organization())
        .fetch_all(db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.account_id, row.workspace))
            .collect())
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
        let accounts: Vec<_> = std::iter::once(caller.account_id).chain(owner).collect();
        lock_accounts(tx, &accounts).await?;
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
        let target: DispatchTarget = sqlx::query_as(dispatch_targets_sql!(
            "a.id = COALESCE($4, b.default_agent_id)",
            " AND b.machine_id = $3"
        ))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(action.machine_id)
        .bind(action.agent_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(AuthorityError::Denied)?;
        self.agent_ceiling(tx, scope, target.owner_account_id, WorkspaceAction::Write)
            .await?;
        Ok(target)
    }

    pub(crate) async fn live_dispatch_targets(
        db: &mut PgConnection,
        scope: WorkspaceScope,
        agents: &[Uuid],
    ) -> Result<Vec<DispatchTarget>> {
        if agents.is_empty() {
            return Ok(Vec::new());
        }
        Ok(sqlx::query_as(dispatch_targets_sql!("a.id = ANY($3)", ""))
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(agents)
            .fetch_all(db)
            .await?)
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
        let caller = HumanCaller { account_id: owner };
        self.workspace_admission(tx, caller, scope)
            .await?
            .authorize_agent_owner(owner, action)
    }

    // A Workspace-owned registration has a Member ceiling, not a synthetic human.
    // The caller separately checks the live registration, the Agent's permission
    // and, for claim-bound activity, any additional triggering-human authority.
    pub(crate) async fn agent_ceiling(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        owner: Option<Uuid>,
        action: WorkspaceAction,
    ) -> Result<()> {
        if let Some(owner) = owner {
            self.agent_owner(tx, scope, owner, action).await?;
        } else {
            if !matches!(
                action,
                WorkspaceAction::Read
                    | WorkspaceAction::Write
                    | WorkspaceAction::AutomationWrite
                    | WorkspaceAction::FileRead
                    | WorkspaceAction::FileWrite
            ) {
                return Err(AuthorityError::Denied);
            }
            let active: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM workspaces w JOIN organizations o ON o.id=w.organization_id
                WHERE (w.organization_id,w.id)=($1,$2) AND w.status='active' AND (o.kind='fixed')=$3)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(self.single_organization())
                .fetch_one(&mut **tx).await?;
            if !active {
                return Err(AuthorityError::Denied);
            }
        }
        Ok(())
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
    pub machine_id: Uuid,
    pub owner_account_id: Option<Uuid>,
    pub permissions: Vec<String>,
}

/// An active Workspace with a live policy-management grant for the caller.
#[derive(Debug, sqlx::FromRow)]
pub struct ManageableWorkspace {
    pub organization_id: Uuid,
    pub workspace_id: Uuid,
    pub organization: String,
    pub workspace: String,
}

/// Owner-bound Agent available for Attention or Automation dispatch selection.
#[derive(Debug, sqlx::FromRow)]
pub struct ByoDispatchCandidate {
    pub id: Uuid,
    pub name: String,
    pub machine_id: Uuid,
    pub owner_account_id: Uuid,
}

#[derive(Clone, Copy, sqlx::FromRow)]
pub(crate) struct WorkspaceAdmission {
    pub principal_id: Option<Uuid>,
    pub workspace_role: Option<WorkspaceRole>,
    pub org_role: OrgRole,
    pub active: bool,
    pub default_access: DefaultAccess,
}

/// Set-based equivalent of `WorkspaceAdmission::authorize(Read)` and `Reader::human`.
/// The input uses `workspace_authority_sql!` and has already excluded inactive accounts,
/// absent Organization membership and deleted Workspaces. NULL denotes no read grant.
pub(crate) fn human_reader_sql(facts: &str) -> String {
    format!(
        "CASE WHEN {facts}.org_role IN ('owner','admin')
              OR ({facts}.org_role<>'viewer' AND {facts}.workspace_role='admin') THEN 'admin'
         WHEN {facts}.workspace_role IS NULL AND {facts}.default_access='none' THEN NULL
         WHEN {facts}.org_role='viewer' OR {facts}.workspace_role='viewer' THEN 'viewer'
         ELSE 'human' END"
    )
}

impl WorkspaceAdmission {
    pub(crate) fn rostered(self) -> bool {
        self.active && (self.org_role >= OrgRole::Admin || self.workspace_role.is_some())
    }

    pub(crate) fn authorize_agent_owner(
        self,
        account: Uuid,
        action: WorkspaceAction,
    ) -> Result<AuthorizedHuman> {
        let owner = self.authorize(account, action)?;
        if owner.organization_role < OrgRole::Member {
            return Err(AuthorityError::Denied);
        }
        Ok(owner)
    }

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

    fn data_access(self) -> DefaultAccess {
        let local = match self.workspace_role {
            None => DefaultAccess::None,
            Some(WorkspaceRole::Viewer) => DefaultAccess::Read,
            Some(WorkspaceRole::Member | WorkspaceRole::Admin) => DefaultAccess::Write,
        };
        let access = self.default_access.max(local);
        if self.viewer() {
            access.min(DefaultAccess::Read)
        } else {
            access
        }
    }

    pub(super) fn effective_role(self) -> WorkspaceRole {
        if self.administrator() {
            WorkspaceRole::Admin
        } else if self.data_access() == DefaultAccess::Write {
            WorkspaceRole::Member
        } else {
            WorkspaceRole::Viewer
        }
    }

    pub(crate) fn authorize(
        self,
        account_id: Uuid,
        action: WorkspaceAction,
    ) -> Result<AuthorizedHuman> {
        let Self {
            principal_id,
            org_role,
            active,
            ..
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
            let effective = self.data_access();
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
) -> Result<Option<Uuid>> {
    sqlx::query_scalar(
        "SELECT owner_account_id FROM machines WHERE (organization_id, id) = ($1, $2) AND retired_at IS NULL",
    )
    .bind(scope.organization_id)
    .bind(machine)
    .fetch_optional(db)
    .await?
    .ok_or(AuthorityError::Denied)
}

macro_rules! group_machine_grant_sql {
    ($machine:literal, $principal:literal) => {
        // Explicit Members and Agents follow their recorded Group membership. Humans with
        // baseline access only use the default Group when the Workspace is open.
        concat!("SELECT 1 FROM group_machines gm
        JOIN groups g ON (g.organization_id, g.workspace_id, g.id) = (gm.organization_id, gm.workspace_id, gm.group_id)
        JOIN workspaces w ON (w.organization_id, w.id) = (gm.organization_id, gm.workspace_id)
        JOIN workspace_machines b ON (b.organization_id, b.workspace_id, b.machine_id) = (gm.organization_id, gm.workspace_id, gm.machine_id)
        LEFT JOIN group_principals gp ON (gp.organization_id, gp.workspace_id, gp.group_id, gp.principal_id) =
            (gm.organization_id, gm.workspace_id, gm.group_id, ", $principal, ")
        WHERE (gm.organization_id, gm.workspace_id, gm.machine_id) = ($1, $2, ", $machine, ") AND b.detached_at IS NULL
          AND ((gp.principal_id IS NOT NULL AND (NOT gm.automatic OR w.default_access = 'write'))
            OR (", $principal, "::uuid IS NULL AND w.default_access = 'write' AND g.name = 'default'))")
    };
}

impl Authorizer {
    /// List live owner-bound targets for a Workspace policy editor using Core's
    /// dispatch Group grants and the Agent owner's Write ceiling. A mutation must
    /// recheck the selected target and owner under the write fences before saving it.
    ///
    /// # Errors
    /// Rejects absent policy-management authority or a database error.
    pub async fn byo_dispatch_candidates(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
    ) -> Result<Vec<ByoDispatchCandidate>> {
        let actor = self
            .workspace(tx, caller, scope, WorkspaceAction::ManagePolicy)
            .await?;
        let candidates: Vec<ByoDispatchCandidate> = sqlx::query_as(dispatch_targets_sql!(
            @select "a.id, a.name, a.machine_id, a.owner_account_id",
            concat!("EXISTS (", group_machine_grant_sql!("a.machine_id", "$3"), ")"),
            " AND a.ownership_mode='owner_bound'
              AND a.delivery_purposes && ARRAY['attention','automation']::text[]
              ORDER BY lower(a.name),a.id"
        ))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(actor.principal_id)
        .fetch_all(&mut **tx)
        .await?;
        let mut owners: Vec<_> = candidates
            .iter()
            .map(|agent| agent.owner_account_id)
            .collect();
        owners.sort_unstable();
        owners.dedup();
        let admissions = self.workspace_admissions(tx, scope, &owners).await?;
        Ok(candidates
            .into_iter()
            .filter(|agent| {
                admissions
                    .get(&agent.owner_account_id)
                    .is_some_and(|owner| {
                        owner
                            .authorize_agent_owner(agent.owner_account_id, WorkspaceAction::Write)
                            .is_ok()
                    })
            })
            .collect())
    }
}

pub(crate) async fn group_machine_grant(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    principal: Option<Uuid>,
    machine: Uuid,
) -> Result<bool> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT EXISTS (",
        group_machine_grant_sql!("$3", "$4"),
        ")"
    ))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(machine)
    .bind(principal)
    .fetch_one(db)
    .await?)
}

pub(crate) async fn group_machine_grants(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    candidates: HashSet<(Uuid, Option<Uuid>)>,
) -> Result<HashSet<(Uuid, Option<Uuid>)>> {
    if candidates.is_empty() {
        return Ok(HashSet::new());
    }
    let (machines, principals): (Vec<_>, Vec<_>) = candidates.into_iter().unzip();
    let grants = sqlx::query_as(concat!(
        "SELECT candidate.* FROM unnest($3::uuid[], $4::uuid[]) AS candidate(machine, principal) WHERE EXISTS (",
        group_machine_grant_sql!("candidate.machine", "candidate.principal"), ")"
    ))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(machines)
    .bind(principals)
    .fetch_all(db)
    .await?;
    Ok(grants.into_iter().collect())
}
