//! Upload admission, reservation, staging, and cancellation.

use super::intents::{Outcome, Pool, Reservation, UploadRow};
use super::store::{StoreError, UploadTarget};
use super::{
    Access, FileActor, FileCaller, FileError, FileLimits, FileNamespace, FileRequestScope, Result,
    SpaceFiles, StorageChanges,
};
use super::{
    ScopedTransaction, canonical_input,
    namespace::FileClaim,
    store::{self, ObjectStore},
};
use super::{
    intents,
    paths::{canonical_for, find_path},
    publication::revision,
    quota::{check_space_quota, quota},
};
use futures_util::Stream;
use sqlx::PgConnection;
use std::io;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

#[derive(Clone, Copy)]
pub struct Upload<'a> {
    pub operation_id: &'a str,
    pub content_type: &'a str,
    pub size_bytes: i64,
    pub sha256: &'a str,
}

impl Upload<'_> {
    pub(super) fn validate(self) -> Result<()> {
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
    pub(super) fn check_replay(self, intent: &UploadRow) -> Result<()> {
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
    pub(super) fn check(self, intent: &UploadRow) -> Result<()> {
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

impl SpaceFiles {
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
    pub(super) async fn reserve_space(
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

    pub(super) fn upload_target(
        &self,
        intent: UploadRow,
        now: OffsetDateTime,
    ) -> Result<UploadIntent> {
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
    pub(super) async fn check_local_staging(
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

    pub(super) async fn cancel(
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
}
