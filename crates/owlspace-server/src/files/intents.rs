use sqlx::{AssertSqlSafe, PgConnection};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    Drive, FileActor, FileClaim, FileError, FileNamespace, Result, Upload, WorkspaceScope,
    WorkspaceUsage,
};

#[derive(Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub(crate) enum Pool {
    SpaceFiles,
    ChatFiles,
}

#[derive(Clone, sqlx::FromRow)]
pub(super) struct UploadRow {
    pub intent_id: Uuid,
    pub pool: Pool,
    pub actor_account_id: Option<Uuid>,
    pub actor_principal_id: Option<Uuid>,
    pub owner_operation_id: Option<String>,
    pub source_key: Option<String>,
    pub auth_workspace_id: Option<Uuid>,
    pub auth_delivery_id: Option<Uuid>,
    pub auth_claim_generation: Option<Uuid>,
    pub canonical_path: Option<String>,
    pub expected_revision: Option<i64>,
    pub content_type: String,
    pub declared_size_bytes: i64,
    pub declared_sha256: String,
    pub stage_key: String,
    pub candidate_key: Option<String>,
    pub local_copy_reserved: bool,
    pub status: String,
    pub claim_generation: i64,
    pub expires_at: OffsetDateTime,
    pub result_version_id: Option<Uuid>,
}

impl UploadRow {
    pub(super) fn check_owner(&self, actor: FileActor, pool: Pool) -> Result<()> {
        if self.pool != pool || actor.ids() != (self.actor_account_id, self.actor_principal_id) {
            return Err(FileError::NotFound);
        }
        Ok(())
    }

    pub(super) fn check_claim(&self, claim: Option<FileClaim>) -> Result<()> {
        let expected = claim.map(|c| (c.workspace_id, c.delivery_id, c.generation));
        let stored = self
            .auth_workspace_id
            .zip(self.auth_delivery_id)
            .zip(self.auth_claim_generation)
            .map(|((workspace, delivery), generation)| (workspace, delivery, generation));
        if expected != stored {
            return Err(FileError::IntentUnavailable);
        }
        Ok(())
    }

    pub(super) fn check_live(&self, now: OffsetDateTime, status: &str) -> Result<()> {
        if self.status != status || self.expires_at <= now {
            return Err(FileError::IntentUnavailable);
        }
        Ok(())
    }

    pub(super) fn active(&self) -> bool {
        matches!(self.status.as_str(), "pending" | "publishing")
    }
}

pub(crate) async fn now(db: &mut PgConnection) -> Result<OffsetDateTime> {
    Ok(sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(db)
        .await?)
}

