//! PostgreSQL publication and read fences for immutable Workspace files.

#![allow(clippy::missing_errors_doc)]

pub mod chat;
pub mod gc;
pub(crate) mod intents;
mod namespace;
pub mod store;

pub(crate) use namespace::managed_read_namespace;
pub use namespace::{Drive, FileNamespace, FileRequestScope};
use namespace::{FileClaim, FileIdentity};

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    future::Future,
    io,
    pin::Pin,
    sync::Arc,
};

use futures_util::Stream;

use percent_encoding::percent_decode_str;
use sqlx::{AssertSqlSafe, PgConnection, PgPool, Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use unicode_normalization::UnicodeNormalization as _;
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService, BearerSurface, VerifiedSession},
    authority::{
        Authority, AuthorityError, HumanCaller, WorkspaceAction, WorkspaceScope, lock_accounts,
        lock_workspace,
    },
    dispatch::ManagedToolCaller,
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
    #[error("Space Files download budget exhausted")]
    DownloadBatchRateLimited { retry_after: u64 },
    #[error("file or intent not found")]
    NotFound,
    #[error("file revision conflict (current revision: {current})")]
    Revision { current: i64 },
    #[error("stale thread epoch (current: {current})")]
    ChatThreadEpoch { current: i64 },
    #[error("file version remains referenced")]
    Referenced,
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

