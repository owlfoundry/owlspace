//! Claim, reconcile, and maintain the active execution lease.

use super::{
    AttemptFence, ClaimBinding, ClaimFence, DeliveryError, Dispatch, Executor, HeldClaim,
    RUN_LEASE, Reconciliation, Result, execution_carrier, transport_fence,
};
use super::{Claim, ClaimedDelivery, Refusal, delivery_account};
use crate::context_observations::Claim as ObservationClaim;
use crate::dispatch::managed::{Worker, attention_blocker_in};
use crate::dispatch::store;
use crate::dispatch::store::{Delivery, Key, Policy};
use crate::dispatch::{ExecutionTarget, input};
use crate::kanban;
use owlspace_types::dispatch::{ClaimDelivery, DeliveryAccountPin};
use sqlx::{Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

impl Dispatch {
    /// Claim a matching attempt with a target Agent Credential.
    /// # Errors
    /// Returns a masked authority error, stale fence or binding, or persistence error.
    pub async fn claim(
        &self,
        bearer: &str,
        attempt: AttemptFence,
        applied_binding: Option<(i64, i64)>,
    ) -> Result<Claim> {
        self.claim_as(
            Executor::Agent(bearer),
            attempt,
            applied_binding.map(|(version, folders_revision)| ClaimBinding {
                version,
                folders_revision,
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
                folders_revision: request.folders_revision,
            }),
            Some(request.carrier_epoch),
        )
        .await
    }

    pub(in crate::dispatch) async fn claim_as(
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
    pub(in crate::dispatch) async fn claim_with_worker(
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
        if anchor.is_none() {
            store::terminal(&mut tx, k, "superseded", "admission_changed").await?;
            tx.commit().await?;
            self.committed(Some(now));
            return Err(DeliveryError::Stale);
        }
        let carrier_epoch = transport_fence(&mut tx, k, &d, caller).await?;
        if d.local() {
            let binding = applied.ok_or(DeliveryError::Stale)?;
            store::check_folders_revision(&mut tx, k, &d, binding.folders_revision).await?;
        }
        let runtime_account = check_binding(&mut tx, k, &d, applied).await?;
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
        // The Workspace fence serializes blocker detection with claim and completion.
        if worker.is_some() && d.purpose == "attention" && d.channel_id.is_some() {
            let target = ExecutionTarget {
                workspace: k.scope,
                machine_id: d.machine_id,
                agent_id: d.target_agent_id,
            };
            if let Some(blocker) =
                attention_blocker_in(&mut tx, attempt, target, None, false).await?
            {
                self.set_transport(
                    tx,
                    k,
                    d,
                    Some(Refusal::Deferred(blocker)),
                    true,
                    admission.replay_ttl,
                )
                .await?;
                return Err(DeliveryError::Stale);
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
        crate::dispatch::automation::mark_running(&mut tx, k.scope, &d, now).await?;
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

    pub(in crate::dispatch) async fn reconcile_as(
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
        self.observe(Executor::Agent(bearer), fence, true, running, None)
            .await
    }

    /// Record evidence that this lease is executing, without extending the lease.
    /// # Errors
    /// Returns a masked authority, stale fence, or persistence error.
    pub async fn report(&self, bearer: &str, fence: ClaimFence) -> Result<()> {
        self.observe(Executor::Agent(bearer), fence, false, true, None)
            .await
            .map(|_| ())
    }

    pub(in crate::dispatch) async fn observe(
        &self,
        caller: Executor<'_>,
        fence: ClaimFence,
        renew: bool,
        running: bool,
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
        let dirty: bool = sqlx::query_scalar(
            "UPDATE deliveries d SET lease_until=$4,
            status_dirty_generation=status_dirty_generation+change.dirty::int,
            status_dirty_at=CASE WHEN change.dirty AND status_dirty_generation=status_notified_generation THEN $6 ELSE status_dirty_at END,
            task_status=CASE WHEN $5 THEN 'running' ELSE task_status END,
            task_observed_at=CASE WHEN $5 THEN $6 ELSE task_observed_at END,
            task_carrier_epoch=CASE WHEN $5 THEN $7 ELSE task_carrier_epoch END,updated_at=$6
            FROM (SELECT ($5 AND (card_id IS NOT NULL OR channel_id IS NOT NULL) AND (
                      task_status IS DISTINCT FROM 'running' OR task_observed_at<=$8
                      OR task_carrier_epoch IS DISTINCT FROM $7)) AS dirty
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
        .bind(now - RUN_LEASE)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        self.committed(Some(if dirty { now } else { lease.lease_until }));
        Ok(lease)
    }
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
