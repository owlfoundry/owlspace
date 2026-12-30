//! Durable, resumable maintenance. The lease owns a slice, not a database connection.

use std::{collections::BTreeMap, future::Future, time::Duration};

use sqlx::{AssertSqlSafe, PgPool};
use time::OffsetDateTime;
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

use crate::{
    authority::{WorkspaceScope, lock_busy, try_lock_workspace},
    events,
    kanban::KanbanError,
};

use super::{DueJobOutcome, JobError, JobRunner, MaintenanceContinuation, maintenance};

pub(super) const WINDOW: Duration = Duration::from_hours(6);
const SLICE: Duration = Duration::from_secs(12);
const LEASE_SECONDS: u32 = 30;
const SAVE_RESERVE: Duration = Duration::from_secs(2);
const BATCH_BUDGET: Duration = Duration::from_secs(5);
const HOOK_BUDGET: Duration = Duration::from_secs(4);
const MIN_BATCH_BUDGET: Duration = Duration::from_millis(1500);
const MIN_SCOPED_BATCH_BUDGET: Duration = Duration::from_secs(4);
const MIN_HOOK_BUDGET: Duration = Duration::from_secs(3);
const STALL_DELAYS: [i64; 5] = [5, 30, 180, 900, 3600];
// Leave room for productive repeats even when each kind needs an initial visit.
const MAX_BATCHES: usize = KINDS.len() + 12;
const VIEWER_POSTING_MASK: i32 = {
    let mut index = 0;
    while !matches!(KINDS[index], Kind::ViewerPostingRateLimit) {
        index += 1;
    }
    1 << index
};
const AUTOMATION_MASK: i32 = {
    let mut index = 0;
    while !matches!(KINDS[index], Kind::Automation) {
        index += 1;
    }
    1 << index
};

const EXTENSIONS_MASK: i32 = {
    let mut index = 0;
    while !matches!(KINDS[index], Kind::Extensions) {
        index += 1;
    }
    1 << index
};

// The mask and position are persisted. Keep populated positions stable.
const KINDS: &[Kind] = &[
    Kind::Rows(
        "Idempotency",
        "idempotency_records",
        "e.expires_at <= $2",
        "e.expires_at",
    ),
    Kind::Rows(
        "CloudWebhookReceipt",
        "cloud_webhook_receipts",
        "e.received_at <= $2 - interval '7 days'",
        "e.received_at",
    ),
    Kind::Rows(
        "Notification",
        "notifications",
        "e.archived_at <= $2 - interval '30 days' AND (e.gate_id IS NULL OR e.resolved_at IS NOT NULL)",
        "e.archived_at, e.id",
    ),
    Kind::Replay,
    Kind::Archive,
    Kind::Observations,
    Kind::Files,
    Kind::Rows(
        "NotificationDelivery",
        "notification_deliveries",
        "e.finished_at <= $2 - interval '30 days'",
        "e.finished_at, e.id",
    ),
    Kind::Sessions(false),
    Kind::Sessions(true),
    Kind::Rows(
        "Enrollment",
        "enrollments",
        "e.expires_at <= $2",
        "e.expires_at",
    ),
    Kind::Rows(
        "AgentConnectCode",
        "agent_connect_codes",
        "e.expires_at <= $2",
        "e.expires_at",
    ),
    Kind::Rows(
        "PasswordReset",
        "password_reset_tokens",
        "e.expires_at <= $2 OR e.consumed_at <= $2",
        "e.expires_at",
    ),
    Kind::Rows("Invite", "invites", "e.expires_at <= $2", "e.expires_at"),
    Kind::Rows(
        "OwlAuthWebhookReceipt",
        "webhook_receipts",
        "e.received_at <= $2 - interval '7 days'",
        "e.received_at",
    ),
    Kind::PatCodes,
    Kind::OAuth,
    Kind::Automation,
    Kind::Extensions,
    Kind::Rows(
        "ConnectorAuthFlow",
        "connector_auth_flows",
        "e.expires_at <= $2",
        "e.expires_at, e.state_hash",
    ),
    Kind::Rows(
        "OAuthGrant",
        "oauth_grants",
        "LEAST(e.revoked_at,e.expires_at) <= $2 - interval '30 days'",
        "LEAST(e.revoked_at,e.expires_at), e.id",
    ),
    Kind::Rows(
        "PersonalAccessToken",
        "personal_access_tokens",
        "LEAST(e.revoked_at,e.expires_at) <= $2 - interval '30 days'",
        "LEAST(e.revoked_at,e.expires_at), e.id",
    ),
    Kind::Rows(
        "CloudDeliveryRun",
        "cloud_delivery_runs",
        "e.state IN ('succeeded','failed','superseded','stopped') AND e.stop_confirmed_at IS NOT NULL
          AND GREATEST(e.updated_at,e.stop_confirmed_at) <= $2 - interval '30 days'
          AND NOT (COALESCE(e.last_error IN ('approval_required','intervention_required'),false) AND EXISTS (
              SELECT 1 FROM deliveries d
              WHERE (d.organization_id,d.workspace_id,d.id,d.attempt_generation,d.claim_generation,d.terminal_operation_id)=
                    (e.organization_id,e.workspace_id,e.delivery_id,e.attempt_generation,e.claim_generation,e.terminal_operation_id)
                AND d.state='failed' AND d.reason='executor_failed'))",
        "GREATEST(e.updated_at,e.stop_confirmed_at), e.delivery_id",
    ),
    Kind::CloudBinding,
    Kind::Delivery,
    Kind::Audit,
    Kind::DeletedWorkspace,
    Kind::ViewerPostingRateLimit,
    Kind::Rows(
        "RuntimeDeviceLogin",
        "runtime_device_logins",
        "e.deadline <= $2 - interval '1 day'",
        "e.deadline, e.id",
    ),
];

