//! Shared Core job execution for in-process and externally triggered sweeps.

mod carriers;
mod device_logins;
mod maintenance;
mod pass;
mod routes;
pub(crate) mod scan;
mod wake;
mod workspace_cleanup;

use std::{future::Future, pin::Pin, sync::Arc, time::Duration as WallDuration};

use sqlx::PgPool;
use thiserror::Error;
use time::{Duration, OffsetDateTime};
use tokio::time::{Instant, timeout_at};

use crate::{
    auth::AuthService,
    authority::{Authority, WorkspaceScope},
    files::SpaceFiles,
    kanban::KanbanError,
    notifications::runner::{self as notifications, TICK_CLAIM_BUDGET},
};
pub(crate) use carriers::{
    Attempt as GatewayAttempt, GatewayClient, LOCAL_GATEWAY_URL, push_account_kicks,
};
use owlspace_types::BrowserWsHint;

pub(crate) use pass::{maintenance_unit_deadline, save_maintenance_checkpoint};
pub(crate) use routes::{is_bearer_token, job_routes, private_routes};
pub use wake::{
    NEXT_WAKE_AT_HEADER, Scheduler, WakeCoordinator, record_committed_wake, record_next_wake_at,
};
pub(crate) use wake::{collect_committed_wake, publish_next_wake_at};

const DEFAULT_BATCH_SIZE: u32 = 100;
const MAX_BATCH_SIZE: u32 = 1_000;
const RETRY_DELAY: Duration = Duration::seconds(30);
const TICK_BUDGET: WallDuration = WallDuration::from_secs(30);
const CARRIER_RESERVE: WallDuration = WallDuration::from_secs(22);
const NOTIFICATION_RESERVE: WallDuration = WallDuration::from_secs(18);

/// A maintenance batch can yield without attempting its next unit of work.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum BudgetYield {
    #[default]
    None,
    Unattempted,
}

/// A UTC wake deadline and the number of items processed in this pass.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DueJobOutcome {
    /// Durable work processed by this consumer.
    pub processed: u64,
    /// Earliest remaining deadline, including work due immediately.
    pub next_wake_at: Option<OffsetDateTime>,
}

impl DueJobOutcome {
    fn merge(&mut self, other: Self) {
        self.processed = self.processed.saturating_add(other.processed);
        if let Some(deadline) = other.next_wake_at {
            self.arm_earlier(deadline);
        }
    }

    pub(crate) fn arm_earlier(&mut self, deadline: OffsetDateTime) {
        self.next_wake_at = Some(
            self.next_wake_at
                .map_or(deadline, |current| current.min(deadline)),
        );
    }
}

/// Aggregated outcome of one due or maintenance pass.
pub type DueJobRun = DueJobOutcome;

