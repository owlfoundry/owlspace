#![allow(clippy::missing_errors_doc)]

use std::{collections::BTreeSet, sync::Mutex};

use serde::Serialize;
use serde_json::json;
use sha2::{Digest as _, Sha256};
use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    auth::AuthError,
    authority::{AuthorityError, WorkspaceAction, WorkspaceScope},
    files::{
        FileActor, FileCaller, FileError, FileFuture, SpaceFiles, Upload, UploadIntent,
        chat as attachments,
        chat::{ChatDownload, ChatFile, ChatOwner, ChatSource, Promotion},
        intents,
        store::DownloadTarget,
    },
    inbox::{NotificationCategory, NotificationInput},
};

use super::{
    Actor, Caller, Card, Committed, Kanban, KanbanError, Operation, Result, Revision,
    attention::Idempotency,
    links::{CardLinkScope, CardReference, scan_card_references},
};

#[derive(Clone, Copy, Debug, Serialize)]
pub enum CommentTarget {
    Create { card: Revision },
    Edit { card_id: Uuid, comment: Revision },
}

impl CommentTarget {
    const fn card_id(self) -> Uuid {
        match self {
            Self::Create { card } => card.id,
            Self::Edit { card_id, .. } => card_id,
        }
    }
}

#[derive(Debug, Default, Serialize)]
pub struct CommentLinks {
    pub linked_card_ids: Vec<Uuid>,
    pub card_numbers: Vec<i64>,
}

#[derive(Debug, Default, Serialize)]
pub struct CommentContent {
    pub body: String,
    pub mentioned_account_ids: BTreeSet<Uuid>,
    pub mentioned_agent_ids: BTreeSet<Uuid>,
    /// `None` preserves previous explicit links when editing.
    pub explicit: Option<CommentLinks>,
}

pub use crate::files::chat::{
    AttachmentInfo as CommentAttachmentInfo, AttachmentUpload as CommentAttachment,
};

pub struct CommentEdit<'a> {
    pub target: CommentTarget,
    pub idempotency_key: &'a str,
    pub content: CommentContent,
    pub link_scope: CardLinkScope<'a>,
    pub attachments: Vec<CommentAttachment>,
}

pub struct CommentUpload<'a> {
    pub target: CommentTarget,
    pub idempotency_key: &'a str,
    pub upload: Upload<'a>,
}

#[derive(Debug, sqlx::FromRow)]
pub struct Comment {
    pub id: Uuid,
    pub card_id: Uuid,
    pub author_account_id: Option<Uuid>,
    pub author_principal_id: Option<Uuid>,
    pub edited_by_account_id: Option<Uuid>,
    pub edited_by_principal_id: Option<Uuid>,
    pub body: String,
    pub revision: i64,
    pub mentioned_account_ids: Vec<Uuid>,
    pub mentioned_agent_ids: Vec<Uuid>,
    pub created_at: OffsetDateTime,
    pub edited_at: Option<OffsetDateTime>,
    pub deleted_at: Option<OffsetDateTime>,
}

#[derive(Debug, sqlx::FromRow)]
pub struct CommentLink {
    pub comment_id: Uuid,
    pub from_card_id: Uuid,
    pub target_card_id: Uuid,
    pub target_card_number: i64,
    pub target_card_title: String,
    pub target_board_id: Uuid,
    pub target_category: super::Category,
    pub target_archived: bool,
    pub source: String,
}

#[derive(Debug, Clone, Copy)]
pub struct AgentMention {
    pub card_id: Uuid,
    pub comment_id: Uuid,
    pub comment_revision: i64,
    pub agent_id: Uuid,
    pub event_id: Uuid,
}

const COMMENT_COLUMNS: &str = "id,card_id,author_account_id,author_principal_id,edited_by_account_id,edited_by_principal_id,body,revision,
    mentioned_account_ids,mentioned_agent_ids,created_at,edited_at,deleted_at";
const DISCUSSION_IDENTITIES: &str = "
    LEFT JOIN principals author ON (author.organization_id,author.workspace_id,author.id)=
      (cc.organization_id,cc.workspace_id,cc.author_principal_id) AND author.kind='member'
    LEFT JOIN members am ON (am.organization_id,am.workspace_id,am.id)=
      (author.organization_id,author.workspace_id,author.member_id)
    LEFT JOIN principals editor ON (editor.organization_id,editor.workspace_id,editor.id)=
      (cc.organization_id,cc.workspace_id,cc.edited_by_principal_id) AND editor.kind='member'
    LEFT JOIN members em ON (em.organization_id,em.workspace_id,em.id)=
      (editor.organization_id,editor.workspace_id,editor.member_id)";

