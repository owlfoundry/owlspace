//! Chat File projections follow the visibility of the owning discussion.

use owlspace_types::discussion as dto;
use sqlx::{AssertSqlSafe, PgConnection, Postgres, Transaction};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService},
    authority::{WorkspaceAction, WorkspaceScope},
    channels::{Caller, Channels, Reader},
    dispatch::ManagedToolCaller,
};

use super::{ChatFile, ChatSource, FileError, Result, retention_cutoff};

macro_rules! attachment_metadata {
    () => { "SELECT a.id, cc.card_id, a.comment_id, m.channel_id, a.message_id,
            COALESCE(cc.revision, m.revision) AS owner_revision, a.filename, a.size_bytes, a.content_type, a.created_at,
            (a.deleted_at IS NULL AND cc.deleted_at IS NULL AND m.deleted_at IS NULL
                AND ($3::timestamptz IS NULL OR a.created_at > $3)) AS available
        FROM attachments a
        LEFT JOIN card_comments cc ON (cc.organization_id, cc.workspace_id, cc.id) = (a.organization_id, a.workspace_id, a.comment_id)
        LEFT JOIN cards c ON (c.organization_id, c.workspace_id, c.id) = (cc.organization_id, cc.workspace_id, cc.card_id)
        LEFT JOIN boards b ON (b.organization_id, b.workspace_id, b.id) = (c.organization_id, c.workspace_id, c.board_id)
        LEFT JOIN columns col ON (col.organization_id, col.workspace_id, col.board_id, col.id) = (c.organization_id, c.workspace_id, c.board_id, c.column_id)
        LEFT JOIN channel_messages m ON (m.organization_id, m.workspace_id, m.id) = (a.organization_id, a.workspace_id, a.message_id)
        LEFT JOIN channels ch ON (ch.organization_id, ch.workspace_id, ch.id) = (m.organization_id, m.workspace_id, m.channel_id)
        WHERE (a.organization_id, a.workspace_id) = ($1, $2)
          AND ((c.id IS NOT NULL AND b.id IS NOT NULL AND col.id IS NOT NULL
                AND c.archived_at IS NULL AND b.archived_at IS NULL AND col.archived_at IS NULL)
               OR ch.id IS NOT NULL)" };
}

// Attachments inherit their discussion's visibility. For a claim-bound read, the
// attachment's owning DM message must also belong to the live thread epoch.
fn attachment_visibility(id: &str, kind: &str, first: u32) -> String {
    let scope = Reader::scoped_sql("ch", id, kind, first);
    format!(
        "({scope} AND (NOT ${first}::bool OR ch.kind <> 'dm' OR m.thread_epoch=ch.thread_epoch))"
    )
}

pub(crate) async fn managed_attachment_reader<'a>(
    auth: &'a AuthService,
    scope: WorkspaceScope,
    caller: &ManagedToolCaller,
) -> Result<(Transaction<'a, Postgres>, Reader)> {
    let mut tx = caller.begin_read(auth, scope).await?;
    let access = caller
        .authorize_in(&mut tx, scope, WorkspaceAction::FileRead)
        .await?;
    Ok((tx, Reader::managed(access)))
}

#[derive(sqlx::FromRow)]
pub(crate) struct Metadata {
    pub(crate) id: Uuid,
    card_id: Option<Uuid>,
    pub(crate) comment_id: Option<Uuid>,
    channel_id: Option<Uuid>,
    pub(crate) message_id: Option<Uuid>,
    owner_revision: i64,
    pub(crate) filename: String,
    size_bytes: i64,
    pub(crate) content_type: String,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) available: bool,
}

impl Metadata {
    pub(crate) fn owner(&self) -> Result<dto::AttachmentOwner> {
        match (
            self.card_id,
            self.comment_id,
            self.channel_id,
            self.message_id,
        ) {
            (Some(card_id), Some(comment_id), None, None) => {
                Ok(dto::AttachmentOwner::CardComment {
                    card_id,
                    comment_id,
                    comment_revision: self.owner_revision,
                })
            }
            (None, None, Some(channel_id), Some(message_id)) => {
                Ok(dto::AttachmentOwner::ChannelMessage {
                    channel_id,
                    message_id,
                    message_revision: self.owner_revision,
                })
            }
            _ => Err(AuthError::Internal.into()),
        }
    }

