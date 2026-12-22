use serde_json::json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    authority::{WorkspaceAction, WorkspaceScope},
    dispatch::{ReservationResult, require_managed_work_target, require_work_target},
};

use super::{
    Caller, Card, Category, DispatchAccounts, Idempotency, Kanban, KanbanError, Operation, Result,
    Revision, links::CardReference,
};

#[derive(Debug)]
pub struct DispatchReceipt {
    /// Absent when admission is suppressed. The selection still commits.
    pub delivery_id: Option<Uuid>,
    pub next_wake_at: Option<OffsetDateTime>,
}

impl Kanban<'_> {
    /// Select the execution Agent and reserve its work in the same transaction.
    /// Replaying the request never changes the selection or resets a newer pause.
    ///
    /// # Errors
    /// Returns an authority, revision, eligibility, idempotency, or database error.
    pub async fn dispatch_card(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        card: Revision,
        target: Uuid,
        key: &str,
    ) -> Result<DispatchReceipt> {
        let mut tx = self.auth.begin().await?;
        let replay_ttl = self
            .auth
            .authority()
            .workspace_replay_ttl(&mut tx, scope)
            .await?;
        let targets = DispatchAccounts::direct(CardReference::Id(card.id), [target]);
        let actor = self
            .authorize_mutation(&mut tx, scope, caller, Some(&targets))
            .await?;
        self.resolve_actor(
            &mut tx,
            scope,
            caller,
            crate::authority::WorkspaceAction::Read,
        )
        .await?;
        let mut op = self
            .operation(&mut tx, scope, actor)
            .with_replay_ttl(replay_ttl);
        let managed_access = if let Caller::Managed(managed) = caller {
            let access = managed
                .authorize_in(op.tx, scope, WorkspaceAction::Write)
                .await?;
            require_managed_work_target(op.tx, op.authz, scope, access, target).await?;
            Some(access)
        } else {
            None
        };
        let request = Idempotency::new(scope, actor, "card_dispatch", key, &(card, target))?;
        if let Some(id) = request.replay(op.tx).await? {
            return Ok(DispatchReceipt {
                delivery_id: (!id.is_nil()).then_some(id),
                next_wake_at: None,
            });
        }
        let mut row = op.card(card.id).await?;
        card.check(row.revision)?;
        if row.category != Category::Ready || !op.prerequisites_met(card.id, None).await? {
            return Err(KanbanError::Invalid(
                "dispatch requires a ready eligible Card",
            ));
        }
        if managed_access.is_none() {
            require_work_target(op.tx, op.authz, scope, actor.initiator(), target).await?;
        }
        select_execution(
            &mut op,
            &mut row,
            target,
            managed_access.map(|a| a.authorizer),
        )
        .await?;
        let (outcome, effects) = self
            .dispatch
            .explicit_work(
                op.tx,
                op.authz,
                scope,
                card.id,
                actor.initiator(),
                op.source,
            )
            .await?;
        let delivery_id = match outcome {
            ReservationResult::Reserved(id) | ReservationResult::Existing(id) => Some(id),
            ReservationResult::Suppressed => None,
        };
        op.notices.extend(effects.notices);
        let (_, mut replay) = op.flush(self.observer).await?;
        let next_wake_at = effects
            .next_wake_at
            .into_iter()
            .chain(replay.next_wake_at)
            .min();
        replay.next_wake_at = next_wake_at;
        request
            .record(&mut tx, delivery_id.unwrap_or(Uuid::nil()))
            .await?;
        if let Caller::Managed(managed) = caller {
            let access = managed
                .authorize_in(&mut tx, scope, WorkspaceAction::Write)
                .await?;
            require_managed_work_target(
                &mut tx,
                self.auth.authority().authorizer(),
                scope,
                access,
                target,
            )
            .await?;
        }
        tx.commit().await?;
        replay.committed(scope);
        Ok(DispatchReceipt {
            delivery_id,
            next_wake_at,
        })
    }
}

impl Operation<'_, '_> {
    pub(super) async fn authorize_eligibility(&mut self, caller: Caller<'_>) -> Result<()> {
        let Caller::Managed(managed) = caller else {
            return Ok(());
        };
        let targets: std::collections::BTreeSet<_> = self
            .eligible
            .iter()
            .filter_map(|e| e.execution_agent_id)
            .collect();
        if targets.is_empty() {
            return Ok(());
        }
        // Moving a Card or releasing prerequisites can reserve work just like
        // explicit dispatch; the existing selection is not the caller's grant.
        let access = managed
            .authorize_in(self.tx, self.scope, WorkspaceAction::Write)
            .await?;
        for target in targets {
            require_managed_work_target(self.tx, self.authz, self.scope, access, target).await?;
        }
        Ok(())
    }
}