impl Kanban<'_> {
    /// Create or edit a discussion with optional Chat Files in one durable operation.
    pub async fn write_comment(
        &self,
        files: Option<&SpaceFiles>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        mut edit: CommentEdit<'_>,
    ) -> Result<Committed> {
        edit.attachments
            .sort_unstable_by_key(|entry| entry.intent_id);
        validate_edit(&edit)?;
        if matches!(caller, Caller::Managed(_)) && !edit.attachments.is_empty() {
            return Err(AuthorityError::Denied.into());
        }
        let operation = owner_key(edit.target, edit.idempotency_key)?;
        let adapter = Owner::new(self, caller, edit.target, Some(&edit));
        if !edit.attachments.is_empty() {
            let ids: Vec<_> = edit.attachments.iter().map(|file| file.intent_id).collect();
            let files = files.ok_or(KanbanError::Invalid("Chat Files are unavailable"))?;
            files
                .publish_chat_uploads(self.file_caller(caller)?, scope, &adapter, &operation, &ids)
                .await?;
            let (committed, replay) = adapter
                .result
                .into_inner()
                .map_err(|_| KanbanError::Invalid("comment publication failed"))?
                .ok_or(KanbanError::Invalid("missing comment publication result"))?;
            replay.committed(scope);
            return Ok(committed);
        }
        let mut tx = self.auth.begin().await?;
        let replay_ttl = self
            .auth
            .authority()
            .workspace_replay_ttl(&mut tx, scope)
            .await?;
        let actor = self
            .authorize_mutation(
                &mut tx,
                scope,
                caller,
                Some(&super::DispatchAccounts::direct(
                    CardReference::Id(edit.target.card_id()),
                    edit.content.mentioned_agent_ids.iter().copied(),
                )),
            )
            .await?;
        let mut op = self
            .operation(&mut tx, scope, actor)
            .with_replay_ttl(replay_ttl);
        let card = op.card(edit.target.card_id()).await?;
        let request = comment_request(scope, actor, &edit)?;
        if let Some(id) = request.replay(op.tx).await? {
            return replay_result(op.tx, scope, card.id, id).await;
        }
        let previous = op.check_comment_target(&card, edit.target).await?;
        let can_link = self.can_link(op.tx, scope, caller).await?;
        let prepared = op.store_comment(&card, previous, &edit, can_link).await?;
        let (committed, replay) = op.project_comment(self.observer, card, prepared).await?;
        request.record(&mut tx, committed.source_id).await?;
        if let Caller::Managed(managed) = caller {
            managed
                .authorize_in(&mut tx, scope, WorkspaceAction::Write)
                .await?;
        }
        tx.commit().await?;
        replay.committed(scope);
        Ok(committed)
    }

    pub(crate) async fn deletable_comments(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        ids: &[Uuid],
    ) -> Result<BTreeSet<Uuid>> {
        if ids.is_empty() || !self.can_read(tx, scope, caller).await? {
            return Ok(BTreeSet::new());
        }
        let actor = match self
            .resolve_actor(tx, scope, caller, WorkspaceAction::Write)
            .await
        {
            Ok(actor) => actor,
            Err(
                KanbanError::Authority(AuthorityError::Denied)
                | KanbanError::Credential(AuthError::Authority(AuthorityError::Denied)),
            ) => return Ok(BTreeSet::new()),
            Err(error) => return Err(error),
        };
        self.operation(tx, scope, actor)
            .comment_editor_ids(ids)
            .await
    }

    /// Return an authorized comment preview page in `(created_at, id)` order.
    pub async fn list_comments(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        card: Uuid,
        after: Option<CommentCursor>,
        limit: i64,
    ) -> Result<CommentPage> {
        let limit = comment_page_limit(limit)?;
        let mut tx = self.auth.begin_read().await?;
        let actor = self
            .resolve_actor(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        self.operation(&mut tx, scope, actor).card(card).await?;
        let mut rows = comment_rows(&mut tx, scope, card, after, i64::from(limit) + 1).await?;
        tx.commit().await?;
        let count = crate::discussion::byte_prefix(
            rows.iter()
                .take(usize::from(limit))
                .map(|row| row.body.mention_bytes()),
            crate::discussion::LIST_BYTES,
        );
        let metadata_truncated = count == 0 && !rows.is_empty();
        let count = count + usize::from(metadata_truncated);
        let next_cursor = (count < rows.len()).then(|| {
            let last = &rows[count - 1].row;
            (last.created_at, last.id)
        });
        rows.truncate(count);
        let items = rows
            .into_iter()
            .map(|mut row| {
                let body = owlspace_types::discussion::BodyProjection::from(row.body);
                row.row.body = body.body;
                CommentPreview {
                    comment: row.row,
                    body_bytes: body.body_bytes,
                    body_truncated: body.body_truncated,
                    metadata_truncated,
                }
            })
            .collect();
        Ok(CommentPage { items, next_cursor })
    }

    /// Read an authorized comment's complete body and metadata at an optional exact revision.
    pub async fn comment_detail(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        card: Uuid,
        comment: Uuid,
        expected_revision: Option<i64>,
    ) -> Result<Comment> {
        let mut tx = self.auth.begin_read().await?;
        let actor = self
            .resolve_actor(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        self.operation(&mut tx, scope, actor).card(card).await?;
        let comment = comment_detail(&mut tx, scope, card, comment, expected_revision).await?;
        tx.commit().await?;
        Ok(comment)
    }

    pub async fn list_comment_attachments(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        card: Uuid,
        comment: Uuid,
    ) -> Result<Vec<CommentAttachmentInfo>> {
        let mut tx = self.auth.begin_read().await?;
        let actor = self
            .resolve_actor(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        self.operation(&mut tx, scope, actor).card(card).await?;
        let policy = self
            .auth
            .authority()
            .file_limits(&mut tx, scope.organization_id)
            .await?;
        let cutoff = policy
            .chat_retention
            .map(|ttl| OffsetDateTime::now_utc() - ttl);
        attachment_rows(&mut tx, scope, card, comment, cutoff).await
    }

    /// Both directions resolve only when the caller can see both current endpoints.
    pub async fn list_comment_links(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        card: Uuid,
    ) -> Result<Vec<CommentLink>> {
        let mut tx = self.auth.begin_read().await?;
        let actor = self
            .resolve_actor(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        self.operation(&mut tx, scope, actor).card(card).await?;
        comment_link_rows(&mut tx, scope, card).await
    }

    pub async fn soft_delete_comment(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        card_id: Uuid,
        comment: Revision,
    ) -> Result<()> {
        self.remove_discussion_payload(scope, caller, card_id, comment, None)
            .await
    }

    pub async fn delete_comment_attachment(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        card_id: Uuid,
        comment: Revision,
        attachment: Uuid,
    ) -> Result<()> {
        self.remove_discussion_payload(scope, caller, card_id, comment, Some(attachment))
            .await
    }

    async fn remove_discussion_payload(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        card_id: Uuid,
        comment: Revision,
        attachment: Option<Uuid>,
    ) -> Result<()> {
        let mut tx = self.auth.begin().await?;
        let replay_ttl = self
            .auth
            .authority()
            .workspace_replay_ttl(&mut tx, scope)
            .await?;
        let actor = self
            .authorize_locked(
                &mut tx,
                scope,
                caller,
                WorkspaceAction::Write,
                Some(&super::DispatchAccounts::direct(
                    CardReference::Id(card_id),
                    [],
                )),
                crate::authority::OrganizationWrite::Policy,
            )
            .await?;
        let cutoff = if attachment.is_some() {
            self.resolve_actor(&mut tx, scope, caller, WorkspaceAction::Read)
                .await?;
            attachments::retention_cutoff(self.auth, &mut tx, scope).await?
        } else {
            None
        };
        let mut op = self
            .operation(&mut tx, scope, actor)
            .with_replay_ttl(replay_ttl);
        let card = op.card(card_id).await?;
        let row = op.editable_comment(card_id, comment.id).await?;
        if row.deleted_at.is_some() {
            return if attachment.is_some() {
                Err(KanbanError::NotFound)
            } else {
                Ok(())
            };
        }
        let attachments = attachments::AttachmentOwner::Comment(comment.id)
            .live_ids(op.tx, scope, attachment, cutoff)
            .await?;
        if attachment.is_some() && attachments.is_empty() {
            return Err(KanbanError::NotFound);
        }
        comment.check(row.revision)?;
        let now = intents::now(op.tx).await?;
        let (kind, summary) = if let Some(id) = attachment {
            sqlx::query("UPDATE card_comments SET revision = revision + 1,edited_at = $4,edited_by_account_id = $5,edited_by_principal_id = $6
                WHERE (organization_id,workspace_id,id) = ($1,$2,$3)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(comment.id).bind(now).bind(actor.account).bind(actor.principal)
                .execute(&mut **op.tx).await?;
            (
                "comment_attachment_deleted",
                json!({"comment_id": comment.id, "attachment_id": id}),
            )
        } else {
            sqlx::query("UPDATE card_comments SET body = '', mentioned_account_ids = '{}', mentioned_agent_ids = '{}',
                revision = revision + 1,deleted_at = $4,edited_at = $4,edited_by_account_id = $5,edited_by_principal_id = $6
                WHERE (organization_id,workspace_id,id) = ($1,$2,$3)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(comment.id).bind(now).bind(actor.account).bind(actor.principal)
                .execute(&mut **op.tx).await?;
            sqlx::query("DELETE FROM card_comment_card_links WHERE (organization_id,workspace_id,comment_id) = ($1,$2,$3)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(comment.id).execute(&mut **op.tx).await?;
            (
                "comment_deleted",
                json!({"comment_id": comment.id, "attachments_removed": attachments.len()}),
            )
        };
        let storage =
            crate::files::StorageChanges::capture(op.tx, self.auth.authority(), [scope]).await?;
        attachments::remove(op.tx, scope, &attachments, now).await?;
        op.activity(&card, kind, summary).await?;
        let (recipients, replay) = op.flush(self.observer).await?;
        storage.commit(tx, self.auth.authority()).await?;
        replay.committed(scope);
        self.auth.inbox_hints(scope, recipients).await;
        if !attachments.is_empty() {
            crate::jobs::record_committed_wake(now);
        }
        Ok(())
    }

    pub async fn create_comment_upload_intent(
        &self,
        files: &SpaceFiles,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        request: CommentUpload<'_>,
    ) -> Result<UploadIntent> {
        let operation = owner_key(request.target, request.idempotency_key)?;
        let adapter = Owner::new(self, caller, request.target, None);
        Ok(files
            .create_chat_upload_intent(
                self.file_caller(caller)?,
                scope,
                &adapter,
                &operation,
                request.upload,
            )
            .await?)
    }

    pub async fn cancel_comment_upload_intent(
        &self,
        files: &SpaceFiles,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        intent: Uuid,
    ) -> Result<()> {
        Ok(files
            .cancel_chat_upload_intent(self.file_caller(caller)?, scope, intent)
            .await?)
    }

    pub async fn promote_comment_attachment(
        &self,
        files: &SpaceFiles,
        caller: Caller<'_>,
        source: ChatSource,
        target: WorkspaceScope,
        request: Promotion<'_>,
    ) -> Result<crate::files::SpaceVersion> {
        Ok(files
            .promote_chat_file(
                self.file_caller(caller)?,
                &Owner::reader(self, caller),
                source,
                target,
                request,
            )
            .await?)
    }

    pub(crate) async fn promote_comment_attachment_relative(
        &self,
        files: &SpaceFiles,
        caller: Caller<'_>,
        source: ChatSource,
        target: crate::files::FileRequestScope,
        request: Promotion<'_>,
    ) -> Result<crate::files::SpaceVersion> {
        Ok(files
            .promote_chat_relative(
                match caller {
                    Caller::Managed(managed) => FileCaller::Managed(managed),
                    _ => self.file_caller(caller)?,
                },
                &Owner::reader(self, caller),
                source,
                target,
                request,
            )
            .await?)
    }

    pub async fn download_comment_attachment(
        &self,
        files: &SpaceFiles,
        caller: Caller<'_>,
        source: ChatSource,
        request: ChatDownload<'_>,
    ) -> Result<(DownloadTarget, std::time::Duration)> {
        Ok(files
            .download_chat_file(
                self.file_caller(caller)?,
                &Owner::reader(self, caller),
                source,
                request,
            )
            .await?)
    }

    async fn can_link(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
    ) -> Result<bool> {
        match self
            .resolve_actor(tx, scope, caller, WorkspaceAction::Read)
            .await
        {
            Ok(_) => Ok(true),
            Err(
                KanbanError::Authority(AuthorityError::Denied)
                | KanbanError::Credential(
                    crate::auth::AuthError::Unauthorized
                    | crate::auth::AuthError::Authority(AuthorityError::Denied),
                ),
            ) => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn file_caller<'a>(&'a self, caller: Caller<'a>) -> Result<FileCaller<'a>> {
        Ok(match caller {
            Caller::Managed(_) => return Err(crate::authority::AuthorityError::Denied.into()),
            Caller::Human(human) => FileCaller::Human(human),
            Caller::Session(session) => FileCaller::Session(self.auth, session),
            Caller::Delegated(bearer, surface) => FileCaller::Delegated(self.auth, bearer, surface),
            Caller::Agent(bearer) => FileCaller::Agent(self.auth, bearer),
        })
    }
}

pub(crate) async fn comment_link_rows(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card: Uuid,
) -> Result<Vec<CommentLink>> {
    comment_links(db, scope, card, None).await
}

pub(crate) async fn comment_links(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card: Uuid,
    comments: Option<&[Uuid]>,
) -> Result<Vec<CommentLink>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT l.comment_id,src.id AS from_card_id,
            dst.id AS target_card_id,dst.card_number AS target_card_number,dst.title AS target_card_title,
            dst.board_id AS target_board_id,dc.category AS target_category,dst.archived_at IS NOT NULL AS target_archived,l.source
        {VISIBLE_COMMENT_LINKS}
            AND (($4::uuid[] IS NULL AND (l.card_id = $3 OR l.target_card_id = $3))
                OR (l.card_id = $3 AND l.comment_id = ANY($4)))
        ORDER BY l.comment_id,l.target_card_id,l.source"
    )))
    .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(comments).fetch_all(db).await?)
}

const VISIBLE_COMMENT_LINKS: &str = "FROM card_comment_card_links l
    JOIN card_comments cc ON (cc.organization_id,cc.workspace_id,cc.card_id,cc.id)=(l.organization_id,l.workspace_id,l.card_id,l.comment_id)
    JOIN cards src ON (src.organization_id,src.workspace_id,src.id)=(l.organization_id,l.workspace_id,l.card_id)
    JOIN boards sb ON (sb.organization_id,sb.workspace_id,sb.id)=(src.organization_id,src.workspace_id,src.board_id)
    JOIN columns sc ON (sc.organization_id,sc.workspace_id,sc.board_id,sc.id)=(src.organization_id,src.workspace_id,src.board_id,src.column_id)
    JOIN cards dst ON (dst.organization_id,dst.workspace_id,dst.id)=(l.organization_id,l.workspace_id,l.target_card_id)
    JOIN boards db ON (db.organization_id,db.workspace_id,db.id)=(dst.organization_id,dst.workspace_id,dst.board_id)
    JOIN columns dc ON (dc.organization_id,dc.workspace_id,dc.board_id,dc.id)=(dst.organization_id,dst.workspace_id,dst.board_id,dst.column_id)
    WHERE (l.organization_id,l.workspace_id)=($1,$2) AND cc.deleted_at IS NULL
        AND sb.archived_at IS NULL AND sc.archived_at IS NULL AND db.archived_at IS NULL AND dc.archived_at IS NULL";

pub(crate) async fn comment_card_bytes(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card: Uuid,
    ids: &[Uuid],
) -> Result<std::collections::BTreeMap<Uuid, usize>> {
    if ids.is_empty() {
        return Ok(std::collections::BTreeMap::new());
    }
    let rows: Vec<(Uuid, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT comment_id,SUM(bytes) FROM (
            SELECT DISTINCT l.comment_id,dst.id,octet_length(to_json(dst.title)::text)+$5::integer AS bytes
            {VISIBLE_COMMENT_LINKS} AND l.card_id=$3 AND l.comment_id=ANY($4)
        ) AS cards GROUP BY comment_id"
    )))
    .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(ids)
    .bind(i32::try_from(crate::discussion::LINK_FIXED_BYTES).unwrap()).fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(|(id, size)| (id, usize::try_from(size).unwrap()))
        .collect())
}

