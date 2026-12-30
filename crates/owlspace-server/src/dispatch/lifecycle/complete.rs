//! Settle a delivery and publish its committed effects.

use super::{
    AttemptFence, BusinessSkipReason, ClaimFence, Completion, CompletionOutcome, DeliveryError,
    Dispatch, Executor, Result, execution_carrier,
};
use crate::dispatch::store;
use crate::dispatch::store::{Key, Policy};
use crate::kanban;
use owlspace_types::dispatch::DeliveryFailureReason;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

impl Dispatch {
    /// Settle one claim. An identical terminal operation can be replayed after settlement.
    /// # Errors
    /// Returns a masked authority, stale fence, conflicting replay, or persistence error.
    pub async fn complete(
        &self,
        bearer: &str,
        fence: ClaimFence,
        operation: Uuid,
        outcome: CompletionOutcome,
    ) -> Result<Completion> {
        self.complete_as(Executor::Agent(bearer), fence, operation, outcome, None)
            .await
    }

    /// Settle one claim with an optional local failure diagnostic.
    /// # Errors
    /// Returns a masked authority, stale fence, invalid reason, replay conflict or persistence error.
    pub async fn complete_with_failure_reason(
        &self,
        bearer: &str,
        fence: ClaimFence,
        operation: Uuid,
        outcome: CompletionOutcome,
        failure_reason: Option<DeliveryFailureReason>,
    ) -> Result<Completion> {
        self.complete_as_with_reason(
            Executor::Agent(bearer),
            fence,
            operation,
            outcome,
            None,
            failure_reason,
        )
        .await
    }

    pub(in crate::dispatch) async fn complete_as(
        &self,
        caller: Executor<'_>,
        fence: ClaimFence,
        operation: Uuid,
        outcome: CompletionOutcome,
        worker: Option<Uuid>,
    ) -> Result<Completion> {
        self.complete_as_with_reason(caller, fence, operation, outcome, worker, None)
            .await
    }

    async fn complete_as_with_reason(
        &self,
        caller: Executor<'_>,
        fence: ClaimFence,
        operation: Uuid,
        outcome: CompletionOutcome,
        worker: Option<Uuid>,
        diagnostic: Option<DeliveryFailureReason>,
    ) -> Result<Completion> {
        if let CompletionOutcome::BusinessSkip(reason) = outcome {
            return self
                .business_skip_as(
                    caller,
                    fence.attempt,
                    Some(fence.claim_generation),
                    operation,
                    reason,
                )
                .await;
        }
        let k = fence.attempt.key();
        let failure_reason = outcome.failure_reason();
        let (mut tx, d, admission) = self
            .agent_tx(
                caller,
                k,
                if failure_reason.is_some() {
                    Policy::Replay { check_write: true }
                } else {
                    Policy::Write
                },
            )
            .await?;
        if !store::authority(&self.auth, &mut tx, k, &d).await? {
            return Err(DeliveryError::NotFound);
        }
        if d.attempt_generation != fence.attempt.attempt_generation
            || d.claim_generation != Some(fence.claim_generation)
        {
            return Err(DeliveryError::Stale);
        }
        if let Some(worker) = worker
            && !crate::cloud_agents::fence_worker_mutation(&mut tx, fence, worker, true).await?
        {
            return Err(DeliveryError::Stale);
        }
        execution_carrier(&mut tx, k, &d, caller, fence.carrier_epoch, true).await?;
        if diagnostic.is_some() && (outcome != CompletionOutcome::Failed || !d.local()) {
            return Err(DeliveryError::InvalidFailureReason);
        }
        let hash = completion_hash(fence, outcome, d.local())?;
        if let Some(retained) = d.terminal_operation_id {
            if retained != operation || d.terminal_request_hash.as_deref() != Some(hash.as_slice())
            {
                return Err(DeliveryError::TerminalConflict);
            }
            return d
                .terminal_disposition
                .map(|v| v.0)
                .ok_or(DeliveryError::Stale);
        }
        let anchor = store::anchor(&mut tx, k, &d)
            .await?
            .ok_or(DeliveryError::Stale)?;
        let now = store::now(&mut tx).await?;
        if !d.claimed(now) {
            return Err(DeliveryError::Stale);
        }
        admission.write?;
        let (gate_id, effects) = if let Some(reason) = diagnostic
            .map(DeliveryFailureReason::as_str)
            .or(failure_reason)
        {
            self.fail(
                &mut tx,
                k,
                &d,
                &anchor,
                reason,
                (Some(d.target_agent_id), admission.replay_ttl),
            )
            .await?
        } else {
            store::terminal(&mut tx, k, "succeeded", "completed").await?;
            if d.automation() {
                crate::dispatch::automation::settle(
                    &self.auth,
                    &mut tx,
                    k,
                    &d,
                    "succeeded",
                    "completed",
                )
                .await?;
            }
            (None, kanban::DeliveryEffects::default())
        };
        let done = Completion { outcome, gate_id };
        save_completion(&mut tx, k, operation, hash.as_slice(), done).await?;
        tx.commit().await?;
        self.committed_effects(k.scope, now, effects).await;
        Ok(done)
    }

