use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService},
    authority::{
        AuthorityError, HumanCaller, OrgAction, WorkspaceAction, WorkspaceScope, lock_accounts,
        lock_workspace,
    },
    kanban::{Caller, Idempotency, KanbanError},
};

use super::{EffectiveGuard, GuardOverrides, guard, store::Admission};

#[derive(Debug, thiserror::Error)]
pub enum PolicyError {
    #[error(transparent)]
    Authority(#[from] AuthorityError),
    #[error(transparent)]
    Credential(#[from] AuthError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Idempotency(#[from] KanbanError),
    #[error("Loop Guard overrides changed")]
    Conflict { current: GuardOverrides },
    #[error("Loop Guard overrides must be nonnegative")]
    Negative,
    #[error("Loop Guard anchor not found")]
    NotFound,
}

impl From<crate::idempotency::Error> for PolicyError {
    fn from(error: crate::idempotency::Error) -> Self {
        KanbanError::from(error).into()
    }
}

type Result<T> = std::result::Result<T, PolicyError>;

pub struct DispatchPolicies<'a> {
    auth: &'a AuthService,
}

impl<'a> DispatchPolicies<'a> {
    #[must_use]
    pub const fn new(auth: &'a AuthService) -> Self {
        Self { auth }
    }

    /// Read Organization overrides under current administrative authority.
    /// # Errors
    /// Returns an authority or database error.
    pub async fn organization<'c>(
        &self,
        caller: impl Into<Caller<'c>>,
        organization: Uuid,
    ) -> Result<GuardOverrides> {
        let mut tx = self.auth.begin_read().await?;
        let caller = self.policy_reader(&mut tx, caller.into()).await?;
        self.auth
            .authority()
            .authorizer()
            .organization(&mut tx, caller, organization, OrgAction::ManageWorkspaces)
            .await?;
        org_values(&mut tx, organization).await
    }

