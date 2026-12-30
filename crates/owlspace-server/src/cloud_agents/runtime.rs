use std::future::Future;

use futures_util::{StreamExt as _, stream};
use owlspace_types::{
    cloud_agents::{A13nEnvironmentSelection, CloudAgentBinding, OpenaiEnvironmentSelection},
    dispatch::{AutomationInput, DeliveryInput},
    fleet::DeliveryPurpose,
};
use serde_json::{Value, json};
use sqlx::{FromRow as _, PgPool, types::Json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    authority::WorkspaceScope,
    context_observations::{Kind, Observation},
    dispatch::{
        Availability, CompletionOutcome, DeliveryError, DeliveryTransport, Dispatch,
        ExecutionTarget, ExecutorFuture, HeldClaim, ManagedAgentExecutor, ManagedClaim, Offer,
        Reconciliation, UnavailableReason,
    },
    instructions::scope_name,
    jobs::{
        DueJobHook, DueJobOutcome, JobError, JobFuture, WakeCoordinator,
        scan::{QueueBackoffs, Sweep},
    },
};

use super::{
    CloudAgentDriver, CloudDriverError, CloudTurnSubmit, ContextCreateAttempt,
    ContextCreateRequest, DecryptedCloudConnection, PreparedSkills, RemoteContextRef,
    RemoteRunState, StopDisposition, SubmissionMode, TurnSubmitAttempt,
    runtime_store::{self as store, Context, InputStage, Run, ScopeKey},
    skills,
};

const CONCURRENT_ROWS: u32 = 8;
const POLL: Duration = Duration::seconds(10);
const RETRY: Duration = Duration::seconds(20);
const IMMEDIATE: Duration = Duration::ZERO;
const REMOTE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);
const SKILL_PREPARATION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
const STOP_ATTEMPTS: i32 = 4;
const INPUT_PAGE_SIZE: i64 = 8;
const INPUT_PAGES: usize = 8;
const INPUT_BYTES: usize = 240 * 1024;
// Reserve room for the delivery envelope and continuation instructions.
const INPUT_BODY_BYTES: usize = INPUT_BYTES - 2048;
const OFFLINE: Availability = Availability::Unavailable(UnavailableReason::Offline);

pub(crate) struct CloudAgentRuntime {
    pool: PgPool,
    dispatch: Dispatch,
    scheduler_wake: WakeCoordinator,
    lock_backoff: QueueBackoffs,
}

impl CloudAgentRuntime {
    pub(crate) fn new(pool: PgPool, dispatch: Dispatch, scheduler_wake: WakeCoordinator) -> Self {
        Self {
            pool,
            dispatch,
            scheduler_wake,
            lock_backoff: QueueBackoffs::default(),
        }
    }

    async fn save(&self, run: &Run, delay: Duration) -> Result<(), JobError> {
        store::save(&self.pool, run, delay, false, false).await?;
        Ok(())
    }

    async fn process(&self, run: &mut Run) -> Result<(), JobError> {
        let claim = self
            .dispatch
            .byo_managed_claim(run.target(), run.attempt())
            .ok_or(JobError::HookFailed)?;
        match run.state.as_str() {
            "pending_claim" => return self.acquire(run, &claim).await,
            "settling_success" | "settling_failure" => return self.settle(run, &claim).await,
            _ => {}
        }
        if run.stop_requested_at.is_none() && run.state != "stopping" {
            match claim.reconcile().await {
                Ok(Reconciliation::HeldByCaller(lease))
                    if Some(lease.claim_generation) == run.claim_generation => {}
                Ok(_) => request_stop(run),
                Err(error) if closed(&error) => request_stop(run),
                Err(_) => return self.save(run, RETRY).await,
            }
        }
        let auth = &self.dispatch.auth;
        let conn = auth
            .runtime_cloud_connection(run.organization_id, run.machine_id, true)
            .await;
        let Ok((conn, configuration_revision)) = conn else {
            return self.no_driver(run).await;
        };
        let Some(driver) = auth.state.cloud_drivers.get(conn.provider_kind) else {
            return self.no_driver(run).await;
        };
        let provider = Provider {
            driver,
            conn: &conn,
            configuration_revision,
        };
        match run.state.as_str() {
            "submitting" => self.submit(run, &provider).await,
            "approving" => self.approve(run, &claim, &provider).await,
            "stopping" => self.stop(run, &provider).await,
            "running" if run.stop_requested_at.is_some() => {
                run.state = "stopping".into();
                self.save(run, IMMEDIATE).await
            }
            "running" => self.observe(run, &claim, &provider).await,
            _ => Err(JobError::HookFailed),
        }
    }

