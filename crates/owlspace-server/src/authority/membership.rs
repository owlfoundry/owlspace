use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use super::{
    Authority, AuthorityError, HumanCaller, InviteScope, OrgAction, OrgRole, Result, Visibility,
    WorkspaceAction, WorkspaceRole, WorkspaceScope, active_account, check_seat, lock_accounts,
    lock_workspace, name,
    records::{AuditOutcome, audit},
};

/// Lifecycle operations on additional Workspaces. The built-in default remains active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceLifecycle {
    Archive,
    Delete,
}

text_enum! {
    /// Explicit access to the Workspace as a resource.
    pub enum ResourceAccess { Read, Write }
}

text_enum! {
    /// Workspace data role granted through a Group.
    pub enum GroupRole { Viewer, Member }
}

/// Mutations governed by Workspace administration and step-up.
#[derive(Clone, Copy, Debug)]
pub enum GroupChange<'a> {
    Create(&'a str),
    Membership {
        group: Uuid,
        principal: Uuid,
        present: bool,
    },
    Role {
        group: Uuid,
        role: Option<GroupRole>,
    },
    Resource {
        group: Uuid,
        access: Option<ResourceAccess>,
    },
}

impl GroupChange<'_> {
    /// Compare grant changes while holding the owning Organization lock.
    async fn broadens(self, db: &mut PgConnection, scope: WorkspaceScope) -> Result<bool> {
        let org = scope.organization_id;
        let ws = scope.workspace_id;
        match self {
            Self::Create(_) => Ok(true),
            Self::Membership {
                group,
                principal,
                present: true,
            } => Ok(sqlx::query_scalar(
                "SELECT NOT EXISTS (SELECT 1 FROM group_principals WHERE organization_id = $1
                    AND workspace_id = $2 AND group_id = $3 AND principal_id = $4)",
            )
            .bind(org)
            .bind(ws)
            .bind(group)
            .bind(principal)
            .fetch_one(db)
            .await?),
            Self::Role {
                group,
                role: Some(role),
            } => {
                let current: Option<GroupRole> = sqlx::query_scalar(
                    "SELECT role FROM role_grants WHERE organization_id = $1 AND workspace_id = $2 AND group_id = $3",
                ).bind(org).bind(ws).bind(group).fetch_optional(db).await?;
                Ok(Some(role) > current)
            }
            Self::Resource {
                group,
                access: Some(access),
            } => {
                let current: Option<ResourceAccess> = sqlx::query_scalar(
                    "SELECT access FROM resource_grants WHERE organization_id = $1 AND workspace_id = $2 AND group_id = $3",
                ).bind(org).bind(ws).bind(group).fetch_optional(db).await?;
                Ok(Some(access) > current)
            }
            Self::Membership { present: false, .. }
            | Self::Role { role: None, .. }
            | Self::Resource { access: None, .. } => Ok(false),
        }
    }
}

impl Authority {
    /// Change or remove an Organization Member. Owners are not changed through this operation.
    ///
    /// # Errors
    /// Rejects insufficient authority, invalid roles, quota, or loss of a Workspace administrator.
    pub async fn set_organization_member(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        org: Uuid,
        account: Uuid,
        role: Option<OrgRole>,
    ) -> Result<()> {
        lock_accounts(tx, &[caller.account_id, account]).await?;
        self.lock_org(tx, org).await?;
        let actor = self
            .authorizer()
            .organization(tx, caller, org, OrgAction::ChangeMembership)
            .await?;
        let current = org_role(tx, org, account).await?;
        validate_org_role_change(actor.organization_role, current, role)?;
        ensure_team_membership(tx, org).await?;
        if role == current {
            return Ok(());
        }
        if let Some(role) = role {
            active_account(tx, account).await?;
            if Some(role) > current {
                self.quota.check_write_access(tx, org).await?;
            }
            let needs_billable_seat = role > OrgRole::Viewer && current <= Some(OrgRole::Viewer);
            if needs_billable_seat {
                let limits = self.quota.limits(tx, org).await?;
                check_seat(tx, org, limits).await?;
            }
        }
        if role <= Some(OrgRole::Viewer) {
            fence_workspace_memberships(tx, org, account, role.is_none()).await?;
        }
        let outcome = if let Some(role) = role {
            put_org_member(tx, org, account, role).await?;
            AuditOutcome::OrganizationMemberSet(role)
        } else {
            sqlx::query("UPDATE organization_members SET active = false WHERE organization_id = $1 AND account_id = $2")
                .bind(org).bind(account).execute(&mut **tx).await?;
            AuditOutcome::OrganizationMemberRemoved
        };
        audit(tx, InviteScope::Organization(org), actor, account, outcome).await
    }