/// Exclusive `(created_at, id)` position for comment pagination.
pub type CommentCursor = (OffsetDateTime, Uuid);

pub struct CommentPage {
    pub items: Vec<CommentPreview>,
    pub next_cursor: Option<CommentCursor>,
}

pub struct CommentPreview {
    pub comment: Comment,
    pub body_bytes: usize,
    pub body_truncated: bool,
    pub metadata_truncated: bool,
}

pub(crate) fn comment_page_limit(limit: i64) -> Result<u16> {
    u16::try_from(limit)
        .ok()
        .filter(|value| (1..=100).contains(value))
        .ok_or(KanbanError::Invalid("invalid comment page limit"))
}

#[derive(sqlx::FromRow)]
pub(crate) struct ProjectedComment {
    #[sqlx(flatten)]
    pub row: Comment,
    #[sqlx(flatten)]
    pub body: crate::discussion::ProjectedBody,
}

pub(crate) async fn comment_rows(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card: Uuid,
    after: Option<CommentCursor>,
    limit: i64,
) -> Result<Vec<ProjectedComment>> {
    let mention_bytes = crate::discussion::MENTION_BYTES_FLOOR;
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH heads AS MATERIALIZED (
            SELECT id,created_at,{mention_bytes} AS mention_bytes FROM card_comments
            WHERE (organization_id,workspace_id,card_id)=($1,$2,$3)
                AND ($4::timestamptz IS NULL OR (created_at,id)>($4,$5))
            ORDER BY created_at,id LIMIT $6
        ), sized AS (
            SELECT *,SUM(mention_bytes) OVER (ORDER BY created_at,id) AS mention_total FROM heads
        ) SELECT cc.id,cc.card_id,COALESCE(cc.author_account_id,am.account_id) AS author_account_id,
            cc.author_principal_id,COALESCE(cc.edited_by_account_id,em.account_id) AS edited_by_account_id,
            cc.edited_by_principal_id,cc.revision,
            CASE WHEN p.mention_total <= $7 THEN mentioned_account_ids ELSE '{{}}'::uuid[] END AS mentioned_account_ids,
            CASE WHEN p.mention_total <= $7 THEN mentioned_agent_ids ELSE '{{}}'::uuid[] END AS mentioned_agent_ids,
            cc.created_at,edited_at,deleted_at,''::text AS body,p.mention_bytes,
            CASE WHEN deleted_at IS NULL
                THEN substring(convert_to(substring(body for 8192), 'UTF8') for 8192) ELSE ''::bytea END AS body_prefix,
            CASE WHEN deleted_at IS NULL THEN octet_length(body) ELSE 0 END AS body_bytes
        FROM sized p JOIN card_comments cc ON (cc.organization_id,cc.workspace_id,cc.card_id,cc.id)=($1,$2,$3,p.id)
        {DISCUSSION_IDENTITIES}
        ORDER BY cc.created_at,cc.id"
    )))
    .bind(scope.organization_id).bind(scope.workspace_id).bind(card)
    .bind(after.map(|(time, _)| time)).bind(after.map(|(_, id)| id)).bind(limit)
    .bind(i64::try_from(crate::discussion::LIST_BYTES).unwrap())
    .fetch_all(db).await?)
}

