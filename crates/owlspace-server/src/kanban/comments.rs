#![allow(clippy::missing_errors_doc)]

use std::{collections::BTreeSet, sync::Mutex};

use serde::Serialize;
use serde_json::json;
use sha2::{Digest as _, Sha256};
use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    authority::{AuthorityError, WorkspaceAction, WorkspaceScope},
    files::{
        FileActor, FileCaller, FileError, FileFuture, SpaceFiles, Upload, UploadIntent,
        chat::{ChatDownload, ChatFile, ChatOwner, ChatSource, Promotion},
        gc,
        intents::{self, Pool},
        store::DownloadTarget,
    },
    inbox::{NotificationCategory, NotificationInput},
};

use super::{
    Actor, Caller, Card, Committed, Kanban, KanbanError, Operation, Result, Revision, attachments,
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

#[derive(Debug, Serialize)]
pub struct CommentAttachment {
    pub intent_id: Uuid,
    pub filename: String,
}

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
pub struct CommentAttachmentInfo {
    pub id: Uuid,
    pub filename: String,
    pub size_bytes: i64,
    pub content_type: String,
    pub created_at: OffsetDateTime,
    pub available: bool,
}

#[derive(Debug, sqlx::FromRow)]
pub struct CommentLink {
    pub comment_id: Uuid,
    pub from_card_id: Uuid,
    pub from_card_number: i64,
    pub from_card_title: String,
    pub target_card_id: Uuid,
    pub target_card_number: i64,
    pub target_card_title: String,
    pub target_board_id: Uuid,
    pub target_category: super::Category,
    pub source: String,
}

#[derive(Debug, Clone, Copy)]
pub struct AgentMention {
    pub card_id: Uuid,
    pub comment_id: Uuid,
    pub agent_id: Uuid,
    pub event_id: Uuid,
}

const COMMENT_COLUMNS: &str = "id,card_id,author_account_id,author_principal_id,edited_by_account_id,edited_by_principal_id,body,revision,
    mentioned_account_ids,mentioned_agent_ids,created_at,edited_at,deleted_at";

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
        let operation = owner_key(edit.target, edit.idempotency_key)?;
        let adapter = Owner::new(self, caller, edit.target, Some(&edit));
        if !edit.attachments.is_empty() {
            let ids: Vec<_> = edit.attachments.iter().map(|file| file.intent_id).collect();
            let files = files.ok_or(KanbanError::Invalid("Chat Files are unavailable"))?;
            files
                .publish_chat_uploads(self.file_caller(caller), scope, &adapter, &operation, &ids)
                .await?;
            return adapter
                .result
                .into_inner()
                .map_err(|_| KanbanError::Invalid("comment publication failed"))?
                .ok_or(KanbanError::Invalid("missing comment publication result"));
        }
        let mut tx = self.auth.begin().await?;
        let actor = self
            .authorize_mutation(&mut tx, scope, caller, None)
            .await?;
        let mut op = self.operation(&mut tx, scope, actor);
        let card = op.card(edit.target.card_id()).await?;
        let request = comment_request(scope, actor, &edit)?;
        if let Some(id) = request.replay(op.tx).await? {
            return replay_result(op.tx, scope, card.id, id).await;
        }
        let previous = op.check_comment_target(&card, edit.target).await?;
        let can_link = self.can_link(op.tx, scope, caller).await?;
        let prepared = op.store_comment(&card, previous, &edit, can_link).await?;
        request.record(op.tx, op.source).await?;
        let committed = op.project_comment(self.observer, card, prepared).await?;
        tx.commit().await?;
        Ok(committed)
    }

    pub async fn list_comments(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        card: Uuid,
    ) -> Result<Vec<Comment>> {
        let mut tx = self.auth.begin_read().await?;
        let actor = self
            .resolve_actor(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        self.operation(&mut tx, scope, actor).card(card).await?;
        comment_rows(&mut tx, scope, card).await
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
        let actor = self
            .authorize_write(&mut tx, scope, caller, None, false)
            .await?;
        let mut op = self.operation(&mut tx, scope, actor);
        let card = op.card(card_id).await?;
        let row = op.editable_comment(card_id, comment.id).await?;
        if row.deleted_at.is_some() {
            return Ok(());
        }
        let attachments: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM attachments
            WHERE (organization_id,workspace_id,comment_id) = ($1,$2,$3) AND deleted_at IS NULL AND ($4::uuid IS NULL OR id = $4)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(comment.id).bind(attachment)
            .fetch_all(&mut **op.tx).await?;
        if attachment.is_some() && attachments.is_empty() {
            return Ok(());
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
        if !attachments.is_empty() {
            intents::usage(op.tx, scope).await?;
            let mut files = attachments::tombstone(op.tx, scope, &attachments, now).await?;
            intents::adjust(
                op.tx,
                scope,
                Pool::ChatFiles,
                -files.iter().map(|file| file.size_bytes).sum::<i64>(),
                0,
            )
            .await?;
            files.sort_unstable_by(|a, b| a.storage_key.cmp(&b.storage_key));
            for file in files {
                gc::enqueue(op.tx, scope, &file.storage_key, now).await?;
            }
        }
        op.activity(&card, kind, summary).await?;
        op.flush(self.observer).await?;
        tx.commit().await?;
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
                self.file_caller(caller),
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
            .cancel_chat_upload_intent(self.file_caller(caller), scope, intent)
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
                self.file_caller(caller),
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
        request: Promotion<'_>,
    ) -> Result<crate::files::SpaceVersion> {
        Ok(files
            .promote_chat_relative(
                self.file_caller(caller),
                &Owner::reader(self, caller),
                source,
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
                self.file_caller(caller),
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

    fn file_caller<'a>(&'a self, caller: Caller<'a>) -> FileCaller<'a> {
        match caller {
            Caller::Human(human) => FileCaller::Human(human),
            Caller::Session(session) => FileCaller::Session(self.auth, session),
            Caller::Pat(bearer) => {
                FileCaller::Pat(self.auth, bearer, crate::auth::PatRequestSurface::Machine)
            }
            Caller::Agent(bearer) => FileCaller::Agent(self.auth, bearer),
        }
    }
}

pub(crate) async fn comment_link_rows(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card: Uuid,
) -> Result<Vec<CommentLink>> {
    Ok(sqlx::query_as("WITH visible AS (
            SELECT c.id,c.card_number,c.title,c.board_id,col.category FROM cards c
            JOIN boards b ON (b.organization_id,b.workspace_id,b.id) = (c.organization_id,c.workspace_id,c.board_id)
            JOIN columns col ON (col.organization_id,col.workspace_id,col.board_id,col.id) = (c.organization_id,c.workspace_id,c.board_id,c.column_id)
            WHERE (c.organization_id,c.workspace_id) = ($1,$2) AND c.archived_at IS NULL AND b.archived_at IS NULL AND col.archived_at IS NULL
        ) SELECT l.comment_id,src.id AS from_card_id,src.card_number AS from_card_number,src.title AS from_card_title,
            dst.id AS target_card_id,dst.card_number AS target_card_number,dst.title AS target_card_title,
            dst.board_id AS target_board_id,dst.category AS target_category,l.source
        FROM card_comment_card_links l
        JOIN card_comments cc ON (cc.organization_id,cc.workspace_id,cc.id) = (l.organization_id,l.workspace_id,l.comment_id)
        JOIN visible src ON src.id = l.card_id JOIN visible dst ON dst.id = l.target_card_id
        WHERE (l.organization_id,l.workspace_id) = ($1,$2) AND (l.card_id = $3 OR l.target_card_id = $3)
          AND cc.deleted_at IS NULL ORDER BY l.comment_id,l.target_card_id,l.source")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(card).fetch_all(db).await?)
}

pub(crate) async fn comment_rows(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card: Uuid,
) -> Result<Vec<Comment>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COMMENT_COLUMNS} FROM card_comments
            WHERE (organization_id,workspace_id,card_id) = ($1,$2,$3) ORDER BY created_at,id"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(card)
    .fetch_all(db)
    .await?)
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
    if edit.content.body.len() > 256 * 1024
        || edit.content.body.contains('\0')
        || (edit.content.body.trim().is_empty()
            && edit.attachments.is_empty()
            && matches!(edit.target, CommentTarget::Create { .. }))
    {
        return Err(KanbanError::Invalid("invalid comment body"));
    }
    if edit.attachments.iter().any(|file| {
        file.filename.trim().is_empty()
            || file.filename.len() > 255
            || file.filename.chars().any(char::is_control)
    }) {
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
        id,
        revision,
        card: None,
        card_number: None,
        run_fence: None,
        gate_id: None,
        source_id,
        hint_recipients,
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
        let same_actor = match (self.actor.human, row.author_account_id, row.author_principal_id) {
            (Some(human), Some(author), _) => human == author,
            (None, _, principal) => self.actor.principal == principal,
            (Some(human), _, Some(principal)) => sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM principals p
                JOIN members m ON (m.organization_id,m.workspace_id,m.id) = (p.organization_id,p.workspace_id,p.member_id)
                WHERE (p.organization_id,p.workspace_id,p.id,m.account_id) = ($1,$2,$3,$4))")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(principal).bind(human).fetch_one(&mut **self.tx).await?,
            _ => false,
        };
        if !same_actor {
            let Some(human) = self.actor.human else {
                return Err(AuthorityError::Denied.into());
            };
            if !self.permits(human, WorkspaceAction::ManagePolicy).await? {
                return Err(AuthorityError::Denied.into());
            }
        }
        Ok(row)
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
        let mut new_humans = content.mentioned_account_ids.clone();
        let mut new_agents = content.mentioned_agent_ids.clone();
        if let Some(prior) = &prior {
            for id in &prior.mentioned_account_ids {
                new_humans.remove(id);
            }
            for id in &prior.mentioned_agent_ids {
                new_agents.remove(id);
            }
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
        let mut ids = Vec::new();
        let mut numbers = Vec::new();
        for reference in refs {
            match reference {
                CardReference::Id(id) => ids.push(id),
                CardReference::Number(number) => numbers.push(number),
            }
        }
        sqlx::query("DELETE FROM card_comment_card_links WHERE (organization_id,workspace_id,card_id,comment_id,source) = ($1,$2,$3,$4,$5)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(comment).bind(source).execute(&mut **self.tx).await?;
        let targets: Vec<(Uuid, i64)> = sqlx::query_as("SELECT c.id,c.card_number FROM cards c
            JOIN boards b ON (b.organization_id,b.workspace_id,b.id) = (c.organization_id,c.workspace_id,c.board_id)
            JOIN columns col ON (col.organization_id,col.workspace_id,col.board_id,col.id) = (c.organization_id,c.workspace_id,c.board_id,c.column_id)
            WHERE (c.organization_id,c.workspace_id) = ($1,$2) AND (c.id = ANY($3) OR c.card_number = ANY($4))
            AND c.archived_at IS NULL AND b.archived_at IS NULL AND col.archived_at IS NULL")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(&ids).bind(&numbers).fetch_all(&mut **self.tx).await?;
        if source == "explicit"
            && (ids.iter().any(|id| !targets.iter().any(|row| row.0 == *id))
                || numbers
                    .iter()
                    .any(|num| !targets.iter().any(|row| row.1 == *num)))
        {
            return Err(KanbanError::NotFound);
        }
        let targets: Vec<_> = targets.into_iter().map(|row| row.0).collect();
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
    ) -> Result<Committed> {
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
                    agent_id,
                    event_id,
                }),
        );
        if prepared.is_create {
            self.followers(card.id, "card_commented", event_id).await?;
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
                title: None,
                body: None,
                created_at: None,
            });
        }
        let scope = self.scope;
        let source = self.source;
        let hints = self.flush(observer).await?;
        Ok(committed(
            scope,
            prepared.id,
            prepared.revision,
            source,
            hints,
        ))
    }
}