    /// Add, change, or remove a human Workspace membership.
    ///
    /// # Errors
    /// Rejects insufficient authority, an Organization ceiling, suspension, or loss of the last administrator.
    pub async fn set_workspace_member(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        account: Uuid,
        role: Option<WorkspaceRole>,
    ) -> Result<()> {
        lock_accounts(tx, &[caller.account_id, account]).await?;
        self.lock_org(tx, scope.organization_id).await?;
        // The Organization lock fences membership changes while comparing roles.
        let current = workspace_member(tx, scope, account).await?;
        let current_role = current.map(|(role, _)| role);
        let actor = self
            .lock_workspace_actor(
                tx,
                caller,
                scope,
                WorkspaceAction::ManageMembers,
                role > current_role,
            )
            .await?;
        if role == current_role {
            return Ok(());
        }
        if role != Some(WorkspaceRole::Admin) {
            ensure_other_admin(tx, scope, account).await?;
        }
        let (target, outcome) = if let Some(role) = role {
            active_account(tx, account).await?;
            let org_role = org_role(tx, scope.organization_id, account)
                .await?
                .ok_or(AuthorityError::Denied)?;
            if role > WorkspaceRole::Viewer && org_role == OrgRole::Viewer {
                return Err(AuthorityError::ViewerUpgradeRequired);
            }
            let principal = put_workspace_member(tx, scope, account, role).await?;
            (principal, AuditOutcome::WorkspaceMemberSet(role))
        } else {
            let Some(principal) = remove_workspace_member(tx, scope, account).await? else {
                return Ok(());
            };
            (principal, AuditOutcome::WorkspaceMemberRemoved)
        };
        audit(tx, InviteScope::Workspace(scope), actor, target, outcome).await
    }

