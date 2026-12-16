//! PostgreSQL publication and read fences for immutable Workspace files.

#![allow(clippy::missing_errors_doc)]

pub mod chat;
pub mod gc;
pub(crate) mod intents;
pub mod store;

use std::{borrow::Cow, future::Future, io, pin::Pin, sync::Arc};

use futures_util::Stream;

use percent_encoding::percent_decode_str;
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use unicode_normalization::UnicodeNormalization as _;
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService, BearerSurface, VerifiedSession},
    authority::{
        Authority, AuthorityError, HumanCaller, WorkspaceAction, WorkspaceScope, lock_accounts,
        lock_workspace,
    },
    events::{self, WorkspaceEventInput},
};
use intents::{Outcome, Pool, Reservation, UploadRow};
use store::{ObjectStore, StoreError, UploadTarget, VerifiedBlob};

type Tx = Transaction<'static, Postgres>;
pub type Result<T> = std::result::Result<T, FileError>;
pub type FileFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("invalid file request: {0}")]
    Invalid(&'static str),
    #[error("file or intent not found")]
    NotFound,
    #[error("file revision conflict (current revision: {current})")]
    Revision { current: i64 },
    #[error("stale thread epoch (current: {current})")]
    ChatThreadEpoch { current: i64 },
    #[error("upload intent cannot be used")]
    IntentUnavailable,
    #[error("upload operation already used with different inputs")]
    OperationConflict,
    #[error("quota_exceeded: {limit}")]
    Quota {
        manage_url: Option<String>,
        limit: &'static str,
        max: i64,
        current: Option<i64>,
    },
    #[error("file authority denied")]
    Authority(#[from] AuthorityError),
    #[error("file credential denied")]
    Auth(#[from] AuthError),
    #[error("file transaction failed")]
    Database(#[from] sqlx::Error),
    #[error("payload operation failed")]
    Store(#[from] StoreError),
}

impl FileError {
    pub(crate) fn quota_details(&self) -> Option<owlspace_types::auth::QuotaExceeded> {
        match self {
            Self::Quota {
                limit,
                max,
                current,
                manage_url,
            } => Some(owlspace_types::auth::QuotaExceeded {
                scope: quota_scope(limit).into(),
                metric: (*limit).into(),
                limit: *max,
                current: *current,
                manage_url: manage_url.clone(),
            }),
            Self::Authority(AuthorityError::QuotaExceeded { details, .. }) => {
                Some(details.as_ref().clone())
            }
            _ => None,
        }
    }
}

/// Capture only when metering is installed, and emit only net changes after commit.
#[derive(Default)]
pub(crate) struct StorageChanges(Vec<(WorkspaceScope, WorkspaceUsage)>);

impl StorageChanges {
    pub(crate) async fn capture(
        db: &mut PgConnection,
        authority: &Authority,
        scopes: impl IntoIterator<Item = WorkspaceScope> + Send,
    ) -> sqlx::Result<Self> {
        let mut changes = Self::default();
        if authority.usage.enabled() {
            for scope in scopes {
                changes.0.push((scope, workspace_usage(db, scope).await?));
            }
        }
        Ok(changes)
    }

    pub(crate) async fn deltas(
        self,
        db: &mut PgConnection,
    ) -> sqlx::Result<Vec<crate::UsageEvent>> {
        let mut events = Vec::new();
        for (scope, before) in self.0 {
            let after = workspace_usage(db, scope).await?;
            for (pool, used, reserved) in [
                (
                    crate::StoragePool::SpaceFiles,
                    after.space_files_bytes - before.space_files_bytes,
                    after.space_files_reserved_bytes - before.space_files_reserved_bytes,
                ),
                (
                    crate::StoragePool::ChatFiles,
                    after.chat_files_bytes - before.chat_files_bytes,
                    after.chat_files_reserved_bytes - before.chat_files_reserved_bytes,
                ),
            ] {
                if (used, reserved) != (0, 0) {
                    events.push(crate::UsageEvent::StorageDelta {
                        scope,
                        pool,
                        used,
                        reserved,
                    });
                }
            }
        }
        Ok(events)
    }

    pub(crate) async fn commit(
        self,
        mut tx: Transaction<'_, Postgres>,
        authority: &Authority,
    ) -> Result<()> {
        let events = self.deltas(&mut tx).await?;
        tx.commit().await?;
        for event in events {
            authority.usage.record(event).await;
        }
        Ok(())
    }
}

/// Deployment limits resolved on the active Organization transaction before Workspace locks.
#[derive(Clone, Copy, Debug)]
pub struct FileLimits {
    pub space_files_workspace_bytes: Option<i64>,
    pub space_files_organization_bytes: Option<i64>,
    /// Other Organization storage billed against the same Space Files cap.
    pub external_organization_bytes: i64,
    pub max_file_size_bytes: i64,
    pub chat_files_pool_bytes: i64,
    pub max_chat_file_size_bytes: i64,
    pub chat_attachment_cap: usize,
    pub chat_pending_per_actor: i64,
    pub chat_intent_ttl: Duration,
    pub chat_retention: Option<Duration>,
    pub chat_issuance_per_window: i64,
    pub chat_admitted_bytes_per_window: i64,
    pub chat_churn_window: Duration,
}

impl Default for FileLimits {
    fn default() -> Self {
        Self {
            space_files_workspace_bytes: Some(10 * 1024 * 1024 * 1024),
            space_files_organization_bytes: None,
            external_organization_bytes: 0,
            max_file_size_bytes: 1024 * 1024 * 1024,
            chat_files_pool_bytes: 1024 * 1024 * 1024,
            max_chat_file_size_bytes: 128 * 1024 * 1024,
            chat_attachment_cap: 32,
            chat_pending_per_actor: 64,
            chat_intent_ttl: Duration::minutes(15),
            chat_retention: Some(Duration::days(30)),
            chat_issuance_per_window: 120,
            chat_admitted_bytes_per_window: 2 * 1024 * 1024 * 1024,
            chat_churn_window: Duration::hours(1),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileActor {
    Account(Uuid),
    Agent(Uuid),
}

impl FileActor {
    pub(crate) const fn ids(self) -> (Option<Uuid>, Option<Uuid>) {
        match self {
            Self::Account(id) => (Some(id), None),
            Self::Agent(id) => (None, Some(id)),
        }
    }
}

/// The in-process adapter supplies credentials; Core re-admits each transaction independently.
#[derive(Clone, Copy)]
pub enum FileCaller<'a> {
    Human(HumanCaller),
    Session(&'a AuthService, &'a VerifiedSession),
    Delegated(&'a AuthService, &'a str, BearerSurface),
    Agent(&'a AuthService, &'a str),
}

impl FileCaller<'_> {
    pub(crate) async fn authorize(
        self,
        authority: &Authority,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        action: WorkspaceAction,
    ) -> Result<(Uuid, FileActor)> {
        let human = match self {
            Self::Human(caller) => {
                authority
                    .authorizer()
                    .workspace(tx, caller, scope, action)
                    .await?
            }
            Self::Session(auth, session) => {
                let caller = auth.recheck_caller(tx, session).await?;
                authority
                    .authorizer()
                    .workspace(tx, caller, scope, action)
                    .await?
            }
            Self::Delegated(auth, bearer, surface) => {
                auth.delegated_identity(tx, bearer, surface, scope, action)
                    .await?
            }
            Self::Agent(auth, bearer) => {
                let agent = auth.agent_identity(tx, bearer, scope, action).await?;
                return Ok((agent.owner_account_id, FileActor::Agent(agent.principal_id)));
            }
        };
        Ok((human.account_id, FileActor::Account(human.account_id)))
    }
}

/// Domain owners supply reference checks on the same transaction. Writers of attachment and
/// Card pin state share the Workspace fence and cannot attach GC-marked or deleted keys.
pub trait FileReferences: Send + Sync + 'static {
    fn card_pinned<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _scope: WorkspaceScope,
        _version: VersionRef,
    ) -> FileFuture<'a, bool> {
        Box::pin(std::future::ready(Ok(false)))
    }
    fn chat_live<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _scope: WorkspaceScope,
        _key: &'a str,
    ) -> FileFuture<'a, bool> {
        Box::pin(std::future::ready(Ok(false)))
    }
    /// Tombstone a bounded batch of expired owner attachments and return their payload keys.
    fn expire_chat<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _scope: WorkspaceScope,
        _cutoff: OffsetDateTime,
        _limit: u32,
    ) -> FileFuture<'a, Vec<String>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }
    fn chat_bytes<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _scope: WorkspaceScope,
    ) -> FileFuture<'a, i64> {
        Box::pin(std::future::ready(Ok(0)))
    }
}

