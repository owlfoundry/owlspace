use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use ::time::OffsetDateTime;
use owlspace_client::{ClientError, DeliveryInputQuery};
use owlspace_types::{
    dispatch::{
        AutomationInput, ClaimDelivery, CompleteDelivery, DeliveryClaim, DeliveryClaimFence,
        DeliveryInput, DeliveryOutcome, DeliveryReconciliation, DeliveryReportRequest,
        ReconcileDelivery, RenewDelivery, RouteResolution,
    },
    fleet::DeliveryPurpose,
};
use serde_json::{Value, json};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{self, Instant},
};
use uuid::Uuid;

use crate::state::{
    AttemptKey, AttemptPlan, CurrentThread, Evidence, InvocationRef, PendingOutcome, StateResult,
    ThreadScope,
};

use super::{AgentClient, Blocker, Context, Execution, Limits, Refresh, pinning};
use crate::daemon::runtime::{
    ActiveInvocation, Command, Event, PinnedTurn, RemoteMcp, RuntimeAdapter, SteerResult,
    StopEvidence, TurnInput, TurnOutcome,
};

const REQUEST: Duration = Duration::from_secs(3);
const RENEW: Duration = Duration::from_secs(25);
const STOP_MARGIN: ::time::Duration = ::time::Duration::seconds(5);
const CONTROL_WAIT: Duration = Duration::from_secs(16);
const INPUT_BYTES: usize = 240 * 1024;
const CHANNEL_PAGES: usize = 8;

#[derive(Clone, Copy)]
pub(super) struct Live {
    pub claim: Uuid,
    pub lease_until: OffsetDateTime,
    pub can_steer: bool,
    pub running: bool,
}

pub(super) struct Control {
    turn: TurnInput,
    authority: Authority,
    may_interrupt: bool,
    result: oneshot::Sender<SteerResult>,
}

pub(super) struct Job {
    pub key: AttemptKey,
    pub plan: AttemptPlan,
    pub adapter: Option<Box<dyn RuntimeAdapter>>,
    pub client: AgentClient,
    pub context: Arc<Context>,
    pub limits: Limits,
    pub live: watch::Sender<Option<Live>>,
    pub controls: mpsc::Receiver<Control>,
    pub blocker: Option<Blocker>,
    pub execution: Option<Execution>,
    pub executing: Arc<AtomicBool>,
}

fn fence(key: AttemptKey, claim_generation: Uuid, carrier_epoch: i64) -> DeliveryClaimFence {
    DeliveryClaimFence {
        attempt_generation: key.attempt_generation,
        claim_generation,
        carrier_epoch,
    }
}

fn closed(error: &ClientError) -> bool {
    matches!(
        error,
        ClientError::NotFound | ClientError::Auth(_) | ClientError::CredentialScope
    ) || conflict(error, "routing_stale")
}

fn conflict(error: &ClientError, code: &str) -> bool {
    matches!(error, ClientError::Conflict(details) if details.code() == Some(code))
}

async fn request<T>(
    future: impl Future<Output = Result<T, ClientError>>,
) -> Result<T, ClientError> {
    time::timeout(REQUEST, future)
        .await
        .unwrap_or(Err(ClientError::Transport))
}

async fn reconcile(
    client: &AgentClient,
    key: AttemptKey,
) -> Result<DeliveryReconciliation, ClientError> {
    request(client.reconcile_delivery(
        key.delivery_id,
        &ReconcileDelivery {
            attempt_generation: key.attempt_generation,
        },
    ))
    .await
}

fn settle(context: &Context, key: AttemptKey) {
    let _ = context.update_ledger(|ledger| ledger.settle(key));
}

async fn replay(
    context: &Context,
    key: AttemptKey,
    client: &AgentClient,
    claim: Uuid,
    pending: PendingOutcome,
) {
    let Some(epoch) = context.epoch(key.workspace_id) else {
        return;
    };
    let done = request(client.complete_delivery(
        key.delivery_id,
        &CompleteDelivery {
            fence: fence(key, claim, epoch),
            terminal_operation_id: pending.operation_id,
            outcome: pending.outcome,
        },
    ))
    .await;
    match done {
        Ok(_) => settle(context, key),
        Err(ref error) if closed(error) || conflict(error, "terminal_operation_conflict") => {
            settle(context, key);
        }
        Err(ref error)
            if conflict(error, "stale_delivery")
                && context.epoch(key.workspace_id) == Some(epoch) =>
        {
            if matches!(
                reconcile(client, key).await,
                Ok(DeliveryReconciliation::TerminalOrSuperseded)
            ) {
                settle(context, key);
            }
        }
        Err(_) => (),
    }
}

