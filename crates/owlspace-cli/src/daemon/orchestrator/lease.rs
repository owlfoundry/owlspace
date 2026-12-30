use std::{sync::Arc, time::Duration};

use ::time::OffsetDateTime;
use owlspace_client::{ClientError, DeliveryInputQuery};
use owlspace_types::dispatch::{
    CompleteDelivery, DeliveryClaimFence, DeliveryFailureReason, DeliveryInput, DeliveryOutcome,
    DeliveryReconciliation, ReconcileDelivery, RenewDelivery,
};
use tokio::time::{self, Instant};
use uuid::Uuid;

use crate::{
    daemon::runtime::TurnInput,
    state::{AttemptKey, PendingOutcome, StateResult},
};

use super::{AgentClient, Context};

pub(super) const REQUEST: Duration = Duration::from_secs(20);
pub(super) const RENEW: Duration = Duration::from_secs(25);
// Start stopping early on a missed heartbeat, and keep a separate hard cutoff
// for an in-flight renewal so it cannot spend the native cleanup reserve.
const STOP_MARGIN: ::time::Duration = ::time::Duration::seconds(65);
pub(super) const CLEANUP_RESERVE: ::time::Duration = ::time::Duration::seconds(25);

fn fence(key: AttemptKey, claim_generation: Uuid, carrier_epoch: i64) -> DeliveryClaimFence {
    DeliveryClaimFence {
        attempt_generation: key.attempt_generation,
        claim_generation,
        carrier_epoch,
    }
}

pub(super) fn closed(error: &ClientError) -> bool {
    matches!(
        error,
        ClientError::NotFound | ClientError::Auth(_) | ClientError::CredentialScope
    ) || conflict(error, "routing_stale")
}

pub(super) fn conflict(error: &ClientError, code: &str) -> bool {
    matches!(error, ClientError::Conflict(details) if details.code() == Some(code))
}

pub(super) async fn request<T>(
    future: impl Future<Output = Result<T, ClientError>>,
) -> Result<T, ClientError> {
    time::timeout(REQUEST, future)
        .await
        .unwrap_or(Err(ClientError::Transport))
}

pub(super) async fn reconcile(
    client: &AgentClient,
    key: AttemptKey,
) -> Result<DeliveryReconciliation, ClientError> {
    request(client.reconcile_delivery(
        key.delivery_id,
        &ReconcileDelivery {
            attempt_generation: key.attempt_generation,
        },
    ))
    .await
}

pub(super) fn settle(context: &Context, key: AttemptKey) {
    let _ = context.update_ledger(|ledger| ledger.settle(key));
}

pub(super) async fn replay(
    context: &Context,
    key: AttemptKey,
    client: &AgentClient,
    claim: Uuid,
    pending: PendingOutcome,
) {
    let Some(epoch) = context.epoch(key.workspace_id) else {
        return;
    };
    let done = request(client.complete_delivery(
        key.delivery_id,
        &CompleteDelivery {
            fence: fence(key, claim, epoch),
            terminal_operation_id: pending.operation_id,
            outcome: pending.outcome,
            failure_reason: pending.failure_reason,
        },
    ))
    .await;
    match done {
        Ok(_) => settle(context, key),
        Err(ref error) if closed(error) || conflict(error, "terminal_operation_conflict") => {
            settle(context, key);
        }
        Err(ref error)
            if conflict(error, "stale_delivery")
                && context.epoch(key.workspace_id) == Some(epoch) =>
        {
            if matches!(
                reconcile(client, key).await,
                Ok(DeliveryReconciliation::TerminalOrSuperseded)
            ) {
                settle(context, key);
            }
        }
        Err(_) => (),
    }
}

pub(super) struct Authority {
    pub(super) context: Arc<Context>,
    pub(super) client: AgentClient,
    pub(super) key: AttemptKey,
    pub(super) claim: Uuid,
    pub(super) epoch: i64,
    pub(super) run_fence: Option<Uuid>,
    pub(super) valid_until: OffsetDateTime,
}

impl Authority {
    pub(super) fn fence(&self) -> DeliveryClaimFence {
        fence(self.key, self.claim, self.epoch)
    }

    pub(super) fn stamp(&self, turn: &mut TurnInput) {
        turn.delivery_id = self.key.delivery_id;
        turn.attempt_generation = self.key.attempt_generation;
        turn.claim_generation = self.claim;
        turn.carrier_epoch = self.epoch;
        turn.run_fence = self.run_fence;
    }

    pub(super) fn persist(&self) -> StateResult<()> {
        self.context.update_ledger(|ledger| {
            ledger.record_claim(self.key, self.fence(), self.run_fence)?;
            ledger.set_lease(self.key, self.valid_until)
        })
    }

    pub(super) fn safe(&self) -> bool {
        self.valid_until > OffsetDateTime::now_utc() + STOP_MARGIN
    }

    pub(super) fn current(&self) -> bool {
        !*self.context.stop.borrow()
            && self.safe()
            && self.context.epoch(self.key.workspace_id) == Some(self.epoch)
    }

    pub(super) async fn renew(&mut self, running: bool) -> AuthorityState {
        self.renew_with_reserve(running, CLEANUP_RESERVE).await
    }

    pub(super) async fn renew_with_reserve(
        &mut self,
        running: bool,
        reserve: ::time::Duration,
    ) -> AuthorityState {
        before_lease_cutoff(self.valid_until, reserve, self.renew_inner(running)).await
    }