#[derive(Clone)]
pub struct SpaceFiles {
    pool: PgPool,
    authority: Authority,
    store: ObjectStore,
    local_writers: store::LocalWriters,
    references: Arc<dyn FileReferences>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct WorkspaceUsage {
    pub space_files_bytes: i64,
    pub space_files_reserved_bytes: i64,
    pub chat_files_bytes: i64,
    pub chat_files_reserved_bytes: i64,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct SpacePath {
    pub path_id: Uuid,
    pub canonical_path: String,
    pub revision: i64,
    pub current_version_id: Option<Uuid>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct VersionRef {
    pub path_id: Uuid,
    pub version_id: Uuid,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct SpaceVersion {
    pub path_id: Uuid,
    pub version_id: Uuid,
    pub storage_key: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub content_type: String,
    pub read_pinned_until: Option<OffsetDateTime>,
}

impl SpaceVersion {
    fn reference(&self) -> VersionRef {
        VersionRef {
            path_id: self.path_id,
            version_id: self.version_id,
        }
    }
}

pub struct ReadSnapshotLease {
    pub expires_at: OffsetDateTime,
    pub versions: Vec<SpaceVersion>,
}

#[derive(Clone, Copy)]
pub struct Upload<'a> {
    pub operation_id: &'a str,
    pub content_type: &'a str,
    pub size_bytes: i64,
    pub sha256: &'a str,
}

impl Upload<'_> {
    fn validate(self) -> Result<()> {
        if self.size_bytes < 0
            || self.operation_id.is_empty()
            || self.operation_id.len() > 200
            || self.content_type.is_empty()
            || self.content_type.len() > 255
            || !self
                .content_type
                .bytes()
                .all(|b| b == b' ' || b.is_ascii_graphic())
            || self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(FileError::Invalid("upload metadata"));
        }
        Ok(())
    }
    fn check_replay(self, intent: &UploadRow) -> Result<()> {
        if intent.content_type != self.content_type
            || intent.declared_size_bytes != self.size_bytes
            || intent.declared_sha256 != self.sha256
        {
            return Err(FileError::OperationConflict);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub struct SpaceUpload<'a> {
    pub uri: &'a str,
    pub expected_revision: i64,
    pub upload: Upload<'a>,
}

pub struct UploadIntent {
    pub intent_id: Uuid,
    pub stage_key: String,
    pub expires_at: OffsetDateTime,
    pub target: UploadTarget,
}

#[derive(Clone, Copy)]
pub(crate) enum UploadOwner<'a> {
    SpaceFile,
    Chat { operation_prefix: &'a str },
}

impl UploadOwner<'_> {
    fn check(self, intent: &UploadRow) -> Result<()> {
        let matches = match self {
            Self::SpaceFile => intent.pool == Pool::SpaceFiles,
            Self::Chat { operation_prefix } => {
                intent.pool == Pool::ChatFiles
                    && intent
                        .owner_operation_id
                        .as_deref()
                        .is_some_and(|value| value.starts_with(operation_prefix))
            }
        };
        if matches {
            Ok(())
        } else {
            Err(FileError::NotFound)
        }
    }
}

#[derive(Clone, Copy)]
enum Access {
    Read,
    Write,
    Reclaim,
}

impl SpaceFiles {
    #[must_use]
    pub fn new(pool: PgPool, authority: Authority, store: ObjectStore) -> Self {
        Self {
            pool,
            authority,
            store,
            local_writers: store::LocalWriters::default(),
            references: Arc::new(crate::kanban::attachments::References),
        }
    }

    #[must_use]
    pub fn with_references(mut self, references: impl FileReferences) -> Self {
        self.references = Arc::new(references);
        self
    }

    #[must_use]
    pub const fn object_store(&self) -> &ObjectStore {
        &self.store
    }

    async fn begin(&self) -> Result<Tx> {
        Ok(self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
            .await?)
    }

    async fn begin_read(&self) -> Result<Tx> {
        Ok(self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .await?)
    }

    async fn fenced(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        access: Access,
    ) -> Result<(Tx, FileActor, FileLimits)> {
        let (tx, actor, limits, _) = self
            .fenced_with_source(caller, scope, access, None, None, false, None)
            .await?;
        Ok((tx, actor, limits))
    }

    // Resolve account lock IDs on the same transaction, then recheck all credentials and
    // Workspace permissions after acquiring the fences. Attachments can add owner checks there.
    #[expect(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "Keep the account, Organization, and ordered Workspace fences together"
    )]
    async fn fenced_with_source(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        access: Access,
        source: Option<WorkspaceScope>,
        chat_owner: Option<&dyn chat::ChatOwner>,
        replay: bool,
        mut evictions: Option<&mut chat::ChatEvictions>,
    ) -> Result<(Tx, FileActor, FileLimits, Duration)> {
        if source.is_some_and(|s| s.organization_id != scope.organization_id) {
            return Err(AuthorityError::Denied.into());
        }
        loop {
            let mut tx = self.begin().await?;
            let action = if matches!(access, Access::Read) {
                WorkspaceAction::FileRead
            } else {
                WorkspaceAction::FileWrite
            };
            let (account, actor) = caller
                .authorize(&self.authority, &mut tx, scope, action)
                .await?;
            let source_account = if let Some(s) = source {
                caller
                    .authorize(&self.authority, &mut tx, s, WorkspaceAction::FileRead)
                    .await?
                    .0
            } else {
                account
            };
            let mut accounts = vec![account, source_account];
            if let Some(owner) = chat_owner {
                accounts.extend(owner.account_locks(&mut tx, scope).await?);
            }
            lock_accounts(&mut tx, &accounts).await?;
            let (admission, limits) = match access {
                Access::Read => (Ok(()), Ok(FileLimits::default())),
                Access::Write | Access::Reclaim => {
                    self.authority
                        .lock_org_exclusive(&mut tx, scope.organization_id)
                        .await?;
                    if matches!(access, Access::Write) {
                        let admission = self
                            .authority
                            .check_write_access(&mut tx, scope.organization_id)
                            .await;
                        let limits = self
                            .authority
                            .file_limits(&mut tx, scope.organization_id)
                            .await;
                        (admission, limits)
                    } else {
                        (Ok(()), Ok(FileLimits::default()))
                    }
                }
            };
            let replay_ttl = if replay {
                self.authority.workspace_replay_ttl(&mut tx, scope).await?
            } else {
                events::DEFAULT_REPLAY_TTL
            };
            let mut workspace_ids = std::collections::BTreeSet::from([scope.workspace_id]);
            workspace_ids.extend(source.map(|s| s.workspace_id));
            if let (Some(plan), Some(owner), true, Ok(limits)) = (
                evictions.as_deref_mut(),
                chat_owner,
                admission.is_ok(),
                limits.as_ref(),
            ) {
                plan.preselect(&mut tx, scope, actor, owner, *limits)
                    .await?;
                workspace_ids.extend(&plan.workspaces);
            }
            for workspace_id in workspace_ids {
                lock_workspace(
                    &mut tx,
                    WorkspaceScope {
                        workspace_id,
                        ..scope
                    },
                )
                .await?;
            }
            if let Some(owner) = chat_owner
                && owner
                    .account_locks(&mut tx, scope)
                    .await?
                    .iter()
                    .any(|id| !accounts.contains(id))
            {
                tx.rollback().await?;
                continue;
            }
            let (live_account, actor) = caller
                .authorize(&self.authority, &mut tx, scope, action)
                .await?;
            if live_account != account {
                return Err(AuthorityError::Denied.into());
            }
            if let Some(s) = source
                && caller
                    .authorize(&self.authority, &mut tx, s, WorkspaceAction::FileRead)
                    .await?
                    .0
                    != source_account
            {
                return Err(AuthorityError::Denied.into());
            }
            if (admission.is_err() || limits.is_err())
                && let Some(owner) = chat_owner
            {
                owner
                    .authorize_before_admission_error(&mut tx, scope)
                    .await?;
            }
            if let Err(error) = admission {
                return Err(self.rollback_file_error(tx, scope, error.into()).await);
            }
            return Ok((tx, actor, limits?, replay_ttl));
        }
    }

