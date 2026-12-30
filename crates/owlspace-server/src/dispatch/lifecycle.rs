mod claim;
mod complete;
mod read;
mod transport;

use transport::{execution_carrier, transport_fence};

use owlspace_types::dispatch::DeliveryAccountPin;
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService},
    authority::{AuthorityError, WorkspaceAction, WorkspaceScope},
    kanban::{self, KanbanError},
};

use super::{
    DeliveryInput, ObserverEffects,
    store::{self, Admission, AdmissionPolicy, AnchorState, Delivery, Key, Policy},
};

pub(super) const RUN_LEASE: Duration = Duration::minutes(5);

#[derive(Clone, Copy, Default)]
pub(super) struct ClaimBinding {
    version: i64,
    account_slot: Option<Uuid>,
    account_generation: Option<i64>,
    folders_revision: i64,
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
    FoldersUnavailable,
    MultiRootUnsupported,
    Deferred(AttentionBlocker),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::FromRow)]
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
    FoldersUnavailable,
    MultiRootUnsupported,
    BusinessSkip(BusinessSkipReason),
}

impl CompletionOutcome {
    const fn failure_reason(self) -> Option<&'static str> {
        match self {
            Self::Failed => Some("executor_failed"),
            Self::FoldersUnavailable => Some("folders_unavailable"),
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
            wake: auth.state.dispatch_wake.clone(),
            auth,
        }
    }

    pub(super) fn committed(&self, wake: Option<OffsetDateTime>) {
        ObserverEffects::committed(wake);
        if let Some(deadline) = wake {
            self.wake.arm_earlier(deadline);
        }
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

pub(super) fn delivery_account(d: &Delivery) -> Option<DeliveryAccountPin> {
    d.runtime_account_generation
        .map(|generation| DeliveryAccountPin {
            slot_id: d.runtime_account_slot,
            generation,
        })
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
