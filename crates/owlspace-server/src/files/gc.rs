//! Durable mark, lease, external delete, and retry. No payload I/O holds a transaction.

use std::collections::HashSet;

use sqlx::{AssertSqlSafe, PgConnection};
use time::{Duration, OffsetDateTime};
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

use crate::{
    authority::{AuthorityError, lock_busy},
    jobs::{
        JobError, save_maintenance_checkpoint,
        scan::{Attempt, Queue, Scan},
    },
};

use super::{
    Drive, FileError, FileNamespace, Result, SpaceFiles, SpaceVersion, VersionRef, WorkspaceScope,
    intents::{self, Outcome, UploadRow},
    store::{COPY_TIMEOUT, StoreError},
};

const FILE_RETRY: Duration = Duration::seconds(30);
const FILE_PASS_BUDGET: std::time::Duration = std::time::Duration::from_secs(5);

pub(crate) async fn enqueue(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    key: &str,
    not_before: OffsetDateTime,
) -> Result<()> {
    mark(db, scope.into(), key, not_before, None).await
}

pub(super) async fn enqueue_batch(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    keys: &[String],
    not_before: OffsetDateTime,
) -> Result<()> {
    if !keys.is_empty() {
        sqlx::query(
            "INSERT INTO blob_gc_jobs (storage_key,organization_id,workspace_id,not_before)
            SELECT key,$1,$2,$4 FROM unnest($3::text[]) AS blobs(key)
            ORDER BY key ON CONFLICT (storage_key) DO NOTHING",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(keys)
        .bind(not_before)
        .execute(db)
        .await?;
    }
    Ok(())
}

pub(super) async fn enqueue_candidate(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    key: &str,
    now: OffsetDateTime,
    expires: OffsetDateTime,
    local: bool,
) -> Result<()> {
    let scope = scope.into();
    if local {
        // The collector holds the candidate's local I/O guard before leasing and deleting it.
        return enqueue(db, scope, key, now).await;
    }
    // Client timeout is not evidence that the object store stopped processing CopyObject.
    let after_copy = now.max(expires) + COPY_TIMEOUT;
    mark(
        db,
        scope,
        key,
        after_copy,
        Some(after_copy + Duration::days(1)),
    )
    .await
}

async fn mark(
    db: &mut PgConnection,
    scope: FileNamespace,
    key: &str,
    not_before: OffsetDateTime,
    recheck_at: Option<OffsetDateTime>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO blob_gc_jobs (storage_key, organization_id, workspace_id, owner_account_id, not_before, recheck_at)
        VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT (storage_key) DO NOTHING",
    )
    .bind(key)
    .bind(scope.organization_id)
    .bind(scope.workspace_id())
    .bind(scope.owner())
    .bind(not_before)
    .bind(recheck_at)
    .execute(db)
    .await?;
    Ok(())
}

