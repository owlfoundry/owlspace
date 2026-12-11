//! Temporary payload accounting shared by Card comments and Channel messages.

use sqlx::{PgConnection, Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::{
    Access, FileActor, FileCaller, FileError, FileFuture, FileLimits, Result, SpaceFiles,
    SpaceVersion, Upload, UploadIntent, VersionRef, WorkspaceScope, canonical_path, find_path, gc,
    intents::{self, Outcome, Pool, Reservation, UploadRow},
    quota, version_by_ref,
};

/// An attachment's durable payload metadata. Its owner determines visibility and mutability.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct ChatFile {
    pub attachment_id: Uuid,
    pub storage_key: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub content_type: String,
    pub created_at: OffsetDateTime,
    pub visible: bool,
}

#[derive(Debug, serde::Serialize)]
pub struct AttachmentUpload {
    pub intent_id: Uuid,
    pub filename: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct AttachmentInfo {
    pub id: Uuid,
    pub filename: String,
    pub size_bytes: i64,
    pub content_type: String,
    pub created_at: OffsetDateTime,
    pub available: bool,
}

pub(crate) fn valid_filename(filename: &str) -> bool {
    !filename.trim().is_empty() && filename.len() <= 255 && !filename.chars().any(char::is_control)
}

/// Transaction-local owner side of publication. Implementations serialize reference changes
/// under the Workspace fence, and must perform the owner write and attachment insert together.
/// All implementations must use the supplied transaction or connection and perform no external I/O.
pub trait ChatOwner: Send + Sync {
    /// Discover all additional account IDs before acquiring the Organization or Workspace fence.
    fn account_locks<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _scope: WorkspaceScope,
    ) -> FileFuture<'a, Vec<Uuid>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    /// Check visibility and current posting authority before returning a write-policy error.
    /// This check does not consume an idempotency key or check an already-consumed revision.
    fn authorize_before_admission_error<'a>(
        &'a self,
        _tx: &'a mut Transaction<'_, Postgres>,
        _scope: WorkspaceScope,
    ) -> FileFuture<'a, ()> {
        Box::pin(std::future::ready(Ok(())))
    }

    /// Check current owner mutation authority and return the existing attachment count.
    fn check_attach<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
        owner_operation: &'a str,
    ) -> FileFuture<'a, usize>;
    /// Enumerate live attachments across BOTH owner types, including currently hidden rows.
    fn live<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
        _actor: FileActor,
    ) -> FileFuture<'a, Vec<ChatFile>> {
        Box::pin(crate::kanban::attachments::live(db, scope))
    }
    /// Tombstone the selected attachment IDs, taking row locks in ID order.
    fn tombstone<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
        ids: &'a [Uuid],
        at: OffsetDateTime,
    ) -> FileFuture<'a, ()> {
        Box::pin(async move {
            crate::kanban::attachments::tombstone(db, scope, ids, at).await?;
            Ok(())
        })
    }
    /// Create or update the owner and associate all published attachments atomically.
    fn attach<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
        owner_operation: &'a str,
        files: &'a [ChatFile],
    ) -> FileFuture<'a, ()>;
    /// Populate the owner response for a committed retry before checking mutable revisions/intents.
    fn replay<'a>(
        &'a self,
        _tx: &'a mut Transaction<'_, Postgres>,
        _scope: WorkspaceScope,
        _actor: FileActor,
    ) -> FileFuture<'a, bool> {
        Box::pin(std::future::ready(Ok(false)))
    }
    /// Flush owner projections after quota and blob GC writes and before the final commit.
    fn finish<'a>(
        &'a self,
        _tx: &'a mut Transaction<'_, Postgres>,
        _scope: WorkspaceScope,
        _actor: FileActor,
    ) -> FileFuture<'a, ()> {
        Box::pin(std::future::ready(Ok(())))
    }
    /// Return a live attachment only after checking current read access to its owner.
    fn readable<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
        id: Uuid,
    ) -> FileFuture<'a, Option<ChatFile>>;
}

