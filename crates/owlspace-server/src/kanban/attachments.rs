use sqlx::{AssertSqlSafe, PgConnection};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    authority::{
        Authorizer, WorkspaceAction, WorkspaceAdmission, WorkspaceScope, workspace_authority_sql,
    },
    channels::{Reader, read_sql},
    files::{
        FileActor, FileFuture, FileReferences, Result, VersionRef,
        chat::ChatFile,
        gc,
        intents::{self, Pool},
    },
};

/// Payload references and accounting for both Chat File owner types.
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

pub(crate) async fn fifo_page(
    db: &mut PgConnection,
    org: Uuid,
    after: Option<(OffsetDateTime, Uuid, Uuid)>,
    limit: i64,
) -> crate::files::Result<Vec<crate::files::chat::ChatVictim>> {
    macro_rules! select {
        ($seek:literal, $limit:literal) => {
            concat!(
                "SELECT a.workspace_id, a.id, a.created_at, a.size_bytes FROM attachments a
            WHERE a.organization_id = $1 AND a.deleted_at IS NULL
              AND EXISTS (SELECT 1 FROM workspaces w
                  WHERE (w.organization_id, w.id) = (a.organization_id, a.workspace_id)
                    AND w.status <> 'deleted') ",
                $seek,
                " ORDER BY created_at, id, workspace_id LIMIT ",
                $limit
            )
        };
    }
    let rows = if let Some((at, id, workspace)) = after {
        sqlx::query_as(select!(
            "AND (created_at, id, workspace_id) > ($2, $3, $4)",
            "$5"
        ))
        .bind(org)
        .bind(at)
        .bind(id)
        .bind(workspace)
        .bind(limit)
        .fetch_all(db)
        .await?
    } else {
        sqlx::query_as(select!("", "$2"))
            .bind(org)
            .bind(limit)
            .fetch_all(db)
            .await?
    };
    Ok(rows)
}

