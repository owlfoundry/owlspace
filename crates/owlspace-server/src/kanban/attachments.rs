use sqlx::PgConnection;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    authority::WorkspaceScope,
    files::{FileActor, FileFuture, FileReferences, Result, VersionRef, chat::ChatFile},
};

/// Current Chat Files owner tables. Channels will add their owner rows to these projections.
pub(crate) struct References;

impl FileReferences for References {
    fn card_pinned<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
        version: VersionRef,
    ) -> FileFuture<'a, bool> {
        Box::pin(async move {
            Ok(sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM card_artifacts
                WHERE (organization_id,workspace_id,path_id,version_id) = ($1,$2,$3,$4))",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(version.path_id)
            .bind(version.version_id)
            .fetch_one(db)
            .await?)
        })
    }

    fn chat_live<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
        key: &'a str,
    ) -> FileFuture<'a, bool> {
        Box::pin(async move {
            Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM attachments
                WHERE (organization_id,workspace_id,storage_key) = ($1,$2,$3) AND deleted_at IS NULL)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(key).fetch_one(db).await?)
        })
    }

    fn expire_chat<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
        cutoff: OffsetDateTime,
        limit: u32,
    ) -> FileFuture<'a, Vec<String>> {
        Box::pin(async move {
            let rows = sqlx::query_scalar("SELECT id FROM attachments
                WHERE (organization_id,workspace_id) = ($1,$2) AND deleted_at IS NULL AND created_at <= $3
                ORDER BY created_at,id LIMIT $4")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(cutoff).bind(i64::from(limit))
                .fetch_all(&mut *db).await?;
            Ok(tombstone(db, scope, &rows, OffsetDateTime::now_utc())
                .await?
                .into_iter()
                .map(|row| row.storage_key)
                .collect())
        })
    }

    fn chat_bytes<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
    ) -> FileFuture<'a, i64> {
        Box::pin(async move {
            Ok(sqlx::query_scalar(
                "SELECT COALESCE(sum(size_bytes),0)::bigint FROM attachments
                WHERE (organization_id,workspace_id) = ($1,$2) AND deleted_at IS NULL",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .fetch_one(db)
            .await?)
        })
    }
}

pub(super) async fn live(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    attachment: Option<Uuid>,
) -> Result<Vec<ChatFile>> {
    Ok(sqlx::query_as("SELECT a.id AS attachment_id,a.storage_key,a.size_bytes,a.sha256,a.content_type,a.created_at,
        (cc.deleted_at IS NULL AND c.archived_at IS NULL AND b.archived_at IS NULL AND col.archived_at IS NULL) AS visible
        FROM attachments a
        JOIN card_comments cc ON (cc.organization_id,cc.workspace_id,cc.id) = (a.organization_id,a.workspace_id,a.comment_id)
        JOIN cards c ON (c.organization_id,c.workspace_id,c.id) = (cc.organization_id,cc.workspace_id,cc.card_id)
        JOIN boards b ON (b.organization_id,b.workspace_id,b.id) = (c.organization_id,c.workspace_id,c.board_id)
        JOIN columns col ON (col.organization_id,col.workspace_id,col.board_id,col.id) = (c.organization_id,c.workspace_id,c.board_id,c.column_id)
        WHERE (a.organization_id,a.workspace_id) = ($1,$2) AND a.deleted_at IS NULL AND ($3::uuid IS NULL OR a.id = $3)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(attachment).fetch_all(db).await?)
}

#[derive(sqlx::FromRow)]
pub(super) struct Tombstone {
    pub storage_key: String,
    pub size_bytes: i64,
}

pub(super) async fn tombstone(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    ids: &[Uuid],
    at: OffsetDateTime,
) -> Result<Vec<Tombstone>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(sqlx::query_as("WITH selected AS (SELECT id FROM attachments
        WHERE (organization_id,workspace_id) = ($1,$2) AND id = ANY($3) AND deleted_at IS NULL ORDER BY id FOR UPDATE)
        UPDATE attachments a SET deleted_at = $4 FROM selected s
        WHERE (a.organization_id,a.workspace_id,a.id) = ($1,$2,s.id) RETURNING a.storage_key,a.size_bytes")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(ids).bind(at).fetch_all(db).await?)
}

/// The caller has Workspace `CardRead` for the selected Workspace, or Organization `ReadUsage`
/// for all non-deleted Workspaces. Include only readable attachments and the actor's own reservations.
pub(crate) async fn visible_chat_usage(
    db: &mut PgConnection,
    org: Uuid,
    workspace: Option<Uuid>,
    actor: FileActor,
    retention: Option<Duration>,
) -> Result<(i64, i64)> {
    let cutoff = retention.map(|ttl| OffsetDateTime::now_utc() - ttl);
    let (account, principal) = actor.ids();
    Ok(sqlx::query_as("WITH visible_workspaces AS (
        SELECT id FROM workspaces WHERE organization_id=$1 AND status<>'deleted' AND ($2::uuid IS NULL OR id=$2)
    ) SELECT
        (SELECT LEAST(COALESCE(sum(a.size_bytes),0), 9223372036854775807)::bigint FROM attachments a
        JOIN card_comments cc ON (cc.organization_id,cc.workspace_id,cc.id) = (a.organization_id,a.workspace_id,a.comment_id)
        JOIN cards c ON (c.organization_id,c.workspace_id,c.id) = (cc.organization_id,cc.workspace_id,cc.card_id)
        JOIN boards b ON (b.organization_id,b.workspace_id,b.id) = (c.organization_id,c.workspace_id,c.board_id)
        JOIN columns col ON (col.organization_id,col.workspace_id,col.board_id,col.id) = (c.organization_id,c.workspace_id,c.board_id,c.column_id)
        WHERE a.organization_id=$1 AND a.workspace_id IN (SELECT id FROM visible_workspaces)
          AND a.deleted_at IS NULL AND cc.deleted_at IS NULL
          AND c.archived_at IS NULL AND b.archived_at IS NULL AND col.archived_at IS NULL
          AND ($5::timestamptz IS NULL OR a.created_at > $5)),
        (SELECT LEAST(COALESCE(sum(declared_size_bytes),0), 9223372036854775807)::bigint FROM upload_intents
        WHERE organization_id=$1 AND workspace_id IN (SELECT id FROM visible_workspaces)
          AND pool = 'chat_files' AND status IN ('pending','publishing')
          AND actor_account_id IS NOT DISTINCT FROM $3 AND actor_principal_id IS NOT DISTINCT FROM $4
          AND expires_at > statement_timestamp())")
        .bind(org).bind(workspace).bind(account).bind(principal).bind(cutoff)
        .fetch_one(db).await?)
}