impl SpaceFiles {
    /// Reserve temporary staging capacity, without evicting any attachment.
    pub async fn create_chat_upload_intent(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        owner: &dyn ChatOwner,
        owner_operation: &str,
        upload: Upload<'_>,
    ) -> Result<UploadIntent> {
        upload.validate()?;
        validate_operation(owner_operation)?;
        let (mut tx, actor, limits) = self
            .fenced_with_source(caller, scope, Access::Write, None, Some(owner))
            .await?;
        let existing = owner
            .check_attach(&mut tx, scope, actor, owner_operation)
            .await?;
        check_count(limits, existing, 1)?;
        let usage = intents::usage(&mut tx, scope).await?;
        let now = intents::now(&mut tx).await?;
        let intent = if let Some(prior) =
            intents::by_operation(&mut tx, scope, actor, Pool::ChatFiles, upload.operation_id)
                .await?
        {
            upload.check_replay(&prior)?;
            check_operation(&prior, owner_operation)?;
            prior
        } else {
            validate_limits(limits)?;
            quota(
                "max_chat_file_size_bytes",
                limits.max_chat_file_size_bytes,
                0,
                upload.size_bytes,
            )?;
            // Other actors' pending reservations are not visible to this caller.
            if usage
                .chat_files_reserved_bytes
                .checked_add(upload.size_bytes)
                .is_none_or(|reserved| reserved > limits.chat_files_pool_bytes)
            {
                return Err(FileError::Quota {
                    limit: "chat_files_reserved_bytes",
                    max: limits.chat_files_pool_bytes,
                    current: None,
                });
            }
            let (account, principal) = actor.ids();
            let (pending, issued): (i64, i64) = sqlx::query_as("SELECT
                count(*) FILTER (WHERE status IN ('pending','publishing') AND expires_at > $4),
                count(*) FILTER (WHERE created_at > $5)
                FROM upload_intents WHERE organization_id = $1 AND pool = 'chat_files'
                  AND actor_account_id IS NOT DISTINCT FROM $2 AND actor_principal_id IS NOT DISTINCT FROM $3")
                .bind(scope.organization_id).bind(account).bind(principal).bind(now).bind(now - limits.chat_churn_window)
                .fetch_one(&mut *tx).await?;
            quota(
                "chat_pending_per_actor",
                limits.chat_pending_per_actor,
                pending,
                1,
            )?;
            quota(
                "chat_issuance_per_window",
                limits.chat_issuance_per_window,
                issued,
                1,
            )?;
            intents::insert(
                &mut tx,
                scope,
                Reservation {
                    pool: Pool::ChatFiles,
                    actor,
                    upload,
                    target: None,
                    owner_operation_id: Some(owner_operation),
                    expires_at: now + limits.chat_intent_ttl,
                },
            )
            .await?
        };
        intent.check_live(now, "pending")?;
        tx.commit().await?;
        self.upload_target(intent, now)
    }

    pub async fn cancel_chat_upload_intent(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        id: Uuid,
    ) -> Result<()> {
        self.cancel(caller, scope, id, Pool::ChatFiles, None).await
    }

    pub(crate) async fn cancel_chat_upload_for_owner(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        id: Uuid,
        operation_prefix: &str,
    ) -> Result<()> {
        self.cancel(
            caller,
            scope,
            id,
            Pool::ChatFiles,
            Some(super::UploadOwner::Chat { operation_prefix }),
        )
        .await
    }

    /// Verify the batch outside SQL, then admit the files and the owner write on one transaction.
    /// The owner adapter must not store staging or candidate keys independently.
    pub async fn publish_chat_uploads(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        owner: &dyn ChatOwner,
        owner_operation: &str,
        ids: &[Uuid],
    ) -> Result<Vec<ChatFile>> {
        validate_operation(owner_operation)?;
        let (mut tx, actor, limits) = self
            .fenced_with_source(caller, scope, Access::Write, None, Some(owner))
            .await?;
        if owner.replay(&mut tx, scope, actor).await? {
            return Ok(Vec::new());
        }
        validate_limits(limits)?;
        let existing = owner
            .check_attach(&mut tx, scope, actor, owner_operation)
            .await?;
        intents::usage(&mut tx, scope).await?;
        check_count(limits, existing, ids.len())?;
        let mut sorted = ids.to_vec();
        sorted.sort_unstable();
        if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(FileError::Invalid("duplicate Chat File intent"));
        }
        let mut claims = Vec::with_capacity(ids.len());
        for id in sorted {
            let intent = intents::locked(&mut tx, scope, id).await?;
            intent.check_owner(actor, Pool::ChatFiles)?;
            check_operation(&intent, owner_operation)?;
            claims.push(intents::claim(&mut tx, scope, intent).await?);
        }
        tx.commit().await?;
        let publication = ChatPublication {
            owner,
            operation: owner_operation,
            claims: &claims,
        };
        let result = self.admit_chat_uploads(caller, scope, publication).await;
        if result.is_err() {
            for claim in &claims {
                if let Err(error) = self.fail_claim(scope, claim).await {
                    tracing::warn!(intent_id = %claim.intent_id, %error, "failed to release Chat File reservation; expiry will retry");
                }
            }
        }
        result
    }