/// Release quota at the lifecycle commit. Payload retirement walks the tombstone in bounded batches.
pub(crate) async fn release_deleted_workspace_usage(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> sqlx::Result<()> {
    let (used, reserved): (i64, i64) = sqlx::query_as("SELECT space_files_bytes, space_files_reserved_bytes FROM workspace_usage WHERE (organization_id, workspace_id)=($1,$2) FOR UPDATE")
        .bind(scope.organization_id).bind(scope.workspace_id).fetch_optional(&mut *db).await?.unwrap_or_default();
    sqlx::query("UPDATE workspace_usage SET space_files_bytes=0, space_files_reserved_bytes=0, chat_files_bytes=0, chat_files_reserved_bytes=0 WHERE (organization_id, workspace_id)=($1,$2)")
        .bind(scope.organization_id).bind(scope.workspace_id).execute(&mut *db).await?;
    intents::adjust_organization(db, scope.into(), -used, -reserved).await?;
    Ok(())
}

/// Retire every Personal payload and reservation in a fixed number of statements. The caller
/// already holds the account, Organization, and membership fences, in that order.
pub(crate) async fn reclaim_personal_namespace(
    db: &mut PgConnection,
    scope: FileNamespace,
    owner: Uuid,
) -> sqlx::Result<(OffsetDateTime, i64, i64, bool)> {
    let org = scope.organization_id;
    let now: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut *db)
        .await?;
    sqlx::query("UPDATE space_paths SET current_version_id=NULL, revision=revision+1, updated_at=$3
        WHERE organization_id=$1 AND scope='personal' AND owner_account_id=$2 AND current_version_id IS NOT NULL")
        .bind(org).bind(owner).bind(now).execute(&mut *db).await?;
    let queued = sqlx::query("WITH versions AS (
            UPDATE space_file_versions SET deleted_at=$3
            WHERE organization_id=$1 AND scope='personal' AND ns_id=$2 AND deleted_at IS NULL
            RETURNING storage_key, read_pinned_until
        ), cancelled AS (
            UPDATE upload_intents SET status='cancelled', local_copy_reserved=local_copy_reserved AND candidate_key IS NOT NULL
            WHERE organization_id=$1 AND scope='personal' AND owner_account_id=$2 AND status IN ('pending','publishing')
            RETURNING stage_key,candidate_key,local_copy_reserved,expires_at,source_key
        ), payloads AS (
            SELECT storage_key, greatest($3, read_pinned_until) AS not_before, NULL::timestamptz AS recheck_at FROM versions
            UNION ALL SELECT stage_key, expires_at, NULL FROM cancelled WHERE source_key IS NULL
            UNION ALL SELECT candidate_key,
                CASE WHEN local_copy_reserved THEN $3 ELSE greatest($3,expires_at)+make_interval(secs=>$4) END,
                CASE WHEN NOT local_copy_reserved THEN greatest($3,expires_at)+make_interval(secs=>$4)+interval '1 day' END
                FROM cancelled WHERE candidate_key IS NOT NULL
        ) INSERT INTO blob_gc_jobs(storage_key, organization_id, owner_account_id, not_before, recheck_at)
          SELECT storage_key, $1, $2, not_before, recheck_at FROM payloads ORDER BY storage_key
          ON CONFLICT (storage_key) DO NOTHING")
        .bind(org).bind(owner).bind(now).bind(f64::from(u32::try_from(COPY_TIMEOUT.as_secs()).expect("bounded copy timeout")))
        .execute(&mut *db).await?.rows_affected();
    let (used, reserved): (i64, i64) = sqlx::query_as("WITH prior AS MATERIALIZED (
            SELECT personal_files_bytes, personal_files_reserved_bytes FROM organization_members WHERE (organization_id,account_id)=($1,$2)
        ), reset AS (
            UPDATE organization_members SET personal_files_bytes=0, personal_files_reserved_bytes=0
            WHERE (organization_id,account_id)=($1,$2)
        ) SELECT * FROM prior")
        .bind(org).bind(owner).fetch_one(&mut *db).await?;
    intents::adjust_organization(db, scope, -used, -reserved).await?;
    Ok((now, used, reserved, queued != 0))
}

type RetiredIntent = (Option<String>, Option<String>, OffsetDateTime, bool);

// Only the tombstone worker retires a deleted Workspace's payloads. Accounting was
// refunded when the Workspace became inaccessible, so this does not adjust usage.
async fn queue_workspace_payloads(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    limit: i64,
) -> Result<bool> {
    let now = intents::now(db).await?;
    let rows: Vec<RetiredIntent> = sqlx::query_as("WITH batch AS (
        SELECT intent_id FROM upload_intents WHERE (organization_id,workspace_id)=($1,$2)
        AND status IN ('pending','publishing') ORDER BY intent_id LIMIT $3 FOR UPDATE
    ) UPDATE upload_intents i SET status='cancelled',local_copy_reserved=i.local_copy_reserved AND i.candidate_key IS NOT NULL
      FROM batch b WHERE i.intent_id=b.intent_id RETURNING
        CASE WHEN i.source_key IS NULL THEN i.stage_key END, i.candidate_key, i.expires_at, i.local_copy_reserved")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(limit).fetch_all(&mut *db).await?;
    for (stage, candidate, expires, local) in &rows {
        if let Some(stage) = stage {
            enqueue(db, scope, stage, *expires).await?;
        }
        if let Some(candidate) = candidate {
            enqueue_candidate(db, scope, candidate, now, *expires, *local).await?;
        }
    }
    let versions = sqlx::query("WITH batch AS (
        SELECT ctid FROM space_file_versions WHERE (organization_id,workspace_id)=($1,$2)
          AND deleted_at IS NULL LIMIT $3 FOR UPDATE
    ), retired AS (
        UPDATE space_file_versions v SET deleted_at=$4, retirement_requested_at=COALESCE(retirement_requested_at,$4)
        FROM batch b WHERE v.ctid=b.ctid RETURNING v.storage_key,GREATEST($4,v.read_pinned_until) AS not_before
    ) INSERT INTO blob_gc_jobs (storage_key,organization_id,workspace_id,not_before)
      SELECT storage_key,$1,$2,not_before FROM retired ORDER BY storage_key ON CONFLICT (storage_key) DO NOTHING")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(limit).bind(now).execute(&mut *db).await?.rows_affected();
    let attachments = sqlx::query("WITH batch AS (
        SELECT ctid FROM attachments WHERE (organization_id,workspace_id)=($1,$2)
          AND deleted_at IS NULL LIMIT $3 FOR UPDATE
    ), retired AS (
        UPDATE attachments a SET deleted_at=$4 FROM batch b WHERE a.ctid=b.ctid RETURNING a.storage_key
    ) INSERT INTO blob_gc_jobs (storage_key,organization_id,workspace_id,not_before)
      SELECT storage_key,$1,$2,$4 FROM retired ORDER BY storage_key ON CONFLICT (storage_key) DO NOTHING")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(limit).bind(now).execute(&mut *db).await?.rows_affected();
    if rows.len() as u64 >= limit.cast_unsigned()
        || versions >= limit.cast_unsigned()
        || attachments >= limit.cast_unsigned()
    {
        return Ok(false);
    }
    // A previously queued job can make an INSERT a no-op; verify the metadata frontier.
    let done = sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM space_file_versions
        WHERE (organization_id,workspace_id)=($1,$2) AND deleted_at IS NULL)
        AND NOT EXISTS (SELECT 1 FROM attachments WHERE (organization_id,workspace_id)=($1,$2) AND deleted_at IS NULL)")
        .bind(scope.organization_id).bind(scope.workspace_id).fetch_one(db).await?;
    Ok(done)
}

#[derive(Clone, sqlx::FromRow)]
#[allow(clippy::struct_field_names)] // SQL projection uses the physical column names.
struct QueueNamespace {
    organization_id: Uuid,
    workspace_id: Option<Uuid>,
    owner_account_id: Option<Uuid>,
}

impl QueueNamespace {
    const fn scope(&self) -> FileNamespace {
        FileNamespace::from_columns(
            self.organization_id,
            self.workspace_id,
            self.owner_account_id,
        )
    }
}