pub(super) async fn legacy(context: &Context, key: AttemptKey, client: &AgentClient) {
    let Ok(ledger) = context.state.ledger() else {
        return;
    };
    let Some(attempt) = ledger.attempt(key) else {
        return;
    };
    if let (Some(pending), Some(owner)) = (attempt.pending_outcome(), attempt.fence()) {
        replay(context, key, client, owner.claim_generation, pending).await;
    } else {
        match reconcile(client, key).await {
            Ok(DeliveryReconciliation::TerminalOrSuperseded) => settle(context, key),
            Err(error) if closed(&error) => settle(context, key),
            _ => (),
        }
    }
}

#[derive(Clone)]
struct Authority {
    context: Arc<Context>,
    client: AgentClient,
    key: AttemptKey,
    claim: Uuid,
    epoch: i64,
    run_fence: Option<Uuid>,
    valid_until: OffsetDateTime,
}

impl Authority {
    fn fence(&self) -> DeliveryClaimFence {
        fence(self.key, self.claim, self.epoch)
    }

    fn stamp(&self, turn: &mut TurnInput) {
        turn.delivery_id = self.key.delivery_id;
        turn.attempt_generation = self.key.attempt_generation;
        turn.claim_generation = self.claim;
        turn.carrier_epoch = self.epoch;
        turn.run_fence = self.run_fence;
    }

    fn persist(&self) -> StateResult<()> {
        self.context.update_ledger(|ledger| {
            ledger.record_claim(self.key, self.fence(), self.run_fence)?;
            ledger.set_lease(self.key, self.valid_until)
        })
    }

    fn safe(&self) -> bool {
        self.valid_until > OffsetDateTime::now_utc() + STOP_MARGIN
    }

    fn current(&self) -> bool {
        !*self.context.stop.borrow()
            && self.safe()
            && self.context.epoch(self.key.workspace_id) == Some(self.epoch)
    }

    async fn renew(&mut self, running: bool) -> AuthorityState {
        if !self.safe() {
            return AuthorityState::Closed;
        }
        let Some(epoch) = self.context.epoch(self.key.workspace_id) else {
            return AuthorityState::Retry;
        };
        if epoch != self.epoch {
            match reconcile(&self.client, self.key).await {
                Ok(DeliveryReconciliation::HeldByCaller { lease })
                    if lease.claim_generation == self.claim
                        && lease.run_fence == self.run_fence => {}
                Ok(_) => return AuthorityState::Closed,
                Err(error) if closed(&error) => return AuthorityState::Closed,
                Err(_) => return AuthorityState::Retry,
            }
        }
        let result = request(self.client.renew_delivery(
            self.key.delivery_id,
            &RenewDelivery {
                fence: fence(self.key, self.claim, epoch),
                running,
            },
        ))
        .await;
        match result {
            Ok(lease)
                if lease.claim_generation == self.claim && lease.run_fence == self.run_fence =>
            {
                self.epoch = epoch;
                self.valid_until = lease.lease_until;
                if self.persist().is_ok() {
                    AuthorityState::Held
                } else {
                    AuthorityState::Retry
                }
            }
            Ok(_) => AuthorityState::Closed,
            Err(error) if closed(&error) => AuthorityState::Closed,
            Err(error)
                if conflict(&error, "stale_delivery")
                    && self.context.epoch(self.key.workspace_id) == Some(epoch) =>
            {
                if matches!(
                    reconcile(&self.client, self.key).await,
                    Ok(DeliveryReconciliation::TerminalOrSuperseded)
                ) {
                    AuthorityState::Closed
                } else {
                    AuthorityState::Retry
                }
            }
            Err(_) => AuthorityState::Retry,
        }
    }

    async fn confirm(&mut self) -> bool {
        self.current() && self.renew(false).await == AuthorityState::Held && self.current()
    }

    async fn complete(&self, outcome: DeliveryOutcome) {
        let pending = PendingOutcome {
            operation_id: Uuid::new_v4(),
            outcome,
        };
        let written = self
            .context
            .update_ledger(|ledger| ledger.queue_outcome(self.key, &self.fence(), pending));
        if written.is_ok() {
            replay(&self.context, self.key, &self.client, self.claim, pending).await;
        }
    }

    async fn channel_current(&self, channel_id: Uuid, epoch: i64) -> bool {
        matches!(self.input(None).await, Ok(DeliveryInput::Channel(channel))
            if channel.channel_id == channel_id && channel.thread_epoch == epoch)
            && self.current()
    }