    async fn admit_chat_uploads(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        publication: ChatPublication<'_>,
    ) -> Result<Vec<ChatFile>> {
        let ChatPublication {
            owner,
            operation,
            claims,
        } = publication;
        let mut blobs = Vec::with_capacity(claims.len());
        for claim in claims {
            blobs.push(self.copy_claim(scope, claim, &claim.stage_key).await?);
        }
        let (mut tx, actor, limits) = self
            .fenced_with_source(caller, scope, Access::Write, None, Some(owner))
            .await?;
        if owner.replay(&mut tx, scope, actor).await? {
            return Ok(Vec::new());
        }
        validate_limits(limits)?;
        let existing = owner.check_attach(&mut tx, scope, actor, operation).await?;
        let usage = intents::usage(&mut tx, scope).await?;
        check_count(limits, existing, claims.len())?;
        let now = intents::now(&mut tx).await?;
        let mut intents = Vec::with_capacity(claims.len());
        let mut files = Vec::with_capacity(claims.len());
        let mut new_bytes = 0_i128;
        for (claim, blob) in claims.iter().zip(blobs) {
            let current = intents::locked(&mut tx, scope, claim.intent_id).await?;
            current.check_owner(actor, Pool::ChatFiles)?;
            check_operation(&current, operation)?;
            intents::confirm(&mut tx, scope, &current, claim).await?;
            quota(
                "max_chat_file_size_bytes",
                limits.max_chat_file_size_bytes,
                0,
                blob.size_bytes,
            )?;
            new_bytes += i128::from(blob.size_bytes);
            files.push(ChatFile {
                attachment_id: Uuid::new_v4(),
                storage_key: blob.storage_key,
                size_bytes: blob.size_bytes,
                sha256: blob.sha256,
                content_type: current.content_type.clone(),
                created_at: now,
                visible: true,
            });
            intents.push(current);
        }
        let mut available = owner.live(&mut tx, scope, actor).await?;
        let new_bytes = i64::try_from(new_bytes)
            .ok()
            .filter(|bytes| *bytes <= limits.chat_files_pool_bytes)
            .ok_or(FileError::Quota {
                limit: "chat_files_pool_bytes",
                max: limits.chat_files_pool_bytes,
                current: None,
            })?;
        check_admitted(&mut tx, scope, actor, limits, now, new_bytes).await?;
        available.sort_unstable_by_key(|file| (file.created_at, file.attachment_id));
        let victims = eviction_plan(available, now, limits, usage.chat_files_bytes, new_bytes)?;
        let mut ids: Vec<_> = victims.iter().map(|victim| victim.attachment_id).collect();
        ids.sort_unstable();
        if !ids.is_empty() {
            owner.tombstone(&mut tx, scope, &ids, now).await?;
        }
        owner
            .attach(&mut tx, scope, actor, operation, &files)
            .await?;
        let released = victims.iter().map(|file| file.size_bytes).sum::<i64>();
        intents::adjust(&mut tx, scope, Pool::ChatFiles, -released, 0).await?;
        for intent in &intents {
            intents::finish(&mut tx, scope, intent, Outcome::Admit(None), now).await?;
        }
        let mut victims = victims;
        victims.sort_unstable_by(|a, b| a.storage_key.cmp(&b.storage_key));
        for victim in victims {
            gc::enqueue(&mut tx, scope, &victim.storage_key, now).await?;
        }
        owner.finish(&mut tx, scope, actor).await?;
        tx.commit().await?;
        crate::jobs::record_committed_wake(now);
        Ok(files)
    }

