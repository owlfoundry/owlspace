use std::sync::Arc;

use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService},
    authority::{AuthorityError, WorkspaceAction, WorkspaceScope, lock_workspace},
};

use super::{Agent, DeliveryError, ManagedClaim, ManagedWorkerFence, store};

/// Opaque, in-process authority for one Workspace-owned Agent's claimed tool call.
/// Core derives the principal and discussion boundary from the current delivery.
#[derive(Clone)]
pub struct ManagedToolCaller {
    claim: ManagedClaim,
    generation: Uuid,
    worker: Arc<dyn ManagedWorkerFence>,
}

#[derive(Clone, Copy)]
pub(crate) struct ToolAccess {
    pub agent: Uuid,
    pub discussion: Option<(Uuid, i64)>,
    pub authorizer: (Option<Uuid>, Option<Uuid>),
    pub interactive_account: Option<Uuid>,
}

impl ManagedToolCaller {
    pub(crate) fn new(
        claim: &ManagedClaim,
        generation: Uuid,
        worker: Arc<dyn ManagedWorkerFence>,
    ) -> Self {
        Self {
            claim: claim.clone(),
            generation,
            worker,
        }
    }

    pub(crate) const fn generation(&self) -> Uuid {
        self.generation
    }

    pub(crate) fn scope(&self) -> WorkspaceScope {
        self.claim.target().workspace
    }

    pub(crate) fn delivery_id(&self) -> Uuid {
        self.claim.attempt().delivery_id
    }

    pub(crate) fn observation_claim(&self) -> crate::context_observations::Claim {
        crate::context_observations::Claim {
            scope: self.scope(),
            delivery: self.delivery_id(),
            generation: self.generation,
        }
    }

    pub(crate) async fn instructions_in(
        &self,
        auth: &AuthService,
        tx: &mut Transaction<'_, Postgres>,
        selectors: super::context::InstructionTargets,
    ) -> Result<
        (
            Option<String>,
            Vec<crate::context_observations::Observation>,
        ),
        AuthError,
    > {
        let key = self.claim.attempt().key();
        let row = self.delivery_in(tx).await.map_err(auth_error)?;
        let targets = super::context::instruction_targets(tx, key.scope, &row).await?;
        if !selectors.within(targets) {
            return Err(AuthError::NotFound);
        }
        let provided = super::context::provided_instructions(auth, tx, key, &row)
            .await
            .map_err(auth_error)?;
        Ok(
            super::context::delivery_instructions(
                tx,
                key.scope,
                targets,
                None,
                provided.as_deref(),
            )
            .await?,
        )
    }

    async fn delivery_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> Result<store::Delivery, DeliveryError> {
        let key = self.claim.attempt().key();
        sqlx::query_as(
            "SELECT * FROM deliveries WHERE (organization_id,workspace_id,id)=($1,$2,$3) FOR UPDATE",
        )
        .bind(key.scope.organization_id)
        .bind(key.scope.workspace_id)
        .bind(key.id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(DeliveryError::NotFound)
    }

    pub(crate) async fn account_locks(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
    ) -> Result<Vec<Uuid>, AuthError> {
        if scope != self.scope() {
            return Err(AuthError::NotFound);
        }
        store::account_ids(tx, self.claim.attempt().key())
            .await
            .map_err(auth_error)
    }

    /// Open a short write-capable transaction to fence authority for a read projection.
    /// The caller's Worker may acquire its row lock on this connection.
    pub(crate) async fn begin_read<'a>(
        &self,
        auth: &'a AuthService,
        scope: WorkspaceScope,
    ) -> Result<Transaction<'a, Postgres>, AuthError> {
        let mut tx = auth.begin().await?;
        let accounts = self.account_locks(&mut tx, scope).await?;
        crate::authority::lock_accounts(&mut tx, &accounts).await?;
        lock_workspace(&mut tx, scope).await?;
        self.authorize_in(&mut tx, scope, WorkspaceAction::Read)
            .await?;
        Ok(tx)
    }

    /// Called inside the domain transaction, after account, organization and Workspace
    /// admission. For a mutation, repeat immediately before commit.
    pub(crate) async fn authorize_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        action: WorkspaceAction,
    ) -> Result<ToolAccess, AuthError> {
        self.check_in(tx, scope, action).await.map_err(auth_error)
    }

    async fn check_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        action: WorkspaceAction,
    ) -> Result<ToolAccess, DeliveryError> {
        if scope != self.scope() {
            return Err(DeliveryError::NotFound);
        }
        let fence = self.claim.fence(self.generation);
        let key = fence.attempt.key();
        let row = self.delivery_in(tx).await?;
        let dispatch = &self.claim.dispatch;
        let caller = self.claim.caller();
        dispatch.check_executor(tx, caller, key, &row).await?;
        if !store::workspace_shared(tx, key, &row).await? || row.work() {
            return Err(DeliveryError::NotFound);
        }
        dispatch.check_held(tx, caller, fence, &row, true).await?;
        let agent = Agent::load(tx, scope, row.target_agent_id)
            .await?
            .ok_or(DeliveryError::NotFound)?;
        let permission = match action {
            WorkspaceAction::Discover | WorkspaceAction::Read | WorkspaceAction::FileRead => "read",
            WorkspaceAction::Write | WorkspaceAction::FileWrite => "write",
            WorkspaceAction::AutomationWrite => "automation_write",
            _ => return Err(AuthorityError::Denied.into()),
        };
        if !agent.has(permission) {
            return Err(AuthorityError::Denied.into());
        }
        let authorizer = if row.automation() {
            (row.authorizer_account_id, row.authorizer_principal_id)
        } else {
            let authz = dispatch.auth.authority().authorizer();
            let triggerer = store::attention_triggerer(
                tx,
                authz,
                scope,
                row.attention_identity(),
                row.channel_id,
                row.target_agent_id,
            )
            .await?
            .ok_or(AuthorityError::Denied)?;
            authz
                .workspace(tx, super::human(triggerer), scope, action)
                .await?;
            (Some(triggerer), None)
        };
        dispatch
            .check_worker(tx, fence, &row, self.worker.as_ref())
            .await?;
        Ok(ToolAccess {
            agent: row.target_agent_id,
            discussion: row.channel_id.zip(row.thread_epoch),
            authorizer,
            interactive_account: (!row.automation()).then_some(authorizer.0).flatten(),
        })
    }
}

fn auth_error(error: DeliveryError) -> AuthError {
    match error {
        DeliveryError::Credential(error) => error,
        DeliveryError::Authority(error) => error.into(),
        DeliveryError::Database(error) => error.into(),
        _ => AuthError::NotFound,
    }
}