    async fn input(&self, cursor: Option<i64>) -> Result<DeliveryInput, ClientError> {
        request(self.client.delivery_input(
            self.key.delivery_id,
            &DeliveryInputQuery {
                attempt_generation: self.key.attempt_generation,
                claim_generation: self.claim,
                carrier_epoch: self.epoch,
                cursor,
            },
        ))
        .await
    }
}

#[derive(PartialEq, Eq)]
enum AuthorityState {
    Held,
    Retry,
    Closed,
}

impl Job {
    pub(super) async fn run(mut self, recover: bool) {
        let Ok(ledger) = self.context.state.ledger() else {
            return;
        };
        let Some(attempt) = ledger
            .attempt(self.key)
            .filter(|attempt| !attempt.is_settled())
        else {
            return;
        };
        if let (Some(pending), Some(owner)) = (attempt.pending_outcome(), attempt.fence()) {
            replay(
                &self.context,
                self.key,
                &self.client,
                owner.claim_generation,
                pending,
            )
            .await;
            return;
        }
        let uncertain = attempt.invocation_ref.is_some() || ledger.invocation(self.key).is_some();
        if uncertain
            || matches!(
                attempt.evidence,
                Evidence::StopUnknown | Evidence::LeaseExpired
            )
        {
            self.recover_native(
                attempt.invocation_ref.as_ref(),
                attempt
                    .native_input_id
                    .or_else(|| ledger.invocation(self.key).map(|intent| intent.input_id)),
                attempt.evidence,
            )
            .await;
            return;
        }
        let Some((mut authority, input)) = self.acquire(recover).await else {
            return;
        };
        let Some(adapter) = self.adapter.as_ref() else {
            authority.complete(DeliveryOutcome::Failed).await;
            return;
        };
        if self
            .context
            .revalidate(&self.plan, adapter.as_ref())
            .is_none()
            || !authority.current()
        {
            if authority.current() {
                authority.complete(DeliveryOutcome::Failed).await;
            }
            return;
        }
        let scope = pinning::scope(&self.plan.offer);
        let input_id = Uuid::new_v4();
        let resume = self.resume(scope);
        let Some(input) = build_input(&authority, &self.plan, input).await else {
            if authority.current() {
                authority.complete(DeliveryOutcome::Failed).await;
            }
            return;
        };
        let mut turn = self.turn(&authority, input_id, resume, input);
        if self.blocker.is_some() {
            let result = self.deliver_control(&mut authority, turn).await;
            match result {
                ControlOutcome::Incorporated => {
                    authority.complete(DeliveryOutcome::Succeeded).await;
                    return;
                }
                ControlOutcome::Turn(independent) => turn = independent,
                ControlOutcome::Uncertain => return,
            }
        }
        let Some(adapter) = self.adapter.take() else {
            return;
        };
        self.invoke(adapter, scope, &mut authority, turn).await;
    }

    async fn acquire(&mut self, recover: bool) -> Option<(Authority, DeliveryInput)> {
        let mut stop = self.context.stop.clone();
        let lease = if recover {
            match reconcile(&self.client, self.key).await {
                Ok(DeliveryReconciliation::Claimable) => None,
                Ok(DeliveryReconciliation::HeldByCaller { lease }) => Some(lease),
                Ok(DeliveryReconciliation::TerminalOrSuperseded) => {
                    settle(&self.context, self.key);
                    return None;
                }
                Err(error) if closed(&error) => {
                    settle(&self.context, self.key);
                    return None;
                }
                Err(_) => return None,
            }
        } else {
            None
        };
        let mut initial = None;
        let epoch = self.context.epoch(self.key.workspace_id)?;
        let lease = if let Some(lease) = lease {
            lease
        } else {
            let Some(adapter) = self.adapter.as_ref() else {
                settle(&self.context, self.key);
                return None;
            };
            let Some(version) = self.context.revalidate(&self.plan, adapter.as_ref()) else {
                settle(&self.context, self.key);
                return None;
            };
            self.context
                .update_ledger(|ledger| {
                    ledger.update_binding_version(self.key, version)?;
                    ledger.set_evidence(self.key, Evidence::ClaimUnknown)
                })
                .ok()?;
            let claim = ClaimDelivery {
                carrier_epoch: epoch,
                attempt_generation: self.key.attempt_generation,
                applied_binding_version: version,
            };
            let claim = tokio::select! {
                _ = stop.changed() => return None,
                result = request(self.client.claim_delivery(self.key.delivery_id, &claim)) => result,
            };
            match claim {
                Ok(DeliveryClaim::Held { lease, input }) => {
                    initial = Some(input);
                    lease
                }
                Ok(DeliveryClaim::Redundant) => {
                    settle(&self.context, self.key);
                    return None;
                }
                Err(error) if conflict(&error, "binding_stale") => {
                    Refresh::trigger(&self.context.refresh, None);
                    return None;
                }
                Err(error) if closed(&error) => {
                    settle(&self.context, self.key);
                    return None;
                }
                Err(_) => return None,
            }
        };
        let authority = Authority {
            context: self.context.clone(),
            client: self.client.clone(),
            key: self.key,
            claim: lease.claim_generation,
            epoch,
            run_fence: lease.run_fence,
            valid_until: lease.lease_until,
        };
        authority.persist().ok()?;
        self.context
            .update_ledger(|ledger| ledger.set_evidence(self.key, Evidence::Claimed))
            .ok()?;
        self.publish(&authority, false, false);
        if !authority.current() {
            return None;
        }
        let input = if let Some(input) = initial {
            input
        } else {
            authority.input(None).await.ok()?
        };
        Some((authority, input))
    }