/// Job failures. The display messages are safe to log; database details stay in the error source.
#[derive(Debug, Error)]
pub enum JobError {
    /// A batch limit must be positive.
    #[error("max_batch_size must be positive")]
    InvalidBatchSize,
    /// Core or hook storage failed.
    #[error("job database operation failed")]
    Database(#[from] sqlx::Error),
    /// Terminal Card auto-archive failed.
    #[error("terminal Card auto-archive failed")]
    AutoArchive(#[from] KanbanError),
    /// An automation firing failed to persist.
    #[error("automation job operation failed")]
    Automation(#[from] crate::automation::AutomationError),
    /// A delivery operation failed.
    #[error("delivery job operation failed")]
    Delivery(#[from] crate::dispatch::DeliveryError),
    /// A bounded file accounting pass reconciled some Workspaces and failed others.
    #[error("file accounting maintenance reconciled {processed} workspaces; {failed} failed")]
    FileMaintenance {
        /// Workspaces reconciled successfully.
        processed: u64,
        /// Workspaces that failed reconciliation.
        failed: u64,
        /// Deadline for another maintenance slice or a due consumer.
        next_wake_at: Option<OffsetDateTime>,
    },
    /// A maintenance lease or its durable checkpoint could not be verified.
    #[error("maintenance checkpoint failed")]
    MaintenanceCheckpoint(#[source] sqlx::Error),
    /// The checkpoint deadline elapsed before the cursor write could be verified.
    #[error("maintenance checkpoint timed out")]
    MaintenanceCheckpointTimeout,
    /// Core could not finish the slice's lease and storage work in its budget.
    #[error("maintenance slice exceeded its budget")]
    MaintenanceTimeout,
    /// A job operation failed after observing or committing a maintenance deadline.
    #[error("job operation failed")]
    MaintenanceSlice {
        /// Original failure.
        #[source]
        source: Box<JobError>,
        /// Earliest observed or committed deadline.
        next_wake_at: OffsetDateTime,
    },
    /// No usable key is available for a webhook signing secret.
    #[error(
        "OWLSPACE_WEBHOOK_ENCRYPTION_KEY is missing or cannot decrypt stored outbound webhooks"
    )]
    WebhookEncryption,
    /// The hook could not complete work for a non-database reason.
    #[error("job hook failed")]
    HookFailed,
}

impl JobError {
    fn maintenance_wake(&self) -> Option<OffsetDateTime> {
        match self {
            Self::FileMaintenance { next_wake_at, .. } => *next_wake_at,
            Self::MaintenanceSlice { next_wake_at, .. } => Some(*next_wake_at),
            _ => None,
        }
    }

    pub(crate) fn with_maintenance_wake(mut self, wake: Option<OffsetDateTime>) -> Self {
        let Some(wake) = wake else { return self };
        let earliest = self.maintenance_wake().map_or(wake, |old| old.min(wake));
        match &mut self {
            Self::FileMaintenance { next_wake_at, .. } => *next_wake_at = Some(earliest),
            Self::MaintenanceSlice { next_wake_at, .. } => *next_wake_at = earliest,
            _ => {
                return Self::MaintenanceSlice {
                    source: Box::new(self),
                    next_wake_at: earliest,
                };
            }
        }
        self
    }
}

/// A bounded job hook result borrowing its hook and the existing runtime pool.
pub type JobFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, JobError>> + Send + 'a>>;

/// Time-sensitive extension work. Claim bounded batches in short transactions (using
/// `FOR UPDATE SKIP LOCKED`), commit before external I/O, and return the earliest remaining deadline.
pub trait DueJobHook: Send + Sync + 'static {
    /// Run this consumer with the shared Core pool, outside Core-held transactions.
    fn run<'a>(&'a self, pool: &'a PgPool, max_batch_size: u32) -> JobFuture<'a, DueJobOutcome>;
}

/// Result of one committed maintenance batch.
#[derive(Default)]
pub struct MaintenanceHookResult {
    pub processed: u64,
    pub continuation: MaintenanceContinuation,
}

/// Whether the current maintenance window has more work for this hook.
#[derive(Default)]
pub enum MaintenanceContinuation {
    #[default]
    Complete,
    More,
    RetryAt(OffsetDateTime),
}

/// Bounded low-frequency extension maintenance.
pub trait MaintenanceHook: Send + Sync + 'static {
    /// Run this maintenance hook with the shared Core pool, outside Core-held transactions.
    fn run<'a>(
        &'a self,
        pool: &'a PgPool,
        max_batch_size: u32,
    ) -> JobFuture<'a, MaintenanceHookResult>;
}

/// Execute shared job passes with the Core pool and registered extensions.
#[derive(Clone)]
pub struct JobRunner {
    pool: PgPool,
    authority: Authority,
    carrier_gateway: Option<GatewayClient>,
    files: Option<SpaceFiles>,
    push: Option<crate::notifications::runner::PushRunner>,
    webhook: Option<crate::notifications::runner::WebhookRunner>,
    dispatch: crate::dispatch::Dispatch,
    queue_backoffs: Arc<scan::QueueBackoffs>,
    due_hooks: Arc<[Arc<dyn DueJobHook>]>,
    maintenance_hooks: Arc<[Arc<dyn MaintenanceHook>]>,
}

impl JobRunner {
    pub(crate) fn new(
        pool: PgPool,
        dispatch: crate::dispatch::Dispatch,
        carrier_gateway: Option<GatewayClient>,
        due_hooks: Vec<Arc<dyn DueJobHook>>,
        maintenance_hooks: Vec<Arc<dyn MaintenanceHook>>,
    ) -> Self {
        Self {
            pool,
            authority: dispatch.auth.authority().clone(),
            dispatch,
            carrier_gateway,
            queue_backoffs: Arc::default(),
            files: None,
            push: None,
            webhook: None,
            due_hooks: due_hooks.into(),
            maintenance_hooks: maintenance_hooks.into(),
        }
    }

    pub(crate) fn with_files(mut self, files: Option<SpaceFiles>) -> Self {
        self.files = files;
        self
    }

    pub(crate) fn with_notifications(
        mut self,
        push: Option<crate::notifications::runner::PushRunner>,
        webhook: Option<crate::notifications::runner::WebhookRunner>,
    ) -> Self {
        self.push = push;
        self.webhook = webhook;
        self
    }

    /// Core dispatch service for adapters sharing the same authorization rules.
    #[must_use]
    pub fn dispatch(&self) -> &crate::dispatch::Dispatch {
        &self.dispatch
    }

    pub(crate) fn drain_worker(&self) -> crate::dispatch::DrainWorker {
        crate::dispatch::DrainWorker {
            jobs: self.clone(),
            wake: self.dispatch.wake.clone(),
        }
    }

