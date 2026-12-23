use owlspace_types::{fleet::DeliveryPurpose, ws::GatewayPushRequest};
use sqlx::{PgPool, Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use tokio::{sync::watch, task::JoinHandle, time::Instant};
use uuid::Uuid;

use crate::{
    authority::WorkspaceScope,
    jobs::{
        DueJobOutcome, GatewayAttempt, GatewayClient, JobRunner, WakeCoordinator,
        scan::{Attempt, Queue},
    },
};

use super::{
    AttemptFence, Availability, DeliveryTransport, Dispatch, ExecutionTarget,
    MANAGED_REQUEST_TIMEOUT, ManagedClaim, Offer, OfferRoute,
    lifecycle::Result,
    status,
    store::{self, Carrier, Delivery, Key, LockAttempt},
};

const CLAIM_WINDOW: Duration = Duration::minutes(5);
pub(super) const MAX_PENDING_AGE: Duration = Duration::minutes(15);
// Managed delivery can spend a full external timeout on each of availability and delivery.
const ATTEMPT_LEASE: Duration = Duration::seconds(45);
const RETRY_DELAY: Duration = Duration::seconds(5);
const RECEIPT_RETRY: Duration = Duration::seconds(10);
const _: () = assert!(
    ATTEMPT_LEASE.is_positive()
        && ATTEMPT_LEASE.unsigned_abs().as_secs() > 2 * MANAGED_REQUEST_TIMEOUT.as_secs()
);
const PARALLEL: usize = 16;
const HOT_BATCH: u32 = 100;

/// Process-local post-commit drain. The persistent due-job pass uses the same engine.
#[derive(Clone)]
pub struct DrainWorker {
    pub(crate) jobs: JobRunner,
    pub(crate) wake: WakeCoordinator,
}

impl DrainWorker {
    /// Signal committed work, including from non-HTTP producers in internal mode.
    #[must_use]
    pub fn wake_coordinator(&self) -> WakeCoordinator {
        self.wake.clone()
    }

    /// Start servicing committed wake signals. An empty queue has no timer.
    #[must_use]
    pub fn spawn(self, mut shutdown: watch::Receiver<()>) -> JoinHandle<()> {
        tokio::spawn(async move {
            while self.wake.wait_for_tick(None, &mut shutdown).await {
                let wake = match self.jobs.fire_and_drain(HOT_BATCH).await {
                    Ok(result) => result.next_wake_at,
                    Err(error) => {
                        tracing::warn!(%error,"dispatch drain pass failed");
                        Some(OffsetDateTime::now_utc() + RETRY_DELAY)
                    }
                };
                if let Some(wake) = wake {
                    self.wake.arm_earlier(wake);
                }
            }
        })
    }
}

#[derive(Clone, sqlx::FromRow)]
struct Candidate {
    organization_id: Uuid,
    workspace_id: Uuid,
    id: Uuid,
    machine_id: Uuid,
    managed: bool,
    byo: bool,
    workspace_shared: bool,
}

impl Candidate {
    const fn key(&self) -> Key {
        Key {
            scope: WorkspaceScope {
                organization_id: self.organization_id,
                workspace_id: self.workspace_id,
            },
            id: self.id,
        }
    }
}

pub(crate) async fn run(
    dispatch: &Dispatch,
    pool: &PgPool,
    gateway: Option<&GatewayClient>,
    max: u32,
    deadline: Instant,
) -> Result<DueJobOutcome> {
    let sweep = Queue::Dispatch.scan(pool,
        ",machine_id, route_mode='managed' AS managed,
        EXISTS (SELECT 1 FROM cloud_service_connections c WHERE
            (c.organization_id,c.machine_id)=(deliveries.organization_id,deliveries.machine_id)) AS byo,
        EXISTS (SELECT 1 FROM machines m WHERE
            (m.organization_id,m.id)=(deliveries.organization_id,deliveries.machine_id)
            AND m.ownership_mode='workspace_shared') AS workspace_shared",
        max, PARALLEL, deadline,
        |candidate| pass_one(dispatch, gateway, candidate, deadline),
    ).await?;
    let hints = status::publish(dispatch, pool, gateway, max).await?;
    // Claims settle before reading the deadline. A failed push may replace its
    // attempt lease with the earlier retry deadline, including in external mode.
    let (dispatch_wake, status_wake) = tokio::try_join!(
        Queue::Dispatch.wake(pool, sweep.back_off()),
        Queue::Status.wake(pool, hints.back_off()),
    )?;
    Ok(DueJobOutcome {
        processed: sweep.processed + hints.processed,
        next_wake_at: dispatch_wake.into_iter().chain(status_wake).min(),
    })
}

#[expect(
    clippy::too_many_lines,
    reason = "validate, fence, and settle one offer in order"
)]
async fn pass_one(
    dispatch: &Dispatch,
    gateway: Option<&GatewayClient>,
    candidate: Candidate,
    admission_deadline: Instant,
) -> Result<Attempt> {
    let k = candidate.key();
    let executor = dispatch.auth.executor_for(
        k.scope,
        candidate.machine_id,
        candidate.workspace_shared || candidate.managed,
        !candidate.workspace_shared && candidate.byo,
    );
    let lane = dispatch.auth.admit_workspace_worker(k.scope).await;
    if Instant::now() >= admission_deadline {
        return Ok(Attempt::Stale);
    }
    let (mut tx, d, admission) = match store::lock_attempt(
        &dispatch.auth,
        k,
        true,
        store::Policy::Replay { check_write: false },
    )
    .await?
    {
        LockAttempt::Admitted(locked) => locked,
        LockAttempt::Stale => return Ok(Attempt::Stale),
        LockAttempt::Busy => return Ok(Attempt::Busy),
    };
    let now = store::now(&mut tx).await?;
    if d.dispatch_due_at.is_none_or(|due| due > now) {
        tx.rollback().await?;
        return Ok(Attempt::Stale);
    }
    let Some(anchor) = dispatch
        .live_anchor(&mut tx, k, &d, d.state != "claimed")
        .await?
    else {
        store::terminal(&mut tx, k, "superseded", "admission_changed").await?;
        tx.commit().await?;
        return Ok(Attempt::Performed(1));
    };
    if d.state != "claimed" && !store::route_matches(&mut tx, k, &d, &anchor).await? {
        store::terminal(&mut tx, k, "superseded", "project_route_changed").await?;
        dispatch.refresh_route(&mut tx, k, &d).await?;
        tx.commit().await?;
        return Ok(Attempt::Performed(1));
    }
    if let Some(reason) = failure_reason(&d, now) {
        let (_, effects) = dispatch
            .fail(
                &mut tx,
                k,
                &d,
                &anchor,
                reason,
                (None, admission.replay_ttl),
            )
            .await?;
        tx.commit().await?;
        drop(lane);
        dispatch.committed_effects(k.scope, now, effects).await;
        return Ok(Attempt::Performed(1));
    }
    let ws =
        if executor.is_none() && !candidate.workspace_shared && !candidate.byo && gateway.is_some()
        {
            store::carrier(&mut tx, k.scope, d.machine_id).await?
        } else {
            None
        };
    if executor.is_none() && ws.is_none() {
        retry(
            &mut tx,
            k,
            d.claim_by.unwrap_or(d.pending_since + MAX_PENDING_AGE),
        )
        .await?;
        tx.commit().await?;
        return Ok(Attempt::Performed(1));
    }
    let epoch = ws.as_ref().map(|c| c.epoch);
    // A changed carrier closes an unacknowledged generation. A resend to the
    // same carrier keeps both generation and deadline.
    let generation =
        d.attempt_generation + i64::from(d.state == "pending" || d.offer_epoch != epoch);
    let deadline = d
        .claim_by
        .unwrap_or_else(|| (now + CLAIM_WINDOW).min(d.pending_since + MAX_PENDING_AGE));
    let (wire_version, route) = route(&mut tx, k, &d).await?;
    if Instant::now() >= admission_deadline {
        tx.rollback().await?;
        return Ok(Attempt::Stale);
    }
    mark_offered(&mut tx, k, generation, epoch, now, deadline).await?;
    tx.commit().await?;
    drop(lane);
    let offer = Offer {
        wire_version,
        delivery_id: k.id,
        attempt_generation: generation,
        workspace_id: k.scope.workspace_id,
        machine_id: d.machine_id,
        target_agent_id: d.target_agent_id,
        purpose: offer_purpose(&d),
        claim_by: deadline,
        card_id: d.card_id,
        board_id: d.board_id,
        channel_id: d.channel_id,
        thread_epoch: d.thread_epoch,
        automation_run_id: d.schedule_run_id.or(d.trigger_run_id),
        route,
    };
    let result = send_offer(dispatch, executor, &candidate, gateway, k, offer, ws).await;
    let settled = settle(dispatch, k, generation, now + ATTEMPT_LEASE, epoch, result).await;
    if generation != d.attempt_generation {
        dispatch
            .auth
            .publish_usage(crate::UsageEvent::Delivery {
                scope: k.scope,
                kind: crate::UsageDelivery::Agent { generation },
                delivery_id: k.id,
            })
            .await;
    }
    settled?;
    Ok(Attempt::Performed(1))
}