    fn publish(&self, authority: &Authority, running: bool, can_steer: bool) {
        self.live.send_replace(Some(Live {
            claim: authority.claim,
            lease_until: authority.valid_until,
            running,
            can_steer,
        }));
    }

    fn resume(&self, scope: Option<ThreadScope>) -> Option<String> {
        let scope = scope?;
        self.context
            .state
            .threads()
            .ok()?
            .current(scope, &self.plan)
            .map(str::to_owned)
    }

    fn turn(
        &self,
        authority: &Authority,
        input_id: Uuid,
        resume_thread: Option<String>,
        input: Value,
    ) -> TurnInput {
        TurnInput {
            input_id,
            delivery_id: authority.key.delivery_id,
            attempt_generation: authority.key.attempt_generation,
            claim_generation: authority.claim,
            carrier_epoch: authority.epoch,
            run_fence: authority.run_fence,
            resume_thread,
            tool: vec![
                "owlspace".into(),
                "--profile".into(),
                self.context.alias.to_string(),
                "--workspace".into(),
                self.key.workspace_id.to_string(),
                "--agent".into(),
                self.plan.offer.target_agent_id.to_string(),
            ],
            input,
        }
    }

    fn fetch_fence(&self, turn: &TurnInput) -> crate::daemon::ipc::DeliveryInputFetched {
        crate::daemon::ipc::DeliveryInputFetched {
            alias: self.context.alias.clone(),
            installation_id: self.context.profile.installation_id,
            workspace_id: self.key.workspace_id,
            agent_id: self.plan.offer.target_agent_id,
            delivery_id: turn.delivery_id,
            attempt_generation: turn.attempt_generation,
            claim_generation: turn.claim_generation,
            carrier_epoch: turn.carrier_epoch,
        }
    }

    fn intent(
        &self,
        authority: &Authority,
        input_id: Uuid,
        native_input_id: Uuid,
    ) -> Option<InvocationRef> {
        let invocation = InvocationRef { id: Uuid::new_v4() };
        self.context
            .update_ledger(|ledger| {
                ledger.record_invocation(self.key, &authority.fence(), input_id)?;
                ledger.set_native(self.key, invocation.clone(), native_input_id)
            })
            .ok()?;
        Some(invocation)
    }

    async fn recover_native(
        &self,
        invocation: Option<&InvocationRef>,
        input_id: Option<Uuid>,
        evidence: Evidence,
    ) {
        if let (Some(adapter), Some(invocation), Some(input_id)) =
            (&self.adapter, invocation, input_id)
        {
            // The adapter may not be able to attest a native outcome after loss of its I/O owner.
            let _ = adapter.reconcile(invocation, input_id);
        }
        // The old runtime process is not ours to signal by a PID from disk. The
        // binding was removed before its send intent, so it cannot be reused.
        let isolated = evidence == Evidence::LeaseExpired || self.isolate();
        match reconcile(&self.client, self.key).await {
            Ok(DeliveryReconciliation::TerminalOrSuperseded) if isolated => {
                settle(&self.context, self.key);
            }
            Err(error) if isolated && closed(&error) => settle(&self.context, self.key),
            _ => (),
        }
    }

    fn isolate(&self) -> bool {
        self.context
            .update_ledger(|ledger| ledger.set_evidence(self.key, Evidence::StopUnknown))
            .is_ok()
    }