    /// Recheck owner visibility and sign a download bounded by remaining retention.
    /// Local targets are attachment-only; the HTTP adapter creates its authorized stream URL.
    pub async fn download_chat_file(
        &self,
        caller: FileCaller<'_>,
        owner: &dyn ChatOwner,
        source: ChatSource,
        download: ChatDownload<'_>,
    ) -> Result<(super::store::DownloadTarget, std::time::Duration)> {
        let mut tx = self.begin_read().await?;
        let (_, actor) = caller
            .authorize(
                &self.authority,
                &mut tx,
                source.scope,
                super::WorkspaceAction::FileRead,
            )
            .await?;
        let limits = self
            .authority
            .file_limits(&mut tx, source.scope.organization_id)
            .await?;
        let file = read_source(&mut tx, owner, actor, source, limits).await?;
        let now = intents::now(&mut tx).await?;
        let ttl = match limits.chat_retention {
            Some(retention) => download.ttl.min(
                std::time::Duration::try_from(file.created_at + retention - now)
                    .map_err(|_| FileError::NotFound)?,
            ),
            None => download.ttl,
        }
        .min(super::store::MAX_SIGNED_TTL);
        if ttl.as_secs() == 0 {
            return Err(FileError::NotFound);
        }
        tx.commit().await?;
        let target = self.store.issue_download(
            &file.storage_key,
            super::store::DownloadOptions {
                ttl,
                content_disposition: download.content_disposition,
                preview: download
                    .preview_app_origin
                    .map(|app_origin| super::store::Preview {
                        app_origin,
                        content_type: &file.content_type,
                    }),
            },
        )?;
        Ok((target, ttl))
    }

    /// Copy an authorized attachment into a new Space File version. The source stays intact.
    pub async fn promote_chat_file(
        &self,
        caller: FileCaller<'_>,
        owner: &dyn ChatOwner,
        source: ChatSource,
        target: WorkspaceScope,
        request: Promotion<'_>,
    ) -> Result<SpaceVersion> {
        let path = canonical_path(target, request.uri)?;
        self.promote_chat_at(caller, owner, source, target, path, request)
            .await
    }

    pub(crate) async fn promote_chat_relative(
        &self,
        caller: FileCaller<'_>,
        owner: &dyn ChatOwner,
        source: ChatSource,
        request: Promotion<'_>,
    ) -> Result<SpaceVersion> {
        let path = super::canonical_relative_path(request.uri)?;
        self.promote_chat_at(caller, owner, source, source.scope, path, request)
            .await
    }

    async fn promote_chat_at(
        &self,
        caller: FileCaller<'_>,
        owner: &dyn ChatOwner,
        source: ChatSource,
        target: WorkspaceScope,
        path: String,
        request: Promotion<'_>,
    ) -> Result<SpaceVersion> {
        validate_operation(request.operation_id)?;
        let (mut tx, actor, limits) = self
            .fenced_with_source(caller, target, Access::Write, Some(source.scope), None)
            .await?;
        let file = read_source(&mut tx, owner, actor, source, limits).await?;
        let upload = Upload {
            operation_id: request.operation_id,
            content_type: &file.content_type,
            size_bytes: file.size_bytes,
            sha256: &file.sha256,
        };
        upload.validate()?;
        let intent = Self::reserve_space(
            &mut tx,
            target,
            actor,
            limits,
            &path,
            request.expected_revision,
            upload,
        )
        .await?;
        if let Some(version_id) = intent.result_version_id {
            let row = find_path(&mut tx, target, &path)
                .await?
                .ok_or(FileError::NotFound)?;
            return version_by_ref(
                &mut tx,
                target,
                VersionRef {
                    path_id: row.path_id,
                    version_id,
                },
            )
            .await;
        }
        let claim = intents::claim(&mut tx, target, intent).await?;
        tx.commit().await?;
        crate::jobs::record_committed_wake(claim.expires_at);
        let result = async {
            let blob = self.copy_claim(target, &claim, &file.storage_key).await?;
            let (mut tx, actor, limits) = self
                .fenced_with_source(caller, target, Access::Write, Some(source.scope), None)
                .await?;
            let live = read_source(&mut tx, owner, actor, source, limits).await?;
            if live.storage_key != file.storage_key {
                return Err(FileError::NotFound);
            }
            let version = Self::commit_space(&mut tx, target, actor, limits, &claim, blob).await?;
            tx.commit().await?;
            Ok(version)
        }
        .await;
        self.clean_failure(target, &claim, result).await
    }
}

struct ChatPublication<'a> {
    owner: &'a dyn ChatOwner,
    operation: &'a str,
    claims: &'a [UploadRow],
}

#[derive(Clone, Copy)]
pub struct ChatSource {
    pub scope: WorkspaceScope,
    pub attachment_id: Uuid,
}

