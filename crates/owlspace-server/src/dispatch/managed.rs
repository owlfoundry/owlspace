use std::{future::Future, pin::Pin};

use uuid::Uuid;

use crate::{authority::WorkspaceScope, context_observations::Observation};

use super::{
    AttemptFence, Claim, ClaimFence, Completion, CompletionOutcome, DeliveryInput, Dispatch,
    HeldClaim, Reconciliation, Refusal, TransportDisposition,
    lifecycle::{Executor, Result},
};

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
    fn caller(&self) -> Executor<'static> {
        Executor::Managed {
            agent: self.target.agent_id,
            machine: self.target.machine_id,
            byo: self.byo,
        }
    }
    fn fence(&self, generation: Uuid) -> ClaimFence {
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
            .claim_with_worker(self.caller(), self.attempt, None, None, Some(worker))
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
                Some(worker),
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