pub(super) async fn read_comment(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    attachment: Uuid,
) -> Result<Option<ChatFile>> {
    Ok(sqlx::query_as("SELECT a.id AS attachment_id,a.storage_key,a.size_bytes,a.sha256,a.content_type,a.created_at,
        (cc.deleted_at IS NULL AND c.archived_at IS NULL AND b.archived_at IS NULL AND col.archived_at IS NULL) AS visible
        FROM attachments a
        JOIN card_comments cc ON (cc.organization_id,cc.workspace_id,cc.id) = (a.organization_id,a.workspace_id,a.comment_id)
        JOIN cards c ON (c.organization_id,c.workspace_id,c.id) = (cc.organization_id,cc.workspace_id,cc.card_id)
        JOIN boards b ON (b.organization_id,b.workspace_id,b.id) = (c.organization_id,c.workspace_id,c.board_id)
        JOIN columns col ON (col.organization_id,col.workspace_id,col.board_id,col.id) = (c.organization_id,c.workspace_id,c.board_id,c.column_id)
        WHERE (a.organization_id,a.workspace_id,a.id) = ($1,$2,$3) AND a.deleted_at IS NULL
            AND cc.deleted_at IS NULL AND c.archived_at IS NULL AND b.archived_at IS NULL AND col.archived_at IS NULL")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(attachment).fetch_optional(db).await?)
}

pub(crate) async fn tombstone(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    ids: &[Uuid],
    at: OffsetDateTime,
) -> Result<Vec<crate::files::chat::ChatTombstone>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(sqlx::query_as("WITH selected AS (SELECT id FROM attachments
        WHERE (organization_id,workspace_id) = ($1,$2) AND id = ANY($3) AND deleted_at IS NULL ORDER BY id FOR UPDATE)
        UPDATE attachments a SET deleted_at = $4 FROM selected s
        WHERE (a.organization_id,a.workspace_id,a.id) = ($1,$2,s.id) RETURNING a.storage_key,a.size_bytes")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(ids).bind(at).fetch_all(db).await?)
}

pub(crate) async fn retention_cutoff(
    auth: &crate::auth::AuthService,
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<Option<OffsetDateTime>> {
    let retention = auth
        .authority()
        .file_limits(db, scope.organization_id)
        .await?
        .chat_retention;
    Ok(retention.map(|ttl| OffsetDateTime::now_utc() - ttl))
}

/// The database XOR requires each attachment to belong to exactly one discussion item.
#[derive(Clone, Copy)]
pub(crate) enum AttachmentOwner {
    Comment(Uuid),
    Message(Uuid),
}

impl AttachmentOwner {
    const fn ids(self) -> (Option<Uuid>, Option<Uuid>) {
        match self {
            Self::Comment(id) => (Some(id), None),
            Self::Message(id) => (None, Some(id)),
        }
    }

    pub(crate) async fn count(self, db: &mut PgConnection, scope: WorkspaceScope) -> Result<usize> {
        let (comment, message) = self.ids();
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM attachments WHERE (organization_id,workspace_id) = ($1,$2)
             AND (comment_id = $3 OR message_id = $4)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(comment)
        .bind(message)
        .fetch_one(db)
        .await?;
        Ok(usize::try_from(count).unwrap_or(usize::MAX))
    }

    pub(crate) async fn live_ids(
        self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        attachment: Option<Uuid>,
        cutoff: Option<OffsetDateTime>,
    ) -> Result<Vec<Uuid>> {
        let (comment, message) = self.ids();
        Ok(sqlx::query_scalar("SELECT id FROM attachments WHERE (organization_id,workspace_id) = ($1,$2)
            AND (comment_id = $3 OR message_id = $4) AND deleted_at IS NULL AND ($5::uuid IS NULL OR id = $5) AND ($6::timestamptz IS NULL OR created_at > $6)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(comment).bind(message).bind(attachment).bind(cutoff)
            .fetch_all(db).await?)
    }

    pub(crate) async fn insert(
        self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        file: &ChatFile,
        filename: &str,
    ) -> Result<()> {
        let (comment, message) = self.ids();
        sqlx::query("INSERT INTO attachments (organization_id,workspace_id,id,comment_id,message_id,storage_key,size_bytes,sha256,content_type,filename,created_at)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(file.attachment_id).bind(comment).bind(message)
            .bind(&file.storage_key).bind(file.size_bytes).bind(&file.sha256).bind(&file.content_type).bind(filename)
            .bind(file.created_at).execute(db).await?;
        Ok(())
    }
}

/// Release only newly tombstoned payloads. All owner writes already hold the Workspace fence.
pub(crate) async fn remove(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    ids: &[Uuid],
    now: OffsetDateTime,
) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    intents::usage(db, scope).await?;
    let mut files = tombstone(db, scope, ids, now).await?;
    intents::adjust(
        db,
        scope,
        Pool::ChatFiles,
        -files.iter().map(|file| file.size_bytes).sum::<i64>(),
        0,
    )
    .await?;
    files.sort_unstable_by(|a, b| a.storage_key.cmp(&b.storage_key));
    for file in files {
        gc::enqueue(db, scope, &file.storage_key, now).await?;
    }
    Ok(())
}

/// Aggregate only attachments whose discussion is currently readable in this snapshot.
pub(crate) async fn visible_chat_usage(
    db: &mut PgConnection,
    authorizer: Authorizer,
    org: Uuid,
    workspace: Option<Uuid>,
    actor: FileActor,
    retention: Option<Duration>,
) -> Result<(i64, i64)> {
    #[derive(sqlx::FromRow)]
    struct Admission {
        id: Uuid,
        #[sqlx(flatten)]
        workspace: WorkspaceAdmission,
    }

    let (workspaces, reader, kinds): (Vec<_>, Uuid, Vec<_>) = match actor {
        FileActor::Account(account) => {
            let rows: Vec<Admission> = sqlx::query_as(concat!(
                "SELECT ws.id, facts.* FROM workspaces ws CROSS JOIN LATERAL (",
                workspace_authority_sql!("$3", "$4", "ws.id"),
                ") facts WHERE ws.organization_id = $1 AND ($2::uuid IS NULL OR ws.id = $2)"
            ))
            .bind(org)
            .bind(workspace)
            .bind(account)
            .bind(authorizer.single_organization())
            .fetch_all(&mut *db)
            .await?;
            let (ids, kinds) = rows
                .into_iter()
                .filter(|r| {
                    r.workspace
                        .authorize(account, WorkspaceAction::Read)
                        .is_ok()
                })
                .map(|r| (r.id, Reader::human(account, r.workspace).kind))
                .unzip();
            (ids, account, kinds)
        }
        FileActor::Agent(agent) => {
            // Workspace Read was checked in this snapshot. Agent principal IDs equal Agent IDs.
            let Some(workspace) = workspace else {
                return Ok((0, 0));
            };
            (vec![workspace], agent, vec!["agent"])
        }
    };
    let (account, principal) = actor.ids();
    let cutoff = retention.map(|ttl| OffsetDateTime::now_utc() - ttl);
    let visible = read_sql("ch", "$5", "ws.kind");
    Ok(sqlx::query_as(AssertSqlSafe(format!("WITH visible_workspaces AS (
        SELECT id, kind FROM unnest($2::uuid[], $6::text[]) AS ws(id, kind)
    ) SELECT
        (SELECT LEAST(COALESCE(sum(a.size_bytes),0), 9223372036854775807)::bigint FROM attachments a
        JOIN visible_workspaces ws ON ws.id = a.workspace_id
        WHERE a.organization_id = $1 AND a.deleted_at IS NULL
          AND ($7::timestamptz IS NULL OR a.created_at > $7)
          AND (EXISTS (
            SELECT 1 FROM card_comments cc
            JOIN cards c ON (c.organization_id,c.workspace_id,c.id) = (cc.organization_id,cc.workspace_id,cc.card_id)
            {joins}
            WHERE (cc.organization_id,cc.workspace_id,cc.id) = (a.organization_id,a.workspace_id,a.comment_id)
              AND cc.deleted_at IS NULL AND {live}
          ) OR EXISTS (
            SELECT 1 FROM channel_messages m JOIN channels ch
            ON (ch.organization_id,ch.workspace_id,ch.id) = (m.organization_id,m.workspace_id,m.channel_id)
            WHERE (m.organization_id,m.workspace_id,m.id) = (a.organization_id,a.workspace_id,a.message_id)
              AND m.deleted_at IS NULL AND {visible}
          ))),
        (SELECT LEAST(COALESCE(sum(declared_size_bytes),0), 9223372036854775807)::bigint FROM upload_intents
         WHERE organization_id=$1 AND workspace_id IN (SELECT id FROM visible_workspaces)
           AND pool = 'chat_files' AND status IN ('pending','publishing')
           AND actor_account_id IS NOT DISTINCT FROM $3 AND actor_principal_id IS NOT DISTINCT FROM $4
           AND expires_at > statement_timestamp())", joins = super::CARD_JOINS, live = super::LIVE_CARD)))
        .bind(org).bind(workspaces).bind(account).bind(principal).bind(reader).bind(kinds)
        .bind(cutoff)
        .fetch_one(db).await?)
}