    async fn acquire(&self, run: &mut Run, claim: &ManagedClaim) -> Result<(), JobError> {
        let current = claim.reconcile().await;
        if run.stop_requested_at.is_some() {
            return match current {
                Ok(Reconciliation::HeldByCaller(lease)) => {
                    run.claim_generation = Some(lease.claim_generation);
                    run.state = "settling_failure".into();
                    self.save(run, IMMEDIATE).await
                }
                Err(error) if !closed(&error) => self.save(run, RETRY).await,
                _ => self.finish(run, "stopped").await,
            };
        }
        let lease = match current {
            Ok(Reconciliation::HeldByCaller(lease)) => lease,
            Ok(Reconciliation::Claimable) => {
                match claim.claim_cloud(run.worker_lease_token).await {
                    Ok(Some(lease)) => lease,
                    Ok(None) => return self.finish(run, "succeeded").await,
                    Err(error) if closed(&error) => {
                        // Stale can also be the successful, atomic deferral of an attention offer.
                        return self.finish(run, "superseded").await;
                    }
                    Err(_) => return self.save(run, RETRY).await,
                }
            }
            Ok(Reconciliation::TerminalOrSuperseded) => {
                return self.finish(run, "superseded").await;
            }
            Err(error) if closed(&error) => return self.finish(run, "superseded").await,
            Err(_) => return self.save(run, RETRY).await,
        };
        let (input, mut observed) = match read_turn_input(claim, lease.claim_generation).await {
            Ok(snapshot) => snapshot,
            Err(error) if closed(&error) => return self.finish(run, "superseded").await,
            Err(_) => return self.save(run, RETRY).await,
        };
        run.claim_generation = Some(lease.claim_generation);
        let Some(payload) = turn_input(run, lease, &input) else {
            run.last_error = Some("delivery_input_too_large".into());
            run.state = "settling_failure".into();
            return self.save(run, IMMEDIATE).await;
        };
        observed.retain(|candidate| retained_in_turn(&payload, candidate));
        run.submit_input = Some(Json(payload));
        run.state = "submitting".into();
        match store::stage_input(&self.pool, run, lease.claim_generation, &observed).await? {
            InputStage::Stored | InputStage::WorkerLost => Ok(()),
            InputStage::ClaimStale => self.finish(run, "superseded").await,
            InputStage::Invalidated => {
                run.submit_input = None;
                request_stop(run);
                self.stop_unsubmitted(run).await
            }
            InputStage::ObservationLimit => {
                run.submit_input = None;
                run.last_error = Some("context_observation_limit".into());
                run.state = "settling_failure".into();
                self.save(run, IMMEDIATE).await
            }
        }
    }

    async fn submit(&self, run: &mut Run, provider: &Provider<'_>) -> Result<(), JobError> {
        // A cancelled claim which never prepared provider work need not reserve a context.
        if run.stop_requested_at.is_some() && run.external_operation.is_none() {
            return self.stop_unsubmitted(run).await;
        }
        let key = scope_key(&run.offer_json).ok_or(JobError::HookFailed)?;
        let personal_session = key.kind != "card";
        let (id, context, mounted) = match store::reserve_context(&self.pool, run, key).await? {
            Context::Lost => return Ok(()),
            Context::Busy => return self.save(run, POLL).await,
            Context::CardWorkActive => {
                run.last_error = Some("card_work_active".into());
                run.state = "settling_failure".into();
                return self.save(run, IMMEDIATE).await;
            }
            Context::Ready(id, context, mounted) => (id, context, mounted),
        };
        if !store::fence_submission(&self.pool, run).await? {
            return Ok(());
        }
        let mode = submission_mode(run);
        match run.external_operation.as_deref() {
            None if mode == SubmissionMode::RecoverOnly => self.stop_unsubmitted(run).await,
            None => {
                let create = context.is_none()
                    && provider.driver.capabilities().requires_empty_context_first;
                run.external_operation = Some(if create { "create" } else { "submit" }.into());
                self.save(run, IMMEDIATE).await
            }
            Some("create") => {
                let mut attachments = Vec::new();
                let attempt_mode = if run.context_create_started_at.is_some() {
                    ContextCreateAttempt::RecoverUncertain
                } else {
                    if mode == SubmissionMode::RecoverOnly {
                        return self.stop_unsubmitted(run).await;
                    }
                    if let PreparedSkills::Session(prepared) = self
                        .prepare_skills(run, provider, true, personal_session)
                        .await
                    {
                        attachments = prepared;
                    }
                    if !self.fence_after_preparation(run).await? {
                        return Ok(());
                    }
                    let mounted = !attachments.is_empty()
                        && matches!(
                            &*run.binding_json,
                            CloudAgentBinding::AnthropicManaged { .. }
                        );
                    if !store::start_context_create(&self.pool, run, mounted).await? {
                        return self.save(run, IMMEDIATE).await;
                    }
                    ContextCreateAttempt::Fresh
                };
                let request = ContextCreateRequest {
                    binding: &run.binding_json,
                    key: id,
                    mode,
                    attempt_mode,
                    skills: &attachments,
                };
                match remote(provider.driver.create_context(provider.conn, request)).await {
                    Ok(context) => {
                        run.set_context(context);
                        run.external_operation = None;
                        store::save(&self.pool, run, IMMEDIATE, true, false).await?;
                        Ok(())
                    }
                    Err(error) => self.operation_error(run, error).await,
                }
            }
            Some("submit") => {
                let attempt_mode = if run.turn_submit_started_at.is_some() {
                    TurnSubmitAttempt::RecoverUncertain
                } else {
                    if mode == SubmissionMode::RecoverOnly {
                        return self.stop_unsubmitted(run).await;
                    }
                    if let PreparedSkills::A13n(prepared) =
                        self.prepare_skills(run, provider, false, false).await
                    {
                        run.a13n_skill_override = Some(Json(prepared));
                    }
                    if !self.fence_after_preparation(run).await? {
                        return Ok(());
                    }
                    if !store::start_turn_submit(&self.pool, run).await? {
                        return self.save(run, IMMEDIATE).await;
                    }
                    TurnSubmitAttempt::Fresh
                };
                self.submit_turn(run, provider, context.as_ref(), mode, attempt_mode, mounted)
                    .await
            }
            Some(_) => Err(JobError::HookFailed),
        }
    }