/// The caller authorizes the Workspace and resolves the visible Card in this snapshot.
pub(crate) async fn comment_detail(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card: Uuid,
    comment: Uuid,
    expected: Option<i64>,
) -> Result<Comment> {
    let row: Comment = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT cc.id,cc.card_id,COALESCE(cc.author_account_id,am.account_id) AS author_account_id,
            cc.author_principal_id,COALESCE(cc.edited_by_account_id,em.account_id) AS edited_by_account_id,
            cc.edited_by_principal_id,cc.body,cc.revision,cc.mentioned_account_ids,cc.mentioned_agent_ids,
            cc.created_at,cc.edited_at,cc.deleted_at FROM card_comments cc {DISCUSSION_IDENTITIES}
        WHERE (cc.organization_id,cc.workspace_id,cc.card_id,cc.id) = ($1,$2,$3,$4) AND cc.deleted_at IS NULL"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(card)
    .bind(comment)
    .fetch_optional(db)
    .await?
    .ok_or(KanbanError::NotFound)?;
    if let Some(expected) = expected {
        if expected <= 0 {
            return Err(KanbanError::Invalid("expected_revision must be positive"));
        }
        if expected != row.revision {
            return Err(KanbanError::DetailRevision {
                current: row.revision,
            });
        }
    }
    Ok(row)
}

