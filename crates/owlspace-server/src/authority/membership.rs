use sqlx::{Acquire as _, PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    UsageEvent, UsageResource,
    files::{Drive, FileNamespace, StorageChanges},
    jobs::JobRunner,
    presence::{self, Changes},
};

use super::{
    Authority, AuthorityError, DefaultAccess, HumanCaller, InviteScope, OrgAction, OrgRole, Result,
    WorkspaceAction, WorkspaceRole, WorkspaceScope, active_account, check_seat, lock_accounts,
    lock_workspace, name,
    records::{AuditOutcome, audit},
};

fn owner_quota_for_caller(mut error: AuthorityError, caller: Uuid, target: Uuid) -> AuthorityError {
    if caller != target
        && let AuthorityError::AccountQuotaExceeded { details } = &mut error
    {
        details.current = None;
        details.manage_url = None;
    }
    error
}

/// Lifecycle operations on additional Workspaces. The built-in default remains active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceLifecycle {
    Archive,
    Reopen,
    Delete,
}

/// Presence and usage changes owned by the authority transaction caller.
#[derive(Debug, Default)]
#[must_use = "publish effects only after the transaction commits"]
pub struct AuthorityEffects {
    presence: Changes,
    usage: Vec<UsageEvent>,
    next_file_wake: Option<OffsetDateTime>,
}

pub type WorkspaceLifecycleEffects = AuthorityEffects;

impl AuthorityEffects {
    fn membership(presence: Changes, organization_id: Uuid, seat_delta: i64) -> Self {
        let usage = if seat_delta == 0 {
            Vec::new()
        } else {
            vec![UsageEvent::ResourceDelta {
                organization_id,
                workspace_id: None,
                resource: UsageResource::Seat,
                delta: seat_delta,
            }]
        };
        Self {
            presence,
            usage,
            next_file_wake: None,
        }
    }

    /// Commit the mutation, queue request-scoped presence invalidations, and publish usage.
    /// Outside a Core request, commit and call [`Self::publish`] instead.
    ///
    /// # Errors
    /// Returns the database error if the commit fails.
    pub async fn commit(
        self,
        tx: Transaction<'_, Postgres>,
        authority: &Authority,
    ) -> sqlx::Result<()> {
        self.presence.commit(tx).await?;
        if let Some(at) = self.next_file_wake {
            crate::jobs::record_committed_wake(at);
        }
        for event in self.usage {
            authority.usage.record(event).await;
        }
        Ok(())
    }

    /// Publish this mutation's effects after the caller commits its transaction.
    pub async fn publish(self, jobs: &JobRunner) {
        self.presence.publish(jobs).await;
        if let Some(at) = self.next_file_wake {
            crate::jobs::record_committed_wake(at);
        }
        for event in self.usage {
            jobs.auth().publish_usage(event).await;
        }
    }
}

/// Mutations governed by Workspace administration.
#[derive(Clone, Copy, Debug)]
pub enum GroupChange<'a> {
    Create(&'a str),
    Rename {
        group: Uuid,
        name: &'a str,
    },
    Delete {
        group: Uuid,
    },
    Membership {
        group: Uuid,
        principal: Uuid,
        present: bool,
    },
}

impl GroupChange<'_> {
    /// Compare Group membership changes while holding the owning Organization lock.
    async fn broadens(self, db: &mut PgConnection, scope: WorkspaceScope) -> Result<bool> {
        let org = scope.organization_id;
        let ws = scope.workspace_id;
        match self {
            Self::Create(_) | Self::Rename { .. } => Ok(true),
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
            Self::Delete { .. } | Self::Membership { present: false, .. } => Ok(false),
        }
    }
}

impl Authority {
    /// Change or remove an Organization member while retaining an active owner.
    ///
    /// # Errors
    /// Rejects insufficient authority, invalid roles, quota, or loss of the last active owner.
    pub async fn set_organization_member(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        org: Uuid,
        account: Uuid,
        role: Option<OrgRole>,
    ) -> Result<()> {
        self.set_organization_member_with_presence(tx, caller, org, account, role)
            .await?;
        Ok(())
    }

