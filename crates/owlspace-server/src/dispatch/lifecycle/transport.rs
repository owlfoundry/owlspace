//! Transport acceptance and refusal of an offered delivery.

use super::Refusal;
use super::{
    AttemptFence, CarrierFence, DeliveryError, Dispatch, Executor, Result, TransportDisposition,
};
use crate::authority::AuthorityError;
use crate::dispatch::ExecutionTarget;
use crate::dispatch::ObserverEffects;
use crate::dispatch::managed::attention_blocker_in;
use crate::dispatch::store;
use crate::dispatch::store::{Delivery, Key, Policy};
use sqlx::{Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

impl Dispatch {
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
        folders_revision: i64,
        refusal: Refusal,
    ) -> Result<TransportDisposition> {
        self.transport(fence, Some((folders_revision, refusal)))
            .await
    }

    async fn transport(
        &self,
        fence: CarrierFence,
        refusal: Option<(i64, Refusal)>,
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
        let (refusal, after_receipt) = if let Some((revision, refusal)) = refusal {
            if d.local() {
                store::check_folders_revision(&mut tx, key, &d, revision).await?;
            }
            let terminal_folder_failure = matches!(
                refusal,
                Refusal::FoldersUnavailable | Refusal::MultiRootUnsupported
            );
            if terminal_folder_failure && (!d.local() || d.state == "claimed") {
                return Err(DeliveryError::Stale);
            }
            (Some(refusal), terminal_folder_failure)
        } else {
            (None, false)
        };
        store::check_carrier(&mut tx, key, &d, fence.carrier_epoch, after_receipt).await?;
        self.set_transport(tx, key, d, refusal, after_receipt, admission.replay_ttl)
            .await
    }

    pub(in crate::dispatch) async fn managed_transport(
        &self,
        caller: Executor<'_>,
        attempt: AttemptFence,
        refusal: Option<Refusal>,
        cloud_offer: Option<&crate::dispatch::Offer>,
    ) -> Result<TransportDisposition> {
        if matches!(
            refusal,
            Some(Refusal::FoldersUnavailable | Refusal::MultiRootUnsupported)
        ) {
            return Err(DeliveryError::Stale);
        }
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

    pub(super) async fn set_transport(
        &self,
        mut tx: Transaction<'_, Postgres>,
        key: Key,
        d: Delivery,
        refusal: Option<Refusal>,
        after_receipt: bool,
        replay_ttl: std::result::Result<Duration, AuthorityError>,
    ) -> Result<TransportDisposition> {
        if d.state == "claimed" || (d.state == "receipted" && !after_receipt) {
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
            Some(Refusal::FoldersUnavailable) => Some("folders_unavailable"),
            Some(Refusal::MultiRootUnsupported) => Some("multi_root_unsupported"),
            Some(Refusal::Incompatible) => Some("executor_refused"),
            _ => None,
        };
        if let Some(reason) = terminal {
            let anchor = self
                .live_anchor(&mut tx, key, &d, true)
                .await?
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
                let attempt = AttemptFence {
                    workspace: s,
                    delivery_id: key.id,
                    attempt_generation: d.attempt_generation,
                };
                let target = ExecutionTarget {
                    workspace: s,
                    machine_id: d.machine_id,
                    agent_id: d.target_agent_id,
                };
                if attention_blocker_in(&mut tx, attempt, target, Some(blocker), false)
                    .await?
                    .is_none()
                {
                    return Err(DeliveryError::Stale);
                }
                sqlx::query("UPDATE deliveries SET state='parked',reason='deferred',retry_at=NULL,claim_by=NULL,
                    attempt_lease_until=NULL,lease_until=NULL,offered_folders_revision=NULL,
                    parked_blocker_delivery_id=$4,parked_blocker_claim_generation=$5
                    WHERE (organization_id,workspace_id,id)=($1,$2,$3)")
                    .bind(s.organization_id).bind(s.workspace_id).bind(key.id).bind(blocker.delivery_id).bind(blocker.claim_generation)
                    .execute(&mut *tx).await?;
                (TransportDisposition::Parked, None)
            }
            Some(refusal) => {
                let reason = match refusal {
                    Refusal::Capacity => "capacity",
                    Refusal::Draining => "draining",
                    Refusal::Incompatible
                    | Refusal::Deferred(_)
                    | Refusal::FoldersUnavailable
                    | Refusal::MultiRootUnsupported => unreachable!(),
                };
                let retry = claim_by.min(now + refusal_delay(key.id, d.transport_refusal_count));
                sqlx::query("UPDATE deliveries SET state='pending',reason=$4,retry_at=$5,attempt_lease_until=NULL,
                    offered_folders_revision=NULL,transport_refusal_count=least(transport_refusal_count+1,5)
                    WHERE (organization_id,workspace_id,id)=($1,$2,$3)")
                    .bind(s.organization_id).bind(s.workspace_id).bind(key.id).bind(reason).bind(retry)
                    .execute(&mut *tx).await?;
                (TransportDisposition::Refused, Some(retry))
            }
        };
        tx.commit().await?;
        self.committed(wake);
        Ok(result)
    }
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

pub(super) async fn transport_fence(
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
pub(super) async fn execution_carrier(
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