    async fn deliver_control(
        &mut self,
        authority: &mut Authority,
        turn: TurnInput,
    ) -> ControlOutcome {
        let blocker = self
            .blocker
            .take()
            .expect("control admission has a blocker");
        let may_interrupt = self.plan.offer.card_id.is_some();
        if !authority.confirm().await {
            return ControlOutcome::Uncertain;
        }
        if blocker.control.is_closed() {
            return self.independent(authority, turn, blocker).await;
        }
        if self
            .context
            .update_ledger(|ledger| {
                ledger.record_invocation(self.key, &authority.fence(), turn.input_id)
            })
            .is_err()
        {
            return ControlOutcome::Uncertain;
        }
        let input_id = turn.input_id;
        let saved = turn.clone();
        let (reply, result) = oneshot::channel();
        let control = Control {
            turn,
            authority: authority.clone(),
            may_interrupt,
            result: reply,
        };
        match blocker.control.try_send(control) {
            Ok(()) => (),
            Err(mpsc::error::TrySendError::Closed(_)) => {
                return self.independent(authority, saved, blocker).await;
            }
            Err(mpsc::error::TrySendError::Full(_)) => return ControlOutcome::Uncertain,
        }
        match time::timeout(CONTROL_WAIT, result).await {
            Ok(Ok(SteerResult::Incorporated(exact))) if exact == input_id => {
                ControlOutcome::Incorporated
            }
            Ok(Ok(SteerResult::NotIncorporatedNoLateArrival)) => {
                self.independent(authority, saved, blocker).await
            }
            _ => ControlOutcome::Uncertain,
        }
    }