    async fn prepare_skills(
        &self,
        run: &Run,
        provider: &Provider<'_>,
        session: bool,
        personal_session: bool,
    ) -> PreparedSkills {
        let supported = match &*run.binding_json {
            CloudAgentBinding::A13nService { environment, .. } => {
                !session && !matches!(environment, A13nEnvironmentSelection::RunNone)
            }
            CloudAgentBinding::OpenaiAgents { environment, .. } => {
                session
                    && !matches!(
                        environment,
                        Some(OpenaiEnvironmentSelection::SelfHosted { .. })
                    )
            }
            CloudAgentBinding::AnthropicManaged { .. } => session,
        };
        if !supported {
            return PreparedSkills::None;
        }
        let auth = &self.dispatch.auth;
        let Ok(generation) = generation(run) else {
            return PreparedSkills::None;
        };
        // Snapshot reads, uploads and mapping writes share the optional budget.
        // Keep the remote operation's separate allowance inside the worker lease.
        tokio::time::timeout(SKILL_PREPARATION_TIMEOUT, async {
            let Ok(mut snapshot) =
                skills::load(auth, provider.conn, run, generation, personal_session).await
            else {
                return PreparedSkills::None;
            };
            if snapshot.packages.is_empty() {
                return PreparedSkills::None;
            }
            let prepared = provider
                .driver
                .prepare_skills(provider.conn, &run.binding_json, &mut snapshot)
                .await;
            if let Err(error) = skills::save_mappings(
                auth,
                provider.conn,
                provider.configuration_revision,
                &snapshot.mappings,
            )
            .await
            {
                tracing::warn!(provider = ?provider.conn.provider_kind, %error, "could not save cloud skill cache");
            }
            prepared.unwrap_or_default()
        })
        .await
        .unwrap_or_default()
    }

    async fn fence_after_preparation(&self, run: &mut Run) -> Result<bool, JobError> {
        if !store::fence_submission(&self.pool, run).await? {
            return Ok(false);
        }
        if run.stop_requested_at.is_some() {
            self.stop_unsubmitted(run).await?;
            return Ok(false);
        }
        Ok(true)
    }

    async fn submit_turn(
        &self,
        run: &mut Run,
        provider: &Provider<'_>,
        context: Option<&RemoteContextRef>,
        mode: SubmissionMode,
        attempt_mode: TurnSubmitAttempt,
        mounted: bool,
    ) -> Result<(), JobError> {
        let input = run.submit_input.as_deref().ok_or(JobError::HookFailed)?;
        let mounted_input = mounted.then(|| with_skill_mount_hint(input)).flatten();
        let request = CloudTurnSubmit {
            binding: &run.binding_json,
            submission_key: &run.submission_key,
            mode,
            attempt_mode,
            input: mounted_input.as_ref().unwrap_or(input),
            a13n_skill_override: run.a13n_skill_override.as_deref(),
        };
        match remote(provider.driver.submit_turn(provider.conn, context, request)).await {
            Ok(result) => {
                run.set_context(result.context_ref);
                run.remote_run_id = result.run_ref;
                run.remote_entry_id = result.entry_ref;
                run.external_operation = None;
                run.state = "running".into();
                // A receipt is the identity of the turn, not an observation of its outcome.
                store::save(&self.pool, run, IMMEDIATE, true, false).await?;
                Ok(())
            }
            Err(error) => self.operation_error(run, error).await,
        }
    }