#[derive(Clone, Copy)]
enum Kind {
    Rows(&'static str, &'static str, &'static str, &'static str),
    Replay,
    Archive,
    Observations,
    Files,
    Sessions(bool),
    PatCodes,
    OAuth,
    Automation,
    Extensions,
    CloudBinding,
    Delivery,
    Audit,
    DeletedWorkspace,
    ViewerPostingRateLimit,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Rows(name, ..) => name,
            Self::Replay => "Replay",
            Self::Archive => "CardArchive",
            Self::Observations => "ContextObservation",
            Self::Files => "Files",
            Self::Sessions(false) => "SessionExpiry",
            Self::Sessions(true) => "SessionRefreshDeadline",
            Self::PatCodes => "PatExchangeCode",
            Self::OAuth => "OAuth",
            Self::Automation => "AutomationRun",
            Self::Extensions => "Extensions",
            Self::CloudBinding => "CloudContextBinding",
            Self::Delivery => "Delivery",
            Self::Audit => "AuditEvent",
            Self::DeletedWorkspace => "DeletedWorkspace",
            Self::ViewerPostingRateLimit => "ViewerPostingRateLimit",
        }
    }
}

#[derive(Default)]
pub(super) struct Batch {
    pub processed: u64,
    pub more_possible: bool,
    pub blocked: bool,
    pub(super) replay: Option<ReplayCursor>,
    pub(super) oldest_expiry: Option<OffsetDateTime>,
    pub(super) automation: Option<AutomationCursor>,
    pub(super) advanced: bool,
    pub(super) budget_yield: super::BudgetYield,
    pub(super) failure: Option<BatchFailure>,
}

pub(super) enum BatchFailure {
    Timeout,
    Error(JobError),
}

impl Batch {
    pub(super) fn record_error(&mut self, error: JobError) {
        if !matches!(self.failure, Some(BatchFailure::Error(_))) {
            self.failure = Some(BatchFailure::Error(error));
        }
    }

    pub(super) fn record_timeout(&mut self) {
        self.failure.get_or_insert(BatchFailure::Timeout);
    }

    pub(super) fn counted(processed: u64, candidates: u64, limit: u32) -> Self {
        Self {
            processed,
            more_possible: candidates == u64::from(limit),
            blocked: candidates > processed,
            ..Self::default()
        }
    }
}

#[derive(Default, Clone, Copy, sqlx::FromRow)]
pub(super) struct ArchiveCursor {
    #[sqlx(rename = "archive_completed_at")]
    pub(super) completed_at: Option<OffsetDateTime>,
    #[sqlx(rename = "archive_organization_id")]
    pub(super) organization_id: Option<Uuid>,
    #[sqlx(rename = "archive_workspace_id")]
    pub(super) workspace_id: Option<Uuid>,
    #[sqlx(rename = "archive_card_id")]
    pub(super) card_id: Option<Uuid>,
    #[sqlx(rename = "archive_revisit")]
    pub(super) revisit: bool,
}

/// Total order across both terminal run tables, with a durable retry at wrap.
#[derive(Default, Clone, Copy, serde::Deserialize, serde::Serialize)]
pub(super) struct AutomationCursor {
    pub(super) after: Option<(OffsetDateTime, Uuid, Uuid, Uuid, i16)>,
    pub(super) revisit: bool,
}

#[derive(Default, Clone, Copy, serde::Deserialize, serde::Serialize)]
pub(super) struct AuditCursor {
    pub(super) after: Option<Uuid>,
    pub(super) revisit: bool,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct Stall {
    consecutive_stalls: u32,
    retry_at: OffsetDateTime,
}

impl Stall {
    fn after_stall(previous: u32, completed: OffsetDateTime, next_window: OffsetDateTime) -> Self {
        let consecutive_stalls = (previous + 1).min(6);
        let retry_at = STALL_DELAYS
            .get((consecutive_stalls - 1) as usize)
            .map_or(next_window, |&seconds| {
                completed + time::Duration::seconds(seconds)
            });
        Self {
            consecutive_stalls,
            retry_at,
        }
    }
}

// Cursor writes use the same lease fence as the slice state. They are committed at
// a unit boundary, even if the next unit or the HTTP request never finishes.
#[derive(Clone, Copy)]
pub(super) struct Checkpoint<'a> {
    pub(super) pool: &'a PgPool,
    pub(super) lease_token: Uuid,
    deadline: Instant,
}

