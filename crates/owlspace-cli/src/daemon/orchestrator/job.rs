use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use ::time::OffsetDateTime;
use owlspace_client::OwlSpaceClient;
use owlspace_types::{
    dispatch::{
        ClaimDelivery, DeliveryClaim, DeliveryInput, DeliveryLease, DeliveryOutcome,
        DeliveryReconciliation, DeliveryReportRequest,
    },
    fleet::DeliveryPurpose,
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{self, Instant},
};
use uuid::Uuid;

use crate::state::{
    AttemptKey, AttemptPlan, CredentialIdentity, CurrentThread, Evidence, InvocationRef,
    StateError, ThreadScope,
    skills::{MaterializedSkills, SkillSource},
};

use super::{
    AgentClient, Blocker, Context, Execution, Limits, Refresh,
    lease::{
        Authority, AuthorityState, CLEANUP_RESERVE, RENEW, REQUEST, closed, conflict, lease_cutoff,
        reconcile, replay, request, settle,
    },
    payload::{PreparedInput, build_input, channel_needs_input_read, fit_turn_input, incremental},
    pinning,
};
use crate::daemon::runtime::{
    ActiveInvocation, Command, Event, MultiRootSupport, PinnedTurn, RemoteMcp, RuntimeAdapter,
    SteerResult, StopEvidence, TurnInput, TurnOutcome,
};

const STEER_WAIT: Duration = Duration::from_secs(20);
const STOP_WAIT: Duration = Duration::from_secs(20);
const _: () = assert!(CLEANUP_RESERVE.unsigned_abs().as_secs() > STOP_WAIT.as_secs());
// Reserve five minutes each for reopening and first activity, plus control and cleanup time.
const CONTROL_WAIT: Duration = Duration::from_mins(12);

struct InvocationTiming {
    renew: Duration,
    retry_tick: Duration,
    report_timeout: Duration,
}

impl InvocationTiming {
    fn new() -> Self {
        // The PG test opts in on one real debug CLI subprocess. Other invocations
        // and requests retain their normal deadlines.
        #[cfg(debug_assertions)]
        if std::env::var_os("OWLSPACE_TEST_FAST_REPORT_TIMING").is_some_and(|v| v == "1") {
            return Self {
                renew: Duration::from_secs(3),
                retry_tick: Duration::from_millis(150),
                // Leave time for the fixture's subprocess to finish and be reaped
                // while the report is still genuinely in flight.
                report_timeout: Duration::from_millis(1200),
            };
        }
        Self {
            renew: RENEW,
            retry_tick: Duration::from_secs(1),
            report_timeout: REQUEST,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Live {
    pub claim: Uuid,
    pub lease_until: OffsetDateTime,
    pub can_steer: bool,
    pub running: bool,
}

pub(super) struct Control {
    turn: TurnInput,
    confirmations: mpsc::Sender<oneshot::Sender<Option<i64>>>,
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
                let outcome = if self.folders_unavailable() {
                    DeliveryOutcome::FoldersUnavailable
                } else {
                    DeliveryOutcome::Failed
                };
                authority.complete(outcome).await;
            }
            return;
        }
        let scope = pinning::scope(&self.plan.offer);
        let input_id = Uuid::new_v4();
        let resume = self.resume(scope);
        let budget = adapter.turn_input_budget();
        let Some(input) = build_input(&authority, &self.plan, input, budget).await else {
            if authority.current() {
                authority.complete(DeliveryOutcome::Failed).await;
            }
            return;
        };
        let mut turn = self.turn(&authority, input_id, resume, input);
        if !fit_turn_input(&mut turn, budget) {
            if authority.current() {
                authority.complete(DeliveryOutcome::Failed).await;
            }
            return;
        }
        if self.blocker.is_some() {
            let result = self.deliver_control(&mut authority, turn).await;
            match result {
                ControlOutcome::Incorporated => {
                    authority.complete(DeliveryOutcome::Succeeded).await;
                    return;
                }
                ControlOutcome::Turn(independent) => turn = *independent,
                ControlOutcome::Uncertain => return,
            }
        }
        let Some(adapter) = self.adapter.take() else {
            return;
        };
        self.invoke(adapter, scope, &mut authority, turn).await;
    }