pub struct ChatDownload<'a> {
    pub ttl: std::time::Duration,
    pub content_disposition: &'a str,
    pub preview_app_origin: Option<&'a url::Url>,
}

#[derive(Clone, Copy)]
pub struct Promotion<'a> {
    pub uri: &'a str,
    pub expected_revision: i64,
    pub operation_id: &'a str,
}

async fn read_source(
    db: &mut Transaction<'_, Postgres>,
    owner: &dyn ChatOwner,
    actor: FileActor,
    source: ChatSource,
    limits: FileLimits,
) -> Result<ChatFile> {
    let file = owner
        .readable(db, source.scope, actor, source.attachment_id)
        .await?
        .ok_or(FileError::NotFound)?;
    let now = intents::now(db).await?;
    if expired(&file, now, limits.chat_retention) {
        return Err(FileError::NotFound);
    }
    let fenced: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM blob_gc_jobs WHERE storage_key = $1)")
            .bind(&file.storage_key)
            .fetch_one(&mut **db)
            .await?;
    if fenced {
        return Err(FileError::NotFound);
    }
    Ok(file)
}

fn validate_operation(operation: &str) -> Result<()> {
    if operation.is_empty() || operation.len() > 200 {
        return Err(FileError::Invalid("Chat File owner operation"));
    }
    Ok(())
}

fn check_operation(intent: &UploadRow, operation: &str) -> Result<()> {
    if intent.owner_operation_id.as_deref() != Some(operation) {
        return Err(FileError::OperationConflict);
    }
    Ok(())
}

fn validate_limits(limits: FileLimits) -> Result<()> {
    if limits.max_chat_file_size_bytes < 0
        || limits.max_chat_file_size_bytes >= limits.chat_files_pool_bytes
        || !limits.chat_intent_ttl.is_positive()
        || limits.chat_intent_ttl > Duration::minutes(15)
        || !limits.chat_churn_window.is_positive()
    {
        return Err(FileError::Invalid("Chat File policy"));
    }
    Ok(())
}

fn check_count(limits: FileLimits, existing: usize, new: usize) -> Result<()> {
    if existing
        .checked_add(new)
        .is_none_or(|total| total > limits.chat_attachment_cap)
    {
        return Err(FileError::Quota {
            limit: "chat_attachment_cap",
            max: i64::try_from(limits.chat_attachment_cap).unwrap_or(i64::MAX),
            current: None,
        });
    }
    Ok(())
}

async fn check_admitted(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    actor: FileActor,
    limits: FileLimits,
    now: OffsetDateTime,
    new_bytes: i64,
) -> Result<()> {
    let (account, principal) = actor.ids();
    let admitted: i64 = sqlx::query_scalar("SELECT LEAST(COALESCE(sum(declared_size_bytes),0), 9223372036854775807)::bigint FROM upload_intents
        WHERE organization_id = $1 AND pool = 'chat_files' AND admitted_at > $4
          AND actor_account_id IS NOT DISTINCT FROM $2 AND actor_principal_id IS NOT DISTINCT FROM $3")
        .bind(scope.organization_id).bind(account).bind(principal).bind(now - limits.chat_churn_window).fetch_one(db).await?;
    quota(
        "chat_admitted_bytes_per_window",
        limits.chat_admitted_bytes_per_window,
        admitted,
        new_bytes,
    )
}

fn expired(file: &ChatFile, now: OffsetDateTime, ttl: Option<Duration>) -> bool {
    ttl.is_some_and(|ttl| now - file.created_at >= ttl)
}

fn eviction_plan(
    files: Vec<ChatFile>,
    now: OffsetDateTime,
    limits: FileLimits,
    mut used: i64,
    needed: i64,
) -> Result<Vec<ChatFile>> {
    let (mut victims, live): (Vec<_>, Vec<_>) = files
        .into_iter()
        .partition(|file| expired(file, now, limits.chat_retention));
    let max = limits.chat_files_pool_bytes;
    used -= victims.iter().map(|file| file.size_bytes).sum::<i64>();
    for file in live {
        if used <= max - needed {
            break;
        }
        used -= file.size_bytes;
        victims.push(file);
    }
    if used > max - needed {
        return Err(FileError::Quota {
            limit: "chat_files_pool_bytes",
            max,
            current: None,
        });
    }
    Ok(victims)
}
