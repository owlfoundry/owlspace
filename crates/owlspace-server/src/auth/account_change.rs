//! Account admission changes and the durable effects that must commit with them.

use std::time::Duration;

use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use tokio::time::Instant;
use uuid::Uuid;

use super::{
    AuthError, AuthService, Result, VerifiedSession, owlauth::ProviderReactivation,
    session::revoke_session_records,
};
use crate::{
    authority::{
        Authorizer, HumanCaller, OrgRole, WorkspaceScope, ensure_other_org_owner, lock_accounts,
        org_role,
    },
    carriers, jobs, presence,
};

/// A revision-fenced change to an account's local access.
pub enum AccountChange {
    Suspend,
    Restore(ReactivationProof),
    RevokeSessions,
}

/// Short-lived evidence for one restoration of the requested account.
pub struct ReactivationProof {
    target: Uuid,
    revision: i64,
    expires: Instant,
    provider: Option<Box<ProviderReactivation>>,
}

/// The outcome of the account change. Kicks are durable intents, not network acknowledgments.
#[derive(Clone, Copy, Debug)]
pub struct AccountChangeResult {
    pub account_id: Uuid,
    pub disabled: bool,
    pub revision: i64,
    pub sessions_revoked: u64,
    pub kicks_queued: u64,
}

/// Owns the transaction that fenced the actor and target. Dropping it rolls back the change.
pub struct AccountChangeTx<'c> {
    tx: Transaction<'c, Postgres>,
    target: Uuid,
    state: AccountState,
    auth: AuthService,
    actor_verified_until: Option<Instant>,
    change: Option<AccountChange>,
    effects: Option<Effects>,
}

#[derive(sqlx::FromRow)]
struct AccountState {
    disabled: bool,
    disabled_by_owlauth: bool,
    revision: i64,
}

pub(super) struct Effects {
    result: AccountChangeResult,
    presence: presence::Changes,
    wake: bool,
}

impl AuthService {
    /// Prepare one proof, consulting OwlAuth only for a bound account. No authority locks are held.
    ///
    /// # Errors
    /// Rejects a missing account, unavailable configuration, or stale or inactive provider identity.
    pub async fn prepare_reactivation(&self, target: Uuid) -> Result<ReactivationProof> {
        let mut tx = self.begin_read().await?;
        let state = account_state(&mut tx, target).await?;
        let binding = account_binding(&mut tx, target).await?;
        tx.commit().await?;
        let provider = match binding {
            Some((project, subject)) => Some(Box::new(
                self.prepare_provider_reactivation(project, subject).await?,
            )),
            None => None,
        };
        Ok(ReactivationProof {
            target,
            revision: state.revision,
            expires: Instant::now() + Duration::from_secs(30),
            provider,
        })
    }