async fn select_execution(
    op: &mut Operation<'_, '_>,
    row: &mut Card,
    target: Uuid,
    managed_authorizer: Option<(Option<Uuid>, Option<Uuid>)>,
) -> Result<()> {
    let added = op.add_assignee(row.id, target).await?;
    let previous = (
        row.execution_agent_id,
        row.execution_authorizer_account_id,
        row.execution_authorizer_principal_id,
    );
    op.set_execution(row, Some(target));
    if let Some(authorizer) = managed_authorizer {
        // The Agent acts; the claim's source authorizes this selection and later retries.
        (
            row.execution_authorizer_account_id,
            row.execution_authorizer_principal_id,
        ) = authorizer;
    }
    let changed = previous
        != (
            row.execution_agent_id,
            row.execution_authorizer_account_id,
            row.execution_authorizer_principal_id,
        );
    if added || changed {
        op.save_card(row, changed).await?;
        let event = op
            .activity(
                row,
                "assignment_changed",
                json!({"added": added.then_some(target),
                "execution_agent_id": {"from": previous.0, "to": target}}),
            )
            .await?;
        op.followers(row.id, "card_assignment", event, None).await?;
    }
    Ok(())
}

pub(crate) type DeliveryEffects = (
    std::collections::BTreeSet<Uuid>,
    crate::events::ReplayEffects,
);

pub(crate) async fn claim_delivery_work(
    auth: &crate::auth::AuthService,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    scope: WorkspaceScope,
    card: Uuid,
    delivery: Uuid,
    agent: Uuid,
    (selection, replay_ttl): ((Option<Uuid>, Option<Uuid>), time::Duration),
) -> Result<(Uuid, DeliveryEffects)> {
    let actor = super::Actor {
        kind: super::ActorKind::Agent,
        account: None,
        principal: Some(agent),
        human: None,
        managed_access: None,
    };
    let service = Kanban::new(auth);
    let mut op = service
        .operation(tx, scope, actor)
        .with_replay_ttl(replay_ttl);
    let mut card = op.card(card).await?;
    let (claim, fence) = op.claim_card_as(&mut card, None, Some(selection)).await?;
    sqlx::query(
        "UPDATE deliveries SET work_claim_id=$4 WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(delivery)
    .bind(claim)
    .execute(&mut **op.tx)
    .await?;
    let effects = op.flush(service.observer).await?;
    Ok((fence, effects))
}

pub(crate) async fn fail_delivery_work(
    auth: &crate::auth::AuthService,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    scope: WorkspaceScope,
    card: Uuid,
    reason: &str,
    opener: Option<Uuid>,
    replay_ttl: time::Duration,
) -> Result<(Uuid, DeliveryEffects)> {
    let actor = opener.map_or(super::Actor::SYSTEM, |agent| super::Actor {
        kind: super::ActorKind::Agent,
        account: None,
        principal: Some(agent),
        human: None,
        managed_access: None,
    });
    let service = Kanban::new(auth);
    let mut op = service
        .operation(tx, scope, actor)
        .with_replay_ttl(replay_ttl);
    let mut card = op.card(card).await?;
    let gate = op.open_gate(&mut card, reason).await?;
    let effects = op.flush(service.observer).await?;
    Ok((gate, effects))
}

pub(crate) async fn refresh_delivery_work(
    auth: &crate::auth::AuthService,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    scope: WorkspaceScope,
    card: Uuid,
) -> Result<()> {
    let service = Kanban::new(auth);
    let op = service.operation(tx, scope, super::Actor::SYSTEM);
    sqlx::query(
        "UPDATE cards SET eligibility_generation=eligibility_generation+1
        WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(card)
    .execute(&mut **op.tx)
    .await?;
    let (_, effects) = service
        .dispatch
        .explicit_work(
            op.tx,
            op.authz,
            scope,
            card,
            crate::dispatch::Initiator::System,
            op.source,
        )
        .await?;
    crate::inbox::record_batch(op.tx, scope, effects.notices).await?;
    Ok(())
}