    /// Archive or delete an additional Workspace. Deletion preserves its scoped audit history.
    ///
    /// # Errors
    /// Rejects insufficient authority or an attempt to change the default Workspace.
    pub async fn set_workspace_lifecycle(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        change: WorkspaceLifecycle,
    ) -> Result<()> {
        lock_accounts(tx, &[caller.account_id]).await?;
        self.lock_org(tx, scope.organization_id).await?;
        let (action, state, outcome) = match change {
            WorkspaceLifecycle::Archive => (
                OrgAction::ManageWorkspaces,
                "archived",
                AuditOutcome::WorkspaceArchived,
            ),
            WorkspaceLifecycle::Delete => (
                OrgAction::DeleteWorkspace,
                "deleted",
                AuditOutcome::WorkspaceDeleted,
            ),
        };
        let actor = self
            .authorizer()
            .organization(tx, caller, scope.organization_id, action)
            .await?;
        if change == WorkspaceLifecycle::Archive {
            self.quota
                .check_write_access(tx, scope.organization_id)
                .await?;
        }
        lock_workspace(tx, scope).await?;
        let default: bool =
            sqlx::query_scalar("SELECT default_workspace_id = $2 FROM organizations WHERE id = $1")
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .fetch_one(&mut **tx)
                .await?;
        if default {
            return Err(AuthorityError::Invalid(
                "the default Workspace must remain active",
            ));
        }
        let changed = sqlx::query("UPDATE workspaces SET status = $3 WHERE organization_id = $1 AND id = $2 AND status NOT IN ('deleted', $3)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(state).execute(&mut **tx).await?;
        if changed.rows_affected() != 0 {
            audit(
                tx,
                InviteScope::Organization(scope.organization_id),
                actor,
                scope.workspace_id,
                outcome,
            )
            .await?;
        }
        Ok(())
    }

    /// Update Workspace visibility after live human administration and step-up admission.
    ///
    /// # Errors
    /// Rejects insufficient authority, suspension or SQL errors.
    pub async fn set_visibility(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        visibility: Visibility,
    ) -> Result<()> {
        lock_accounts(tx, &[caller.account_id]).await?;
        self.lock_org(tx, scope.organization_id).await?;
        let actor = self
            .lock_workspace_actor(tx, caller, scope, WorkspaceAction::ManagePolicy, true)
            .await?;
        let changed = sqlx::query("UPDATE workspaces SET visibility = $3 WHERE organization_id = $1 AND id = $2 AND visibility <> $3")
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(visibility)
            .execute(&mut **tx)
            .await?;
        if changed.rows_affected() != 0 {
            audit(
                tx,
                InviteScope::Workspace(scope),
                actor,
                scope.workspace_id,
                AuditOutcome::WorkspaceVisibilitySet(visibility),
            )
            .await?;
        }
        Ok(())
    }

    /// Create a Group, manage its members, or change its explicit grants.
    ///
    /// # Errors
    /// Rejects insufficient authority, suspension, and group/principal scope mismatches.
    pub async fn change_group(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        change: GroupChange<'_>,
    ) -> Result<Uuid> {
        lock_accounts(tx, &[caller.account_id]).await?;
        self.lock_org(tx, scope.organization_id).await?;
        let broadens = change.broadens(tx, scope).await?;
        let actor = self
            .lock_workspace_actor(tx, caller, scope, WorkspaceAction::ManagePolicy, broadens)
            .await?;
        let (group, outcome) = apply_group_change(tx, scope, change).await?;
        if let Some(outcome) = outcome {
            audit(tx, InviteScope::Workspace(scope), actor, group, outcome).await?;
        }
        Ok(group)
    }

    async fn lock_workspace_actor(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        action: WorkspaceAction,
        write_admission: bool,
    ) -> Result<super::AuthorizedHuman> {
        if write_admission {
            // Confirm authority before disclosing an Organization-wide policy result.
            self.authorizer()
                .workspace(tx, caller, scope, action)
                .await?;
            self.quota
                .check_write_access(tx, scope.organization_id)
                .await?;
        }
        lock_workspace(tx, scope).await?;
        self.authorizer().workspace(tx, caller, scope, action).await
    }
}

fn validate_org_role_change(
    actor: OrgRole,
    current: Option<OrgRole>,
    proposed: Option<OrgRole>,
) -> Result<()> {
    if current == Some(OrgRole::Owner)
        || proposed == Some(OrgRole::Owner)
        || (actor != OrgRole::Owner
            && (current == Some(OrgRole::Admin) || proposed == Some(OrgRole::Admin)))
    {
        return Err(AuthorityError::Denied);
    }
    Ok(())
}

pub(super) async fn ensure_team_membership(db: &mut PgConnection, org: Uuid) -> Result<()> {
    let personal: bool =
        sqlx::query_scalar("SELECT kind = 'personal' FROM organizations WHERE id = $1")
            .bind(org)
            .fetch_one(db)
            .await?;
    if personal {
        return Err(AuthorityError::Invalid(
            "personal Organizations have only their owner",
        ));
    }
    Ok(())
}

pub(super) async fn org_role(
    db: &mut PgConnection,
    org: Uuid,
    account: Uuid,
) -> Result<Option<OrgRole>> {
    Ok(sqlx::query_scalar("SELECT role FROM organization_members WHERE organization_id = $1 AND account_id = $2 AND active")
        .bind(org).bind(account).fetch_optional(db).await?)
}

pub(super) async fn workspace_member(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    account: Uuid,
) -> Result<Option<(WorkspaceRole, Uuid)>> {
    Ok(sqlx::query_as(
        "SELECT m.role, p.id FROM members m JOIN principals p ON (p.organization_id, p.workspace_id, p.member_id) = (m.organization_id, m.workspace_id, m.id)
         WHERE m.organization_id = $1 AND m.workspace_id = $2 AND m.account_id = $3 AND m.active AND p.kind = 'member'",
    ).bind(scope.organization_id).bind(scope.workspace_id).bind(account).fetch_optional(db).await?)
}

pub(super) async fn put_org_member(
    db: &mut PgConnection,
    org: Uuid,
    account: Uuid,
    role: OrgRole,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO organization_members (organization_id, account_id, role) VALUES ($1, $2, $3)
         ON CONFLICT (organization_id, account_id) DO UPDATE SET role = EXCLUDED.role, active = true",
    ).bind(org).bind(account).bind(role).execute(db).await?;
    Ok(())
}

