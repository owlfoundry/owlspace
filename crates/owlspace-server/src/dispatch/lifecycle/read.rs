//! Read a delivery's immutable inputs and held context.

use super::{ClaimFence, DeliveryError, Dispatch, Executor, Result};
use crate::context_observations::Claim as ObservationClaim;
use crate::context_observations::{Observation, Refresh};
use crate::dispatch::store;
use crate::dispatch::store::{Delivery, Key};
use crate::dispatch::{ChannelInput, DeliveryInput, ManagedHistory, ManagedWorkerFence, input};
use sqlx::{Postgres, Transaction};

impl Dispatch {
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

    pub(in crate::dispatch) async fn read_input_as(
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

    pub(in crate::dispatch) async fn read_held_input(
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

    pub(in crate::dispatch) async fn read_input_snapshot(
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

    pub(in crate::dispatch) async fn read_managed_input(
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

    pub(in crate::dispatch) async fn check_worker(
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

    pub(in crate::dispatch) async fn read_managed_history(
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
}