impl From<crate::idempotency::Error> for FileError {
    fn from(error: crate::idempotency::Error) -> Self {
        use crate::idempotency::Error;
        match error {
            Error::Authority(AuthorityError::IdempotencyConflict) => Self::OperationConflict,
            Error::Authority(error) => Self::Authority(error),
            Error::Database(error) => Self::Database(error),
            Error::Invalid(message) => Self::Invalid(message),
        }
    }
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
pub(crate) struct StorageChanges(Vec<(FileNamespace, WorkspaceUsage)>);

impl StorageChanges {
    pub(crate) async fn capture(
        db: &mut PgConnection,
        authority: &Authority,
        scopes: impl IntoIterator<Item = impl Into<FileNamespace> + Send> + Send,
    ) -> sqlx::Result<Self> {
        let mut changes = Self::default();
        if authority.usage.enabled() {
            for scope in scopes {
                let scope = scope.into();
                changes.0.push((scope, namespace_usage(db, scope).await?));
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
            let after = namespace_usage(db, scope).await?;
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
    Managed(&'a ManagedToolCaller),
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
            Self::Managed(_) => return Err(AuthorityError::Denied.into()),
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

/// Current Space Files to resolve inside a locked Workspace.
/// Paths accept `space://` URIs or namespace-relative paths.
pub enum WorkspaceSource<'a> {
    /// Every selected path must have a current version.
    Paths(&'a [String]),
    /// Resolve only candidates with a current version. The limit applies to matches.
    ExistingPaths(&'a [String]),
    Tree(&'a str),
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
pub enum CopySource<'a> {
    Chat(&'a dyn chat::ChatOwner, chat::ChatSource),
    Space(FileRequestScope, VersionRef),
}

struct CopyBlob {
    storage_key: String,
    content_type: String,
    size_bytes: i64,
    sha256: String,
}

impl CopySource<'_> {
    fn request(self) -> FileRequestScope {
        match self {
            Self::Chat(_, source) => source.scope.into(),
            Self::Space(scope, _) => scope,
        }
    }

    async fn read(
        self,
        tx: &mut Tx,
        identity: FileIdentity,
        limits: FileLimits,
    ) -> Result<CopyBlob> {
        let (storage_key, content_type, size_bytes, sha256) = match self {
            Self::Chat(owner, source) => {
                let file = chat::read_source(tx, owner, identity.actor, source, limits).await?;
                (
                    file.storage_key,
                    file.content_type,
                    file.size_bytes,
                    file.sha256,
                )
            }
            Self::Space(_, version) => {
                let file = version_by_ref(tx, identity.namespace, version).await?;
                (
                    file.storage_key,
                    file.content_type,
                    file.size_bytes,
                    file.sha256,
                )
            }
        };
        Ok(CopyBlob {
            storage_key,
            content_type,
            size_bytes,
            sha256,
        })
    }
}

#[derive(Clone, Copy)]
enum Access {
    Read,
    Write,
    Reclaim,
}

struct ScopedTransaction {
    tx: Tx,
    identity: FileIdentity,
    claim: Option<FileClaim>,
    source: Option<(FileIdentity, Option<FileClaim>)>,
    limits: FileLimits,
    replay_ttl: Duration,
}

impl SpaceFiles {
    #[must_use]
    pub fn new(pool: PgPool, authority: Authority, store: ObjectStore) -> Self {
        Self {
            pool,
            authority,
            store,
            local_writers: store::LocalWriters::default(),
            references: Arc::new(chat::References),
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

    // Chat Files retain their owner-account and Organization-wide eviction fences.
    async fn fenced_chat(
        &self,
        caller: FileCaller<'_>,
        scope: WorkspaceScope,
        owner: &dyn chat::ChatOwner,
        replay: bool,
        mut evictions: Option<&mut chat::ChatEvictions>,
    ) -> Result<(Tx, FileActor, FileLimits, Duration)> {
        loop {
            let mut tx = self.begin().await?;
            let action = WorkspaceAction::FileWrite;
            let (account, actor) = caller
                .authorize(&self.authority, &mut tx, scope, action)
                .await?;
            let mut accounts = owner.account_locks(&mut tx, scope).await?;
            accounts.push(account);
            lock_accounts(&mut tx, &accounts).await?;
            self.authority
                .lock_org_exclusive(&mut tx, scope.organization_id)
                .await?;
            let admission = self
                .authority
                .check_write_access(&mut tx, scope.organization_id)
                .await;
            let limits = self
                .authority
                .file_limits(&mut tx, scope.organization_id)
                .await;
            let replay_ttl = if replay {
                self.authority.workspace_replay_ttl(&mut tx, scope).await?
            } else {
                events::DEFAULT_REPLAY_TTL
            };
            let mut workspace_ids = std::collections::BTreeSet::from([scope.workspace_id]);
            if let (Some(plan), true, Ok(limits)) =
                (evictions.as_deref_mut(), admission.is_ok(), limits.as_ref())
            {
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
            if owner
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
            if admission.is_err() || limits.is_err() {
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

    /// Fence all identifiers before issuing queries that can publish, pin, or retire bytes.
    #[allow(clippy::too_many_lines)] // One transaction owns the complete lock order.
    async fn fenced_scoped(
        &self,
        caller: FileCaller<'_>,
        target: FileRequestScope,
        access: Access,
        source: Option<FileRequestScope>,
    ) -> Result<ScopedTransaction> {
        let org = target.organization_id;
        if source.is_some_and(|scope| scope.organization_id != org) {
            return Err(AuthorityError::Denied.into());
        }
        let mut tx = self.begin().await?;
        let write = !matches!(access, Access::Read);
        let identity = caller
            .identify(&self.authority, &mut tx, target, write)
            .await?;
        let source_identity = if let Some(scope) = source {
            Some(
                caller
                    .identify(&self.authority, &mut tx, scope, false)
                    .await?,
            )
        } else {
            None
        };
        let mut accounts = Vec::from_iter(identity.account);
        accounts.extend(source_identity.and_then(|source| source.account));
        lock_accounts(&mut tx, &accounts).await?;
        if matches!(access, Access::Write)
            || (write && identity.namespace.drive == Drive::Organization)
        {
            self.authority.lock_org_exclusive(&mut tx, org).await?;
        } else if write {
            // Keep the GC foreign key's Organization lock ahead of all namespace fences.
            self.authority.lock_org_shared(&mut tx, org).await?;
        }
        let admission = if matches!(access, Access::Write) {
            self.authority.check_write_access(&mut tx, org).await
        } else {
            Ok(())
        };
        let limits = if matches!(access, Access::Write) {
            self.authority.file_limits(&mut tx, org).await
        } else {
            Ok(FileLimits::default())
        };
        let replay_ttl = match identity.namespace.workspace() {
            Some(scope) if write => self.authority.workspace_replay_ttl(&mut tx, scope).await?,
            _ => events::DEFAULT_REPLAY_TTL,
        };
        let mut owners = std::collections::BTreeSet::new();
        owners.extend(identity.namespace.owner());
        owners.extend(source_identity.and_then(|s| s.namespace.owner()));
        for owner in owners {
            crate::authority::lock_personal_member(&mut tx, org, owner).await?;
        }
        let mut workspaces = std::collections::BTreeSet::new();
        for (request, resolved) in [(Some(target), Some(identity)), (source, source_identity)] {
            if let (Some(request), Some(resolved)) = (request, resolved) {
                workspaces.extend(resolved.namespace.workspace_id());
                if matches!(caller, FileCaller::Agent(..) | FileCaller::Delegated(..)) {
                    workspaces.extend(request.entry_workspace_id);
                }
            }
        }
        for workspace_id in workspaces {
            lock_workspace(
                &mut tx,
                WorkspaceScope {
                    organization_id: org,
                    workspace_id,
                },
            )
            .await?;
        }
        let live = caller
            .identify(&self.authority, &mut tx, target, write)
            .await?;
        if (live.account, live.actor) != (identity.account, identity.actor) {
            return Err(AuthorityError::Denied.into());
        }
        let claim = caller.file_claim(&mut tx, target, live).await?;
        let source = if let (Some(request), Some(prior)) = (source, source_identity) {
            let live = caller
                .identify(&self.authority, &mut tx, request, false)
                .await?;
            if (live.account, live.actor) != (prior.account, prior.actor) {
                return Err(AuthorityError::Denied.into());
            }
            Some((live, caller.file_claim(&mut tx, request, live).await?))
        } else {
            None
        };
        if let Err(error) = admission {
            return Err(self
                .rollback_file_error(tx, live.namespace, error.into())
                .await);
        }
        Ok(ScopedTransaction {
            tx,
            identity: live,
            claim,
            source,
            limits: limits?,
            replay_ttl,
        })
    }

    async fn fenced_copy(
        &self,
        caller: FileCaller<'_>,
        target: FileRequestScope,
        source: CopySource<'_>,
    ) -> Result<ScopedTransaction> {
        let FileCaller::Managed(caller) = caller else {
            return self
                .fenced_scoped(caller, target, Access::Write, Some(source.request()))
                .await;
        };
        let scope = caller.scope();
        if !matches!(source, CopySource::Chat(_, chat) if chat.scope == scope)
            || target.scope != owlspace_types::files::SpaceFileScope::Workspace
            || target.entry()? != scope
            || target
                .delivery_id
                .is_some_and(|id| id != caller.delivery_id())
        {
            return Err(FileError::NotFound);
        }
        let mut tx = self.begin().await?;
        let accounts = caller.account_locks(&mut tx, scope).await?;
        lock_accounts(&mut tx, &accounts).await?;
        self.authority
            .lock_org_exclusive(&mut tx, scope.organization_id)
            .await?;
        let admission = self
            .authority
            .check_write_access(&mut tx, scope.organization_id)
            .await;
        let limits = self
            .authority
            .file_limits(&mut tx, scope.organization_id)
            .await;
        let replay_ttl = self.authority.workspace_replay_ttl(&mut tx, scope).await?;
        lock_workspace(&mut tx, scope).await?;
        let access = caller
            .authorize_in(&mut tx, scope, WorkspaceAction::FileWrite)
            .await?;
        caller
            .authorize_in(&mut tx, scope, WorkspaceAction::FileRead)
            .await?;
        if let Err(error) = admission {
            return Err(self.rollback_file_error(tx, scope, error.into()).await);
        }
        let identity = FileIdentity::managed(scope, access.agent);
        Ok(ScopedTransaction {
            tx,
            identity,
            claim: None,
            source: Some((identity, None)),
            limits: limits?,
            replay_ttl,
        })
    }

    async fn check_copy_worker(caller: FileCaller<'_>, tx: &mut Tx) -> Result<()> {
        if let FileCaller::Managed(caller) = caller {
            caller
                .authorize_in(tx, caller.scope(), WorkspaceAction::FileWrite)
                .await?;
        }
        Ok(())
    }

    async fn rollback_file_error(
        &self,
        mut tx: Tx,
        scope: impl Into<FileNamespace> + Send,
        mut error: FileError,
    ) -> FileError {
        let scope = scope.into();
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
                    workspace_id: scope.workspace_id(),
                    quota,
                })
                .await;
        }
        error
    }

    pub async fn create_upload_intent(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
        request: SpaceUpload<'_>,
    ) -> Result<UploadIntent> {
        let scope = scope.into();
        let path = canonical_for(scope, request.uri)?;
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
        scope: impl Into<FileRequestScope> + Send,
        path: &str,
        expected_revision: i64,
        upload: Upload<'_>,
    ) -> Result<UploadIntent> {
        let scope = scope.into();
        let path = canonical_input(scope, path)?;
        self.create_upload_at(caller, scope, &path, expected_revision, upload)
            .await
    }

    async fn create_upload_at(
        &self,
        caller: FileCaller<'_>,
        scope: FileRequestScope,
        path: &str,
        expected_revision: i64,
        upload: Upload<'_>,
    ) -> Result<UploadIntent> {
        upload.validate()?;
        let ScopedTransaction {
            mut tx,
            identity,
            limits,
            claim,
            ..
        } = self
            .fenced_scoped(caller, scope, Access::Write, None)
            .await?;
        let scope = identity.namespace;
        let changes = StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let reservation = self
            .reserve_space(
                &mut tx,
                scope,
                identity.actor,
                limits,
                path,
                expected_revision,
                upload,
                None,
                claim,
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
        scope: FileNamespace,
        actor: FileActor,
        limits: FileLimits,
        path: &str,
        expected_revision: i64,
        upload: Upload<'_>,
        source_key: Option<&str>,
        claim: Option<FileClaim>,
    ) -> Result<UploadRow> {
        if let Some(prior) =
            intents::by_operation(db, scope, actor, Pool::SpaceFiles, upload.operation_id).await?
        {
            upload.check_replay(&prior)?;
            prior.check_claim(claim)?;
            if prior.canonical_path.as_deref() != Some(path)
                || prior.expected_revision != Some(expected_revision)
                || prior.source_key.as_deref() != source_key
            {
                return Err(FileError::OperationConflict);
            }
            return Ok(prior);
        }
        let current = find_path(db, scope, path)
            .await?
            .map_or(0, |value| value.revision);
        revision(expected_revision, current)?;
        check_space_quota(db, scope, limits, upload.size_bytes, true).await?;
        self.check_local_staging(db, scope, limits, upload.size_bytes, source_key.is_some())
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
                source_key,
                claim,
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
        scope: impl Into<FileRequestScope> + Send,
        id: Uuid,
        body: impl Stream<Item = io::Result<impl AsRef<[u8]>>> + Unpin,
    ) -> Result<()> {
        self.stage_upload(caller, scope, id, None, body).await
    }

    pub(crate) async fn stage_upload(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
        id: Uuid,
        owner: Option<UploadOwner<'_>>,
        body: impl Stream<Item = io::Result<impl AsRef<[u8]>>> + Unpin,
    ) -> Result<()> {
        let scope = scope.into();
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
        scope: impl Into<FileNamespace> + Send,
        limits: FileLimits,
        size: i64,
        server_side_copy: bool,
    ) -> Result<()> {
        const FLOOR: i64 = 1024 * 1024 * 1024;
        let scope = scope.into();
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
        // Uploads need a stage and a candidate; a server-side copy only needs the candidate.
        let copies = if server_side_copy { 1 } else { 2 };
        quota(
            "local_staging_bytes",
            cap,
            reserved,
            size.saturating_mul(copies),
        )
    }

    async fn local_upload_admission(
        &self,
        caller: FileCaller<'_>,
        scope: FileRequestScope,
        id: Uuid,
        owner: Option<UploadOwner<'_>>,
    ) -> Result<(UploadRow, OffsetDateTime)> {
        let ScopedTransaction {
            mut tx,
            identity,
            claim,
            ..
        } = self
            .fenced_scoped(caller, scope, Access::Write, None)
            .await?;
        let intent = intents::get(&mut tx, identity.namespace, id).await?;
        intent.check_owner(identity.actor, intent.pool)?;
        intent.check_claim(claim)?;
        if intent.source_key.is_some() {
            return Err(FileError::IntentUnavailable);
        }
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
        scope: impl Into<FileRequestScope> + Send,
        id: Uuid,
    ) -> Result<()> {
        self.cancel(caller, scope, id, Pool::SpaceFiles, None).await
    }

    async fn cancel(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
        id: Uuid,
        pool: Pool,
        owner: Option<UploadOwner<'_>>,
    ) -> Result<()> {
        let ScopedTransaction {
            mut tx,
            identity,
            claim,
            ..
        } = self
            .fenced_scoped(caller, scope.into(), Access::Reclaim, None)
            .await?;
        let scope = identity.namespace;
        let changes = StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let intent = intents::locked(&mut tx, scope, id).await?;
        intent.check_owner(identity.actor, pool)?;
        intent.check_claim(claim)?;
        if let Some(owner) = owner {
            owner.check(&intent)?;
        }
        if intent.active() {
            let now = intents::now(&mut tx).await?;
            intents::finish(&mut tx, scope, &intent, Outcome::Cancel, now).await?;
        }
        let cleanup = intent.active() || intent.status == "cancelled";
        changes.commit(tx, &self.authority).await?;
        if cleanup && intent.source_key.is_none() && self.store.is_local() {
            self.reclaim_local_stage(scope, &intent.stage_key).await;
        }
        Ok(())
    }

    pub async fn publish_upload_intent(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
        id: Uuid,
    ) -> Result<SpaceVersion> {
        let request = scope.into();
        let ScopedTransaction {
            mut tx,
            identity,
            claim,
            ..
        } = self
            .fenced_scoped(caller, request, Access::Write, None)
            .await?;
        let scope = identity.namespace;
        let intent = intents::locked(&mut tx, scope, id).await?;
        intent.check_owner(identity.actor, Pool::SpaceFiles)?;
        intent.check_claim(claim)?;
        if intent.source_key.is_some() {
            return Err(FileError::OperationConflict);
        }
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
            let ScopedTransaction {
                mut tx,
                identity,
                limits,
                claim: live_claim,
                replay_ttl,
                ..
            } = self
                .fenced_scoped(caller, request, Access::Write, None)
                .await?;
            claim.check_claim(live_claim)?;
            let changes = StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
            let (version, replay) = match Self::commit_space(
                &mut tx,
                scope,
                identity.actor,
                limits,
                &claim,
                blob,
                replay_ttl,
            )
            .await
            {
                Ok(result) => result,
                Err(error) => return Err(self.rollback_file_error(tx, scope, error).await),
            };
            changes.commit(tx, &self.authority).await?;
            commit_replay(scope, replay);
            Ok(version)
        }
        .await;
        self.clean_failure(scope, &claim, result).await
    }

    /// Copy a readable immutable source under the same reservation and publication fence as uploads.
    pub async fn copy_to_space(
        &self,
        caller: FileCaller<'_>,
        source: CopySource<'_>,
        target: FileRequestScope,
        request: chat::Promotion<'_>,
    ) -> Result<SpaceVersion> {
        let canonical = canonical_input(target, request.uri)?;
        self.copy_to_space_at(
            caller,
            source,
            target,
            &canonical,
            request.expected_revision,
            request.operation_id,
        )
        .await
    }

    async fn copy_to_space_at(
        &self,
        caller: FileCaller<'_>,
        source: CopySource<'_>,
        target: FileRequestScope,
        path: &str,
        expected_revision: i64,
        operation_id: &str,
    ) -> Result<SpaceVersion> {
        let ScopedTransaction {
            mut tx,
            identity,
            limits,
            claim,
            source: source_identity,
            ..
        } = self.fenced_copy(caller, target, source).await?;
        let (source_identity, source_claim) = source_identity.ok_or(FileError::NotFound)?;
        let file = source.read(&mut tx, source_identity, limits).await?;
        let upload = Upload {
            operation_id,
            content_type: &file.content_type,
            size_bytes: file.size_bytes,
            sha256: &file.sha256,
        };
        upload.validate()?;
        let scope = identity.namespace;
        let changes = StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let intent = match self
            .reserve_space(
                &mut tx,
                scope,
                identity.actor,
                limits,
                path,
                expected_revision,
                upload,
                Some(&file.storage_key),
                claim,
            )
            .await
        {
            Ok(intent) => intent,
            Err(error) => return Err(self.rollback_file_error(tx, scope, error).await),
        };
        if let Some(version_id) = intent.result_version_id {
            let path = find_path(&mut tx, scope, path)
                .await?
                .ok_or(FileError::NotFound)?;
            return version_by_ref(
                &mut tx,
                scope,
                VersionRef {
                    path_id: path.path_id,
                    version_id,
                },
            )
            .await;
        }
        let claim = intents::claim(&mut tx, scope, intent).await?;
        Self::check_copy_worker(caller, &mut tx).await?;
        changes.commit(tx, &self.authority).await?;
        crate::jobs::record_committed_wake(claim.expires_at);
        let result = async {
            let blob = self.copy_claim(scope, &claim, &file.storage_key).await?;
            let ScopedTransaction {
                mut tx,
                identity,
                limits,
                claim: live_claim,
                source: live_source,
                replay_ttl,
            } = self.fenced_copy(caller, target, source).await?;
            claim.check_claim(live_claim)?;
            let (live_source, live_source_claim) = live_source.ok_or(FileError::NotFound)?;
            if live_source_claim != source_claim
                || source.read(&mut tx, live_source, limits).await?.storage_key != file.storage_key
            {
                return Err(FileError::NotFound);
            }
            let changes = StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
            let (version, replay) = match Self::commit_space(
                &mut tx,
                scope,
                identity.actor,
                limits,
                &claim,
                blob,
                replay_ttl,
            )
            .await
            {
                Ok(result) => result,
                Err(error) => return Err(self.rollback_file_error(tx, scope, error).await),
            };
            Self::check_copy_worker(caller, &mut tx).await?;
            changes.commit(tx, &self.authority).await?;
            commit_replay(scope, replay);
            Ok(version)
        }
        .await;
        self.clean_failure(scope, &claim, result).await
    }

    async fn copy_claim(
        &self,
        scope: impl Into<FileNamespace> + Send,
        claim: &UploadRow,
        source: &str,
    ) -> Result<VerifiedBlob> {
        let scope = scope.into();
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
            WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2 AND intent_id = $3 AND claim_generation = $4
            AND status = 'publishing' AND expires_at > clock_timestamp())",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id())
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
        scope: impl Into<FileNamespace> + Send,
        claim: &UploadRow,
        result: Result<T>,
    ) -> Result<T> {
        if result.is_err()
            && let Err(error) = self.fail_claim(scope.into(), claim).await
        {
            tracing::warn!(intent_id = %claim.intent_id, %error, "failed to release file reservation; expiry will retry");
        }
        result
    }

    async fn fail_claim(&self, scope: FileNamespace, claim: &UploadRow) -> Result<()> {
        let mut tx = self.begin().await?;
        if scope.drive != Drive::Organization {
            self.authority
                .lock_org_shared(&mut tx, scope.organization_id)
                .await?;
        }
        if !scope
            .lock_for_failure_cleanup(&mut tx, &self.authority)
            .await?
        {
            return Ok(());
        }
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
        scope: FileNamespace,
        actor: FileActor,
        limits: FileLimits,
        claim: &UploadRow,
        blob: VerifiedBlob,
        replay_ttl: Duration,
    ) -> Result<(SpaceVersion, events::ReplayEffects)> {
        let intent = intents::locked(tx, scope, claim.intent_id).await?;
        intent.check_owner(actor, Pool::SpaceFiles)?;
        intents::confirm(tx, scope, &intent, claim).await?;
        check_space_quota(tx, scope, limits, blob.size_bytes, false).await?;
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
            sqlx::query("INSERT INTO space_paths (organization_id, workspace_id, scope, owner_account_id, path_id, canonical_path) VALUES ($1,$2,$3,$4,$5,$6)")
                .bind(scope.organization_id).bind(scope.workspace_id()).bind(scope.scope().as_str()).bind(scope.owner()).bind(path_id).bind(canonical).execute(&mut **tx).await?;
            path_id
        };
        let (account, principal) = actor.ids();
        let version: SpaceVersion = sqlx::query_as("INSERT INTO space_file_versions
            (organization_id, workspace_id, path_id, version_id, storage_key, size_bytes, sha256, content_type, created_by_account_id, created_by_principal_id, scope, owner_account_id, auth_workspace_id)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13) RETURNING *")
            .bind(scope.organization_id).bind(scope.workspace_id()).bind(path_id).bind(Uuid::new_v4()).bind(blob.storage_key)
            .bind(blob.size_bytes).bind(blob.sha256).bind(&intent.content_type).bind(account).bind(principal).bind(scope.scope().as_str()).bind(scope.owner()).bind(intent.auth_workspace_id).fetch_one(&mut **tx).await?;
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

    pub(crate) async fn authorize_read(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: FileCaller<'_>,
        request: FileRequestScope,
    ) -> Result<(FileNamespace, Uuid, Option<Uuid>)> {
        let identity = caller.identify(&self.authority, tx, request, false).await?;
        let generation = caller
            .file_claim(tx, request, identity)
            .await?
            .map(|claim| claim.generation);
        let account = identity.account.ok_or(AuthorityError::Denied)?;
        Ok((identity.namespace, account, generation))
    }

    pub(crate) async fn authorize_download_batch(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: FileCaller<'_>,
        request: FileRequestScope,
    ) -> Result<(FileNamespace, FileActor)> {
        let identity = caller.identify(&self.authority, tx, request, false).await?;
        caller.file_claim(tx, request, identity).await?;
        Ok((identity.namespace, identity.actor))
    }

    pub async fn get_path(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
        uri: &str,
    ) -> Result<SpacePath> {
        let scope = scope.into();
        let path = canonical_for(scope, uri)?;
        let mut tx = self.begin_read().await?;
        let scope = self.authorize_read(&mut tx, caller, scope).await?.0;
        find_path(&mut tx, scope, &path)
            .await?
            .ok_or(FileError::NotFound)
    }

    pub async fn list_paths(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<SpacePath>> {
        if !(1..=1000).contains(&limit) {
            return Err(FileError::Invalid("path list limit"));
        }
        let mut tx = self.begin_read().await?;
        let scope = self.authorize_read(&mut tx, caller, scope.into()).await?.0;
        list_active_paths(&mut tx, scope, None, after, limit).await
    }

    pub async fn get_version(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
        reference: VersionRef,
    ) -> Result<SpaceVersion> {
        let mut tx = self.begin_read().await?;
        let scope = self.authorize_read(&mut tx, caller, scope.into()).await?.0;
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
        scope: impl Into<FileRequestScope> + Send,
        uri: &str,
    ) -> Result<(SpacePath, SpaceVersion)> {
        let scope = scope.into();
        let path = canonical_for(scope, uri)?;
        let mut tx = self.begin_read().await?;
        let scope = self.authorize_read(&mut tx, caller, scope).await?.0;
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
        scope: impl Into<FileRequestScope> + Send,
        uri: &str,
        expected_revision: i64,
    ) -> Result<SpacePath> {
        let scope = scope.into();
        let canonical = canonical_for(scope, uri)?;
        self.delete_at(
            caller,
            scope,
            PathLookup::Canonical(&canonical),
            expected_revision,
            false,
        )
        .await
    }

    pub(crate) async fn delete_at(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
        lookup: PathLookup<'_>,
        expected_revision: i64,
        unreferenced_only: bool,
    ) -> Result<SpacePath> {
        let ScopedTransaction {
            mut tx,
            identity,
            replay_ttl,
            ..
        } = self
            .fenced_scoped(caller, scope.into(), Access::Reclaim, None)
            .await?;
        let scope = identity.namespace;
        let changes = StorageChanges::capture(&mut tx, &self.authority, [scope]).await?;
        let path = lookup.find(&mut tx, scope).await?;
        revision(expected_revision, path.revision)?;
        if path.current_version_id.is_none() {
            return Ok(path);
        }
        let now = intents::now(&mut tx).await?;
        if unreferenced_only
            && (scope.workspace().is_none()
                || path.revision != 1
                || path
                    .canonical_path
                    .strip_prefix("pages/")
                    .and_then(|path| path.split_once('/'))
                    .is_none_or(|(key, _)| Uuid::parse_str(key).is_err()))
        {
            return Err(FileError::Invalid("not a new Workspace staging path"));
        }
        let path = set_path(&mut tx, scope, path.path_id, None).await?;
        if let Some(workspace) = scope.workspace() {
            let versions: Vec<SpaceVersion> = sqlx::query_as("SELECT * FROM space_file_versions
                WHERE (organization_id, scope, ns_id, path_id) = ($1, $2, $3, $4) AND deleted_at IS NULL ORDER BY version_id FOR UPDATE")
                .bind(scope.organization_id).bind(scope.scope().as_str()).bind(scope.id()).bind(path.path_id).fetch_all(&mut *tx).await?;
            if unreferenced_only {
                for version in &versions {
                    if version.read_pinned_until.is_some_and(|until| until > now)
                        || self
                            .references
                            .card_pinned(&mut tx, workspace, version.reference())
                            .await?
                    {
                        return Err(FileError::Referenced);
                    }
                }
            }
            sqlx::query(
                "UPDATE space_file_versions SET retirement_requested_at = $5
                WHERE (organization_id, scope, ns_id, path_id) = ($1, $2, $3, $4) AND deleted_at IS NULL",
            )
            .bind(scope.organization_id)
            .bind(scope.scope().as_str()).bind(scope.id())
            .bind(path.path_id)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            self.retire_versions(&mut tx, workspace, versions, now)
                .await?;
        } else {
            let bytes: i64 = sqlx::query_scalar(
                "WITH retired AS (
                UPDATE space_file_versions SET retirement_requested_at=$5, deleted_at=$5
                WHERE (organization_id,scope,ns_id,path_id)=($1,$2,$3,$4) AND deleted_at IS NULL
                RETURNING storage_key, owner_account_id, read_pinned_until, size_bytes
            ), queued AS (
                INSERT INTO blob_gc_jobs (storage_key,organization_id,owner_account_id,not_before)
                SELECT storage_key,$1,owner_account_id,GREATEST($5,read_pinned_until)
                FROM retired ORDER BY storage_key ON CONFLICT (storage_key) DO NOTHING
            ) SELECT COALESCE(sum(size_bytes),0)::bigint FROM retired",
            )
            .bind(scope.organization_id)
            .bind(scope.scope().as_str())
            .bind(scope.id())
            .bind(path.path_id)
            .bind(now)
            .fetch_one(&mut *tx)
            .await?;
            intents::adjust(&mut tx, scope, Pool::SpaceFiles, -bytes, 0).await?;
        }
        let replay = append(
            &mut tx,
            scope,
            identity.actor,
            &path,
            "space_file.deleted",
            now,
            replay_ttl,
        )
        .await?;
        changes.commit(tx, &self.authority).await?;
        commit_replay(scope, replay);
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
                sqlx::query("UPDATE space_file_versions SET deleted_at = $5 WHERE (organization_id,workspace_id,path_id,version_id)=($1,$2,$3,$4)")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(version.path_id).bind(version.version_id).bind(now).execute(&mut *db).await?;
                deleted.push(version);
            }
        }
        let bytes = deleted
            .iter()
            .map(|version| version.size_bytes)
            .sum::<i64>();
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
        intents::adjust(db, scope, Pool::SpaceFiles, -bytes, 0).await?;
        Ok(())
    }

    /// Resolve the complete current source, ordered by canonical path, on a connection
    /// that already holds the Workspace write lock and has checked file-read authority.
    /// A tree matches descendants of a directory, never same-prefix siblings.
    ///
    /// With a TTL, pin the immutable versions for external reads after commit. Without
    /// a TTL, read only the current set so a later transaction can compare it with the
    /// original snapshot. Roll back on error.
    pub async fn workspace_source_in(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        source: WorkspaceSource<'_>,
        limit: u32,
        pin_ttl: Option<Duration>,
    ) -> Result<Vec<(SpacePath, SpaceVersion)>> {
        if !(1..=1000).contains(&limit) {
            return Err(FileError::Invalid("workspace source limit"));
        }
        if pin_ttl.is_some_and(|ttl| !ttl.is_positive() || ttl > Duration::minutes(15)) {
            return Err(FileError::Invalid("workspace source pin TTL"));
        }
        let paths = match source {
            WorkspaceSource::Tree(root) => {
                let root = canonical_input(scope.into(), root.strip_suffix('/').unwrap_or(root))?;
                let prefix = format!("{root}/");
                let matches = list_active_paths(db, scope, Some(&prefix), None, limit + 1).await?;
                if matches.len() > limit as usize {
                    return Err(FileError::Invalid("workspace source exceeds file limit"));
                }
                matches
            }
            WorkspaceSource::Paths(inputs) | WorkspaceSource::ExistingPaths(inputs) => {
                let strict = matches!(source, WorkspaceSource::Paths(_));
                if strict && (inputs.is_empty() || inputs.len() > limit as usize) {
                    return Err(FileError::Invalid("workspace source path count"));
                }
                let paths = inputs
                    .iter()
                    .map(|path| canonical_input(scope.into(), path))
                    .collect::<Result<BTreeSet<_>>>()?;
                if strict && paths.len() != inputs.len() {
                    return Err(FileError::Invalid("duplicate workspace source path"));
                }
                let paths: Vec<_> = paths.into_iter().collect();
                let matched = sqlx::query_as(
                    "SELECT * FROM space_paths WHERE (organization_id, scope, ns_id) = ($1, 'workspace', $2)
                     AND canonical_path = ANY($3) AND current_version_id IS NOT NULL
                     ORDER BY canonical_path LIMIT $4",
                )
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(paths)
                .bind(i64::from(limit) + 1)
                .fetch_all(&mut *db)
                .await?;
                if strict && matched.len() != inputs.len() {
                    return Err(FileError::NotFound);
                }
                if matched.len() > limit as usize {
                    return Err(FileError::Invalid("workspace source exceeds file limit"));
                }
                matched
            }
        };
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let versions = workspace_source_versions(db, scope, &paths, pin_ttl).await?;
        paths
            .into_iter()
            .map(|path| {
                let key = (
                    path.path_id,
                    path.current_version_id.ok_or(FileError::NotFound)?,
                );
                let version = versions.get(&key).cloned().ok_or(FileError::NotFound)?;
                Ok((path, version))
            })
            .collect()
    }

    pub async fn begin_read_snapshot(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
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
        let ScopedTransaction {
            mut tx, identity, ..
        } = self
            .fenced_scoped(caller, scope.into(), Access::Read, None)
            .await?;
        let scope = identity.namespace;
        let expires_at = intents::now(&mut tx).await? + ttl;
        let mut references = references.to_vec();
        references.sort_unstable();
        references.dedup();
        let mut versions = Vec::with_capacity(references.len());
        for reference in references {
            let version = sqlx::query_as("UPDATE space_file_versions v SET read_pinned_until = GREATEST(COALESCE(read_pinned_until, '-infinity'), $6)
                WHERE (v.organization_id, v.scope, v.ns_id, v.path_id, v.version_id) = ($1,$2,$3,$4,$5) AND v.deleted_at IS NULL
                AND NOT EXISTS (SELECT 1 FROM blob_gc_jobs g WHERE g.storage_key = v.storage_key)
                RETURNING v.*")
                .bind(scope.organization_id).bind(scope.scope().as_str()).bind(scope.id()).bind(reference.path_id).bind(reference.version_id).bind(expires_at)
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

async fn workspace_source_versions(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    paths: &[SpacePath],
    ttl: Option<Duration>,
) -> Result<BTreeMap<(Uuid, Uuid), SpaceVersion>> {
    let (path_ids, version_ids): (Vec<_>, Vec<_>) = paths
        .iter()
        .map(|path| {
            Ok((
                path.path_id,
                path.current_version_id.ok_or(FileError::NotFound)?,
            ))
        })
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .unzip();
    let selection = "unnest($3::uuid[], $4::uuid[]) AS source(path_id, version_id)
        WHERE (v.organization_id, v.scope, v.ns_id) = ($1, 'workspace', $2)
            AND (v.path_id, v.version_id) = (source.path_id, source.version_id)
            AND v.deleted_at IS NULL
            AND NOT EXISTS (SELECT 1 FROM blob_gc_jobs g WHERE g.storage_key = v.storage_key)";
    let versions: Vec<SpaceVersion> = if let Some(ttl) = ttl {
        let expires_at = intents::now(db).await? + ttl;
        let sql = format!("UPDATE space_file_versions v SET read_pinned_until =
            GREATEST(COALESCE(v.read_pinned_until, '-infinity'), $5) FROM {selection} RETURNING v.*");
        sqlx::query_as(AssertSqlSafe(sql))
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(path_ids)
            .bind(version_ids)
            .bind(expires_at)
            .fetch_all(db)
            .await?
    } else {
        let sql = format!("SELECT v.* FROM space_file_versions v, {selection}");
        sqlx::query_as(AssertSqlSafe(sql))
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(path_ids)
            .bind(version_ids)
            .fetch_all(db)
            .await?
    };
    Ok(versions
        .into_iter()
        .map(|v| ((v.path_id, v.version_id), v))
        .collect())
}

async fn check_space_quota(
    db: &mut PgConnection,
    scope: FileNamespace,
    limits: FileLimits,
    size: i64,
    reserve: bool,
) -> Result<()> {
    quota("max_file_size_bytes", limits.max_file_size_bytes, 0, size)?;
    let additional = if reserve { size } else { 0 };
    match scope.drive {
        Drive::Workspace(workspace) => {
            let usage = intents::usage(
                db,
                WorkspaceScope {
                    organization_id: scope.organization_id,
                    workspace_id: workspace,
                },
            )
            .await?;
            quota(
                "space_files_workspace_bytes",
                limits.space_files_workspace_bytes.unwrap_or(i64::MAX),
                usage
                    .space_files_bytes
                    .saturating_add(usage.space_files_reserved_bytes),
                additional,
            )?;
        }
        Drive::Personal(owner) => {
            let (used, reserved, max): (i64, i64, Option<i64>) = sqlx::query_as(
                "SELECT m.personal_files_bytes, m.personal_files_reserved_bytes,
                 coalesce(m.personal_file_quota_bytes, o.default_personal_file_quota_bytes)
                 FROM organization_members m JOIN organizations o ON o.id=m.organization_id
                 WHERE (m.organization_id, m.account_id)=($1,$2)",
            )
            .bind(scope.organization_id)
            .bind(owner)
            .fetch_one(&mut *db)
            .await?;
            quota(
                "personal_file_quota_bytes",
                max.unwrap_or(i64::MAX),
                used.saturating_add(reserved),
                additional,
            )?;
        }
        Drive::Organization => (),
    }
    let (used, reserved) = organization_space_totals(db, scope.organization_id).await?;
    // Fold the external pool into the effective limit; each deployment reports it once per Organization.
    let maximum = limits
        .space_files_organization_bytes
        .map_or(i64::MAX, |limit| {
            limit.saturating_sub(limits.external_organization_bytes.max(0))
        });
    let current = used.saturating_add(reserved);
    // Check using the full precision of both counters, even with an unlimited Organization policy.
    if i128::from(used) + i128::from(reserved) + i128::from(additional) > i128::from(maximum) {
        return Err(FileError::Quota {
            manage_url: None,
            limit: "space_files_organization_bytes",
            max: limits.space_files_organization_bytes.unwrap_or(i64::MAX),
            current: None,
        });
    }
    debug_assert!(current.checked_add(additional).is_some());
    Ok(())
}

async fn organization_space_totals(db: &mut PgConnection, org: Uuid) -> sqlx::Result<(i64, i64)> {
    sqlx::query_as("SELECT space_files_bytes, space_files_reserved_bytes FROM organization_file_usage WHERE organization_id = $1")
        .bind(org).fetch_one(db).await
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
        "personal_file_quota_bytes" => "personal",
        _ => "workspace",
    }
}

fn quota(limit: &'static str, max: i64, current: i64, add: i64) -> Result<()> {
    if current.checked_add(add).is_none_or(|sum| sum > max) {
        return Err(FileError::Quota {
            manage_url: None,
            limit,
            max,
            current: (quota_scope(limit) != "organization").then_some(current),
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
        scope: impl Into<FileNamespace> + Send,
    ) -> Result<SpacePath> {
        let scope = scope.into();
        match self {
            Self::Canonical(path) => find_path(db, scope, path).await?,
            Self::Id(id) => sqlx::query_as(
                "SELECT * FROM space_paths WHERE (organization_id, scope, ns_id, path_id) = ($1, $2, $3, $4)",
            ).bind(scope.organization_id).bind(scope.scope().as_str()).bind(scope.id()).bind(id).fetch_optional(db).await?,
        }.ok_or(FileError::NotFound)
    }
}

pub(crate) async fn list_active_paths(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    prefix: Option<&str>,
    after: Option<&str>,
    limit: u32,
) -> Result<Vec<SpacePath>> {
    let scope = scope.into();
    let sql = format!(
        "SELECT * FROM space_paths WHERE {}
        AND current_version_id IS NOT NULL AND ($3::text IS NULL OR starts_with(canonical_path, $3))
        AND ($4::text IS NULL OR canonical_path > $4) ORDER BY canonical_path LIMIT $5",
        scope.partition()
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.organization_id)
        .bind(scope.id())
        .bind(prefix)
        .bind(after)
        .bind(i64::from(limit))
        .fetch_all(db)
        .await?)
}

/// Resolve exact paths and immutable metadata in one authorized snapshot.
pub(crate) async fn resolve_manifest(
    db: &mut PgConnection,
    scope: FileNamespace,
    paths: &[String],
) -> Result<Vec<owlspace_types::files::SpaceFileDetails>> {
    use owlspace_types::files::{SpaceFileDetails, SpaceFilePath, SpaceFileVersion};

    #[derive(sqlx::FromRow)]
    struct Row {
        path_id: Uuid,
        canonical_path: String,
        revision: i64,
        version_id: Option<Uuid>,
        size_bytes: Option<i64>,
        sha256: Option<String>,
        content_type: Option<String>,
    }
    validate_materialization_paths(paths.iter().map(String::as_str))?;
    let sql = format!(
        "SELECT p.path_id, p.canonical_path, p.revision, v.version_id,
        v.size_bytes, v.sha256, v.content_type
        FROM (SELECT * FROM space_paths WHERE {} AND canonical_path = ANY($3)) p
        LEFT JOIN space_file_versions v
          ON (v.organization_id, v.scope, v.ns_id, v.path_id, v.version_id) =
             (p.organization_id, p.scope, p.ns_id, p.path_id, p.current_version_id)
          AND v.deleted_at IS NULL
          AND NOT EXISTS (SELECT 1 FROM blob_gc_jobs g WHERE g.storage_key = v.storage_key)
        ORDER BY p.canonical_path",
        scope.partition()
    );
    let rows: Vec<Row> = sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.organization_id)
        .bind(scope.id())
        .bind(paths)
        .fetch_all(db)
        .await?;
    rows.into_iter()
        .map(|row| {
            let current_version =
                match (row.version_id, row.size_bytes, row.sha256, row.content_type) {
                    (Some(version_id), Some(size_bytes), Some(sha256), Some(content_type)) => {
                        Some(SpaceFileVersion {
                            path_id: row.path_id,
                            version_id,
                            size_bytes,
                            sha256,
                            content_type,
                        })
                    }
                    (None, None, None, None) => None,
                    _ => return Err(AuthError::Internal.into()),
                };
            Ok(SpaceFileDetails {
                path: SpaceFilePath {
                    path_id: row.path_id,
                    canonical_path: row.canonical_path,
                    revision: row.revision,
                    current_version_id: row.version_id,
                },
                current_version,
            })
        })
        .collect()
}

/// Return only fully scoped, live versions, in input order.
pub(crate) async fn download_batch_versions(
    db: &mut PgConnection,
    scope: FileNamespace,
    refs: &[owlspace_types::files::SpaceFileVersionRef],
) -> Result<Vec<DownloadVersion>> {
    let (paths, versions): (Vec<_>, Vec<_>) = refs
        .iter()
        .map(|item| (item.path_id, item.version_id))
        .unzip();
    let rows: Vec<DownloadVersion> = sqlx::query_as("SELECT p.canonical_path, v.version_id, v.storage_key, v.size_bytes
        FROM unnest($4::uuid[], $5::uuid[]) WITH ORDINALITY AS r(path_id, version_id, position)
        JOIN space_file_versions v ON (v.organization_id, v.scope, v.ns_id, v.path_id, v.version_id) =
            ($1, $2, $3, r.path_id, r.version_id)
        JOIN space_paths p ON (p.organization_id, p.scope, p.ns_id, p.path_id) =
            (v.organization_id, v.scope, v.ns_id, v.path_id)
        WHERE v.deleted_at IS NULL AND NOT EXISTS (SELECT 1 FROM blob_gc_jobs g WHERE g.storage_key = v.storage_key)
        ORDER BY r.position")
        .bind(scope.organization_id).bind(scope.scope().as_str()).bind(scope.id())
        .bind(paths).bind(versions).fetch_all(db).await?;
    if rows.len() != refs.len() {
        return Err(FileError::NotFound);
    }
    validate_materialization_paths(rows.iter().map(|row| row.canonical_path.as_str()))?;
    Ok(rows)
}

#[derive(sqlx::FromRow)]
pub(crate) struct DownloadVersion {
    pub canonical_path: String,
    pub version_id: Uuid,
    pub storage_key: String,
    pub size_bytes: i64,
}

fn validate_materialization_paths<'a>(paths: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let mut entries = BTreeMap::new();
    for path in paths {
        for (part, file) in path
            .match_indices('/')
            .map(|(index, _)| (&path[..index], false))
            .chain(std::iter::once((path, true)))
        {
            match entries.entry(part.to_lowercase().to_uppercase().nfc().collect::<String>()) {
                std::collections::btree_map::Entry::Occupied(entry)
                    if file || entry.get() != &(part, false) =>
                {
                    return Err(FileError::Invalid("conflicting Space File paths"));
                }
                std::collections::btree_map::Entry::Occupied(_) => {}
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert((part, file));
                }
            }
        }
    }
    Ok(())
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

async fn namespace_usage(
    db: &mut PgConnection,
    scope: FileNamespace,
) -> sqlx::Result<WorkspaceUsage> {
    if let Some(workspace) = scope.workspace() {
        return workspace_usage(db, workspace).await;
    }
    let (space_files_bytes, space_files_reserved_bytes) = match scope.drive {
        Drive::Personal(owner) => sqlx::query_as("SELECT personal_files_bytes, personal_files_reserved_bytes FROM organization_members WHERE (organization_id, account_id)=($1,$2)")
            .bind(scope.organization_id).bind(owner).fetch_one(db).await?,
        _ => sqlx::query_as("SELECT org_drive_bytes, org_drive_reserved_bytes FROM organization_file_usage WHERE organization_id=$1")
            .bind(scope.organization_id).fetch_one(db).await?,
    };
    Ok(WorkspaceUsage {
        space_files_bytes,
        space_files_reserved_bytes,
        ..WorkspaceUsage::default()
    })
}

/// The caller holds Organization `ReadUsage`, which grants read access to all of its non-deleted Workspaces.
pub(crate) async fn organization_usage(
    db: &mut PgConnection,
    authorizer: crate::authority::Authorizer,
    org: Uuid,
    actor: FileActor,
    retention: Option<Duration>,
) -> Result<WorkspaceUsage> {
    let (space_files_bytes, space_files_reserved_bytes) =
        organization_space_totals(db, org).await?;
    let (chat_files_bytes, chat_files_reserved_bytes) =
        chat::visible_chat_usage(db, authorizer, org, None, actor, retention).await?;
    Ok(WorkspaceUsage {
        space_files_bytes,
        space_files_reserved_bytes,
        chat_files_bytes,
        chat_files_reserved_bytes,
    })
}

async fn find_path(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    canonical: &str,
) -> Result<Option<SpacePath>> {
    let scope = scope.into();
    let sql = format!(
        "SELECT * FROM space_paths WHERE {} AND canonical_path = $3",
        scope.partition()
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.organization_id)
        .bind(scope.id())
        .bind(canonical)
        .fetch_optional(db)
        .await?)
}

async fn set_path(
    db: &mut PgConnection,
    scope: FileNamespace,
    path: Uuid,
    version: Option<Uuid>,
) -> Result<SpacePath> {
    Ok(sqlx::query_as("UPDATE space_paths SET current_version_id = $5, revision = revision + 1, updated_at = clock_timestamp()
            WHERE (organization_id, scope, ns_id, path_id) = ($1,$2,$3,$4) RETURNING *")
        .bind(scope.organization_id).bind(scope.scope().as_str()).bind(scope.id()).bind(path).bind(version).fetch_one(db).await?)
}

pub(crate) async fn version_by_ref(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    reference: VersionRef,
) -> Result<SpaceVersion> {
    let scope = scope.into();
    sqlx::query_as("SELECT * FROM space_file_versions v WHERE (v.organization_id, v.scope, v.ns_id, v.path_id, v.version_id) = ($1,$2,$3,$4,$5)
        AND v.deleted_at IS NULL AND NOT EXISTS (SELECT 1 FROM blob_gc_jobs g WHERE g.storage_key = v.storage_key)")
        .bind(scope.organization_id).bind(scope.scope().as_str()).bind(scope.id()).bind(reference.path_id).bind(reference.version_id)
        .fetch_optional(db).await?.ok_or(FileError::NotFound)
}

async fn append(
    tx: &mut Tx,
    scope: FileNamespace,
    actor: FileActor,
    path: &SpacePath,
    kind: &str,
    now: OffsetDateTime,
    replay_ttl: Duration,
) -> Result<events::ReplayEffects> {
    let Some(scope) = scope.workspace() else {
        return Ok(events::ReplayEffects::default());
    };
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

fn commit_replay(scope: FileNamespace, replay: events::ReplayEffects) {
    if let Some(scope) = scope.workspace() {
        replay.committed(scope);
    }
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

/// Decode URI segments once and return the normalized namespace-relative index key.
pub fn canonical_path(scope: WorkspaceScope, uri: &str) -> Result<String> {
    canonical_for(scope.into(), uri)
}

fn canonical_for(scope: FileRequestScope, uri: &str) -> Result<String> {
    use owlspace_types::files::SpaceFileScope;
    let (namespace, body) = uri
        .strip_prefix("space://")
        .and_then(|uri| uri.split_once('/'))
        .ok_or(FileError::Invalid("space path"))?;
    let matches = match scope.scope {
        SpaceFileScope::Organization => namespace == "org",
        SpaceFileScope::Personal => namespace == "personal",
        SpaceFileScope::Workspace => Uuid::parse_str(namespace)
            .ok()
            .zip(scope.entry_workspace_id)
            .is_some_and(|(actual, expected)| actual == expected),
    };
    if !matches || body.len() > 3072 {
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

pub(crate) fn canonical_input(scope: FileRequestScope, input: &str) -> Result<String> {
    if input.starts_with("space://") {
        canonical_for(scope, input)
    } else {
        canonical_relative_path(input)
    }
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
        if part.is_empty()
            || part.len() > 255
            || part.ends_with(['.', ' '])
            || owlspace_types::portable_path::is_windows_reserved_device_name(&part)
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
