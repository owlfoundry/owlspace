//! Durable mark, lease, external delete, and retry. No payload I/O holds a transaction.

use std::collections::HashSet;

use sqlx::PgConnection;
use time::{Duration, OffsetDateTime};
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

use crate::{
    authority::{AuthorityError, lock_busy},
    jobs::scan::{Queue, Scan},
};

use super::{
    FileError, Result, SpaceFiles, SpaceVersion, VersionRef, WorkspaceScope,
    intents::{self, Outcome, UploadRow},
    store::{COPY_TIMEOUT, StoreError},
};

const FILE_PASS_BUDGET: std::time::Duration = std::time::Duration::from_secs(5);

pub(crate) async fn enqueue(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    key: &str,
    not_before: OffsetDateTime,
) -> Result<()> {
    mark(db, scope, key, not_before, None).await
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
    scope: WorkspaceScope,
    key: &str,
    now: OffsetDateTime,
    expires: OffsetDateTime,
    local: bool,
) -> Result<()> {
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
    scope: WorkspaceScope,
    key: &str,
    not_before: OffsetDateTime,
    recheck_at: Option<OffsetDateTime>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO blob_gc_jobs (storage_key, organization_id, workspace_id, not_before, recheck_at)
        VALUES ($1,$2,$3,$4,$5) ON CONFLICT (storage_key) DO NOTHING",
    )
    .bind(key)
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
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
    sqlx::query(
        "UPDATE workspace_usage SET space_files_bytes = 0, space_files_reserved_bytes = 0,
            chat_files_bytes = 0, chat_files_reserved_bytes = 0
        WHERE (organization_id, workspace_id) = ($1,$2)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .execute(db)
    .await?;
    Ok(())
}