    /// Take the transaction's first authority locks. The adapter checks its own policy on
    /// the returned guard before applying the change. OwlAuth actors require explicit live proof.
    ///
    /// # Errors
    /// Rejects stale or missing session, account or restoration evidence, or a database failure.
    pub async fn fence_account_change<'c>(
        &self,
        mut tx: Transaction<'c, Postgres>,
        actor: &VerifiedSession,
        target: Uuid,
        change: AccountChange,
    ) -> Result<AccountChangeTx<'c>> {
        self.lock_change_subject(&mut tx, &change).await?;
        lock_accounts(&mut tx, &[actor.account_id(), target]).await?;
        let row = self.check_session(&mut tx, actor, false).await?;
        let actor_verified_until = if row.password_version.is_none() {
            let until = actor
                .provider_verified_until
                .filter(|&expiry| Instant::now() < expiry)
                .ok_or(AuthError::ProviderUnavailable)?;
            Some(until)
        } else {
            None
        };
        self.guard_locked_change(tx, target, change, actor_verified_until)
            .await
    }

    pub(crate) async fn host_account_change(
        &self,
        target: Uuid,
        change: AccountChange,
    ) -> Result<AccountChangeResult> {
        let mut tx = self.begin().await?;
        self.lock_change_subject(&mut tx, &change).await?;
        lock_accounts(&mut tx, &[target]).await?;
        let mut guard = self.guard_locked_change(tx, target, change, None).await?;
        self.fence_fixed_account_policy(&mut guard, None).await?;
        let revision = guard.revision();
        guard.commit_applied(revision).await
    }

    pub(super) async fn fence_fixed_account_policy(
        &self,
        guard: &mut AccountChangeTx<'_>,
        actor: Option<Uuid>,
    ) -> Result<()> {
        let target = guard.target;
        let suspending_active =
            matches!(guard.change, Some(AccountChange::Suspend)) && !guard.state.disabled;
        let tx = guard.transaction();
        let org = self
            .authority
            .fixed_organization(tx)
            .await?
            .ok_or(AuthError::NotFound)?
            .organization_id;
        self.authority.lock_org_exclusive(tx, org).await?;
        if let Some(actor) = actor {
            self.require_owner(tx, HumanCaller { account_id: actor }, org)
                .await?;
        }
        // A trusted host can restore/revoke by exact UUID even if the account has no role yet.
        let role = org_role(tx, org, target).await?;
        if actor.is_some() && role.is_none() {
            return Err(AuthError::NotFound);
        }
        if suspending_active && role == Some(OrgRole::Owner) {
            ensure_other_org_owner(tx, org, target).await?;
        }
        Ok(())
    }

    async fn lock_change_subject(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        change: &AccountChange,
    ) -> Result<()> {
        if let AccountChange::Restore(proof) = change
            && let Some(provider) = &proof.provider
        {
            self.lock_reactivation_subject(tx, provider).await?;
        }
        Ok(())
    }

    // Existing grant-owner recovery holds the same subject and account locks, and
    // independently checks upstream-only eligibility before calling this transition.
    pub(super) async fn restore_locked_account(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        target: Uuid,
        proof: ReactivationProof,
    ) -> Result<Effects> {
        let state = account_state(tx, target).await?;
        proof.check(tx, target, state.revision).await?;
        change_access(
            tx,
            self.authority.authorizer(),
            target,
            &state,
            Transition::Restore(proof),
            None,
        )
        .await
    }

    async fn guard_locked_change<'c>(
        &self,
        mut tx: Transaction<'c, Postgres>,
        target: Uuid,
        change: AccountChange,
        actor_verified_until: Option<Instant>,
    ) -> Result<AccountChangeTx<'c>> {
        let state = account_state(&mut tx, target).await?;
        if let AccountChange::Restore(proof) = &change {
            proof.check(&mut tx, target, state.revision).await?;
        }
        Ok(AccountChangeTx {
            tx,
            target,
            state,
            auth: self.clone(),
            actor_verified_until,
            change: Some(change),
            effects: None,
        })
    }

    // The webhook already holds the subject, account and (in fixed mode) Organization fences.
    pub(super) async fn apply_upstream_disable(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        target: Uuid,
    ) -> Result<Effects> {
        let state = account_state(tx, target).await?;
        change_access(
            tx,
            self.authority.authorizer(),
            target,
            &state,
            Transition::Suspend { upstream: true },
            None,
        )
        .await
    }
}

impl<'c> AccountChangeTx<'c> {
    /// The same connection on which the adapter checks policy and writes dependent state.
    pub fn transaction(&mut self) -> &mut Transaction<'c, Postgres> {
        &mut self.tx
    }

    /// The target revision read under the authority lock.
    #[must_use]
    pub const fn revision(&self) -> i64 {
        self.state.revision
    }

    /// Apply once, using the caller's expected revision. An error invalidates the guard.
    ///
    /// # Errors
    /// Rejects a stale revision, a repeated apply, stale restoration proof, or a database failure.
    pub async fn apply(&mut self, expected_revision: i64) -> Result<AccountChangeResult> {
        self.effects = None;
        let change = self.change.take().ok_or(AuthError::Invalid)?;
        if expected_revision != self.state.revision {
            return Err(AuthError::Conflict);
        }
        check_actor_deadline(self.actor_verified_until)?;
        let transition = match change {
            AccountChange::Suspend => Transition::Suspend { upstream: false },
            AccountChange::Restore(proof) => {
                proof
                    .check(&mut self.tx, self.target, self.state.revision)
                    .await?;
                Transition::Restore(proof)
            }
            AccountChange::RevokeSessions => Transition::RevokeSessions,
        };
        let effects = change_access(
            &mut self.tx,
            self.auth.authority.authorizer(),
            self.target,
            &self.state,
            transition,
            self.actor_verified_until,
        )
        .await?;
        let result = effects.result;
        self.effects = Some(effects);
        Ok(result)
    }

    /// Commit one successfully applied change and publish its post-commit effects.
    ///
    /// # Errors
    /// Rejects a guard without a successful apply, or a failed database commit.
    pub async fn commit(self) -> Result<AccountChangeResult> {
        let effects = self.effects.ok_or(AuthError::Invalid)?;
        effects.commit(self.tx, &self.auth).await
    }

    pub(super) async fn commit_applied(
        mut self,
        expected_revision: i64,
    ) -> Result<AccountChangeResult> {
        self.apply(expected_revision).await?;
        self.commit().await
    }
}