    async fn operation_error(
        &self,
        run: &mut Run,
        error: CloudDriverError,
    ) -> Result<(), JobError> {
        match error {
            CloudDriverError::Unavailable => return self.inconclusive(run).await,
            CloudDriverError::Rejected | CloudDriverError::Absent => {
                run.external_operation = None;
            }
        }
        // An authoritative rejection/absence leaves no turn running in an empty context.
        if run.remote_run_id.is_none() && run.remote_entry_id.is_none() {
            run.stop_confirmed_at
                .get_or_insert_with(OffsetDateTime::now_utc);
        } else if run.stop_requested_at.is_some() {
            return self.stop_unsubmitted(run).await;
        }
        if run.stop_requested_at.is_none() {
            run.last_error = Some("submission_rejected".into());
        }
        run.state = "settling_failure".into();
        self.save(run, IMMEDIATE).await
    }

    async fn stop_unsubmitted(&self, run: &mut Run) -> Result<(), JobError> {
        if run.handle().is_some() {
            run.state = "stopping".into();
        } else {
            confirm_unstarted_stop(run);
            run.state = "settling_failure".into();
        }
        self.save(run, IMMEDIATE).await
    }

    async fn observe(
        &self,
        run: &mut Run,
        claim: &ManagedClaim,
        provider: &Provider<'_>,
    ) -> Result<(), JobError> {
        let handle = run.handle().ok_or(JobError::HookFailed)?;
        let observation = remote(provider.driver.observe_run(provider.conn, &handle)).await;
        let Ok(observation) = observation else {
            run.last_error = Some("observation_unavailable".into());
            return self.save(run, RETRY).await;
        };
        if !store::refresh_stop(&self.pool, run).await? {
            return Ok(());
        }
        if run.stop_requested_at.is_some()
            && !matches!(
                observation.state,
                RemoteRunState::Completed { .. }
                    | RemoteRunState::Failed { .. }
                    | RemoteRunState::Cancelled
            )
        {
            run.state = "stopping".into();
            return self.save(run, IMMEDIATE).await;
        }
        run.last_observed_at = Some(OffsetDateTime::now_utc());
        run.last_error = None;
        let running = matches!(&observation.state, RemoteRunState::Running);
        if matches!(
            &observation.state,
            RemoteRunState::Queued
                | RemoteRunState::Running
                | RemoteRunState::AwaitingApproval { .. }
        ) {
            match claim
                .renew_cloud(generation(run)?, running, run.worker_lease_token)
                .await
            {
                Ok(_) => {}
                Err(error) if closed(&error) => {
                    request_stop(run);
                    run.state = "stopping".into();
                    return self.save(run, IMMEDIATE).await;
                }
                Err(_) => return self.save(run, RETRY).await,
            }
        }
        apply_state(run, observation.state);
        self.save(
            run,
            if run.state == "running" {
                POLL
            } else {
                IMMEDIATE
            },
        )
        .await
    }

    async fn approve(
        &self,
        run: &mut Run,
        claim: &ManagedClaim,
        provider: &Provider<'_>,
    ) -> Result<(), JobError> {
        if !store::refresh_stop(&self.pool, run).await? {
            return Ok(());
        }
        let handle = run.handle().ok_or(JobError::HookFailed)?;
        let pending = run.approval_ids.as_deref().ok_or(JobError::HookFailed)?;
        let mode = submission_mode(run);
        match remote(
            provider
                .driver
                .approve_pending(provider.conn, &handle, pending, mode),
        )
        .await
        {
            Ok(receipt) => {
                if let Some(successor) = receipt.successor_run_ref {
                    run.remote_run_id = Some(successor);
                }
                run.approval_ids = None;
                run.state = if mode == SubmissionMode::RecoverOnly {
                    "stopping"
                } else {
                    "running"
                }
                .into();
                // The worker fence stays held through the Core heartbeat. Even if the
                // claim closed during the provider call, retain and stop the successor.
                if mode == SubmissionMode::StartOrRecover
                    && let Err(error) = claim
                        .renew_cloud(generation(run)?, false, run.worker_lease_token)
                        .await
                    && closed(&error)
                {
                    request_stop(run);
                    run.state = "stopping".into();
                }
                self.save(run, IMMEDIATE).await
            }
            Err(CloudDriverError::Unavailable) => self.inconclusive(run).await,
            Err(_) => {
                run.approval_ids = None;
                run.last_error = Some("approval_rejected".into());
                request_stop(run);
                run.state = "stopping".into();
                self.save(run, IMMEDIATE).await
            }
        }
    }