    pub(crate) fn dto(self, can_delete: bool) -> Result<dto::Attachment> {
        let owner = self.owner()?;
        Ok(dto::Attachment {
            id: self.id,
            filename: self.filename,
            size_bytes: self.size_bytes,
            content_type: self.content_type,
            created_at: self
                .created_at
                .format(&Rfc3339)
                .map_err(|_| AuthError::Internal)?,
            available: self.available,
            can_delete,
            owner,
        })
    }
}

pub(crate) async fn managed_metadata(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    reader: Reader,
    source: ChatSource,
) -> Result<Metadata> {
    let cutoff = retention_cutoff(auth, tx, source.scope).await?;
    let visible = attachment_visibility("$5", "$6", 7);
    sqlx::query_as::<_, Metadata>(AssertSqlSafe(format!(
        concat!(
            attachment_metadata!(),
            " AND a.id=$4 AND (a.message_id IS NULL OR {visible})"
        ),
        visible = visible,
    )))
    .bind(source.scope.organization_id)
    .bind(source.scope.workspace_id)
    .bind(cutoff)
    .bind(source.attachment_id)
    .bind(reader.id)
    .bind(reader.kind)
    .bind(reader.managed)
    .bind(reader.discussion.map(|(anchor, _)| anchor))
    .bind(reader.discussion.map(|(_, epoch)| epoch))
    .fetch_optional(&mut **tx)
    .await?
    .filter(|row| row.available)
    .ok_or(FileError::NotFound)
}

pub(crate) async fn metadata(
    auth: &AuthService,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    scope: WorkspaceScope,
    id: Uuid,
) -> Result<Metadata> {
    let cutoff = retention_cutoff(auth, tx, scope).await?;
    metadata_row(tx, scope, id, cutoff).await
}

async fn metadata_row(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Uuid,
    cutoff: Option<OffsetDateTime>,
) -> Result<Metadata> {
    sqlx::query_as(concat!(attachment_metadata!(), " AND a.id = $4"))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(cutoff)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(FileError::NotFound)
}

pub(crate) async fn metadata_page(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    cutoff: Option<OffsetDateTime>,
    reader: Reader,
    position: Option<(OffsetDateTime, Uuid)>,
    kind: Option<dto::AttachmentOwnerKind>,
    limit: i64,
) -> Result<Vec<Metadata>> {
    let predicate = attachment_visibility("$6", "$7", 10);
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        concat!(
            attachment_metadata!(),
            " AND ($4::timestamptz IS NULL OR (a.created_at, a.id) < ($4, $5))
          AND ($8::boolean IS NULL OR (a.comment_id IS NOT NULL) = $8)
          AND (a.message_id IS NULL OR {predicate})
          ORDER BY a.created_at DESC, a.id DESC LIMIT $9"
        ),
        predicate = predicate
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(cutoff)
    .bind(position.map(|(created, _)| created))
    .bind(position.map(|(_, id)| id))
    .bind(reader.id)
    .bind(reader.kind)
    .bind(kind.map(|kind| matches!(kind, dto::AttachmentOwnerKind::CardComment)))
    .bind(limit)
    .bind(reader.managed)
    .bind(reader.discussion.map(|(anchor, _)| anchor))
    .bind(reader.discussion.map(|(_, epoch)| epoch))
    .fetch_all(db)
    .await?)
}

pub(crate) async fn readable_metadata(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    source: ChatSource,
    caller: Option<Caller<'_>>,
) -> Result<Metadata> {
    let row = metadata(auth, tx, source.scope, source.attachment_id).await?;
    if let Some(channel) = row.channel_id {
        Channels::new(auth)
            .readable_channel(
                tx,
                source.scope,
                caller.ok_or(FileError::NotFound)?,
                channel,
            )
            .await?;
    }
    Ok(row)
}

pub(crate) async fn readable_mcp_metadata(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    source: ChatSource,
    caller: Caller<'_>,
) -> Result<Metadata> {
    let row = readable_metadata(auth, tx, source, Some(caller)).await?;
    if !row.available {
        return Err(FileError::NotFound);
    }
    Ok(row)
}

pub(crate) async fn live_payload(db: &mut PgConnection, source: ChatSource) -> Result<ChatFile> {
    sqlx::query_as(
        "SELECT id AS attachment_id,storage_key,size_bytes,sha256,content_type,created_at,true AS visible
         FROM attachments WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND deleted_at IS NULL",
    ).bind(source.scope.organization_id).bind(source.scope.workspace_id).bind(source.attachment_id)
     .fetch_optional(db).await?.ok_or(FileError::NotFound)
}