impl Checkpoint<'_> {
    pub(super) async fn archive(self, cursor: ArchiveCursor) -> Result<(), JobError> {
        save_maintenance_checkpoint(self.deadline,
            sqlx::query("UPDATE maintenance_pass SET archive_completed_at=$2,archive_organization_id=$3,
                    archive_workspace_id=$4,archive_card_id=$5,archive_revisit=$6
                 WHERE singleton AND lease_token=$1 AND lease_until>clock_timestamp() RETURNING singleton")
                .bind(self.lease_token).bind(cursor.completed_at).bind(cursor.organization_id)
                .bind(cursor.workspace_id).bind(cursor.card_id).bind(cursor.revisit).fetch_one(self.pool),
        ).await
    }

    pub(super) async fn audit(self, cursor: AuditCursor) -> Result<(), JobError> {
        save_maintenance_checkpoint(self.deadline,
            sqlx::query("UPDATE maintenance_pass SET audit_cursor=$2
                 WHERE singleton AND lease_token=$1 AND lease_until>clock_timestamp() RETURNING singleton")
                .bind(self.lease_token).bind(sqlx::types::Json(cursor)).fetch_one(self.pool),
        ).await
    }
}

pub(crate) async fn save_maintenance_checkpoint<T>(
    deadline: Instant,
    write: impl Future<Output = sqlx::Result<T>>,
) -> Result<(), JobError> {
    // Classify a timed-out cursor write before the outer batch cancels.
    timeout_at(deadline - Duration::from_millis(100), write)
        .await
        .map_err(|_| JobError::MaintenanceCheckpointTimeout)?
        .map_err(JobError::MaintenanceCheckpoint)?;
    Ok(())
}

/// Start a bounded unit only if it also leaves time to commit its cursor.
pub(crate) fn maintenance_unit_deadline(deadline: Instant) -> Option<Instant> {
    let now = Instant::now();
    let budget = deadline
        .saturating_duration_since(now)
        .saturating_sub(Duration::from_millis(500));
    (budget >= Duration::from_millis(700)).then_some(now + budget)
}

#[derive(Clone, Copy, Default, sqlx::FromRow)]
pub(super) struct ReplayCursor {
    #[sqlx(rename = "replay_organization_id")]
    organization_id: Option<Uuid>,
    #[sqlx(rename = "replay_workspace_id")]
    workspace_id: Option<Uuid>,
    #[sqlx(rename = "replay_progress")]
    progress: bool,
}

#[derive(sqlx::FromRow)]
struct Pass {
    cutoff_at: OffsetDateTime,
    next_start_at: OffsetDateTime,
    kind_stalls: sqlx::types::Json<BTreeMap<usize, Stall>>,
    extension_stalls: sqlx::types::Json<BTreeMap<i32, u32>>,
    next_kind: i16,
    remaining_kinds: i32,
    next_extension: i32,
    extension_retries: sqlx::types::Json<BTreeMap<i32, OffsetDateTime>>,
    lease_token: Uuid,
    #[sqlx(flatten)]
    replay: ReplayCursor,
    audit_cursor: sqlx::types::Json<AuditCursor>,
    #[sqlx(flatten)]
    archive: ArchiveCursor,
    automation_cursor: sqlx::types::Json<AutomationCursor>,
}

fn kind_is_pending(mask: i32, index: usize) -> bool {
    index < KINDS.len() && mask & (1 << index) != 0
}

impl Pass {
    fn discard_inactive_retries(&mut self, hooks: usize) -> bool {
        let counts = (
            self.kind_stalls.len(),
            self.extension_retries.len(),
            self.extension_stalls.len(),
        );
        let remaining = self.remaining_kinds;
        self.kind_stalls
            .retain(|&index, _| kind_is_pending(remaining, index));
        let keep_hook = |&index: &i32| {
            remaining & EXTENSIONS_MASK != 0 && (index.cast_unsigned() as usize) < hooks
        };
        self.extension_retries.retain(|index, _| keep_hook(index));
        self.extension_stalls.retain(|index, _| keep_hook(index));
        counts
            != (
                self.kind_stalls.len(),
                self.extension_retries.len(),
                self.extension_stalls.len(),
            )
    }

    fn extension_due(&self, hooks: usize) -> Option<i32> {
        let index = self.next_extension.cast_unsigned() as usize;
        if index < hooks {
            return Some(self.next_extension);
        }
        let now = OffsetDateTime::now_utc();
        self.extension_retries
            .iter()
            .filter(|&(_, &at)| at <= now)
            .min_by_key(|&(_, at)| at)
            .map(|(&index, _)| index)
    }

    fn runnable(&self, hooks: usize) -> i32 {
        let now = OffsetDateTime::now_utc();
        let mut mask = self.remaining_kinds;
        for (&index, stall) in self.kind_stalls.iter() {
            if kind_is_pending(mask, index) && stall.retry_at > now {
                mask &= !(1 << index);
            }
        }
        // Let the extension phase clear itself when all indexed hooks are gone.
        if self.extension_due(hooks).is_none() && !self.extension_retries.is_empty() {
            mask &= !EXTENSIONS_MASK;
        }
        mask
    }

    fn ready_at(&self, hooks: usize) -> OffsetDateTime {
        if self.remaining_kinds == 0 || self.runnable(hooks) != 0 {
            return OffsetDateTime::now_utc();
        }
        self.kind_stalls
            .iter()
            .filter(|&(&index, _)| kind_is_pending(self.remaining_kinds, index))
            .map(|(_, stall)| stall.retry_at)
            .chain(
                self.extension_retries
                    .values()
                    .copied()
                    .filter(|_| self.remaining_kinds & EXTENSIONS_MASK != 0),
            )
            .min()
            .unwrap_or(self.next_start_at)
            .min(self.next_start_at)
    }

    async fn claim(
        pool: &PgPool,
        start_window: Option<Duration>,
        viewer_posting_limits: bool,
    ) -> sqlx::Result<Option<Self>> {
        let seconds = start_window.map_or(0.0, |window| window.as_secs_f64());
        let mut mask: i32 = (1 << KINDS.len()) - 1;
        if !viewer_posting_limits {
            mask &= !VIEWER_POSTING_MASK;
        }
        // The first trigger sets the cadence. Ticks may roll an open pass across
        // a boundary after its old lease ends, but cannot open an idle pass.
        // Keep an unfinished Automation scan's place across windows. Its next lap
        // will revisit the prefix with the renewed cutoff.
        sqlx::query_as(
        "WITH eligible AS (
            SELECT (next_start_at <= statement_timestamp()) AS new_window,
                   COALESCE(NULLIF($1::double precision,0),window_seconds) AS stride
            FROM maintenance_pass WHERE singleton AND (lease_until IS NULL OR lease_until <= statement_timestamp())
              AND ((($1 > 0 OR cutoff_at IS NOT NULL) AND next_start_at <= statement_timestamp())
                   OR (cutoff_at IS NOT NULL AND ready_at <= statement_timestamp()))
            FOR UPDATE
         ) UPDATE maintenance_pass SET
            cutoff_at=CASE WHEN new_window THEN statement_timestamp() ELSE cutoff_at END,
            next_start_at=CASE WHEN new_window
                THEN date_bin(stride*interval '1 second',statement_timestamp(),TIMESTAMPTZ 'epoch')+stride*interval '1 second'
                ELSE next_start_at END,
            window_seconds=CASE WHEN new_window THEN stride ELSE window_seconds END,
            remaining_kinds=CASE WHEN new_window THEN $2 ELSE remaining_kinds & $2 END,
            next_kind=CASE WHEN new_window THEN 0 ELSE next_kind END,
            next_extension=CASE WHEN new_window THEN 0 ELSE next_extension END,
            extension_retries=CASE WHEN new_window THEN '{}'::jsonb ELSE extension_retries END,
            kind_stalls=CASE WHEN new_window THEN '{}'::jsonb ELSE kind_stalls END,
            extension_stalls=CASE WHEN new_window THEN '{}'::jsonb ELSE extension_stalls END,
            replay_organization_id=CASE WHEN NOT new_window THEN replay_organization_id END,
            replay_workspace_id=CASE WHEN NOT new_window THEN replay_workspace_id END,
            replay_progress=NOT new_window AND replay_progress,
            audit_cursor=CASE WHEN new_window THEN '{\"after\":null,\"revisit\":false}'::jsonb ELSE audit_cursor END,
            archive_completed_at=CASE WHEN NOT new_window THEN archive_completed_at END,
            archive_organization_id=CASE WHEN NOT new_window THEN archive_organization_id END,
            archive_workspace_id=CASE WHEN NOT new_window THEN archive_workspace_id END,
            archive_card_id=CASE WHEN NOT new_window THEN archive_card_id END,
            archive_revisit=NOT new_window AND archive_revisit,
            automation_cursor=CASE
                WHEN NOT new_window THEN automation_cursor
                WHEN automation_cursor->'after' <> 'null'::jsonb
                    THEN jsonb_set(automation_cursor,'{revisit}','true'::jsonb)
                ELSE '{\"after\":null,\"revisit\":false}'::jsonb END,
            lease_token=gen_random_uuid(),lease_until=statement_timestamp()+$3*interval '1 second'
         FROM eligible WHERE singleton
         RETURNING cutoff_at,next_start_at,next_kind,remaining_kinds,next_extension,extension_retries,
            kind_stalls,extension_stalls,lease_token,replay_organization_id,replay_workspace_id,replay_progress,
            archive_completed_at,archive_organization_id,archive_workspace_id,archive_card_id,archive_revisit,automation_cursor,audit_cursor",
    ).bind(seconds).bind(mask).bind(f64::from(LEASE_SECONDS)).fetch_optional(pool).await
    }

    async fn save(&self, pool: &PgPool) -> Result<(), JobError> {
        sqlx::query(
            "UPDATE maintenance_pass SET next_kind=$2,remaining_kinds=$3,
                replay_organization_id=$4,replay_workspace_id=$5,
                next_extension=$6,automation_cursor=$7,extension_retries=$8,kind_stalls=$9,extension_stalls=$10,replay_progress=$11
             WHERE singleton AND lease_token=$1 AND lease_until>clock_timestamp() RETURNING singleton",
        )
        .bind(self.lease_token).bind(self.next_kind).bind(self.remaining_kinds)
        .bind(self.replay.organization_id).bind(self.replay.workspace_id)
        .bind(self.next_extension).bind(self.automation_cursor).bind(&self.extension_retries)
        .bind(&self.kind_stalls).bind(&self.extension_stalls).bind(self.replay.progress)
        .fetch_one(pool).await.map_err(JobError::MaintenanceCheckpoint)?;
        Ok(())
    }

    async fn release(
        &self,
        pool: &PgPool,
        ready_at: OffsetDateTime,
    ) -> Result<Option<OffsetDateTime>, JobError> {
        sqlx::query_scalar(
            "UPDATE maintenance_pass SET
            cutoff_at=CASE WHEN remaining_kinds<>0 THEN cutoff_at END,
            next_kind=CASE WHEN remaining_kinds=0 THEN 0 ELSE next_kind END,
            next_extension=CASE WHEN remaining_kinds=0 THEN 0 ELSE next_extension END,
            replay_organization_id=CASE WHEN remaining_kinds<>0 THEN replay_organization_id END,
            replay_workspace_id=CASE WHEN remaining_kinds<>0 THEN replay_workspace_id END,
            replay_progress=remaining_kinds<>0 AND replay_progress,
            ready_at=$2,lease_token=NULL,lease_until=NULL
         WHERE singleton AND lease_token=$1 AND lease_until>clock_timestamp()
         RETURNING CASE WHEN cutoff_at IS NOT NULL THEN ready_at END",
        )
        .bind(self.lease_token)
        .bind(ready_at)
        .fetch_one(pool)
        .await
        .map_err(JobError::MaintenanceCheckpoint)
    }
}