    /// Replace both Organization overrides if the previous values match.
    /// # Errors
    /// Returns an authority, value, conflict, or database error.
    pub async fn set_organization<'c>(
        &self,
        caller: impl Into<Caller<'c>>,
        organization: Uuid,
        expected: GuardOverrides,
        new: GuardOverrides,
    ) -> Result<GuardOverrides> {
        validate(new)?;
        let mut tx = self.auth.begin().await?;
        let credential = caller.into();
        Self::lock_policy_caller(&mut tx, credential).await?;
        self.auth
            .authority()
            .lock_org_exclusive(&mut tx, organization)
            .await?;
        let caller = self.policy_reader(&mut tx, credential).await?;
        self.auth
            .authority()
            .authorizer()
            .organization(&mut tx, caller, organization, OrgAction::ManageWorkspaces)
            .await?;
        self.auth
            .authority()
            .check_write_access(&mut tx, organization)
            .await?;
        compare(expected, org_values(&mut tx, organization).await?)?;
        sqlx::query("UPDATE organizations SET loop_guard_warning_override=$2,loop_guard_hard_stop_override=$3 WHERE id=$1")
            .bind(organization).bind(new.warning).bind(new.hard_stop).execute(&mut *tx).await?;
        if new.hard_stop == Some(0) && expected.hard_stop != Some(0) {
            let workspaces: Vec<Uuid> = sqlx::query_scalar(
                "SELECT id FROM workspaces WHERE organization_id=$1
                AND loop_guard_hard_stop_override IS NULL ORDER BY id FOR UPDATE",
            )
            .bind(organization)
            .fetch_all(&mut *tx)
            .await?;
            for workspace_id in workspaces {
                guard::clear_disabled(
                    &mut tx,
                    WorkspaceScope {
                        organization_id: organization,
                        workspace_id,
                    },
                    None,
                    None,
                )
                .await?;
            }
        }
        tx.commit().await?;
        Ok(new)
    }

    /// Read Workspace overrides under current administrative authority.
    /// # Errors
    /// Returns an authority or database error.
    pub async fn workspace<'c>(
        &self,
        caller: impl Into<Caller<'c>>,
        scope: WorkspaceScope,
    ) -> Result<GuardOverrides> {
        let mut tx = self.auth.begin_read().await?;
        let caller = self.policy_reader(&mut tx, caller.into()).await?;
        self.auth
            .authority()
            .authorizer()
            .workspace(&mut tx, caller, scope, WorkspaceAction::ManagePolicy)
            .await?;
        workspace_values(&mut tx, scope).await
    }

    /// Replace both Workspace overrides if the previous values match.
    /// # Errors
    /// Returns an authority, value, conflict, or database error.
    pub async fn set_workspace<'c>(
        &self,
        caller: impl Into<Caller<'c>>,
        scope: WorkspaceScope,
        expected: GuardOverrides,
        new: GuardOverrides,
    ) -> Result<GuardOverrides> {
        validate(new)?;
        let mut tx = self.auth.begin().await?;
        let credential = caller.into();
        Self::lock_policy_caller(&mut tx, credential).await?;
        let authority = self.auth.authority();
        authority
            .lock_org_exclusive(&mut tx, scope.organization_id)
            .await?;
        let admission = authority
            .check_write_access(&mut tx, scope.organization_id)
            .await;
        lock_workspace(&mut tx, scope).await?;
        let caller = self.policy_reader(&mut tx, credential).await?;
        self.auth
            .authority()
            .authorizer()
            .workspace(&mut tx, caller, scope, WorkspaceAction::ManagePolicy)
            .await?;
        admission?;
        compare(expected, workspace_values(&mut tx, scope).await?)?;
        sqlx::query("UPDATE workspaces SET loop_guard_warning_override=$3,loop_guard_hard_stop_override=$4 WHERE (organization_id,id)=($1,$2)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(new.warning).bind(new.hard_stop).execute(&mut *tx).await?;
        if new.hard_stop != expected.hard_stop {
            guard::clear_disabled(&mut tx, scope, None, None).await?;
        }
        tx.commit().await?;
        Ok(new)
    }

    /// Resolve the independent thresholds and their sources for a visible Board.
    /// # Errors
    /// Returns an authority, not-found, or database error.
    pub async fn board(
        &self,
        caller: HumanCaller,
        scope: WorkspaceScope,
        board: Uuid,
    ) -> Result<EffectiveGuard> {
        let mut tx = self.auth.begin_read().await?;
        self.auth
            .authority()
            .authorizer()
            .workspace(&mut tx, caller, scope, WorkspaceAction::Read)
            .await?;
        let visible: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM boards WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND archived_at IS NULL)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(board).fetch_one(&mut *tx).await?;
        if !visible {
            return Err(PolicyError::NotFound);
        }
        Ok(guard::policy(&mut tx, scope, Some(board), None).await?)
    }

    /// Resolve the independent thresholds and their sources for a visible non-DM Channel.
    /// # Errors
    /// Returns an authority, not-found, or database error.
    pub async fn channel(
        &self,
        caller: HumanCaller,
        scope: WorkspaceScope,
        channel: Uuid,
    ) -> Result<EffectiveGuard> {
        let mut tx = self.auth.begin_read().await?;
        self.check_channel(&mut tx, caller, scope, channel, false)
            .await?;
        Ok(guard::policy(&mut tx, scope, None, Some(channel)).await?)
    }

    /// Reset a live Card's streak once per idempotency key.
    /// # Errors
    /// Returns an authority, not-found, idempotency, or database error.
    pub async fn resume_card_guard<'c>(
        &self,
        caller: impl Into<Caller<'c>>,
        scope: WorkspaceScope,
        card: Uuid,
        key: &str,
    ) -> Result<()> {
        let mut tx = self.auth.begin().await?;
        let (caller, admission) = self.resume_writer(&mut tx, caller.into(), scope).await?;
        let authz = self.auth.authority().authorizer();
        authz
            .workspace(&mut tx, caller, scope, WorkspaceAction::Read)
            .await?;
        authz
            .workspace(&mut tx, caller, scope, WorkspaceAction::Write)
            .await?;
        let visible: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM cards c JOIN boards b
            ON (b.organization_id,b.workspace_id,b.id)=(c.organization_id,c.workspace_id,c.board_id)
            WHERE (c.organization_id,c.workspace_id,c.id)=($1,$2,$3) AND c.archived_at IS NULL AND b.archived_at IS NULL)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(card).fetch_one(&mut *tx).await?;
        if !visible {
            return Err(PolicyError::NotFound);
        }
        admission?;
        resume(&mut tx, caller, scope, card, key, true).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Reset a managed non-DM Channel's streak once per idempotency key.
    /// # Errors
    /// Returns an authority, not-found, idempotency, or database error.
    pub async fn resume_channel_guard<'c>(
        &self,
        caller: impl Into<Caller<'c>>,
        scope: WorkspaceScope,
        channel: Uuid,
        key: &str,
    ) -> Result<()> {
        let mut tx = self.auth.begin().await?;
        let (caller, admission) = self.resume_writer(&mut tx, caller.into(), scope).await?;
        self.check_channel(&mut tx, caller, scope, channel, true)
            .await?;
        admission?;
        resume(&mut tx, caller, scope, channel, key, false).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn policy_reader(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: Caller<'_>,
    ) -> Result<HumanCaller> {
        match caller {
            Caller::Human(human) => Ok(human),
            Caller::Session(session) => Ok(self.auth.recheck_caller(tx, session).await?),
            Caller::Delegated(..) | Caller::Agent(_) | Caller::Managed(_) => {
                Err(AuthorityError::Denied.into())
            }
        }
    }

    async fn lock_policy_caller(
        tx: &mut Transaction<'_, Postgres>,
        caller: Caller<'_>,
    ) -> Result<()> {
        let account = match caller {
            Caller::Human(human) => human.account_id,
            Caller::Session(session) => session.account_id(),
            Caller::Delegated(..) | Caller::Agent(_) | Caller::Managed(_) => {
                return Err(AuthorityError::Denied.into());
            }
        };
        Ok(lock_accounts(tx, &[account]).await?)
    }

    async fn resume_writer(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: Caller<'_>,
        scope: WorkspaceScope,
    ) -> Result<(HumanCaller, Admission)> {
        if let Caller::Delegated(bearer, surface) = caller {
            let identity = self
                .auth
                .delegated_identity(tx, bearer, surface, scope, WorkspaceAction::Write)
                .await?;
            lock_accounts(tx, &[identity.account_id]).await?;
            let admission = self
                .auth
                .authority()
                .ensure_org_active(tx, scope.organization_id)
                .await;
            lock_workspace(tx, scope).await?;
            let live = self
                .auth
                .delegated_identity(tx, bearer, surface, scope, WorkspaceAction::Write)
                .await?;
            return Ok((super::human(live.account_id), admission));
        }
        Self::lock_policy_caller(tx, caller).await?;
        let admission = self
            .auth
            .authority()
            .ensure_org_active(tx, scope.organization_id)
            .await;
        lock_workspace(tx, scope).await?;
        Ok((self.policy_reader(tx, caller).await?, admission))
    }

    async fn check_channel(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
        channel: Uuid,
        manager: bool,
    ) -> Result<()> {
        let authz = self.auth.authority().authorizer();
        authz
            .workspace(tx, caller, scope, WorkspaceAction::Read)
            .await?;
        let visible =
            crate::channels::visible_humans(tx, authz, scope, channel, &[caller.account_id])
                .await?;
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM channels WHERE (organization_id,workspace_id,id)=($1,$2,$3)
            AND kind IN ('public','private') AND archived_at IS NULL)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).fetch_one(&mut **tx).await?;
        if visible.is_empty() || !exists {
            return Err(PolicyError::NotFound);
        }
        if manager {
            authz
                .workspace(tx, caller, scope, WorkspaceAction::Write)
                .await?;
            match authz
                .workspace(tx, caller, scope, WorkspaceAction::ManagePolicy)
                .await
            {
                Ok(_) => (),
                Err(AuthorityError::Denied) => {
                    let manager: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM channel_members
                        WHERE (organization_id,workspace_id,channel_id,account_id)=($1,$2,$3,$4) AND role='manager')")
                        .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).bind(caller.account_id).fetch_one(&mut **tx).await?;
                    if !manager {
                        return Err(AuthorityError::Denied.into());
                    }
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }
}