    async fn independent(
        &mut self,
        authority: &mut Authority,
        mut turn: TurnInput,
        blocker: Blocker,
    ) -> ControlOutcome {
        let mut stop = self.context.stop.clone();
        while !blocker.control.is_closed() {
            tokio::select! {
                _ = stop.changed() => return ControlOutcome::Uncertain,
                () = blocker.control.closed() => break,
                () = time::sleep(RENEW) => if authority.renew(false).await == AuthorityState::Closed { return ControlOutcome::Uncertain; },
            }
        }
        if self.plan.offer.purpose == DeliveryPurpose::Attention
            && self.plan.offer.card_id.is_some()
            && !matches!(
                reconcile(&self.client, blocker.key).await,
                Ok(DeliveryReconciliation::TerminalOrSuperseded)
            )
        {
            return ControlOutcome::Uncertain;
        }
        let Some((_, _, limit)) = self.context.binding(&self.plan.offer) else {
            return ControlOutcome::Uncertain;
        };
        let limits = self.limits.clone();
        let acquire = limits.wait_execution(limit);
        tokio::pin!(acquire);
        loop {
            tokio::select! {
                _ = stop.changed() => return ControlOutcome::Uncertain,
                permit = &mut acquire => {
                    self.execution = permit;
                    if self.execution.is_none() || !authority.confirm().await { return ControlOutcome::Uncertain; }
                    self.executing.store(true, Ordering::Release);
                    turn.resume_thread = self.resume(pinning::scope(&self.plan.offer));
                    return ControlOutcome::Turn(turn);
                }
                () = time::sleep(RENEW) => if authority.renew(false).await == AuthorityState::Closed { return ControlOutcome::Uncertain; },
            }
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "keep lease and invocation events in one loop"
    )]
    async fn invoke(
        &mut self,
        adapter: Box<dyn RuntimeAdapter>,
        scope: Option<ThreadScope>,
        authority: &mut Authority,
        mut turn: TurnInput,
    ) {
        if self.execution.is_none()
            || !authority.current()
            || self
                .context
                .revalidate(&self.plan, adapter.as_ref())
                .is_none()
        {
            return;
        }
        if let (Some(channel), Some(epoch)) =
            (self.plan.offer.channel_id, self.plan.offer.thread_epoch)
            && !authority.channel_current(channel, epoch).await
        {
            return;
        }
        if !adapter.allows_resume() {
            turn.resume_thread = None;
        }
        if turn.resume_thread.is_some() {
            turn.input = incremental(&turn.input);
        }
        // Remove the reusable binding before persisting any intent that could
        // write into that session. Only a quiescent invocation binds it again.
        if let Some(scope) = scope
            && self
                .context
                .update_threads(|threads| {
                    threads.clear(scope);
                    Ok(())
                })
                .is_err()
        {
            return;
        }
        authority.stamp(&mut turn);
        let work_input_id = turn.input_id;
        let Some(invocation) = self.intent(authority, work_input_id, work_input_id) else {
            return;
        };
        let mut adopted = turn.resume_thread.clone();
        let Ok(mut active) = adapter.start(PinnedTurn {
            cwd: self.plan.cwd.clone(),
            state_root: self
                .context
                .state
                .state_root()
                .map(std::path::Path::to_path_buf),
            runtime_identity: self.plan.runtime_identity.clone(),
            invocation,
            fetched: self.fetch_fence(&turn),
            remote_mcp: (self.plan.channel == "acp").then(|| RemoteMcp {
                origin: self.context.profile.origin().to_owned(),
                credentials: self.context.state.credentials_for(&self.context.profile),
            }),
            input: turn,
        }) else {
            self.finish(
                authority,
                scope,
                None,
                StopEvidence::NotStarted,
                TurnOutcome::Uncertain,
            )
            .await;
            return;
        };
        let mut pending = None::<(Uuid, oneshot::Sender<SteerResult>)>;
        let mut running = false;
        let mut can_steer = false;
        let mut report_pending = false;
        let mut renew = Instant::now() + RENEW;
        let mut stop = self.context.stop.clone();
        let mut observed_epoch = Some(authority.epoch);
        let tick = time::sleep(Duration::from_secs(1));
        tokio::pin!(tick);
        let (evidence, outcome) = loop {
            tokio::select! {
                biased;
                _ = stop.changed() => break request_stop(&mut active).await,
                control = self.controls.recv(), if running && pending.is_none() => {
                    if let Some(mut control) = control {
                        // These channels only accept a locator. Fetching under the work
                        // claim's fence cannot deliver the attention payload.
                        control.may_interrupt &= adapter.allows_resume() && !matches!(self.plan.channel.as_str(), "interactive-pty" | "one-shot");
                        match self.steer_or_replace(adapter.as_ref(), authority, &mut active, &mut adopted, work_input_id, control).await {
                            Steered::Keep => (),
                            Steered::Replace(next, id, reply) => {
                                active = next;
                                pending = Some((id, reply));
                                running = false;
                                can_steer = false;
                                report_pending = false;
                                self.publish(authority, false, false);
                            }
                            Steered::Stopped(stop, outcome) => break (stop, outcome),
                        }
                    }
                }
                event = active.events.recv() => match event {
                    Some(Event::Running { steer, confirmed_input }) => {
                        running = true;
                        can_steer = steer && adapter.allows_steer();
                        self.publish(authority, true, can_steer);
                        if let Some((id, reply)) = pending.take() {
                            let result = if confirmed_input == Some(id) { SteerResult::Incorporated(id) } else { SteerResult::Unknown };
                            let _ = reply.send(result);
                        }
                        report_pending = !authority.current() || !self.report(authority).await;
                        tick.as_mut().reset(Instant::now() + Duration::from_secs(1));
                    }
                    Some(Event::Adopted { native_thread_id }) => adopted = Some(native_thread_id),
                    Some(Event::Finished { outcome, stop }) => break (stop, outcome),
                    None => break (StopEvidence::Unknown, TurnOutcome::Uncertain),
                },
                () = &mut tick => {
                    if !authority.safe() {
                        break request_stop(&mut active).await;
                    }
                    let epoch = self.context.epoch(self.key.workspace_id);
                    let new_carrier = epoch.is_some() && epoch != observed_epoch;
                    observed_epoch = epoch;
                    if Instant::now() >= renew || new_carrier {
                        match authority.renew(running && !report_pending).await {
                            AuthorityState::Closed => break request_stop(&mut active).await,
                            AuthorityState::Held => { renew = Instant::now() + RENEW; self.publish(authority, running, can_steer); }
                            AuthorityState::Retry => renew = Instant::now() + REQUEST,
                        }
                    } else if report_pending && authority.current() {
                        report_pending = !self.report(authority).await;
                    }
                    // Arm after the HTTP attempt. A slow RPC cannot create a
                    // backlog of immediately ready retry ticks.
                    tick.as_mut().reset(Instant::now() + Duration::from_secs(1));
                }
            }
        };
        if let Some((_, reply)) = pending {
            let _ = reply.send(SteerResult::Unknown);
        }
        self.live.send_replace(None);
        self.finish(authority, scope, adopted, evidence, outcome)
            .await;
    }

    async fn report(&self, authority: &Authority) -> bool {
        request(
            self.client.report_delivery(
                self.key.delivery_id,
                &DeliveryReportRequest {
                    fence: authority.fence(),
                    route_resolution: self
                        .plan
                        .greenfield_fallback
                        .then_some(RouteResolution::GreenfieldFallback),
                },
            ),
        )
        .await
        .is_ok()
    }