    /// Send best-effort invalidation hints after commit to already authorized recipients.
    /// The calling feature selects recipient IDs with its own live ACL, including for private Channels.
    /// Returns the number of Gateway routes that delivered to at least one socket.
    ///
    /// # Errors
    /// Returns an error if the Core cannot read carrier routing records.
    pub async fn push_browser_hint(
        &self,
        scope: WorkspaceScope,
        member_ids: Vec<String>,
        hint: BrowserWsHint,
    ) -> Result<usize, JobError> {
        match &self.carrier_gateway {
            Some(gateway) => Ok(gateway
                .invalidate(&self.pool, scope, member_ids, hint)
                .await?),
            None => Ok(0),
        }
    }

    pub(crate) async fn push_inbox_hint(
        &self,
        scope: WorkspaceScope,
        account: uuid::Uuid,
    ) -> Result<usize, JobError> {
        self.push_account_hint(scope, account, "inbox").await
    }

    pub(crate) async fn push_account_hint(
        &self,
        scope: WorkspaceScope,
        account: uuid::Uuid,
        topic: &str,
    ) -> Result<usize, JobError> {
        match &self.carrier_gateway {
            Some(gateway) => Ok(gateway
                .invalidate_accounts(
                    &self.pool,
                    scope,
                    &[account],
                    BrowserWsHint {
                        scope: topic.into(),
                        seq: None,
                    },
                )
                .await?),
            None => Ok(0),
        }
    }

    pub(crate) fn auth(&self) -> &AuthService {
        &self.dispatch.auth
    }

    pub(crate) async fn push_channel_hints(
        &self,
        auth: &AuthService,
        scope: WorkspaceScope,
        channel: uuid::Uuid,
        inbox: &[uuid::Uuid],
    ) -> Result<(), crate::auth::AuthError> {
        if let Some(gateway) = &self.carrier_gateway {
            gateway
                .invalidate_channel(auth, scope, channel, inbox)
                .await?;
        }
        Ok(())
    }

    /// Run one bounded batch per due consumer. Payload GC shares one I/O deadline per pass.
    /// Failing hooks contribute a retry deadline and
    /// do not stop other consumers. A limit above the maximum is capped.
    ///
    /// # Errors
    /// Rejects zero batch size or a failure in a Core due consumer.
    pub async fn run_due_jobs(&self, max_batch_size: Option<u32>) -> Result<DueJobRun, JobError> {
        let batch = batch_size(max_batch_size)?;
        let (due, maintenance) = tokio::join!(
            self.run_due(batch),
            crate::presence::with_request_jobs(
                self.clone(),
                pass::run(
                    self,
                    max_batch_size.unwrap_or(MAX_BATCH_SIZE).min(MAX_BATCH_SIZE),
                    None
                ),
            ),
        );
        merge_results([due, maintenance])
    }

    async fn run_due(&self, batch: u32) -> Result<DueJobRun, JobError> {
        let deadline = Instant::now() + TICK_BUDGET;
        let carrier_deadline = deadline - CARRIER_RESERVE;
        let mut carriers = Box::pin(async {
            if let Some(gateway) = &self.carrier_gateway {
                carriers::run(&self.pool, gateway, self, batch, carrier_deadline).await
            } else {
                Ok(DueJobOutcome::default())
            }
        });
        let carrier_result = timeout_at(carrier_deadline, &mut carriers).await.ok();
        // Give Core delivery first access to the tick, then admit independent
        // work without cancelling an in-flight provider attempt or its settlement.
        let mut core = Box::pin(self.drain_core(batch, deadline - NOTIFICATION_RESERVE));
        let core_result = timeout_at(deadline - NOTIFICATION_RESERVE, &mut core)
            .await
            .ok();
        let core_deferred = core_result.is_none();
        let (carriers, core, notifications, hooks, files, device_logins) = tokio::join!(
            async {
                match carrier_result {
                    Some(result) => result,
                    None => carriers.await,
                }
            },
            async {
                match core_result {
                    Some(result) => result,
                    None => core.await,
                }
            },
            self.drain_notifications(batch, deadline - TICK_CLAIM_BUDGET),
            self.run_due_hooks(batch),
            self.run_file_jobs(batch),
            device_logins::expire(&self.pool, batch),
        );
        let revisit = DueJobOutcome {
            // A late producer may have committed after a downstream consumer read its deadline.
            next_wake_at: core_deferred.then(OffsetDateTime::now_utc),
            ..DueJobOutcome::default()
        };
        merge_results([
            carriers.map_err(Into::into),
            core,
            notifications,
            Ok(hooks),
            Ok(files),
            device_logins.map_err(Into::into),
            Ok(revisit),
        ])
    }