/// An ordinary tick only resumes an open pass. The maintenance trigger opens a new window.
/// Bound the whole operation, including pool contention and external hooks. If the future
/// is dropped before yielding the lease, its expiry is the recovery deadline.
pub(super) async fn run(
    jobs: &JobRunner,
    batch_limit: u32,
    start_window: Option<Duration>,
) -> Result<DueJobOutcome, JobError> {
    let deadline = Instant::now() + SLICE;
    let (result, committed) = super::collect_committed_wake(timeout_at(
        deadline,
        Box::pin(slice(jobs, batch_limit, start_window, deadline)),
    ))
    .await;
    let mut outcome = match result {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(error)) => return Err(error.with_maintenance_wake(committed)),
        Err(_) => return Err(JobError::MaintenanceTimeout.with_maintenance_wake(committed)),
    };
    if let Some(wake) = committed {
        outcome.arm_earlier(wake);
    }
    Ok(outcome)
}

#[expect(
    clippy::too_many_lines,
    reason = "keep lease and round-robin checkpoint transitions in one loop"
)]
async fn slice(
    jobs: &JobRunner,
    batch_limit: u32,
    start_window: Option<Duration>,
    deadline: Instant,
) -> Result<DueJobOutcome, JobError> {
    let pool = &jobs.pool;
    let Some(mut pass) = Pass::claim(
        pool,
        start_window,
        jobs.dispatch()
            .auth
            .state
            .viewer_posting_rate_limit
            .is_some(),
    )
    .await?
    else {
        return Ok(DueJobOutcome {
            next_wake_at: next_wake(pool).await?,
            ..DueJobOutcome::default()
        });
    };

    let hooks = jobs.maintenance_hooks.len();
    // The effective mask can shrink after a rolling replacement or configuration change.
    if pass.discard_inactive_retries(hooks) {
        pass.save(pool).await?;
    }

    let mut outcome = DueJobOutcome::default();
    let mut failure = None;
    let mut yielded_kinds = 0;
    for _ in 0..MAX_BATCHES {
        let runnable = pass.runnable(hooks) & !yielded_kinds;
        if runnable == 0 {
            break;
        }
        let index = (0..KINDS.len())
            .map(|offset| (usize::from(pass.next_kind.cast_unsigned()) + offset) % KINDS.len())
            .find(|index| runnable & (1 << index) != 0)
            .expect("non-empty maintenance mask");
        let kind = KINDS[index];
        let (budget, minimum) = match kind {
            Kind::Extensions => (HOOK_BUDGET, MIN_HOOK_BUDGET),
            Kind::Archive | Kind::Audit | Kind::Files => (BATCH_BUDGET, MIN_SCOPED_BATCH_BUDGET),
            _ => (BATCH_BUDGET, MIN_BATCH_BUDGET),
        };
        let now = Instant::now();
        let batch_deadline = (now + budget).min(deadline - SAVE_RESERVE);
        if batch_deadline.saturating_duration_since(now) < minimum {
            break;
        }
        let result = if matches!(kind, Kind::Extensions) {
            Ok(Ok(extension_batch(
                jobs,
                &mut pass,
                batch_limit,
                batch_deadline,
            )
            .await))
        } else {
            timeout_at(
                batch_deadline,
                Box::pin(run_batch(
                    jobs,
                    &mut pass,
                    kind,
                    batch_limit,
                    batch_deadline,
                )),
            )
            .await
        };
        let mut batch = match result {
            Ok(Ok(batch)) => batch,
            Ok(Err(
                error @ (JobError::MaintenanceCheckpoint(_)
                | JobError::MaintenanceCheckpointTimeout),
            )) => {
                return Err(error.with_maintenance_wake(outcome.next_wake_at));
            }
            Ok(Err(error)) => Batch {
                blocked: true,
                failure: Some(BatchFailure::Error(error)),
                ..Batch::default()
            },
            Err(_) => {
                tracing::warn!(
                    maintenance_kind = kind.name(),
                    "maintenance batch timed out"
                );
                Batch {
                    blocked: true,
                    failure: Some(BatchFailure::Timeout),
                    ..Batch::default()
                }
            }
        };
        let failed = batch.failure.is_some();
        let budget_yield = batch.budget_yield == super::BudgetYield::Unattempted;
        if let Some(BatchFailure::Error(error)) = batch.failure.take() {
            tracing::warn!(maintenance_kind = kind.name(), %error, "maintenance batch failed");
            failure.get_or_insert(error);
        }
        if batch.processed != 0 {
            outcome.processed = outcome.processed.saturating_add(batch.processed);
            match kind {
                // Files reports successful reconciliations even on partial failure.
                Kind::Files => (),
                Kind::Archive => tracing::info!(
                    maintenance_cards_archived_total = batch.processed,
                    "card archive maintenance batch committed"
                ),
                Kind::Extensions => tracing::info!(
                    maintenance_extension_processed_total = batch.processed,
                    "extension maintenance batch committed"
                ),
                _ => tracing::info!(
                    maintenance_kind = kind.name(),
                    maintenance_rows_pruned_total = batch.processed,
                    "maintenance batch committed"
                ),
            }
            if matches!(kind, Kind::Sessions(_) | Kind::Extensions) {
                // These phases can enqueue independent due work. Don't drain it in this slice.
                outcome.arm_earlier(OffsetDateTime::now_utc());
            }
        }
        if let Some(expiry) = batch.oldest_expiry {
            tracing::info!(
                maintenance_kind = kind.name(),
                maintenance_oldest_expired_seconds = (OffsetDateTime::now_utc() - expiry)
                    .as_seconds_f64()
                    .max(0.0),
                "maintenance batch expiration lag"
            );
        }
        if !batch.more_possible && !batch.blocked {
            pass.remaining_kinds &= !(1 << index);
            pass.kind_stalls.remove(&index);
            if matches!(kind, Kind::Replay) {
                // A completed replay scan can have unpinned a run behind Automation's cursor.
                pass.remaining_kinds |= AUTOMATION_MASK;
                pass.automation_cursor.revisit |= pass.automation_cursor.after.is_some();
            }
        } else if !matches!(kind, Kind::Extensions) {
            let progressing = batch.more_possible && (batch.processed > 0 || batch.advanced);
            if failed || (!progressing && !budget_yield) {
                let prior = pass
                    .kind_stalls
                    .get(&index)
                    .map_or(0, |stall| stall.consecutive_stalls);
                let stall =
                    Stall::after_stall(prior, OffsetDateTime::now_utc(), pass.next_start_at);
                tracing::warn!(maintenance_kind = kind.name(), consecutive_stalls = stall.consecutive_stalls,
                    retry_at = %stall.retry_at, "maintenance kind deferred");
                pass.kind_stalls.insert(index, stall);
            }
            // A healthy intermediate page says nothing about blocked rows at the end
            // of a revisited scan. Clear the stall history only when the kind completes.
        }
        if budget_yield {
            yielded_kinds |= 1 << index;
        }
        if let Some(cursor) = batch.automation {
            pass.automation_cursor = sqlx::types::Json(cursor);
        }
        if let Some(replay) = batch.replay {
            pass.replay = replay;
        }
        pass.next_kind =
            i16::try_from((index + 1) % KINDS.len()).expect("maintenance kinds fit smallint");
        pass.save(pool)
            .await
            .map_err(|error| error.with_maintenance_wake(outcome.next_wake_at))?;
    }

    let wake = pass
        .release(pool, pass.ready_at(hooks))
        .await
        .map_err(|error| error.with_maintenance_wake(outcome.next_wake_at))?;
    if let Some(wake) = wake {
        outcome.arm_earlier(wake);
    }
    if let Some(error) = failure {
        return Err(error.with_maintenance_wake(outcome.next_wake_at));
    }
    Ok(outcome)
}