    async fn steer_or_replace(
        &self,
        adapter: &dyn RuntimeAdapter,
        work: &mut Authority,
        active: &mut ActiveInvocation,
        adopted: &mut Option<String>,
        work_input_id: Uuid,
        Control {
            mut turn,
            authority: mut attention,
            may_interrupt,
            result,
        }: Control,
    ) -> Steered {
        if !work.confirm().await
            || !attention.current()
            || self.context.revalidate(&self.plan, adapter).is_none()
        {
            let _ = result.send(SteerResult::NotIncorporatedNoLateArrival);
            return Steered::Keep;
        }
        if let (Some(channel), Some(epoch)) =
            (self.plan.offer.channel_id, self.plan.offer.thread_epoch)
            && !attention.channel_current(channel, epoch).await
        {
            let _ = result.send(SteerResult::NotIncorporatedNoLateArrival);
            return Steered::Keep;
        }
        if !work.current() || !attention.current() {
            let _ = result.send(SteerResult::NotIncorporatedNoLateArrival);
            return Steered::Keep;
        }
        let id = turn.input_id;
        if self
            .context
            .update_ledger(|ledger| ledger.set_native(attention.key, active.invocation.clone(), id))
            .is_err()
        {
            let _ = result.send(SteerResult::Unknown);
            return Steered::Keep;
        }
        let acted = if adapter.allows_steer() {
            attention.stamp(&mut turn);
            send_steer(active, &turn).await
        } else {
            SteerResult::NotIncorporatedNoLateArrival
        };
        if acted != SteerResult::NotIncorporatedNoLateArrival || !may_interrupt {
            let _ = result.send(acted);
            return Steered::Keep;
        }
        let (stopped, outcome) = request_stop(active).await;
        if !matches!(outcome, TurnOutcome::Interrupted) {
            let control = if stopped == StopEvidence::Quiescent {
                SteerResult::NotIncorporatedNoLateArrival
            } else {
                SteerResult::Unknown
            };
            let _ = result.send(control);
            return Steered::Stopped(stopped, outcome);
        }
        if stopped != StopEvidence::Quiescent {
            let _ = result.send(SteerResult::Unknown);
            return Steered::Stopped(stopped, TurnOutcome::Interrupted);
        }
        if !work.confirm().await
            || !attention.confirm().await
            || !work.current()
            || self.context.revalidate(&self.plan, adapter).is_none()
        {
            // The steer was declined and the old process is quiescent. The
            // attention owner must still prove Core closed the work claim
            // before it can use independent capacity.
            let _ = result.send(SteerResult::NotIncorporatedNoLateArrival);
            return Steered::Stopped(stopped, TurnOutcome::Interrupted);
        }
        turn.resume_thread = adopted.clone();
        if turn.resume_thread.is_some() {
            turn.input = incremental(&turn.input);
        }
        work.stamp(&mut turn);
        let Some(invocation) = self.intent(work, work_input_id, id) else {
            let _ = result.send(SteerResult::Unknown);
            return Steered::Stopped(stopped, TurnOutcome::Interrupted);
        };
        if let Ok(next) = adapter.start(PinnedTurn {
            cwd: self.plan.cwd.clone(),
            state_root: self
                .context
                .state
                .state_root()
                .map(std::path::Path::to_path_buf),
            runtime_identity: self.plan.runtime_identity.clone(),
            invocation,
            fetched: self.fetch_fence(&turn),
            remote_mcp: (self.plan.channel == "acp").then(|| RemoteMcp {
                origin: self.context.profile.origin().to_owned(),
                credentials: self.context.state.credentials_for(&self.context.profile),
            }),
            input: turn,
        }) {
            Steered::Replace(next, id, result)
        } else {
            let _ = result.send(SteerResult::Unknown);
            Steered::Stopped(StopEvidence::NotStarted, TurnOutcome::Uncertain)
        }
    }

    async fn finish(
        &self,
        authority: &mut Authority,
        scope: Option<ThreadScope>,
        adopted: Option<String>,
        evidence: StopEvidence,
        outcome: TurnOutcome,
    ) {
        if evidence == StopEvidence::Unknown {
            self.isolate();
            return;
        }
        match outcome {
            TurnOutcome::ExplicitResult {
                outcome,
                summary: _summary,
            } => {
                if let (Some(scope), Some(native_thread_id)) = (scope, adopted) {
                    let _ = self.context.update_threads(|threads| {
                        threads.bind(CurrentThread {
                            scope,
                            adapter: self.plan.adapter.clone(),
                            channel: self.plan.channel.clone(),
                            runtime_identity: self.plan.runtime_identity.clone(),
                            project_dir: self.plan.cwd.clone(),
                            native_thread_id,
                        });
                        Ok(())
                    });
                }
                if authority.safe() {
                    authority.complete(outcome).await;
                }
            }
            TurnOutcome::Interrupted => {
                // Let Core settle interrupted or superseded leases. Do not invent
                // a workflow result or restart a possibly incorporated input.
                let _ = self
                    .context
                    .update_ledger(|ledger| ledger.set_evidence(self.key, Evidence::LeaseExpired));
            }
            TurnOutcome::Intervention { reason: _reason } if authority.safe() => {
                authority.complete(DeliveryOutcome::Failed).await;
            }
            TurnOutcome::Uncertain if authority.safe() => {
                authority.complete(DeliveryOutcome::Failed).await;
            }
            _ => (),
        }
    }
}