pub(crate) async fn attachment_rows(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card: Uuid,
    comment: Uuid,
    cutoff: Option<OffsetDateTime>,
) -> Result<Vec<CommentAttachmentInfo>> {
    Ok(sqlx::query_as("SELECT a.id,a.filename,a.size_bytes,a.content_type,a.created_at,
            a.deleted_at IS NULL AND ($5::timestamptz IS NULL OR a.created_at > $5) AS available
            FROM attachments a
            JOIN card_comments cc ON (cc.organization_id,cc.workspace_id,cc.id) = (a.organization_id,a.workspace_id,a.comment_id)
            WHERE (cc.organization_id,cc.workspace_id,cc.card_id,cc.id) = ($1,$2,$3,$4)
                AND cc.deleted_at IS NULL
            ORDER BY a.created_at,a.id")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(comment).bind(cutoff).fetch_all(db).await?)
}

pub(crate) fn comment_upload_prefix(card: Uuid) -> String {
    format!("card.comment:{card}:")
}

fn owner_key(target: CommentTarget, key: &str) -> Result<String> {
    if !(1..=255).contains(&key.len()) {
        return Err(KanbanError::Invalid("invalid idempotency key length"));
    }
    let bytes = serde_json::to_vec(&(target, key))
        .map_err(|_| KanbanError::Invalid("invalid comment target"))?;
    Ok(format!(
        "{}{}",
        comment_upload_prefix(target.card_id()),
        hex::encode(Sha256::digest(bytes))
    ))
}

fn validate_edit(edit: &CommentEdit<'_>) -> Result<()> {
    if edit.content.body.len() > 1024 * 1024
        || !crate::discussion::payload_fits(
            &edit.content.body,
            edit.content.mentioned_account_ids.len(),
            edit.content.mentioned_agent_ids.len(),
        )
        || edit.content.body.contains('\0')
        || (edit.content.body.trim().is_empty()
            && edit.attachments.is_empty()
            && matches!(edit.target, CommentTarget::Create { .. }))
    {
        return Err(KanbanError::Invalid("invalid comment body"));
    }
    if edit
        .attachments
        .iter()
        .any(|file| !crate::files::chat::valid_filename(&file.filename))
    {
        return Err(KanbanError::Invalid("invalid attachment filename"));
    }
    Ok(())
}

fn comment_request<'a>(
    scope: WorkspaceScope,
    actor: Actor,
    edit: &'a CommentEdit<'_>,
) -> Result<Idempotency<'a>> {
    Idempotency::new(
        scope,
        actor,
        "card.comment",
        edit.idempotency_key,
        &(edit.target, &edit.content, &edit.attachments),
    )
}