    async fn acquire(&mut self, recover: bool) -> Option<(Authority, DeliveryInput)> {
        let reconcile_only = self.execution.is_none() && self.blocker.is_none();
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
            if reconcile_only || self.context.is_draining() {
                // A read of Claimable does not fence a previously dispatched claim.
                // Keep ClaimUnknown until Core confirms a lease or closes the attempt.
                return None;
            }
            let (lease, input) = self.claim(epoch).await?;
            initial = Some(input);
            lease
        };
        let mut authority = Authority {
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
        if reconcile_only || self.context.is_draining() {
            // Keep the confirmed lease on disk, but do not renew idle leases or
            // start work just to make the drain finish.
            return None;
        }
        // No local writer has started. A recovered lease may have enough time
        // to renew even when it is too short to start a new invocation.
        if !authority.safe() && authority.confirm_idle().await != AuthorityState::Held {
            return None;
        }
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

    async fn claim(&self, epoch: i64) -> Option<(DeliveryLease, DeliveryInput)> {
        let mut stop = self.context.stop.clone();
        let Some(adapter) = self.adapter.as_ref() else {
            settle(&self.context, self.key);
            return None;
        };
        let Some(binding) = self.context.execution_binding(&self.plan, adapter.as_ref()) else {
            settle(&self.context, self.key);
            return None;
        };
        if pinning::resolve(
            &self.context.state,
            &self.plan.offer,
            &self
                .context
                .settings
                .borrow()
                .directories
                .content
                .directories,
        )
        .as_ref()
            != Some(&self.plan.pin)
        {
            self.context.refuse_folders(&self.plan, epoch);
            // A WS write is not confirmation. Reconcile until Core closes the attempt.
            return None;
        }
        let version = binding.version;
        self.context
            .admit(|| {
                self.context
                    .update_ledger(|ledger| ledger.record_claim_intent(self.key, version))
            })?
            .ok()?;
        let claim = ClaimDelivery {
            carrier_epoch: epoch,
            attempt_generation: self.key.attempt_generation,
            applied_binding_version: version,
            folders_revision: self.plan.offer.folders_revision,
            runtime_account_slot: self.plan.account.slot_id,
            runtime_account_generation: self
                .plan
                .account
                .managed
                .then_some(self.plan.account.generation),
        };
        let claim = tokio::select! {
            _ = stop.changed() => return None,
            result = request(self.client.claim_delivery(self.key.delivery_id, &claim)) => result,
        };
        match claim {
            Ok(DeliveryClaim::Held { lease, input }) => {
                let expected = owlspace_types::dispatch::DeliveryAccountPin {
                    slot_id: self.plan.account.slot_id,
                    generation: self.plan.account.generation,
                };
                if lease
                    .runtime_account
                    .map_or(self.plan.account.managed, |pin| pin != expected)
                {
                    return None;
                }
                Some((lease, input))
            }
            Ok(DeliveryClaim::Redundant) => {
                settle(&self.context, self.key);
                None
            }
            Err(error) if conflict(&error, "binding_stale") => {
                Refresh::trigger(&self.context.refresh, None);
                None
            }
            Err(error) if closed(&error) => {
                settle(&self.context, self.key);
                None
            }
            Err(_) => None,
        }
    }

    fn publish(&self, authority: &Authority, running: bool, can_steer: bool) {
        self.live.send_replace(Some(Live {
            claim: authority.claim,
            lease_until: authority.valid_until,
            running,
            can_steer,
        }));
    }

    fn can_resume(&self, adapter: &dyn RuntimeAdapter) -> bool {
        adapter.allows_resume()
            && (!self.plan.pin.is_multi_root()
                || adapter.multi_root_support() == MultiRootSupport::Resume)
    }

    fn folders_unavailable(&self) -> bool {
        !pinning::still_available(&self.context.state, &self.plan.offer, &self.plan.pin)
    }

    fn resume(&self, scope: Option<ThreadScope>) -> Option<String> {
        let scope = scope?;
        if !self.can_resume(self.adapter.as_deref()?) {
            return None;
        }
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
        input: PreparedInput,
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
            skills: MaterializedSkills::default(),
            skill_delivery_id: None,
            skill_catalog: input.skill_catalog,
            input: input.payload,
        }
    }