async fn next_wake(pool: &PgPool) -> sqlx::Result<Option<OffsetDateTime>> {
    sqlx::query_scalar("SELECT GREATEST(LEAST(ready_at,next_start_at),lease_until) FROM maintenance_pass WHERE singleton AND cutoff_at IS NOT NULL")
        .fetch_optional(pool).await
}

async fn run_batch(
    jobs: &JobRunner,
    pass: &mut Pass,
    kind: Kind,
    limit: u32,
    deadline: Instant,
) -> Result<Batch, JobError> {
    let pool = &jobs.pool;
    let cutoff = pass.cutoff_at;
    let checkpoint = Checkpoint {
        pool,
        lease_token: pass.lease_token,
        deadline,
    };
    let batch = match kind {
        Kind::Rows(_, table, condition, order) => {
            prune_rows(pool, cutoff, limit, table, condition, order).await?
        }
        Kind::DeletedWorkspace => super::workspace_cleanup::purge(pool, cutoff, limit).await?,
        Kind::ViewerPostingRateLimit => {
            prune_rows(
                pool,
                cutoff,
                limit,
                "viewer_posting_rate_limits",
                "e.hour_start <= $2 - interval '1 hour'",
                "e.hour_start",
            )
            .await?
        }
        Kind::CloudBinding => maintenance::prune_cloud_bindings(pool, cutoff, limit).await?,
        Kind::Delivery => maintenance::prune_deliveries(pool, cutoff, limit.min(100)).await?,
        Kind::Audit => {
            maintenance::prune_audit(
                checkpoint,
                &jobs.authority,
                cutoff,
                limit,
                &mut pass.audit_cursor.0,
                deadline,
            )
            .await?
        }
        Kind::Replay => replay(pool, pass, limit.min(500)).await?,
        Kind::Observations => prune_observations(pool, cutoff, limit.min(500)).await?,
        Kind::Archive => {
            maintenance::archive_terminal(
                checkpoint,
                &jobs.authority,
                cutoff,
                limit.min(75),
                &mut pass.archive,
                deadline,
            )
            .await?
        }
        Kind::Sessions(refresh) => {
            maintenance::prune_sessions(pool, jobs, cutoff, limit.min(50), refresh).await?
        }
        Kind::PatCodes => maintenance::prune_pat_codes(pool, cutoff, limit).await?,
        Kind::OAuth => maintenance::prune_oauth(pool, cutoff, limit).await?,
        Kind::Automation => {
            maintenance::prune_automation(
                pool,
                &jobs.authority,
                cutoff,
                limit.min(50),
                pass.automation_cursor.0,
                deadline - Duration::from_millis(100),
            )
            .await?
        }
        Kind::Files => match &jobs.files {
            Some(files) => {
                maintenance::files(files, cutoff, limit.min(20), deadline, pass.lease_token).await?
            }
            None => Batch::default(),
        },
        Kind::Extensions => unreachable!("extension attempts own their timeout and retry"),
    };
    Ok(batch)
}