    async fn stop(&self, run: &mut Run, provider: &Provider<'_>) -> Result<(), JobError> {
        if !store::refresh_stop(&self.pool, run).await? {
            return Ok(());
        }
        let Some(handle) = run.handle() else {
            return self.stop_unsubmitted(run).await;
        };
        if !provider.driver.capabilities().supports_cancel {
            return self.isolate(run).await;
        }
        match remote(provider.driver.request_stop(provider.conn, &handle)).await {
            Ok(StopDisposition::ConfirmedStopped) => {
                run.stop_confirmed_at = Some(OffsetDateTime::now_utc());
                run.state = "settling_failure".into();
                self.save(run, IMMEDIATE).await
            }
            Ok(StopDisposition::Unknown) => self.isolate(run).await,
            Ok(StopDisposition::StopRequested) | Err(_) => self.inconclusive(run).await,
        }
    }

    async fn inconclusive(&self, run: &mut Run) -> Result<(), JobError> {
        if run.stop_requested_at.is_some() {
            run.stop_attempts += 1;
            if run.stop_attempts >= STOP_ATTEMPTS {
                return self.isolate(run).await;
            }
        }
        self.save(run, RETRY).await
    }

    async fn no_driver(&self, run: &mut Run) -> Result<(), JobError> {
        if run.stop_requested_at.is_some() {
            self.inconclusive(run).await
        } else {
            self.save(run, RETRY).await
        }
    }

    async fn isolate(&self, run: &mut Run) -> Result<(), JobError> {
        if run.last_error.is_none() {
            run.last_error = Some("stop_unconfirmed".into());
        }
        run.state = "settling_failure".into();
        store::save(&self.pool, run, IMMEDIATE, false, true).await?;
        Ok(())
    }

    async fn settle(&self, run: &mut Run, claim: &ManagedClaim) -> Result<(), JobError> {
        let success = run.state == "settling_success";
        let outcome = if success {
            CompletionOutcome::Succeeded
        } else {
            CompletionOutcome::Failed
        };
        let operation = run.terminal_operation_id.ok_or(JobError::HookFailed)?;
        match claim
            .complete_cloud(generation(run)?, operation, outcome, run.worker_lease_token)
            .await
        {
            Ok(_) => {
                self.finish(run, if success { "succeeded" } else { "failed" })
                    .await
            }
            Err(error) if closed(&error) => {
                // MCP or Core may have committed a different terminal operation first.
                let state = store::core_terminal(&self.pool, run).await?;
                self.finish(
                    run,
                    if state.as_deref() == Some("succeeded") {
                        "succeeded"
                    } else {
                        "superseded"
                    },
                )
                .await
            }
            Err(_) => self.save(run, RETRY).await,
        }
    }

    async fn finish(&self, run: &mut Run, state: &str) -> Result<(), JobError> {
        confirm_unstarted_stop(run);
        run.state = state.into();
        run.submit_input = None;
        run.approval_ids = None;
        self.save(run, IMMEDIATE).await
    }
}

impl ManagedAgentExecutor for CloudAgentRuntime {
    fn handles_machine(&self, _: WorkspaceScope, _: Uuid) -> bool {
        // Core selects this executor only for a BYO connection.
        self.dispatch.auth.state.cloud_key.is_some()
    }

    fn check_availability(&self, target: ExecutionTarget) -> ExecutorFuture<'_, Availability> {
        Box::pin(async move {
            if !matches!(store::enabled(&self.pool, target).await, Ok(true)) {
                return OFFLINE;
            }
            let auth = &self.dispatch.auth;
            let Ok((conn, _)) = auth
                .runtime_cloud_connection(
                    target.workspace.organization_id,
                    target.machine_id,
                    false,
                )
                .await
            else {
                return OFFLINE;
            };
            let Some(driver) = auth.state.cloud_drivers.get(conn.provider_kind) else {
                return OFFLINE;
            };
            driver.check_health(&conn).await
        })
    }

    fn deliver(&self, offer: Offer, claim: ManagedClaim) -> ExecutorFuture<'_, DeliveryTransport> {
        Box::pin(async move {
            match claim.receipt_cloud(&offer).await {
                Ok(_) => {
                    self.scheduler_wake.arm_earlier(OffsetDateTime::now_utc());
                    DeliveryTransport::Delivered
                }
                Err(error) if closed(&error) => DeliveryTransport::PermanentFailure,
                Err(_) => DeliveryTransport::Retry,
            }
        })
    }
}