async fn replay_result(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card_id: Uuid,
    source: Uuid,
) -> Result<Committed> {
    let (id, revision) = sqlx::query_as(
        "SELECT (summary->>'comment_id')::uuid,(summary->>'comment_revision')::bigint
        FROM card_activity WHERE (organization_id,workspace_id,card_id,id) = ($1,$2,$3,$4)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(card_id)
    .bind(source)
    .fetch_one(db)
    .await?;
    Ok(committed(scope, id, revision, source, BTreeSet::new()))
}

fn committed(
    scope: WorkspaceScope,
    id: Uuid,
    revision: i64,
    source_id: Uuid,
    hint_recipients: BTreeSet<Uuid>,
) -> Committed {
    Committed {
        effective_loop_guard: None,
        id,
        revision,
        card: None,
        card_number: None,
        run_fence: None,
        gate_id: None,
        source_id,
        hint_recipients,
        next_wake_at: None,
        scope,
    }
}

struct Prepared {
    id: Uuid,
    revision: i64,
    is_create: bool,
    changed_body: bool,
    attachments_added: usize,
    new_humans: BTreeSet<Uuid>,
    new_agents: BTreeSet<Uuid>,
}

impl Operation<'_, '_> {
    async fn editable_comment(&mut self, card: Uuid, id: Uuid) -> Result<Comment> {
        let scope = self.scope;
        let row: Comment = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COMMENT_COLUMNS} FROM card_comments
            WHERE (organization_id,workspace_id,card_id,id) = ($1,$2,$3,$4)"
        )))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(card)
        .bind(id)
        .fetch_optional(&mut **self.tx)
        .await?
        .ok_or(KanbanError::NotFound)?;
        if !self.comment_editor_ids(&[id]).await?.contains(&id) {
            return Err(AuthorityError::Denied.into());
        }
        Ok(row)
    }

    // This ownership predicate is shared between the editor and batch attachment affordance.
    async fn comment_editor_ids(&mut self, ids: &[Uuid]) -> Result<BTreeSet<Uuid>> {
        let manager = if let Some(human) = self.actor.human {
            self.permits(human, WorkspaceAction::ManagePolicy).await?
        } else {
            false
        };
        let ids: Vec<_> = sqlx::query_scalar("SELECT cc.id FROM card_comments cc
            LEFT JOIN principals p ON (p.organization_id,p.workspace_id,p.id) =
                (cc.organization_id,cc.workspace_id,cc.author_principal_id)
            LEFT JOIN members m ON (m.organization_id,m.workspace_id,m.id) = (p.organization_id,p.workspace_id,p.member_id)
            WHERE (cc.organization_id,cc.workspace_id) = ($1,$2) AND cc.id = ANY($3)
            AND ($6 OR ($4::uuid IS NOT NULL AND (cc.author_account_id = $4 OR m.account_id = $4))
                    OR ($4 IS NULL AND cc.author_principal_id = $5))")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(ids)
            .bind(self.actor.human).bind(self.actor.principal).bind(manager).fetch_all(&mut **self.tx).await?;
        Ok(ids.into_iter().collect())
    }

    async fn check_comment_target(
        &mut self,
        card: &Card,
        target: CommentTarget,
    ) -> Result<Option<Comment>> {
        match target {
            CommentTarget::Create { card: expected } => {
                expected.check(card.revision)?;
                Ok(None)
            }
            CommentTarget::Edit { comment, .. } => {
                let row = self.editable_comment(card.id, comment.id).await?;
                if row.deleted_at.is_some() {
                    return Err(KanbanError::NotFound);
                }
                comment.check(row.revision)?;
                Ok(Some(row))
            }
        }
    }

    async fn store_comment(
        &mut self,
        card: &Card,
        prior: Option<Comment>,
        edit: &CommentEdit<'_>,
        can_link: bool,
    ) -> Result<Prepared> {
        let scope = self.scope;
        let content = &edit.content;
        let id = prior.as_ref().map_or_else(Uuid::new_v4, |row| row.id);
        let accounts: Vec<_> = content.mentioned_account_ids.iter().copied().collect();
        let agents: Vec<_> = content.mentioned_agent_ids.iter().copied().collect();
        let known_agents: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM agents
            WHERE (organization_id,workspace_id) = ($1,$2) AND id = ANY($3) AND removed_at IS NULL",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(&agents)
        .fetch_all(&mut **self.tx)
        .await?;
        if known_agents.len() != agents.len() {
            return Err(KanbanError::NotFound);
        }
        for account in &accounts {
            if !self.permits(*account, WorkspaceAction::Read).await? {
                return Err(KanbanError::NotFound);
            }
        }
        let revision = if prior.is_some() {
            sqlx::query_scalar("UPDATE card_comments SET body = $4, mentioned_account_ids = $5, mentioned_agent_ids = $6,
                edited_by_account_id = $7, edited_by_principal_id = $8, edited_at = clock_timestamp(), revision = revision + 1
                WHERE (organization_id,workspace_id,id) = ($1,$2,$3) RETURNING revision")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(&content.body).bind(accounts).bind(agents)
                .bind(self.actor.account).bind(self.actor.principal).fetch_one(&mut **self.tx).await?
        } else {
            sqlx::query_scalar("INSERT INTO card_comments (organization_id,workspace_id,card_id,id,body,mentioned_account_ids,mentioned_agent_ids,author_account_id,author_principal_id)
                VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING revision")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(card.id).bind(id).bind(&content.body).bind(accounts).bind(agents)
                .bind(self.actor.account).bind(self.actor.principal).fetch_one(&mut **self.tx).await?
        };
        if let Some(explicit) = &content.explicit {
            if !can_link
                && (!explicit.linked_card_ids.is_empty() || !explicit.card_numbers.is_empty())
            {
                return Err(KanbanError::NotFound);
            }
            let refs = explicit
                .linked_card_ids
                .iter()
                .copied()
                .map(CardReference::Id)
                .chain(
                    explicit
                        .card_numbers
                        .iter()
                        .copied()
                        .map(CardReference::Number),
                )
                .collect();
            self.replace_links(card.id, id, "explicit", refs).await?;
        }
        self.replace_links(
            card.id,
            id,
            "body_ref",
            if can_link {
                scan_card_references(&content.body, edit.link_scope)
            } else {
                BTreeSet::new()
            },
        )
        .await?;
        let within_limit: bool = sqlx::query_scalar("SELECT COUNT(DISTINCT target_card_id) <= $5
            FROM card_comment_card_links WHERE (organization_id,workspace_id,card_id,comment_id)=($1,$2,$3,$4)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(card.id).bind(id)
            .bind(crate::discussion::MAX_LINKED_CARDS).fetch_one(&mut **self.tx).await?;
        if !within_limit {
            return Err(KanbanError::Invalid("too many linked Cards"));
        }
        let mut new_humans = content.mentioned_account_ids.clone();
        let mut new_agents = content.mentioned_agent_ids.clone();
        if let Some(prior) = &prior {
            for id in &prior.mentioned_account_ids {
                new_humans.remove(id);
            }
            let removed = prior
                .mentioned_agent_ids
                .iter()
                .copied()
                .filter(|agent| !new_agents.remove(agent))
                .collect::<Vec<_>>();
            crate::dispatch::detach_comment_mentions(self.tx, scope, card.id, id, &removed).await?;
        }
        Ok(Prepared {
            id,
            revision,
            is_create: prior.is_none(),
            changed_body: prior
                .as_ref()
                .is_none_or(|prior| prior.body != content.body),
            attachments_added: edit.attachments.len(),
            new_humans,
            new_agents,
        })
    }

    async fn replace_links(
        &mut self,
        card: Uuid,
        comment: Uuid,
        source: &str,
        refs: BTreeSet<CardReference>,
    ) -> Result<()> {
        let scope = self.scope;
        let targets = super::resolve_discussion_cards(self.tx, scope, refs, source == "explicit")
            .await?
            .ok_or(KanbanError::NotFound)?;
        if targets.len() > usize::try_from(crate::discussion::MAX_LINKED_CARDS).unwrap() {
            return Err(KanbanError::Invalid("too many linked Cards"));
        }
        sqlx::query("DELETE FROM card_comment_card_links WHERE (organization_id,workspace_id,card_id,comment_id,source) = ($1,$2,$3,$4,$5)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(comment).bind(source).execute(&mut **self.tx).await?;
        sqlx::query("INSERT INTO card_comment_card_links (organization_id,workspace_id,card_id,comment_id,target_card_id,source)
            SELECT $1,$2,$3,$4,target,$5 FROM unnest($6::uuid[]) AS target")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(comment).bind(source).bind(targets)
            .execute(&mut **self.tx).await?;
        Ok(())
    }

    async fn project_comment(
        mut self,
        observer: Option<&dyn super::WorkflowObserver>,
        card: Card,
        prepared: Prepared,
    ) -> Result<(Committed, crate::events::ReplayEffects)> {
        let operation = if prepared.is_create {
            "commented"
        } else {
            "comment_updated"
        };
        let event_id = self.activity(&card, operation, json!({"comment_id": prepared.id,
            "comment_revision": prepared.revision, "body_changed": prepared.changed_body, "attachments_added": prepared.attachments_added})).await?;
        self.agent_mentions.extend(
            prepared
                .new_agents
                .into_iter()
                .map(|agent_id| AgentMention {
                    card_id: card.id,
                    comment_id: prepared.id,
                    comment_revision: prepared.revision,
                    agent_id,
                    event_id,
                }),
        );
        if prepared.is_create {
            self.followers(card.id, "card_commented", event_id, Some(prepared.id))
                .await?;
            if let Some(human) = self.actor.human {
                self.subscribe(card.id, human).await?;
            }
        }
        for recipient in prepared.new_humans {
            self.notices.push(NotificationInput {
                id: Uuid::new_v4(),
                scope: self.scope,
                recipient_account_id: recipient,
                category: NotificationCategory::Mention,
                reason: "card_comment_mention".into(),
                anchor_kind: "card".into(),
                anchor_id: card.id,
                source_kind: "card".into(),
                source_id: event_id,
                gate_id: None,
                message_id: None,
                comment_id: Some(prepared.id),
                title: None,
                body: None,
                created_at: None,
            });
        }
        let scope = self.scope;
        let source = self.source;
        let (hints, replay) = self.flush(observer).await?;
        let mut result = committed(scope, prepared.id, prepared.revision, source, hints);
        result.next_wake_at = replay.next_wake_at;
        Ok((result, replay))
    }
}

struct Owner<'a> {
    kanban: &'a Kanban<'a>,
    caller: Caller<'a>,
    mutation: Option<CommentTarget>,
    edit: Option<&'a CommentEdit<'a>>,
    pending: Mutex<Option<(Uuid, Card, Prepared)>>,
    result: Mutex<Option<(Committed, crate::events::ReplayEffects)>>,
}

impl<'a> Owner<'a> {
    fn new(
        kanban: &'a Kanban<'a>,
        caller: Caller<'a>,
        target: CommentTarget,
        edit: Option<&'a CommentEdit<'a>>,
    ) -> Self {
        Self {
            kanban,
            caller,
            mutation: Some(target),
            edit,
            pending: Mutex::new(None),
            result: Mutex::new(None),
        }
    }

    fn reader(kanban: &'a Kanban<'a>, caller: Caller<'a>) -> Self {
        Self {
            kanban,
            caller,
            mutation: None,
            edit: None,
            pending: Mutex::new(None),
            result: Mutex::new(None),
        }
    }

    async fn writer(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        file_actor: FileActor,
    ) -> crate::files::Result<Actor> {
        let actor = self
            .kanban
            .resolve_actor(tx, scope, self.caller, WorkspaceAction::Write)
            .await
            .map_err(file_error)?;
        if (actor.human, actor.agent()) != file_actor.ids() {
            return Err(AuthorityError::Denied.into());
        }
        Ok(actor)
    }
}

impl ChatOwner for Owner<'_> {
    fn account_locks<'a>(
        &'a self,
        db: &'a mut sqlx::PgConnection,
        scope: WorkspaceScope,
    ) -> FileFuture<'a, Vec<Uuid>> {
        Box::pin(async move {
            let Some(target) = self.mutation else {
                return Ok(Vec::new());
            };
            let targets = super::DispatchAccounts::direct(
                CardReference::Id(target.card_id()),
                self.edit
                    .iter()
                    .flat_map(|edit| edit.content.mentioned_agent_ids.iter().copied()),
            );
            Ok(targets.owners(db, scope).await?)
        })
    }

    fn check_attach<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
        _operation: &'a str,
    ) -> FileFuture<'a, usize> {
        Box::pin(async move {
            let target = self
                .mutation
                .ok_or(FileError::Invalid("missing comment target"))?;
            let actor = self.writer(tx, scope, actor).await?;
            let mut op = self.kanban.operation(tx, scope, actor);
            let card = op.card(target.card_id()).await.map_err(file_error)?;
            let Some(prior) = op
                .check_comment_target(&card, target)
                .await
                .map_err(file_error)?
            else {
                return Ok(0);
            };
            attachments::AttachmentOwner::Comment(prior.id)
                .count(op.tx, scope)
                .await
        })
    }

    fn attach<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
        _operation: &'a str,
        files: &'a [ChatFile],
    ) -> FileFuture<'a, ()> {
        Box::pin(async move {
            let edit = self
                .edit
                .ok_or(FileError::Invalid("missing comment mutation"))?;
            let actor = self.writer(tx, scope, actor).await?;
            let mut op = self.kanban.operation(tx, scope, actor);
            let card = op.card(edit.target.card_id()).await.map_err(file_error)?;
            let prior = op
                .check_comment_target(&card, edit.target)
                .await
                .map_err(file_error)?;
            let can_link = self
                .kanban
                .can_link(op.tx, scope, self.caller)
                .await
                .map_err(file_error)?;
            let prepared = op
                .store_comment(&card, prior, edit, can_link)
                .await
                .map_err(file_error)?;
            if files.len() != edit.attachments.len() {
                return Err(FileError::Invalid("unexpected comment attachment batch"));
            }
            for (file, input) in files.iter().zip(&edit.attachments) {
                attachments::AttachmentOwner::Comment(prepared.id)
                    .insert(op.tx, scope, file, &input.filename)
                    .await?;
            }
            comment_request(scope, actor, edit)
                .map_err(file_error)?
                .record(op.tx, op.source)
                .await
                .map_err(file_error)?;
            *self
                .pending
                .lock()
                .expect("owner pending mutex is not poisoned") = Some((op.source, card, prepared));
            Ok(())
        })
    }

    fn replay<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
    ) -> FileFuture<'a, bool> {
        Box::pin(async move {
            let Some(edit) = self.edit else {
                return Ok(false);
            };
            let actor = self.writer(tx, scope, actor).await?;
            let mut op = self.kanban.operation(tx, scope, actor);
            let card = op.card(edit.target.card_id()).await.map_err(file_error)?;
            let request = comment_request(scope, actor, edit).map_err(file_error)?;
            let Some(source) = request.replay(op.tx).await.map_err(file_error)? else {
                return Ok(false);
            };
            let result = replay_result(op.tx, scope, card.id, source)
                .await
                .map_err(file_error)?;
            *self
                .result
                .lock()
                .expect("owner result mutex is not poisoned") =
                Some((result, crate::events::ReplayEffects::default()));
            Ok(true)
        })
    }

    fn uses_workspace_replay(&self) -> bool {
        true
    }

    fn finish_with_replay<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
        replay_ttl: time::Duration,
    ) -> FileFuture<'a, ()> {
        Box::pin(async move {
            let (source, card, prepared) = self
                .pending
                .lock()
                .expect("owner pending mutex is not poisoned")
                .take()
                .ok_or(FileError::Invalid("missing comment projection"))?;
            let actor = self.writer(tx, scope, actor).await?;
            let mut op = self
                .kanban
                .operation(tx, scope, actor)
                .with_replay_ttl(replay_ttl);
            op.source = source;
            let result = op
                .project_comment(self.kanban.observer, card, prepared)
                .await
                .map_err(file_error)?;
            *self
                .result
                .lock()
                .expect("owner result mutex is not poisoned") = Some(result);
            Ok(())
        })
    }

    fn readable<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        _actor: FileActor,
        id: Uuid,
    ) -> FileFuture<'a, Option<ChatFile>> {
        Box::pin(async move {
            self.kanban
                .resolve_actor(tx, scope, self.caller, WorkspaceAction::Read)
                .await
                .map_err(file_error)?;
            attachments::read_comment(tx, scope, id).await
        })
    }
}

pub(crate) fn file_error(error: impl Into<KanbanError>) -> FileError {
    match error.into() {
        KanbanError::Authority(AuthorityError::IdempotencyConflict) => FileError::OperationConflict,
        KanbanError::Authority(error) => FileError::Authority(error),
        KanbanError::Credential(error) => FileError::Auth(error),
        KanbanError::File(error) => error,
        KanbanError::Database(error) => FileError::Database(error),
        KanbanError::Revision { current } => FileError::Revision { current },
        KanbanError::NotFound => FileError::NotFound,
        KanbanError::Invalid(message) => FileError::Invalid(message),
        _ => FileError::Invalid("comment projection failed"),
    }
}