    async fn rollback_file_error(
        &self,
        mut tx: Tx,
        scope: WorkspaceScope,
        mut error: FileError,
    ) -> FileError {
        if let FileError::Quota { manage_url, .. } = &mut error {
            match self.authority.limits(&mut tx, scope.organization_id).await {
                Ok(limits) => *manage_url = limits.manage_url,
                Err(error) => tracing::warn!(%error, "failed to resolve quota management URL"),
            }
        }
        if let Err(rollback) = tx.rollback().await {
            tracing::warn!(%rollback, "failed to roll back file operation");
        } else if let Some(quota) = error.quota_details() {
            self.authority
                .usage
                .record(crate::UsageEvent::QuotaRejected {
                    organization_id: scope.organization_id,
                    workspace_id: Some(scope.workspace_id),
                    quota,
                })
                .await;
        }
        error
    }

    pub async fn create_upload_intent(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        request: SpaceUpload<'_>,
    ) -> Result<UploadIntent> {
        let path = canonical_path(scope, request.uri)?;
        self.create_upload_at(
            caller,
            scope,
            &path,
            request.expected_revision,
            request.upload,
        )
        .await
    }

    pub(crate) async fn create_relative_upload(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        path: &str,
        expected_revision: i64,
        upload: Upload<'_>,
    ) -> Result<UploadIntent> {
        let path = canonical_relative_path(path)?;
        self.create_upload_at(caller, scope, &path, expected_revision, upload)
            .await
    }

