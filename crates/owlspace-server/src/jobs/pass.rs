//! Durable, resumable maintenance. The lease owns a slice, not a database connection.

use std::{collections::BTreeMap, time::Duration};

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
    pub(super) cursor: Option<(Uuid, Uuid)>,
    pub(super) oldest_expiry: Option<OffsetDateTime>,
    pub(super) automation: Option<AutomationCursor>,
    pub(super) archive: Option<ArchiveCursor>,
    pub(super) extension: Option<(i32, Option<OffsetDateTime>)>,
    pub(super) audit: Option<AuditCursor>,
}

impl Batch {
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

#[derive(sqlx::FromRow)]
struct Pass {
    cutoff_at: OffsetDateTime,
    next_kind: i16,
    remaining_kinds: i32,
    next_extension: i32,
    extension_retries: sqlx::types::Json<BTreeMap<i32, OffsetDateTime>>,
    lease_token: Uuid,
    replay_organization_id: Option<Uuid>,
    replay_workspace_id: Option<Uuid>,
    audit_cursor: sqlx::types::Json<AuditCursor>,
    #[sqlx(flatten)]
    archive: ArchiveCursor,
    automation_cursor: sqlx::types::Json<AutomationCursor>,
}

impl Pass {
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
        // Let the extension phase clear itself when all indexed hooks are gone.
        if self.extension_due(hooks).is_none() && !self.extension_retries.is_empty() {
            self.remaining_kinds & !EXTENSIONS_MASK
        } else {
            self.remaining_kinds
        }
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
            replay_organization_id=CASE WHEN NOT new_window THEN replay_organization_id END,
            replay_workspace_id=CASE WHEN NOT new_window THEN replay_workspace_id END,
            audit_cursor=CASE WHEN new_window THEN '{\"after\":null,\"revisit\":false}'::jsonb ELSE audit_cursor END,
            archive_completed_at=CASE WHEN NOT new_window THEN archive_completed_at END,
            archive_organization_id=CASE WHEN NOT new_window THEN archive_organization_id END,
            archive_workspace_id=CASE WHEN NOT new_window THEN archive_workspace_id END,
            archive_card_id=CASE WHEN NOT new_window THEN archive_card_id END,
            archive_revisit=NOT new_window AND archive_revisit,
            automation_cursor=CASE WHEN new_window THEN '{\"after\":null,\"revisit\":false}'::jsonb ELSE automation_cursor END,
            lease_token=gen_random_uuid(),lease_until=statement_timestamp()+$3*interval '1 second'
         FROM eligible WHERE singleton
         RETURNING cutoff_at,next_kind,remaining_kinds,next_extension,extension_retries,lease_token,replay_organization_id,replay_workspace_id,
            archive_completed_at,archive_organization_id,archive_workspace_id,archive_card_id,archive_revisit,automation_cursor,audit_cursor",
    ).bind(seconds).bind(mask).bind(f64::from(LEASE_SECONDS)).fetch_optional(pool).await
    }

    async fn save(&self, pool: &PgPool) -> sqlx::Result<bool> {
        Ok(sqlx::query(
            "UPDATE maintenance_pass SET next_kind=$2,remaining_kinds=$3,
                replay_organization_id=$4,replay_workspace_id=$5,
                archive_completed_at=$6,archive_organization_id=$7,archive_workspace_id=$8,
                archive_card_id=$9,archive_revisit=$10,next_extension=$11,automation_cursor=$12,audit_cursor=$13,extension_retries=$14
             WHERE singleton AND lease_token=$1 AND lease_until>clock_timestamp()",
        )
        .bind(self.lease_token)
        .bind(self.next_kind)
        .bind(self.remaining_kinds)
        .bind(self.replay_organization_id)
        .bind(self.replay_workspace_id)
        .bind(self.archive.completed_at)
        .bind(self.archive.organization_id)
        .bind(self.archive.workspace_id)
        .bind(self.archive.card_id)
        .bind(self.archive.revisit)
        .bind(self.next_extension)
        .bind(self.automation_cursor)
        .bind(self.audit_cursor)
        .bind(&self.extension_retries)
        .execute(pool)
        .await?
        .rows_affected()
            == 1)
    }

    async fn release(
        &self,
        pool: &PgPool,
        delay: i32,
        extension_wake: Option<OffsetDateTime>,
    ) -> sqlx::Result<Option<OffsetDateTime>> {
        Ok(sqlx::query_scalar(
            "UPDATE maintenance_pass SET
            cutoff_at=CASE WHEN remaining_kinds<>0 THEN cutoff_at END,
            next_kind=CASE WHEN remaining_kinds=0 THEN 0 ELSE next_kind END,
            next_extension=CASE WHEN remaining_kinds=0 THEN 0 ELSE next_extension END,
            replay_organization_id=CASE WHEN remaining_kinds<>0 THEN replay_organization_id END,
            replay_workspace_id=CASE WHEN remaining_kinds<>0 THEN replay_workspace_id END,
            ready_at=COALESCE($3,statement_timestamp()+$2*interval '1 second'),extension_retries=$4,
            lease_token=NULL,lease_until=NULL
         WHERE singleton AND lease_token=$1 AND lease_until>clock_timestamp()
         RETURNING CASE WHEN cutoff_at IS NOT NULL THEN ready_at END",
        )
        .bind(self.lease_token)
        .bind(f64::from(delay))
        .bind(extension_wake)
        .bind(&self.extension_retries)
        .fetch_optional(pool)
        .await?
        .flatten())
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
        Err(_) => DueJobOutcome {
            next_wake_at: Some(
                OffsetDateTime::now_utc() + time::Duration::seconds(i64::from(LEASE_SECONDS)),
            ),
            ..DueJobOutcome::default()
        },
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
        jobs.dispatch().auth.viewer_posting_rate_limit.is_some(),
    )
    .await?
    else {
        return Ok(DueJobOutcome {
            next_wake_at: next_wake(pool).await?,
            ..DueJobOutcome::default()
        });
    };

    let hooks = jobs.maintenance_hooks.len();
    // A replacement with fewer hooks must not schedule another wake for a removed hook.
    pass.extension_retries
        .retain(|&index, _| (index.cast_unsigned() as usize) < hooks);

    let mut outcome = DueJobOutcome::default();
    let mut stalled = 0;
    let mut failure = None;
    let mut first_busy_replay = None;
    let mut busy = false;
    for _ in 0..MAX_BATCHES {
        let runnable = pass.runnable(hooks) & !stalled;
        if runnable == 0 {
            break;
        }
        let index = (0..KINDS.len())
            .map(|offset| (usize::from(pass.next_kind.cast_unsigned()) + offset) % KINDS.len())
            .find(|index| runnable & (1 << index) != 0)
            .expect("non-empty maintenance mask");
        let kind = KINDS[index];
        // Leave time to save the cursor and release the lease. A slow/locked phase
        // cannot pin the round-robin position across slices or starve other phases.
        let batch_deadline =
            (Instant::now() + Duration::from_secs(2)).min(deadline - Duration::from_millis(400));
        if Instant::now() >= batch_deadline {
            break;
        }
        let result = timeout_at(
            batch_deadline,
            Box::pin(run_batch(jobs, &pass, kind, batch_limit, batch_deadline)),
        )
        .await;
        let batch = match result {
            Ok(Ok(batch)) => batch,
            Ok(Err(error)) => {
                tracing::warn!(maintenance_kind = kind.name(), %error, "maintenance batch failed");
                failure.get_or_insert(error);
                Batch {
                    blocked: true,
                    ..Batch::default()
                }
            }
            Err(_) => Batch {
                blocked: true,
                ..Batch::default()
            },
        };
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
        if batch.blocked
            && (!batch.more_possible
                || (batch.processed == 0
                    && batch.archive.is_none()
                    && batch.cursor.is_none()
                    && batch.automation.is_none()
                    && batch.audit.is_none()))
        {
            stalled |= 1 << index;
        }
        if matches!(kind, Kind::Replay) {
            if batch.processed > 0 {
                first_busy_replay = None;
            } else if batch.blocked
                && first_busy_replay.is_some()
                && first_busy_replay == batch.cursor
            {
                stalled |= 1 << index;
            } else if batch.blocked && first_busy_replay.is_none() {
                first_busy_replay = batch.cursor;
            }
        }
        if batch.blocked {
            busy = true;
            tracing::debug!(
                maintenance_kind = kind.name(),
                skipped_busy = 1,
                "maintenance batch deferred"
            );
        }
        if !batch.more_possible && !batch.blocked {
            pass.remaining_kinds &= !(1 << index);
            if matches!(kind, Kind::Replay) {
                // A completed replay scan can have unpinned a run behind Automation's
                // cursor. Recheck the old prefix after finishing the current scan.
                pass.remaining_kinds |= AUTOMATION_MASK;
                pass.automation_cursor.revisit |= pass.automation_cursor.after.is_some();
            }
        }
        if let Some(cursor) = batch.automation {
            pass.automation_cursor = sqlx::types::Json(cursor);
        }
        if let Some((org, workspace)) = batch.cursor {
            pass.replay_organization_id = Some(org);
            pass.replay_workspace_id = Some(workspace);
        }
        if let Some(cursor) = batch.audit {
            pass.audit_cursor = sqlx::types::Json(cursor);
        }
        if let Some(archive) = batch.archive {
            pass.archive = archive;
        }
        if let Some((hook, retry_at)) = batch.extension {
            if hook == pass.next_extension {
                pass.next_extension += 1;
            }
            if let Some(retry_at) = retry_at {
                pass.extension_retries.insert(hook, retry_at);
            } else {
                pass.extension_retries.remove(&hook);
            }
        }
        pass.next_kind =
            i16::try_from((index + 1) % KINDS.len()).expect("maintenance kinds fit smallint");
        if !pass.save(pool).await? {
            if let Some(wake) = next_wake(pool).await? {
                outcome.arm_earlier(wake);
            }
            return Ok(outcome);
        }
    }

    let delay = if pass.remaining_kinds & !stalled == 0 || (busy && outcome.processed == 0) {
        2
    } else {
        0
    };
    let extension_wake = (pass.remaining_kinds == EXTENSIONS_MASK && pass.runnable(hooks) == 0)
        .then(|| pass.extension_retries.values().min().copied())
        .flatten();
    let wake = pass.release(pool, delay, extension_wake).await?;
    if let Some(wake) = wake {
        outcome.arm_earlier(wake);
    }
    if let Some(error) = failure {
        return Err(error.with_maintenance_wake(outcome.next_wake_at));
    }
    Ok(outcome)
}