enum ControlOutcome {
    Incorporated,
    Turn(TurnInput),
    Uncertain,
}

enum Steered {
    Keep,
    Replace(ActiveInvocation, Uuid, oneshot::Sender<SteerResult>),
    Stopped(StopEvidence, TurnOutcome),
}

async fn send_steer(active: &ActiveInvocation, turn: &TurnInput) -> SteerResult {
    let (reply, acted) = oneshot::channel();
    let steer = TurnInput {
        input: incremental(&turn.input),
        ..turn.clone()
    };
    if active
        .commands
        .try_send(Command::Steer(steer, reply))
        .is_err()
    {
        return SteerResult::Unknown;
    }
    time::timeout(Duration::from_secs(5), acted)
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or(SteerResult::Unknown)
}

async fn request_stop(active: &mut ActiveInvocation) -> (StopEvidence, TurnOutcome) {
    // A result may have arrived while the control request was being sent. The
    // I/O owner has a single Finished event for either path, with stop proof.
    let _ = active.commands.try_send(Command::Stop(None));
    time::timeout(Duration::from_secs(4), async {
        while let Some(event) = active.events.recv().await {
            if let Event::Finished { stop, outcome } = event {
                return (stop, outcome);
            }
        }
        (StopEvidence::Unknown, TurnOutcome::Uncertain)
    })
    .await
    .unwrap_or((StopEvidence::Unknown, TurnOutcome::Uncertain))
}

async fn build_input(
    authority: &Authority,
    plan: &AttemptPlan,
    input: DeliveryInput,
) -> Option<Value> {
    match input {
        DeliveryInput::Card(card) if plan.offer.card_id == Some(card.card_id) => {
            bounded(serde_json::to_value(DeliveryInput::Card(card)).ok()?)
        }
        DeliveryInput::Channel(mut channel)
            if plan.offer.channel_id == Some(channel.channel_id)
                && plan.offer.thread_epoch == Some(channel.thread_epoch) =>
        {
            let mut bytes = serde_json::to_vec(&channel).ok()?.len();
            for _ in 1..CHANNEL_PAGES {
                let Some(cursor) = channel.omitted_after_seq else {
                    break;
                };
                let Ok(DeliveryInput::Channel(mut page)) = authority.input(Some(cursor)).await
                else {
                    break;
                };
                if page.channel_id != channel.channel_id
                    || page.thread_epoch != channel.thread_epoch
                    || (page.from_seq, page.to_seq) != (channel.from_seq, channel.to_seq)
                    || page.omitted_after_seq.is_some_and(|next| next <= cursor)
                {
                    return None;
                }
                bytes += serde_json::to_vec(&page.messages).ok()?.len();
                if bytes > INPUT_BYTES {
                    break;
                }
                channel.messages.append(&mut page.messages);
                channel.omitted_after_seq = page.omitted_after_seq;
            }
            bounded(serde_json::to_value(DeliveryInput::Channel(channel)).ok()?)
        }
        DeliveryInput::Automation(automation)
            if plan.offer.purpose == DeliveryPurpose::Automation =>
        {
            let run = match &*automation {
                AutomationInput::Schedule(schedule) => schedule.schedule_run_id,
                AutomationInput::Trigger(trigger) => trigger.trigger_run_id,
            };
            if plan
                .offer
                .automation_run_id
                .is_some_and(|expected| expected != run)
            {
                return None;
            }
            bounded(serde_json::to_value(DeliveryInput::Automation(automation)).ok()?)
        }
        _ => None,
    }
}

fn incremental(input: &Value) -> Value {
    if input["kind"] != "card" {
        return input.clone();
    }
    json!({"kind": "card", "card_id": input["card_id"], "category": input["category"],
        "revision": input["revision"], "source": input["source"], "triggering_comment": input["triggering_comment"]})
}

fn bounded(input: Value) -> Option<Value> {
    (serde_json::to_vec(&input).ok()?.len() <= INPUT_BYTES).then_some(input)
}