#[derive(sqlx::FromRow)]
struct GcJob {
    storage_key: String,
    #[sqlx(flatten)]
    namespace: QueueNamespace,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FileJobs {
    pub processed: u64,
    pub next_wake_at: Option<OffsetDateTime>,
}

#[derive(Default)]
pub(crate) struct FileMaintenance {
    pub(crate) budget_yield: crate::jobs::BudgetYield,
    pub(crate) processed: u64,
    pub(crate) failed: u64,
    pub(crate) more_possible: bool,
    pub(crate) blocked: bool,
    pub(crate) advanced: bool,
}

impl SpaceFiles {
    /// Process a bounded batch of expired intents and due payload deletion work.
    pub async fn run_file_jobs(&self, batch: u32) -> Result<FileJobs> {
        let limit = batch.clamp(1, 1000);
        let deadline = Instant::now() + FILE_PASS_BUDGET;
        let mut processed = 0;
        let next_wake_at = match timeout_at(
            deadline,
            self.file_job_pass(limit, deadline, &mut processed),
        )
        .await
        {
            Ok(result) => result?,
            Err(_) => Some(OffsetDateTime::now_utc() + FILE_RETRY),
        };
        Ok(FileJobs {
            processed,
            next_wake_at,
        })
    }

    async fn file_job_pass(
        &self,
        limit: u32,
        deadline: Instant,
        processed: &mut u64,
    ) -> Result<Option<OffsetDateTime>> {
        let retirement = Queue::FileRetirement
            .scan(
                &self.pool,
                ",NULL::uuid AS owner_account_id",
                1,
                1,
                deadline - FILE_PASS_BUDGET * 3 / 4,
                |candidate: QueueNamespace| {
                    self.retire_workspace_payloads(candidate, i64::from(limit))
                },
            )
            .await?;
        let mut busy = HashSet::new();
        // Yield at a row boundary to checkpoint expiry before handing off to blob GC.
        let expiry_deadline = deadline - FILE_PASS_BUDGET / 2;
        self.expire_intents(limit, expiry_deadline, &mut busy, processed)
            .await?;
        let retry = self
            .collect_due_blobs(limit, deadline, &mut busy, processed)
            .await?;
        let retry_busy = (retry || !busy.is_empty()) && *processed == 0;
        let next = sqlx::query_scalar(
            "WITH head AS (SELECT LEAST(
                (SELECT MIN(expires_at) FROM upload_intents WHERE status IN ('pending', 'publishing')),
                (SELECT MIN(GREATEST(not_before, lease_until)) FROM blob_gc_jobs)
            ) AS due_at, (SELECT MIN(deleted_at) FROM workspaces
                WHERE status='deleted' AND files_retired_at IS NULL) AS retirement_at)
            SELECT LEAST(
                CASE WHEN $1 AND due_at <= statement_timestamp() THEN LEAST(
                    statement_timestamp() + $2 * interval '1 second',
                    (SELECT MIN(expires_at) FROM upload_intents WHERE status IN ('pending', 'publishing')
                        AND expires_at > statement_timestamp()),
                    (SELECT MIN(GREATEST(not_before, lease_until)) FROM blob_gc_jobs
                        WHERE GREATEST(not_before, lease_until) > statement_timestamp())
                ) ELSE due_at END,
                CASE WHEN $3 AND retirement_at <= statement_timestamp() THEN LEAST(
                    statement_timestamp() + $2 * interval '1 second',
                    (SELECT MIN(deleted_at) FROM workspaces WHERE status='deleted' AND files_retired_at IS NULL
                        AND deleted_at > statement_timestamp())
                ) ELSE retirement_at END
            ) FROM head",
        ).bind(retry_busy).bind(FILE_RETRY.as_seconds_f64()).bind(retirement.processed == 0).fetch_one(&self.pool).await?;
        Ok(next)
    }

    async fn collect_due_blobs(
        &self,
        mut remaining: u32,
        deadline: Instant,
        busy: &mut HashSet<FileNamespace>,
        processed: &mut u64,
    ) -> Result<bool> {
        let mut scan = Scan::open(&self.pool, Queue::FileBlob).await?;
        let mut writing = false;
        // Leave time to persist a timed-out delete's retry and compute the next database wake.
        let delete_deadline = deadline - std::time::Duration::from_millis(150);
        // Limit skipped rows per call and checkpoint the attempted prefix for the next Core.
        let mut visits = remaining.saturating_add(32);
        'scan: while remaining > 0 && visits > 0 && Instant::now() < delete_deadline {
            let candidates = scan
                .page::<GcJob>(
                    &self.pool,
                    ",storage_key,owner_account_id",
                    remaining.min(visits),
                )
                .await?;
            if candidates.is_empty() {
                break;
            }
            for (key, job) in candidates {
                if Instant::now() >= delete_deadline {
                    break 'scan;
                }
                scan.advance(key);
                visits -= 1;
                let scope = job.namespace.scope();
                if busy.contains(&scope) {
                    continue;
                }
                let writer = if self.store.is_local() {
                    let Some(writer) = self.local_writers.try_claim(&job.storage_key) else {
                        writing = true;
                        continue;
                    };
                    Some(writer)
                } else {
                    None
                };
                let lease = match self.lease_blob(&job).await {
                    Ok(lease) => lease,
                    Err(FileError::Database(error)) if lock_busy(&error) => {
                        busy.insert(scope);
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                remaining -= 1;
                let Some(lease) = lease else { continue };
                let result = timeout_at(delete_deadline, async {
                    if let Some(writer) = writer {
                        let store = self.store.clone();
                        let key = job.storage_key.clone();
                        tokio::spawn(async move {
                            let _writer = writer;
                            store.delete(&key).await
                        })
                        .await
                        .map_err(|_| StoreError::Timeout)?
                    } else {
                        self.store.delete(&job.storage_key).await
                    }
                })
                .await
                .unwrap_or(Err(StoreError::Timeout));
                let settled = if let Err(error) = result {
                    self.retry_blob(&job, lease, &error).await.map(|()| 0)
                } else {
                    self.complete_blob(&job, lease).await
                };
                match settled {
                    Ok(count) => *processed += count,
                    Err(FileError::Database(error)) if lock_busy(&error) => {
                        busy.insert(scope);
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        scan.save(&self.pool, writing || !busy.is_empty()).await?;
        Ok(writing)
    }

    async fn retry_blob(
        &self,
        job: &GcJob,
        lease: OffsetDateTime,
        error: &StoreError,
    ) -> Result<()> {
        tracing::warn!(%error, key = %job.storage_key, "retrying file payload GC");
        let mut tx = self.gc_transaction().await?;
        sqlx::query("UPDATE blob_gc_jobs SET lease_until = NULL, last_error = $5,
            not_before = clock_timestamp() + make_interval(secs => LEAST(3600, 5 * (1 << LEAST(attempts, 10))))
            WHERE organization_id=$1 AND workspace_id IS NOT DISTINCT FROM $2 AND storage_key=$3 AND lease_until=$4")
            .bind(job.namespace.organization_id).bind(job.namespace.workspace_id).bind(&job.storage_key).bind(lease)
            .bind(error.to_string()).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    pub(super) async fn reclaim_local_stage(&self, scope: FileNamespace, key: &str) {
        let Some(writer) = self.local_writers.try_claim(key) else {
            return;
        };
        let files = self.clone();
        let key = key.to_owned();
        // The committed job remains the fallback if this request disconnects or the filesystem fails.
        let cleanup = tokio::spawn(async move {
            let _writer = writer;
            files.store.delete(&key).await?;
            let mut tx = files.gc_transaction().await?;
            sqlx::query(
                "WITH removed AS (
                DELETE FROM blob_gc_jobs WHERE organization_id=$1 AND workspace_id IS NOT DISTINCT FROM $2 AND storage_key=$3
                RETURNING storage_key
            ) UPDATE upload_intents SET local_stage_reserved=false FROM removed
              WHERE organization_id=$1 AND workspace_id IS NOT DISTINCT FROM $2 AND stage_key=removed.storage_key
              AND status='cancelled' AND local_stage_reserved",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id())
            .bind(&key)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok::<_, FileError>(())
        });
        if let Ok(Ok(Err(error))) =
            tokio::time::timeout(std::time::Duration::from_millis(300), cleanup).await
        {
            tracing::debug!(%error, "local cancelled stage remains queued for GC");
        }
    }

    async fn gc_transaction(&self) -> Result<sqlx::Transaction<'_, sqlx::Postgres>> {
        let mut tx = self.begin().await?;
        sqlx::query("SET LOCAL lock_timeout = '35ms'")
            .execute(&mut *tx)
            .await?;
        Ok(tx)
    }

    async fn complete_blob(&self, job: &GcJob, lease: OffsetDateTime) -> Result<u64> {
        // Keep a durable second sweep for uncertain copies, even when the first delete found no object.
        let mut tx = self.gc_transaction().await?;
        let count: i64 = sqlx::query_scalar("WITH rescheduled AS (
              UPDATE blob_gc_jobs SET not_before = GREATEST(recheck_at, clock_timestamp() + interval '1 hour'), lease_until = NULL, recheck_at = NULL, last_error = NULL
              WHERE organization_id=$1 AND workspace_id IS NOT DISTINCT FROM $2 AND storage_key=$3 AND lease_until=$4 AND recheck_at IS NOT NULL RETURNING 1
            ), removed AS (
              DELETE FROM blob_gc_jobs WHERE organization_id=$1 AND workspace_id IS NOT DISTINCT FROM $2 AND storage_key=$3 AND lease_until=$4
              AND recheck_at IS NULL RETURNING storage_key
            ), released AS (
              UPDATE upload_intents i SET local_stage_reserved = local_stage_reserved AND stage_key<>r.storage_key,
                  local_copy_reserved = local_copy_reserved AND candidate_key IS DISTINCT FROM r.storage_key
              FROM removed r WHERE i.organization_id=$1 AND i.workspace_id IS NOT DISTINCT FROM $2
                AND ((i.stage_key=r.storage_key AND i.local_stage_reserved) OR (i.candidate_key=r.storage_key AND i.local_copy_reserved))
            ) SELECT (SELECT count(*) FROM rescheduled) + (SELECT count(*) FROM removed)")
            .bind(job.namespace.organization_id).bind(job.namespace.workspace_id).bind(&job.storage_key).bind(lease).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(count.cast_unsigned())
    }

    async fn retire_workspace_payloads(
        &self,
        candidate: QueueNamespace,
        limit: i64,
    ) -> Result<Attempt> {
        let organization_id = candidate.organization_id;
        let workspace_id = candidate
            .workspace_id
            .expect("retirement queue is Workspace-scoped");
        let scope = WorkspaceScope {
            organization_id,
            workspace_id,
        };
        let result = async {
            let mut tx = self.gc_transaction().await?;
            lock_gc_org(&mut tx, organization_id, false).await?;
            let pending = sqlx::query_scalar::<_, bool>("SELECT true FROM workspaces
                WHERE (organization_id,id)=($1,$2) AND status='deleted' AND files_retired_at IS NULL FOR UPDATE SKIP LOCKED")
                .bind(organization_id).bind(workspace_id).fetch_optional(&mut *tx).await?;
            if pending.is_none() {
                // A skipped lock is indistinguishable from a concurrently retired row.
                // The authoritative deadline query ignores rows that no longer need retirement.
                return Ok(Attempt::Busy);
            }
            if queue_workspace_payloads(&mut tx, scope, limit).await? {
                sqlx::query("UPDATE workspaces SET files_retired_at=statement_timestamp() WHERE (organization_id,id)=($1,$2)")
                    .bind(organization_id).bind(workspace_id).execute(&mut *tx).await?;
            }
            tx.commit().await?;
            Ok(Attempt::Performed(1))
        }.await;
        match result {
            Err(FileError::Database(error)) if lock_busy(&error) => Ok(Attempt::Busy),
            result => result,
        }
    }

    async fn expire_intents(
        &self,
        mut remaining: u32,
        deadline: Instant,
        busy: &mut HashSet<FileNamespace>,
        processed: &mut u64,
    ) -> Result<()> {
        let mut scan = Scan::open(&self.pool, Queue::FileIntent).await?;
        let mut visited = HashSet::new();
        let mut visits = remaining.saturating_add(32);
        'scan: while remaining > 0 && visits > 0 && Instant::now() < deadline {
            let candidates = scan
                .page::<QueueNamespace>(&self.pool, ",owner_account_id", remaining.min(visits))
                .await?;
            if candidates.is_empty() {
                break;
            }
            for (key, candidate) in candidates {
                if remaining == 0 || Instant::now() >= deadline {
                    break 'scan;
                }
                scan.advance(key);
                visits -= 1;
                let scope = candidate.scope();
                if busy.contains(&scope) || !visited.insert(scope) {
                    continue;
                }
                match self.expire_scope(scope, i64::from(remaining)).await {
                    Ok(count) => {
                        remaining -= u32::try_from(count).expect("bounded expiry batch");
                        *processed += count.cast_unsigned();
                    }
                    Err(FileError::Database(error)) if lock_busy(&error) => {
                        busy.insert(scope);
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        scan.save(&self.pool, !busy.is_empty()).await?;
        Ok(())
    }

    async fn expire_scope(&self, scope: FileNamespace, limit: i64) -> Result<i64> {
        let mut tx = self.gc_transaction().await?;
        // Expiry can insert new GC jobs. Take the Organization FK lock before any leaf lock.
        lock_gc_org(
            &mut tx,
            scope.organization_id,
            scope.drive == Drive::Organization,
        )
        .await?;
        if let Some(workspace) = scope.workspace() {
            if locked_workspace_deleted(&mut tx, workspace)
                .await?
                .is_none_or(|deleted| deleted)
            {
                return Ok(0);
            }
            intents::usage(&mut tx, workspace).await?;
        } else if !lock_gc_personal(&mut tx, scope).await? {
            return Ok(0);
        }
        let changes = super::StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let now = intents::now(&mut tx).await?;
        let query = format!("SELECT * FROM upload_intents WHERE {}
            AND expires_at <= $3 AND status IN ('pending', 'publishing') ORDER BY intent_id LIMIT $4 FOR UPDATE", scope.partition());
        let expired: Vec<UploadRow> = sqlx::query_as(AssertSqlSafe(query))
            .bind(scope.organization_id)
            .bind(scope.id())
            .bind(now)
            .bind(limit)
            .fetch_all(&mut *tx)
            .await?;
        for intent in &expired {
            intents::finish(&mut tx, scope, intent, Outcome::Expire, now).await?;
        }
        changes.commit(tx, &self.authority).await?;
        Ok(i64::try_from(expired.len()).expect("bounded intent expiry"))
    }

    async fn lease_blob(&self, job: &GcJob) -> Result<Option<OffsetDateTime>> {
        let scope = job.namespace.scope();
        let mut tx = self.gc_transaction().await?;
        let active_workspace = if let Some(workspace) = scope.workspace() {
            let Some(deleted) = locked_workspace_deleted(&mut tx, workspace).await? else {
                return Ok(None);
            };
            (!deleted).then_some(workspace)
        } else {
            if scope.drive == Drive::Organization {
                lock_gc_org(&mut tx, scope.organization_id, true).await?;
            } else if !lock_gc_personal(&mut tx, scope).await? {
                return Ok(None);
            }
            None
        };
        let now = intents::now(&mut tx).await?;
        let active_intent: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM upload_intents
            WHERE organization_id=$1 AND workspace_id IS NOT DISTINCT FROM $2 AND status IN ('pending','publishing') AND (stage_key = $3 OR candidate_key = $3))")
            .bind(job.namespace.organization_id).bind(job.namespace.workspace_id).bind(&job.storage_key).fetch_one(&mut *tx).await?;
        let version: Option<(Uuid, Uuid, Option<OffsetDateTime>, Option<OffsetDateTime>)> = sqlx::query_as("SELECT path_id, version_id, deleted_at, read_pinned_until
            FROM space_file_versions WHERE organization_id=$1 AND workspace_id IS NOT DISTINCT FROM $2 AND storage_key=$3")
            .bind(job.namespace.organization_id).bind(job.namespace.workspace_id).bind(&job.storage_key).fetch_optional(&mut *tx).await?;
        let mut blocked = active_intent;
        if let Some(workspace) = active_workspace {
            blocked |= self
                .references
                .chat_live(&mut tx, workspace, &job.storage_key)
                .await?;
        }
        let mut delay_until = None;
        if let Some((path_id, version_id, deleted_at, read_pin)) = version {
            blocked |= deleted_at.is_none();
            if let Some(workspace) = active_workspace {
                blocked |= self
                    .references
                    .card_pinned(
                        &mut tx,
                        workspace,
                        VersionRef {
                            path_id,
                            version_id,
                        },
                    )
                    .await?;
            }
            delay_until = read_pin.filter(|pin| *pin > now);
        }
        if blocked || delay_until.is_some() {
            let until = delay_until.unwrap_or(now + Duration::hours(6));
            sqlx::query("UPDATE blob_gc_jobs SET not_before = $5
                WHERE organization_id=$1 AND workspace_id IS NOT DISTINCT FROM $2 AND storage_key=$3 AND not_before <= $4 AND (lease_until IS NULL OR lease_until <= $4)")
                .bind(job.namespace.organization_id).bind(job.namespace.workspace_id).bind(&job.storage_key).bind(now).bind(until).execute(&mut *tx).await?;
            tx.commit().await?;
            return Ok(None);
        }
        let lease = sqlx::query_scalar("UPDATE blob_gc_jobs SET lease_until = $5, attempts = attempts + 1
            WHERE organization_id=$1 AND workspace_id IS NOT DISTINCT FROM $2 AND storage_key=$3 AND not_before <= $4 AND (lease_until IS NULL OR lease_until <= $4)
            RETURNING lease_until")
            .bind(job.namespace.organization_id).bind(job.namespace.workspace_id).bind(&job.storage_key).bind(now).bind(now + Duration::minutes(2))
            .fetch_optional(&mut *tx).await?;
        tx.commit().await?;
        Ok(lease)
    }

    /// Reconcile under the same Organization and Workspace fences as file admission.
    pub async fn reconcile_usage(&self, scope: WorkspaceScope) -> Result<()> {
        self.reconcile_usage_batch(scope, 1000, None)
            .await
            .map(|_| ())
    }

    async fn reconcile_usage_batch(
        &self,
        scope: WorkspaceScope,
        batch: u32,
        pass_cutoff: Option<OffsetDateTime>,
    ) -> Result<bool> {
        let limit = i64::from(batch);
        let mut tx = self.begin().await?;
        let maintenance = pass_cutoff.is_some();
        if maintenance {
            sqlx::query("SET LOCAL lock_timeout = '35ms'")
                .execute(&mut *tx)
                .await?;
        }
        self.authority
            .lock_org_exclusive(&mut tx, scope.organization_id)
            .await?;
        let limits = self
            .authority
            .file_limits(&mut tx, scope.organization_id)
            .await?;
        let Some(deleted) = locked_workspace_deleted(&mut tx, scope).await? else {
            return Ok(false);
        };
        let now = intents::now(&mut tx).await?;
        let pass_cutoff = pass_cutoff.unwrap_or(now);
        // Operation outcomes are retained at least through the configured churn window.
        let cutoff = pass_cutoff - limits.chat_churn_window.max(Duration::days(1));
        if deleted {
            tx.commit().await?;
            return self
                .prune_intents(scope.into(), cutoff, limit, maintenance)
                .await;
        }
        let prior = intents::usage(&mut tx, scope).await?;
        let changes = super::StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let versions: Vec<SpaceVersion> = sqlx::query_as("SELECT v.* FROM space_file_versions v
            WHERE (v.organization_id,v.workspace_id)=($1,$2) AND v.retirement_requested_at <= $4 AND v.deleted_at IS NULL
              AND NOT EXISTS (SELECT 1 FROM card_artifacts a WHERE a.version_id IS NOT NULL
                 AND (a.organization_id,a.workspace_id,a.path_id,a.version_id)=(v.organization_id,v.workspace_id,v.path_id,v.version_id))
            ORDER BY v.path_id,v.version_id LIMIT $3 FOR UPDATE OF v")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(limit).bind(pass_cutoff).fetch_all(&mut *tx).await?;
        let expired_chat = if let Some(retention) = limits.chat_retention {
            self.references
                .expire_chat(&mut tx, scope, pass_cutoff - retention, batch)
                .await?
        } else {
            Vec::new()
        };
        // Repair counters before subtracting any newly retired bytes.
        let chat_bytes = self.references.chat_bytes(&mut tx, scope).await?;
        let partition = FileNamespace::from(scope).partition();
        let query = format!("UPDATE workspace_usage SET
            space_files_bytes = (SELECT COALESCE(sum(size_bytes), 0) FROM space_file_versions
                WHERE (organization_id, workspace_id) = ($1,$2) AND deleted_at IS NULL),
            space_files_reserved_bytes = (SELECT COALESCE(sum(declared_size_bytes), 0) FROM upload_intents
                WHERE {partition} AND pool = 'space_files' AND status IN ('pending','publishing')),
            chat_files_reserved_bytes = (SELECT COALESCE(sum(declared_size_bytes), 0) FROM upload_intents
                WHERE {partition} AND pool = 'chat_files' AND status IN ('pending','publishing')),
            chat_files_bytes = $3 WHERE (organization_id, workspace_id) = ($1,$2)
            RETURNING space_files_bytes, space_files_reserved_bytes");
        let current: (i64, i64) = sqlx::query_as(AssertSqlSafe(query))
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(chat_bytes)
            .fetch_one(&mut *tx)
            .await?;
        if current != (prior.space_files_bytes, prior.space_files_reserved_bytes) {
            refresh_organization_total(&mut tx, scope.organization_id).await?;
        }
        let cleanup = !versions.is_empty() || !expired_chat.is_empty();
        let full = versions.len() == batch as usize || expired_chat.len() == batch as usize;
        self.retire_versions(&mut tx, scope, versions, now).await?;
        enqueue_batch(&mut tx, scope, &expired_chat, now).await?;
        changes.commit(tx, &self.authority).await?;
        if cleanup {
            crate::jobs::record_committed_wake(now);
        }
        Ok(self
            .prune_intents(scope.into(), cutoff, limit, maintenance)
            .await?
            || full)
    }

    async fn reconcile_other_usage(
        &self,
        scope: FileNamespace,
        batch: u32,
        cutoff: OffsetDateTime,
    ) -> Result<bool> {
        let mut tx = self.gc_transaction().await?;
        lock_gc_org(&mut tx, scope.organization_id, true).await?;
        if !lock_gc_personal(&mut tx, scope).await? {
            return Ok(false);
        }
        let limits = self
            .authority
            .file_limits(&mut tx, scope.organization_id)
            .await?;
        let changes = super::StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let query = format!("SELECT
            (SELECT COALESCE(sum(size_bytes),0)::bigint FROM space_file_versions WHERE (organization_id,ns_id,scope)=($1,$2,$3) AND deleted_at IS NULL),
            (SELECT COALESCE(sum(declared_size_bytes),0)::bigint FROM upload_intents WHERE {} AND status IN ('pending','publishing'))", scope.partition());
        let (used, reserved): (i64, i64) = sqlx::query_as(AssertSqlSafe(query))
            .bind(scope.organization_id)
            .bind(scope.id())
            .bind(scope.scope().as_str())
            .fetch_one(&mut *tx)
            .await?;
        let update = if let Some(owner) = scope.owner() {
            sqlx::query("UPDATE organization_members SET personal_files_bytes=$3, personal_files_reserved_bytes=$4
                WHERE (organization_id,account_id)=($1,$2) AND (personal_files_bytes,personal_files_reserved_bytes)<>($3,$4)")
                .bind(scope.organization_id).bind(owner).bind(used).bind(reserved).execute(&mut *tx).await?
        } else {
            sqlx::query(
                "UPDATE organization_file_usage SET org_drive_bytes=$2, org_drive_reserved_bytes=$3
                WHERE organization_id=$1 AND (org_drive_bytes,org_drive_reserved_bytes)<>($2,$3)",
            )
            .bind(scope.organization_id)
            .bind(used)
            .bind(reserved)
            .execute(&mut *tx)
            .await?
        };
        if scope.drive == Drive::Organization || update.rows_affected() > 0 {
            refresh_organization_total(&mut tx, scope.organization_id).await?;
        }
        changes.commit(tx, &self.authority).await?;
        self.prune_intents(
            scope,
            cutoff - limits.chat_churn_window.max(Duration::days(1)),
            i64::from(batch),
            true,
        )
        .await
    }

    async fn prune_intents(
        &self,
        scope: FileNamespace,
        cutoff: OffsetDateTime,
        limit: i64,
        maintenance: bool,
    ) -> Result<bool> {
        let mut tx = self.begin().await?;
        if maintenance {
            sqlx::query("SET LOCAL lock_timeout = '35ms'")
                .execute(&mut *tx)
                .await?;
        }
        if let Some(workspace) = scope.workspace() {
            if locked_workspace_deleted(&mut tx, workspace)
                .await?
                .is_none()
            {
                return Ok(false);
            }
        } else if !lock_gc_personal(&mut tx, scope).await? {
            return Ok(false);
        }

        let query = format!("DELETE FROM upload_intents WHERE intent_id IN (
            SELECT intent_id FROM upload_intents WHERE {}
                AND status NOT IN ('pending','publishing') AND NOT (local_stage_reserved OR local_copy_reserved) AND GREATEST(created_at, expires_at, admitted_at) < $3
                ORDER BY intent_id LIMIT $4 FOR UPDATE)", scope.partition());
        let removed = sqlx::query(AssertSqlSafe(query))
            .bind(scope.organization_id)
            .bind(scope.id())
            .bind(cutoff)
            .bind(limit)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        tx.commit().await?;
        Ok(removed == limit.cast_unsigned())
    }

    pub(crate) async fn maintain_files(
        &self,
        cutoff: OffsetDateTime,
        batch: u32,
        deadline: Instant,
        lease_token: Uuid,
    ) -> std::result::Result<FileMaintenance, JobError> {
        if files_maintenance_unit_deadline(deadline, Instant::now()).is_none() {
            return Ok(FileMaintenance {
                budget_yield: crate::jobs::BudgetYield::Unattempted,
                more_possible: true,
                ..FileMaintenance::default()
            });
        }
        let limit = i64::from(batch);
        let (organization_id, order, namespace, mut revisit, mut retry): (Uuid, i16, Uuid, bool, bool) = sqlx::query_as(
            "SELECT organization_id,scope_order,workspace_id,needs_revisit,needs_retry FROM file_maintenance_cursor WHERE singleton",
        ).fetch_one(&self.pool).await?;
        let mut scopes: Vec<(Uuid, i16, Uuid)> = sqlx::query_as(
            "SELECT org,kind,namespace FROM (
                SELECT organization_id AS org, 0::smallint AS kind, id AS namespace FROM workspaces
                WHERE (organization_id,0::smallint,id)>($1,$2,$3)
                UNION ALL SELECT organization_id,1::smallint,account_id FROM organization_members
                WHERE (organization_id,1::smallint,account_id)>($1,$2,$3)
                UNION ALL SELECT id,2::smallint,id FROM organizations WHERE (id,2::smallint,id)>($1,$2,$3)
            ) leaves ORDER BY org,kind,namespace LIMIT $4",
        ).bind(organization_id).bind(order).bind(namespace).bind(limit + 1).fetch_all(&self.pool).await?;
        let mut more_scopes = scopes.len() > batch as usize;
        if more_scopes {
            scopes.pop();
        }
        let mut batch = FileMaintenance::default();
        for key @ (organization_id, order, namespace) in scopes {
            let Some(unit_deadline) = files_maintenance_unit_deadline(deadline, Instant::now())
            else {
                batch.budget_yield = crate::jobs::BudgetYield::Unattempted;
                more_scopes = true;
                break;
            };
            let result =
                timeout_at(unit_deadline, self.reconcile_maintenance_scope(cutoff, key)).await;
            match result {
                Ok(Ok(full)) => {
                    batch.processed += 1;
                    revisit |= full;
                }
                Ok(Err(
                    FileError::Database(error)
                    | FileError::Authority(AuthorityError::Database(error)),
                )) if lock_busy(&error) => {
                    retry = true;
                    tracing::debug!(%organization_id, %namespace, order, skipped_busy = 1, "file accounting authority busy");
                }
                Ok(Err(error)) => {
                    batch.failed += 1;
                    retry = true;
                    tracing::warn!(%organization_id, %namespace, order, ?error, "file accounting maintenance failed");
                }
                Err(_) => {
                    batch.failed += 1;
                    retry = true;
                    tracing::warn!(%organization_id, %namespace, order, "file accounting maintenance timed out");
                }
            }
            self.checkpoint_maintenance(deadline, lease_token, key, revisit, retry)
                .await?;
            batch.advanced = true;
        }
        batch.blocked = retry;
        if more_scopes {
            batch.more_possible = true;
        } else {
            self.checkpoint_maintenance(
                deadline,
                lease_token,
                (Uuid::nil(), 0, Uuid::nil()),
                false,
                false,
            )
            .await?;
            batch.advanced = false;
            batch.more_possible = revisit && !retry;
        }
        Ok(batch)
    }

    async fn reconcile_maintenance_scope(
        &self,
        cutoff: OffsetDateTime,
        (organization_id, order, namespace): (Uuid, i16, Uuid),
    ) -> Result<bool> {
        if order == 0 {
            return self
                .reconcile_usage_batch(
                    WorkspaceScope {
                        organization_id,
                        workspace_id: namespace,
                    },
                    50,
                    Some(cutoff),
                )
                .await;
        }
        let drive = if order == 1 {
            Drive::Personal(namespace)
        } else {
            Drive::Organization
        };
        self.reconcile_other_usage(
            FileNamespace {
                organization_id,
                drive,
            },
            50,
            cutoff,
        )
        .await
    }

    async fn checkpoint_maintenance(
        &self,
        deadline: Instant,
        lease_token: Uuid,
        (org, order, namespace): (Uuid, i16, Uuid),
        revisit: bool,
        retry: bool,
    ) -> std::result::Result<(), JobError> {
        save_maintenance_checkpoint(deadline,
            sqlx::query("WITH lease AS (SELECT singleton FROM maintenance_pass
                WHERE singleton AND lease_token=$1 AND lease_until>clock_timestamp() FOR UPDATE)
                UPDATE file_maintenance_cursor SET organization_id=$2,scope_order=$3,workspace_id=$4,needs_revisit=$5,needs_retry=$6
                WHERE singleton IN (SELECT singleton FROM lease) RETURNING singleton")
                .bind(lease_token).bind(org).bind(order).bind(namespace).bind(revisit).bind(retry).fetch_one(&self.pool),
        ).await
    }
}

fn files_maintenance_unit_deadline(deadline: Instant, now: Instant) -> Option<Instant> {
    let reserve = std::time::Duration::from_millis(500);
    let net_budget = std::time::Duration::from_secs(2);
    (deadline.saturating_duration_since(now) >= net_budget + reserve).then(|| deadline - reserve)
}

// Every counter writer takes the Organization fence before its leaf, so this repair has a
// stable snapshot and cannot overwrite a concurrent delta. Admission never runs these sums.
async fn refresh_organization_total(db: &mut PgConnection, org: Uuid) -> sqlx::Result<()> {
    sqlx::query("WITH workspace AS (
          SELECT coalesce(sum(space_files_bytes),0) AS used, coalesce(sum(space_files_reserved_bytes),0) AS reserved
          FROM workspace_usage WHERE organization_id=$1
        ), personal AS (
          SELECT coalesce(sum(personal_files_bytes),0) AS used, coalesce(sum(personal_files_reserved_bytes),0) AS reserved
          FROM organization_members WHERE organization_id=$1
        ) UPDATE organization_file_usage u SET space_files_bytes=u.org_drive_bytes+w.used+p.used,
          space_files_reserved_bytes=u.org_drive_reserved_bytes+w.reserved+p.reserved
          FROM workspace w, personal p WHERE u.organization_id=$1")
        .bind(org).execute(db).await?;
    Ok(())
}

async fn lock_gc_org(db: &mut PgConnection, org: Uuid, exclusive: bool) -> sqlx::Result<()> {
    let stmt = if exclusive {
        "SELECT id FROM organizations WHERE id=$1 FOR UPDATE"
    } else {
        "SELECT id FROM organizations WHERE id=$1 FOR KEY SHARE"
    };
    sqlx::query_scalar::<_, Uuid>(stmt)
        .bind(org)
        .fetch_one(db)
        .await?;
    Ok(())
}

async fn lock_gc_personal(db: &mut PgConnection, scope: FileNamespace) -> sqlx::Result<bool> {
    if let Some(owner) = scope.owner() {
        return Ok(sqlx::query_scalar::<_, Uuid>("SELECT account_id FROM organization_members WHERE (organization_id,account_id)=($1,$2) FOR NO KEY UPDATE")
            .bind(scope.organization_id).bind(owner).fetch_optional(db).await?.is_some());
    }
    Ok(true)
}

pub(super) async fn locked_workspace_deleted(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<Option<bool>> {
    Ok(sqlx::query_scalar(
        "SELECT status = 'deleted' FROM workspaces WHERE (organization_id, id) = ($1,$2) FOR UPDATE",
    ).bind(scope.organization_id).bind(scope.workspace_id).fetch_optional(db).await?)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Instant, files_maintenance_unit_deadline};

    #[test]
    fn file_accounting_reserves_work_and_checkpoint_budget() {
        let now = Instant::now();
        assert_eq!(
            files_maintenance_unit_deadline(now + Duration::from_millis(2_499), now),
            None
        );
        assert_eq!(
            files_maintenance_unit_deadline(now + Duration::from_millis(2_500), now),
            Some(now + Duration::from_secs(2)),
        );
    }
}
