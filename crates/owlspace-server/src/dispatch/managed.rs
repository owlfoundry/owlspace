use std::{future::Future, pin::Pin};

use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    authority::{AuthorityFuture, WorkspaceScope},
    context_observations::Observation,
};

use super::{
    AttemptFence, BusinessSkipReason, ChannelInput, Claim, ClaimFence, Completion,
    CompletionOutcome, DeliveryInput, Dispatch, HeldClaim, Reconciliation, Refusal,
    TransportDisposition,
    lifecycle::{DeliveryError, Executor, Result},
};

/// Revalidate and lock a managed executor's active worker lease on Core's
/// transaction connection. Implementations must not acquire Core authority
/// locks or use network services. A successful fence is held until commit.
pub trait ManagedWorkerFence: Send + Sync {
    fn check<'a>(&'a self, db: &'a mut PgConnection, fence: ClaimFence) -> AuthorityFuture<'a, ()>;
}

#[derive(Clone, Copy)]
pub(super) enum Worker<'a> {
    Byo(Uuid),
    Managed(&'a dyn ManagedWorkerFence),
}

/// Select a bounded page in the delivery's claimed Channel and thread epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManagedHistory {
    /// Messages at or before the start of this claim, including Agent replies in a DM.
    History,
    /// The input selected for this claim, excluding messages after its upper bound.
    Increment,
}

