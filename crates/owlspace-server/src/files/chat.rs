//! Temporary payload accounting shared by Card comments and Channel messages.

use std::collections::{BTreeMap, BTreeSet};

use sqlx::{AssertSqlSafe, PgConnection, Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::{
    Access, FileActor, FileCaller, FileError, FileFuture, FileLimits, Result, SpaceFiles,
    SpaceVersion, StorageChanges, Upload, UploadIntent, VersionRef, WorkspaceScope, canonical_path,
    find_path, gc,
    intents::{self, Pool, Reservation, UploadRow},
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

/// Minimal row used by the Organization FIFO; it is not an API projection.
#[derive(sqlx::FromRow)]
pub struct ChatVictim {
    pub workspace_id: Uuid,
    pub id: Uuid,
    pub created_at: OffsetDateTime,
    pub size_bytes: i64,
}

/// Bytes actually tombstoned for one attachment.
#[derive(sqlx::FromRow)]
pub struct ChatTombstone {
    pub storage_key: String,
    pub size_bytes: i64,
}

const FIFO_PAGE: i64 = 128;
type FifoCursor = (OffsetDateTime, Uuid, Uuid);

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
    /// Read one bounded Organization FIFO page across both discussion owner types.
    fn fifo_page<'a>(
        &'a self,
        db: &'a mut PgConnection,
        org: Uuid,
        after: Option<FifoCursor>,
        limit: i64,
    ) -> FileFuture<'a, Vec<ChatVictim>> {
        Box::pin(crate::kanban::attachments::fifo_page(db, org, after, limit))
    }
    /// Tombstone selected rows in their original Workspace and return what changed.
    fn tombstone<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
        ids: &'a [Uuid],
        at: OffsetDateTime,
    ) -> FileFuture<'a, Vec<ChatTombstone>> {
        Box::pin(crate::kanban::attachments::tombstone(db, scope, ids, at))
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
    /// Whether finalizing the owner also appends to public Workspace replay.
    fn uses_workspace_replay(&self) -> bool {
        false
    }

    /// Flush the owner's projections with the replay TTL resolved before the Workspace lock.
    fn finish_with_replay<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
        _replay_ttl: Duration,
    ) -> FileFuture<'a, ()> {
        self.finish(tx, scope, actor)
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
        let (mut tx, actor, limits, _) = self
            .fenced_with_source(caller, scope, Access::Write, None, Some(owner), false, None)
            .await?;
        let changes = StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let result = async {
            let existing = owner
                .check_attach(&mut tx, scope, actor, owner_operation)
                .await?;
            check_count(limits, existing, 1)?;
            intents::usage(&mut tx, scope).await?;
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
                let fits: bool = sqlx::query_scalar(
                    "SELECT COALESCE(sum(chat_files_reserved_bytes), 0) <= $2
                FROM workspace_usage WHERE organization_id = $1",
                )
                .bind(scope.organization_id)
                .bind(limits.chat_files_pool_bytes - upload.size_bytes)
                .fetch_one(&mut *tx)
                .await?;
                if !fits {
                    return Err(FileError::Quota {
                        manage_url: None,
                        limit: "chat_files_reserved_bytes",
                        max: limits.chat_files_pool_bytes,
                        current: None,
                    });
                }
                let (actor_column, actor_id) = chat_actor(actor);
                let (pending, issued): (i64, i64) = sqlx::query_as(AssertSqlSafe(format!(
                    "SELECT
                (SELECT count(*) FROM upload_intents WHERE organization_id=$1 AND pool='chat_files'
                 AND {actor_column}=$2 AND status IN ('pending','publishing') AND expires_at>$3),
                (SELECT count(*) FROM upload_intents WHERE organization_id=$1 AND pool='chat_files'
                 AND {actor_column}=$2 AND created_at>$4)"
                )))
                .bind(scope.organization_id)
                .bind(actor_id)
                .bind(now)
                .bind(now - limits.chat_churn_window)
                .fetch_one(&mut *tx)
                .await?;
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
                self.check_local_staging(&mut tx, scope, limits, upload.size_bytes)
                    .await?;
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
                        local: self.store.is_local(),
                    },
                )
                .await?
            };
            intent.check_live(now, "pending")?;
            Ok((intent, now))
        }
        .await;
        let (intent, now) = match result {
            Ok(result) => result,
            Err(error) => return Err(self.rollback_file_error(tx, scope, error).await),
        };
        changes.commit(tx, &self.authority).await?;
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
        let (mut tx, actor, limits, _) = self
            .fenced_with_source(caller, scope, Access::Write, None, Some(owner), false, None)
            .await?;
        if owner.replay(&mut tx, scope, actor).await? {
            return Ok(Vec::new());
        }
        validate_limits(limits)?;
        let existing = owner
            .check_attach(&mut tx, scope, actor, owner_operation)
            .await?;
        intents::usage(&mut tx, scope).await?;
        if let Err(error) = check_count(limits, existing, ids.len()) {
            return Err(self.rollback_file_error(tx, scope, error).await);
        }
        let mut sorted = ids.to_vec();
        sorted.sort_unstable();
        if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(FileError::Invalid("duplicate Chat File intent"));
        }
        let intents = intents::lock_batch(&mut tx, scope, &sorted).await?;
        for intent in &intents {
            intent.check_owner(actor, Pool::ChatFiles)?;
            check_operation(intent, owner_operation)?;
        }
        let claims = intents::claim_chat_batch(&mut tx, scope, &sorted).await?;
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

    #[expect(
        clippy::too_many_lines,
        reason = "Keep publication, quota, eviction, and effects in one transaction"
    )]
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
        let mut evictions =
            ChatEvictions::new(blobs.iter().map(|blob| i128::from(blob.size_bytes)).sum());
        let (mut tx, actor, limits, replay_ttl) = self
            .fenced_with_source(
                caller,
                scope,
                Access::Write,
                None,
                Some(owner),
                owner.uses_workspace_replay(),
                Some(&mut evictions),
            )
            .await?;
        if owner.replay(&mut tx, scope, actor).await? {
            return Ok(Vec::new());
        }
        let changes = if self.authority.usage.enabled() {
            let scopes: Vec<_> = std::iter::once(scope)
                .chain(
                    evictions
                        .workspaces
                        .iter()
                        .copied()
                        .filter(|id| *id != scope.workspace_id)
                        .map(|workspace_id| WorkspaceScope {
                            workspace_id,
                            ..scope
                        }),
                )
                .collect();
            StorageChanges::capture(&mut tx, &self.authority, scopes).await?
        } else {
            StorageChanges::default()
        };
        let result = async {
            validate_limits(limits)?;
            let existing = owner.check_attach(&mut tx, scope, actor, operation).await?;
            intents::usage(&mut tx, scope).await?;
            check_count(limits, existing, claims.len())?;
            let ids: Vec<_> = claims.iter().map(|claim| claim.intent_id).collect();
            let currents = intents::lock_batch(&mut tx, scope, &ids).await?;
            let now = intents::now(&mut tx).await?;
            let mut files = Vec::with_capacity(claims.len());
            for ((current, claim), blob) in currents.iter().zip(claims).zip(blobs) {
                current.check_owner(actor, Pool::ChatFiles)?;
                check_operation(current, operation)?;
                current.check_live(now, "publishing")?;
                if current.claim_generation != claim.claim_generation
                    || current.candidate_key != claim.candidate_key
                {
                    return Err(FileError::IntentUnavailable);
                }
                quota(
                    "max_chat_file_size_bytes",
                    limits.max_chat_file_size_bytes,
                    0,
                    blob.size_bytes,
                )?;
                files.push(ChatFile {
                    attachment_id: Uuid::new_v4(),
                    storage_key: blob.storage_key,
                    size_bytes: blob.size_bytes,
                    sha256: blob.sha256,
                    content_type: current.content_type.clone(),
                    created_at: now,
                    visible: true,
                });
            }
            intents::confirm_chat_batch(&mut tx, scope, &currents).await?;
            if let Some(error) = evictions.rejection.take() {
                return Err(error);
            }
            let new_bytes = checked_batch_size(limits, evictions.bytes)?;
            check_admitted(&mut tx, scope, actor, limits, now, new_bytes).await?;
            evictions
                .release(
                    &mut tx,
                    scope,
                    owner,
                    limits.chat_files_pool_bytes - new_bytes,
                    now,
                )
                .await?;
            owner
                .attach(&mut tx, scope, actor, operation, &files)
                .await?;
            intents::complete_chat_batch(&mut tx, scope, &ids).await?;
            owner
                .finish_with_replay(&mut tx, scope, actor, replay_ttl)
                .await?;
            Ok((files, now))
        }
        .await;
        let (files, now) = match result {
            Ok(result) => result,
            Err(error) => return Err(self.rollback_file_error(tx, scope, error).await),
        };
        changes.commit(tx, &self.authority).await?;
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
        self.authority
            .usage
            .record(crate::UsageEvent::Egress {
                scope: source.scope,
                pool: crate::StoragePool::ChatFiles,
                bytes: file.size_bytes,
            })
            .await;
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
        let (mut tx, actor, limits, _) = self
            .fenced_with_source(
                caller,
                target,
                Access::Write,
                Some(source.scope),
                None,
                false,
                None,
            )
            .await?;
        let file = read_source(&mut tx, owner, actor, source, limits).await?;
        let upload = Upload {
            operation_id: request.operation_id,
            content_type: &file.content_type,
            size_bytes: file.size_bytes,
            sha256: &file.sha256,
        };
        upload.validate()?;
        let changes = StorageChanges::capture(&mut tx, &self.authority, [target]).await?;
        let reservation = self
            .reserve_space(
                &mut tx,
                target,
                actor,
                limits,
                &path,
                request.expected_revision,
                upload,
            )
            .await;
        let intent = match reservation {
            Ok(intent) => intent,
            Err(error) => return Err(self.rollback_file_error(tx, target, error).await),
        };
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
        changes.commit(tx, &self.authority).await?;
        crate::jobs::record_committed_wake(claim.expires_at);
        let result = async {
            let blob = self.copy_claim(target, &claim, &file.storage_key).await?;
            let (mut tx, actor, limits, replay_ttl) = self
                .fenced_with_source(
                    caller,
                    target,
                    Access::Write,
                    Some(source.scope),
                    None,
                    true,
                    None,
                )
                .await?;
            let live = read_source(&mut tx, owner, actor, source, limits).await?;
            if live.storage_key != file.storage_key {
                return Err(FileError::NotFound);
            }
            let changes = StorageChanges::capture(&mut tx, &self.authority, [target]).await?;
            let (version, replay) =
                Self::commit_space(&mut tx, target, actor, limits, &claim, blob, replay_ttl)
                    .await?;
            changes.commit(tx, &self.authority).await?;
            replay.committed(target);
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
            manage_url: None,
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
    let (actor_column, actor_id) = chat_actor(actor);
    let admitted: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT LEAST(COALESCE(sum(declared_size_bytes),0), 9223372036854775807)::bigint FROM upload_intents
         WHERE organization_id=$1 AND pool='chat_files' AND {actor_column}=$2 AND admitted_at>$3"
    ))).bind(scope.organization_id).bind(actor_id).bind(now - limits.chat_churn_window).fetch_one(db).await?;
    quota(
        "chat_admitted_bytes_per_window",
        limits.chat_admitted_bytes_per_window,
        admitted,
        new_bytes,
    )
}