    async fn prepare_skills(&self, turn: &mut TurnInput, budget: usize) {
        if turn.skill_catalog.is_empty() {
            return;
        }
        let workspace = self.key.workspace_id;
        let agent = self.plan.offer.target_agent_id;
        let context = &self.context;
        let profile = &context.profile;
        let integration =
            context
                .state
                .integration(&context.alias, profile.installation_id, workspace, agent);
        turn.skills = crate::daemon::skills::launch(&integration, &turn.skill_catalog, || {
            let credentials = context.state.credentials_for(profile);
            let (token, delivery_id) = match credentials.get(CredentialIdentity::Machine) {
                Ok(token) => (token, None),
                Err(StateError::CredentialMissing) => (
                    credentials.get(CredentialIdentity::Agent {
                        workspace_id: workspace,
                        agent_id: agent,
                    })?,
                    Some(turn.delivery_id),
                ),
                Err(error) => return Err(error),
            };
            Ok(SkillSource {
                client: OwlSpaceClient::new(profile.origin())?,
                org: profile.organization_id,
                workspace,
                token,
                delivery_id,
            })
        })
        .await;
        fit_turn_input(turn, budget);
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

    fn start_turn(
        &self,
        adapter: &dyn RuntimeAdapter,
        authority: &Authority,
        work_input_id: Uuid,
        turn: TurnInput,
        clear: Option<ThreadScope>,
        attention: Option<&oneshot::Sender<SteerResult>>,
    ) -> Option<std::io::Result<ActiveInvocation>> {
        self.context
            .admit(|| {
                if !authority.current()
                    || attention.is_some_and(oneshot::Sender::is_closed)
                    || self.context.revalidate(&self.plan, adapter).is_none()
                {
                    return None;
                }
                // Clear before recording any intent that could write into this session.
                if let Some(scope) = clear {
                    self.context
                        .update_threads(|threads| {
                            threads.clear(scope);
                            Ok(())
                        })
                        .ok()?;
                }
                let account =
                    match self.plan.account.slot_id {
                        Some(slot) => {
                            Some(self.context.state.runtime_account(slot).ok().filter(
                                |account| account.provider.harness() == self.plan.adapter,
                            )?)
                        }
                        None => None,
                    };
                let observed_provider =
                    match (self.plan.adapter.as_str(), self.plan.channel.as_str()) {
                        ("claude", "headless-stream") => {
                            Some(owlspace_types::runtime_accounts::RuntimeAccountProvider::Claude)
                        }
                        ("opencode", "acp") => {
                            Some(owlspace_types::runtime_accounts::RuntimeAccountProvider::OpenCode)
                        }
                        ("qwen-code", "acp") => {
                            Some(owlspace_types::runtime_accounts::RuntimeAccountProvider::QwenCode)
                        }
                        ("trae", "acp") => {
                            Some(owlspace_types::runtime_accounts::RuntimeAccountProvider::Trae)
                        }
                        _ => None,
                    };
                let observed_usage = if let Some(provider) = observed_provider
                    && self
                        .context
                        .state
                        .runtime_accounts_enabled()
                        .unwrap_or(false)
                    && let Some(version) = self.context.applied.borrow().version
                {
                    Some(self.context.observed_usage.sink(
                        provider,
                        crate::state::AgentKey {
                            workspace_id: self.key.workspace_id,
                            agent_id: self.plan.offer.target_agent_id,
                        },
                        version,
                        self.plan.runtime_identity.clone(),
                    ))
                } else {
                    None
                };
                let invocation = InvocationRef { id: Uuid::new_v4() };
                self.context
                    .update_ledger(|ledger| {
                        ledger.record_invocation(self.key, &authority.fence(), work_input_id)?;
                        ledger.set_native(self.key, invocation.clone(), turn.input_id)
                    })
                    .ok()?;
                Some(
                    adapter.start(PinnedTurn {
                        cwd: self.plan.pin.cwd.clone(),
                        additional_dirs: self.plan.pin.additional_dirs.clone(),
                        state_root: self
                            .context
                            .state
                            .state_root()
                            .map(std::path::Path::to_path_buf),
                        runtime_identity: self.plan.runtime_identity.clone(),
                        invocation,
                        account,
                        observed_usage,
                        session_options: Some(self.context.session_options.sink(
                            crate::state::AgentKey {
                                workspace_id: self.key.workspace_id,
                                agent_id: self.plan.offer.target_agent_id,
                            },
                            self.plan.runtime_identity.clone(),
                        )),
                        fetched: self.fetch_fence(&turn),
                        remote_mcp: (self.plan.channel == "acp").then(|| RemoteMcp {
                            origin: self.context.profile.origin().to_owned(),
                            credentials: self.context.state.credentials_for(&self.context.profile),
                        }),
                        input: turn,
                    }),
                )
            })
            .flatten()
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
        if self.context.is_draining() {
            return ControlOutcome::Uncertain;
        }
        let may_interrupt = self.plan.offer.card_id.is_some();
        if authority.confirm_idle().await != AuthorityState::Held {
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
        let (confirmations, mut checks) = mpsc::channel(1);
        let control = Control {
            turn,
            confirmations,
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
        let deadline = time::sleep(CONTROL_WAIT);
        let mut stop = self.context.stop.clone();
        tokio::pin!(deadline, result);
        let channel = self.plan.offer.channel_id.zip(self.plan.offer.thread_epoch);
        let result = loop {
            let check = tokio::select! {
                biased;
                _ = stop.changed() => return ControlOutcome::Uncertain,
                () = &mut deadline => return ControlOutcome::Uncertain,
                reply = &mut result => break reply,
                Some(check) = checks.recv() => Some(check),
                () = time::sleep(RENEW) => None,
            };
            // Only this job renews the attention lease. The work owner requests
            // fresh authorization immediately before touching its invocation.
            let verify = async {
                let state = authority.confirm_idle().await;
                let allowed = check.is_some()
                    && state == AuthorityState::Held
                    && match channel {
                        Some((channel, epoch)) => authority.channel_current(channel, epoch).await,
                        None => true,
                    };
                (state, allowed.then_some(authority.epoch))
            };
            let (state, epoch) = tokio::select! {
                biased;
                _ = stop.changed() => return ControlOutcome::Uncertain,
                () = &mut deadline => return ControlOutcome::Uncertain,
                reply = &mut result => break reply,
                verified = verify => verified,
            };
            if state == AuthorityState::Closed {
                return ControlOutcome::Uncertain;
            }
            if let Some(check) = check {
                let _ = check.send(epoch);
            }
        };
        match result {
            Ok(SteerResult::Incorporated(exact)) if exact == input_id => {
                ControlOutcome::Incorporated
            }
            Ok(SteerResult::NotIncorporatedNoLateArrival) => {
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
                () = time::sleep(RENEW) => if authority.renew_with_reserve(false, ::time::Duration::ZERO).await == AuthorityState::Closed { return ControlOutcome::Uncertain; },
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
        let Some(binding) = self.context.binding(&self.plan.offer) else {
            return ControlOutcome::Uncertain;
        };
        let limits = self.limits.clone();
        let acquire = limits.wait_execution(binding.limit);
        tokio::pin!(acquire);
        loop {
            tokio::select! {
                _ = stop.changed() => return ControlOutcome::Uncertain,
                permit = &mut acquire => {
                    self.execution = permit;
                    if self.execution.is_none() || authority.confirm_idle().await != AuthorityState::Held { return ControlOutcome::Uncertain; }
                    self.executing.store(true, Ordering::Release);
                    turn.resume_thread = self.resume(pinning::scope(&self.plan.offer));
                    return ControlOutcome::Turn(Box::new(turn));
                }
                () = time::sleep(RENEW) => if authority.renew_with_reserve(false, ::time::Duration::ZERO).await == AuthorityState::Closed { return ControlOutcome::Uncertain; },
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
        if self.execution.is_none() || self.context.is_draining() || !authority.current() {
            return;
        }
        self.prepare_skills(&mut turn, adapter.turn_input_budget())
            .await;
        if !authority.current()
            || self
                .context
                .revalidate(&self.plan, adapter.as_ref())
                .is_none()
        {
            if authority.safe() && self.folders_unavailable() {
                authority
                    .complete(DeliveryOutcome::FoldersUnavailable)
                    .await;
            }
            return;
        }
        if let (Some(channel), Some(epoch)) =
            (self.plan.offer.channel_id, self.plan.offer.thread_epoch)
            && !authority.channel_current(channel, epoch).await
        {
            return;
        }
        if !self.can_resume(adapter.as_ref()) {
            turn.resume_thread = None;
        }
        if turn.resume_thread.is_some() {
            turn.input = incremental(&turn.input);
        }
        authority.stamp(&mut turn);
        let work_input_id = turn.input_id;
        let mut adopted = turn.resume_thread.clone();
        let Some(started) = self.start_turn(
            adapter.as_ref(),
            authority,
            work_input_id,
            turn,
            scope,
            None,
        ) else {
            if authority.safe() && self.folders_unavailable() {
                authority
                    .complete(DeliveryOutcome::FoldersUnavailable)
                    .await;
            }
            return;
        };
        let Ok(mut active) = started else {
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
        let timing = InvocationTiming::new();
        let mut renew = Instant::now() + timing.renew;
        let mut stop = self.context.stop.clone();
        let mut observed_epoch = Some(authority.epoch);
        let tick = time::sleep(timing.retry_tick);
        tokio::pin!(tick);
        let (evidence, outcome) = loop {
            tokio::select! {
                biased;
                _ = stop.changed() => break request_stop(&mut active).await,
                control = self.controls.recv(), if running && pending.is_none() => {
                    if let Some(mut control) = control {
                        // These channels only accept a locator. Fetching under the work
                        // claim's fence cannot deliver the attention payload.
                        control.may_interrupt &= self.can_resume(adapter.as_ref()) && !matches!(self.plan.channel.as_str(), "interactive-pty" | "one-shot");
                        match self.steer_or_replace(adapter.as_ref(), authority, &mut active, &mut adopted, work_input_id, control).await {
                            Steered::Keep => (),
                            Steered::Replace(next, acknowledgment) => {
                                active = next;
                                pending = acknowledgment;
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
                        report_pending = !authority.current() || !self.report(authority, timing.report_timeout).await;
                        tick.as_mut().reset(Instant::now() + timing.retry_tick);
                    }
                    Some(Event::Adopted { native_thread_id }) => adopted = Some(native_thread_id),
                    Some(Event::Finished { outcome, stop }) => break (stop, outcome),
                    None => break (StopEvidence::Unknown, TurnOutcome::Uncertain),
                },
                () = &mut tick => {
                    if !authority.safe() {
                        break request_stop(&mut active).await;
                    }
                    if self.folders_unavailable() {
                        let (stop, _) = request_stop(&mut active).await;
                        break (stop, TurnOutcome::ExplicitResult { outcome: DeliveryOutcome::FoldersUnavailable, summary: None });
                    }
                    let epoch = self.context.epoch(self.key.workspace_id);
                    let new_carrier = epoch.is_some() && epoch != observed_epoch;
                    observed_epoch = epoch;
                    if Instant::now() >= renew || new_carrier {
                        match authority.renew(running && !report_pending).await {
                            AuthorityState::Closed => break request_stop(&mut active).await,
                            AuthorityState::Held => { renew = Instant::now() + timing.renew; self.publish(authority, running, can_steer); }
                            AuthorityState::Retry => renew = Instant::now() + REQUEST,
                        }
                    } else if report_pending && authority.current() {
                        report_pending = !self.report(authority, timing.report_timeout).await;
                    }
                    // Arm after the HTTP attempt. A slow RPC cannot create a
                    // backlog of immediately ready retry ticks.
                    tick.as_mut().reset(Instant::now() + timing.retry_tick);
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

    async fn report(&self, authority: &Authority, timeout: Duration) -> bool {
        time::timeout(
            timeout,
            self.client.report_delivery(
                self.key.delivery_id,
                &DeliveryReportRequest {
                    fence: authority.fence(),
                },
            ),
        )
        .await
        .is_ok_and(|response| response.is_ok())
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
            confirmations,
            may_interrupt,
            mut result,
        }: Control,
    ) -> Steered {
        if let Err(action) =
            control_work_ready(work.confirm(CLEANUP_RESERVE), active, &result).await
        {
            let _ = result.send(SteerResult::NotIncorporatedNoLateArrival);
            return action;
        }
        let epoch = confirm_attention(&confirmations, &mut result, work.valid_until).await;
        if !work.safe() {
            let _ = result.send(SteerResult::NotIncorporatedNoLateArrival);
            return stop_work(active).await;
        }
        let Some(epoch) = epoch.filter(|&epoch| {
            !self.context.is_draining()
                && work.current()
                && epoch == work.epoch
                && self.context.revalidate(&self.plan, adapter).is_some()
                && !result.is_closed()
        }) else {
            let _ = result.send(SteerResult::NotIncorporatedNoLateArrival);
            return Steered::Keep;
        };
        let id = turn.input_id;
        let key = AttemptKey {
            workspace_id: work.key.workspace_id,
            delivery_id: turn.delivery_id,
            attempt_generation: turn.attempt_generation,
        };
        if !may_interrupt && (!adapter.allows_steer() || !can_steer_personal(active, &turn)) {
            let _ = result.send(SteerResult::NotIncorporatedNoLateArrival);
            return Steered::Keep;
        }
        match self.context.update_ledger(|ledger| {
            if result.is_closed() {
                return Ok(false);
            }
            ledger.set_native(key, active.invocation.clone(), id)?;
            Ok(true)
        }) {
            Ok(true) => (),
            Ok(false) => return Steered::Keep,
            Err(_) => {
                let _ = result.send(SteerResult::Unknown);
                return Steered::Keep;
            }
        }
        if result.is_closed() {
            return Steered::Keep;
        }
        if adapter.allows_steer() {
            turn.carrier_epoch = epoch;
            let acted = send_steer(active, &turn).await;
            if acted != SteerResult::NotIncorporatedNoLateArrival || !may_interrupt {
                let _ = result.send(acted);
                return if work.safe() {
                    Steered::Keep
                } else {
                    stop_work(active).await
                };
            }
            let epoch = confirm_attention(&confirmations, &mut result, work.valid_until).await;
            if !work.safe() {
                let _ = result.send(SteerResult::NotIncorporatedNoLateArrival);
                return stop_work(active).await;
            }
            if epoch != Some(work.epoch) || !work.current() {
                let _ = result.send(SteerResult::NotIncorporatedNoLateArrival);
                return Steered::Keep;
            }
        }
        if result.is_closed() || self.context.is_draining() {
            return Steered::Keep;
        }
        let (stopped, outcome) = request_stop(active).await;
        if stopped != StopEvidence::Quiescent || !matches!(outcome, TurnOutcome::Interrupted) {
            let control = if stopped == StopEvidence::Quiescent {
                SteerResult::NotIncorporatedNoLateArrival
            } else {
                SteerResult::Unknown
            };
            let _ = result.send(control);
            return Steered::Stopped(stopped, outcome);
        }
        self.restart_control(
            adapter,
            work,
            adopted.as_deref(),
            work_input_id,
            Control {
                turn,
                confirmations,
                may_interrupt,
                result,
            },
        )
        .await
    }

    async fn restart_control(
        &self,
        adapter: &dyn RuntimeAdapter,
        work: &mut Authority,
        adopted: Option<&str>,
        work_input_id: Uuid,
        Control {
            mut turn,
            confirmations,
            mut result,
            ..
        }: Control,
    ) -> Steered {
        let stopped = StopEvidence::Quiescent;
        if self.context.is_draining() {
            let _ = result.send(SteerResult::NotIncorporatedNoLateArrival);
            return Steered::Stopped(stopped, TurnOutcome::Interrupted);
        }
        let resume = adopted
            .filter(|_| self.can_resume(adapter))
            .map(str::to_owned);
        let budget = adapter.turn_input_budget();
        if !result.is_closed() {
            turn.resume_thread.clone_from(&resume);
            if turn.resume_thread.is_some() {
                turn.input = incremental(&turn.input);
            }
            turn.skill_delivery_id = Some(turn.delivery_id);
            self.prepare_skills(&mut turn, budget).await;
            if work.confirm_idle().await != AuthorityState::Held {
                let _ = result.send(SteerResult::NotIncorporatedNoLateArrival);
                return Steered::Stopped(stopped, TurnOutcome::Interrupted);
            }
            if confirm_attention(&confirmations, &mut result, work.valid_until).await
                == Some(work.epoch)
                && !result.is_closed()
                && work.current()
                && self.context.revalidate(&self.plan, adapter).is_some()
            {
                work.stamp(&mut turn);
                let id = turn.input_id;
                if fit_turn_input(&mut turn, budget)
                    && !channel_needs_input_read(&turn.input)
                    && let Some(started) =
                        self.start_turn(adapter, work, work_input_id, turn, None, Some(&result))
                {
                    return if let Ok(next) = started {
                        Steered::Replace(next, Some((id, result)))
                    } else {
                        let _ = result.send(SteerResult::Unknown);
                        Steered::Stopped(StopEvidence::NotStarted, TurnOutcome::Uncertain)
                    };
                }
            }
        }
        // The attention lease only authorizes the delta. The old Work writer
        // is already quiescent: recover Work under its own unchanged fence.
        let _ = result.send(SteerResult::NotIncorporatedNoLateArrival);
        self.resume_work(adapter, work, work_input_id, resume).await
    }

    async fn resume_work(
        &self,
        adapter: &dyn RuntimeAdapter,
        work: &mut Authority,
        work_input_id: Uuid,
        resume: Option<String>,
    ) -> Steered {
        let stopped = StopEvidence::Quiescent;
        if self.context.is_draining() || work.confirm_idle().await != AuthorityState::Held {
            return Steered::Stopped(stopped, TurnOutcome::Interrupted);
        }
        let budget = adapter.turn_input_budget();
        let prepared = match work.input(None).await {
            Ok(input) => build_input(work, &self.plan, input, budget).await,
            Err(_) => None,
        };
        let Some(prepared) = prepared else {
            return Steered::Stopped(stopped, TurnOutcome::Uncertain);
        };
        let mut turn = self.turn(work, Uuid::new_v4(), resume, prepared);
        if turn.resume_thread.is_some() {
            turn.input = incremental(&turn.input);
        }
        self.prepare_skills(&mut turn, budget).await;
        if !work.current() {
            return Steered::Stopped(stopped, TurnOutcome::Interrupted);
        }
        if self.context.revalidate(&self.plan, adapter).is_none()
            || !fit_turn_input(&mut turn, budget)
        {
            return Steered::Stopped(stopped, TurnOutcome::Uncertain);
        }
        match self.start_turn(adapter, work, work_input_id, turn, None, None) {
            Some(Ok(next)) => Steered::Replace(next, None),
            Some(Err(_)) => Steered::Stopped(StopEvidence::NotStarted, TurnOutcome::Uncertain),
            None => Steered::Stopped(stopped, TurnOutcome::Interrupted),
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
                if matches!(
                    outcome,
                    DeliveryOutcome::Succeeded | DeliveryOutcome::Failed
                ) && let (Some(scope), Some(native_thread_id)) = (scope, adopted)
                {
                    let _ = self.context.update_threads(|threads| {
                        threads.bind(CurrentThread {
                            scope,
                            adapter: self.plan.adapter.clone(),
                            channel: self.plan.channel.clone(),
                            runtime_identity: self.plan.runtime_identity.clone(),
                            account: self.plan.account,
                            pin: self.plan.pin.clone(),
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
            TurnOutcome::AcpFailure(reason) if authority.safe() => {
                authority
                    .complete_with_reason(DeliveryOutcome::Failed, Some(reason))
                    .await;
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
    Turn(Box<TurnInput>),
    Uncertain,
}

enum Steered {
    Keep,
    Replace(
        ActiveInvocation,
        Option<(Uuid, oneshot::Sender<SteerResult>)>,
    ),
    Stopped(StopEvidence, TurnOutcome),
}

async fn control_work_ready(
    confirm: impl Future<Output = AuthorityState>,
    active: &mut ActiveInvocation,
    result: &oneshot::Sender<SteerResult>,
) -> Result<(), Steered> {
    match confirm.await {
        AuthorityState::Closed => Err(stop_work(active).await),
        AuthorityState::Held if !result.is_closed() => Ok(()),
        AuthorityState::Held | AuthorityState::Retry => Err(Steered::Keep),
    }
}

async fn stop_work(active: &mut ActiveInvocation) -> Steered {
    let (stop, outcome) = request_stop(active).await;
    Steered::Stopped(stop, outcome)
}

async fn confirm_attention(
    confirmations: &mpsc::Sender<oneshot::Sender<Option<i64>>>,
    result: &mut oneshot::Sender<SteerResult>,
    work_valid_until: OffsetDateTime,
) -> Option<i64> {
    let deadline = lease_cutoff(work_valid_until, CLEANUP_RESERVE)?;
    if result.is_closed() {
        return None;
    }
    let (send, receive) = oneshot::channel();
    confirmations.try_send(send).ok()?;
    tokio::select! {
        biased;
        () = result.closed() => None,
        () = time::sleep_until(deadline) => None,
        confirmed = receive => confirmed.ok().flatten(),
    }
}

fn can_steer_personal(active: &ActiveInvocation, turn: &TurnInput) -> bool {
    !active.personal_skills_mounted || turn.has_personal_skills()
}

async fn send_steer(active: &ActiveInvocation, turn: &TurnInput) -> SteerResult {
    if !can_steer_personal(active, turn) {
        return SteerResult::NotIncorporatedNoLateArrival;
    }
    let (reply, acted) = oneshot::channel();
    let steer = TurnInput {
        input: incremental(&turn.input),
        ..turn.clone()
    };
    if active
        .commands
        .try_send(Command::Steer(Box::new(steer), reply))
        .is_err()
    {
        return SteerResult::Unknown;
    }
    time::timeout(STEER_WAIT, acted)
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or(SteerResult::Unknown)
}

async fn request_stop(active: &mut ActiveInvocation) -> (StopEvidence, TurnOutcome) {
    // A result may have arrived while the control request was being sent. The
    // I/O owner has a single Finished event for either path, with stop proof.
    let _ = active.commands.try_send(Command::Stop(None));
    time::timeout(STOP_WAIT, async {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[cfg(unix)]
    #[tokio::test]
    #[expect(
        clippy::too_many_lines,
        reason = "keep the fenced Core and real exec fixtures local to the handoff test"
    )]
    async fn revoked_attention_still_restarts_quiescent_work_with_its_original_fence() {
        use owlspace_types::{
            fleet::{MachineBinding, MachineBindingAgent, MachineBindingSnapshot},
            ws::{WakeupOffer, WakeupRoute},
        };
        use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};

        use crate::{
            daemon::{
                profile::Applied,
                report::Settings,
                runtime::qualification::{Inventory, InventoryState},
            },
            state::{
                AgentConfigs, Attempt, Secret, StateHome,
                integrations::{IntegrationExec, IntegrationSelection},
            },
        };

        let tmp = tempfile::tempdir().unwrap();
        let cwd = tmp.path().canonicalize().unwrap();
        let home = StateHome::open(cwd.join("state")).unwrap();
        let core = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let alias = "fixture".parse().unwrap();
        let [
            org,
            workspace_id,
            agent,
            delivery_id,
            card_id,
            board_id,
            claim,
            run_fence,
            original_input,
        ] = std::array::from_fn(|_| Uuid::new_v4());
        let profile = home
            .create_trial_profile(
                &alias,
                &format!("http://{}", core.local_addr().unwrap()),
                org,
                workspace_id,
                agent,
                Secret::new("fixture-only".into()),
            )
            .unwrap();
        let state = home.profile(&alias).unwrap();
        let cwd = state
            .builtin_workspace(profile.machine_id, workspace_id, agent, true)
            .unwrap();
        state
            .sync_agents(&MachineBindingSnapshot {
                runtime_option_catalog_request: None,
                organization_id: org,
                machine_id: profile.machine_id,
                binding_version: 1,
                bindings: vec![MachineBinding {
                    workspace_id,
                    workspace_name: "test".into(),
                    default_agent_id: Some(agent),
                    agents: vec![MachineBindingAgent {
                        auto_connect_request_id: None,
                        auto_connect_expires_at: None,
                        auto_connect_harness: None,
                        agent_id: agent,
                        name: "Test Agent".into(),
                        desired_runtime_account: None,
                        runtime_account_policy_revision: None,
                        runtime_account_generation: 0,
                        runtime_account_eligible: true,
                        desired_runtime_config: None,
                    }],
                }],
            })
            .unwrap();
        let selection = IntegrationSelection {
            harness: "exec".into(),
            channel: "exec".into(),
            exec: Some(IntegrationExec {
                executable: "/bin/sh".into(),
                args: vec![
                    "-c".into(),
                    "IFS= read -r line; printf '%s' \"$line\" > launched.json".into(),
                ],
            }),
        };
        state
            .integration(&alias, profile.installation_id, workspace_id, agent)
            .install(Some(&selection))
            .unwrap();
        let (_settings, settings) = watch::channel(Settings {
            overrides: AgentConfigs::default(),
            inventory: InventoryState::Probed(Inventory::default()),
            directories: crate::daemon::folders::DirectoryInventory::default(),
        });
        let (_applied, applied) = watch::channel(Applied {
            version: Some(1),
            ..Default::default()
        });
        let (_epoch, epoch) = crate::daemon::carrier::test_link(1);
        let (_epochs, epochs) = watch::channel([(workspace_id, epoch)].into());
        let (_stop, stop) = watch::channel(false);
        let context = Arc::new(Context {
            profile,
            state,
            serial: Arc::default(),
            alias,
            settings,
            applied,
            refresh: watch::channel(Refresh::default()).0,
            epochs,
            draining: Arc::default(),
            stop,
            observed_usage: crate::daemon::runtime::accounts::observed::Observed::default(),
            session_options: crate::daemon::runtime::options::Observed::default(),
        });
        let key = AttemptKey {
            workspace_id,
            delivery_id,
            attempt_generation: 1,
        };
        let valid_until = OffsetDateTime::now_utc() + ::time::Duration::minutes(5);
        let offer = WakeupOffer {
            wire_version: owlspace_types::ws::WAKEUP_WIRE_VERSION,
            delivery_id,
            attempt_generation: 1,
            workspace_id,
            machine_id: context.profile.machine_id,
            target_agent_id: agent,
            purpose: DeliveryPurpose::Work,
            claim_by: valid_until,
            card_id: Some(card_id),
            board_id: Some(board_id),
            channel_id: None,
            thread_epoch: None,
            folders_revision: 0,
            folder_keys: Vec::new(),
            automation_run_id: None,
            route: WakeupRoute::Local,
        };
        let (_, adapter) = context.integration(&offer).unwrap();
        let plan = AttemptPlan {
            offer,
            pin: crate::state::WorkspacePin {
                cwd: cwd.clone(),
                additional_dirs: Vec::new(),
            },
            applied_binding_version: 1,
            adapter: selection.harness,
            channel: selection.channel,
            runtime_identity: adapter.probe().unwrap(),
            account: crate::state::AccountSelection::default(),
        };
        let client = context.client(workspace_id, agent).unwrap();
        let mut work = Authority {
            context: context.clone(),
            client: client.clone(),
            key,
            claim,
            epoch: 1,
            run_fence: Some(run_fence),
            valid_until,
        };
        context
            .update_ledger(|ledger| {
                ledger.record_receipt(key, Attempt::receipt(agent, valid_until.to_string()))
            })
            .unwrap();
        work.persist().unwrap();
        context
            .update_ledger(|ledger| ledger.record_invocation(key, &work.fence(), original_input))
            .unwrap();
        let job = Job {
            key,
            plan,
            adapter: None,
            client,
            context,
            limits: Limits::new(),
            live: watch::channel(None).0,
            controls: mpsc::channel(1).1,
            blocker: None,
            execution: None,
            executing: Arc::new(AtomicBool::new(true)),
        };
        let replies = tokio::spawn(async move {
            for _ in 0..2 {
                let (stream, _) = core.accept().await.unwrap();
                let mut stream = BufReader::new(stream);
                let mut request = String::new();
                stream.read_line(&mut request).await.unwrap();
                let mut len = 0;
                loop {
                    let mut line = String::new();
                    stream.read_line(&mut line).await.unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("content-length:") {
                        len = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                stream.read_exact(&mut body).await.unwrap();
                assert!(request.contains(&format!("/deliveries/{delivery_id}/")));
                let response = if request.starts_with("POST ") {
                    assert!(request.contains("/renew "));
                    assert_eq!(
                        serde_json::from_slice::<Value>(&body).unwrap()["claim_generation"],
                        json!(claim)
                    );
                    serde_json::to_string(&DeliveryLease {
                        runtime_account: None,
                        claim_generation: claim,
                        lease_until: valid_until,
                        run_fence: Some(run_fence),
                    })
                    .unwrap()
                } else {
                    assert!(request.contains("/input?"));
                    json!({"kind":"card", "card_id":card_id, "board_id":board_id, "category":"active", "revision":7, "title":"Work only", "description_preview":"", "source":{}, "priority":"none", "labels":[], "prerequisites":[]}).to_string()
                };
                stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{response}", response.len()).as_bytes()).await.unwrap();
            }
        });
        let attention =
            TurnInput::fixture(json!({"kind":"card", "revision":99, "card_id":card_id}));
        let (result, receiver) = oneshot::channel();
        drop(receiver);
        let restarted = time::timeout(
            Duration::from_secs(5),
            job.restart_control(
                adapter.as_ref(),
                &mut work,
                Some("work-thread"),
                original_input,
                Control {
                    turn: attention,
                    confirmations: mpsc::channel(1).0,
                    may_interrupt: true,
                    result,
                },
            ),
        )
        .await
        .unwrap();
        let Steered::Replace(mut invocation, None) = restarted else {
            panic!("the stale attention delta must not stop already-quiescent Work from resuming");
        };
        assert!(matches!(
            time::timeout(Duration::from_secs(5), invocation.events.recv())
                .await
                .unwrap(),
            Some(Event::Finished {
                stop: StopEvidence::Quiescent,
                ..
            })
        ));
        let actual =
            serde_json::from_slice::<Value>(&std::fs::read(cwd.join("launched.json")).unwrap())
                .unwrap();
        assert_eq!(actual["delivery_id"], json!(delivery_id));
        assert_eq!(actual["claim_generation"], json!(claim));
        assert_eq!(actual["run_fence"], json!(run_fence));
        assert_eq!(actual["resume_thread"], "work-thread");
        assert_eq!(actual["input"]["revision"], 7);
        assert!(actual.get("skill_delivery_id").is_none());
        assert_eq!(
            job.context
                .state
                .ledger()
                .unwrap()
                .invocation(key)
                .unwrap()
                .input_id,
            original_input
        );
        replies.await.unwrap();
    }

    #[tokio::test]
    async fn non_personal_followup_never_reaches_personal_mounted_process() {
        let (mut active, mut sent, _finished) = runtime();
        active.personal_skills_mounted = true;
        let turn = TurnInput::fixture(json!({"kind":"card"}));
        assert_eq!(
            send_steer(&active, &turn).await,
            SteerResult::NotIncorporatedNoLateArrival
        );
        assert!(matches!(
            sent.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));

        active.personal_skills_mounted = false;
        let submitted = send_steer(&active, &turn);
        let receive = async {
            let Some(Command::Steer(input, reply)) = sent.recv().await else {
                panic!("expected steer")
            };
            assert_eq!(input.input_id, turn.input_id);
            reply
                .send(SteerResult::Incorporated(input.input_id))
                .unwrap();
        };
        let (result, ()) = tokio::join!(submitted, receive);
        assert_eq!(result, SteerResult::Incorporated(turn.input_id));
    }

    fn runtime() -> (
        ActiveInvocation,
        mpsc::Receiver<Command>,
        mpsc::Sender<Event>,
    ) {
        let (commands, sent) = mpsc::channel(1);
        let (finished, events) = mpsc::channel(1);
        let active = ActiveInvocation {
            personal_skills_mounted: false,
            invocation: InvocationRef { id: Uuid::new_v4() },
            commands,
            events,
        };
        (active, sent, finished)
    }

    #[tokio::test]
    async fn revoked_attention_cannot_touch_work_after_a_slow_work_confirmation() {
        let (mut active, mut sent, _finished) = runtime();
        let (result, caller) = oneshot::channel();
        let (entered, checking) = oneshot::channel();
        let (resume, delayed) = oneshot::channel();
        let confirm = async {
            entered.send(()).unwrap();
            delayed.await.unwrap();
            AuthorityState::Held
        };
        let revoke = async {
            checking.await.unwrap();
            drop(caller); // The attention owner observed revocation while work was confirming.
            resume.send(()).unwrap();
        };
        let (outcome, ()) = tokio::join!(control_work_ready(confirm, &mut active, &result), revoke);
        assert!(matches!(outcome, Err(Steered::Keep)));
        assert!(matches!(
            sent.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn closed_work_confirmation_stops_the_invocation_without_waiting_for_a_tick() {
        let (mut active, mut sent, finished) = runtime();
        let (result, _caller) = oneshot::channel();
        let owned_invocation = async {
            assert!(matches!(sent.recv().await, Some(Command::Stop(None))));
            finished
                .send(Event::Finished {
                    outcome: TurnOutcome::Interrupted,
                    stop: StopEvidence::Quiescent,
                })
                .await
                .unwrap();
        };
        let start = Instant::now();
        let (outcome, ()) = tokio::join!(
            control_work_ready(async { AuthorityState::Closed }, &mut active, &result),
            owned_invocation
        );
        assert!(matches!(
            outcome,
            Err(Steered::Stopped(
                StopEvidence::Quiescent,
                TurnOutcome::Interrupted
            ))
        ));
        assert_eq!(start.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_attention_ignores_an_inflight_confirmation() {
        let (mut result, caller) = oneshot::channel();
        let (confirmations, mut checks) = mpsc::channel(1);
        let cancellation = async {
            let check: oneshot::Sender<Option<i64>> = checks.recv().await.unwrap();
            drop(caller);
            let _ = check.send(Some(7));
        };
        let until = OffsetDateTime::now_utc() + ::time::Duration::minutes(5);
        let (epoch, ()) = tokio::join!(
            confirm_attention(&confirmations, &mut result, until),
            cancellation
        );
        assert_eq!(epoch, None);
    }
}