    pub(in crate::dispatch) async fn business_skip_as(
        &self,
        caller: Executor<'_>,
        attempt: AttemptFence,
        generation: Option<Uuid>,
        operation: Uuid,
        reason: BusinessSkipReason,
    ) -> Result<Completion> {
        if !matches!(caller, Executor::Managed { byo: false, .. }) {
            return Err(DeliveryError::NotFound);
        }
        let k = attempt.key();
        let (mut tx, d, admission) = self
            .agent_tx(caller, k, Policy::Replay { check_write: false })
            .await?;
        if d.work()
            || !store::workspace_shared(&mut tx, k, &d).await?
            || !store::authority(&self.auth, &mut tx, k, &d).await?
        {
            return Err(DeliveryError::NotFound);
        }
        if d.attempt_generation != attempt.attempt_generation || d.claim_generation != generation {
            return Err(DeliveryError::Stale);
        }
        let mut hash = Sha256::new();
        hash.update(k.id.as_bytes());
        hash.update(attempt.attempt_generation.to_be_bytes());
        if let Some(generation) = generation {
            hash.update(b"post_claim");
            hash.update(generation.as_bytes());
        } else {
            hash.update(b"pre_claim");
        }
        hash.update(reason.code().as_bytes());
        let hash = hash.finalize();
        if let Some(retained) = d.terminal_operation_id {
            if retained != operation || d.terminal_request_hash.as_deref() != Some(hash.as_slice())
            {
                return Err(DeliveryError::TerminalConflict);
            }
            return d
                .terminal_disposition
                .map(|v| v.0)
                .ok_or(DeliveryError::Stale);
        }
        let anchor = store::anchor(&mut tx, k, &d)
            .await?
            .ok_or(DeliveryError::Stale)?;
        let now = store::now(&mut tx).await?;
        if generation.is_some() {
            if !d.claimed(now) || !store::current_thread_epoch(&mut tx, k, &d).await? {
                return Err(DeliveryError::Stale);
            }
        } else {
            if d.state != "offered" {
                return Err(DeliveryError::Stale);
            }
            if !d.claimable(now) {
                let (_, effects) = self
                    .fail(
                        &mut tx,
                        k,
                        &d,
                        &anchor,
                        "claim_deadline_expired",
                        (None, admission.replay_ttl),
                    )
                    .await?;
                tx.commit().await?;
                self.committed_effects(k.scope, now, effects).await;
                return Err(DeliveryError::Stale);
            }
        }
        let reason_code = reason.code();
        store::terminal(&mut tx, k, "failed", reason_code).await?;
        let effects = if d.automation() {
            crate::dispatch::automation::settle(
                &self.auth,
                &mut tx,
                k,
                &d,
                "superseded",
                reason_code,
            )
            .await?
        } else {
            store::attention_failure(&self.auth, &mut tx, k, &d, &anchor, reason_code).await?
        };
        let done = Completion {
            outcome: CompletionOutcome::BusinessSkip(reason),
            gate_id: None,
        };
        save_completion(&mut tx, k, operation, hash.as_slice(), done).await?;
        tx.commit().await?;
        self.committed_effects(k.scope, now, effects).await;
        Ok(done)
    }
}

fn completion_hash(fence: ClaimFence, outcome: CompletionOutcome, local: bool) -> Result<[u8; 32]> {
    let reason = match outcome {
        CompletionOutcome::Succeeded => "succeeded",
        CompletionOutcome::Failed => "failed",
        CompletionOutcome::FoldersUnavailable | CompletionOutcome::MultiRootUnsupported => {
            if !local {
                return Err(DeliveryError::Stale);
            }
            outcome.failure_reason().expect("folder failure reason")
        }
        CompletionOutcome::BusinessSkip(_) => unreachable!("business skips settle separately"),
    };
    let mut hash = Sha256::new();
    hash.update(fence.attempt.delivery_id.as_bytes());
    hash.update(fence.attempt.attempt_generation.to_be_bytes());
    hash.update(fence.claim_generation.as_bytes());
    hash.update(reason);
    Ok(hash.finalize().into())
}

async fn save_completion(
    tx: &mut Transaction<'_, Postgres>,
    k: Key,
    operation: Uuid,
    hash: &[u8],
    done: Completion,
) -> Result<()> {
    let business_skip = matches!(done.outcome, CompletionOutcome::BusinessSkip(_));
    let saved = sqlx::query("UPDATE deliveries SET terminal_operation_id=$4,terminal_request_hash=$5,terminal_disposition=$6,
        outcome=CASE WHEN $7 THEN 'business_skip' ELSE outcome END
        WHERE (organization_id,workspace_id,id)=($1,$2,$3)")
        .bind(k.scope.organization_id).bind(k.scope.workspace_id).bind(k.id).bind(operation)
        .bind(hash).bind(sqlx::types::Json(done)).bind(business_skip).execute(&mut **tx).await;
    if let Err(sqlx::Error::Database(error)) = &saved
        && error.is_unique_violation()
        && error.constraint() == Some("deliveries_terminal_op_idx")
    {
        return Err(DeliveryError::TerminalConflict);
    }
    saved?;
    Ok(())
}