pub(super) async fn put_workspace_member(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    account: Uuid,
    role: WorkspaceRole,
) -> Result<Uuid> {
    let was_member = workspace_member(db, scope, account).await?.is_some();
    let member: Uuid = sqlx::query_scalar(
        "INSERT INTO members (organization_id, workspace_id, id, account_id, role) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (organization_id, workspace_id, account_id) DO UPDATE SET role = EXCLUDED.role, active = true RETURNING id",
    ).bind(scope.organization_id).bind(scope.workspace_id).bind(Uuid::new_v4()).bind(account).bind(role)
        .fetch_one(&mut *db).await?;
    sqlx::query("INSERT INTO principals (organization_id, workspace_id, id, kind, member_id) VALUES ($1, $2, $3, 'member', $4) ON CONFLICT (organization_id, workspace_id, member_id) DO NOTHING")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(Uuid::new_v4()).bind(member).execute(&mut *db).await?;
    let principal: Uuid = sqlx::query_scalar("SELECT id FROM principals WHERE organization_id = $1 AND workspace_id = $2 AND member_id = $3")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(member).fetch_one(&mut *db).await?;
    if !was_member {
        let group: Uuid = sqlx::query_scalar("SELECT id FROM groups WHERE organization_id = $1 AND workspace_id = $2 AND name = 'default'")
            .bind(scope.organization_id).bind(scope.workspace_id).fetch_one(&mut *db).await?;
        sqlx::query("INSERT INTO group_principals (organization_id, workspace_id, group_id, principal_id) VALUES ($1, $2, $3, $4)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(group).bind(principal).execute(db).await?;
    }
    Ok(principal)
}

async fn remove_workspace_member(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    account: Uuid,
) -> Result<Option<Uuid>> {
    let Some((_, principal)) = workspace_member(db, scope, account).await? else {
        return Ok(None);
    };
    sqlx::query("UPDATE members SET active = false WHERE organization_id = $1 AND workspace_id = $2 AND account_id = $3")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(account).execute(&mut *db).await?;
    sqlx::query("DELETE FROM group_principals WHERE organization_id = $1 AND workspace_id = $2 AND principal_id = $3")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(principal).execute(db).await?;
    Ok(Some(principal))
}

async fn fence_workspace_memberships(
    db: &mut PgConnection,
    org: Uuid,
    account: Uuid,
    remove: bool,
) -> Result<()> {
    let affected: Vec<Uuid> = sqlx::query_scalar(
        "SELECT w.id FROM workspaces w JOIN members m ON (m.organization_id, m.workspace_id) = (w.organization_id, w.id)
         WHERE w.organization_id = $1 AND m.account_id = $2 AND m.active ORDER BY w.id FOR UPDATE OF w",
    ).bind(org).bind(account).fetch_all(&mut *db).await?;
    let scopes = affected.iter().map(|&workspace_id| WorkspaceScope {
        organization_id: org,
        workspace_id,
    });
    for scope in scopes.clone() {
        ensure_other_admin(db, scope, account).await?;
    }
    for scope in scopes {
        if remove {
            remove_workspace_member(db, scope, account).await?;
        } else {
            sqlx::query("UPDATE members SET role = 'viewer' WHERE organization_id = $1 AND workspace_id = $2 AND account_id = $3")
                .bind(org).bind(scope.workspace_id).bind(account).execute(&mut *db).await?;
        }
    }
    Ok(())
}

async fn ensure_other_admin(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    changing: Uuid,
) -> Result<()> {
    let last: bool = sqlx::query_scalar(
        "WITH administrators AS (
             SELECT m.account_id FROM members m
             JOIN accounts a ON a.id = m.account_id
             JOIN organization_members om ON (om.organization_id, om.account_id) = (m.organization_id, m.account_id)
             JOIN workspaces w ON (w.organization_id, w.id) = (m.organization_id, m.workspace_id)
             JOIN principals p ON (p.organization_id, p.workspace_id, p.member_id) = (m.organization_id, m.workspace_id, m.id)
             WHERE m.organization_id = $1 AND m.workspace_id = $2 AND m.active AND m.role = 'admin'
               AND a.status = 'active' AND om.active AND om.role <> 'viewer' AND w.status <> 'deleted' AND p.kind = 'member'
         ) SELECT EXISTS (SELECT 1 FROM administrators WHERE account_id = $3)
                  AND NOT EXISTS (SELECT 1 FROM administrators WHERE account_id <> $3)",
    ).bind(scope.organization_id).bind(scope.workspace_id).bind(changing).fetch_one(db).await?;
    if last {
        return Err(AuthorityError::LastWorkspaceAdmin);
    }
    Ok(())
}

