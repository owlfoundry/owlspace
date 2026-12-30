use std::{future::Future, pin::Pin};

use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    authority::{AuthorityFuture, WorkspaceScope},
    context_observations::Observation,
};

use super::{
    AttemptFence, AttentionBlocker, BusinessSkipReason, ChannelInput, Claim, ClaimFence,
    Completion, CompletionOutcome, DeliveryInput, Dispatch, HeldClaim, Reconciliation, Refusal,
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

/// Durable liveness of the exact attempt, independent of current target authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManagedAttemptState {
    Open,
    Held {
        claim_generation: Uuid,
    },
    /// Missing, replaced, terminal, parked, or past its claim/lease deadline.
    Closed,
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

pub(super) async fn attention_blocker_in(
    db: &mut PgConnection,
    attempt: AttemptFence,
    target: ExecutionTarget,
    expected: Option<AttentionBlocker>,
    same_epoch: bool,
) -> Result<Option<AttentionBlocker>> {
    Ok(sqlx::query_as(
        "SELECT old.id AS delivery_id,old.claim_generation
         FROM deliveries n JOIN deliveries old
           ON (old.organization_id,old.workspace_id,old.channel_id,old.target_agent_id)
            = (n.organization_id,n.workspace_id,n.channel_id,n.target_agent_id)
         WHERE (n.organization_id,n.workspace_id,n.id,n.attempt_generation,n.machine_id,n.target_agent_id)
             = ($1,$2,$3,$4,$5,$6)
           AND old.purpose = 'attention' AND old.id <> n.id
           AND old.state = 'claimed' AND old.lease_until > clock_timestamp()
           AND ($7::uuid IS NULL OR (old.id,old.claim_generation) = ($7,$8))
           AND (NOT $9 OR (n.purpose = 'attention' AND old.thread_epoch = n.thread_epoch))
         ORDER BY old.reserved_at,old.id LIMIT 1",
    )
    .bind(attempt.workspace.organization_id)
    .bind(attempt.workspace.workspace_id)
    .bind(attempt.delivery_id)
    .bind(attempt.attempt_generation)
    .bind(target.machine_id)
    .bind(target.agent_id)
    .bind(expected.map(|blocker| blocker.delivery_id))
    .bind(expected.map(|blocker| blocker.claim_generation))
    .bind(same_epoch)
    .fetch_optional(db)
    .await?)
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

    /// Inspect this attempt's durable state for settlement, even after authority is
    /// revoked. This returns no input and confers no right to claim or renew.
    ///
    /// # Errors
    /// Returns a database error if the state cannot be read.
    pub async fn inspect_attempt(&self) -> Result<ManagedAttemptState> {
        let mut db = self.dispatch.auth.begin_read().await?;
        let row: Option<(bool, Option<Uuid>)> = sqlx::query_as(
            "SELECT ((state IN ('offered','receipted') AND claim_by > statement_timestamp())
                       OR (state = 'claimed' AND lease_until > statement_timestamp())) IS TRUE,
                    CASE WHEN state = 'claimed' THEN claim_generation END
             FROM deliveries
             WHERE (organization_id,workspace_id,id,attempt_generation,machine_id,target_agent_id)
                = ($1,$2,$3,$4,$5,$6)",
        )
        .bind(self.attempt.workspace.organization_id)
        .bind(self.attempt.workspace.workspace_id)
        .bind(self.attempt.delivery_id)
        .bind(self.attempt.attempt_generation)
        .bind(self.target.machine_id)
        .bind(self.target.agent_id)
        .fetch_optional(&mut *db)
        .await?;
        Ok(match row {
            Some((true, Some(claim_generation))) => ManagedAttemptState::Held { claim_generation },
            Some((true, None)) => ManagedAttemptState::Open,
            _ => ManagedAttemptState::Closed,
        })
    }

    /// Find a live attention blocker in this exact Channel attempt's thread epoch.
    /// Revalidate through [`Self::not_accepted`] before parking the attempt.
    ///
    /// # Errors
    /// Returns a database error if the blocker cannot be read.
    pub async fn attention_blocker(&self) -> Result<Option<AttentionBlocker>> {
        let mut db = self.dispatch.auth.begin_read().await?;
        attention_blocker_in(&mut db, self.attempt, self.target, None, true).await
    }

    /// Find older live claims that this receipted or parked follow-up may steer.
    /// Channel input must advance the claimed cursor in the live thread epoch;
    /// Card input must be a newer reservation on the same Card. Both require the
    /// same human actor and authorizer. A parked offer only steers its exact blocker.
    /// Use the returned delivery and claim generations to fence any downstream
    /// stop signal. This is a read-only observation, not authority to handle input.
    ///
    /// # Errors
    /// Returns a database error if the candidates cannot be read.
    pub async fn steering_targets_in(
        &self,
        db: &mut PgConnection,
    ) -> Result<Vec<AttentionBlocker>> {
        Ok(sqlx::query_as(
            "SELECT old.id AS delivery_id,old.claim_generation
             FROM deliveries n JOIN deliveries old
               ON (old.organization_id,old.workspace_id,old.target_agent_id) =
                  (n.organization_id,n.workspace_id,n.target_agent_id)
             LEFT JOIN channels c ON (c.organization_id,c.workspace_id,c.id) =
                                      (n.organization_id,n.workspace_id,n.channel_id)
             WHERE (n.organization_id,n.workspace_id,n.id,n.attempt_generation,n.machine_id,n.target_agent_id)
                 = ($1,$2,$3,$4,$5,$6)
               AND n.purpose = 'attention' AND old.purpose = 'attention'
               AND old.state = 'claimed' AND old.lease_until > statement_timestamp()
               AND n.actor_kind = 'member' AND old.actor_kind = 'member'
               AND (n.actor_account_id = old.actor_account_id OR n.actor_principal_id = old.actor_principal_id)
               AND (n.authorizer_account_id = old.authorizer_account_id OR
                    (n.authorizer_principal_id = old.authorizer_principal_id AND EXISTS (
                       SELECT FROM principals p WHERE (p.organization_id,p.workspace_id,p.id) =
                           (n.organization_id,n.workspace_id,n.authorizer_principal_id) AND p.member_id IS NOT NULL)))
               AND (n.state = 'receipted' OR (n.state = 'parked' AND
                    (n.parked_blocker_delivery_id,n.parked_blocker_claim_generation) = (old.id,old.claim_generation)))
               AND ((n.channel_id = old.channel_id AND c.thread_epoch = n.thread_epoch
                     AND n.thread_epoch = old.thread_epoch AND n.latest_input_seq > old.claimed_to_seq)
                 OR (n.channel_id IS NULL AND old.channel_id IS NULL AND n.card_id = old.card_id
                     AND n.reserved_at > old.reserved_at))",
        )
        .bind(self.attempt.workspace.organization_id)
        .bind(self.attempt.workspace.workspace_id)
        .bind(self.attempt.delivery_id)
        .bind(self.attempt.attempt_generation)
        .bind(self.target.machine_id)
        .bind(self.target.agent_id)
        .fetch_all(db)
        .await?)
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
            .observe(self.caller(), self.fence(generation), true, running, None)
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
                Some(Worker::Managed(worker)),
            )
            .await
    }

    /// # Errors
    /// Returns a stale claim, live authority, or persistence error.
    pub async fn report(&self, generation: Uuid) -> Result<()> {
        self.dispatch
            .observe(self.caller(), self.fence(generation), false, true, None)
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