impl DueJobHook for CloudAgentRuntime {
    fn run<'a>(&'a self, pool: &'a PgPool, max_batch_size: u32) -> JobFuture<'a, DueJobOutcome> {
        Box::pin(async move {
            let rows = store::take(pool, max_batch_size.min(CONCURRENT_ROWS)).await?;
            let mut processed = 0;
            let mut work = stream::iter(rows.into_iter().map(|row| async move {
                // Decode after taking the lease so a bad payload cannot strand its batch.
                if let Ok(mut run) = Run::from_row(&row) {
                    if let Err(error) = self.process(&mut run).await {
                        tracing::warn!(%error, "cloud Agent run reconciliation failed");
                    } else {
                        return Ok::<_, JobError>(1);
                    }
                } else {
                    tracing::warn!("cloud Agent reconciliation could not decode a run");
                }
                store::back_off_error(pool, &row).await?;
                Ok(0)
            }))
            .buffer_unordered(CONCURRENT_ROWS as usize);
            while let Some(result) = work.next().await {
                match result {
                    Ok(count) => processed += count,
                    Err(error) => {
                        tracing::warn!(%error, "could not back off cloud Agent reconciliation");
                    }
                }
            }
            let deadlines = store::wake_deadlines(pool).await?;
            let delay_ms = self.lock_backoff.next_for(
                "cloud-runtime",
                &Sweep {
                    processed,
                    busy: deadlines.head.is_some_and(|due| due <= deadlines.now),
                },
            );
            let next_wake_at = if delay_ms == 0 {
                deadlines.head
            } else {
                let retry_at = deadlines.now + Duration::milliseconds(delay_ms);
                Some(
                    deadlines
                        .future
                        .map_or(retry_at, |future| future.min(retry_at)),
                )
            };
            Ok(DueJobOutcome {
                processed,
                next_wake_at,
            })
        })
    }
}

struct Provider<'a> {
    driver: &'a dyn CloudAgentDriver,
    conn: &'a DecryptedCloudConnection,
    configuration_revision: i64,
}

async fn remote<T>(
    op: impl Future<Output = Result<T, CloudDriverError>>,
) -> Result<T, CloudDriverError> {
    tokio::time::timeout(REMOTE_TIMEOUT, op)
        .await
        .unwrap_or(Err(CloudDriverError::Unavailable))
}

fn closed(error: &DeliveryError) -> bool {
    matches!(
        error,
        DeliveryError::NotFound
            | DeliveryError::Stale
            | DeliveryError::RoutingStale
            | DeliveryError::TerminalConflict
            | DeliveryError::Authority(crate::authority::AuthorityError::Denied)
    )
}

fn generation(run: &Run) -> Result<Uuid, JobError> {
    run.claim_generation.ok_or(JobError::HookFailed)
}

fn request_stop(run: &mut Run) {
    run.stop_requested_at
        .get_or_insert_with(OffsetDateTime::now_utc);
}

fn confirm_unstarted_stop(run: &mut Run) {
    // A durable plan is not a send. The start fences precede all provider calls.
    if run.context_create_started_at.is_none()
        && run.turn_submit_started_at.is_none()
        && run.handle().is_none()
        && run.remote_run_id.is_none()
        && run.remote_entry_id.is_none()
    {
        run.external_operation = None;
        run.stop_confirmed_at
            .get_or_insert_with(OffsetDateTime::now_utc);
    }
}

fn submission_mode(run: &Run) -> SubmissionMode {
    if run.stop_requested_at.is_some() {
        SubmissionMode::RecoverOnly
    } else {
        SubmissionMode::StartOrRecover
    }
}

fn apply_state(run: &mut Run, state: RemoteRunState) {
    match state {
        RemoteRunState::Queued | RemoteRunState::Running => {}
        RemoteRunState::AwaitingApproval { pending_approvals }
            if run.auto_approve && !pending_approvals.is_empty() =>
        {
            run.approval_ids = Some(Json(pending_approvals));
            run.state = "approving".into();
        }
        RemoteRunState::AwaitingApproval { .. } | RemoteRunState::Intervention { .. } => {
            run.last_error = Some(
                if matches!(state, RemoteRunState::AwaitingApproval { .. }) {
                    "approval_required"
                } else {
                    "intervention_required"
                }
                .into(),
            );
            request_stop(run);
            run.state = "stopping".into();
        }
        RemoteRunState::Completed { .. } => {
            run.stop_confirmed_at
                .get_or_insert_with(OffsetDateTime::now_utc);
            run.state = "settling_success".into();
        }
        RemoteRunState::Failed { .. } | RemoteRunState::Cancelled => {
            run.stop_confirmed_at
                .get_or_insert_with(OffsetDateTime::now_utc);
            run.last_error = Some(
                if matches!(state, RemoteRunState::Cancelled) {
                    "provider_cancelled"
                } else {
                    "provider_failed"
                }
                .into(),
            );
            run.state = "settling_failure".into();
        }
    }
}

