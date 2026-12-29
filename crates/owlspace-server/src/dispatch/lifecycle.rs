use owlspace_types::dispatch::{
    ClaimDelivery, DeliveryAccountPin, DeliveryFailureReason, RouteResolution,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService},
    authority::{AuthorityError, WorkspaceAction, WorkspaceScope},
    context_observations::{Claim as ObservationClaim, Observation, Refresh},
    kanban::{self, KanbanError},
};

use super::{
    ChannelInput, DeliveryInput, ManagedHistory, ManagedWorkerFence, ObserverEffects, input,
    managed::Worker,
    store::{self, Admission, AdmissionPolicy, AnchorState, Delivery, Key, Policy},
};

pub(super) const RUN_LEASE: Duration = Duration::minutes(5);

#[derive(Clone, Copy, Default)]
pub(super) struct ClaimBinding {
    version: i64,
    account_slot: Option<Uuid>,
    account_generation: Option<i64>,
    project_pin_changed: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum DeliveryError {
    #[error("delivery is not available to this caller")]
    NotFound,
    #[error("delivery attempt, carrier, or claim fence is stale")]
    Stale,
    #[error("delivery route is stale")]
    RoutingStale,
    #[error("refresh the Machine binding snapshot to version {current}")]
    BindingStale { current: i64 },
    #[error("the current runtime account policy does not admit this delivery")]
    RuntimeAccountBlocked,
    #[error("terminal operation conflicts with the retained request")]
    TerminalConflict,
    #[error("failure reason requires a failed local delivery")]
    InvalidFailureReason,
    #[error("invalid fixed-range cursor or limit")]
    InvalidPage,
    #[error("delivery reached the context observation limit")]
    ContextObservationLimit,
    #[error("delivery cannot be retried")]
    RetryConflict,
    #[error("delivery reservation rate limit reached")]
    RateLimited,
    #[error(transparent)]
    Credential(#[from] AuthError),
    #[error(transparent)]
    Authority(#[from] AuthorityError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Card(#[from] KanbanError),
    #[error(transparent)]
    Channel(#[from] crate::channels::ChannelError),
}

impl From<crate::idempotency::Error> for DeliveryError {
    fn from(error: crate::idempotency::Error) -> Self {
        KanbanError::from(error).into()
    }
}

pub(super) type Result<T> = std::result::Result<T, DeliveryError>;

#[derive(Clone, Copy, Debug)]
pub struct AttemptFence {
    pub workspace: WorkspaceScope,
    pub delivery_id: Uuid,
    pub attempt_generation: i64,
}

impl AttemptFence {
    pub(super) const fn key(self) -> Key {
        Key {
            scope: self.workspace,
            id: self.delivery_id,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ClaimFence {
    pub attempt: AttemptFence,
    pub claim_generation: Uuid,
    /// Current carrier for a WebSocket executor. A managed capability has no carrier.
    pub carrier_epoch: Option<i64>,
}

#[derive(Clone, Copy, Debug)]
pub struct CarrierFence {
    pub attempt: AttemptFence,
    pub machine_id: Uuid,
    pub carrier_epoch: i64,
}

#[derive(Clone, Copy, Debug)]
pub enum Refusal {
    Capacity,
    Draining,
    Incompatible,
    ConfirmedIncompatible,
    ProjectRootsUnavailable,
    MultiRootUnsupported,
    Deferred(AttentionBlocker),
}

#[derive(Clone, Copy, Debug)]
pub struct AttentionBlocker {
    pub delivery_id: Uuid,
    pub claim_generation: Uuid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportDisposition {
    Accepted,
    AlreadyAccepted,
    Refused,
    Parked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldClaim {
    pub claim_generation: Uuid,
    pub runtime_account: Option<DeliveryAccountPin>,
    pub lease_until: OffsetDateTime,
    pub run_fence: Option<Uuid>,
}

#[derive(Debug)]
pub enum Claim {
    Held {
        lease: HeldClaim,
        input: DeliveryInput,
    },
    Redundant,
}

pub(super) struct ClaimedDelivery {
    pub(super) lease: HeldClaim,
    pub(super) input: Option<DeliveryInput>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reconciliation {
    Claimable,
    HeldByCaller(HeldClaim),
    TerminalOrSuperseded,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CompletionOutcome {
    Succeeded,
    Failed,
    ProjectRootsUnavailable,
    MultiRootUnsupported,
    BusinessSkip(BusinessSkipReason),
}

impl CompletionOutcome {
    const fn failure_reason(self) -> Option<&'static str> {
        match self {
            Self::Failed => Some("executor_failed"),
            Self::ProjectRootsUnavailable => Some("project_roots_unavailable"),
            Self::MultiRootUnsupported => Some("multi_root_unsupported"),
            _ => None,
        }
    }
}

/// A managed execution ended without doing work for a business reason.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BusinessSkipReason {
    Disabled,
    InsufficientCapacity,
    CapacityContended,
}

impl BusinessSkipReason {
    const fn code(self) -> &'static str {
        match self {
            Self::Disabled => "business_skip_disabled",
            Self::InsufficientCapacity => "business_skip_insufficient_capacity",
            Self::CapacityContended => "business_skip_capacity_contended",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Completion {
    pub outcome: CompletionOutcome,
    pub gate_id: Option<Uuid>,
}

#[derive(Clone, Copy)]
pub(super) enum Executor<'a> {
    Agent(&'a str),
    McpNotifier(&'a str),
    Managed {
        agent: Uuid,
        machine: Uuid,
        byo: bool,
    },
}

#[derive(Clone)]
pub struct Dispatch {
    pub(crate) auth: AuthService,
    pub(crate) wake: crate::jobs::WakeCoordinator,
}

impl Dispatch {
    /// Use the Core authenticator and shared transaction fences.
    #[must_use]
    pub fn new(auth: AuthService) -> Self {
        Self {
            wake: auth.dispatch_wake.clone(),
            auth,
        }
    }

    pub(super) fn committed(&self, wake: Option<OffsetDateTime>) {
        ObserverEffects::committed(wake);
        if let Some(deadline) = wake {
            self.wake.arm_earlier(deadline);
        }
    }

    /// Confirm transport acceptance from the authenticated Gateway carrier identity.
    /// # Errors
    /// Returns a stale fence, authorization, or persistence error.
    pub async fn receipt(&self, fence: CarrierFence) -> Result<TransportDisposition> {
        self.transport(fence, None).await
    }

    /// Close a transport attempt that has not been acknowledged or claimed.
    /// # Errors
    /// Returns a stale fence, authorization, or persistence error.
    pub async fn not_accepted(
        &self,
        fence: CarrierFence,
        refusal: Refusal,
    ) -> Result<TransportDisposition> {
        self.transport(fence, Some(refusal)).await
    }

    async fn transport(
        &self,
        fence: CarrierFence,
        refusal: Option<Refusal>,
    ) -> Result<TransportDisposition> {
        let key = fence.attempt.key();
        let (mut tx, d, admission) = store::lock_with_policy(
            &self.auth,
            key,
            false,
            Policy::Replay { check_write: false },
        )
        .await?
        .ok_or(DeliveryError::NotFound)?;
        if d.machine_id != fence.machine_id
            || d.attempt_generation != fence.attempt.attempt_generation
        {
            return Err(DeliveryError::Stale);
        }
        store::check_carrier(&mut tx, key, &d, fence.carrier_epoch).await?;
        self.set_transport(tx, key, d, refusal, false, admission.replay_ttl)
            .await
    }

    pub(super) async fn managed_transport(
        &self,
        caller: Executor<'_>,
        attempt: AttemptFence,
        refusal: Option<Refusal>,
        cloud_offer: Option<&super::Offer>,
    ) -> Result<TransportDisposition> {
        let key = attempt.key();
        let (mut tx, d, admission) = self.agent_tx(caller, key, Policy::Read).await?;
        if d.attempt_generation != attempt.attempt_generation
            || !store::authority(&self.auth, &mut tx, key, &d).await?
        {
            return Err(DeliveryError::Stale);
        }
        if let Some(offer) = cloud_offer {
            let accepted = crate::cloud_agents::record_intent(&mut tx, attempt, offer).await?;
            if !accepted {
                return Err(DeliveryError::Stale);
            }
            // A replay is normally handled by set_transport's AlreadyAccepted fast path.
            // An intent insertion and receipt must still commit together on that path.
            if matches!(d.state.as_str(), "receipted" | "claimed") {
                tx.commit().await?;
                self.committed(Some(OffsetDateTime::now_utc()));
                return Ok(TransportDisposition::AlreadyAccepted);
            }
        }
        let result = self
            .set_transport(tx, key, d, refusal, false, admission.replay_ttl)
            .await?;
        if cloud_offer.is_some() {
            self.committed(Some(OffsetDateTime::now_utc()));
        }
        Ok(result)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "transport admission and workflow effects share one fence and transaction"
    )]
    async fn set_transport(
        &self,
        mut tx: Transaction<'_, Postgres>,
        key: Key,
        d: Delivery,
        refusal: Option<Refusal>,
        deferred_after_receipt: bool,
        replay_ttl: std::result::Result<Duration, AuthorityError>,
    ) -> Result<TransportDisposition> {
        if d.state == "claimed" || (d.state == "receipted" && !deferred_after_receipt) {
            if refusal.is_none() {
                ObserverEffects::committed(d.claim_by);
            }
            return Ok(TransportDisposition::AlreadyAccepted);
        }
        let now = store::now(&mut tx).await?;
        let claim_by = d
            .claim_by
            .filter(|_| d.claimable(now))
            .ok_or(DeliveryError::Stale)?;
        let s = key.scope;
        let terminal = match refusal {
            Some(Refusal::ProjectRootsUnavailable | Refusal::MultiRootUnsupported) => {
                let project = d
                    .project_id
                    .filter(|_| d.local())
                    .ok_or(DeliveryError::Stale)?;
                if !d.requires_project_root()
                    && !super::route::project_is_multi(&mut tx, s, project).await?
                {
                    return Err(DeliveryError::Stale);
                }
                Some(
                    if matches!(refusal, Some(Refusal::ProjectRootsUnavailable)) {
                        "project_roots_unavailable"
                    } else {
                        "multi_root_unsupported"
                    },
                )
            }
            Some(Refusal::ConfirmedIncompatible) => Some("executor_refused"),
            Some(Refusal::Incompatible) if !d.local() || d.legacy_incompatible_retried => {
                Some("executor_refused")
            }
            _ => None,
        };
        if let Some(reason) = terminal {
            let anchor = self
                .live_anchor(&mut tx, key, &d, true)
                .await?
                .filter(|anchor| store::route_matches(&d, anchor))
                .ok_or(DeliveryError::Stale)?;
            let (_, effects) = self
                .fail(&mut tx, key, &d, &anchor, reason, (None, replay_ttl))
                .await?;
            tx.commit().await?;
            self.committed_effects(s, now, effects).await;
            return Ok(TransportDisposition::Refused);
        }
        if refusal.is_some() {
            crate::cloud_agents::stop_deliveries(&mut tx, s, &[key.id]).await?;
        }
        let (result, wake) = match refusal {
            None => {
                sqlx::query(
                    "UPDATE deliveries SET state='receipted',receipted_at=$4,retry_at=NULL,
                    attempt_lease_until=NULL WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
                )
                .bind(s.organization_id)
                .bind(s.workspace_id)
                .bind(key.id)
                .bind(now)
                .execute(&mut *tx)
                .await?;
                (TransportDisposition::Accepted, Some(claim_by))
            }
            Some(Refusal::Deferred(blocker)) => {
                let valid:bool=sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM deliveries WHERE
                    (organization_id,workspace_id,id,claim_generation,channel_id,target_agent_id)=($1,$2,$3,$4,$5,$6)
                    AND purpose='attention' AND state='claimed' AND lease_until>clock_timestamp())")
                    .bind(s.organization_id).bind(s.workspace_id).bind(blocker.delivery_id).bind(blocker.claim_generation)
                    .bind(d.channel_id).bind(d.target_agent_id).fetch_one(&mut *tx).await?;
                if !valid {
                    return Err(DeliveryError::Stale);
                }
                sqlx::query("UPDATE deliveries SET state='parked',reason='deferred',retry_at=NULL,claim_by=NULL,
                    attempt_lease_until=NULL,lease_until=NULL,parked_blocker_delivery_id=$4,parked_blocker_claim_generation=$5
                    WHERE (organization_id,workspace_id,id)=($1,$2,$3)")
                    .bind(s.organization_id).bind(s.workspace_id).bind(key.id).bind(blocker.delivery_id).bind(blocker.claim_generation)
                    .execute(&mut *tx).await?;
                (TransportDisposition::Parked, None)
            }
            Some(refusal) => {
                let (reason, legacy) = match refusal {
                    Refusal::Capacity => ("capacity", false),
                    Refusal::Draining => ("draining", false),
                    Refusal::Incompatible => ("incompatible", true),
                    Refusal::ConfirmedIncompatible
                    | Refusal::Deferred(_)
                    | Refusal::ProjectRootsUnavailable
                    | Refusal::MultiRootUnsupported => unreachable!(),
                };
                let delay = if legacy {
                    Duration::seconds(5)
                } else {
                    refusal_delay(key.id, d.transport_refusal_count)
                };
                let retry = claim_by.min(now + delay);
                sqlx::query("UPDATE deliveries SET state='pending',reason=$4,retry_at=$5,attempt_lease_until=NULL,
                    transport_refusal_count=least(transport_refusal_count+(NOT $6::boolean)::int,5),
                    legacy_incompatible_retried=legacy_incompatible_retried OR $6
                    WHERE (organization_id,workspace_id,id)=($1,$2,$3)")
                    .bind(s.organization_id).bind(s.workspace_id).bind(key.id).bind(reason).bind(retry).bind(legacy)
                    .execute(&mut *tx).await?;
                (TransportDisposition::Refused, Some(retry))
            }
        };
        tx.commit().await?;
        self.committed(wake);
        Ok(result)
    }

    /// Claim a matching attempt with a target Agent Credential.
    /// # Errors
    /// Returns a masked authority error, stale fence or binding, or persistence error.
    pub async fn claim(
        &self,
        bearer: &str,
        attempt: AttemptFence,
        applied_binding_version: Option<i64>,
    ) -> Result<Claim> {
        self.claim_as(
            Executor::Agent(bearer),
            attempt,
            applied_binding_version.map(|version| ClaimBinding {
                version,
                ..ClaimBinding::default()
            }),
            None,
        )
        .await
    }

    pub(crate) async fn claim_from_carrier(
        &self,
        bearer: &str,
        attempt: AttemptFence,
        request: &ClaimDelivery,
    ) -> Result<Claim> {
        self.claim_as(
            Executor::Agent(bearer),
            attempt,
            Some(ClaimBinding {
                version: request.applied_binding_version,
                account_slot: request.runtime_account_slot,
                account_generation: request.runtime_account_generation,
                project_pin_changed: request.project_pin_changed,
            }),
            Some(request.carrier_epoch),
        )
        .await
    }

    pub(super) async fn claim_as(
        &self,
        caller: Executor<'_>,
        attempt: AttemptFence,
        applied: Option<ClaimBinding>,
        expected_epoch: Option<i64>,
    ) -> Result<Claim> {
        match self
            .claim_with_worker(caller, attempt, applied, expected_epoch, None)
            .await?
        {
            Some(ClaimedDelivery { lease, input }) => Ok(Claim::Held {
                lease,
                input: input.expect("claim response projection"),
            }),
            None => Ok(Claim::Redundant),
        }
    }

    #[allow(clippy::too_many_lines)]
    pub(super) async fn claim_with_worker(
        &self,
        caller: Executor<'_>,
        attempt: AttemptFence,
        applied: Option<ClaimBinding>,
        expected_epoch: Option<i64>,
        worker: Option<Worker<'_>>,
    ) -> Result<Option<ClaimedDelivery>> {
        let k = attempt.key();
        let (mut tx, d, admission) = self
            .agent_tx(caller, k, Policy::Replay { check_write: true })
            .await?;
        if !store::authority(&self.auth, &mut tx, k, &d).await? {
            return Err(DeliveryError::NotFound);
        }
        if d.attempt_generation != attempt.attempt_generation {
            return Err(DeliveryError::Stale);
        }
        if let Some(epoch) = expected_epoch {
            execution_carrier(&mut tx, k, &d, caller, Some(epoch), true).await?;
        }
        let now = store::now(&mut tx).await?;
        if d.route_superseded() {
            admission.write?;
            self.refresh_route(&mut tx, k, &d).await?;
            tx.commit().await?;
            self.committed(Some(now));
            return Err(DeliveryError::RoutingStale);
        }
        if !d.claimable(now) {
            return Err(DeliveryError::Stale);
        }
        admission.write?;
        let shared = matches!(caller, Executor::Managed { .. })
            && store::workspace_shared(&mut tx, k, &d).await?;
        if shared != matches!(worker, Some(Worker::Managed(_))) {
            return Err(DeliveryError::NotFound);
        }
        let current_epoch = if shared {
            store::current_thread_epoch(&mut tx, k, &d).await?
        } else {
            d.retry_of_delivery_id.is_none() || sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM channels WHERE (organization_id,workspace_id,id,thread_epoch)=($1,$2,$3,$4))"
            ).bind(k.scope.organization_id).bind(k.scope.workspace_id).bind(d.channel_id).bind(d.thread_epoch)
                .fetch_one(&mut *tx).await?
        };
        let anchor = if current_epoch && store::source_live(&mut tx, k, &d).await? {
            store::anchor(&mut tx, k, &d).await?
        } else {
            None
        };
        let Some(anchor) = anchor else {
            store::terminal(&mut tx, k, "superseded", "admission_changed").await?;
            tx.commit().await?;
            self.committed(Some(now));
            return Err(DeliveryError::Stale);
        };
        if !store::route_matches(&d, &anchor) {
            store::terminal(&mut tx, k, "superseded", "project_route_changed").await?;
            self.refresh_route(&mut tx, k, &d).await?;
            tx.commit().await?;
            self.committed(Some(now));
            return Err(DeliveryError::RoutingStale);
        }
        let carrier_epoch = transport_fence(&mut tx, k, &d, caller).await?;
        let runtime_account = check_binding(&mut tx, k, &d, applied).await?;
        if applied.is_some_and(|binding| binding.project_pin_changed) {
            let Some(project) = d.project_id.filter(|_| d.local()) else {
                return Err(DeliveryError::Stale);
            };
            if super::route::project_is_multi(&mut tx, k.scope, project).await? {
                return Err(DeliveryError::Stale);
            }
            // Pending is not claimable. Drain advances the generation on the same ID
            // and preserves the deadline so a changed local pin cannot extend admission.
            sqlx::query(
                "UPDATE deliveries SET state='pending',receipted_at=NULL,
                attempt_lease_until=NULL,retry_at=$4,updated_at=$4
                WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
            )
            .bind(k.scope.organization_id)
            .bind(k.scope.workspace_id)
            .bind(k.id)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            self.committed(Some(now));
            return Err(DeliveryError::RoutingStale);
        }
        if let Some(Worker::Byo(worker)) = worker
            && !crate::cloud_agents::fence_pending_claim(&mut tx, attempt, worker).await?
        {
            return Err(DeliveryError::Stale);
        }
        let generation = Uuid::new_v4();
        if let Some(Worker::Managed(worker)) = worker {
            worker
                .check(
                    &mut tx,
                    ClaimFence {
                        attempt,
                        claim_generation: generation,
                        carrier_epoch,
                    },
                )
                .await?;
        }
        if worker.is_some() {
            // This transaction already holds the Workspace fence. Serialize the blocker
            // check with claim and completion on every Core replica.
            if d.purpose == "attention"
                && let Some(channel) = d.channel_id
            {
                let blocker: Option<(Uuid, Uuid)> = sqlx::query_as(
                    "SELECT id,claim_generation FROM deliveries
                    WHERE (organization_id,workspace_id,channel_id,target_agent_id)=($1,$2,$3,$4)
                      AND id<>$5 AND state='claimed' AND purpose='attention' AND lease_until>clock_timestamp()
                    ORDER BY reserved_at,id LIMIT 1"
                ).bind(k.scope.organization_id).bind(k.scope.workspace_id).bind(channel)
                 .bind(d.target_agent_id).bind(k.id).fetch_optional(&mut *tx).await?;
                if let Some((delivery_id, claim_generation)) = blocker {
                    self.set_transport(
                        tx,
                        k,
                        d,
                        Some(Refusal::Deferred(AttentionBlocker {
                            delivery_id,
                            claim_generation,
                        })),
                        true,
                        admission.replay_ttl,
                    )
                    .await?;
                    return Err(DeliveryError::Stale);
                }
            }
        }
        let range = if let Some(range) = d.replay_range() {
            Some(range)
        } else if d.channel_id.is_some() {
            Some(input::channel_range(&mut tx, k, &d).await?)
        } else {
            None
        };
        if d.input_kind == "dm"
            && let Some(range) = range
            && !input::live_dm_input(&mut tx, k, &d, range).await?
        {
            store::terminal(&mut tx, k, "succeeded", "redundant").await?;
            tx.commit().await?;
            self.committed(Some(now));
            return Ok(None);
        }
        let now = store::now(&mut tx).await?;
        if !d.claimable(now) {
            return Err(DeliveryError::Stale);
        }
        let until = now + RUN_LEASE;
        mark_claim(&mut tx, k, generation, now, until, range, carrier_epoch).await?;
        if let Some(pin) = runtime_account {
            sqlx::query(
                "UPDATE deliveries SET runtime_account_slot=$4,runtime_account_generation=$5
                WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
            )
            .bind(k.scope.organization_id)
            .bind(k.scope.workspace_id)
            .bind(k.id)
            .bind(pin.slot_id)
            .bind(pin.generation)
            .execute(&mut *tx)
            .await?;
        }
        super::automation::mark_running(&mut tx, k.scope, &d, now).await?;
        let (run_fence, effects) = if d.work() {
            let (fence, effects) = kanban::claim_delivery_work(
                &self.auth,
                &mut tx,
                k.scope,
                d.card_id.expect("work Card"),
                k.id,
                d.target_agent_id,
                (
                    (d.authorizer_account_id, d.authorizer_principal_id),
                    admission.replay_ttl?,
                ),
            )
            .await?;
            (Some(fence), effects)
        } else {
            (None, kanban::DeliveryEffects::default())
        };
        if !d.automation()
            && let Some((_, to)) = range
        {
            input::advance_channel_cursor(&mut tx, k, &d, to).await?;
        }
        // Cloud builds and fits its own delivery input before recording observations.
        let input = if matches!(worker, Some(Worker::Byo(_))) {
            None
        } else {
            let mut observed = Vec::new();
            let input =
                input::claim_projection(&self.auth, &mut tx, k, &d, range, &mut observed).await?;
            let observations = ObservationClaim {
                scope: k.scope,
                delivery: k.id,
                generation,
            };
            if !observations.record(&mut tx, &observed).await? {
                return Err(DeliveryError::ContextObservationLimit);
            }
            Some(input)
        };
        tx.commit().await?;
        self.committed_effects(k.scope, now, effects).await;
        Ok(Some(ClaimedDelivery {
            lease: HeldClaim {
                claim_generation: generation,
                runtime_account,
                lease_until: until,
                run_fence,
            },
            input,
        }))
    }

    /// Return the original attempt's claim state without extending either deadline.
    /// # Errors
    /// Returns a masked authority error or persistence error.
    pub async fn reconcile(&self, bearer: &str, attempt: AttemptFence) -> Result<Reconciliation> {
        self.reconcile_as(Executor::Agent(bearer), attempt).await
    }

    pub(super) async fn reconcile_as(
        &self,
        caller: Executor<'_>,
        attempt: AttemptFence,
    ) -> Result<Reconciliation> {
        let k = attempt.key();
        let (mut tx, d, _) = self.agent_tx(caller, k, Policy::Read).await?;
        if !store::authority(&self.auth, &mut tx, k, &d).await? {
            return Err(DeliveryError::NotFound);
        }
        let now = store::now(&mut tx).await?;
        if d.attempt_generation != attempt.attempt_generation
            || (!d.claimable(now) && !d.claimed(now))
        {
            return Ok(Reconciliation::TerminalOrSuperseded);
        }
        if (d.state != "claimed" && !store::source_live(&mut tx, k, &d).await?)
            || store::anchor(&mut tx, k, &d).await?.is_none()
        {
            return Ok(Reconciliation::TerminalOrSuperseded);
        }
        if d.claimable(now) {
            transport_fence(&mut tx, k, &d, caller).await?;
            return Ok(Reconciliation::Claimable);
        }
        Ok(Reconciliation::HeldByCaller(held(&mut tx, k, &d).await?))
    }

    /// Renew the current execution lease. An active running report can be refreshed in the same write.
    /// # Errors
    /// Returns a masked authority, stale fence, or persistence error.
    pub async fn renew(&self, bearer: &str, fence: ClaimFence, running: bool) -> Result<HeldClaim> {
        self.observe(Executor::Agent(bearer), fence, true, running, None, None)
            .await
    }

    /// Record evidence that this lease is executing, without extending the lease.
    /// # Errors
    /// Returns a masked authority, stale fence, or persistence error.
    pub async fn report(
        &self,
        bearer: &str,
        fence: ClaimFence,
        route_resolution: Option<RouteResolution>,
    ) -> Result<()> {
        self.observe(
            Executor::Agent(bearer),
            fence,
            false,
            true,
            route_resolution,
            None,
        )
        .await
        .map(|_| ())
    }

    pub(super) async fn observe(
        &self,
        caller: Executor<'_>,
        fence: ClaimFence,
        renew: bool,
        running: bool,
        route_resolution: Option<RouteResolution>,
        worker: Option<Worker<'_>>,
    ) -> Result<HeldClaim> {
        let k = fence.attempt.key();
        let (mut tx, d, admission) = self.held_tx(caller, fence, true).await?;
        admission?;
        let shared = matches!(caller, Executor::Managed { .. })
            && store::workspace_shared(&mut tx, k, &d).await?;
        match worker {
            Some(Worker::Managed(worker)) if shared => {
                self.check_worker(&mut tx, fence, &d, worker).await?;
            }
            Some(Worker::Byo(worker)) if !shared => {
                if !crate::cloud_agents::fence_worker_mutation(&mut tx, fence, worker, false)
                    .await?
                {
                    return Err(DeliveryError::Stale);
                }
            }
            None if !shared => (),
            _ => return Err(DeliveryError::NotFound),
        }
        let mut lease = held(&mut tx, k, &d).await?;
        let now = store::now(&mut tx).await?;
        if lease.lease_until <= now {
            return Err(DeliveryError::Stale);
        }
        if renew {
            lease.lease_until = now + RUN_LEASE;
        }
        let route_resolution = route_resolution.map(|resolution| match resolution {
            RouteResolution::GreenfieldFallback => "greenfield_fallback",
        });
        let dirty: bool = sqlx::query_scalar(
            "UPDATE deliveries d SET lease_until=$4,
            status_dirty_generation=status_dirty_generation+change.dirty::int,
            status_dirty_at=CASE WHEN change.dirty AND status_dirty_generation=status_notified_generation THEN $6 ELSE status_dirty_at END,
            route_resolution=COALESCE($8, d.route_resolution),
            task_status=CASE WHEN $5 THEN 'running' ELSE task_status END,
            task_observed_at=CASE WHEN $5 THEN $6 ELSE task_observed_at END,
            task_carrier_epoch=CASE WHEN $5 THEN $7 ELSE task_carrier_epoch END,updated_at=$6
            FROM (SELECT ($5 AND (card_id IS NOT NULL OR channel_id IS NOT NULL) AND (
                      task_status IS DISTINCT FROM 'running' OR task_observed_at<=$9
                      OR task_carrier_epoch IS DISTINCT FROM $7))
                  OR ($8::text IS NOT NULL AND route_resolution IS DISTINCT FROM $8) AS dirty
                  FROM deliveries WHERE (organization_id,workspace_id,id)=($1,$2,$3)) change
            WHERE (d.organization_id,d.workspace_id,d.id)=($1,$2,$3)
            RETURNING change.dirty",
        )
        .bind(k.scope.organization_id)
        .bind(k.scope.workspace_id)
        .bind(k.id)
        .bind(lease.lease_until)
        .bind(running)
        .bind(now)
        .bind(fence.carrier_epoch)
        .bind(route_resolution)
        .bind(now - RUN_LEASE)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        self.committed(Some(if dirty { now } else { lease.lease_until }));
        Ok(lease)
    }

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

    pub(super) async fn complete_as(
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
                super::automation::settle(&self.auth, &mut tx, k, &d, "succeeded", "completed")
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

    pub(super) async fn business_skip_as(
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
            super::automation::settle(&self.auth, &mut tx, k, &d, "superseded", reason_code).await?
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

    /// Read subsequent visible messages from this lease's immutable Channel range.
    /// # Errors
    /// Returns a masked authority, stale fence, invalid cursor, or persistence error.
    pub async fn read_delivery_input(
        &self,
        bearer: &str,
        fence: ClaimFence,
        after: Option<i64>,
        limit: i64,
    ) -> Result<ChannelInput> {
        self.read_input_as(Executor::Agent(bearer), fence, after, limit)
            .await
    }

    pub(super) async fn read_input_as(
        &self,
        caller: Executor<'_>,
        fence: ClaimFence,
        after: Option<i64>,
        limit: i64,
    ) -> Result<ChannelInput> {
        match self.read_held_input(caller, fence, after, limit).await? {
            DeliveryInput::Channel(input) => Ok(*input),
            DeliveryInput::Card(_) | DeliveryInput::Automation(_) => {
                Err(DeliveryError::InvalidPage)
            }
        }
    }

    pub(crate) async fn read_claim_input(
        &self,
        bearer: &str,
        fence: ClaimFence,
        after: Option<i64>,
    ) -> Result<DeliveryInput> {
        self.read_held_input(Executor::Agent(bearer), fence, after, input::FIRST_PAGE)
            .await
    }

    pub(super) async fn read_held_input(
        &self,
        caller: Executor<'_>,
        fence: ClaimFence,
        after: Option<i64>,
        limit: i64,
    ) -> Result<DeliveryInput> {
        let (input, observed) = self
            .read_input_snapshot(caller, fence, after, limit)
            .await?;
        let k = fence.attempt.key();
        let observations = ObservationClaim {
            scope: k.scope,
            delivery: k.id,
            generation: fence.claim_generation,
        };
        match observations.refresh(&self.auth, &observed).await? {
            Refresh::Recorded => Ok(input),
            Refresh::Stale => Err(DeliveryError::Stale),
            Refresh::Limit => Err(DeliveryError::ContextObservationLimit),
        }
    }

    pub(super) async fn read_input_snapshot(
        &self,
        caller: Executor<'_>,
        fence: ClaimFence,
        after: Option<i64>,
        limit: i64,
    ) -> Result<(DeliveryInput, Vec<Observation>)> {
        let k = fence.attempt.key();
        let (mut tx, d) = store::read_snapshot(&self.auth, k)
            .await?
            .ok_or(DeliveryError::NotFound)?;
        self.check_executor(&mut tx, caller, k, &d).await?;
        self.check_held(&mut tx, caller, fence, &d, false).await?;
        if matches!(caller, Executor::Managed { .. })
            && store::workspace_shared(&mut tx, k, &d).await?
        {
            return Err(DeliveryError::NotFound);
        }
        let projection = self.held_projection(&mut tx, k, &d, (after, limit)).await?;
        tx.commit().await?;
        Ok(projection)
    }

    pub(super) async fn read_managed_input(
        &self,
        caller: Executor<'_>,
        fence: ClaimFence,
        worker: &dyn ManagedWorkerFence,
        page: (Option<i64>, i64),
    ) -> Result<DeliveryInput> {
        let key = fence.attempt.key();
        let (mut tx, delivery, _) = self.held_tx(caller, fence, false).await?;
        if !store::workspace_shared(&mut tx, key, &delivery).await? {
            return Err(DeliveryError::NotFound);
        }
        self.check_worker(&mut tx, fence, &delivery, worker).await?;
        let (input, observed) = self.held_projection(&mut tx, key, &delivery, page).await?;
        let observations = ObservationClaim {
            scope: key.scope,
            delivery: key.id,
            generation: fence.claim_generation,
        };
        if !observations.record(&mut tx, &observed).await? {
            return Err(DeliveryError::ContextObservationLimit);
        }
        self.check_worker(&mut tx, fence, &delivery, worker).await?;
        tx.commit().await?;
        Ok(input)
    }

    async fn held_projection(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        k: Key,
        d: &Delivery,
        (after, limit): (Option<i64>, i64),
    ) -> Result<(DeliveryInput, Vec<Observation>)> {
        let mut observed = Vec::new();
        let input = if d.automation() {
            if after.is_some() {
                return Err(DeliveryError::InvalidPage);
            }
            input::automation(&self.auth, tx, k, d, &mut observed).await?
        } else if let Some(card) = d.card_id {
            if after.is_some() {
                return Err(DeliveryError::InvalidPage);
            }
            input::card(&self.auth, tx, k, d, card, &mut observed).await?
        } else {
            let (Some(from), Some(to)) = (d.claimed_from_seq, d.claimed_to_seq) else {
                return Err(DeliveryError::InvalidPage);
            };
            let position = after.unwrap_or(from);
            if !(from..=to).contains(&position) || !(1..=100).contains(&limit) {
                return Err(DeliveryError::InvalidPage);
            }
            let page = input::channel(
                &self.auth,
                tx,
                k,
                d,
                input::Page {
                    from,
                    to,
                    after: position,
                    limit,
                    first: after.is_none(),
                    include_agent_messages: false,
                },
                &mut observed,
            )
            .await?;
            DeliveryInput::Channel(Box::new(page))
        };
        Ok((input, observed))
    }

    pub(super) async fn check_worker(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        fence: ClaimFence,
        d: &Delivery,
        worker: &dyn ManagedWorkerFence,
    ) -> Result<()> {
        if !store::current_thread_epoch(tx, fence.attempt.key(), d).await? {
            return Err(DeliveryError::Stale);
        }
        worker.check(tx, fence).await?;
        if !d.claimed(store::now(tx).await?) {
            return Err(DeliveryError::Stale);
        }
        Ok(())
    }

    pub(super) async fn read_managed_history(
        &self,
        caller: Executor<'_>,
        fence: ClaimFence,
        worker: &dyn ManagedWorkerFence,
        segment: ManagedHistory,
        after: Option<i64>,
        limit: i64,
    ) -> Result<ChannelInput> {
        let k = fence.attempt.key();
        let (mut tx, d, _) = self.held_tx(caller, fence, false).await?;
        if !store::workspace_shared(&mut tx, k, &d).await? {
            return Err(DeliveryError::NotFound);
        }
        self.check_worker(&mut tx, fence, &d, worker).await?;
        let claimed = d
            .claimed_from_seq
            .zip(d.claimed_to_seq)
            .ok_or(DeliveryError::InvalidPage)?;
        let (from, to) = match segment {
            ManagedHistory::History => (0, claimed.0),
            ManagedHistory::Increment => claimed,
        };
        let position = after.unwrap_or(from);
        if !(from..=to).contains(&position) || !(1..=100).contains(&limit) {
            return Err(DeliveryError::InvalidPage);
        }
        let page = input::channel(
            &self.auth,
            &mut tx,
            k,
            &d,
            input::Page {
                from,
                to,
                after: position,
                limit,
                first: false,
                include_agent_messages: segment == ManagedHistory::History,
            },
            &mut Vec::new(),
        )
        .await?;
        tx.commit().await?;
        Ok(page)
    }

    async fn agent_tx(
        &self,
        caller: Executor<'_>,
        k: Key,
        policy: Policy,
    ) -> Result<(Transaction<'_, Postgres>, Delivery, AdmissionPolicy)> {
        let (mut tx, d, admission) = store::lock_with_policy(&self.auth, k, false, policy)
            .await?
            .ok_or(DeliveryError::NotFound)?;
        self.check_executor(&mut tx, caller, k, &d).await?;
        Ok((tx, d, admission))
    }

    pub(super) async fn check_executor(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: Executor<'_>,
        k: Key,
        d: &Delivery,
    ) -> Result<()> {
        match caller {
            Executor::Agent(bearer) | Executor::McpNotifier(bearer) => {
                match self
                    .auth
                    .agent_identity(tx, bearer, k.scope, WorkspaceAction::Read)
                    .await
                {
                    Ok(a) if a.agent_id == d.target_agent_id && a.machine_id == d.machine_id => {
                        if matches!(caller, Executor::McpNotifier(_)) && d.offer_epoch.is_none() {
                            self.auth
                                .authority()
                                .authorizer()
                                .agent_owner(
                                    tx,
                                    k.scope,
                                    a.owner_account_id,
                                    WorkspaceAction::Write,
                                )
                                .await?;
                        }
                    }
                    Ok(_)
                    | Err(AuthError::Unauthorized | AuthError::Authority(AuthorityError::Denied)) =>
                    {
                        return Err(DeliveryError::NotFound);
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            Executor::Managed {
                agent,
                machine,
                byo,
            } if !d.local()
                && d.target_agent_id == agent
                && d.machine_id == machine
                && d.offer_epoch.is_none() =>
            {
                let owned: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM cloud_service_connections
                    WHERE (organization_id,machine_id)=($1,$2))",
                )
                .bind(k.scope.organization_id)
                .bind(machine)
                .fetch_one(&mut **tx)
                .await?;
                if owned != byo {
                    return Err(DeliveryError::NotFound);
                }
            }
            Executor::Managed { .. } => return Err(DeliveryError::NotFound),
        }
        Ok(())
    }

    async fn held_tx(
        &self,
        caller: Executor<'_>,
        fence: ClaimFence,
        check_write: bool,
    ) -> Result<(Transaction<'_, Postgres>, Delivery, Admission)> {
        let k = fence.attempt.key();
        let (mut tx, d, admission) = self
            .agent_tx(
                caller,
                k,
                if check_write {
                    Policy::Write
                } else {
                    Policy::Read
                },
            )
            .await?;
        self.check_held(&mut tx, caller, fence, &d, true).await?;
        Ok((tx, d, admission.write))
    }

    pub(super) async fn check_held(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: Executor<'_>,
        fence: ClaimFence,
        d: &Delivery,
        commit_fence: bool,
    ) -> Result<()> {
        let k = fence.attempt.key();
        if !store::authority(&self.auth, tx, k, d).await? {
            return Err(DeliveryError::NotFound);
        }
        if d.attempt_generation != fence.attempt.attempt_generation
            || d.claim_generation != Some(fence.claim_generation)
        {
            return Err(DeliveryError::Stale);
        }
        execution_carrier(tx, k, d, caller, fence.carrier_epoch, commit_fence).await?;
        if store::anchor(tx, k, d).await?.is_none() {
            return Err(DeliveryError::NotFound);
        }
        let now = store::now(tx).await?;
        if !d.claimed(now) {
            return Err(DeliveryError::Stale);
        }
        Ok(())
    }

    pub(super) async fn live_anchor(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        k: Key,
        d: &Delivery,
        source: bool,
    ) -> Result<Option<AnchorState>> {
        if !store::authority(&self.auth, tx, k, d).await?
            || (source && !store::source_live(tx, k, d).await?)
        {
            return Ok(None);
        }
        store::anchor(tx, k, d).await
    }

    pub(super) async fn refresh_route(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        k: Key,
        d: &Delivery,
    ) -> Result<()> {
        if d.work()
            && let Some(card) = d.card_id
            && self.live_anchor(tx, k, d, true).await?.is_some()
        {
            let reserved:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM deliveries WHERE
                (organization_id,workspace_id,card_id)=($1,$2,$3) AND purpose='work' AND state IN ('pending','offered','receipted','claimed'))")
                .bind(k.scope.organization_id).bind(k.scope.workspace_id).bind(card).fetch_one(&mut **tx).await?;
            if !reserved {
                kanban::refresh_delivery_work(&self.auth, tx, k.scope, card).await?;
            }
        }
        Ok(())
    }

    pub(super) async fn fail(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        k: Key,
        d: &Delivery,
        anchor: &AnchorState,
        reason: &str,
        (opener, replay_ttl): (Option<Uuid>, std::result::Result<Duration, AuthorityError>),
    ) -> Result<(Option<Uuid>, kanban::DeliveryEffects)> {
        store::terminal(tx, k, "failed", reason).await?;
        if d.work() {
            let (gate, effects) = kanban::fail_delivery_work(
                &self.auth,
                tx,
                k.scope,
                d.card_id.expect("work Card"),
                reason,
                opener,
                replay_ttl?,
            )
            .await?;
            return Ok((Some(gate), effects));
        }
        if d.automation() {
            let effects = super::automation::settle(&self.auth, tx, k, d, "failed", reason).await?;
            return Ok((None, effects));
        }
        let effects = store::attention_failure(&self.auth, tx, k, d, anchor, reason).await?;
        Ok((None, effects))
    }

    pub(super) async fn committed_effects(
        &self,
        scope: WorkspaceScope,
        now: OffsetDateTime,
        effects: kanban::DeliveryEffects,
    ) {
        let (recipients, replay) = effects;
        self.committed(Some(replay.next_wake_at.map_or(now, |wake| wake.min(now))));
        replay.publish_detached(scope, &self.auth);
        self.auth.inbox_hints(scope, recipients).await;
    }
}

// Diagnostics annotate the first settlement and do not change terminal replay identity.
fn completion_hash(fence: ClaimFence, outcome: CompletionOutcome, local: bool) -> Result<[u8; 32]> {
    let reason = match outcome {
        CompletionOutcome::Succeeded => "succeeded",
        CompletionOutcome::Failed => "failed",
        CompletionOutcome::ProjectRootsUnavailable | CompletionOutcome::MultiRootUnsupported => {
            if !local {
                return Err(DeliveryError::Stale);
            }
            outcome.failure_reason().expect("project failure reason")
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

fn refusal_delay(delivery_id: Uuid, prior_refusals: i16) -> Duration {
    let seconds = match prior_refusals {
        0 => 5,
        1 => 15,
        2 => 30,
        3 => 60,
        _ => 120,
    };
    let bytes = delivery_id.as_bytes();
    let jitter = u16::from_be_bytes([bytes[14], bytes[15]]) % 500 + 1;
    Duration::seconds(seconds) + Duration::milliseconds(i64::from(jitter))
}

pub(super) fn delivery_account(d: &Delivery) -> Option<DeliveryAccountPin> {
    d.runtime_account_generation
        .map(|generation| DeliveryAccountPin {
            slot_id: d.runtime_account_slot,
            generation,
        })
}

async fn check_binding(
    tx: &mut Transaction<'_, Postgres>,
    k: Key,
    d: &Delivery,
    applied: Option<ClaimBinding>,
) -> Result<Option<DeliveryAccountPin>> {
    if !d.local() {
        return Ok(None);
    }
    let (current, desired, generation, managed, registered): (i64, Option<Uuid>, i64, bool, bool) = sqlx::query_as(
        "SELECT m.binding_version, a.desired_runtime_account, a.runtime_account_generation,
                a.allowed_runtime_accounts IS NOT NULL,
                EXISTS (SELECT 1 FROM machine_runtime_slots s
                    WHERE (s.organization_id,s.machine_id,s.slot_id,s.provider)
                        = (a.organization_id,a.machine_id,a.desired_runtime_account,a.runtime_account_provider) AND s.unregistered_at IS NULL)
         FROM machines m JOIN agents a ON (a.organization_id, a.machine_id) = (m.organization_id, m.id)
         WHERE (m.organization_id, m.id, a.workspace_id, a.id) = ($1, $2, $3, $4)",
    ).bind(k.scope.organization_id).bind(d.machine_id).bind(k.scope.workspace_id).bind(d.target_agent_id)
      .fetch_one(&mut **tx).await?;
    let Some(ClaimBinding {
        version,
        account_slot,
        account_generation,
        ..
    }) = applied
    else {
        return Err(DeliveryError::BindingStale { current });
    };
    if (version, account_slot) != (current, desired) {
        return Err(DeliveryError::BindingStale { current });
    }
    if managed && (!registered || account_generation != Some(generation)) {
        return Err(DeliveryError::RuntimeAccountBlocked);
    }
    let pin = DeliveryAccountPin {
        slot_id: desired,
        generation,
    };
    if delivery_account(d).is_some_and(|old| old != pin) {
        return Err(DeliveryError::RuntimeAccountBlocked);
    }
    Ok(Some(pin))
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

async fn mark_claim(
    tx: &mut Transaction<'_, Postgres>,
    k: Key,
    generation: Uuid,
    now: OffsetDateTime,
    until: OffsetDateTime,
    range: Option<(i64, i64)>,
    carrier_epoch: Option<i64>,
) -> Result<()> {
    sqlx::query("UPDATE deliveries SET state='claimed',claim_generation=$4,lease_until=$5,
            claimed_from_seq=$6,claimed_to_seq=$7,retry_at=NULL,claim_by=NULL,attempt_lease_until=NULL,
            task_status='queued',task_observed_at=$8,task_carrier_epoch=$9,updated_at=$8,
            status_dirty_generation=status_dirty_generation+1,
            status_dirty_at=CASE WHEN status_dirty_generation=status_notified_generation THEN $8 ELSE status_dirty_at END
            WHERE (organization_id,workspace_id,id)=($1,$2,$3)")
            .bind(k.scope.organization_id).bind(k.scope.workspace_id).bind(k.id).bind(generation).bind(until)
            .bind(range.map(|r|r.0)).bind(range.map(|r|r.1)).bind(now).bind(carrier_epoch).execute(&mut **tx).await?;
    Ok(())
}

async fn held(tx: &mut Transaction<'_, Postgres>, k: Key, d: &Delivery) -> Result<HeldClaim> {
    Ok(HeldClaim {
        claim_generation: d.claim_generation.ok_or(DeliveryError::Stale)?,
        runtime_account: delivery_account(d),
        lease_until: d.lease_until.ok_or(DeliveryError::Stale)?,
        run_fence: store::fence(tx, k.scope, d).await?,
    })
}

async fn transport_fence(
    tx: &mut Transaction<'_, Postgres>,
    k: Key,
    d: &Delivery,
    caller: Executor<'_>,
) -> Result<Option<i64>> {
    match (caller, d.offer_epoch) {
        (Executor::Managed { .. }, None) if !d.local() => Ok(None),
        (Executor::Agent(_), Some(offered)) => {
            let current = store::carrier_for_commit(tx, k.scope, d.machine_id)
                .await?
                .ok_or(DeliveryError::Stale)?
                .epoch;
            // A durable receipt belongs to the Machine across reconnects.
            if current != offered && d.state != "receipted" {
                return Err(DeliveryError::Stale);
            }
            Ok(Some(current))
        }
        _ => Err(DeliveryError::Stale),
    }
}

// Post-claim execution survives reconnect. The request identifies the current
// carrier independently of the transport epoch that originally offered the work.
async fn execution_carrier(
    tx: &mut Transaction<'_, Postgres>,
    k: Key,
    d: &Delivery,
    caller: Executor<'_>,
    epoch: Option<i64>,
    commit_fence: bool,
) -> Result<()> {
    match (caller, epoch) {
        (Executor::Managed { .. }, None) if !d.local() && d.offer_epoch.is_none() => Ok(()),
        (Executor::McpNotifier(_), None)
            if !d.local()
                && d.offer_epoch.is_none()
                && d.task_carrier_epoch.is_none()
                && sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS (SELECT 1 FROM machines
                     WHERE (organization_id,id)=($1,$2) AND kind='managed_service')",
                )
                .bind(k.scope.organization_id)
                .bind(d.machine_id)
                .fetch_one(&mut **tx)
                .await? =>
        {
            Ok(())
        }
        (Executor::Agent(_) | Executor::McpNotifier(_), Some(epoch))
            if (!matches!(caller, Executor::McpNotifier(_)) || d.offer_epoch.is_some())
                && store::carrier_query(tx, k.scope, d.machine_id, commit_fence)
                    .await?
                    .is_some_and(|c| c.epoch == epoch) =>
        {
            Ok(())
        }
        _ => Err(DeliveryError::Stale),
    }
}

#[derive(Clone, Copy)]
pub(crate) enum RunAnchor {
    Schedule(Uuid),
    Trigger(Uuid),
}

pub(crate) enum RunNotifier<'a> {
    Machine(&'a str),
    Mcp(&'a str),
}

impl Dispatch {
    pub(crate) async fn notify_agent_run(
        &self,
        scope: WorkspaceScope,
        notifier: RunNotifier<'_>,
        run: RunAnchor,
        fence: owlspace_types::kanban::NotifyFence,
        input: kanban::Notify<'_>,
        needs_attention: bool,
    ) -> Result<Uuid> {
        let (schedule, trigger) = match run {
            RunAnchor::Schedule(id) => (Some(id), None),
            RunAnchor::Trigger(id) => (None, Some(id)),
        };
        let mut tx = self.auth.begin_read().await?;
        let delivery_id = sqlx::query_scalar("SELECT id FROM deliveries
            WHERE (organization_id,workspace_id)=($1,$2) AND (schedule_run_id=$3 OR trigger_run_id=$4)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(schedule).bind(trigger)
            .fetch_optional(&mut *tx).await?.ok_or(DeliveryError::NotFound)?;
        tx.commit().await?;
        self.notify_run(
            match notifier {
                RunNotifier::Machine(bearer) => Executor::Agent(bearer),
                RunNotifier::Mcp(bearer) => Executor::McpNotifier(bearer),
            },
            ClaimFence {
                attempt: AttemptFence {
                    workspace: scope,
                    delivery_id,
                    attempt_generation: fence.attempt_generation,
                },
                claim_generation: fence.claim_generation,
                carrier_epoch: fence.carrier_epoch,
            },
            input,
            needs_attention,
        )
        .await
    }

    pub(super) async fn notify_run(
        &self,
        caller: Executor<'_>,
        fence: ClaimFence,
        input: kanban::Notify<'_>,
        needs_attention: bool,
    ) -> Result<Uuid> {
        use crate::inbox::{self, NotificationCategory, NotificationInput};
        let k = fence.attempt.key();
        let (mut tx, d, admission) = self.held_tx(caller, fence, true).await?;
        if !d.automation()
            || (matches!(caller, Executor::Managed { .. })
                && store::workspace_shared(&mut tx, k, &d).await?)
        {
            return Err(DeliveryError::NotFound);
        }
        admission?;
        input.validate()?;
        let (kind, run) = super::automation::run_anchor(&d);
        let request = kanban::Idempotency::new_for_ids(
            k.scope,
            (None, Some(d.target_agent_id)),
            "automation.notify",
            input.idempotency_key,
            &(kind, run, input.title, input.body, needs_attention),
        )?;
        if let Some(id) = request
            .admit_notify(&mut tx, kanban::NotifyLimit::default())
            .await?
        {
            return Ok(id);
        }
        let recipients = super::automation::recipients(&self.auth, &mut tx, k.scope, &d).await?;
        let id = Uuid::new_v4();
        request.record(&mut tx, id).await?;
        let batch = inbox::record_batch(
            &mut tx,
            k.scope,
            recipients.iter().map(|&recipient| NotificationInput {
                id: Uuid::new_v4(),
                scope: k.scope,
                recipient_account_id: recipient,
                category: if needs_attention {
                    NotificationCategory::NeedsAction
                } else {
                    NotificationCategory::Update
                },
                reason: "agent_notify".into(),
                anchor_kind: kind.into(),
                anchor_id: run,
                source_kind: "agent_notify".into(),
                source_id: id,
                gate_id: None,
                message_id: None,
                comment_id: None,
                title: input.title.map(str::to_owned),
                body: Some(input.body.to_owned()),
                created_at: None,
            }),
        )
        .await?;
        tx.commit().await?;
        self.committed(batch.next_wake_at);
        self.auth.inbox_hints(k.scope, recipients).await;
        Ok(id)
    }
}