impl ReactivationProof {
    async fn check(&self, tx: &mut PgConnection, target: Uuid, revision: i64) -> Result<()> {
        if self.target != target || self.revision != revision {
            return Err(AuthError::Conflict);
        }
        self.check_deadline()?;
        let binding = account_binding(tx, target).await?;
        if binding
            .as_ref()
            .map(|(project, subject)| (project.as_str(), *subject))
            != self.provider.as_deref().map(ProviderReactivation::binding)
        {
            return Err(AuthError::Conflict);
        }
        if let Some(provider) = &self.provider {
            provider.check_floor(tx).await?;
        }
        self.check_deadline()
    }

    fn check_deadline(&self) -> Result<()> {
        if Instant::now() >= self.expires {
            return Err(AuthError::Conflict);
        }
        Ok(())
    }
}

fn check_actor_deadline(deadline: Option<Instant>) -> Result<()> {
    if deadline.is_some_and(|expiry| Instant::now() >= expiry) {
        return Err(AuthError::ProviderUnavailable);
    }
    Ok(())
}

async fn account_binding(db: &mut PgConnection, target: Uuid) -> Result<Option<(String, Uuid)>> {
    let mut bindings = sqlx::query_as(
        "SELECT project_id, subject FROM identity_bindings WHERE account_id = $1 LIMIT 2",
    )
    .bind(target)
    .fetch_all(db)
    .await?;
    if bindings.len() > 1 {
        return Err(AuthError::Conflict);
    }
    Ok(bindings.pop())
}

async fn account_state(db: &mut PgConnection, target: Uuid) -> Result<AccountState> {
    sqlx::query_as("SELECT status = 'disabled' AS disabled, disabled_by_owlauth, access_revision AS revision FROM accounts WHERE id = $1")
        .bind(target).fetch_optional(db).await?.ok_or(AuthError::NotFound)
}

enum Transition {
    Suspend { upstream: bool },
    Restore(ReactivationProof),
    RevokeSessions,
}

async fn change_access(
    tx: &mut Transaction<'_, Postgres>,
    authz: Authorizer,
    target: Uuid,
    state: &AccountState,
    change: Transition,
    actor_verified_until: Option<Instant>,
) -> Result<Effects> {
    let check_deadlines = || {
        check_actor_deadline(actor_verified_until)?;
        if let Transition::Restore(proof) = &change {
            proof.check_deadline()?;
        }
        Ok::<(), AuthError>(())
    };
    let mut effects = Effects {
        result: AccountChangeResult {
            account_id: target,
            disabled: state.disabled,
            revision: state.revision,
            sessions_revoked: 0,
            kicks_queued: 0,
        },
        presence: presence::Changes::default(),
        wake: false,
    };
    let (disabled, upstream) = match &change {
        Transition::Suspend { upstream } => {
            // A new upstream projection moves the revision once, even if locally disabled,
            // but never restores eligibility for the upstream-only grant-owner path.
            if state.disabled && !upstream && !state.disabled_by_owlauth {
                return Ok(effects);
            }
            (
                true,
                *upstream && (!state.disabled || state.disabled_by_owlauth),
            )
        }
        Transition::Restore(_) => {
            if !state.disabled {
                return Ok(effects);
            }
            (false, false)
        }
        Transition::RevokeSessions => (state.disabled, state.disabled_by_owlauth),
    };
    // A pre-upgrade suspension did not fence direct claims or unused enrollment
    // artifacts. Finish those effects while still disabled before restoring access.
    let fence_work = !matches!(change, Transition::RevokeSessions);
    // Account locks stabilize admission of affected carriers and work. Lock the whole
    // Workspace union before marking even the first carrier or changing a claim.
    let browsers = presence::account_keys(tx, target, None, None, None, false).await?;
    let workspaces = if fence_work {
        affected_workspaces(tx, target).await?
    } else {
        Vec::new()
    };
    let workspace_ids: Vec<_> = browsers
        .iter()
        .map(|key| key.workspace_id)
        .chain(workspaces.iter().map(|&(_, workspace)| workspace))
        .collect();
    presence::lock_workspace_ids(tx, &workspace_ids).await?;
    check_deadlines()?;
    // Capture the Browser presence edge while the account still has read authority.
    let (presence, kicks) =
        carriers::kick_browser_locked(tx, target, None, None, None, browsers).await?;
    if disabled && !state.disabled {
        check_deadlines()?;
        // Supersession must see the new lack of authority in this same transaction.
        sqlx::query("UPDATE accounts SET status='disabled' WHERE id=$1")
            .bind(target)
            .execute(&mut **tx)
            .await?;
    }
    effects.presence = presence;
    effects.result.kicks_queued = kicks;
    effects.result.sessions_revoked = revoke_session_records(tx, target, None).await?;
    if fence_work {
        effects.result.kicks_queued += carriers::kick_owned_machines(tx, target, None).await?;
        revoke_credentials(tx, target).await?;
        for (organization_id, workspace_id) in workspaces {
            let scope = WorkspaceScope {
                organization_id,
                workspace_id,
            };
            crate::kanban::fence_direct_account_claims(tx, scope, target).await?;
            effects.wake |=
                crate::dispatch::supersede_unauthorized(tx, authz, scope, Some(target), None)
                    .await?;
        }
    }
    check_deadlines()?;
    if let Transition::Restore(proof) = &change
        && let Some(provider) = &proof.provider
    {
        provider.apply_projection(tx, target).await?;
    }
    check_deadlines()?;
    effects.result.revision = sqlx::query_scalar(
        "UPDATE accounts SET status = $2, disabled_by_owlauth = $3,
        access_revision = access_revision + 1 WHERE id = $1 RETURNING access_revision",
    )
    .bind(target)
    .bind(if disabled { "disabled" } else { "active" })
    .bind(upstream)
    .fetch_one(&mut **tx)
    .await?;
    effects.result.disabled = disabled;
    effects.wake |= effects.result.kicks_queued != 0;
    Ok(effects)
}

