use std::{collections::BTreeMap, path::PathBuf};

use owlspace_types::{
    dispatch::{DeliveryClaimFence, DeliveryFailureReason, DeliveryOutcome},
    ws::WakeupOffer,
};
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::{
    ProfileState, StateError, StateResult,
    storage::{self, Format},
};

const MAX_UNRESOLVED_LEDGER_RECORDS: usize = 128;
const SETTLED_REPLAY_WINDOW: Duration = Duration::hours(24);
const EXECUTION_SCHEMA: u32 = 3;
const PREVIOUS_EXECUTION_SCHEMA: u32 = 2;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
pub struct AttemptKey {
    pub workspace_id: Uuid,
    pub delivery_id: Uuid,
    pub attempt_generation: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(crate) struct WorkspacePin {
    pub cwd: PathBuf,
    /// Canonical paths in sorted order; offer display order does not change a session.
    pub additional_dirs: Vec<PathBuf>,
}

impl WorkspacePin {
    pub(crate) fn is_multi_root(&self) -> bool {
        !self.additional_dirs.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct PendingOutcome {
    pub operation_id: Uuid,
    pub outcome: DeliveryOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<DeliveryFailureReason>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Evidence {
    #[default]
    ReceiptPersisted,
    ClaimUnknown,
    Claimed,
    InvocationUncertain,
    StopUnknown,
    TerminalUnreported,
    LeaseExpired,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(crate) struct InvocationRef {
    // An opaque identifier, never a PID recovered from disk.
    pub id: Uuid,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(crate) struct AttemptPlan {
    pub offer: WakeupOffer,
    pub pin: WorkspacePin,
    pub applied_binding_version: i64,
    pub adapter: String,
    pub channel: String,
    #[serde(default)]
    pub runtime_identity: String,
    #[serde(default)]
    pub account: super::AccountSelection,
}

impl AttemptPlan {
    pub(crate) fn same_session_workspace(&self, other: &Self) -> bool {
        self.pin == other.pin
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Attempt {
    pub agent_id: Uuid,
    /// The RFC3339 deadline from the original offer, preserved across redelivery.
    pub claim_by: String,
    #[serde(default)]
    pub(crate) plan: Option<AttemptPlan>,
    #[serde(default)]
    pub(crate) evidence: Evidence,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub(crate) lease_until: Option<time::OffsetDateTime>,
    #[serde(default)]
    pub(crate) invocation_ref: Option<InvocationRef>,
    #[serde(default)]
    pub(crate) native_input_id: Option<Uuid>,
    #[serde(default)]
    pub(crate) turn_input_id: Option<Uuid>,
    #[serde(default)]
    fence: Option<DeliveryClaimFence>,
    #[serde(default)]
    run_fence: Option<Uuid>,
    #[serde(default)]
    pending_outcome: Option<PendingOutcome>,
    #[serde(default)]
    settled: bool,
    #[serde(default, with = "time::serde::rfc3339::option")]
    settled_at: Option<OffsetDateTime>,
}

impl Attempt {
    #[must_use]
    pub fn receipt(agent_id: Uuid, claim_by: String) -> Self {
        Self {
            agent_id,
            claim_by,
            plan: None,
            evidence: Evidence::ReceiptPersisted,
            lease_until: None,
            invocation_ref: None,
            native_input_id: None,
            turn_input_id: None,
            fence: None,
            run_fence: None,
            pending_outcome: None,
            settled: false,
            settled_at: None,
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

    pub(crate) fn blocks_drain(&self) -> bool {
        self.pending_outcome().is_some()
            || (!self.is_settled()
                && (self.evidence != Evidence::ReceiptPersisted || self.fence().is_some()))
    }

    fn unresolved(&self) -> bool {
        !self.settled || self.pending_outcome.is_some()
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

    pub(crate) fn recoverable(&self) -> impl Iterator<Item = (AttemptKey, &Attempt)> {
        self.workspaces.iter().flat_map(|(&workspace_id, records)| {
            records.iter().flat_map(move |(&delivery_id, record)| {
                record
                    .attempts
                    .iter()
                    .filter_map(move |(&attempt_generation, attempt)| {
                        (!attempt.is_settled()).then_some((
                            AttemptKey {
                                workspace_id,
                                delivery_id,
                                attempt_generation,
                            },
                            attempt,
                        ))
                    })
            })
        })
    }

    pub(crate) fn set_evidence(&mut self, key: AttemptKey, evidence: Evidence) -> StateResult<()> {
        self.open_attempt(key)?.evidence = evidence;
        Ok(())
    }

    pub(crate) fn record_claim_intent(&mut self, key: AttemptKey, version: i64) -> StateResult<()> {
        let attempt = self.open_attempt(key)?;
        let plan = attempt.plan.as_mut().ok_or(StateError::AttemptMismatch)?;
        plan.applied_binding_version = version;
        attempt.evidence = Evidence::ClaimUnknown;
        Ok(())
    }

    pub(crate) fn set_lease(
        &mut self,
        key: AttemptKey,
        lease_until: time::OffsetDateTime,
    ) -> StateResult<()> {
        self.open_attempt(key)?.lease_until = Some(lease_until);
        Ok(())
    }

    pub(crate) fn set_native(
        &mut self,
        key: AttemptKey,
        invocation: InvocationRef,
        input_id: Uuid,
    ) -> StateResult<()> {
        let attempt = self.open_attempt(key)?;
        attempt.invocation_ref = Some(invocation);
        attempt.native_input_id = Some(input_id);
        attempt.evidence = Evidence::InvocationUncertain;
        Ok(())
    }

    fn attempts(&self) -> impl Iterator<Item = &Attempt> {
        self.workspaces
            .values()
            .flat_map(BTreeMap::values)
            .flat_map(|record| record.attempts.values())
    }

    pub(crate) fn has_pending_recovery(&self) -> bool {
        self.attempts().any(Attempt::unresolved)
    }

    pub(crate) fn at_unresolved_capacity(&self) -> bool {
        self.attempts()
            .filter(|attempt| attempt.unresolved())
            .take(MAX_UNRESOLVED_LEDGER_RECORDS)
            .count()
            == MAX_UNRESOLVED_LEDGER_RECORDS
    }

    pub(crate) fn needs_maintenance(&self, now: OffsetDateTime) -> bool {
        self.attempts().any(|attempt| {
            !attempt.unresolved()
                && attempt
                    .settled_at
                    .is_some_and(|at| at <= now - SETTLED_REPLAY_WINDOW)
        })
    }

    fn prune_settled(&mut self, now: OffsetDateTime) {
        let cutoff = now - SETTLED_REPLAY_WINDOW;
        self.workspaces.retain(|_, records| {
            records.retain(|_, record| {
                record.attempts.retain(|_, attempt| {
                    // An undated migrated settlement must keep its invocation identity.
                    attempt.unresolved() || attempt.settled_at.is_none_or(|at| at > cutoff)
                });
                !record.attempts.is_empty()
            });
            !records.is_empty()
        });
    }

    // A receipt alone is safe to carry across shutdown. A dispatched claim
    // without a response can already own a lease, even without a local fence.
    pub(crate) fn blocks_drain(&self) -> bool {
        self.attempts().any(Attempt::blocks_drain)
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
        if let Some(prior) = self
            .record(key)
            .and_then(|record| record.attempts.get(&key.attempt_generation))
        {
            return if prior.agent_id == attempt.agent_id
                && prior.plan.as_ref().map(|plan| &plan.pin)
                    == attempt.plan.as_ref().map(|plan| &plan.pin)
                && prior.claim_by == attempt.claim_by
            {
                Ok(false)
            } else {
                Err(StateError::AttemptMismatch)
            };
        }
        if let Some((last, latest)) = self
            .record(key)
            .and_then(|record| record.attempts.last_key_value())
            && (*last >= key.attempt_generation || latest.unresolved())
        {
            return Err(StateError::AttemptMismatch);
        }
        if self.at_unresolved_capacity() {
            return Err(StateError::DeliveryLedgerFull);
        }
        self.workspaces
            .entry(key.workspace_id)
            .or_default()
            .entry(key.delivery_id)
            .or_default()
            .attempts
            .insert(key.attempt_generation, attempt);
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
        self.open_attempt(key)?.turn_input_id = Some(input_id);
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
        attempt.evidence = Evidence::TerminalUnreported;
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
        attempt
            .settled_at
            .get_or_insert_with(OffsetDateTime::now_utc);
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ScopeKey {
    Card { card_id: Uuid },
    Channel { channel_id: Uuid, thread_epoch: i64 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(crate) struct ThreadScope {
    pub workspace_id: Uuid,
    pub agent_id: Uuid,
    pub scope: ScopeKey,
}

impl ThreadScope {
    pub(crate) fn same_lane(self, other: Self) -> bool {
        self.workspace_id == other.workspace_id
            && self.agent_id == other.agent_id
            && match (self.scope, other.scope) {
                (
                    ScopeKey::Channel { channel_id: a, .. },
                    ScopeKey::Channel { channel_id: b, .. },
                ) => a == b,
                (a, b) => a == b,
            }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub(crate) struct CurrentThread {
    pub scope: ThreadScope,
    pub adapter: String,
    pub channel: String,
    #[serde(default)]
    pub runtime_identity: String,
    #[serde(default)]
    pub account: super::AccountSelection,
    pub pin: WorkspacePin,
    pub native_thread_id: String,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct ThreadMap {
    #[serde(default)]
    current: Vec<CurrentThread>,
}

impl ThreadMap {
    pub(crate) fn current(&self, scope: ThreadScope, plan: &AttemptPlan) -> Option<&str> {
        self.current
            .iter()
            .find(|entry| {
                entry.scope == scope
                    && entry.adapter == plan.adapter
                    && entry.channel == plan.channel
                    && !plan.runtime_identity.is_empty()
                    && entry.runtime_identity == plan.runtime_identity
                    && entry.account == plan.account
                    && entry.pin == plan.pin
            })
            .map(|entry| entry.native_thread_id.as_str())
            .filter(|id| !id.is_empty())
    }

    pub(crate) fn clear(&mut self, scope: ThreadScope) {
        self.current.retain(|entry| !entry.scope.same_lane(scope));
    }

    pub(crate) fn bind(&mut self, thread: CurrentThread) {
        self.clear(thread.scope);
        self.current.push(thread);
    }
}

#[derive(Deserialize)]
struct V2Ledger {
    workspaces: BTreeMap<Uuid, BTreeMap<Uuid, V2Delivery>>,
}

#[derive(Deserialize)]
struct V2Delivery {
    attempts: BTreeMap<i64, serde_json::Value>,
    invocation: Option<InvocationIntent>,
}

impl V2Ledger {
    fn drained(self) -> StateResult<DeliveryLedger> {
        let mut ledger = DeliveryLedger::default();
        let now = OffsetDateTime::now_utc();
        for (workspace, records) in self.workspaces {
            let upgraded = ledger.workspaces.entry(workspace).or_default();
            for (delivery, record) in records {
                let mut attempts = BTreeMap::new();
                for (generation, mut value) in record.attempts {
                    // The v2 pin never identifies a v3 native session. Remove only the
                    // plan, and preserve claim fences and invocation identity even after settlement.
                    value
                        .as_object_mut()
                        .ok_or(StateError::InvalidState)?
                        .remove("plan");
                    let mut attempt: Attempt =
                        serde_json::from_value(value).map_err(|_| StateError::InvalidState)?;
                    if attempt.blocks_drain()
                        || (!attempt.settled
                            && (attempt.invocation_ref.is_some()
                                || attempt.native_input_id.is_some()
                                || record
                                    .invocation
                                    .is_some_and(|intent| intent.attempt_generation == generation)))
                    {
                        return Err(StateError::ExecutionUpgradePending);
                    }
                    if !attempt.settled {
                        // An unclaimed receipt cannot start anything. Core reoffers those
                        // attempts under a new generation with the original deadline.
                        attempt.settled = true;
                        attempt.settled_at = Some(now);
                    }
                    attempts.insert(generation, attempt);
                }
                upgraded.insert(
                    delivery,
                    DeliveryRecord {
                        attempts,
                        invocation: record.invocation,
                    },
                );
            }
        }
        Ok(ledger)
    }
}

impl ProfileState {
    /// Load durable delivery decision records.
    /// # Errors
    /// Rejects unsafe, invalid or future state.
    pub fn ledger(&self) -> StateResult<DeliveryLedger> {
        let path = self.dir.join("ledger.json");
        match storage::load_versioned(&path, Format::Json, EXECUTION_SCHEMA) {
            Ok(ledger) => Ok(ledger.unwrap_or_default()),
            Err(StateError::InvalidState) => {
                storage::load_versioned::<V2Ledger>(&path, Format::Json, PREVIOUS_EXECUTION_SCHEMA)?
                    .map_or_else(|| Ok(DeliveryLedger::default()), V2Ledger::drained)
            }
            Err(error) => Err(error),
        }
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
        ledger.prune_settled(OffsetDateTime::now_utc());
        storage::save_versioned(
            &self.dir.join("ledger.json"),
            Format::Json,
            &ledger,
            true,
            EXECUTION_SCHEMA,
        )?;
        Ok(result)
    }

    /// Load native thread bindings.
    /// # Errors
    /// Rejects unsafe, invalid or future state.
    pub fn threads(&self) -> StateResult<ThreadMap> {
        let path = self.dir.join("threads.json");
        match storage::load_versioned(&path, Format::Json, EXECUTION_SCHEMA) {
            Ok(threads) => Ok(threads.unwrap_or_default()),
            Err(StateError::InvalidState) => {
                storage::load_versioned::<serde_json::Value>(
                    &path,
                    Format::Json,
                    PREVIOUS_EXECUTION_SCHEMA,
                )?;
                // Start a new native session, but only after the corresponding v2
                // ledger has no in-flight or uncertain claims.
                self.ledger()?;
                Ok(ThreadMap::default())
            }
            Err(error) => Err(error),
        }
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
        storage::save_versioned(
            &self.dir.join("threads.json"),
            Format::Json,
            &threads,
            true,
            EXECUTION_SCHEMA,
        )?;
        Ok(result)
    }
}

#[cfg(test)]
mod recovery_tests {
    use owlspace_types::{fleet::DeliveryPurpose, ws::WakeupRoute};
    use time::{Duration, OffsetDateTime};

    use super::*;

    fn card_plan() -> (AttemptKey, ThreadScope, AttemptPlan) {
        let key = AttemptKey {
            workspace_id: Uuid::new_v4(),
            delivery_id: Uuid::new_v4(),
            attempt_generation: 1,
        };
        let card_id = Uuid::new_v4();
        let agent_id = Uuid::new_v4();
        let scope = ThreadScope {
            workspace_id: key.workspace_id,
            agent_id,
            scope: ScopeKey::Card { card_id },
        };
        let plan = AttemptPlan {
            offer: WakeupOffer {
                wire_version: owlspace_types::ws::WAKEUP_WIRE_VERSION,
                delivery_id: key.delivery_id,
                attempt_generation: key.attempt_generation,
                workspace_id: key.workspace_id,
                machine_id: Uuid::new_v4(),
                target_agent_id: agent_id,
                purpose: DeliveryPurpose::Work,
                claim_by: OffsetDateTime::UNIX_EPOCH + Duration::seconds(40),
                card_id: Some(card_id),
                board_id: None,
                channel_id: None,
                thread_epoch: None,
                folders_revision: 0,
                folder_keys: Vec::new(),
                automation_run_id: None,
                route: WakeupRoute::Local,
            },
            pin: WorkspacePin {
                cwd: PathBuf::from("project"),
                additional_dirs: Vec::new(),
            },
            applied_binding_version: 11,
            adapter: "custom".into(),
            channel: "exec".into(),
            runtime_identity: "fixture-runtime".into(),
            account: crate::state::AccountSelection::default(),
        };
        (key, scope, plan)
    }

    #[test]
    fn all_recovery_evidence_and_fences_round_trip() {
        let (key, scope, plan) = card_plan();
        let mut ledger = DeliveryLedger::default();
        let mut attempt = Attempt::receipt(scope.agent_id, "1970-01-01T00:00:40Z".into());
        attempt.plan = Some(plan.clone());
        ledger.record_receipt(key, attempt).unwrap();
        assert_eq!(
            ledger.attempt(key).unwrap().evidence,
            Evidence::ReceiptPersisted
        );
        let fence = DeliveryClaimFence {
            attempt_generation: key.attempt_generation,
            claim_generation: Uuid::new_v4(),
            carrier_epoch: 7,
        };
        let lease_until = OffsetDateTime::UNIX_EPOCH + Duration::seconds(120);
        let run_fence = Uuid::new_v4();
        let stable = Uuid::new_v4();
        let native = Uuid::new_v4();
        let invocation = InvocationRef { id: Uuid::new_v4() };
        let terminal = PendingOutcome {
            operation_id: Uuid::new_v4(),
            outcome: DeliveryOutcome::Succeeded,
            failure_reason: None,
        };
        ledger
            .record_claim(key, DeliveryClaimFence { ..fence }, Some(run_fence))
            .unwrap();
        ledger.set_lease(key, lease_until).unwrap();
        ledger.record_invocation(key, &fence, stable).unwrap();
        ledger.set_native(key, invocation.clone(), native).unwrap();
        for evidence in [
            Evidence::ReceiptPersisted,
            Evidence::ClaimUnknown,
            Evidence::Claimed,
            Evidence::InvocationUncertain,
            Evidence::StopUnknown,
            Evidence::TerminalUnreported,
            Evidence::LeaseExpired,
        ] {
            if evidence == Evidence::TerminalUnreported {
                ledger.queue_outcome(key, &fence, terminal).unwrap();
            } else {
                ledger.set_evidence(key, evidence).unwrap();
            }
            let disk: DeliveryLedger =
                serde_json::from_slice(&serde_json::to_vec(&ledger).unwrap()).unwrap();
            let attempt = disk.attempt(key).unwrap();
            assert_eq!(attempt.evidence, evidence);
            assert_eq!(attempt.plan.as_ref(), Some(&plan));
            assert!(matches_fence(attempt, &fence));
            assert_eq!(attempt.lease_until, Some(lease_until));
            assert_eq!(attempt.run_fence(), Some(run_fence));
            assert_eq!(attempt.turn_input_id, Some(stable));
            assert_eq!(attempt.native_input_id, Some(native));
            assert_eq!(attempt.invocation_ref.as_ref(), Some(&invocation));
            if evidence == Evidence::TerminalUnreported {
                assert_eq!(attempt.pending_outcome(), Some(terminal));
            }
        }
    }

    #[test]
    fn durable_capacity_preserves_unresolved_records_and_exact_duplicate_receipts() {
        let (mut key, scope, _) = card_plan();
        let mut ledger = DeliveryLedger::default();
        let receipt = || Attempt::receipt(scope.agent_id, "1970-01-01T00:00:40Z".into());
        for index in 1..=MAX_UNRESOLVED_LEDGER_RECORDS {
            key.delivery_id = Uuid::from_u128(index as u128);
            ledger.record_receipt(key, receipt()).unwrap();
        }
        let bytes = serde_json::to_vec(&ledger).unwrap();
        let mut restarted: DeliveryLedger = serde_json::from_slice(&bytes).unwrap();
        assert!(restarted.at_unresolved_capacity());
        assert!(!restarted.record_receipt(key, receipt()).unwrap());
        let next = AttemptKey {
            delivery_id: Uuid::new_v4(),
            ..key
        };
        assert!(matches!(
            restarted.record_receipt(next, receipt()),
            Err(StateError::DeliveryLedgerFull)
        ));
        assert_eq!(serde_json::to_vec(&restarted).unwrap(), bytes);
        restarted.settle(key).unwrap();
        assert!(restarted.record_receipt(next, receipt()).unwrap());
    }

    #[test]
    fn retention_removes_only_expired_settled_entries() {
        let (old, scope, _) = card_plan();
        let recent = AttemptKey {
            delivery_id: Uuid::new_v4(),
            ..old
        };
        let pending = AttemptKey {
            delivery_id: Uuid::new_v4(),
            ..old
        };
        let legacy = AttemptKey {
            delivery_id: Uuid::new_v4(),
            ..old
        };
        let open = AttemptKey {
            attempt_generation: 2,
            ..old
        };
        let now = OffsetDateTime::now_utc();
        let mut ledger = DeliveryLedger::default();
        for key in [old, recent, pending, legacy, open] {
            ledger
                .record_receipt(
                    key,
                    Attempt::receipt(scope.agent_id, "1970-01-01T00:00:40Z".into()),
                )
                .unwrap();
            if key == open {
                continue;
            }
            ledger.settle(key).unwrap();
            let attempt = ledger
                .record_mut(key)
                .unwrap()
                .attempts
                .get_mut(&key.attempt_generation)
                .unwrap();
            attempt.settled_at = match key {
                k if k == legacy => None,
                k if k == recent => Some(now - Duration::hours(1)),
                _ => Some(now - SETTLED_REPLAY_WINDOW),
            };
            if key == pending {
                attempt.pending_outcome = Some(PendingOutcome {
                    operation_id: Uuid::new_v4(),
                    outcome: DeliveryOutcome::Failed,
                    failure_reason: None,
                });
            }
        }
        let intent = InvocationIntent {
            attempt_generation: old.attempt_generation,
            input_id: Uuid::new_v4(),
        };
        ledger.record_mut(old).unwrap().invocation = Some(intent);
        assert!(ledger.needs_maintenance(now));
        ledger.prune_settled(now);
        assert!(ledger.attempt(old).is_none());
        assert!(
            ledger
                .attempt(open)
                .is_some_and(|attempt| !attempt.is_settled())
        );
        assert_eq!(ledger.invocation(open), Some(intent));
        assert!(ledger.attempt(recent).is_some());
        assert_eq!(ledger.attempt(legacy).unwrap().settled_at, None);
        assert!(ledger.attempt(pending).unwrap().pending_outcome().is_some());
        assert!(!ledger.needs_maintenance(now));
        ledger.prune_settled(now + SETTLED_REPLAY_WINDOW);
        assert!(ledger.attempt(recent).is_none());
        assert_eq!(ledger.attempt(legacy).unwrap().settled_at, None);
        assert!(ledger.attempt(open).is_some() && ledger.attempt(pending).is_some());
    }

    #[test]
    fn canonical_workspace_pin_controls_resume_and_steer() {
        let (key, scope, mut plan) = card_plan();
        for additional_dirs in [
            Vec::new(),
            vec![PathBuf::from("alpha"), PathBuf::from("beta")],
        ] {
            plan.pin.additional_dirs = additional_dirs;
            let mut map = ThreadMap::default();
            let thread = CurrentThread {
                scope,
                adapter: plan.adapter.clone(),
                channel: plan.channel.clone(),
                runtime_identity: plan.runtime_identity.clone(),
                account: plan.account,
                pin: plan.pin.clone(),
                native_thread_id: "existing".into(),
            };
            map.bind(serde_json::from_value(serde_json::to_value(&thread).unwrap()).unwrap());
            let mut incoming = plan.clone();
            incoming.offer.folders_revision += 1;
            incoming.applied_binding_version += 1;
            assert!(plan.same_session_workspace(&incoming));
            assert_eq!(map.current(scope, &incoming), Some("existing"));

            incoming.pin.cwd = PathBuf::from("other");
            assert!(!plan.same_session_workspace(&incoming));
            assert_eq!(map.current(scope, &incoming), None);

            incoming.pin.cwd = plan.pin.cwd.clone();
            incoming.pin.additional_dirs.push(PathBuf::from("other"));
            assert!(!plan.same_session_workspace(&incoming));
            assert_eq!(map.current(scope, &incoming), None);
        }

        let temp = tempfile::tempdir().unwrap();
        let profile = ProfileState {
            dir: temp.path().canonicalize().unwrap().join("profile"),
        };
        storage::private_dir(&profile.dir).unwrap();
        profile
            .update_ledger(|ledger| {
                let mut attempt = Attempt::receipt(scope.agent_id, String::new());
                attempt.plan = Some(plan.clone());
                ledger.record_receipt(key, attempt)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            profile.ledger().unwrap().attempt(key).unwrap().plan,
            Some(plan)
        );
    }

    #[test]
    fn v2_upgrade_fences_uncertain_execution_and_keeps_settled_identity() {
        let (key, scope, _) = card_plan();
        let temp = tempfile::tempdir().unwrap();
        let profile = ProfileState {
            dir: temp.path().canonicalize().unwrap().join("profile"),
        };
        storage::private_dir(&profile.dir).unwrap();
        let path = profile.dir.join("ledger.json");
        let threads_path = profile.dir.join("threads.json");
        let input_id = Uuid::new_v4();
        let invocation_id = Uuid::new_v4();
        let work = key.workspace_id.to_string();
        let delivery = key.delivery_id.to_string();
        let attempt = key.attempt_generation.to_string();
        let mut fixture = serde_json::json!({"workspaces":{(work.clone()):{(delivery.clone()):{
            "attempts":{(attempt.clone()):{
                "agent_id": scope.agent_id, "claim_by":"2030-01-01T00:00:00Z",
                "evidence":"stop_unknown", "invocation_ref":{"id":invocation_id},
                "plan":{"obsolete_project_pin":true}
            }},
            "invocation":{"attempt_generation":key.attempt_generation,"input_id":input_id}
        }}}});
        storage::save_versioned(
            &threads_path,
            Format::Json,
            &serde_json::json!({"current":[{"obsolete_project_pin":true}]}),
            true,
            PREVIOUS_EXECUTION_SCHEMA,
        )
        .unwrap();
        storage::save_versioned(
            &path,
            Format::Json,
            &fixture,
            true,
            PREVIOUS_EXECUTION_SCHEMA,
        )
        .unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(matches!(
            profile.threads(),
            Err(StateError::ExecutionUpgradePending)
        ));
        assert!(matches!(
            profile.update_ledger(|_| Ok(())),
            Err(StateError::ExecutionUpgradePending)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), before);

        let settled = &mut fixture["workspaces"][&work][&delivery]["attempts"][&attempt];
        settled["settled"] = serde_json::json!(true);
        storage::save_versioned(
            &path,
            Format::Json,
            &fixture,
            true,
            PREVIOUS_EXECUTION_SCHEMA,
        )
        .unwrap();
        assert_eq!(profile.threads().unwrap().current, []);
        profile.update_ledger(|_| Ok(())).unwrap();
        profile.update_threads(|_| Ok(())).unwrap();
        let upgraded = profile.ledger().unwrap();
        let recorded = upgraded.attempt(key).unwrap();
        assert!(recorded.is_settled() && recorded.plan.is_none());
        assert_eq!(recorded.settled_at, None);
        assert_eq!(recorded.invocation_ref.as_ref().unwrap().id, invocation_id);
        assert_eq!(upgraded.invocation(key).unwrap().input_id, input_id);
        for path in [path, threads_path] {
            let disk: serde_json::Value =
                serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            assert_eq!(disk["schema_version"], EXECUTION_SCHEMA);
        }
    }

    #[test]
    fn execution_files_always_use_the_current_schema() {
        let temp = tempfile::tempdir().unwrap();
        let profile = ProfileState {
            dir: temp.path().canonicalize().unwrap().join("profile"),
        };
        storage::private_dir(&profile.dir).unwrap();
        profile.update_threads(|_| Ok(())).unwrap();
        profile.update_ledger(|_| Ok(())).unwrap();
        for name in ["threads.json", "ledger.json"] {
            let file = profile.dir.join(name);
            assert!(matches!(
                storage::load::<serde_json::Value>(&file, Format::Json),
                Err(StateError::FutureSchema {
                    version: EXECUTION_SCHEMA
                })
            ));
            storage::save_versioned(&file, Format::Json, &serde_json::json!({}), true, 1).unwrap();
            assert!(matches!(
                storage::load_versioned::<serde_json::Value>(&file, Format::Json, EXECUTION_SCHEMA),
                Err(StateError::InvalidState)
            ));
            storage::save_versioned(
                &file,
                Format::Json,
                &serde_json::json!({}),
                true,
                EXECUTION_SCHEMA + 1,
            )
            .unwrap();
            assert!(
                matches!(storage::load_versioned::<serde_json::Value>(&file, Format::Json, EXECUTION_SCHEMA), Err(StateError::FutureSchema { version }) if version == EXECUTION_SCHEMA + 1)
            );
        }
    }

    #[test]
    fn current_card_binding_ignores_workflow_movement() {
        let (_, card, mut plan) = card_plan();
        let channel_id = Uuid::new_v4();
        let mut map = ThreadMap::default();
        let thread = CurrentThread {
            scope: card,
            adapter: plan.adapter.clone(),
            channel: plan.channel.clone(),
            runtime_identity: plan.runtime_identity.clone(),
            account: crate::state::AccountSelection::default(),
            pin: plan.pin.clone(),
            native_thread_id: "card-thread".into(),
        };
        map.bind(thread.clone());
        // A later delivery after a Card category move has a new attempt but the
        // same scope; workflow category does not participate in thread identity.
        plan.offer.delivery_id = Uuid::new_v4();
        plan.offer.purpose = DeliveryPurpose::Attention;
        assert_eq!(map.current(card, &plan), Some("card-thread"));
        let mut changed = plan.clone();
        changed.pin.cwd.push("other");
        assert_eq!(map.current(card, &changed), None);
        changed = plan.clone();
        changed.adapter = "other".into();
        assert_eq!(map.current(card, &changed), None);
        changed = plan.clone();
        changed.channel = "other".into();
        assert_eq!(map.current(card, &changed), None);

        let old = ThreadScope {
            scope: ScopeKey::Channel {
                channel_id,
                thread_epoch: 4,
            },
            ..card
        };
        let next = ThreadScope {
            scope: ScopeKey::Channel {
                channel_id,
                thread_epoch: 5,
            },
            ..card
        };
        map.bind(CurrentThread {
            scope: old,
            native_thread_id: "old".into(),
            ..thread.clone()
        });
        assert_eq!(map.current(next, &plan), None);
        map.bind(CurrentThread {
            scope: next,
            native_thread_id: "new".into(),
            ..thread
        });
        let mut disk: ThreadMap =
            serde_json::from_slice(&serde_json::to_vec(&map).unwrap()).unwrap();
        assert_eq!(disk.current(old, &plan), None);
        assert_eq!(disk.current(next, &plan), Some("new"));
        disk.clear(next);
        assert_eq!(disk.current(next, &plan), None);
        assert_eq!(disk.current(card, &plan), Some("card-thread"));
    }
}