    /// Apply the authority mutation and return its post-commit presence invalidations.
    ///
    /// # Errors
    /// Returns an authority or database error.
    pub async fn set_organization_member_with_presence(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        org: Uuid,
        account: Uuid,
        role: Option<OrgRole>,
    ) -> Result<Changes> {
        Ok(self
            .change_organization_member(tx, caller, org, account, role)
            .await?
            .presence)
    }

    #[allow(clippy::too_many_lines)] // Membership, reclaim, and authority effects share one transaction.
    pub(crate) async fn change_organization_member(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        org: Uuid,
        account: Uuid,
        role: Option<OrgRole>,
    ) -> Result<AuthorityEffects> {
        lock_accounts(tx, &[caller.account_id, account]).await?;
        self.lock_org_exclusive(tx, org).await?;
        let actor = self
            .authorizer()
            .organization(tx, caller, org, OrgAction::ChangeMembership)
            .await?;
        let current = org_role(tx, org, account).await?;
        let changes_owner = current == Some(OrgRole::Owner) || role == Some(OrgRole::Owner);
        if changes_owner {
            self.authorizer()
                .organization(tx, caller, org, OrgAction::ChangeOwner)
                .await?;
        } else if (current == Some(OrgRole::Admin) || role == Some(OrgRole::Admin))
            && actor.organization_role != OrgRole::Owner
        {
            return Err(AuthorityError::Denied);
        }
        if role == Some(OrgRole::Owner) && current.is_none() {
            return Err(AuthorityError::Denied);
        }
        if role == current {
            return Ok(AuthorityEffects::default());
        }
        if current == Some(OrgRole::Owner) {
            ensure_other_org_owner(tx, org, account).await?;
        }
        if let Some(role) = role {
            active_account(tx, account).await?;
            if Some(role) > current {
                self.quota.check_write_access(tx, org).await?;
            }
            let needs_billable_seat = role > OrgRole::Viewer && current <= Some(OrgRole::Viewer);
            if needs_billable_seat {
                let limits = self.quota.limits(tx, org).await?;
                check_seat(tx, org, &limits).await?;
            }
        }
        if role == Some(OrgRole::Owner) {
            self.check_organization_owner(tx, org, account)
                .await
                .map_err(|error| owner_quota_for_caller(error, caller.account_id, account))?;
        }
        let reclaim_personal = current > Some(OrgRole::Viewer) && role <= Some(OrgRole::Viewer);
        if reclaim_personal {
            super::lock_personal_member(tx, org, account).await?;
        }
        let narrowing = role < current;
        let affected = if narrowing {
            super::fleet::lock_member_workspaces(tx, org, account).await?
        } else {
            Vec::new()
        };
        if narrowing && role <= Some(OrgRole::Viewer) {
            sqlx::query("UPDATE oauth_grants g SET revoked_at = clock_timestamp()
                WHERE (g.organization_id, g.account_id) = ($1, $2) AND g.revoked_at IS NULL
                  AND ($3 OR EXISTS (SELECT 1 FROM oauth_grant_workspaces b
                    WHERE (b.organization_id, b.grant_id) = (g.organization_id, g.id) AND b.scope = 'write'))")
                .bind(org).bind(account).bind(role.is_none()).execute(&mut **tx).await?;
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
        let mut changes = if narrowing {
            let changes = crate::carriers::kick_browser(tx, account, None, Some(org), None).await?;
            super::fleet::detach_inaccessible(tx, org, None, Some(account)).await?;
            for workspace_id in affected {
                crate::dispatch::supersede_unauthorized(
                    tx,
                    self.authorizer(),
                    WorkspaceScope {
                        organization_id: org,
                        workspace_id,
                    },
                    Some(account),
                    None,
                )
                .await?;
            }
            changes
        } else {
            Changes::default()
        };
        audit(tx, InviteScope::Organization(org), actor, account, outcome).await?;
        changes.extend(self.organization_changes(tx, org).await?);
        let seat_delta =
            i64::from(role > Some(OrgRole::Viewer)) - i64::from(current > Some(OrgRole::Viewer));
        let mut effects = AuthorityEffects::membership(changes, org, seat_delta);
        if reclaim_personal {
            let scope = FileNamespace {
                organization_id: org,
                drive: Drive::Personal(account),
            };
            let (now, used, reserved, queued) =
                crate::files::gc::reclaim_personal_namespace(tx, scope, account).await?;
            if queued {
                effects.next_file_wake = Some(now);
            }
            if (used, reserved) != (0, 0) {
                effects.usage.push(UsageEvent::StorageDelta {
                    scope,
                    pool: crate::StoragePool::SpaceFiles,
                    used: -used,
                    reserved: -reserved,
                });
            }
        }
        Ok(effects)
    }

    /// Add, change, or remove a human Workspace membership.
    ///
    /// # Errors
    /// Rejects insufficient authority, suspension, inactive target, or lack of a billable seat.
    pub async fn set_workspace_member(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        account: Uuid,
        role: Option<WorkspaceRole>,
    ) -> Result<()> {
        self.set_workspace_member_with_presence(tx, caller, scope, account, role)
            .await?;
        Ok(())
    }

    /// Apply the authority mutation and return its post-commit presence invalidations.
    ///
    /// # Errors
    /// Returns an authority or database error.
    pub async fn set_workspace_member_with_presence(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        account: Uuid,
        role: Option<WorkspaceRole>,
    ) -> Result<Changes> {
        Ok(self
            .change_workspace_member(tx, caller, scope, account, role)
            .await?
            .presence)
    }

    pub(crate) async fn change_workspace_member(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        account: Uuid,
        role: Option<WorkspaceRole>,
    ) -> Result<AuthorityEffects> {
        lock_accounts(tx, &[caller.account_id, account]).await?;
        self.lock_org_exclusive(tx, scope.organization_id).await?;
        // The Organization lock fences membership changes while comparing roles.
        let current = workspace_member(tx, scope, account).await?;
        let current_role = current.map(|(role, _)| role);
        self.authorizer()
            .workspace(tx, caller, scope, WorkspaceAction::ManageMembers)
            .await?;
        let mut promote_viewer = false;
        if let Some(role) = role {
            active_account(tx, account).await?;
            let organization_role = org_role(tx, scope.organization_id, account)
                .await?
                .ok_or(AuthorityError::Denied)?;
            promote_viewer = role > WorkspaceRole::Viewer && organization_role == OrgRole::Viewer;
        }
        if role > current_role || promote_viewer {
            self.quota
                .check_write_access(tx, scope.organization_id)
                .await?;
        }
        if promote_viewer {
            let limits = self.quota.limits(tx, scope.organization_id).await?;
            check_seat(tx, scope.organization_id, &limits).await?;
        }
        let actor = self
            .lock_workspace_actor(tx, caller, scope, WorkspaceAction::ManageMembers, false)
            .await?;
        if role == current_role && !promote_viewer {
            return Ok(AuthorityEffects::default());
        }
        if promote_viewer {
            put_org_member(tx, scope.organization_id, account, OrgRole::Member).await?;
            audit(
                tx,
                InviteScope::Organization(scope.organization_id),
                super::AuthorizedHuman::organization(actor.account_id, actor.organization_role),
                account,
                AuditOutcome::OrganizationMemberSet(OrgRole::Member),
            )
            .await?;
        }
        let mut changes = if role == current_role {
            Changes::default()
        } else {
            kick_workspace_browser(tx, scope, account).await?
        };
        let (target, outcome) = if let Some(role) = role {
            let principal = put_workspace_member(tx, scope, account, role).await?;
            (principal, AuditOutcome::WorkspaceMemberSet(role))
        } else {
            let Some(principal) = remove_workspace_member(tx, scope, account).await? else {
                return Ok(AuthorityEffects::membership(
                    changes,
                    scope.organization_id,
                    0,
                ));
            };
            super::fleet::detach_inaccessible(
                tx,
                scope.organization_id,
                Some(scope.workspace_id),
                Some(account),
            )
            .await?;
            (principal, AuditOutcome::WorkspaceMemberRemoved)
        };
        if role < current_role {
            if role <= Some(WorkspaceRole::Viewer) {
                revoke_workspace_oauth(tx, scope, Some(account), role.is_some()).await?;
            }
            crate::dispatch::supersede_unauthorized(
                tx,
                self.authorizer(),
                scope,
                Some(account),
                None,
            )
            .await?;
        }
        audit(tx, InviteScope::Workspace(scope), actor, target, outcome).await?;
        if promote_viewer {
            changes.extend(self.organization_changes(tx, scope.organization_id).await?);
        } else {
            changes.include(scope);
        }
        Ok(AuthorityEffects::membership(
            changes,
            scope.organization_id,
            i64::from(promote_viewer),
        ))
    }

    /// Archive or delete an additional Workspace and return its post-commit effects.
    /// Deletion preserves its scoped audit history.
    ///
    /// # Errors
    /// Rejects insufficient authority or an attempt to change the default Workspace.
    pub async fn set_workspace_lifecycle(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        change: WorkspaceLifecycle,
    ) -> Result<WorkspaceLifecycleEffects> {
        let keys = if change == WorkspaceLifecycle::Delete {
            self.lock_workspace_accounts(tx, scope, caller, true)
                .await?
        } else {
            lock_accounts(tx, &[caller.account_id]).await?;
            self.lock_org_exclusive(tx, scope.organization_id).await?;
            Vec::new()
        };
        let (action, state, outcome) = match change {
            WorkspaceLifecycle::Archive => (
                OrgAction::ManageWorkspaces,
                "archived",
                AuditOutcome::WorkspaceArchived,
            ),
            WorkspaceLifecycle::Reopen => (
                OrgAction::ManageWorkspaces,
                "active",
                AuditOutcome::WorkspaceReopened,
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
        if change != WorkspaceLifecycle::Delete {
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
        let updated = sqlx::query("UPDATE workspaces SET status = $3,
            deleted_at = CASE WHEN $3 = 'deleted' THEN statement_timestamp() END
            WHERE organization_id = $1 AND id = $2
            AND CASE WHEN $3 = 'active' THEN status = 'archived' ELSE status NOT IN ('deleted', $3) END")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(state).execute(&mut **tx).await?;
        if change == WorkspaceLifecycle::Reopen && updated.rows_affected() == 0 {
            return Err(AuthorityError::Invalid(
                "only archived Workspaces can be reopened",
            ));
        }
        let mut effects = WorkspaceLifecycleEffects::default();
        if updated.rows_affected() != 0 {
            if change == WorkspaceLifecycle::Delete {
                effects = self.retire_workspace(tx, scope, keys).await?;
                if let Some(hook) = &self.workspace_deleted {
                    hook.deleted(tx, scope).await?;
                }
            }
            if change != WorkspaceLifecycle::Reopen {
                crate::dispatch::supersede_unauthorized(tx, self.authorizer(), scope, None, None)
                    .await?;
            }
            effects
                .presence
                .extend(self.organization_changes(tx, scope.organization_id).await?);
            audit(
                tx,
                InviteScope::Organization(scope.organization_id),
                actor,
                scope.workspace_id,
                outcome,
            )
            .await?;
        }
        Ok(effects)
    }

    async fn retire_workspace(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        keys: Vec<presence::Key>,
    ) -> Result<WorkspaceLifecycleEffects> {
        let mut effects = WorkspaceLifecycleEffects::default();
        let detached = sqlx::query("UPDATE workspace_machines SET detached_at = statement_timestamp(), default_agent_id = NULL
            WHERE (organization_id, workspace_id) = ($1, $2) AND ownership_mode = 'workspace_shared' AND detached_at IS NULL")
            .bind(scope.organization_id).bind(scope.workspace_id).execute(&mut **tx).await?.rows_affected();
        if self.usage.enabled() {
            if detached != 0 {
                effects.usage.push(UsageEvent::ResourceDelta {
                    organization_id: scope.organization_id,
                    workspace_id: None,
                    resource: UsageResource::Machine,
                    delta: -i64::try_from(detached).expect("bounded fleet count"),
                });
            }
            let active_agents: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM agents WHERE (organization_id, workspace_id) = ($1, $2)
                 AND removed_at IS NULL AND disabled_at IS NULL",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .fetch_one(&mut **tx)
            .await?;
            for (resource, count) in [
                (UsageResource::Workspace, 1),
                (UsageResource::Agent, active_agents),
            ] {
                if count != 0 {
                    effects.usage.push(UsageEvent::ResourceDelta {
                        organization_id: scope.organization_id,
                        workspace_id: Some(scope.workspace_id),
                        resource,
                        delta: -count,
                    });
                }
            }
        }
        let storage = StorageChanges::capture(tx, self, [scope]).await?;
        revoke_workspace_oauth(tx, scope, None, false).await?;
        let before = presence::Before::capture(tx, keys).await?;
        sqlx::query("UPDATE ws_connections SET kick_requested_at = statement_timestamp(), kick_retry_at = statement_timestamp()
            WHERE (organization_id, workspace_id) = ($1, $2) AND kick_requested_at IS NULL")
            .bind(scope.organization_id).bind(scope.workspace_id).execute(&mut **tx).await?;
        effects.presence = before.changes(tx).await?;
        super::bump_workspace_bindings(tx, scope).await?;
        crate::files::gc::release_deleted_workspace_usage(tx, scope).await?;
        effects.usage.extend(storage.deltas(tx).await?);
        Ok(effects)
    }

    /// Update baseline Workspace data access.
    ///
    /// # Errors
    /// Rejects insufficient authority, suspension or SQL errors.
    pub async fn set_default_access(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        default_access: DefaultAccess,
    ) -> Result<()> {
        self.set_default_access_with_presence(tx, caller, scope, default_access)
            .await?;
        Ok(())
    }

    /// Apply the authority mutation and return its post-commit presence invalidations.
    ///
    /// # Errors
    /// Returns an authority or database error.
    pub async fn set_default_access_with_presence(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        default_access: DefaultAccess,
    ) -> Result<Changes> {
        self.update_workspace(tx, caller, scope, None, Some(default_access))
            .await
    }

    pub(crate) async fn update_workspace(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        new_name: Option<&str>,
        default_access: Option<DefaultAccess>,
    ) -> Result<Changes> {
        let new_name = new_name.map(name).transpose()?;
        if new_name.is_none() && default_access.is_none() {
            return Err(AuthorityError::Invalid("no Workspace fields supplied"));
        }
        let (keys, actor) = if default_access == Some(DefaultAccess::None) {
            let keys = self
                .lock_workspace_accounts(tx, scope, caller, false)
                .await?;
            let actor = self
                .authorizer()
                .workspace(tx, caller, scope, WorkspaceAction::ManagePolicy)
                .await?;
            (keys, actor)
        } else {
            lock_accounts(tx, &[caller.account_id]).await?;
            self.lock_org_exclusive(tx, scope.organization_id).await?;
            let actor = self
                .lock_workspace_actor(tx, caller, scope, WorkspaceAction::ManagePolicy, true)
                .await?;
            (Vec::new(), actor)
        };
        let mut changes = Changes::default();
        if let Some(new_name) = new_name {
            let updated = sqlx::query("UPDATE workspaces SET name = $3 WHERE (organization_id, id) = ($1, $2) AND name <> $3")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(new_name).execute(&mut **tx).await?;
            if updated.rows_affected() != 0 {
                super::bump_workspace_bindings(tx, scope).await?;
                changes.include(scope);
                audit(
                    tx,
                    InviteScope::Workspace(scope),
                    actor,
                    scope.workspace_id,
                    AuditOutcome::WorkspaceRenamed,
                )
                .await?;
            }
        }
        let Some(default_access) = default_access else {
            return Ok(changes);
        };
        let updated = sqlx::query("UPDATE workspaces SET default_access = $3 WHERE organization_id = $1 AND id = $2 AND default_access <> $3")
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(default_access)
            .execute(&mut **tx)
            .await?;
        if updated.rows_affected() != 0 {
            changes.include(scope);
            if default_access == DefaultAccess::None {
                let before = presence::Before::capture(tx, keys).await?;
                sqlx::query("UPDATE ws_connections c SET kick_requested_at = statement_timestamp(), kick_retry_at = statement_timestamp()
                    FROM organization_members om WHERE (c.organization_id, c.account_id) = (om.organization_id, om.account_id)
                    AND (c.organization_id, c.workspace_id) = ($1, $2) AND c.kind = 'browser' AND c.kick_requested_at IS NULL
                    AND om.role NOT IN ('owner', 'admin') AND c.principal_id = 'account:' || c.account_id::text")
                    .bind(scope.organization_id).bind(scope.workspace_id).execute(&mut **tx).await?;
                changes.extend(before.changes(tx).await?);
                super::fleet::detach_inaccessible(
                    tx,
                    scope.organization_id,
                    Some(scope.workspace_id),
                    None,
                )
                .await?;
            }
            if default_access != DefaultAccess::Write {
                crate::dispatch::supersede_unauthorized(tx, self.authorizer(), scope, None, None)
                    .await?;
            }
            audit(
                tx,
                InviteScope::Workspace(scope),
                actor,
                scope.workspace_id,
                AuditOutcome::WorkspaceDefaultAccessSet(default_access),
            )
            .await?;
        }
        Ok(changes)
    }

    // Bulk revocation must lock all affected accounts before the Workspace. Retry if
    // an account acquired a carrier or a grant before the Workspace lock was acquired.
    async fn lock_workspace_accounts(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: HumanCaller,
        revoke_oauth: bool,
    ) -> Result<Vec<presence::Key>> {
        loop {
            let mut locks = tx.begin().await?;
            let mut accounts: Vec<_> = presence::workspace_keys(&mut locks, scope)
                .await?
                .into_iter()
                .map(|key| key.account)
                .collect();
            accounts.push(caller.account_id);
            if revoke_oauth {
                accounts.extend(workspace_oauth_accounts(&mut locks, scope).await?);
            }
            accounts.sort_unstable();
            lock_accounts(&mut locks, &accounts).await?;
            self.lock_org_exclusive(&mut locks, scope.organization_id)
                .await?;
            if !revoke_oauth {
                self.authorizer()
                    .workspace(&mut locks, caller, scope, WorkspaceAction::ManagePolicy)
                    .await?;
                self.quota
                    .check_write_access(&mut locks, scope.organization_id)
                    .await?;
            }
            lock_workspace(&mut locks, scope).await?;
            let keys = presence::workspace_keys(&mut locks, scope).await?;
            let oauth_accounts = if revoke_oauth {
                workspace_oauth_accounts(&mut locks, scope).await?
            } else {
                Vec::new()
            };
            if oauth_accounts
                .iter()
                .all(|account| accounts.binary_search(account).is_ok())
                && keys
                    .iter()
                    .all(|key| accounts.binary_search(&key.account).is_ok())
            {
                locks.commit().await?;
                return Ok(keys);
            }
            locks.rollback().await?;
        }
    }

    /// Create a fleet scheduling Group or manage its members.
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
        let (id, _) = self
            .change_group_with_presence(tx, caller, scope, change)
            .await?;
        Ok(id)
    }

    pub(crate) async fn change_group_with_presence(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        change: GroupChange<'_>,
    ) -> Result<(Uuid, Changes)> {
        lock_accounts(tx, &[caller.account_id]).await?;
        self.lock_org_exclusive(tx, scope.organization_id).await?;
        let broadens = change.broadens(tx, scope).await?;
        let actor = self
            .lock_workspace_actor(tx, caller, scope, WorkspaceAction::ManagePolicy, broadens)
            .await?;
        let (group, outcome) = apply_group_change(tx, scope, change).await?;
        let mut changes = Changes::default();
        if let Some(outcome) = outcome {
            if matches!(
                change,
                GroupChange::Membership { present: false, .. } | GroupChange::Delete { .. }
            ) {
                crate::dispatch::supersede_unauthorized(tx, self.authorizer(), scope, None, None)
                    .await?;
            }
            changes.include(scope);
            audit(tx, InviteScope::Workspace(scope), actor, group, outcome).await?;
        }
        Ok((group, changes))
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

pub(crate) async fn org_role(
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

pub(crate) async fn put_org_member(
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

pub(super) async fn kick_workspace_browser(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    account: Uuid,
) -> Result<Changes> {
    Ok(crate::carriers::kick_browser(
        db,
        account,
        None,
        Some(scope.organization_id),
        Some(scope.workspace_id),
    )
    .await?)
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
        .bind(scope.organization_id).bind(scope.workspace_id).bind(principal).execute(&mut *db).await?;
    super::fleet::revoke_member_agents(db, scope, account).await?;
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
         WHERE w.organization_id = $1 AND m.account_id = $2 AND m.active ORDER BY w.id",
    ).bind(org).bind(account).fetch_all(&mut *db).await?;
    let scopes = affected.iter().map(|&workspace_id| WorkspaceScope {
        organization_id: org,
        workspace_id,
    });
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

pub(crate) async fn ensure_other_org_owner(
    db: &mut PgConnection,
    org: Uuid,
    excluding: Uuid,
) -> Result<()> {
    let other: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM organization_members om JOIN accounts a ON a.id = om.account_id
          WHERE om.organization_id = $1 AND om.account_id <> $2 AND om.role = 'owner' AND om.active AND a.status = 'active')",
    ).bind(org).bind(excluding).fetch_one(db).await?;
    if !other {
        return Err(AuthorityError::LastOrgOwner);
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
            JOIN workspaces w ON (w.organization_id, w.id) = (p.organization_id, p.workspace_id)
            LEFT JOIN members m ON (m.organization_id, m.workspace_id, m.id) = (p.organization_id, p.workspace_id, p.member_id) AND m.active
            LEFT JOIN agents agent ON (agent.organization_id, agent.workspace_id, agent.id) = (p.organization_id, p.workspace_id, p.agent_id) AND agent.removed_at IS NULL
            LEFT JOIN organization_members om ON (om.organization_id, om.account_id) = (p.organization_id, COALESCE(m.account_id, agent.owner_account_id))
            LEFT JOIN accounts a ON a.id = om.account_id
            WHERE (p.organization_id, p.workspace_id, p.id) = ($1, $2, $3)
              AND ((agent.ownership_mode = 'workspace_shared' AND agent.disabled_at IS NULL AND EXISTS (
                   SELECT 1 FROM workspace_machines wm
                   WHERE (wm.organization_id, wm.workspace_id, wm.machine_id) =
                         (p.organization_id, p.workspace_id, agent.machine_id) AND wm.detached_at IS NULL))
                OR (om.active AND a.status = 'active'
                  AND (m.id IS NOT NULL OR (agent.ownership_mode = 'owner_bound' AND om.role <> 'viewer' AND (
                    om.role IN ('admin', 'owner') OR w.default_access <> 'none' OR EXISTS (
                        SELECT 1 FROM members owner WHERE (owner.organization_id, owner.workspace_id, owner.account_id) =
                            (p.organization_id, p.workspace_id, agent.owner_account_id) AND owner.active))))))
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
) -> Result<(Uuid, Option<AuditOutcome<'static>>)> {
    let org = scope.organization_id;
    let ws = scope.workspace_id;
    if let GroupChange::Rename { group, .. }
    | GroupChange::Delete { group }
    | GroupChange::Membership {
        group,
        present: true,
        ..
    } = change
    {
        let existing_name: String = sqlx::query_scalar(
            "SELECT name FROM groups WHERE (organization_id, workspace_id, id) = ($1, $2, $3)",
        )
        .bind(org)
        .bind(ws)
        .bind(group)
        .fetch_optional(&mut *db)
        .await?
        .ok_or(AuthorityError::Denied)?;
        if existing_name == "default"
            && matches!(
                change,
                GroupChange::Rename { .. } | GroupChange::Delete { .. }
            )
        {
            return Err(AuthorityError::Invalid(
                "the default Group cannot be renamed or deleted",
            ));
        }
    }
    let (group, changed, outcome) = match change {
        GroupChange::Create(group_name) => {
            let group_name = custom_group_name(group_name)?;
            let group = Uuid::new_v4();
            let changed = sqlx::query("INSERT INTO groups (organization_id, workspace_id, id, name) VALUES ($1, $2, $3, $4)")
                .bind(org).bind(ws).bind(group).bind(group_name).execute(db).await?;
            (group, changed, AuditOutcome::GroupCreated)
        }
        GroupChange::Rename { group, name } => {
            let changed = sqlx::query("UPDATE groups SET name = $4 WHERE (organization_id, workspace_id, id) = ($1, $2, $3) AND name <> $4")
                .bind(org).bind(ws).bind(group).bind(custom_group_name(name)?).execute(db).await?;
            (group, changed, AuditOutcome::GroupRenamed)
        }
        GroupChange::Delete { group } => {
            sqlx::query("DELETE FROM group_principals WHERE (organization_id, workspace_id, group_id) = ($1, $2, $3)")
                .bind(org).bind(ws).bind(group).execute(&mut *db).await?;
            sqlx::query("DELETE FROM group_machines WHERE (organization_id, workspace_id, group_id) = ($1, $2, $3)")
                .bind(org).bind(ws).bind(group).execute(&mut *db).await?;
            let changed = sqlx::query(
                "DELETE FROM groups WHERE (organization_id, workspace_id, id) = ($1, $2, $3)",
            )
            .bind(org)
            .bind(ws)
            .bind(group)
            .execute(db)
            .await?;
            (group, changed, AuditOutcome::GroupDeleted)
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
    };
    Ok((group, (changed.rows_affected() != 0).then_some(outcome)))
}

fn custom_group_name(input: &str) -> Result<&str> {
    let input = name(input)?;
    if input == "default" {
        return Err(AuthorityError::Invalid(
            "the default Group name is reserved",
        ));
    }
    Ok(input)
}

async fn workspace_oauth_accounts(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar("SELECT DISTINCT g.account_id FROM oauth_grant_workspaces b
        JOIN oauth_grants g ON (g.organization_id, g.id) = (b.organization_id, b.grant_id)
        WHERE (b.organization_id, b.workspace_id) = ($1, $2) AND g.revoked_at IS NULL AND g.expires_at > clock_timestamp()")
        .bind(scope.organization_id).bind(scope.workspace_id).fetch_all(db).await?)
}

// Scope removal invalidates the entire family, including credentials already issued.
async fn revoke_workspace_oauth(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    account: Option<Uuid>,
    write_only: bool,
) -> Result<()> {
    sqlx::query(
        "UPDATE oauth_grants g SET revoked_at = clock_timestamp() FROM oauth_grant_workspaces b
        WHERE (g.organization_id, g.id) = (b.organization_id, b.grant_id)
          AND (b.organization_id, b.workspace_id) = ($1, $2) AND g.revoked_at IS NULL
          AND ($3::uuid IS NULL OR g.account_id = $3) AND (NOT $4 OR b.scope = 'write')",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(account)
    .bind(write_only)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