fn chat_actor(actor: FileActor) -> (&'static str, Uuid) {
    match actor {
        FileActor::Account(id) => ("actor_account_id", id),
        FileActor::Agent(id) => ("actor_principal_id", id),
    }
}

fn expired(file: &ChatFile, now: OffsetDateTime, ttl: Option<Duration>) -> bool {
    ttl.is_some_and(|ttl| now - file.created_at >= ttl)
}

pub(super) struct ChatEvictions {
    bytes: i128,
    pub(super) workspaces: BTreeSet<Uuid>,
    rejection: Option<FileError>,
}

impl ChatEvictions {
    fn new(bytes: i128) -> Self {
        Self {
            bytes,
            workspaces: BTreeSet::new(),
            rejection: None,
        }
    }

    pub(super) async fn preselect(
        &mut self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        actor: FileActor,
        owner: &dyn ChatOwner,
        limits: FileLimits,
    ) -> Result<()> {
        self.workspaces.clear();
        self.rejection = None;
        validate_limits(limits)?;
        let result = async {
            let bytes = checked_batch_size(limits, self.bytes)?;
            let now = intents::now(db).await?;
            check_admitted(db, scope, actor, limits, now, bytes).await?;
            Ok(bytes)
        }
        .await;
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(error @ FileError::Quota { .. }) => {
                // Finish authorization and idempotency under the target Workspace fence first.
                self.rejection = Some(error);
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let mut deficit = live_deficit(
            db,
            scope.organization_id,
            limits.chat_files_pool_bytes - bytes,
        )
        .await?;
        let mut cursor = None;
        while deficit > 0 {
            let page = owner
                .fifo_page(db, scope.organization_id, cursor, FIFO_PAGE)
                .await?;
            if page.is_empty() {
                break;
            }
            for row in page {
                cursor = Some((row.created_at, row.id, row.workspace_id));
                self.workspaces.insert(row.workspace_id);
                deficit -= i128::from(row.size_bytes);
                if deficit <= 0 {
                    break;
                }
            }
        }
        Ok(())
    }

    async fn release(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        owner: &dyn ChatOwner,
        max_existing: i64,
        now: OffsetDateTime,
    ) -> Result<()> {
        // Organization serialization fences all increases. Concurrent deletes before Workspace
        // locking can only shorten the remaining prefix, never add another victim Workspace.
        let mut deficit = live_deficit(db, scope.organization_id, max_existing).await?;
        let mut cursor = None;
        while deficit > 0 {
            let mut pending = deficit;
            let mut by_workspace: BTreeMap<Uuid, Vec<Uuid>> = BTreeMap::new();
            let page = owner
                .fifo_page(db, scope.organization_id, cursor, FIFO_PAGE)
                .await?;
            if page.is_empty() {
                return Err(FileError::Invalid("Chat File usage is inconsistent"));
            }
            for row in page {
                if !self.workspaces.contains(&row.workspace_id) {
                    return Err(FileError::Invalid("Chat File usage is inconsistent"));
                }
                cursor = Some((row.created_at, row.id, row.workspace_id));
                by_workspace
                    .entry(row.workspace_id)
                    .or_default()
                    .push(row.id);
                pending -= i128::from(row.size_bytes);
                if pending <= 0 {
                    break;
                }
            }
            for (workspace_id, ids) in by_workspace {
                let victim_scope = WorkspaceScope {
                    workspace_id,
                    ..scope
                };
                let rows = owner.tombstone(db, victim_scope, &ids, now).await?;
                let released = rows.iter().map(|row| row.size_bytes).sum::<i64>();
                intents::adjust(db, victim_scope, Pool::ChatFiles, -released, 0).await?;
                let keys: Vec<_> = rows.into_iter().map(|row| row.storage_key).collect();
                gc::enqueue_batch(db, victim_scope, &keys, now).await?;
                deficit -= i128::from(released);
            }
        }
        Ok(())
    }
}

fn checked_batch_size(limits: FileLimits, bytes: i128) -> Result<i64> {
    i64::try_from(bytes)
        .ok()
        .filter(|bytes| *bytes <= limits.chat_files_pool_bytes)
        .ok_or(FileError::Quota {
            manage_url: None,
            limit: "chat_files_pool_bytes",
            max: limits.chat_files_pool_bytes,
            current: None,
        })
}

async fn live_deficit(db: &mut PgConnection, org: Uuid, max_existing: i64) -> Result<i128> {
    let deficit: String = sqlx::query_scalar(
        "SELECT (coalesce(sum(chat_files_bytes), 0) - $2)::text
        FROM workspace_usage WHERE organization_id = $1",
    )
    .bind(org)
    .bind(max_existing)
    .fetch_one(db)
    .await?;
    deficit
        .parse()
        .map_err(|_| FileError::Invalid("Chat File usage is inconsistent"))
}