async fn extension_batch(
    jobs: &JobRunner,
    pass: &mut Pass,
    limit: u32,
    deadline: Instant,
) -> Batch {
    let len = jobs.maintenance_hooks.len();
    let Some(index) = pass.extension_due(len) else {
        return Batch::default();
    };
    let hook = &jobs.maintenance_hooks[index.cast_unsigned() as usize];
    let result = timeout_at(deadline, hook.run(&jobs.pool, limit.min(100))).await;
    let completed = OffsetDateTime::now_utc();
    let mut processed = 0;
    let mut complete = false;
    let mut requested_retry = None;
    match result {
        Ok(Ok(result)) => {
            processed = result.processed;
            match result.continuation {
                MaintenanceContinuation::Complete => complete = true,
                MaintenanceContinuation::More => (),
                MaintenanceContinuation::RetryAt(at) => requested_retry = Some(at),
            }
        }
        Ok(Err(error)) => tracing::warn!(hook_index = index, %error, "maintenance hook failed"),
        Err(_) => tracing::warn!(hook_index = index, "maintenance hook timed out"),
    }
    let retry_at = if complete || processed > 0 {
        pass.extension_stalls.remove(&index);
        (!complete).then(|| requested_retry.unwrap_or(completed).max(completed))
    } else {
        let prior = pass.extension_stalls.get(&index).copied().unwrap_or(0);
        let stall = Stall::after_stall(prior, completed, pass.next_start_at);
        pass.extension_stalls
            .insert(index, stall.consecutive_stalls);
        let retry_at = requested_retry.map_or(stall.retry_at, |at| at.max(stall.retry_at));
        tracing::warn!(hook_index = index, consecutive_stalls = stall.consecutive_stalls, %retry_at, "maintenance hook deferred");
        Some(retry_at)
    };
    if index == pass.next_extension {
        pass.next_extension += 1;
    }
    if let Some(at) = retry_at {
        pass.extension_retries.insert(index, at);
    } else {
        pass.extension_retries.remove(&index);
    }
    Batch {
        processed,
        more_possible: (pass.next_extension.cast_unsigned() as usize) < len
            || !pass.extension_retries.is_empty(),
        ..Batch::default()
    }
}

