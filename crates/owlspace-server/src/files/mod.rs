//! PostgreSQL publication and read fences for immutable Workspace files.

#![allow(clippy::missing_errors_doc)]

pub mod chat;
pub(crate) mod download;
pub mod gc;
pub(crate) mod intents;
mod namespace;
mod paths;
mod publication;
mod quota;
mod staging;
pub mod store;

pub(crate) use namespace::managed_read_namespace;
pub use namespace::{Drive, FileNamespace, FileRequestScope};
pub(crate) mod http;

pub use paths::canonical_path;
pub(crate) use paths::{
    PathLookup, canonical_input, canonical_relative_path, download_batch_versions,
    list_active_paths, resolve_manifest, version_by_ref, version_dto,
};
pub use publication::CopySource;
use quota::quota;
pub(crate) use quota::{StorageChanges, organization_usage, quota_scope, workspace_usage};
pub(crate) use staging::UploadOwner;
pub use staging::{SpaceUpload, Upload, UploadIntent};

use namespace::{FileClaim, FileIdentity};

use std::{future::Future, pin::Pin, sync::Arc};

use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService, BearerSurface, VerifiedSession},
    authority::{
        Authority, AuthorityError, HumanCaller, WorkspaceAction, WorkspaceScope, lock_accounts,
        lock_workspace,
    },
    dispatch::ManagedToolCaller,
    events,
};
use store::{ObjectStore, StoreError};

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
}