fn offer_purpose(delivery: &Delivery) -> DeliveryPurpose {
    match delivery.purpose.as_str() {
        "work" => DeliveryPurpose::Work,
        "attention" => DeliveryPurpose::Attention,
        "automation" => DeliveryPurpose::Automation,
        _ => unreachable!("delivery purpose is checked by PostgreSQL"),
    }
}

async fn mark_offered(
    tx: &mut Transaction<'_, Postgres>,
    k: Key,
    generation: i64,
    epoch: Option<i64>,
    now: OffsetDateTime,
    deadline: OffsetDateTime,
) -> Result<()> {
    // Replaying the same offer does not create a new observable status generation.
    sqlx::query("UPDATE deliveries SET state='offered',attempt_generation=$4,offer_epoch=$5,
        first_offered_at=COALESCE(first_offered_at,$6),claim_by=$7,attempt_lease_until=$8,retry_at=NULL,
        receipted_at=NULL,route_resolution=CASE WHEN attempt_generation<>$4 THEN NULL ELSE route_resolution END,
        status_dirty_generation=status_dirty_generation+(attempt_generation<>$4)::int,
        status_dirty_at=CASE WHEN attempt_generation<>$4 THEN clock_timestamp() ELSE status_dirty_at END,updated_at=$6
        WHERE (organization_id,workspace_id,id)=($1,$2,$3)")
        .bind(k.scope.organization_id)
        .bind(k.scope.workspace_id)
        .bind(k.id)
        .bind(generation)
        .bind(epoch)
        .bind(now)
        .bind(deadline)
        .bind(now + ATTEMPT_LEASE)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn send_offer(
    dispatch: &Dispatch,
    executor: Option<&dyn super::ManagedAgentExecutor>,
    candidate: &Candidate,
    gateway: Option<&GatewayClient>,
    k: Key,
    offer: Offer,
    ws: Option<Carrier>,
) -> GatewayAttempt {
    if let Some(executor) = executor {
        let target = ExecutionTarget {
            workspace: k.scope,
            machine_id: offer.machine_id,
            agent_id: offer.target_agent_id,
        };
        if candidate.workspace_shared
            || tokio::time::timeout(MANAGED_REQUEST_TIMEOUT, executor.check_availability(target))
                .await
                == Ok(Availability::Available)
        {
            let claim = ManagedClaim {
                dispatch: dispatch.clone(),
                attempt: AttemptFence {
                    workspace: k.scope,
                    delivery_id: k.id,
                    attempt_generation: offer.attempt_generation,
                },
                target,
                byo: candidate.byo && !candidate.workspace_shared,
            };
            match tokio::time::timeout(MANAGED_REQUEST_TIMEOUT, executor.deliver(offer, claim))
                .await
            {
                Ok(DeliveryTransport::Delivered) => GatewayAttempt::Delivered,
                Ok(DeliveryTransport::PermanentFailure) => GatewayAttempt::Permanent,
                Ok(DeliveryTransport::Retry) | Err(_) => GatewayAttempt::Retry,
            }
        } else {
            GatewayAttempt::Retry
        }
    } else if let (Some(gateway), Some(Carrier { epoch, gateway_url })) = (gateway, ws) {
        gateway
            .push(
                &gateway_url,
                GatewayPushRequest::Machine {
                    workspace_id: k.scope.workspace_id.to_string(),
                    machine_id: offer.machine_id.to_string(),
                    epoch,
                    frame: owlspace_types::ws::GatewayMachineFrame::Wakeup(Box::new(offer)),
                },
            )
            .await
    } else {
        unreachable!("an attempt has a transport")
    }
}

fn failure_reason(d: &Delivery, now: OffsetDateTime) -> Option<&'static str> {
    if d.state == "claimed" {
        Some("execution_lease_expired")
    } else if d.claim_by.is_some_and(|t| t <= now) {
        Some("claim_deadline_expired")
    } else if d.pending_since + MAX_PENDING_AGE <= now {
        Some("delivery_deadline_expired")
    } else {
        None
    }
}

async fn retry(tx: &mut Transaction<'_, Postgres>, k: Key, when: OffsetDateTime) -> Result<()> {
    sqlx::query("UPDATE deliveries SET retry_at=$4,attempt_lease_until=NULL WHERE (organization_id,workspace_id,id)=($1,$2,$3)")
        .bind(k.scope.organization_id).bind(k.scope.workspace_id).bind(k.id).bind(when).execute(&mut **tx).await?;
    Ok(())
}

async fn route(
    tx: &mut Transaction<'_, Postgres>,
    k: Key,
    d: &Delivery,
) -> Result<(u32, OfferRoute)> {
    if !d.local() {
        return Ok((1, OfferRoute::Managed));
    }
    let Some(project_id) = d.project_id else {
        return Ok((1, OfferRoute::Greenfield));
    };
    let (display_name, match_name, root_id, mapping, multi, version): (String, String, Uuid, Option<String>, bool, i64) = sqlx::query_as(
        "SELECT p.name, root.match_name, root.id, mapping.path, EXISTS (SELECT 1 FROM workspace_project_roots other
            WHERE (other.organization_id, other.workspace_id, other.project_id)=(p.organization_id,p.workspace_id,p.id)
            AND other.id<>p.primary_root_id), m.binding_version
        FROM workspace_projects p JOIN workspace_project_roots root
          ON (root.organization_id,root.workspace_id,root.project_id,root.id)=(p.organization_id,p.workspace_id,p.id,p.primary_root_id)
        JOIN machines m ON (m.organization_id,m.id)=(p.organization_id,$4)
        LEFT JOIN workspace_project_machines mapping
          ON (mapping.organization_id,mapping.workspace_id,mapping.project_id,mapping.machine_id,mapping.root_id)
            =(p.organization_id,p.workspace_id,p.id,m.id,p.primary_root_id)
        WHERE (p.organization_id,p.workspace_id,p.id)=($1,$2,$3)")
        .bind(k.scope.organization_id).bind(k.scope.workspace_id).bind(project_id).bind(d.machine_id).fetch_one(&mut **tx).await?;
    Ok((
        if multi { 2 } else { 1 },
        OfferRoute::Project {
            project_id,
            name: if multi { display_name } else { match_name },
            mapping: if multi { None } else { mapping },
            primary_root_id: (!multi).then_some(root_id),
            binding_version: multi.then_some(version),
        },
    ))
}

async fn settle(
    dispatch: &Dispatch,
    k: Key,
    generation: i64,
    lease: OffsetDateTime,
    epoch: Option<i64>,
    result: GatewayAttempt,
) -> Result<()> {
    let policy = if result == GatewayAttempt::Permanent {
        store::Policy::Replay { check_write: false }
    } else {
        store::Policy::Read
    };
    let Some((mut tx, d, admission)) =
        store::lock_with_policy(&dispatch.auth, k, false, policy).await?
    else {
        return Ok(());
    };
    if d.state != "offered"
        || d.attempt_generation != generation
        || d.offer_epoch != epoch
        || d.attempt_lease_until != Some(lease)
    {
        tx.rollback().await?;
        return Ok(());
    }
    let now = store::now(&mut tx).await?;
    if lease <= now {
        tx.rollback().await?;
        return Ok(());
    }
    let Some(anchor) = dispatch.live_anchor(&mut tx, k, &d, true).await? else {
        store::terminal(&mut tx, k, "superseded", "admission_changed").await?;
        tx.commit().await?;
        return Ok(());
    };
    if store::route_matches(&mut tx, k, &d, &anchor).await? {
        let result = if let Some(epoch) = epoch
            && result != GatewayAttempt::Gone
            && store::carrier(&mut tx, k.scope, d.machine_id)
                .await?
                .is_none_or(|c| c.epoch != epoch)
        {
            GatewayAttempt::Retry
        } else {
            result
        };
        match result {
            GatewayAttempt::Gone => {
                sqlx::query("DELETE FROM ws_connections WHERE (organization_id,workspace_id,machine_id,connection_epoch)=($1,$2,$3,$4)")
                    .bind(k.scope.organization_id).bind(k.scope.workspace_id).bind(d.machine_id).bind(epoch).execute(&mut *tx).await?;
                retry(&mut tx, k, now + RETRY_DELAY).await?;
            }
            GatewayAttempt::Permanent => {
                let (_, effects) = dispatch
                    .fail(
                        &mut tx,
                        k,
                        &d,
                        &anchor,
                        "executor_refused",
                        (None, admission.replay_ttl),
                    )
                    .await?;
                tx.commit().await?;
                dispatch.committed_effects(k.scope, now, effects).await;
                return Ok(());
            }
            GatewayAttempt::Delivered => retry(&mut tx, k, now + RECEIPT_RETRY).await?,
            GatewayAttempt::Retry => retry(&mut tx, k, now + RETRY_DELAY).await?,
        }
    } else {
        store::terminal(&mut tx, k, "superseded", "project_route_changed").await?;
        dispatch.refresh_route(&mut tx, k, &d).await?;
    }
    tx.commit().await?;
    Ok(())
}