// Bound scanned candidates separately from locks acquired: a locked final row is not
// evidence that this retention kind is empty. ctid stays local to this one statement.
async fn prune_rows(
    pool: &PgPool,
    cutoff: OffsetDateTime,
    limit: u32,
    table: &str,
    condition: &str,
    order: &str,
) -> sqlx::Result<Batch> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL lock_timeout = '35ms'")
        .execute(&mut *tx)
        .await?;
    let rows = sqlx::query_as::<_, (i64, i64, Option<OffsetDateTime>)>(AssertSqlSafe(format!(
        "WITH candidates AS MATERIALIZED (
            SELECT e.ctid AS tid,{age} AS age FROM {table} e WHERE {condition} ORDER BY {order} LIMIT $1
         ), locked AS (
            SELECT e.ctid AS tid FROM candidates c JOIN {table} e ON e.ctid=c.tid
            WHERE {condition} FOR UPDATE OF e SKIP LOCKED
         ), removed AS (
            DELETE FROM {table} e USING locked l WHERE e.ctid=l.tid RETURNING 1
         ) SELECT count(*),(SELECT count(*) FROM removed),min(age) FROM candidates",
        age = match table {
            "cloud_webhook_receipts" | "webhook_receipts" => "e.received_at + interval '7 days'",
            "notifications" => "e.archived_at + interval '30 days'",
            "viewer_posting_rate_limits" => "e.hour_start + interval '1 hour'",
            "notification_deliveries" => "e.finished_at + interval '30 days'",
            "password_reset_tokens" => "least(e.expires_at, e.consumed_at)",
            "oauth_grants" | "personal_access_tokens" => "LEAST(e.revoked_at,e.expires_at) + interval '30 days'",
            "cloud_delivery_runs" => "GREATEST(e.updated_at,e.stop_confirmed_at) + interval '30 days'",
            _ => order.split(',').next().expect("retention time column"),
        },
    ))).bind(i64::from(limit)).bind(cutoff).fetch_one(&mut *tx).await;
    let (candidates, processed, oldest) = match rows {
        Ok(rows) => rows,
        Err(error) if lock_busy(&error) => {
            return Ok(Batch {
                blocked: true,
                ..Batch::default()
            });
        }
        Err(error) => return Err(error),
    };
    tx.commit().await?;
    Ok(Batch {
        oldest_expiry: oldest,
        ..Batch::counted(processed.cast_unsigned(), candidates.cast_unsigned(), limit)
    })
}

