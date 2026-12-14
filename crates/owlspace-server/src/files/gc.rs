//! Durable mark, lease, external delete, and retry. No payload I/O holds a transaction.

use sqlx::PgConnection;
use time::{Duration, OffsetDateTime};
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

use super::{
    Result, SpaceFiles, SpaceVersion, VersionRef, WorkspaceScope,
    intents::{self, Outcome, UploadRow},
    store::{COPY_TIMEOUT, StoreError},
};

const BLOB_PASS_BUDGET: std::time::Duration = std::time::Duration::from_secs(5);

pub(crate) async fn enqueue(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    key: &str,
    not_before: OffsetDateTime,
) -> Result<()> {
    mark(db, scope, key, not_before, None).await
}

pub(super) async fn enqueue_uncertain_copy(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    key: &str,
    not_before: OffsetDateTime,
) -> Result<()> {
    // Client timeout is not evidence that the store stopped processing the CopyObject request.
    mark(
        db,
        scope,
        key,
        not_before,
        Some(not_before + Duration::days(1)),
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

/// The caller owns the Organization and Workspace fences. Reclaim metadata and quota before
/// commit; stage jobs still wait for any previously issued upload target to expire.
pub(crate) async fn retire_deleted_workspace(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> std::result::Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE workspace_usage SET space_files_bytes = 0, space_files_reserved_bytes = 0,
            chat_files_bytes = 0, chat_files_reserved_bytes = 0
        WHERE (organization_id, workspace_id) = ($1,$2)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .execute(&mut *db)
    .await?;
    let cancelled: Vec<(String, Option<String>, OffsetDateTime)> = sqlx::query_as(
        "UPDATE upload_intents SET status = 'cancelled'
        WHERE (organization_id, workspace_id) = ($1,$2) AND status IN ('pending','publishing')
        RETURNING stage_key,candidate_key,expires_at",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_all(&mut *db)
    .await?;
    sqlx::query(
        "UPDATE space_paths SET current_version_id = NULL, updated_at = statement_timestamp()
        WHERE (organization_id, workspace_id) = ($1,$2) AND current_version_id IS NOT NULL",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .execute(&mut *db)
    .await?;
    let now: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut *db)
        .await?;
    let mut jobs: Vec<(String, OffsetDateTime, Option<OffsetDateTime>)> = sqlx::query_as(
        "UPDATE space_file_versions SET deleted_at = $3, retirement_requested_at = COALESCE(retirement_requested_at,$3)
        WHERE (organization_id, workspace_id) = ($1,$2) AND deleted_at IS NULL
        RETURNING storage_key, GREATEST($3,read_pinned_until), NULL::timestamptz",
    ).bind(scope.organization_id).bind(scope.workspace_id).bind(now).fetch_all(&mut *db).await?;
    let attachments: Vec<String> = sqlx::query_scalar(
        "UPDATE attachments SET deleted_at = $3
        WHERE (organization_id,workspace_id) = ($1,$2) AND deleted_at IS NULL RETURNING storage_key",
    ).bind(scope.organization_id).bind(scope.workspace_id).bind(now).fetch_all(&mut *db).await?;
    jobs.extend(attachments.into_iter().map(|key| (key, now, None)));
    for (stage, candidate, expires) in cancelled {
        jobs.push((stage, expires, None));
        if let Some(candidate) = candidate {
            let after_copy =
                expires.max(now) + Duration::try_from(COPY_TIMEOUT).expect("fixed COPY_TIMEOUT");
            jobs.push((candidate, after_copy, Some(after_copy + Duration::days(1))));
        }
    }
    let mut keys = Vec::with_capacity(jobs.len());
    let mut deadlines = Vec::with_capacity(jobs.len());
    let mut rechecks = Vec::with_capacity(jobs.len());
    for (key, deadline, recheck) in jobs {
        keys.push(key);
        deadlines.push(deadline);
        rechecks.push(recheck);
    }
    sqlx::query("INSERT INTO blob_gc_jobs (storage_key,organization_id,workspace_id,not_before,recheck_at)
        SELECT key,$1,$2,deadline,recheck FROM unnest($3::text[],$4::timestamptz[],$5::timestamptz[]) AS jobs(key,deadline,recheck)
        ORDER BY key ON CONFLICT (storage_key) DO NOTHING")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(keys).bind(deadlines).bind(rechecks)
        .execute(db).await?;
    Ok(())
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
        let limit = i64::from(batch.clamp(1, 1000));
        let mut processed = self.expire_intents(limit).await?;
        let deadline = Instant::now() + BLOB_PASS_BUDGET;
        let candidates: Vec<GcJob> = sqlx::query_as("SELECT storage_key, organization_id, workspace_id FROM blob_gc_jobs
            WHERE not_before <= clock_timestamp() AND (lease_until IS NULL OR lease_until <= clock_timestamp())
            ORDER BY not_before, storage_key LIMIT $1")
            .bind(limit).fetch_all(&self.pool).await?;
        for job in candidates {
            if Instant::now() >= deadline {
                break;
            }
            if let Some(lease) = self.lease_blob(&job).await? {
                let result = if Instant::now() >= deadline {
                    Err(StoreError::Timeout)
                } else {
                    timeout_at(deadline, self.store.delete(&job.storage_key))
                        .await
                        .unwrap_or(Err(StoreError::Timeout))
                };
                let error = result.err();
                if let Some(error) = error {
                    tracing::warn!(%error, key = %job.storage_key, "retrying file payload GC");
                    sqlx::query("UPDATE blob_gc_jobs SET lease_until = NULL, last_error = $5,
                        not_before = clock_timestamp() + make_interval(secs => LEAST(3600, 5 * (1 << LEAST(attempts, 10))))
                        WHERE (organization_id, workspace_id, storage_key, lease_until) = ($1,$2,$3,$4)")
                        .bind(job.organization_id).bind(job.workspace_id).bind(&job.storage_key).bind(lease)
                        .bind(error.to_string()).execute(&self.pool).await?;
                } else {
                    processed += self.complete_blob(&job, lease).await?;
                }
            }
        }
        let next_wake_at = sqlx::query_scalar(
            "SELECT LEAST(
            (SELECT MIN(expires_at) FROM upload_intents WHERE status IN ('pending', 'publishing')),
            (SELECT MIN(GREATEST(not_before, lease_until)) FROM blob_gc_jobs))",
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(FileJobs {
            processed,
            next_wake_at,
        })
    }

    async fn complete_blob(&self, job: &GcJob, lease: OffsetDateTime) -> Result<u64> {
        // Keep a durable second sweep for uncertain copies, even when the first delete found no object.
        let rows = sqlx::query("WITH rescheduled AS (
              UPDATE blob_gc_jobs SET not_before = GREATEST(recheck_at, clock_timestamp() + interval '1 hour'), lease_until = NULL, recheck_at = NULL, last_error = NULL
              WHERE (organization_id, workspace_id, storage_key, lease_until) = ($1,$2,$3,$4) AND recheck_at IS NOT NULL RETURNING 1
            ), removed AS (
              DELETE FROM blob_gc_jobs WHERE (organization_id, workspace_id, storage_key, lease_until) = ($1,$2,$3,$4)
              AND recheck_at IS NULL RETURNING 1
            ) SELECT 1 FROM rescheduled UNION ALL SELECT 1 FROM removed")
            .bind(job.organization_id).bind(job.workspace_id).bind(&job.storage_key).bind(lease).fetch_all(&self.pool).await?;
        Ok(rows.len() as u64)
    }

    async fn expire_intents(&self, limit: i64) -> Result<u64> {
        let scopes: Vec<(Uuid, Uuid)> = sqlx::query_as("SELECT organization_id, workspace_id FROM upload_intents
            WHERE expires_at <= clock_timestamp() AND status IN ('pending', 'publishing')
            GROUP BY organization_id, workspace_id ORDER BY min(expires_at), organization_id, workspace_id LIMIT $1")
            .bind(limit).fetch_all(&self.pool).await?;
        let mut remaining = limit;
        for (organization_id, workspace_id) in scopes {
            if remaining == 0 {
                break;
            }
            let scope = WorkspaceScope {
                organization_id,
                workspace_id,
            };
            let mut tx = self.begin().await?;
            if locked_workspace_deleted(&mut tx, scope).await?.is_none() {
                continue;
            }
            intents::usage(&mut tx, scope).await?;
            let changes = super::StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
            let now = intents::now(&mut tx).await?;
            let expired: Vec<UploadRow> = sqlx::query_as("SELECT * FROM upload_intents WHERE (organization_id, workspace_id) = ($1,$2)
                AND expires_at <= $3 AND status IN ('pending', 'publishing') ORDER BY intent_id LIMIT $4 FOR UPDATE")
                .bind(organization_id).bind(workspace_id).bind(now).bind(remaining).fetch_all(&mut *tx).await?;
            for intent in &expired {
                intents::finish(&mut tx, scope, intent, Outcome::Expire, now).await?;
            }
            changes.commit(tx, &self.authority).await?;
            remaining -= i64::try_from(expired.len()).unwrap_or(remaining);
        }
        Ok((limit - remaining).cast_unsigned())
    }

    async fn lease_blob(&self, job: &GcJob) -> Result<Option<OffsetDateTime>> {
        let scope = job.scope();
        let mut tx = self.begin().await?;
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
        self.reconcile_usage_batch(scope, 1000).await
    }

    async fn reconcile_usage_batch(&self, scope: WorkspaceScope, batch: u32) -> Result<()> {
        let limit = i64::from(batch);
        let mut tx = self.begin().await?;
        self.authority
            .lock_org(&mut tx, scope.organization_id)
            .await?;
        let limits = self
            .authority
            .file_limits(&mut tx, scope.organization_id)
            .await?;
        let Some(deleted) = locked_workspace_deleted(&mut tx, scope).await? else {
            return Ok(());
        };
        let now = intents::now(&mut tx).await?;
        // Operation outcomes are retained at least through the configured churn window.
        let cutoff = now - limits.chat_churn_window.max(Duration::days(1));
        if deleted {
            tx.commit().await?;
            return self.prune_intents(scope, cutoff, limit).await;
        }
        intents::usage(&mut tx, scope).await?;
        let changes = super::StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let versions: Vec<SpaceVersion> = sqlx::query_as("SELECT * FROM space_file_versions
            WHERE (organization_id, workspace_id) = ($1,$2) AND retirement_requested_at IS NOT NULL AND deleted_at IS NULL
            ORDER BY path_id, version_id LIMIT $3 FOR UPDATE")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(limit).fetch_all(&mut *tx).await?;
        let mut expired_chat = if let Some(retention) = limits.chat_retention {
            self.references
                .expire_chat(&mut tx, scope, now - retention, batch)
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
        self.retire_versions(&mut tx, scope, versions, now).await?;
        expired_chat.sort_unstable();
        for key in expired_chat {
            enqueue(&mut tx, scope, &key, now).await?;
        }
        changes.commit(tx, &self.authority).await?;
        self.prune_intents(scope, cutoff, limit).await?;
        Ok(())
    }

    async fn prune_intents(
        &self,
        scope: WorkspaceScope,
        cutoff: OffsetDateTime,
        limit: i64,
    ) -> Result<()> {
        let mut tx = self.begin().await?;
        if locked_workspace_deleted(&mut tx, scope).await?.is_none() {
            return Ok(());
        }
        sqlx::query("DELETE FROM upload_intents WHERE (organization_id, workspace_id) = ($1,$2)
            AND intent_id IN (SELECT intent_id FROM upload_intents WHERE (organization_id, workspace_id) = ($1,$2)
                AND status NOT IN ('pending','publishing') AND GREATEST(created_at, expires_at, admitted_at) < $3
                ORDER BY intent_id LIMIT $4 FOR UPDATE)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(cutoff).bind(limit).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn maintain_files(&self, batch: u32) -> sqlx::Result<(u64, u64)> {
        let limit = i64::from(batch);
        let mut tx = self.pool.begin().await?;
        let Some((organization_id, workspace_id)) = sqlx::query_as::<_, (Uuid, Uuid)>(
            "SELECT organization_id, workspace_id FROM file_maintenance_cursor
             WHERE singleton FOR UPDATE SKIP LOCKED",
        )
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok((0, 0));
        };
        let mut scopes: Vec<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT organization_id, id FROM workspaces WHERE (organization_id, id) > ($1,$2)
             ORDER BY organization_id, id LIMIT $3",
        )
        .bind(organization_id)
        .bind(workspace_id)
        .bind(limit + 1)
        .fetch_all(&mut *tx)
        .await?;
        // Reserve the range before reconciliation so replicas do not hold the
        // cursor lock through workspace transactions. Wrap after the last range.
        let next = if scopes.len() > batch as usize {
            scopes.pop();
            *scopes.last().expect("positive maintenance batch")
        } else {
            (Uuid::nil(), Uuid::nil())
        };
        sqlx::query("UPDATE file_maintenance_cursor SET organization_id=$1, workspace_id=$2 WHERE singleton")
            .bind(next.0).bind(next.1).execute(&mut *tx).await?;
        tx.commit().await?;

        let mut processed = 0;
        let mut failed = 0;
        for (organization_id, workspace_id) in scopes {
            let scope = WorkspaceScope {
                organization_id,
                workspace_id,
            };
            match self.reconcile_usage_batch(scope, batch).await {
                Ok(()) => processed += 1,
                Err(error) => {
                    failed += 1;
                    tracing::warn!(%organization_id, %workspace_id, ?error, "file accounting maintenance failed");
                }
            }
        }
        Ok((processed, failed))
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