async fn next_wake(pool: &PgPool) -> sqlx::Result<Option<OffsetDateTime>> {
    sqlx::query_scalar("SELECT GREATEST(ready_at,lease_until) FROM maintenance_pass WHERE singleton AND cutoff_at IS NOT NULL")
        .fetch_optional(pool).await
}

async fn run_batch(
    jobs: &JobRunner,
    pass: &Pass,
    kind: Kind,
    limit: u32,
    deadline: Instant,
) -> Result<Batch, JobError> {
    let pool = &jobs.pool;
    let cutoff = pass.cutoff_at;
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
            maintenance::prune_audit(pool, &jobs.authority, cutoff, limit, pass.audit_cursor.0)
                .await?
        }
        Kind::Replay => replay(pool, pass, limit.min(500)).await?,
        Kind::Observations => prune_observations(pool, cutoff, limit.min(500)).await?,
        Kind::Archive => {
            maintenance::archive_terminal(
                pool,
                &jobs.authority,
                cutoff,
                limit.min(75),
                pass.archive,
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
            Some(files) => maintenance::files(files, cutoff, limit.min(20)).await?,
            None => Batch::default(),
        },
        Kind::Extensions => return extension_batch(jobs, pass, limit, deadline).await,
    };
    Ok(batch)
}