async fn require_active_group_principal(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    principal: Uuid,
) -> Result<()> {
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM principals p
            JOIN members m ON (m.organization_id, m.workspace_id, m.id) = (p.organization_id, p.workspace_id, p.member_id)
            JOIN organization_members om ON (om.organization_id, om.account_id) = (m.organization_id, m.account_id)
            JOIN accounts a ON a.id = m.account_id
            WHERE p.organization_id = $1 AND p.workspace_id = $2 AND p.id = $3 AND p.kind = 'member'
              AND m.active AND om.active AND a.status = 'active'
        )",
    ).bind(scope.organization_id).bind(scope.workspace_id).bind(principal).fetch_one(db).await?;
    if !active {
        return Err(AuthorityError::Denied);
    }
    Ok(())
}

async fn apply_group_change(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    change: GroupChange<'_>,
) -> Result<(Uuid, Option<AuditOutcome>)> {
    let org = scope.organization_id;
    let ws = scope.workspace_id;
    let (group, changed, outcome) = match change {
        GroupChange::Create(group_name) => {
            let group = Uuid::new_v4();
            let changed = sqlx::query("INSERT INTO groups (organization_id, workspace_id, id, name) VALUES ($1, $2, $3, $4)")
                .bind(org).bind(ws).bind(group).bind(name(group_name)?).execute(db).await?;
            (group, changed, AuditOutcome::GroupCreated)
        }
        GroupChange::Membership {
            group,
            principal,
            present,
        } => {
            let (query, outcome) = if present {
                require_active_group_principal(db, scope, principal).await?;
                (
                    "INSERT INTO group_principals (organization_id, workspace_id, group_id, principal_id) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
                    AuditOutcome::GroupMemberAdded(principal),
                )
            } else {
                (
                    "DELETE FROM group_principals WHERE organization_id = $1 AND workspace_id = $2 AND group_id = $3 AND principal_id = $4",
                    AuditOutcome::GroupMemberRemoved(principal),
                )
            };
            let changed = sqlx::query(query)
                .bind(org)
                .bind(ws)
                .bind(group)
                .bind(principal)
                .execute(db)
                .await?;
            (group, changed, outcome)
        }
        GroupChange::Role {
            group,
            role: Some(role),
        } => {
            let changed = sqlx::query(
                "INSERT INTO role_grants (organization_id, workspace_id, group_id, role) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (organization_id, workspace_id, group_id) DO UPDATE SET role = EXCLUDED.role
                 WHERE role_grants.role <> EXCLUDED.role",
            ).bind(org).bind(ws).bind(group).bind(role).execute(db).await?;
            (group, changed, AuditOutcome::GroupRoleGrantSet(role))
        }
        GroupChange::Role { group, role: None } => {
            let changed = sqlx::query("DELETE FROM role_grants WHERE organization_id = $1 AND workspace_id = $2 AND group_id = $3")
                .bind(org).bind(ws).bind(group).execute(db).await?;
            (group, changed, AuditOutcome::GroupRoleGrantCleared)
        }
        GroupChange::Resource {
            group,
            access: Some(access),
        } => {
            let changed = sqlx::query(
                "INSERT INTO resource_grants (organization_id, workspace_id, group_id, access) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (organization_id, workspace_id, group_id) DO UPDATE SET access = EXCLUDED.access
                 WHERE resource_grants.access <> EXCLUDED.access",
            ).bind(org).bind(ws).bind(group).bind(access).execute(db).await?;
            (group, changed, AuditOutcome::GroupResourceGrantSet(access))
        }
        GroupChange::Resource {
            group,
            access: None,
        } => {
            let changed = sqlx::query("DELETE FROM resource_grants WHERE organization_id = $1 AND workspace_id = $2 AND group_id = $3")
                .bind(org).bind(ws).bind(group).execute(db).await?;
            (group, changed, AuditOutcome::GroupResourceGrantCleared)
        }
    };
    Ok((group, (changed.rows_affected() != 0).then_some(outcome)))
}