    async fn renew_inner(&mut self, running: bool) -> AuthorityState {
        let Some(epoch) = self.context.epoch(self.key.workspace_id) else {
            return AuthorityState::Retry;
        };
        if epoch != self.epoch {
            match reconcile(&self.client, self.key).await {
                Ok(DeliveryReconciliation::HeldByCaller { lease })
                    if lease.claim_generation == self.claim
                        && lease.run_fence == self.run_fence => {}
                Ok(_) => return AuthorityState::Closed,
                Err(error) if closed(&error) => return AuthorityState::Closed,
                Err(_) => return AuthorityState::Retry,
            }
        }
        let result = request(self.client.renew_delivery(
            self.key.delivery_id,
            &RenewDelivery {
                fence: fence(self.key, self.claim, epoch),
                running,
            },
        ))
        .await;
        match result {
            Ok(lease)
                if lease.claim_generation == self.claim && lease.run_fence == self.run_fence =>
            {
                self.epoch = epoch;
                self.valid_until = lease.lease_until;
                if self.persist().is_ok() {
                    AuthorityState::Held
                } else {
                    AuthorityState::Retry
                }
            }
            Ok(_) => AuthorityState::Closed,
            Err(error) if closed(&error) => AuthorityState::Closed,
            Err(error)
                if conflict(&error, "stale_delivery")
                    && self.context.epoch(self.key.workspace_id) == Some(epoch) =>
            {
                if matches!(
                    reconcile(&self.client, self.key).await,
                    Ok(DeliveryReconciliation::TerminalOrSuperseded)
                ) {
                    AuthorityState::Closed
                } else {
                    AuthorityState::Retry
                }
            }
            Err(_) => AuthorityState::Retry,
        }
    }

    pub(super) async fn confirm(&mut self, reserve: ::time::Duration) -> AuthorityState {
        if *self.context.stop.borrow() {
            return AuthorityState::Closed;
        }
        match self.renew_with_reserve(false, reserve).await {
            AuthorityState::Held if !self.current() => AuthorityState::Retry,
            state => state,
        }
    }

    pub(super) async fn confirm_idle(&mut self) -> AuthorityState {
        self.confirm(::time::Duration::ZERO).await
    }

    pub(super) async fn complete(&self, outcome: DeliveryOutcome) {
        self.complete_with_reason(outcome, None).await;
    }

    pub(super) async fn complete_with_reason(
        &self,
        outcome: DeliveryOutcome,
        failure_reason: Option<DeliveryFailureReason>,
    ) {
        let pending = PendingOutcome {
            operation_id: Uuid::new_v4(),
            outcome,
            failure_reason,
        };
        let written = self
            .context
            .update_ledger(|ledger| ledger.queue_outcome(self.key, &self.fence(), pending));
        if written.is_ok() {
            replay(&self.context, self.key, &self.client, self.claim, pending).await;
        }
    }

    pub(super) async fn channel_current(&self, channel_id: Uuid, epoch: i64) -> bool {
        matches!(self.input(None).await, Ok(DeliveryInput::Channel(channel))
            if channel.channel_id == channel_id && channel.thread_epoch == epoch)
            && self.current()
    }

    pub(super) async fn input(&self, cursor: Option<i64>) -> Result<DeliveryInput, ClientError> {
        request(self.client.delivery_input(
            self.key.delivery_id,
            &DeliveryInputQuery {
                attempt_generation: self.key.attempt_generation,
                claim_generation: self.claim,
                carrier_epoch: self.epoch,
                cursor,
            },
        ))
        .await
    }
}

pub(super) fn lease_cutoff(
    valid_until: OffsetDateTime,
    reserve: ::time::Duration,
) -> Option<Instant> {
    let remaining = Duration::try_from(valid_until - OffsetDateTime::now_utc() - reserve).ok()?;
    (!remaining.is_zero()).then(|| Instant::now() + remaining)
}

async fn before_lease_cutoff(
    valid_until: OffsetDateTime,
    reserve: ::time::Duration,
    renewal: impl Future<Output = AuthorityState>,
) -> AuthorityState {
    let Some(deadline) = lease_cutoff(valid_until, reserve) else {
        return AuthorityState::Closed;
    };
    time::timeout_at(deadline, renewal)
        .await
        .unwrap_or(AuthorityState::Closed)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum AuthorityState {
    Held,
    Retry,
    Closed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn renewal_chain_leaves_the_cleanup_reserve_intact() {
        let start = Instant::now();
        let valid_until = OffsetDateTime::now_utc() + ::time::Duration::seconds(66);
        let result = before_lease_cutoff(valid_until, CLEANUP_RESERVE, async {
            for _ in 0..3 {
                time::sleep(REQUEST).await;
            }
            AuthorityState::Held
        })
        .await;
        assert_eq!(result, AuthorityState::Closed);
        assert!(start.elapsed() >= Duration::from_secs(40));
        assert!(start.elapsed() < Duration::from_secs(42));
    }

    #[tokio::test(start_paused = true)]
    async fn recovery_can_renew_a_short_lease_before_starting_a_writer() {
        let valid_until = OffsetDateTime::now_utc() + ::time::Duration::seconds(10);
        assert!(lease_cutoff(valid_until, CLEANUP_RESERVE).is_none());
        let result = before_lease_cutoff(valid_until, ::time::Duration::ZERO, async {
            time::sleep(Duration::from_secs(1)).await;
            AuthorityState::Held
        })
        .await;
        assert_eq!(result, AuthorityState::Held);
    }
}