    async fn run_file_jobs(&self, batch: u32) -> DueJobOutcome {
        let mut outcome = DueJobOutcome::default();
        if let Some(files) = &self.files {
            match files.run_file_jobs(batch).await {
                Ok(result) => outcome.merge(DueJobOutcome {
                    processed: result.processed,
                    next_wake_at: result.next_wake_at,
                }),
                Err(error) => {
                    tracing::warn!(%error, "file job pass failed");
                    outcome.arm_earlier(OffsetDateTime::now_utc() + RETRY_DELAY);
                }
            }
        }
        outcome
    }

    async fn run_due_hooks(&self, batch: u32) -> DueJobOutcome {
        let mut outcome = DueJobOutcome::default();
        for (hook_index, hook) in self.due_hooks.iter().enumerate() {
            match hook.run(&self.pool, batch).await {
                Ok(result) => outcome.merge(result),
                Err(error) => {
                    tracing::warn!(hook_index, %error, "due job hook failed");
                    outcome.arm_earlier(OffsetDateTime::now_utc() + RETRY_DELAY);
                }
            }
        }
        outcome
    }

    pub(crate) async fn fire_and_drain(&self, batch: u32) -> Result<DueJobOutcome, JobError> {
        let deadline = Instant::now() + TICK_CLAIM_BUDGET;
        let core = Box::pin(self.drain_core(batch, deadline)).await;
        let notifications = self.drain_notifications(batch, deadline).await;
        merge_results([core, notifications])
    }

    async fn drain_core(&self, batch: u32, deadline: Instant) -> Result<DueJobOutcome, JobError> {
        let automation = crate::automation::runner::run_due(self, &self.pool, batch, deadline);
        tokio::pin!(automation);
        let automation_result = timeout_at(deadline - WallDuration::from_secs(2), &mut automation)
            .await
            .ok();
        let automation_deferred = automation_result.is_none();
        let (automation, dispatch) = tokio::join!(
            async {
                match automation_result {
                    Some(result) => result,
                    None => automation.await,
                }
            },
            crate::presence::with_request_jobs(
                self.clone(),
                crate::dispatch::run(
                    &self.dispatch,
                    &self.pool,
                    self.carrier_gateway.as_ref(),
                    batch,
                    deadline,
                    &self.queue_backoffs,
                ),
            ),
        );
        let automation = match automation {
            Ok(run) => run
                .outcome(&self.pool, &self.queue_backoffs)
                .await
                .map_err(Into::into),
            Err(error) => Err(error.into()),
        };
        let revisit = DueJobOutcome {
            next_wake_at: automation_deferred.then(OffsetDateTime::now_utc),
            ..DueJobOutcome::default()
        };
        merge_results([dispatch.map_err(Into::into), automation, Ok(revisit)])
    }

    async fn drain_notifications(
        &self,
        batch: u32,
        claim_deadline: Instant,
    ) -> Result<DueJobOutcome, JobError> {
        notifications::run_due(
            &self.pool,
            &self.dispatch.auth,
            self.push.as_ref(),
            self.webhook.as_ref(),
            batch,
            || Instant::now() < claim_deadline,
        )
        .await
    }

    /// Start or resume a bounded maintenance slice. Ordinary due ticks resume open passes.
    /// A completed pass remains idle until the next maintenance window.
    ///
    /// # Errors
    /// Rejects zero batch size or a Core database failure. Earlier batches may have committed.
    pub async fn run_maintenance(
        &self,
        max_batch_size: Option<u32>,
    ) -> Result<DueJobRun, JobError> {
        let batch = batch_size(Some(max_batch_size.unwrap_or(MAX_BATCH_SIZE)))?;
        self.maintenance_slice(batch, pass::WINDOW).await
    }

    async fn maintenance_slice(
        &self,
        batch: u32,
        window: WallDuration,
    ) -> Result<DueJobRun, JobError> {
        crate::presence::with_request_jobs(self.clone(), pass::run(self, batch, Some(window))).await
    }
}

fn merge_results<const N: usize>(
    results: [Result<DueJobOutcome, JobError>; N],
) -> Result<DueJobOutcome, JobError> {
    let mut outcome = DueJobOutcome::default();
    let mut failure = None;
    for result in results {
        match result {
            Ok(result) => outcome.merge(result),
            Err(error) => {
                if let Some(wake) = error.maintenance_wake() {
                    outcome.arm_earlier(wake);
                }
                failure.get_or_insert(error);
            }
        }
    }
    failure.map_or(Ok(outcome), |error| {
        Err(error.with_maintenance_wake(outcome.next_wake_at))
    })
}

fn batch_size(requested: Option<u32>) -> Result<u32, JobError> {
    match requested {
        Some(0) => Err(JobError::InvalidBatchSize),
        limit => Ok(limit.unwrap_or(DEFAULT_BATCH_SIZE).min(MAX_BATCH_SIZE)),
    }
}
