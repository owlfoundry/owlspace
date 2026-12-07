use owlspace_types::TenancyMode;
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use super::{AuthorityError, HumanCaller, OrgRole, Result, StepUp, WorkspaceRole, WorkspaceScope};

/// Organization authority checked independently of Workspace data authority.
#[derive(Clone, Copy, Debug)]
pub enum OrgAction {
    Discover,
    ReadUsage,
    ManageWorkspaces,
    DeleteWorkspace,
    ChangeMembership,
    MintInvite(WorkspaceRole),
    RevokeInvite,
}

/// Workspace authority. Resource-specific actions can refine data admission as targets land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceAction {
    Discover,
    Read,
    Write,
    ManageMembers,
    ManagePolicy,
    MintInvite(WorkspaceRole),
    RevokeInvite,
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
            OrgAction::DeleteWorkspace | OrgAction::ChangeMembership => (OrgRole::Admin, true),
            OrgAction::MintInvite(WorkspaceRole::Admin) => (OrgRole::Owner, true),
            OrgAction::ReadUsage
            | OrgAction::ManageWorkspaces
            | OrgAction::MintInvite(_)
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
        // One snapshot for admission, ceilings, visibility and grants, including unlocked reads.
        let (principal, role, org_role, active, data_allowed): (Uuid, WorkspaceRole, OrgRole, bool, bool) = sqlx::query_as(
            "SELECT p.id, m.role, om.role, w.status = 'active',
                    CASE WHEN $5 AND w.visibility = 'restricted' THEN EXISTS (
                        SELECT 1 FROM group_principals gp
                        LEFT JOIN role_grants rg USING (organization_id, workspace_id, group_id)
                        LEFT JOIN resource_grants res USING (organization_id, workspace_id, group_id)
                        WHERE (gp.organization_id, gp.workspace_id, gp.principal_id) = (p.organization_id, p.workspace_id, p.id)
                          AND ((rg.role IS NOT NULL AND (NOT $6 OR rg.role = 'member'))
                            OR (res.access IS NOT NULL AND (NOT $6 OR res.access = 'write')))
                    ) ELSE true END
             FROM workspaces w
             JOIN organizations o ON o.id = w.organization_id
             JOIN members m ON (m.organization_id, m.workspace_id) = (w.organization_id, w.id)
             JOIN organization_members om ON (om.organization_id, om.account_id) = (m.organization_id, m.account_id)
             JOIN accounts a ON a.id = om.account_id
             JOIN principals p ON (p.organization_id, p.workspace_id, p.member_id) = (m.organization_id, m.workspace_id, m.id)
             WHERE w.organization_id = $1 AND w.id = $2 AND m.account_id = $3 AND m.active
               AND (o.kind = 'fixed') = $4 AND om.active AND a.status = 'active'
               AND p.kind = 'member' AND w.status <> 'deleted'
               AND current_setting('transaction_isolation') = 'read committed'",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(caller.account_id)
            .bind(self.tenancy == TenancyMode::SingleOrganization)
            .bind(matches!(action, WorkspaceAction::Read | WorkspaceAction::Write))
            .bind(action == WorkspaceAction::Write)
            .fetch_optional(&mut **tx).await?.ok_or(AuthorityError::Denied)?;

        let read_only = role == WorkspaceRole::Viewer || org_role == OrgRole::Viewer;
        let reading = matches!(action, WorkspaceAction::Discover | WorkspaceAction::Read);
        if (!reading && read_only)
            || (!active
                && matches!(
                    action,
                    WorkspaceAction::Write | WorkspaceAction::MintInvite(_)
                ))
        {
            return Err(AuthorityError::Denied);
        }

        match action {
            WorkspaceAction::Discover => {}
            WorkspaceAction::Read | WorkspaceAction::Write => {
                if !data_allowed {
                    return Err(AuthorityError::Denied);
                }
            }
            WorkspaceAction::ManageMembers
            | WorkspaceAction::ManagePolicy
            | WorkspaceAction::MintInvite(_)
            | WorkspaceAction::RevokeInvite => {
                if role != WorkspaceRole::Admin {
                    return Err(AuthorityError::Denied);
                }
                if !matches!(
                    action,
                    WorkspaceAction::MintInvite(WorkspaceRole::Viewer | WorkspaceRole::Member)
                        | WorkspaceAction::RevokeInvite
                ) {
                    require_step_up(caller)?;
                }
            }
        }
        Ok(AuthorizedHuman {
            account_id: caller.account_id,
            principal_id: Some(principal),
            organization_role: org_role,
        })
    }

    async fn org_role(&self, db: &mut PgConnection, account: Uuid, org: Uuid) -> Result<OrgRole> {
        sqlx::query_scalar(
            "SELECT om.role FROM organization_members om
             JOIN accounts a ON a.id = om.account_id
             JOIN organizations o ON o.id = om.organization_id
             WHERE om.organization_id = $1 AND om.account_id = $2 AND om.active AND a.status = 'active'
               AND (o.kind = 'fixed') = $3 AND current_setting('transaction_isolation') = 'read committed'",
        ).bind(org).bind(account).bind(self.tenancy == TenancyMode::SingleOrganization)
            .fetch_optional(db).await?.ok_or(AuthorityError::Denied)
    }
}

fn require_step_up(caller: HumanCaller) -> Result<()> {
    if caller.step_up != StepUp::Fresh {
        return Err(AuthorityError::StepUpRequired);
    }
    Ok(())
}