async fn org_values(tx: &mut Transaction<'_, Postgres>, org: Uuid) -> Result<GuardOverrides> {
    Ok(sqlx::query_as("SELECT loop_guard_warning_override AS warning,loop_guard_hard_stop_override AS hard_stop FROM organizations WHERE id=$1")
        .bind(org).fetch_one(&mut **tx).await?)
}

async fn workspace_values(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
) -> Result<GuardOverrides> {
    Ok(sqlx::query_as("SELECT loop_guard_warning_override AS warning,loop_guard_hard_stop_override AS hard_stop FROM workspaces WHERE (organization_id,id)=($1,$2)")
        .bind(scope.organization_id).bind(scope.workspace_id).fetch_one(&mut **tx).await?)
}

async fn resume(
    tx: &mut Transaction<'_, Postgres>,
    caller: HumanCaller,
    scope: WorkspaceScope,
    id: Uuid,
    key: &str,
    is_card: bool,
) -> Result<()> {
    let operation = if is_card {
        "resume_card_guard"
    } else {
        "resume_channel_guard"
    };
    let request =
        Idempotency::new_for_ids(scope, (Some(caller.account_id), None), operation, key, &id)?;
    if request.replay(tx).await?.is_none() {
        guard::reset(tx, scope, is_card.then_some(id), (!is_card).then_some(id)).await?;
        request.record(tx, id).await?;
    }
    Ok(())
}

fn validate(overrides: GuardOverrides) -> Result<()> {
    if [overrides.warning, overrides.hard_stop]
        .into_iter()
        .flatten()
        .any(|v| v < 0)
    {
        Err(PolicyError::Negative)
    } else {
        Ok(())
    }
}

fn compare(expected: GuardOverrides, current: GuardOverrides) -> Result<()> {
    if expected == current {
        Ok(())
    } else {
        Err(PolicyError::Conflict { current })
    }
}