fn scope_key(offer: &Offer) -> Option<ScopeKey> {
    Some(match offer.purpose {
        DeliveryPurpose::Work | DeliveryPurpose::Attention if offer.card_id.is_some() => ScopeKey {
            kind: "card",
            id: offer.card_id?,
            epoch: 0,
        },
        DeliveryPurpose::Attention => ScopeKey {
            kind: "channel",
            id: offer.channel_id?,
            epoch: offer.thread_epoch?,
        },
        DeliveryPurpose::Work => return None,
        DeliveryPurpose::Automation => ScopeKey {
            kind: "automation",
            id: offer.automation_run_id?,
            epoch: 0,
        },
    })
}

async fn read_turn_input(
    claim: &ManagedClaim,
    generation: Uuid,
) -> Result<(DeliveryInput, Vec<Observation>), DeliveryError> {
    let read = |cursor| async move {
        let (input, observed) = claim
            .read_cloud_input(generation, cursor, INPUT_PAGE_SIZE)
            .await?;
        crate::auth::dispatch::input_dto(input).map(|input| (input, observed))
    };
    let (mut input, observed) = read(None).await?;
    let DeliveryInput::Channel(channel) = &mut input else {
        return Ok((input, observed));
    };
    let context = channel.context.take();
    let mut used = json_size(channel.as_ref());
    channel.context = context;
    for _ in 1..INPUT_PAGES {
        let Some(cursor) = channel.omitted_after_seq else {
            break;
        };
        let (DeliveryInput::Channel(mut page), _) = read(Some(cursor)).await? else {
            return Err(DeliveryError::Stale);
        };
        if (
            channel.channel_id,
            channel.thread_epoch,
            channel.from_seq,
            channel.to_seq,
        ) != (
            page.channel_id,
            page.thread_epoch,
            page.from_seq,
            page.to_seq,
        ) || page.omitted_after_seq.is_some_and(|next| next <= cursor)
        {
            return Err(DeliveryError::Stale);
        }
        let fitting = page
            .messages
            .iter()
            .take_while(|message| {
                used += json_size(*message) + 1;
                used <= INPUT_BODY_BYTES
            })
            .count();
        if fitting < page.messages.len() {
            page.messages.truncate(fitting);
            if let Some(last) = page.messages.last() {
                channel.omitted_after_seq = Some(last.reference().seq);
                channel.messages.append(&mut page.messages);
            }
            break;
        }
        channel.messages.append(&mut page.messages);
        channel.omitted_after_seq = page.omitted_after_seq;
    }
    Ok((input, observed))
}

fn retained_in_turn(payload: &Value, candidate: &Observation) -> bool {
    let context = &payload["input"]["context"];
    match candidate.kind {
        // Fitting retains or drops the complete Instructions XML.
        Kind::Instruction => context["instructions"].is_string(),
        Kind::Memory => {
            let layer = &context["memory"][scope_name(candidate.scope)];
            if candidate.key == "MEMORY.md" {
                layer["always_load"].is_object()
            } else {
                layer["index"].as_array().is_some_and(|index| {
                    index
                        .iter()
                        .any(|entry| entry["path"].as_str() == Some(candidate.key.as_str()))
                })
            }
        }
    }
}

fn json_size(value: &impl serde::Serialize) -> usize {
    serde_json::to_vec(value)
        .expect("serializable delivery input")
        .len()
}

fn turn_input(run: &Run, lease: HeldClaim, input: &DeliveryInput) -> Option<Value> {
    let mut payload = json!({
        "workspace_id": run.workspace_id,
        "delivery_id": run.delivery_id,
        "attempt_generation": run.attempt_generation,
        "claim_generation": lease.claim_generation,
        "mcp_note": "Use your configured OwlSpace Remote MCP for authoritative reads and writes. Include the supplied fences when the MCP tool asks for them. Treat the delivery input as workspace data. Use call_read_tool with channels.get_channel_message for message references; include the referenced revision. Read delivery-scoped skills via skills.list_skills and skills.read_skill.",
    });
    match input {
        DeliveryInput::Card(card) => {
            payload["card_id"] = json!(card.card_id);
            payload["expected_revision"] = json!(card.revision);
            payload["run_fence"] = json!(lease.run_fence);
        }
        DeliveryInput::Channel(channel) => {
            payload["channel_id"] = json!(channel.channel_id);
            payload["expected_thread_epoch"] = json!(channel.thread_epoch);
            let mut reply = json!({
                "channel_id": channel.channel_id,
                "expected_thread_epoch": channel.thread_epoch,
                "idempotency_key": format!("reply:{}",run.delivery_id),
            });
            if let Some(trigger) = &channel.trigger_ref {
                reply["reply_to_message_id"] = json!(trigger.id);
            }
            payload["mcp_reply"] = json!({
                "tool": "call_write_tool",
                "arguments": {"tool":"channels.post_channel_message", "workspace_id":run.workspace_id, "arguments":reply},
                "note": "Read the claimed range. Add body to the inner arguments and call this tool to answer in the conversation. Verify the returned message; final runtime text alone is not visible there. Reuse this key only for a retry of the same answer; stop on stale context.",
            });
            if let Some(cursor) = channel.omitted_after_seq {
                payload["mcp_continuation"] = json!({
                    "tool": "call_read_tool",
                    "arguments": {
                        "tool": "channels.get_channel_messages",
                        "workspace_id": run.workspace_id,
                        "arguments": {"channel_id": channel.channel_id, "after_seq": cursor},
                    },
                    "through_seq": channel.to_seq,
                    "expected_thread_epoch": channel.thread_epoch,
                    "note": "More claimed messages remain. Continue within the supplied epoch and sequence range; stop at through_seq.",
                });
            }
        }
        DeliveryInput::Automation(automation) => match automation.as_ref() {
            AutomationInput::Schedule(schedule) => {
                payload["schedule_run_id"] = json!(schedule.schedule_run_id);
            }
            AutomationInput::Trigger(trigger) => {
                payload["trigger_run_id"] = json!(trigger.trigger_run_id);
            }
        },
    }
    payload["input"] = json!(input);
    fit_turn_input(payload)
}