// Only the tombstone worker retires a deleted Workspace's payloads. Accounting was
// refunded when the Workspace became inaccessible, so this does not adjust usage.
async fn queue_workspace_payloads(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    limit: i64,
) -> Result<bool> {
    let now = intents::now(db).await?;
    let rows: Vec<(String, Option<String>, OffsetDateTime, bool)> = sqlx::query_as("WITH batch AS (
        SELECT intent_id FROM upload_intents WHERE (organization_id,workspace_id)=($1,$2)
        AND status IN ('pending','publishing') ORDER BY intent_id LIMIT $3 FOR UPDATE
    ) UPDATE upload_intents i SET status='cancelled',local_copy_reserved=i.local_copy_reserved AND i.candidate_key IS NOT NULL
      FROM batch b WHERE i.intent_id=b.intent_id RETURNING i.stage_key,i.candidate_key,i.expires_at,i.local_copy_reserved")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(limit).fetch_all(&mut *db).await?;
    for (stage, candidate, expires, local) in &rows {
        enqueue(db, scope, stage, *expires).await?;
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

#[derive(sqlx::FromRow)]
struct ExpiryCandidate {
    organization_id: Uuid,
    workspace_id: Uuid,
}

#[derive(sqlx::FromRow)]
struct GcJob {
    storage_key: String,
    organization_id: Uuid,
    workspace_id: Uuid,
}

impl GcJob {
    const fn scope(&self) -> WorkspaceScope {
        WorkspaceScope {
            organization_id: self.organization_id,
            workspace_id: self.workspace_id,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FileJobs {
    pub processed: u64,
    pub next_wake_at: Option<OffsetDateTime>,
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
            Err(_) => Some(OffsetDateTime::now_utc()),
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
        let mut busy = HashSet::new();
        self.retire_workspace_payloads(i64::from(limit), &mut busy)
            .await?;
        // Yield at a row boundary to checkpoint expiry before handing off to blob GC.
        let expiry_deadline = deadline - FILE_PASS_BUDGET / 2;
        self.expire_intents(limit, expiry_deadline, &mut busy, processed)
            .await?;
        let retry = self
            .collect_due_blobs(limit, deadline, &mut busy, processed)
            .await?;
        let next: Option<OffsetDateTime> = sqlx::query_scalar(
            "SELECT LEAST(
            (SELECT MIN(expires_at) FROM upload_intents WHERE status IN ('pending', 'publishing')),
            (SELECT MIN(GREATEST(not_before, lease_until)) FROM blob_gc_jobs),
            (SELECT MIN(deleted_at) FROM workspaces WHERE status='deleted' AND files_retired_at IS NULL))",
        ).fetch_one(&self.pool).await?;
        if retry || !busy.is_empty() {
            let now = OffsetDateTime::now_utc();
            let retry_at = now + Duration::seconds(1);
            return Ok(Some(
                next.filter(|&at| at > now)
                    .map_or(retry_at, |at| at.min(retry_at)),
            ));
        }
        Ok(next)
    }

    async fn collect_due_blobs(
        &self,
        mut remaining: u32,
        deadline: Instant,
        busy: &mut HashSet<(Uuid, Uuid)>,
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
                .page::<GcJob>(&self.pool, ",storage_key", remaining.min(visits))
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
                let scope = (job.organization_id, job.workspace_id);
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
            WHERE (organization_id, workspace_id, storage_key, lease_until) = ($1,$2,$3,$4)")
            .bind(job.organization_id).bind(job.workspace_id).bind(&job.storage_key).bind(lease)
            .bind(error.to_string()).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    pub(super) async fn reclaim_local_stage(&self, scope: WorkspaceScope, key: &str) {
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
                DELETE FROM blob_gc_jobs WHERE (organization_id,workspace_id,storage_key)=($1,$2,$3)
                RETURNING storage_key
            ) UPDATE upload_intents SET local_stage_reserved=false FROM removed
              WHERE (organization_id,workspace_id,stage_key)=($1,$2,removed.storage_key)
              AND status='cancelled' AND local_stage_reserved",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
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
              WHERE (organization_id, workspace_id, storage_key, lease_until) = ($1,$2,$3,$4) AND recheck_at IS NOT NULL RETURNING 1
            ), removed AS (
              DELETE FROM blob_gc_jobs WHERE (organization_id, workspace_id, storage_key, lease_until) = ($1,$2,$3,$4)
              AND recheck_at IS NULL RETURNING storage_key
            ), released AS (
              UPDATE upload_intents i SET local_stage_reserved = local_stage_reserved AND stage_key<>r.storage_key,
                  local_copy_reserved = local_copy_reserved AND candidate_key IS DISTINCT FROM r.storage_key
              FROM removed r WHERE (i.organization_id,i.workspace_id)=($1,$2)
                AND ((i.stage_key=r.storage_key AND i.local_stage_reserved) OR (i.candidate_key=r.storage_key AND i.local_copy_reserved))
            ) SELECT (SELECT count(*) FROM rescheduled) + (SELECT count(*) FROM removed)")
            .bind(job.organization_id).bind(job.workspace_id).bind(&job.storage_key).bind(lease).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(count.cast_unsigned())
    }

    async fn retire_workspace_payloads(
        &self,
        limit: i64,
        busy: &mut HashSet<(Uuid, Uuid)>,
    ) -> Result<()> {
        let mut tx = self.gc_transaction().await?;
        let workspace: Option<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT organization_id,id FROM workspaces
            WHERE status='deleted' AND files_retired_at IS NULL
            ORDER BY deleted_at,organization_id,id LIMIT 1 FOR UPDATE SKIP LOCKED",
        )
        .fetch_optional(&mut *tx)
        .await?;
        let Some((organization_id, workspace_id)) = workspace else {
            return Ok(());
        };
        let scope = WorkspaceScope {
            organization_id,
            workspace_id,
        };
        match queue_workspace_payloads(&mut tx, scope, limit).await {
            Ok(done) => {
                if done {
                    sqlx::query("UPDATE workspaces SET files_retired_at=statement_timestamp() WHERE (organization_id,id)=($1,$2)")
                        .bind(organization_id).bind(workspace_id).execute(&mut *tx).await?;
                }
                tx.commit().await?;
            }
            Err(FileError::Database(error)) if lock_busy(&error) => {
                busy.insert((organization_id, workspace_id));
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    async fn expire_intents(
        &self,
        mut remaining: u32,
        deadline: Instant,
        busy: &mut HashSet<(Uuid, Uuid)>,
        processed: &mut u64,
    ) -> Result<()> {
        let mut scan = Scan::open(&self.pool, Queue::FileIntent).await?;
        let mut visited = HashSet::new();
        let mut visits = remaining.saturating_add(32);
        'scan: while remaining > 0 && visits > 0 && Instant::now() < deadline {
            let candidates = scan
                .page::<ExpiryCandidate>(&self.pool, "", remaining.min(visits))
                .await?;
            if candidates.is_empty() {
                break;
            }
            for (
                key,
                ExpiryCandidate {
                    organization_id,
                    workspace_id,
                },
            ) in candidates
            {
                if remaining == 0 || Instant::now() >= deadline {
                    break 'scan;
                }
                scan.advance(key);
                visits -= 1;
                let pair = (organization_id, workspace_id);
                if busy.contains(&pair) || !visited.insert(pair) {
                    continue;
                }
                let scope = WorkspaceScope {
                    organization_id,
                    workspace_id,
                };
                match self.expire_scope(scope, i64::from(remaining)).await {
                    Ok(count) => {
                        remaining -= u32::try_from(count).expect("bounded expiry batch");
                        *processed += count.cast_unsigned();
                    }
                    Err(FileError::Database(error)) if lock_busy(&error) => {
                        busy.insert(pair);
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        scan.save(&self.pool, !busy.is_empty()).await?;
        Ok(())
    }

    async fn expire_scope(&self, scope: WorkspaceScope, limit: i64) -> Result<i64> {
        let mut tx = self.gc_transaction().await?;
        if locked_workspace_deleted(&mut tx, scope)
            .await?
            .is_none_or(|deleted| deleted)
        {
            return Ok(0);
        }
        intents::usage(&mut tx, scope).await?;
        let changes = super::StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let now = intents::now(&mut tx).await?;
        let expired: Vec<UploadRow> = sqlx::query_as("SELECT * FROM upload_intents WHERE (organization_id, workspace_id) = ($1,$2)
            AND expires_at <= $3 AND status IN ('pending', 'publishing') ORDER BY intent_id LIMIT $4 FOR UPDATE")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(now).bind(limit).fetch_all(&mut *tx).await?;
        for intent in &expired {
            intents::finish(&mut tx, scope, intent, Outcome::Expire, now).await?;
        }
        changes.commit(tx, &self.authority).await?;
        Ok(i64::try_from(expired.len()).expect("bounded intent expiry"))
    }

    async fn lease_blob(&self, job: &GcJob) -> Result<Option<OffsetDateTime>> {
        let scope = job.scope();
        let mut tx = self.gc_transaction().await?;
        let Some(deleted_workspace) = locked_workspace_deleted(&mut tx, scope).await? else {
            return Ok(None);
        };
        let now = intents::now(&mut tx).await?;
        let active_intent: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM upload_intents
            WHERE (organization_id, workspace_id) = ($1,$2) AND status IN ('pending','publishing') AND (stage_key = $3 OR candidate_key = $3))")
            .bind(job.organization_id).bind(job.workspace_id).bind(&job.storage_key).fetch_one(&mut *tx).await?;
        let version: Option<(Uuid, Uuid, Option<OffsetDateTime>, Option<OffsetDateTime>)> = sqlx::query_as("SELECT path_id, version_id, deleted_at, read_pinned_until
            FROM space_file_versions WHERE (organization_id, workspace_id, storage_key) = ($1,$2,$3)")
            .bind(job.organization_id).bind(job.workspace_id).bind(&job.storage_key).fetch_optional(&mut *tx).await?;
        let mut blocked = active_intent
            || (!deleted_workspace
                && self
                    .references
                    .chat_live(&mut tx, scope, &job.storage_key)
                    .await?);
        let mut delay_until = None;
        if let Some((path_id, version_id, deleted_at, read_pin)) = version {
            blocked |= deleted_at.is_none()
                || (!deleted_workspace
                    && self
                        .references
                        .card_pinned(
                            &mut tx,
                            scope,
                            VersionRef {
                                path_id,
                                version_id,
                            },
                        )
                        .await?);
            delay_until = read_pin.filter(|pin| *pin > now);
        }
        if blocked || delay_until.is_some() {
            let until = delay_until.unwrap_or(now + Duration::hours(6));
            sqlx::query("UPDATE blob_gc_jobs SET not_before = $5
                WHERE (organization_id, workspace_id, storage_key) = ($1,$2,$3) AND not_before <= $4 AND (lease_until IS NULL OR lease_until <= $4)")
                .bind(job.organization_id).bind(job.workspace_id).bind(&job.storage_key).bind(now).bind(until).execute(&mut *tx).await?;
            tx.commit().await?;
            return Ok(None);
        }
        let lease = sqlx::query_scalar("UPDATE blob_gc_jobs SET lease_until = $5, attempts = attempts + 1
            WHERE (organization_id, workspace_id, storage_key) = ($1,$2,$3) AND not_before <= $4 AND (lease_until IS NULL OR lease_until <= $4)
            RETURNING lease_until")
            .bind(job.organization_id).bind(job.workspace_id).bind(&job.storage_key).bind(now).bind(now + Duration::minutes(2))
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
            return self.prune_intents(scope, cutoff, limit, maintenance).await;
        }
        intents::usage(&mut tx, scope).await?;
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
        sqlx::query("UPDATE workspace_usage SET
            space_files_bytes = (SELECT COALESCE(sum(size_bytes), 0) FROM space_file_versions
                WHERE (organization_id, workspace_id) = ($1,$2) AND deleted_at IS NULL),
            space_files_reserved_bytes = (SELECT COALESCE(sum(declared_size_bytes), 0) FROM upload_intents
                WHERE (organization_id, workspace_id) = ($1,$2) AND pool = 'space_files' AND status IN ('pending','publishing')),
            chat_files_reserved_bytes = (SELECT COALESCE(sum(declared_size_bytes), 0) FROM upload_intents
                WHERE (organization_id, workspace_id) = ($1,$2) AND pool = 'chat_files' AND status IN ('pending','publishing')),
            chat_files_bytes = $3 WHERE (organization_id, workspace_id) = ($1,$2)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(chat_bytes).execute(&mut *tx).await?;
        let cleanup = !versions.is_empty() || !expired_chat.is_empty();
        let full = versions.len() == batch as usize || expired_chat.len() == batch as usize;
        self.retire_versions(&mut tx, scope, versions, now).await?;
        enqueue_batch(&mut tx, scope, &expired_chat, now).await?;
        changes.commit(tx, &self.authority).await?;
        if cleanup {
            crate::jobs::record_committed_wake(now);
        }
        Ok(self
            .prune_intents(scope, cutoff, limit, maintenance)
            .await?
            || full)
    }

    async fn prune_intents(
        &self,
        scope: WorkspaceScope,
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
        if locked_workspace_deleted(&mut tx, scope).await?.is_none() {
            return Ok(false);
        }
        let removed = sqlx::query("DELETE FROM upload_intents WHERE (organization_id, workspace_id) = ($1,$2)
            AND intent_id IN (SELECT intent_id FROM upload_intents WHERE (organization_id, workspace_id) = ($1,$2)
                AND status NOT IN ('pending','publishing') AND NOT (local_stage_reserved OR local_copy_reserved) AND GREATEST(created_at, expires_at, admitted_at) < $3
                ORDER BY intent_id LIMIT $4 FOR UPDATE)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(cutoff).bind(limit).execute(&mut *tx).await?.rows_affected();
        tx.commit().await?;
        Ok(removed == limit.cast_unsigned())
    }

    pub(crate) async fn maintain_files(
        &self,
        cutoff: OffsetDateTime,
        batch: u32,
    ) -> sqlx::Result<(u64, u64, bool, bool)> {
        let limit = i64::from(batch);
        let (organization_id, workspace_id, mut revisit, mut retry): (Uuid, Uuid, bool, bool) = sqlx::query_as(
            "SELECT organization_id, workspace_id, needs_revisit, needs_retry FROM file_maintenance_cursor WHERE singleton",
        ).fetch_one(&self.pool).await?;
        let mut scopes: Vec<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT organization_id, id FROM workspaces WHERE (organization_id, id) > ($1,$2)
             ORDER BY organization_id, id LIMIT $3",
        )
        .bind(organization_id)
        .bind(workspace_id)
        .bind(limit + 1)
        .fetch_all(&self.pool)
        .await?;
        let mut more_scopes = scopes.len() > batch as usize;
        if more_scopes {
            scopes.pop();
        }
        let mut next = (organization_id, workspace_id);
        let deadline = Instant::now() + std::time::Duration::from_millis(1200);
        let mut processed = 0;
        let mut failed = 0;
        for (index, (organization_id, workspace_id)) in scopes.into_iter().enumerate() {
            if index != 0 && Instant::now() >= deadline {
                more_scopes = true;
                break;
            }
            next = (organization_id, workspace_id);
            let scope = WorkspaceScope {
                organization_id,
                workspace_id,
            };
            match self.reconcile_usage_batch(scope, 50, Some(cutoff)).await {
                Ok(full) => {
                    processed += 1;
                    revisit |= full;
                }
                Err(
                    FileError::Database(error)
                    | FileError::Authority(AuthorityError::Database(error)),
                ) if lock_busy(&error) => {
                    retry = true;
                    tracing::debug!(%organization_id, %workspace_id, skipped_busy = 1, "file accounting authority busy");
                }
                Err(error) => {
                    failed += 1;
                    retry = true;
                    tracing::warn!(%organization_id, %workspace_id, ?error, "file accounting maintenance failed");
                }
            }
        }
        // The maintenance lease owns a slice. Save only after the selected range
        // was visited; a crash before this save repeats an idempotent batch.
        if !more_scopes {
            next = (Uuid::nil(), Uuid::nil());
        }
        sqlx::query("UPDATE file_maintenance_cursor SET organization_id=$1,workspace_id=$2,needs_revisit=$3,needs_retry=$4 WHERE singleton")
            .bind(next.0).bind(next.1).bind(more_scopes && revisit).bind(more_scopes && retry).execute(&self.pool).await?;
        Ok((
            processed,
            failed,
            more_scopes || revisit,
            !more_scopes && retry,
        ))
    }
}

async fn locked_workspace_deleted(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<Option<bool>> {
    Ok(sqlx::query_scalar(
        "SELECT status = 'deleted' FROM workspaces WHERE (organization_id, id) = ($1,$2) FOR UPDATE",
    ).bind(scope.organization_id).bind(scope.workspace_id).fetch_optional(db).await?)
}