async fn prune_observations(
    pool: &PgPool,
    cutoff: OffsetDateTime,
    limit: u32,
) -> sqlx::Result<Batch> {
    let (candidates, processed, oldest): (i64, i64, Option<OffsetDateTime>) = sqlx::query_as(
        "WITH candidates AS MATERIALIZED (
           SELECT o.ctid AS tid,o.organization_id,o.workspace_id,o.delivery_id,o.updated_at
           FROM delivery_context_observations o JOIN deliveries d
             ON (d.organization_id,d.workspace_id,d.id)=(o.organization_id,o.workspace_id,o.delivery_id)
           WHERE o.updated_at <= $2 - interval '24 hours'
             AND (d.state IN ('succeeded','failed','superseded')
                  OR (d.claim_generation IS NOT NULL AND d.claim_generation<>o.claim_generation))
           ORDER BY o.updated_at,o.organization_id,o.workspace_id,o.delivery_id,o.claim_generation,o.ctid
           LIMIT $1
         ), keys AS (
           SELECT DISTINCT organization_id,workspace_id,delivery_id FROM candidates
         ), locked AS MATERIALIZED (
           SELECT d.organization_id,d.workspace_id,d.id,d.state,d.claim_generation
           FROM keys k JOIN deliveries d
             ON (d.organization_id,d.workspace_id,d.id)=(k.organization_id,k.workspace_id,k.delivery_id)
           ORDER BY d.organization_id,d.workspace_id,d.id FOR UPDATE OF d SKIP LOCKED
         ), removed AS (
           DELETE FROM delivery_context_observations o USING candidates c,locked d
           WHERE o.ctid=c.tid AND (c.organization_id,c.workspace_id,c.delivery_id)=(d.organization_id,d.workspace_id,d.id)
             AND o.updated_at <= $2 - interval '24 hours'
             AND (d.state IN ('succeeded','failed','superseded')
                  OR (d.claim_generation IS NOT NULL AND d.claim_generation<>o.claim_generation))
           RETURNING 1
         ) SELECT count(*),(SELECT count(*) FROM removed),min(updated_at + interval '24 hours') FROM candidates",
    ).bind(i64::from(limit)).bind(cutoff).fetch_one(pool).await?;
    Ok(Batch {
        oldest_expiry: oldest,
        ..Batch::counted(processed.cast_unsigned(), candidates.cast_unsigned(), limit)
    })
}

async fn replay(pool: &PgPool, pass: &Pass, limit: u32) -> Result<Batch, JobError> {
    let mut tx = pool.begin().await?;
    // Start at the cursor with a keyset seek. Only consult the beginning on wrap.
    let selected: Option<(Uuid, Uuid, OffsetDateTime, bool)> = sqlx::query_as(
        "WITH eligible AS NOT MATERIALIZED (
           SELECT h.organization_id,h.workspace_id,e.expires_at FROM workspace_event_heads h
           JOIN workspace_events e ON (e.organization_id,e.workspace_id,e.seq)
                =(h.organization_id,h.workspace_id,h.pruned_before_seq+1)
           WHERE e.expires_at <= $1 AND NOT EXISTS (
               SELECT 1 FROM trigger_runs r WHERE (r.organization_id,r.workspace_id,r.live_event_id)
                   =(e.organization_id,e.workspace_id,e.event_id))
         ) (SELECT *,false AS wrapped FROM eligible WHERE $2::uuid IS NULL OR (organization_id,workspace_id)>($2,$3)
             ORDER BY organization_id,workspace_id LIMIT 1)
         UNION ALL
           (SELECT *,true AS wrapped FROM eligible WHERE (organization_id,workspace_id)<=($2,$3)
             ORDER BY organization_id,workspace_id LIMIT 1)
         LIMIT 1",
    )
    .bind(pass.cutoff_at)
    .bind(pass.replay.organization_id)
    .bind(pass.replay.workspace_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((organization_id, workspace_id, oldest, wrapped)) = selected else {
        return Ok(Batch {
            replay: Some(ReplayCursor::default()),
            ..Batch::default()
        });
    };
    if wrapped {
        return Ok(Batch {
            replay: Some(ReplayCursor::default()),
            more_possible: true,
            blocked: !pass.replay.progress,
            advanced: pass.replay.progress,
            ..Batch::default()
        });
    }
    let scope = WorkspaceScope {
        organization_id,
        workspace_id,
    };
    let cursor = ReplayCursor {
        organization_id: Some(organization_id),
        workspace_id: Some(workspace_id),
        progress: pass.replay.progress,
    };
    if !try_lock_workspace(&mut tx, scope)
        .await
        .map_err(KanbanError::from)?
    {
        tx.rollback().await?;
        return Ok(Batch {
            blocked: true,
            more_possible: true,
            replay: Some(cursor),
            advanced: true,
            ..Batch::default()
        });
    }
    sqlx::query("SET LOCAL lock_timeout = '100ms'")
        .execute(&mut *tx)
        .await?;
    let count = match events::prune_prefix(&mut tx, scope, pass.cutoff_at, i64::from(limit)).await {
        Ok(count) => count,
        Err(error) if lock_busy(&error) => {
            tx.rollback().await?;
            return Ok(Batch {
                blocked: true,
                more_possible: true,
                replay: Some(cursor),
                advanced: true,
                ..Batch::default()
            });
        }
        Err(error) => return Err(error.into()),
    };
    tx.commit().await?;
    Ok(Batch {
        processed: count,
        more_possible: true,
        blocked: count == 0,
        replay: Some(ReplayCursor {
            progress: count > 0 || cursor.progress,
            ..cursor
        }),
        advanced: true,
        oldest_expiry: Some(oldest),
        ..Batch::default()
    })
}