pub type ExecutorFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Available,
    Unavailable(UnavailableReason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnavailableReason {
    Offline,
    Capacity,
    Draining,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryTransport {
    Delivered,
    Retry,
    PermanentFailure,
}

#[derive(Clone, Copy, Debug)]
pub struct ExecutionTarget {
    pub workspace: WorkspaceScope,
    pub machine_id: Uuid,
    pub agent_id: Uuid,
}

pub use owlspace_types::ws::{WakeupOffer as Offer, WakeupRoute as OfferRoute};

/// Optional delivery transport for managed Machines. Core owns admission and leases.
pub trait ManagedAgentExecutor: Send + Sync + 'static {
    fn handles_machine(&self, workspace: WorkspaceScope, machine_id: Uuid) -> bool;
    fn check_availability(&self, target: ExecutionTarget) -> ExecutorFuture<'_, Availability>;
    fn deliver(&self, offer: Offer, claim: ManagedClaim) -> ExecutorFuture<'_, DeliveryTransport>;
}

/// A capability scoped to one managed target and one attempt; it cannot claim a successor.
#[derive(Clone)]
pub struct ManagedClaim {
    pub(super) dispatch: Dispatch,
    pub(super) attempt: AttemptFence,
    pub(super) target: ExecutionTarget,
    pub(super) byo: bool,
}

impl Dispatch {
    /// Recover the capability for a persisted managed offer after restarting Core.
    /// Operations still check the target and the corresponding durable fences.
    #[must_use]
    pub fn managed_claim(
        &self,
        target: ExecutionTarget,
        attempt: AttemptFence,
    ) -> Option<ManagedClaim> {
        if target.workspace != attempt.workspace {
            return None;
        }
        self.auth
            .executor_for(target.workspace, target.machine_id, true, false)?;
        Some(ManagedClaim {
            dispatch: self.clone(),
            attempt,
            target,
            byo: false,
        })
    }

    pub(crate) fn byo_managed_claim(
        &self,
        target: ExecutionTarget,
        attempt: AttemptFence,
    ) -> Option<ManagedClaim> {
        (target.workspace == attempt.workspace).then(|| ManagedClaim {
            dispatch: self.clone(),
            attempt,
            target,
            byo: true,
        })
    }
}

impl ManagedClaim {
    #[must_use]
    pub const fn target(&self) -> ExecutionTarget {
        self.target
    }

    #[must_use]
    pub const fn attempt(&self) -> AttemptFence {
        self.attempt
    }

    pub(super) fn caller(&self) -> Executor<'static> {
        Executor::Managed {
            agent: self.target.agent_id,
            machine: self.target.machine_id,
            byo: self.byo,
        }
    }
    pub(crate) fn fence(&self, generation: Uuid) -> ClaimFence {
        ClaimFence {
            attempt: self.attempt,
            claim_generation: generation,
            carrier_epoch: None,
        }
    }

    /// Record durable acceptance of this attempt.
    /// # Errors
    /// Returns a stale attempt, live authority, or persistence error.
    pub async fn receipt(&self) -> Result<TransportDisposition> {
        self.dispatch
            .managed_transport(self.caller(), self.attempt, None, None)
            .await
    }

    /// Settle a live offered attempt without claiming or advancing its input cursor.
    /// # Errors
    /// Returns a stale attempt, authorization, replay conflict, or persistence error.
    pub async fn business_skip(
        &self,
        operation: Uuid,
        reason: BusinessSkipReason,
    ) -> Result<Completion> {
        self.dispatch
            .business_skip_as(self.caller(), self.attempt, None, operation, reason)
            .await
    }

    pub(crate) async fn receipt_cloud(&self, offer: &Offer) -> Result<TransportDisposition> {
        debug_assert!(self.byo);
        self.dispatch
            .managed_transport(self.caller(), self.attempt, None, Some(offer))
            .await
    }

    pub(crate) async fn claim_cloud(&self, worker: Uuid) -> Result<Option<HeldClaim>> {
        debug_assert!(self.byo);
        Ok(self
            .dispatch
            .claim_with_worker(
                self.caller(),
                self.attempt,
                None,
                None,
                Some(Worker::Byo(worker)),
            )
            .await?
            .map(|claim| claim.lease))
    }

    /// Refuse or defer this attempt before local acceptance.
    /// # Errors
    /// Returns a stale attempt, live authority, or persistence error.
    pub async fn not_accepted(&self, refusal: Refusal) -> Result<TransportDisposition> {
        self.dispatch
            .managed_transport(self.caller(), self.attempt, Some(refusal), None)
            .await
    }

    /// # Errors
    /// Returns a stale attempt, live authority, or persistence error.
    pub async fn claim(&self) -> Result<Claim> {
        self.dispatch
            .claim_as(self.caller(), self.attempt, None, None)
            .await
    }

    /// Claim using a worker lease checked inside the Core claim transaction.
    /// # Errors
    /// Returns a stale attempt or worker lease, denied authority, or persistence error.
    pub async fn claim_fenced(&self, worker: &dyn ManagedWorkerFence) -> Result<Claim> {
        let claim = self
            .dispatch
            .claim_with_worker(
                self.caller(),
                self.attempt,
                None,
                None,
                Some(Worker::Managed(worker)),
            )
            .await?;
        let Some(claim) = claim else {
            return Ok(Claim::Redundant);
        };
        Ok(Claim::Held {
            lease: claim.lease,
            input: claim.input.ok_or(DeliveryError::Stale)?,
        })
    }

    /// # Errors
    /// Returns an authority or persistence error.
    pub async fn reconcile(&self) -> Result<Reconciliation> {
        self.dispatch
            .reconcile_as(self.caller(), self.attempt)
            .await
    }

    /// # Errors
    /// Returns a stale claim, live authority, or persistence error.
    pub async fn renew(&self, generation: Uuid, running: bool) -> Result<HeldClaim> {
        self.dispatch
            .observe(
                self.caller(),
                self.fence(generation),
                true,
                running,
                None,
                None,
            )
            .await
    }

    pub(crate) async fn renew_cloud(
        &self,
        generation: Uuid,
        running: bool,
        worker: Uuid,
    ) -> Result<HeldClaim> {
        debug_assert!(self.byo);
        self.dispatch
            .observe(
                self.caller(),
                self.fence(generation),
                true,
                running,
                None,
                Some(Worker::Byo(worker)),
            )
            .await
    }

    /// Renew a Workspace-owned claim under the same transaction as the worker lease check.
    /// # Errors
    /// Returns a stale claim or worker lease, denied authority, or persistence error.
    pub async fn renew_fenced(
        &self,
        generation: Uuid,
        running: bool,
        worker: &dyn ManagedWorkerFence,
    ) -> Result<HeldClaim> {
        self.dispatch
            .observe(
                self.caller(),
                self.fence(generation),
                true,
                running,
                None,
                Some(Worker::Managed(worker)),
            )
            .await
    }

    /// # Errors
    /// Returns a stale claim, live authority, or persistence error.
    pub async fn report(&self, generation: Uuid) -> Result<()> {
        self.dispatch
            .observe(
                self.caller(),
                self.fence(generation),
                false,
                true,
                None,
                None,
            )
            .await
            .map(|_| ())
    }

    /// Report progress with a live worker lease without extending the Core claim.
    /// # Errors
    /// Returns a stale claim or worker lease, denied authority, or persistence error.
    pub async fn report_fenced(
        &self,
        generation: Uuid,
        worker: &dyn ManagedWorkerFence,
    ) -> Result<()> {
        self.dispatch
            .observe(
                self.caller(),
                self.fence(generation),
                false,
                true,
                None,
                Some(Worker::Managed(worker)),
            )
            .await
            .map(|_| ())
    }

    /// Read the claimed discussion's bounded visible history or fixed incremental range.
    /// # Errors
    /// Returns a stale claim or worker lease, invalid page, or denied authority.
    pub async fn read_history(
        &self,
        generation: Uuid,
        worker: &dyn ManagedWorkerFence,
        segment: ManagedHistory,
        after: Option<i64>,
        limit: i64,
    ) -> Result<ChannelInput> {
        self.dispatch
            .read_managed_history(
                self.caller(),
                self.fence(generation),
                worker,
                segment,
                after,
                limit,
            )
            .await
    }

    /// # Errors
    /// Returns a stale claim, live authority, replay conflict, or persistence error.
    pub async fn complete(
        &self,
        generation: Uuid,
        operation: Uuid,
        outcome: CompletionOutcome,
    ) -> Result<Completion> {
        self.dispatch
            .complete_as(
                self.caller(),
                self.fence(generation),
                operation,
                outcome,
                None,
            )
            .await
    }

    pub(crate) async fn complete_cloud(
        &self,
        generation: Uuid,
        operation: Uuid,
        outcome: CompletionOutcome,
        worker: Uuid,
    ) -> Result<Completion> {
        debug_assert!(self.byo);
        self.dispatch
            .complete_as(
                self.caller(),
                self.fence(generation),
                operation,
                outcome,
                Some(worker),
            )
            .await
    }

    /// Send an Inbox notice from the current automation claim.
    /// # Errors
    /// Returns a stale claim, authorization, validation, rate limit, or persistence error.
    pub async fn notify(
        &self,
        generation: Uuid,
        summary: &str,
        title: Option<&str>,
        needs_attention: bool,
        idempotency_key: &str,
    ) -> Result<Uuid> {
        self.dispatch
            .notify_run(
                self.caller(),
                self.fence(generation),
                crate::kanban::Notify {
                    title,
                    body: summary,
                    idempotency_key,
                },
                needs_attention,
            )
            .await
    }

    /// # Errors
    /// Returns a stale claim, invalid page, live authority, or persistence error.
    pub async fn read_delivery_input(
        &self,
        generation: Uuid,
        after: Option<i64>,
        limit: i64,
    ) -> Result<DeliveryInput> {
        self.dispatch
            .read_held_input(self.caller(), self.fence(generation), after, limit)
            .await
    }

    /// Rebuild the held delivery's input with its original claimed range after worker adoption.
    /// This does not advance the discussion cursor or create a new claim.
    ///
    /// # Errors
    /// Returns a stale claim or worker lease, invalid page, or denied authority.
    pub async fn read_delivery_input_fenced(
        &self,
        generation: Uuid,
        worker: &dyn ManagedWorkerFence,
        after: Option<i64>,
        limit: i64,
    ) -> Result<DeliveryInput> {
        self.dispatch
            .read_managed_input(
                self.caller(),
                self.fence(generation),
                worker,
                (after, limit),
            )
            .await
    }

    pub(crate) async fn read_cloud_input(
        &self,
        generation: Uuid,
        after: Option<i64>,
        limit: i64,
    ) -> Result<(DeliveryInput, Vec<Observation>)> {
        debug_assert!(self.byo);
        self.dispatch
            .read_input_snapshot(self.caller(), self.fence(generation), after, limit)
            .await
    }
}