pub(crate) async fn usage(db: &mut PgConnection, scope: WorkspaceScope) -> Result<WorkspaceUsage> {
    if let Some(row) = sqlx::query_as(
        "SELECT * FROM workspace_usage WHERE (organization_id, workspace_id) = ($1, $2) FOR UPDATE",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_optional(&mut *db)
    .await?
    {
        return Ok(row);
    }
    // An older Core can create Workspaces after the migration backfill during a rolling upgrade.
    // The caller holds the Workspace fence before initializing or locking this row.
    Ok(sqlx::query_as(
        "INSERT INTO workspace_usage (organization_id, workspace_id) VALUES ($1, $2) RETURNING *",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_one(db)
    .await?)
}

pub(super) async fn get(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    id: Uuid,
) -> Result<UploadRow> {
    let scope = scope.into();
    sqlx::query_as("SELECT * FROM upload_intents WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2 AND intent_id = $3 AND owner_account_id IS NOT DISTINCT FROM $4")
        .bind(scope.organization_id).bind(scope.workspace_id()).bind(id).bind(scope.owner()).fetch_optional(db).await?.ok_or(FileError::NotFound)
}

pub(super) async fn locked(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    id: Uuid,
) -> Result<UploadRow> {
    let scope = scope.into();
    sqlx::query_as("SELECT * FROM upload_intents WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2 AND intent_id = $3 AND owner_account_id IS NOT DISTINCT FROM $4 FOR UPDATE")
        .bind(scope.organization_id).bind(scope.workspace_id()).bind(id).bind(scope.owner()).fetch_optional(db).await?.ok_or(FileError::NotFound)
}

/// Lock the complete set in canonical order before any claim or quota mutation.
pub(super) async fn lock_batch(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    ids: &[Uuid],
) -> Result<Vec<UploadRow>> {
    let rows: Vec<UploadRow> = sqlx::query_as("SELECT * FROM upload_intents
         WHERE (organization_id,workspace_id)=($1,$2) AND intent_id=ANY($3) ORDER BY intent_id FOR UPDATE")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(ids).fetch_all(db).await?;
    if rows.len() != ids.len() {
        return Err(FileError::NotFound);
    }
    Ok(rows)
}

pub(super) async fn claim_chat_batch(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    ids: &[Uuid],
) -> Result<Vec<UploadRow>> {
    let mut rows: Vec<UploadRow> = sqlx::query_as("UPDATE upload_intents
        SET status='publishing',candidate_key=gen_random_uuid()::text,claim_generation=claim_generation+1
        WHERE (organization_id,workspace_id)=($1,$2) AND intent_id=ANY($3)
          AND status='pending' AND expires_at>clock_timestamp() RETURNING *")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(ids).fetch_all(db).await?;
    if rows.len() != ids.len() {
        return Err(FileError::IntentUnavailable);
    }
    rows.sort_unstable_by_key(|row| row.intent_id);
    Ok(rows)
}

pub(super) async fn confirm_chat_batch(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    rows: &[UploadRow],
) -> Result<()> {
    let keys: Vec<_> = rows
        .iter()
        .filter_map(|row| row.candidate_key.as_deref())
        .collect();
    let marked: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM blob_gc_jobs
        WHERE (organization_id,workspace_id)=($1,$2) AND storage_key=ANY($3))",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(keys)
    .fetch_one(db)
    .await?;
    if marked {
        return Err(FileError::IntentUnavailable);
    }
    Ok(())
}

pub(super) async fn complete_chat_batch(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    ids: &[Uuid],
) -> Result<()> {
    let (completed, bytes): (i64, i64) = sqlx::query_as("WITH completed AS MATERIALIZED (
            UPDATE upload_intents SET status='completed',admitted_at=clock_timestamp(),result_version_id=NULL,local_copy_reserved=false
            WHERE (organization_id,workspace_id)=($1,$2) AND intent_id=ANY($3)
                AND status='publishing' AND expires_at>clock_timestamp()
            RETURNING stage_key,expires_at,declared_size_bytes
        ), queued AS (
            INSERT INTO blob_gc_jobs (storage_key,organization_id,workspace_id,not_before)
            SELECT stage_key,$1,$2,expires_at FROM completed ORDER BY stage_key ON CONFLICT (storage_key) DO NOTHING
        ) SELECT count(*),COALESCE(sum(declared_size_bytes),0)::bigint FROM completed")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(ids).fetch_one(&mut *db).await?;
    if completed.cast_unsigned() != ids.len() as u64 {
        return Err(FileError::IntentUnavailable);
    }
    adjust(db, scope, Pool::ChatFiles, bytes, -bytes).await
}

pub(super) async fn by_operation(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    actor: FileActor,
    pool: Pool,
    operation: &str,
) -> Result<Option<UploadRow>> {
    let scope = scope.into();
    let (account, principal) = actor.ids();
    let query = format!("SELECT * FROM upload_intents WHERE {} AND pool = $3 AND operation_id = $4
        AND actor_account_id IS NOT DISTINCT FROM $5 AND actor_principal_id IS NOT DISTINCT FROM $6 FOR UPDATE", scope.partition());
    Ok(sqlx::query_as(AssertSqlSafe(query))
        .bind(scope.organization_id)
        .bind(scope.id())
        .bind(pool)
        .bind(operation)
        .bind(account)
        .bind(principal)
        .fetch_optional(db)
        .await?)
}

pub(super) struct Reservation<'a> {
    pub pool: Pool,
    pub actor: FileActor,
    pub upload: Upload<'a>,
    pub target: Option<(&'a str, i64)>,
    pub owner_operation_id: Option<&'a str>,
    pub expires_at: OffsetDateTime,
    pub local: bool,
    pub claim: Option<FileClaim>,
    pub source_key: Option<&'a str>,
}

pub(super) async fn insert(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    req: Reservation<'_>,
) -> Result<UploadRow> {
    let scope = scope.into();
    let (account, principal) = req.actor.ids();
    let (path, revision) = req.target.unzip();
    let intent: UploadRow = sqlx::query_as("INSERT INTO upload_intents
        (intent_id, organization_id, workspace_id, pool, actor_account_id, actor_principal_id, operation_id,
        canonical_path, expected_revision, content_type, declared_size_bytes, declared_sha256, stage_key, expires_at, owner_operation_id, local_stage_reserved, local_copy_reserved, scope, owner_account_id,
         auth_workspace_id, auth_delivery_id, auth_claim_generation, source_key)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,($16 AND $22::text IS NULL),$16,$17,$18,$19,$20,$21,$22) RETURNING *")
        .bind(Uuid::new_v4()).bind(scope.organization_id).bind(scope.workspace_id()).bind(req.pool).bind(account).bind(principal)
        .bind(req.upload.operation_id).bind(path).bind(revision).bind(req.upload.content_type).bind(req.upload.size_bytes)
        .bind(req.upload.sha256).bind(format!("stage-{}", Uuid::new_v4())).bind(req.expires_at).bind(req.owner_operation_id).bind(req.local)
        .bind(scope.scope().as_str()).bind(scope.owner()).bind(req.claim.map(|c| c.workspace_id))
        .bind(req.claim.map(|c| c.delivery_id)).bind(req.claim.map(|c| c.generation)).bind(req.source_key)
        .fetch_one(&mut *db).await?;
    adjust(db, scope, intent.pool, 0, intent.declared_size_bytes).await?;
    Ok(intent)
}

/// The namespace leaf is already fenced. Update the Organization total last; a release
/// holding a Workspace must not wait on the Organization row or another Workspace.
pub(crate) async fn adjust(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    pool: Pool,
    used: i64,
    reserved: i64,
) -> Result<()> {
    if (used, reserved) == (0, 0) {
        return Ok(());
    }
    let scope = scope.into();
    let leaf = match (scope.drive, pool) {
        (Drive::Workspace(_), Pool::SpaceFiles) => Some(
            "UPDATE workspace_usage SET space_files_bytes = space_files_bytes + $3, space_files_reserved_bytes = space_files_reserved_bytes + $4 WHERE (organization_id, workspace_id) = ($1, $2)",
        ),
        (Drive::Workspace(_), Pool::ChatFiles) => Some(
            "UPDATE workspace_usage SET chat_files_bytes = chat_files_bytes + $3, chat_files_reserved_bytes = chat_files_reserved_bytes + $4 WHERE (organization_id, workspace_id) = ($1, $2)",
        ),
        (Drive::Personal(_), Pool::SpaceFiles) => Some(
            "UPDATE organization_members SET personal_files_bytes = personal_files_bytes + $3, personal_files_reserved_bytes = personal_files_reserved_bytes + $4 WHERE (organization_id, account_id) = ($1, $2)",
        ),
        (Drive::Organization, Pool::SpaceFiles) => None,
        (_, Pool::ChatFiles) => return Err(FileError::Invalid("Chat Files require a Workspace")),
    };
    if let Some(sql) = leaf {
        sqlx::query(sql)
            .bind(scope.organization_id)
            .bind(scope.id())
            .bind(used)
            .bind(reserved)
            .execute(&mut *db)
            .await?;
    }
    if pool == Pool::SpaceFiles {
        adjust_organization(db, scope, used, reserved).await?;
    }
    Ok(())
}

pub(crate) async fn adjust_organization(
    db: &mut PgConnection,
    scope: FileNamespace,
    used: i64,
    reserved: i64,
) -> sqlx::Result<()> {
    let (drive_used, drive_reserved) = if scope.drive == Drive::Organization {
        (used, reserved)
    } else {
        (0, 0)
    };
    sqlx::query("UPDATE organization_file_usage SET space_files_bytes = space_files_bytes + $2,
        space_files_reserved_bytes = space_files_reserved_bytes + $3,
        org_drive_bytes = org_drive_bytes + $4, org_drive_reserved_bytes = org_drive_reserved_bytes + $5
        WHERE organization_id = $1")
        .bind(scope.organization_id).bind(used).bind(reserved).bind(drive_used).bind(drive_reserved)
        .execute(db).await?;
    Ok(())
}

pub(super) async fn claim(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    intent: UploadRow,
) -> Result<UploadRow> {
    let scope = scope.into();
    intent.check_live(now(db).await?, "pending")?;
    Ok(sqlx::query_as("UPDATE upload_intents SET status = 'publishing', candidate_key = $4, claim_generation = claim_generation + 1
              WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2 AND intent_id = $3 RETURNING *")
        .bind(scope.organization_id).bind(scope.workspace_id()).bind(intent.intent_id).bind(Uuid::new_v4().to_string())
        .fetch_one(db).await?)
}

pub(super) async fn confirm(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    current: &UploadRow,
    claim: &UploadRow,
) -> Result<()> {
    let scope = scope.into();
    current.check_live(now(db).await?, "publishing")?;
    if current.claim_generation != claim.claim_generation
        || current.candidate_key != claim.candidate_key
    {
        return Err(FileError::IntentUnavailable);
    }
    let fenced: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM blob_gc_jobs
        WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2 AND storage_key = $3)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id())
    .bind(current.candidate_key.as_deref())
    .fetch_one(db)
    .await?;
    if fenced {
        return Err(FileError::IntentUnavailable);
    }
    Ok(())
}

pub(super) async fn finish(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    intent: &UploadRow,
    outcome: Outcome,
    now: OffsetDateTime,
) -> Result<()> {
    let scope = scope.into();
    let (status, admitted, version) = match outcome {
        Outcome::Admit(version) => ("completed", Some(now), version),
        Outcome::Cancel => ("cancelled", None, None),
        Outcome::Expire => ("expired", None, None),
        Outcome::Fail => ("failed", None, None),
    };
    let updated = sqlx::query(
        "UPDATE upload_intents SET status = $4, admitted_at = CASE WHEN $5::boolean THEN clock_timestamp() END, result_version_id = $6,
            local_copy_reserved = local_copy_reserved AND NOT $5 AND candidate_key IS NOT NULL
        WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2 AND intent_id = $3
        AND (NOT $5 OR (status = 'publishing' AND expires_at > clock_timestamp()))",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id())
    .bind(intent.intent_id)
    .bind(status)
    .bind(admitted.is_some())
    .bind(version)
    .execute(&mut *db)
    .await?;
    if updated.rows_affected() != 1 {
        return Err(FileError::IntentUnavailable);
    }
    if intent.source_key.is_none() {
        // A presigned stage URL can still be used after finalization. Collect after expiry.
        super::gc::enqueue(db, scope, &intent.stage_key, intent.expires_at).await?;
    }
    if admitted.is_none()
        && let Some(key) = &intent.candidate_key
    {
        super::gc::enqueue_candidate(
            db,
            scope,
            key,
            now,
            intent.expires_at,
            intent.local_copy_reserved,
        )
        .await?;
    }
    adjust(
        db,
        scope,
        intent.pool,
        if admitted.is_some() {
            intent.declared_size_bytes
        } else {
            0
        },
        -intent.declared_size_bytes,
    )
    .await?;
    Ok(())
}

pub(super) enum Outcome {
    Admit(Option<Uuid>),
    Cancel,
    Expire,
    Fail,
}
