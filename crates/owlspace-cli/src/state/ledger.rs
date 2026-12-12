use std::{collections::BTreeMap, path::PathBuf};

use owlspace_types::dispatch::{DeliveryClaimFence, DeliveryOutcome};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    ProfileState, StateError, StateResult,
    storage::{self, Format},
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
pub struct AttemptKey {
    pub workspace_id: Uuid,
    pub delivery_id: Uuid,
    pub attempt_generation: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutePin {
    Greenfield,
    Project {
        project_id: Uuid,
        directory: PathBuf,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct PendingOutcome {
    pub operation_id: Uuid,
    pub outcome: DeliveryOutcome,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Attempt {
    pub agent_id: Uuid,
    pub pin: RoutePin,
    /// The RFC3339 deadline from the original offer, preserved across redelivery.
    pub claim_by: String,
    #[serde(default)]
    fence: Option<DeliveryClaimFence>,
    #[serde(default)]
    run_fence: Option<Uuid>,
    #[serde(default)]
    pending_outcome: Option<PendingOutcome>,
    #[serde(default)]
    settled: bool,
}

impl Attempt {
    #[must_use]
    pub fn receipt(agent_id: Uuid, pin: RoutePin, claim_by: String) -> Self {
        Self {
            agent_id,
            pin,
            claim_by,
            fence: None,
            run_fence: None,
            pending_outcome: None,
            settled: false,
        }
    }

    #[must_use]
    pub fn fence(&self) -> Option<&DeliveryClaimFence> {
        self.fence.as_ref()
    }

    #[must_use]
    pub fn run_fence(&self) -> Option<Uuid> {
        self.run_fence
    }

    #[must_use]
    pub fn pending_outcome(&self) -> Option<PendingOutcome> {
        self.pending_outcome
    }

    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.settled
    }
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct DeliveryLedger {
    workspaces: BTreeMap<Uuid, BTreeMap<Uuid, DeliveryRecord>>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct DeliveryRecord {
    attempts: BTreeMap<i64, Attempt>,
    /// One durable invocation identity per stable delivery, even as attempts roll over.
    invocation: Option<InvocationIntent>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct InvocationIntent {
    pub attempt_generation: i64,
    pub input_id: Uuid,
}

impl DeliveryLedger {
    /// Count locally observed deliveries without exposing their contents.
    #[must_use]
    pub fn delivery_count(&self) -> usize {
        self.workspaces.values().map(BTreeMap::len).sum()
    }

    pub(crate) fn has_pending_recovery(&self) -> bool {
        self.workspaces
            .values()
            .flat_map(BTreeMap::values)
            .flat_map(|record| record.attempts.values())
            .any(|attempt| !attempt.is_settled() || attempt.pending_outcome().is_some())
    }

    // Receipt-only attempts can be carried across a restart. Claims and unresolved
    // outcomes cannot be treated as idle until their durable fence is settled.
    pub(crate) fn blocks_upgrade(&self) -> bool {
        self.workspaces
            .values()
            .flat_map(BTreeMap::values)
            .flat_map(|record| record.attempts.values())
            .any(|attempt| {
                (!attempt.is_settled() && attempt.fence().is_some())
                    || attempt.pending_outcome().is_some()
            })
    }

    fn record(&self, key: AttemptKey) -> Option<&DeliveryRecord> {
        self.workspaces
            .get(&key.workspace_id)?
            .get(&key.delivery_id)
    }

    fn record_mut(&mut self, key: AttemptKey) -> Option<&mut DeliveryRecord> {
        self.workspaces
            .get_mut(&key.workspace_id)?
            .get_mut(&key.delivery_id)
    }

    #[must_use]
    pub fn attempt(&self, key: AttemptKey) -> Option<&Attempt> {
        let attempt = self.record(key)?.attempts.get(&key.attempt_generation)?;
        if attempt
            .fence
            .as_ref()
            .is_some_and(|fence| fence.attempt_generation != key.attempt_generation)
        {
            return None;
        }
        Some(attempt)
    }

    /// Record the precise attempt before admitting or acknowledging it.
    /// # Errors
    /// Rejects invalid generations, changed duplicate receipts or an unresolved different attempt.
    pub fn record_receipt(&mut self, key: AttemptKey, attempt: Attempt) -> StateResult<bool> {
        if key.attempt_generation <= 0
            || attempt.fence.is_some()
            || attempt.settled
            || attempt.pending_outcome.is_some()
        {
            return Err(StateError::AttemptMismatch);
        }
        let record = self
            .workspaces
            .entry(key.workspace_id)
            .or_default()
            .entry(key.delivery_id)
            .or_default();
        if let Some(prior) = record.attempts.get(&key.attempt_generation) {
            return if prior.agent_id == attempt.agent_id
                && prior.pin == attempt.pin
                && prior.claim_by == attempt.claim_by
            {
                Ok(false)
            } else {
                Err(StateError::AttemptMismatch)
            };
        }
        if let Some((last, latest)) = record.attempts.last_key_value()
            && (*last >= key.attempt_generation || !latest.settled)
        {
            return Err(StateError::AttemptMismatch);
        }
        record.attempts.insert(key.attempt_generation, attempt);
        Ok(true)
    }

    /// Persist verified claim authority before any native action. After reconciliation,
    /// the same claim may advance to a newer carrier without changing its other fences.
    /// # Errors
    /// Requires the existing open attempt and a matching, positive fence.
    pub fn record_claim(
        &mut self,
        key: AttemptKey,
        fence: DeliveryClaimFence,
        run_fence: Option<Uuid>,
    ) -> StateResult<()> {
        if fence.attempt_generation != key.attempt_generation
            || fence.carrier_epoch <= 0
            || fence.claim_generation.is_nil()
        {
            return Err(StateError::AttemptMismatch);
        }
        let attempt = self.open_attempt(key)?;
        if attempt.fence.as_ref().is_some_and(|old| {
            old.claim_generation != fence.claim_generation
                || old.carrier_epoch > fence.carrier_epoch
                || attempt.run_fence != run_fence
        }) {
            return Err(StateError::AttemptMismatch);
        }
        attempt.fence = Some(fence);
        attempt.run_fence = run_fence;
        Ok(())
    }

    /// Persist the native send intent before launch. Other attempts see the same unresolved identity.
    /// # Errors
    /// Requires a matching claim and rejects a second invocation for the same delivery.
    pub fn record_invocation(
        &mut self,
        key: AttemptKey,
        fence: &DeliveryClaimFence,
        input_id: Uuid,
    ) -> StateResult<()> {
        let attempt = self.open_attempt(key)?;
        if !matches_fence(attempt, fence) {
            return Err(StateError::AttemptMismatch);
        }
        let record = self.record_mut(key).ok_or(StateError::AttemptMismatch)?;
        let intent = InvocationIntent {
            attempt_generation: key.attempt_generation,
            input_id,
        };
        if record.invocation.is_some_and(|existing| existing != intent) {
            return Err(StateError::AttemptMismatch);
        }
        record.invocation = Some(intent);
        Ok(())
    }

    #[must_use]
    pub fn invocation(&self, key: AttemptKey) -> Option<InvocationIntent> {
        self.record(key)?.invocation
    }

    /// Store the typed terminal request and its stable operation ID before attempting the write.
    /// # Errors
    /// Rejects a stale fence or an attempt to replace a previously recorded request.
    pub fn queue_outcome(
        &mut self,
        key: AttemptKey,
        fence: &DeliveryClaimFence,
        outcome: PendingOutcome,
    ) -> StateResult<()> {
        let attempt = self.open_attempt(key)?;
        if !matches_fence(attempt, fence)
            || attempt
                .pending_outcome
                .is_some_and(|pending| pending != outcome)
        {
            return Err(StateError::AttemptMismatch);
        }
        attempt.pending_outcome = Some(outcome);
        Ok(())
    }

    /// Mark an exact attempt settled after Core confirms completion or closure.
    /// # Errors
    /// Rejects missing or mismatched attempts.
    pub fn settle(&mut self, key: AttemptKey) -> StateResult<()> {
        let attempt = self
            .record_mut(key)
            .and_then(|record| record.attempts.get_mut(&key.attempt_generation))
            .ok_or(StateError::AttemptMismatch)?;
        if attempt
            .fence
            .as_ref()
            .is_some_and(|fence| fence.attempt_generation != key.attempt_generation)
        {
            return Err(StateError::AttemptMismatch);
        }
        attempt.pending_outcome = None;
        attempt.settled = true;
        Ok(())
    }

    fn open_attempt(&mut self, key: AttemptKey) -> StateResult<&mut Attempt> {
        self.record_mut(key)
            .and_then(|record| record.attempts.get_mut(&key.attempt_generation))
            .filter(|attempt| {
                !attempt.settled
                    && attempt
                        .fence
                        .as_ref()
                        .is_none_or(|fence| fence.attempt_generation == key.attempt_generation)
            })
            .ok_or(StateError::AttemptMismatch)
    }
}

fn matches_fence(attempt: &Attempt, expected: &DeliveryClaimFence) -> bool {
    attempt.fence.as_ref().is_some_and(|fence| {
        fence.attempt_generation == expected.attempt_generation
            && fence.claim_generation == expected.claim_generation
            && fence.carrier_epoch == expected.carrier_epoch
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct ThreadKey {
    pub workspace_id: Uuid,
    pub channel_id: Uuid,
    pub agent_id: Uuid,
    pub thread_epoch: i64,
}

#[derive(Debug, Deserialize, Serialize)]
struct ThreadBinding {
    scope: ThreadKey,
    attempt: AttemptKey,
    native_thread: String,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct ThreadMap {
    #[serde(default)]
    entries: Vec<ThreadBinding>,
}

impl ThreadMap {
    #[must_use]
    pub fn thread_for_attempt(&self, scope: ThreadKey, attempt: AttemptKey) -> Option<&str> {
        self.entries
            .iter()
            .find(|entry| entry.scope == scope && entry.attempt == attempt)
            .map(|entry| entry.native_thread.as_str())
    }

    /// Record a native thread under its Workspace/Channel/Agent/epoch and exact delivery attempt.
    /// # Errors
    /// Rejects mismatched scope or rebinding the same attempt to another native thread.
    pub fn record(
        &mut self,
        scope: ThreadKey,
        attempt: AttemptKey,
        native_thread: String,
    ) -> StateResult<()> {
        if scope.workspace_id != attempt.workspace_id || attempt.attempt_generation <= 0 {
            return Err(StateError::AttemptMismatch);
        }
        if let Some(existing) = self.thread_for_attempt(scope, attempt) {
            return if existing == native_thread {
                Ok(())
            } else {
                Err(StateError::AttemptMismatch)
            };
        }
        self.entries.push(ThreadBinding {
            scope,
            attempt,
            native_thread,
        });
        Ok(())
    }
}

impl ProfileState {
    /// Load durable delivery decision records.
    /// # Errors
    /// Rejects unsafe, invalid or future state.
    pub fn ledger(&self) -> StateResult<DeliveryLedger> {
        Ok(storage::load(&self.dir.join("ledger.json"), Format::Json)?.unwrap_or_default())
    }

    /// Commit a typed ledger change under the profile lock.
    /// # Errors
    /// Returns contention, storage or transition errors; no change is saved on transition failure.
    pub fn update_ledger<T>(
        &self,
        update: impl FnOnce(&mut DeliveryLedger) -> StateResult<T>,
    ) -> StateResult<T> {
        let _lock = self.lock()?;
        let mut ledger = self.ledger()?;
        let result = update(&mut ledger)?;
        storage::save(&self.dir.join("ledger.json"), Format::Json, &ledger, true)?;
        Ok(result)
    }

    /// Load native thread bindings.
    /// # Errors
    /// Rejects unsafe, invalid or future state.
    pub fn threads(&self) -> StateResult<ThreadMap> {
        Ok(storage::load(&self.dir.join("threads.json"), Format::Json)?.unwrap_or_default())
    }

    /// Commit a typed thread map change under the profile lock.
    /// # Errors
    /// Returns contention, storage or transition errors; no change is saved on transition failure.
    pub fn update_threads<T>(
        &self,
        update: impl FnOnce(&mut ThreadMap) -> StateResult<T>,
    ) -> StateResult<T> {
        let _lock = self.lock()?;
        let mut threads = self.threads()?;
        let result = update(&mut threads)?;
        storage::save(&self.dir.join("threads.json"), Format::Json, &threads, true)?;
        Ok(result)
    }
}