struct Owner<'a> {
    kanban: &'a Kanban<'a>,
    caller: Caller<'a>,
    mutation: Option<CommentTarget>,
    edit: Option<&'a CommentEdit<'a>>,
    pending: Mutex<Option<(Uuid, Card, Prepared)>>,
    result: Mutex<Option<Committed>>,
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
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM attachments
                WHERE (organization_id,workspace_id,comment_id) = ($1,$2,$3) AND deleted_at IS NULL")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(prior.id).fetch_one(&mut **op.tx).await?;
            Ok(usize::try_from(count).unwrap_or(usize::MAX))
        })
    }

    fn live<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
        _actor: FileActor,
    ) -> FileFuture<'a, Vec<ChatFile>> {
        Box::pin(attachments::live(db, scope, None))
    }

    fn tombstone<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
        ids: &'a [Uuid],
        at: OffsetDateTime,
    ) -> FileFuture<'a, ()> {
        Box::pin(async move {
            attachments::tombstone(db, scope, ids, at).await?;
            Ok(())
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
                sqlx::query("INSERT INTO attachments (organization_id,workspace_id,id,comment_id,storage_key,size_bytes,sha256,content_type,filename,created_at)
                    VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(file.attachment_id).bind(prepared.id)
                    .bind(&file.storage_key).bind(file.size_bytes).bind(&file.sha256).bind(&file.content_type).bind(&input.filename)
                    .bind(file.created_at).execute(&mut **op.tx).await?;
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
                .expect("owner result mutex is not poisoned") = Some(result);
            Ok(true)
        })
    }

    fn finish<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
    ) -> FileFuture<'a, ()> {
        Box::pin(async move {
            let (source, card, prepared) = self
                .pending
                .lock()
                .expect("owner pending mutex is not poisoned")
                .take()
                .ok_or(FileError::Invalid("missing comment projection"))?;
            let actor = self.writer(tx, scope, actor).await?;
            let mut op = self.kanban.operation(tx, scope, actor);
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
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
        _actor: FileActor,
        id: Uuid,
    ) -> FileFuture<'a, Option<ChatFile>> {
        Box::pin(async move {
            Ok(attachments::live(db, scope, Some(id))
                .await?
                .into_iter()
                .find(|file| file.visible))
        })
    }
}

fn file_error(error: KanbanError) -> FileError {
    match error {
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