async fn affected_workspaces(db: &mut PgConnection, target: Uuid) -> Result<Vec<(Uuid, Uuid)>> {
    Ok(sqlx::query_as("SELECT c.organization_id, c.workspace_id FROM ws_connections c
        JOIN machines m ON (m.organization_id,m.id)=(c.organization_id,c.machine_id)
        WHERE c.kind='machine' AND c.kick_requested_at IS NULL AND m.owner_account_id=$1
        UNION
        SELECT d.organization_id,d.workspace_id FROM deliveries d
        JOIN agents a ON (a.organization_id,a.workspace_id,a.id)=(d.organization_id,d.workspace_id,d.target_agent_id)
        LEFT JOIN agents actor ON (actor.organization_id,actor.workspace_id,actor.id)=(d.organization_id,d.workspace_id,d.authorizer_principal_id)
        LEFT JOIN principals p ON (p.organization_id,p.workspace_id,p.id)=(d.organization_id,d.workspace_id,d.authorizer_principal_id)
        LEFT JOIN members m ON (m.organization_id,m.workspace_id,m.id)=(p.organization_id,p.workspace_id,p.member_id)
        WHERE d.state IN ('pending','offered','receipted','claimed','parked')
            AND $1 IN (a.owner_account_id,actor.owner_account_id,m.account_id,d.authorizer_account_id)
        UNION
        SELECT wc.organization_id,wc.workspace_id FROM work_claims wc
        JOIN agents a ON (a.organization_id,a.workspace_id,a.id)=(wc.organization_id,wc.workspace_id,wc.agent_id)
        LEFT JOIN agents actor ON (actor.organization_id,actor.workspace_id,actor.id)=(wc.organization_id,wc.workspace_id,wc.authorizer_principal_id)
        LEFT JOIN principals p ON (p.organization_id,p.workspace_id,p.id)=(wc.organization_id,wc.workspace_id,wc.authorizer_principal_id)
        LEFT JOIN members m ON (m.organization_id,m.workspace_id,m.id)=(p.organization_id,p.workspace_id,p.member_id)
        WHERE wc.closed_at IS NULL AND $1 IN (a.owner_account_id,actor.owner_account_id,m.account_id,wc.authorizer_account_id)
        ORDER BY workspace_id").bind(target).fetch_all(db).await?)
}

async fn revoke_credentials(db: &mut PgConnection, target: Uuid) -> Result<()> {
    for statement in [
        "UPDATE personal_access_tokens SET revoked_at = clock_timestamp() WHERE account_id = $1 AND revoked_at IS NULL",
        "UPDATE pat_exchange_codes SET revoked_at = clock_timestamp() WHERE account_id = $1 AND revoked_at IS NULL AND consumed_at IS NULL",
        "UPDATE oauth_grants SET revoked_at = clock_timestamp() WHERE account_id = $1 AND revoked_at IS NULL",
        "DELETE FROM password_reset_tokens WHERE account_id = $1 AND consumed_at IS NULL",
        "DELETE FROM enrollments WHERE account_id = $1 AND consumed_at IS NULL",
        "DELETE FROM agent_connect_codes WHERE issued_by_account_id = $1 AND consumed_at IS NULL",
    ] {
        sqlx::query(statement)
            .bind(target)
            .execute(&mut *db)
            .await?;
    }
    Ok(())
}

impl Effects {
    pub(super) async fn commit(
        self,
        tx: Transaction<'_, Postgres>,
        auth: &AuthService,
    ) -> Result<AccountChangeResult> {
        self.presence.commit_with_auth(tx, auth).await?;
        if self.wake {
            jobs::record_committed_wake(OffsetDateTime::now_utc());
        }
        Ok(self.result)
    }
}