    async fn create_upload_at(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        path: &str,
        expected_revision: i64,
        upload: Upload<'_>,
    ) -> Result<UploadIntent> {
        upload.validate()?;
        let (mut tx, actor, limits) = self.fenced(caller, scope, Access::Write).await?;
        let changes = StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let reservation = self
            .reserve_space(
                &mut tx,
                scope,
                actor,
                limits,
                path,
                expected_revision,
                upload,
            )
            .await;
        let intent = match reservation {
            Ok(intent) => intent,
            Err(error) => return Err(self.rollback_file_error(tx, scope, error).await),
        };
        let now = intents::now(&mut tx).await?;
        intent.check_live(now, "pending")?;
        changes.commit(tx, &self.authority).await?;
        self.upload_target(intent, now)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Scoped storage reservation and checked upload input"
    )]
    async fn reserve_space(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        actor: FileActor,
        limits: FileLimits,
        path: &str,
        expected_revision: i64,
        upload: Upload<'_>,
    ) -> Result<UploadRow> {
        let usage = intents::usage(db, scope).await?;
        if let Some(prior) =
            intents::by_operation(db, scope, actor, Pool::SpaceFiles, upload.operation_id).await?
        {
            upload.check_replay(&prior)?;
            if prior.canonical_path.as_deref() != Some(path)
                || prior.expected_revision != Some(expected_revision)
            {
                return Err(FileError::OperationConflict);
            }
            return Ok(prior);
        }
        let current = find_path(db, scope, path)
            .await?
            .map_or(0, |value| value.revision);
        revision(expected_revision, current)?;
        check_space_quota(db, scope, limits, usage, upload.size_bytes, true).await?;
        self.check_local_staging(db, scope, limits, upload.size_bytes)
            .await?;
        let expires_at = intents::now(db).await? + Duration::minutes(15);
        intents::insert(
            db,
            scope,
            Reservation {
                pool: Pool::SpaceFiles,
                actor,
                upload,
                target: Some((path, expected_revision)),
                owner_operation_id: None,
                expires_at,
                local: self.store.is_local(),
            },
        )
        .await
    }

    fn upload_target(&self, intent: UploadRow, now: OffsetDateTime) -> Result<UploadIntent> {
        crate::jobs::record_committed_wake(intent.expires_at);
        let ttl =
            std::time::Duration::try_from(intent.expires_at - now.max(OffsetDateTime::now_utc()))
                .map_err(|_| FileError::IntentUnavailable)?;
        let target = self.store.stage_upload(
            &intent.stage_key,
            intent.declared_size_bytes,
            &intent.declared_sha256,
            ttl,
        )?;
        Ok(UploadIntent {
            intent_id: intent.intent_id,
            stage_key: intent.stage_key,
            expires_at: intent.expires_at,
            target,
        })
    }

    /// Stage bytes without a SQL lock. Publication rechecks the durable intent independently.
    pub async fn stage_local_upload(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        id: Uuid,
        body: impl Stream<Item = io::Result<impl AsRef<[u8]>>> + Unpin,
    ) -> Result<()> {
        self.stage_upload(caller, scope, id, None, body).await
    }

    pub(crate) async fn stage_upload(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        id: Uuid,
        owner: Option<UploadOwner<'_>>,
        body: impl Stream<Item = io::Result<impl AsRef<[u8]>>> + Unpin,
    ) -> Result<()> {
        let ObjectStore::Local(root) = &self.store else {
            return Err(FileError::NotFound);
        };
        let (intent, now) = self
            .local_upload_admission(caller, scope, id, owner)
            .await?;
        intent.check_live(now, "pending")?;
        let writer = self
            .local_writers
            .try_claim(&intent.stage_key)
            .ok_or(FileError::IntentUnavailable)?;
        if tokio::fs::try_exists(root.join(&intent.stage_key))
            .await
            .map_err(StoreError::Io)?
        {
            return Err(FileError::IntentUnavailable);
        }
        let check_started = tokio::time::Instant::now();
        let (intent, now) = self
            .local_upload_admission(caller, scope, id, owner)
            .await?;
        intent.check_live(now, "pending")?;
        let ttl = std::time::Duration::try_from(intent.expires_at - now)
            .map_err(|_| FileError::IntentUnavailable)?;
        // Start the monotonic deadline before the DB clock read so a delayed check never
        // starts staging after the presigned-capability expiry used by GC.
        let deadline = check_started + ttl;
        if tokio::time::Instant::now() >= deadline {
            return Err(FileError::IntentUnavailable);
        }
        let (staged, output) = store::LocalStage::create(root, &intent.stage_key)?;
        tokio::time::timeout_at(
            deadline,
            store::stream_upload(
                output,
                body,
                intent.declared_size_bytes,
                &intent.declared_sha256,
            ),
        )
        .await
        .map_err(|_| FileError::IntentUnavailable)??;
        if tokio::time::Instant::now() >= deadline {
            return Err(FileError::IntentUnavailable);
        }
        staged
            .install(root, &intent.stage_key)
            .await
            .map_err(|error| match error {
                StoreError::Io(ref io) if io.kind() == io::ErrorKind::AlreadyExists => {
                    FileError::IntentUnavailable
                }
                error => error.into(),
            })?;

        drop(writer);

        // If cancellation, expiry or Workspace deletion won, that transition owns stage GC.
        // A publisher may already have claimed or consumed our exact, immutable staging object.
        let (live, now) = self
            .local_upload_admission(caller, scope, id, owner)
            .await?;
        match live.status.as_str() {
            "completed" => Ok(()),
            "publishing" => live.check_live(now, "publishing"),
            _ => live.check_live(now, "pending"),
        }
    }

    /// Logical quotas already serialize reservation creation on the Organization row.
    async fn check_local_staging(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        limits: FileLimits,
        size: i64,
    ) -> Result<()> {
        const FLOOR: i64 = 1024 * 1024 * 1024;
        if !self.store.is_local() {
            return Ok(());
        }
        let org_limit = if let Some(bytes) = limits.space_files_organization_bytes {
            bytes
        } else {
            let workspaces: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM workspaces WHERE organization_id=$1 AND status<>'deleted'",
            )
            .bind(scope.organization_id)
            .fetch_one(&mut *db)
            .await?;
            limits
                .space_files_workspace_bytes
                .unwrap_or(10 * FLOOR)
                .saturating_mul(workspaces)
        };
        let cap = org_limit
            .saturating_add(limits.chat_files_pool_bytes)
            .saturating_mul(2)
            .max(FLOOR);
        let reserved = sqlx::query_scalar(
            "SELECT COALESCE(sum(declared_size_bytes::numeric *
            (local_stage_reserved::int + local_copy_reserved::int)),0)::bigint FROM upload_intents
            WHERE organization_id=$1 AND (local_stage_reserved OR local_copy_reserved)",
        )
        .bind(scope.organization_id)
        .fetch_one(db)
        .await?;
        quota("local_staging_bytes", cap, reserved, size.saturating_mul(2))
    }

    async fn local_upload_admission(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        id: Uuid,
        owner: Option<UploadOwner<'_>>,
    ) -> Result<(UploadRow, OffsetDateTime)> {
        let (mut tx, actor, _) = self.fenced(caller, scope, Access::Write).await?;
        let intent = intents::get(&mut tx, scope, id).await?;
        intent.check_owner(actor, intent.pool)?;
        if let Some(owner) = owner {
            owner.check(&intent)?;
        }
        let now = intents::now(&mut tx).await?;
        tx.commit().await?;
        Ok((intent, now))
    }

    pub async fn cancel_upload_intent(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        id: Uuid,
    ) -> Result<()> {
        self.cancel(caller, scope, id, Pool::SpaceFiles, None).await
    }

    async fn cancel(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        id: Uuid,
        pool: Pool,
        owner: Option<UploadOwner<'_>>,
    ) -> Result<()> {
        let (mut tx, actor, _) = self.fenced(caller, scope, Access::Reclaim).await?;
        intents::usage(&mut tx, scope).await?;
        let changes = StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let intent = intents::locked(&mut tx, scope, id).await?;
        intent.check_owner(actor, pool)?;
        if let Some(owner) = owner {
            owner.check(&intent)?;
        }
        if intent.active() {
            let now = intents::now(&mut tx).await?;
            intents::finish(&mut tx, scope, &intent, Outcome::Cancel, now).await?;
        }
        let cleanup = intent.active() || intent.status == "cancelled";
        changes.commit(tx, &self.authority).await?;
        if cleanup && self.store.is_local() {
            self.reclaim_local_stage(scope, &intent.stage_key).await;
        }
        Ok(())
    }

    pub async fn publish_upload_intent(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        id: Uuid,
    ) -> Result<SpaceVersion> {
        let (mut tx, actor, _) = self.fenced(caller, scope, Access::Write).await?;
        intents::usage(&mut tx, scope).await?;
        let intent = intents::locked(&mut tx, scope, id).await?;
        intent.check_owner(actor, Pool::SpaceFiles)?;
        if let Some(version) = intent.result_version_id {
            let path = find_path(
                &mut tx,
                scope,
                intent
                    .canonical_path
                    .as_deref()
                    .ok_or(FileError::IntentUnavailable)?,
            )
            .await?
            .ok_or(FileError::NotFound)?;
            return version_by_ref(
                &mut tx,
                scope,
                VersionRef {
                    path_id: path.path_id,
                    version_id: version,
                },
            )
            .await;
        }
        let claim = intents::claim(&mut tx, scope, intent).await?;
        tx.commit().await?;
        let result = async {
            let blob = self.copy_claim(scope, &claim, &claim.stage_key).await?;
            let (mut tx, actor, limits, replay_ttl) = self
                .fenced_with_source(caller, scope, Access::Write, None, None, true, None)
                .await?;
            let changes = StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
            let (version, replay) =
                match Self::commit_space(&mut tx, scope, actor, limits, &claim, blob, replay_ttl)
                    .await
                {
                    Ok(result) => result,
                    Err(error) => return Err(self.rollback_file_error(tx, scope, error).await),
                };
            changes.commit(tx, &self.authority).await?;
            replay.committed(scope);
            Ok(version)
        }
        .await;
        self.clean_failure(scope, &claim, result).await
    }

    async fn copy_claim(
        &self,
        scope: WorkspaceScope,
        claim: &UploadRow,
        source: &str,
    ) -> Result<VerifiedBlob> {
        let candidate = claim
            .candidate_key
            .as_deref()
            .ok_or(FileError::IntentUnavailable)?;
        let local_keys = if self.store.is_local() {
            // Uploaded stages can still be retired. A published attachment is immutable
            // and may be read by several independent promotions at once.
            let stage = if source == claim.stage_key {
                Some(
                    self.local_writers
                        .try_claim(source)
                        .ok_or(FileError::IntentUnavailable)?,
                )
            } else {
                None
            };
            Some((
                stage,
                self.local_writers
                    .try_claim(candidate)
                    .ok_or(FileError::IntentUnavailable)?,
            ))
        } else {
            None
        };
        // A later item in a Chat batch may have been cancelled while an earlier copy ran.
        // For local copies, hold both keys across the fresh check and the copy itself.
        let live: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM upload_intents
            WHERE (organization_id, workspace_id, intent_id, claim_generation) = ($1,$2,$3,$4)
            AND status = 'publishing' AND expires_at > clock_timestamp())",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(claim.intent_id)
        .bind(claim.claim_generation)
        .fetch_one(&self.pool)
        .await?;
        if !live {
            return Err(FileError::IntentUnavailable);
        }
        Ok(self
            .store
            .seal_copy_guarded(
                source,
                candidate,
                claim.declared_size_bytes,
                &claim.declared_sha256,
                local_keys,
            )
            .await?)
    }

    async fn clean_failure<T>(
        &self,
        scope: WorkspaceScope,
        claim: &UploadRow,
        result: Result<T>,
    ) -> Result<T> {
        if result.is_err()
            && let Err(error) = self.fail_claim(scope, claim).await
        {
            tracing::warn!(intent_id = %claim.intent_id, %error, "failed to release file reservation; expiry will retry");
        }
        result
    }

    async fn fail_claim(&self, scope: WorkspaceScope, claim: &UploadRow) -> Result<()> {
        let mut tx = self.begin().await?;
        lock_workspace(&mut tx, scope).await?;
        intents::usage(&mut tx, scope).await?;
        let changes = StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let current = intents::locked(&mut tx, scope, claim.intent_id).await?;
        if current.status == "publishing" && current.claim_generation == claim.claim_generation {
            let now = intents::now(&mut tx).await?;
            intents::finish(&mut tx, scope, &current, Outcome::Fail, now).await?;
        }
        changes.commit(tx, &self.authority).await?;
        Ok(())
    }

    async fn commit_space(
        tx: &mut Tx,
        scope: WorkspaceScope,
        actor: FileActor,
        limits: FileLimits,
        claim: &UploadRow,
        blob: VerifiedBlob,
        replay_ttl: Duration,
    ) -> Result<(SpaceVersion, events::ReplayEffects)> {
        let usage = intents::usage(tx, scope).await?;
        let intent = intents::locked(tx, scope, claim.intent_id).await?;
        intent.check_owner(actor, Pool::SpaceFiles)?;
        intents::confirm(tx, scope, &intent, claim).await?;
        check_space_quota(tx, scope, limits, usage, blob.size_bytes, false).await?;
        let canonical = intent
            .canonical_path
            .as_deref()
            .ok_or(FileError::IntentUnavailable)?;
        let prior = find_path(tx, scope, canonical).await?;
        let current = prior.as_ref().map_or(0, |value| value.revision);
        revision(
            intent
                .expected_revision
                .ok_or(FileError::IntentUnavailable)?,
            current,
        )?;
        let replaced = prior
            .as_ref()
            .is_some_and(|value| value.current_version_id.is_some());
        let path_id = if let Some(path) = prior {
            path.path_id
        } else {
            let path_id = Uuid::new_v4();
            sqlx::query("INSERT INTO space_paths (organization_id, workspace_id, path_id, canonical_path) VALUES ($1,$2,$3,$4)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(path_id).bind(canonical).execute(&mut **tx).await?;
            path_id
        };
        let (account, principal) = actor.ids();
        let version: SpaceVersion = sqlx::query_as("INSERT INTO space_file_versions
            (organization_id, workspace_id, path_id, version_id, storage_key, size_bytes, sha256, content_type, created_by_account_id, created_by_principal_id)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) RETURNING *")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(path_id).bind(Uuid::new_v4()).bind(blob.storage_key)
            .bind(blob.size_bytes).bind(blob.sha256).bind(&intent.content_type).bind(account).bind(principal).fetch_one(&mut **tx).await?;
        let path = set_path(tx, scope, path_id, Some(version.version_id)).await?;
        let now = intents::now(tx).await?;
        intents::finish(
            tx,
            scope,
            &intent,
            Outcome::Admit(Some(version.version_id)),
            now,
        )
        .await?;
        let replay = append(
            tx,
            scope,
            actor,
            &path,
            if replaced {
                "space_file.replaced"
            } else {
                "space_file.published"
            },
            now,
            replay_ttl,
        )
        .await?;
        Ok((version, replay))
    }

    pub async fn get_path(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        uri: &str,
    ) -> Result<SpacePath> {
        let path = canonical_path(scope, uri)?;
        let mut tx = self.begin_read().await?;
        caller
            .authorize(&self.authority, &mut tx, scope, WorkspaceAction::FileRead)
            .await?;
        find_path(&mut tx, scope, &path)
            .await?
            .ok_or(FileError::NotFound)
    }

    pub async fn list_paths(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<SpacePath>> {
        if !(1..=1000).contains(&limit) {
            return Err(FileError::Invalid("path list limit"));
        }
        let mut tx = self.begin_read().await?;
        caller
            .authorize(&self.authority, &mut tx, scope, WorkspaceAction::FileRead)
            .await?;
        list_active_paths(&mut tx, scope, None, after, limit).await
    }

    pub async fn get_version(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        reference: VersionRef,
    ) -> Result<SpaceVersion> {
        let mut tx = self.begin_read().await?;
        caller
            .authorize(&self.authority, &mut tx, scope, WorkspaceAction::FileRead)
            .await?;
        version_by_ref(&mut tx, scope, reference).await
    }

    /// Resolve a path and its current immutable version together under the caller's read authority.
    /// Use [`Self::begin_read_snapshot`] to pin versions across later object I/O.
    ///
    /// # Errors
    /// Rejects unauthorized readers, invalid paths, missing files, or database failures.
    pub async fn get_current_version(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        uri: &str,
    ) -> Result<(SpacePath, SpaceVersion)> {
        let path = canonical_path(scope, uri)?;
        let mut tx = self.begin_read().await?;
        caller
            .authorize(&self.authority, &mut tx, scope, WorkspaceAction::FileRead)
            .await?;
        let path = find_path(&mut tx, scope, &path)
            .await?
            .ok_or(FileError::NotFound)?;
        let version_id = path.current_version_id.ok_or(FileError::NotFound)?;
        let version = version_by_ref(
            &mut tx,
            scope,
            VersionRef {
                path_id: path.path_id,
                version_id,
            },
        )
        .await?;
        tx.commit().await?;
        Ok((path, version))
    }

    /// Accounting counters for trusted Core callers. Project Chat Files usage through the
    /// owner's visibility predicate before including it in a principal-facing response.
    pub async fn usage(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
    ) -> Result<WorkspaceUsage> {
        let mut tx = self.begin_read().await?;
        caller
            .authorize(&self.authority, &mut tx, scope, WorkspaceAction::FileRead)
            .await?;
        Ok(workspace_usage(&mut tx, scope).await?)
    }

    pub async fn delete_path(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        uri: &str,
        expected_revision: i64,
    ) -> Result<SpacePath> {
        let canonical = canonical_path(scope, uri)?;
        self.delete_at(
            caller,
            scope,
            PathLookup::Canonical(&canonical),
            expected_revision,
        )
        .await
    }

    pub(crate) async fn delete_at(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        lookup: PathLookup<'_>,
        expected_revision: i64,
    ) -> Result<SpacePath> {
        let (mut tx, actor, _, replay_ttl) = self
            .fenced_with_source(caller, scope, Access::Reclaim, None, None, true, None)
            .await?;
        intents::usage(&mut tx, scope).await?;
        let changes = StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let path = lookup.find(&mut tx, scope).await?;
        revision(expected_revision, path.revision)?;
        if path.current_version_id.is_none() {
            return Ok(path);
        }
        let path = set_path(&mut tx, scope, path.path_id, None).await?;
        let now = intents::now(&mut tx).await?;
        let versions: Vec<SpaceVersion> = sqlx::query_as("SELECT * FROM space_file_versions
            WHERE (organization_id, workspace_id, path_id) = ($1, $2, $3) AND deleted_at IS NULL ORDER BY version_id FOR UPDATE")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(path.path_id).fetch_all(&mut *tx).await?;
        sqlx::query(
            "UPDATE space_file_versions SET retirement_requested_at = $4
            WHERE (organization_id, workspace_id, path_id) = ($1, $2, $3) AND deleted_at IS NULL",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(path.path_id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        self.retire_versions(&mut tx, scope, versions, now).await?;
        let replay = append(
            &mut tx,
            scope,
            actor,
            &path,
            "space_file.deleted",
            now,
            replay_ttl,
        )
        .await?;
        changes.commit(tx, &self.authority).await?;
        replay.committed(scope);
        crate::jobs::record_committed_wake(now);
        Ok(path)
    }

    pub(crate) async fn retire_unpinned(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        version: VersionRef,
    ) -> Result<Option<OffsetDateTime>> {
        let row = sqlx::query_as(
            "SELECT * FROM space_file_versions
            WHERE (organization_id,workspace_id,path_id,version_id) = ($1,$2,$3,$4)
              AND retirement_requested_at IS NOT NULL AND deleted_at IS NULL FOR UPDATE",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(version.path_id)
        .bind(version.version_id)
        .fetch_optional(&mut *db)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let now = intents::now(db).await?;
        self.retire_versions(db, scope, vec![row], now).await?;
        Ok(Some(now))
    }

    async fn retire_versions(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        versions: Vec<SpaceVersion>,
        now: OffsetDateTime,
    ) -> Result<()> {
        let mut deleted = Vec::new();
        for version in versions {
            if !self
                .references
                .card_pinned(db, scope, version.reference())
                .await?
            {
                sqlx::query("UPDATE space_file_versions SET deleted_at = $5 WHERE (organization_id, workspace_id, path_id, version_id) = ($1,$2,$3,$4)")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(version.path_id).bind(version.version_id).bind(now).execute(&mut *db).await?;
                deleted.push(version);
            }
        }
        let bytes = deleted
            .iter()
            .map(|version| version.size_bytes)
            .sum::<i64>();
        intents::adjust(db, scope, Pool::SpaceFiles, -bytes, 0).await?;
        deleted.sort_unstable_by(|a, b| a.storage_key.cmp(&b.storage_key));
        for version in deleted {
            gc::enqueue(
                db,
                scope,
                &version.storage_key,
                version.read_pinned_until.unwrap_or(now).max(now),
            )
            .await?;
        }
        Ok(())
    }

    pub async fn begin_read_snapshot(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        references: &[VersionRef],
        ttl: Duration,
    ) -> Result<ReadSnapshotLease> {
        if references.is_empty()
            || references.len() > 64
            || !ttl.is_positive()
            || ttl > Duration::minutes(15)
        {
            return Err(FileError::Invalid("read snapshot bounds"));
        }
        let (mut tx, _, _) = self.fenced(caller, scope, Access::Read).await?;
        let expires_at = intents::now(&mut tx).await? + ttl;
        let mut references = references.to_vec();
        references.sort_unstable();
        references.dedup();
        let mut versions = Vec::with_capacity(references.len());
        for reference in references {
            let version = sqlx::query_as("UPDATE space_file_versions v SET read_pinned_until = GREATEST(COALESCE(read_pinned_until, '-infinity'), $5)
                WHERE (v.organization_id, v.workspace_id, v.path_id, v.version_id) = ($1,$2,$3,$4) AND v.deleted_at IS NULL
                AND NOT EXISTS (SELECT 1 FROM blob_gc_jobs g WHERE g.storage_key = v.storage_key)
                RETURNING v.*")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(reference.path_id).bind(reference.version_id).bind(expires_at)
                .fetch_optional(&mut *tx).await?.ok_or(FileError::NotFound)?;
            versions.push(version);
        }
        tx.commit().await?;
        Ok(ReadSnapshotLease {
            expires_at,
            versions,
        })
    }
}

async fn check_space_quota(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    limits: FileLimits,
    usage: WorkspaceUsage,
    size: i64,
    reserve: bool,
) -> Result<()> {
    quota("max_file_size_bytes", limits.max_file_size_bytes, 0, size)?;
    let additional = if reserve { size } else { 0 };
    let current = usage.space_files_bytes + usage.space_files_reserved_bytes;
    // BIGINT accounting is bounded even if a deployment leaves its Workspace limit unset.
    quota(
        "space_files_workspace_bytes",
        limits.space_files_workspace_bytes.unwrap_or(i64::MAX),
        current,
        additional,
    )?;
    if let Some(max) = limits.space_files_organization_bytes {
        let current: Option<i64> = sqlx::query_scalar("SELECT LEAST(COALESCE(SUM(space_files_bytes::numeric + space_files_reserved_bytes), 0), 9223372036854775807)::bigint
            FROM workspace_usage WHERE organization_id = $1")
            .bind(scope.organization_id).fetch_one(db).await?;
        quota(
            "space_files_organization_bytes",
            max,
            current
                .unwrap_or_default()
                .saturating_add(limits.external_organization_bytes.max(0)),
            additional,
        )?;
    }
    Ok(())
}

pub(crate) fn quota_scope(metric: &str) -> &'static str {
    match metric {
        "space_files_organization_bytes"
        | "local_staging_bytes"
        | "chat_files_reserved_bytes"
        | "chat_files_pool_bytes"
        | "chat_pending_per_actor"
        | "chat_issuance_per_window"
        | "chat_admitted_bytes_per_window" => "organization",
        _ => "workspace",
    }
}

fn quota(limit: &'static str, max: i64, current: i64, add: i64) -> Result<()> {
    if current.checked_add(add).is_none_or(|sum| sum > max) {
        return Err(FileError::Quota {
            manage_url: None,
            limit,
            max,
            current: (quota_scope(limit) == "workspace").then_some(current),
        });
    }
    Ok(())
}

pub(crate) enum PathLookup<'a> {
    Canonical(&'a str),
    Id(Uuid),
}

impl PathLookup<'_> {
    pub(crate) async fn find(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
    ) -> Result<SpacePath> {
        match self {
            Self::Canonical(path) => find_path(db, scope, path).await?,
            Self::Id(id) => sqlx::query_as(
                "SELECT * FROM space_paths WHERE (organization_id, workspace_id, path_id) = ($1, $2, $3)",
            ).bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_optional(db).await?,
        }.ok_or(FileError::NotFound)
    }
}

pub(crate) async fn list_active_paths(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    prefix: Option<&str>,
    after: Option<&str>,
    limit: u32,
) -> Result<Vec<SpacePath>> {
    Ok(sqlx::query_as(
        "SELECT * FROM space_paths WHERE (organization_id, workspace_id) = ($1, $2)
        AND current_version_id IS NOT NULL AND ($3::text IS NULL OR starts_with(canonical_path, $3))
        AND ($4::text IS NULL OR canonical_path > $4) ORDER BY canonical_path LIMIT $5",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(prefix)
    .bind(after)
    .bind(i64::from(limit))
    .fetch_all(db)
    .await?)
}

pub(crate) async fn workspace_usage(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> sqlx::Result<WorkspaceUsage> {
    Ok(sqlx::query_as(
        "SELECT * FROM workspace_usage WHERE (organization_id, workspace_id) = ($1, $2)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_optional(db)
    .await?
    .unwrap_or_default())
}

/// The caller holds Organization `ReadUsage`, which grants read access to all of its non-deleted Workspaces.
pub(crate) async fn organization_usage(
    db: &mut PgConnection,
    authorizer: crate::authority::Authorizer,
    org: Uuid,
    actor: FileActor,
    retention: Option<Duration>,
) -> Result<WorkspaceUsage> {
    let (space_files_bytes, space_files_reserved_bytes) = sqlx::query_as(
        "SELECT LEAST(COALESCE(SUM(space_files_bytes), 0), 9223372036854775807)::bigint,
            LEAST(COALESCE(SUM(space_files_reserved_bytes), 0), 9223372036854775807)::bigint
         FROM workspace_usage WHERE organization_id = $1",
    )
    .bind(org)
    .fetch_one(&mut *db)
    .await?;
    let (chat_files_bytes, chat_files_reserved_bytes) =
        crate::kanban::attachments::visible_chat_usage(db, authorizer, org, None, actor, retention)
            .await?;
    Ok(WorkspaceUsage {
        space_files_bytes,
        space_files_reserved_bytes,
        chat_files_bytes,
        chat_files_reserved_bytes,
    })
}

async fn find_path(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    canonical: &str,
) -> Result<Option<SpacePath>> {
    Ok(sqlx::query_as("SELECT * FROM space_paths WHERE (organization_id, workspace_id, canonical_path) = ($1,$2,$3)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(canonical).fetch_optional(db).await?)
}

async fn set_path(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    path: Uuid,
    version: Option<Uuid>,
) -> Result<SpacePath> {
    Ok(sqlx::query_as("UPDATE space_paths SET current_version_id = $4, revision = revision + 1, updated_at = clock_timestamp()
            WHERE (organization_id, workspace_id, path_id) = ($1,$2,$3) RETURNING *")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(path).bind(version).fetch_one(db).await?)
}

pub(crate) async fn version_by_ref(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    reference: VersionRef,
) -> Result<SpaceVersion> {
    sqlx::query_as("SELECT * FROM space_file_versions v WHERE (v.organization_id, v.workspace_id, v.path_id, v.version_id) = ($1,$2,$3,$4)
        AND v.deleted_at IS NULL AND NOT EXISTS (SELECT 1 FROM blob_gc_jobs g WHERE g.storage_key = v.storage_key)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(reference.path_id).bind(reference.version_id)
        .fetch_optional(db).await?.ok_or(FileError::NotFound)
}

async fn append(
    tx: &mut Tx,
    scope: WorkspaceScope,
    actor: FileActor,
    path: &SpacePath,
    kind: &str,
    now: OffsetDateTime,
    replay_ttl: Duration,
) -> Result<events::ReplayEffects> {
    let (actor_kind, actor_id) = match actor {
        FileActor::Account(id) => ("human", id),
        FileActor::Agent(id) => ("agent", id),
    };
    let entry = events::append_with_wake(tx, scope, WorkspaceEventInput {
        event_id: Uuid::new_v4(), event_type: kind.to_owned(), resource_kind: "space_file".to_owned(), resource_id: path.path_id,
        resource_revision: Some(path.revision), actor_kind: actor_kind.to_owned(), actor_id: Some(actor_id), audit_event_id: None,
        correlation_id: None, causation_id: None, payload: serde_json::json!({"path": path.canonical_path, "version_id": path.current_version_id}),
        occurred_at: now,
    }, now + replay_ttl).await?;
    Ok(events::ReplayEffects::one(None, entry))
}

fn revision(expected: i64, current: i64) -> Result<()> {
    if expected < 0 {
        return Err(FileError::Invalid("expected revision"));
    }
    if expected != current {
        return Err(FileError::Revision { current });
    }
    Ok(())
}

/// Decode URI segments once and return the normalized, Workspace-relative index key.
pub fn canonical_path(scope: WorkspaceScope, uri: &str) -> Result<String> {
    let invalid = FileError::Invalid("space path");
    let (workspace, body) = uri
        .strip_prefix("space://")
        .and_then(|uri| uri.split_once('/'))
        .ok_or(invalid)?;
    if Uuid::parse_str(workspace).ok() != Some(scope.workspace_id) || body.len() > 3072 {
        return Err(FileError::Invalid("space path"));
    }
    normalize_parts(body.split('/').map(|part| {
        for (i, byte) in part.bytes().enumerate() {
            if byte == b'%'
                && !part
                    .as_bytes()
                    .get(i + 1..i + 3)
                    .is_some_and(|code| code.iter().all(u8::is_ascii_hexdigit))
            {
                return Err(FileError::Invalid("space path escape"));
            }
        }
        percent_decode_str(part)
            .decode_utf8()
            .map_err(|_| FileError::Invalid("space path encoding"))
    }))
}

/// Validate relative wire paths after transport decoding. Percent characters are literal.
pub(crate) fn canonical_relative_path(path: &str) -> Result<String> {
    if path.len() > 3072 {
        return Err(FileError::Invalid("space path length"));
    }
    normalize_parts(path.split('/').map(|part| Ok(Cow::Borrowed(part))))
}

fn normalize_parts<'a>(parts: impl Iterator<Item = Result<Cow<'a, str>>>) -> Result<String> {
    let mut canonical = String::new();
    for part in parts {
        let part: String = part?.nfc().collect();
        let alias = part
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        let device = matches!(
            alias.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || alias
            .strip_prefix("COM")
            .or_else(|| alias.strip_prefix("LPT"))
            .is_some_and(|n| {
                matches!(
                    n,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });
        if part.is_empty()
            || part.len() > 255
            || part.ends_with(['.', ' '])
            || device
            || part
                .chars()
                .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
        {
            return Err(FileError::Invalid("space path segment"));
        }
        if !canonical.is_empty() {
            canonical.push('/');
        }
        canonical.push_str(&part);
    }
    if canonical.len() > 1024 {
        return Err(FileError::Invalid("space path length"));
    }
    Ok(canonical)
}
