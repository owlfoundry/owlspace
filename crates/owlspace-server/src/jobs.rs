//! Shared Core job execution for in-process and externally triggered sweeps.

mod carriers;
mod maintenance;
mod routes;
mod wake;

use std::{future::Future, pin::Pin, sync::Arc, time::Instant};

use sqlx::PgPool;
use thiserror::Error;
use time::{Duration, OffsetDateTime};

use crate::{
    auth::AuthService,
    authority::{Authority, WorkspaceScope},
    files::SpaceFiles,
    kanban::KanbanError,
    notifications::runner::{self as notifications, TICK_CLAIM_BUDGET},
};
pub(crate) use carriers::{Attempt as GatewayAttempt, GatewayClient, LOCAL_GATEWAY_URL};
use owlspace_types::BrowserWsHint;

pub(crate) use routes::{is_bearer_token, job_routes, private_routes};
pub use wake::{NEXT_WAKE_AT_HEADER, Scheduler, WakeCoordinator, record_next_wake_at};
pub(crate) use wake::{collect_committed_wake, publish_next_wake_at, record_committed_wake};

const DEFAULT_BATCH_SIZE: u32 = 100;
const MAX_BATCH_SIZE: u32 = 1_000;
const RETRY_DELAY: Duration = Duration::seconds(30);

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

    fn arm_earlier(&mut self, deadline: OffsetDateTime) {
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
    /// No usable key is available for a webhook signing secret.
    #[error(
        "OWLSPACE_WEBHOOK_ENCRYPTION_KEY is missing or cannot decrypt stored outbound webhooks"
    )]
    WebhookEncryption,
    /// The hook could not complete work for a non-database reason.
    #[error("job hook failed")]
    HookFailed,
}

/// A bounded job hook result borrowing its hook and the existing runtime pool.
pub type JobFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, JobError>> + Send + 'a>>;

/// Time-sensitive extension work. Claim bounded batches in short transactions (using
/// `FOR UPDATE SKIP LOCKED`), commit before external I/O, and return the earliest remaining deadline.
pub trait DueJobHook: Send + Sync + 'static {
    /// Run this consumer with the shared Core pool, outside Core-held transactions.
    fn run<'a>(&'a self, pool: &'a PgPool, max_batch_size: u32) -> JobFuture<'a, DueJobOutcome>;
}

/// Bounded low-frequency extension maintenance.
pub trait MaintenanceHook: Send + Sync + 'static {
    /// Run this maintenance hook with the shared Core pool, outside Core-held transactions.
    fn run<'a>(&'a self, pool: &'a PgPool, max_batch_size: u32) -> JobFuture<'a, u64>;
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
                .invalidate_account(
                    &self.pool,
                    scope,
                    account,
                    BrowserWsHint {
                        scope: topic.into(),
                        seq: None,
                    },
                )
                .await?),
            None => Ok(0),
        }
    }

    pub(crate) async fn push_presence_hint(
        &self,
        scope: WorkspaceScope,
    ) -> Result<(), crate::auth::AuthError> {
        if let Some(gateway) = &self.carrier_gateway {
            let carriers = self
                .dispatch
                .auth
                .authorized_browser_carriers(scope, None)
                .await?
                .into_iter()
                .map(|row| (row.gateway_url, row.principal_id, row.connection_epoch))
                .collect();
            gateway
                .send_browser(
                    scope,
                    carriers,
                    BrowserWsHint {
                        scope: "workspace".into(),
                        seq: None,
                    },
                )
                .await;
        }
        Ok(())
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
        let claim_deadline = Instant::now() + TICK_CLAIM_BUDGET;
        let batch = batch_size(max_batch_size)?;
        let mut outcome = if let Some(gateway) = &self.carrier_gateway {
            carriers::run(&self.pool, gateway, self, batch).await?
        } else {
            DueJobOutcome::default()
        };
        outcome.merge(self.fire_and_drain_until(batch, claim_deadline).await?);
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
        for (hook_index, hook) in self.due_hooks.iter().enumerate() {
            match hook.run(&self.pool, batch).await {
                Ok(result) => outcome.merge(result),
                Err(error) => {
                    tracing::warn!(hook_index, %error, "due job hook failed");
                    outcome.arm_earlier(OffsetDateTime::now_utc() + RETRY_DELAY);
                }
            }
        }
        Ok(outcome)
    }

    pub(crate) async fn fire_and_drain(&self, batch: u32) -> Result<DueJobOutcome, JobError> {
        self.fire_and_drain_until(batch, Instant::now() + TICK_CLAIM_BUDGET)
            .await
    }

    async fn fire_and_drain_until(
        &self,
        batch: u32,
        claim_deadline: Instant,
    ) -> Result<DueJobOutcome, JobError> {
        let automation = crate::automation::runner::run_due(self, &self.pool, batch).await?;
        let mut outcome = crate::dispatch::run(
            &self.dispatch,
            &self.pool,
            self.carrier_gateway.as_ref(),
            batch,
        )
        .await?;
        outcome.merge(automation.outcome(&self.pool).await?);
        outcome.merge(
            notifications::run_due(
                &self.pool,
                &self.dispatch.auth,
                self.push.as_ref(),
                self.webhook.as_ref(),
                batch,
                || Instant::now() < claim_deadline,
            )
            .await?,
        );
        Ok(outcome)
    }

    /// Prune one bounded batch per Core retention rule, run extension maintenance, then sweep due work.
    /// Failing maintenance hooks wait for the next maintenance pass and do not stop the sweep.
    ///
    /// # Errors
    /// Rejects zero batch size or a Core database failure. Earlier batches may have committed.
    pub async fn run_maintenance(
        &self,
        max_batch_size: Option<u32>,
    ) -> Result<DueJobRun, JobError> {
        let batch = batch_size(max_batch_size)?;
        let mut processed = maintenance::backfill_general(&self.pool).await?;
        processed = processed
            .saturating_add(maintenance::prune_notification_deliveries(&self.pool, batch).await?);
        processed = processed
            .saturating_add(maintenance::prune(&self.pool, self, &self.authority, batch).await?);
        processed = processed.saturating_add(
            maintenance::archive_terminal(&self.pool, &self.authority, batch).await?,
        );
        if let Some(files) = &self.files {
            processed = processed.saturating_add(maintenance::files(files).await);
        }
        for (hook_index, hook) in self.maintenance_hooks.iter().enumerate() {
            match hook.run(&self.pool, batch).await {
                Ok(count) => processed = processed.saturating_add(count),
                Err(error) => tracing::warn!(hook_index, %error, "maintenance hook failed"),
            }
        }
        let mut outcome = self.run_due_jobs(Some(batch)).await?;
        outcome.processed = outcome.processed.saturating_add(processed);
        Ok(outcome)
    }
}

fn batch_size(requested: Option<u32>) -> Result<u32, JobError> {
    match requested {
        Some(0) => Err(JobError::InvalidBatchSize),
        limit => Ok(limit.unwrap_or(DEFAULT_BATCH_SIZE).min(MAX_BATCH_SIZE)),
    }
}