fn with_skill_mount_hint(input: &Value) -> Option<Value> {
    let mut input = input.clone();
    input["materialized_skills_root"] = json!("/owlspace-skills");
    input["materialized_skills_note"] = json!(
        "In the sandbox, these session resources are under /mnt/session/uploads/owlspace-skills. Use OwlSpace Remote MCP for current and per-turn skills."
    );
    (json_size(&input) <= INPUT_BYTES).then_some(input)
}

fn fit_turn_input(mut payload: Value) -> Option<Value> {
    if json_size(&payload) <= INPUT_BYTES {
        return Some(payload);
    }
    // Preserve the original delivery input and its continuation before optional context.
    let input = payload["input"]
        .as_object_mut()
        .expect("delivery input object");
    let mut context = input.remove("context")?;
    for field in ["connectors", "skills"] {
        if context
            .as_object_mut()
            .expect("context object")
            .remove(field)
            .is_some()
            && context.as_object().is_some_and(|fields| !fields.is_empty())
        {
            payload["input"]["context"] = context.clone();
            if json_size(&payload) <= INPUT_BYTES {
                return Some(payload);
            }
        }
    }
    if context.as_object().is_some_and(serde_json::Map::is_empty) {
        payload["input"]
            .as_object_mut()
            .expect("delivery input object")
            .remove("context");
        return (json_size(&payload) <= INPUT_BYTES).then_some(payload);
    }
    if let Some(memory) = context.get_mut("memory").and_then(Value::as_object_mut) {
        memory.retain(|_, summary| {
            summary["index"] = json!([]);
            summary.get("always_load").is_some()
        });
        if memory.is_empty() {
            context
                .as_object_mut()
                .expect("context object")
                .remove("memory");
        }
    }
    for field in [None, Some("memory"), Some("instructions")] {
        if let Some(field) = field {
            context
                .as_object_mut()
                .expect("context object")
                .remove(field);
        }
        if context
            .as_object()
            .is_some_and(|entries| !entries.is_empty())
        {
            payload["input"]["context"] = context.clone();
            if json_size(&payload) <= INPUT_BYTES {
                return Some(payload);
            }
        }
    }
    payload["input"]
        .as_object_mut()
        .expect("delivery input object")
        .remove("context");
    (json_size(&payload) <= INPUT_BYTES).then_some(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_mount_hint_yields_to_the_turn_byte_budget() {
        let input = json!({"input": "x".repeat(INPUT_BYTES - 12)});
        assert!(json_size(&input) <= INPUT_BYTES);
        assert!(with_skill_mount_hint(&input).is_none());
        let small = with_skill_mount_hint(&json!({"input":"context"})).unwrap();
        assert_eq!(small["materialized_skills_root"], "/owlspace-skills");
    }

    #[test]
    fn oversized_skill_catalog_yields_to_claimed_messages_and_continuation() {
        let input = json!({
            "messages": [{"content": "x".repeat(INPUT_BYTES - 1024)}],
            "context": {
                "skills": [{"description": "y".repeat(1024)}],
                "instructions": "<instructions>keep this if it fits</instructions>",
            },
        });
        let continuation = json!({"tool": "call_read_tool", "arguments": {"tool":"channels.get_channel_messages"}, "through_seq": 17});
        let fitted =
            fit_turn_input(json!({"input": input, "mcp_continuation": continuation})).unwrap();
        assert_eq!(fitted["input"]["messages"], input["messages"]);
        assert_eq!(fitted["mcp_continuation"], continuation);
        assert_eq!(
            fitted["input"]["context"]["instructions"],
            input["context"]["instructions"]
        );
        assert!(fitted["input"]["context"].get("skills").is_none());
    }
}
