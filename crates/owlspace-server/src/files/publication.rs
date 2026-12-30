//! Publish and retire immutable versions behind the Space Files write fence.

use super::intents::{Outcome, Pool, UploadRow};
use super::store::VerifiedBlob;
use super::{
    Access, Drive, FileActor, FileCaller, FileError, FileLimits, FileNamespace, FileRequestScope,
    Result, SpaceFiles, SpacePath, SpaceVersion, StorageChanges, Tx, Upload, VersionRef,
};
use super::{
    PathLookup, ScopedTransaction, canonical_input, chat, gc, namespace::FileIdentity,
    version_by_ref,
};
use super::{
    intents,
    paths::{canonical_for, find_path, set_path},
    quota::check_space_quota,
};
use crate::authority::WorkspaceScope;
use crate::events;
use crate::events::WorkspaceEventInput;
use sqlx::PgConnection;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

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
    pub(super) fn request(self) -> FileRequestScope {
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

impl SpaceFiles {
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

    pub(super) async fn copy_to_space_at(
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

    pub(super) async fn copy_claim(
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

    pub(super) async fn clean_failure<T>(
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

    pub(super) async fn fail_claim(&self, scope: FileNamespace, claim: &UploadRow) -> Result<()> {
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

    pub(super) async fn retire_versions(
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

pub(super) fn revision(expected: i64, current: i64) -> Result<()> {
    if expected < 0 {
        return Err(FileError::Invalid("expected revision"));
    }
    if expected != current {
        return Err(FileError::Revision { current });
    }
    Ok(())
}