async fn extension_batch(
    jobs: &JobRunner,
    pass: &Pass,
    limit: u32,
    deadline: Instant,
) -> Result<Batch, JobError> {
    let pool = &jobs.pool;
    let len = jobs.maintenance_hooks.len();
    let Some(index) = pass.extension_due(len) else {
        return Ok(Batch::default());
    };
    let hook = &jobs.maintenance_hooks[index.cast_unsigned() as usize];
    let now = OffsetDateTime::now_utc();
    let result = timeout_at(
        (Instant::now() + Duration::from_millis(500)).min(deadline - Duration::from_millis(100)),
        hook.run(pool, limit.min(100)),
    )
    .await;
    let (processed, retry_at) = match result {
        Ok(Ok(result)) => (
            result.processed,
            match result.continuation {
                MaintenanceContinuation::Complete => None,
                MaintenanceContinuation::More if result.processed > 0 => Some(now),
                MaintenanceContinuation::More => Some(now + time::Duration::seconds(2)),
                MaintenanceContinuation::RetryAt(at) => {
                    Some(at.max(now + time::Duration::seconds(2)))
                }
            },
        ),
        Ok(Err(error)) => {
            tracing::warn!(hook_index = index, %error, "maintenance hook failed");
            (0, Some(now + time::Duration::seconds(30)))
        }
        Err(_) => {
            tracing::warn!(hook_index = index, "maintenance hook timed out");
            (0, Some(now + time::Duration::seconds(30)))
        }
    };
    Ok(Batch {
        processed,
        more_possible: retry_at.is_some()
            || ((pass.next_extension + i32::from(index == pass.next_extension)).cast_unsigned()
                as usize)
                < len
            || pass
                .extension_retries
                .keys()
                .any(|&pending| pending != index),
        extension: Some((index, retry_at)),
        ..Batch::default()
    })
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
    let selected: Option<(Uuid, Uuid, OffsetDateTime)> = sqlx::query_as(
        "WITH eligible AS NOT MATERIALIZED (
           SELECT h.organization_id,h.workspace_id,e.expires_at FROM workspace_event_heads h
           JOIN workspace_events e ON (e.organization_id,e.workspace_id,e.seq)
                =(h.organization_id,h.workspace_id,h.pruned_before_seq+1)
           WHERE e.expires_at <= $1 AND NOT EXISTS (
               SELECT 1 FROM trigger_runs r WHERE (r.organization_id,r.workspace_id,r.live_event_id)
                   =(e.organization_id,e.workspace_id,e.event_id))
         ) (SELECT * FROM eligible WHERE $2::uuid IS NULL OR (organization_id,workspace_id)>($2,$3)
             ORDER BY organization_id,workspace_id LIMIT 1)
         UNION ALL
           (SELECT * FROM eligible WHERE (organization_id,workspace_id)<=($2,$3)
             ORDER BY organization_id,workspace_id LIMIT 1)
         LIMIT 1",
    )
    .bind(pass.cutoff_at)
    .bind(pass.replay_organization_id)
    .bind(pass.replay_workspace_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((organization_id, workspace_id, oldest)) = selected else {
        return Ok(Batch::default());
    };
    let scope = WorkspaceScope {
        organization_id,
        workspace_id,
    };
    let cursor = Some((organization_id, workspace_id));
    if !try_lock_workspace(&mut tx, scope)
        .await
        .map_err(KanbanError::from)?
    {
        tx.rollback().await?;
        return Ok(Batch {
            blocked: true,
            more_possible: true,
            cursor,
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
                cursor,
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
        cursor,
        oldest_expiry: Some(oldest),
        ..Batch::default()
    })
}
