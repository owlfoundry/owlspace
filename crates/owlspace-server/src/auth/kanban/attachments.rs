use std::io;

use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Query},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{delete, get, post, put},
};
use futures_util::TryStreamExt as _;
use owlspace_types::files::{
    SpaceFileDownload, SpaceFileUploadIntent, SpaceFileUploadTarget, SpaceFileVersion,
};
use sqlx::PgConnection;
use time::OffsetDateTime;
use url::Url;

use super::{
    Context, DownloadSigner, Result, Uuid, WorkspaceAction, WorkspaceScope, dto, idempotency_key,
    read::{resolve_card, timestamp},
    required_id, snapshot,
    write::{revision, revision_dto},
};
use crate::{
    auth::{AuthError, AuthService, files as file_http},
    files::{
        SpaceFiles, Upload, UploadOwner,
        chat::{ChatDownload, ChatSource, Promotion},
        store::{ObjectStore, UploadTarget},
    },
    kanban::{
        self, CommentAttachment, CommentContent, CommentEdit, CommentLinks, CommentTarget,
        CommentUpload, Kanban, KanbanError, links::CardLinkScope,
    },
};

pub(super) fn routes(files: &SpaceFiles, signer: &DownloadSigner) -> Router<AuthService> {
    let mut routes = Router::new()
        .route("/cards/{card}/comments/upload-intents", post(create_upload))
        .route(
            "/cards/{card}/comments/upload-intents/{intent}",
            delete(cancel_upload),
        )
        .route("/cards/{card}/comments/{comment}/attachments", get(list))
        .route("/attachments/{id}", get(details).delete(remove))
        .route("/attachments/{id}/download", post(download))
        .route("/attachments/{id}/preview", post(preview))
        .route("/attachments/{id}/promote", post(promote));
    if matches!(files.object_store(), ObjectStore::Local(_)) {
        routes = routes.route(
            "/cards/{card}/comments/upload-intents/{intent}/content",
            put(upload_content).layer(DefaultBodyLimit::disable()),
        );
    }
    routes.layer(Extension(signer.clone()))
}

pub(super) async fn create_comment(
    ctx: Context,
    files: Option<Extension<SpaceFiles>>,
    headers: HeaderMap,
    Json(body): Json<dto::WriteComment>,
) -> Result<(StatusCode, Json<dto::ResourceRevision>)> {
    Ok((
        StatusCode::CREATED,
        write_comment(&ctx, files.as_deref(), &headers, body).await?,
    ))
}

pub(super) async fn edit_comment(
    ctx: Context,
    files: Option<Extension<SpaceFiles>>,
    headers: HeaderMap,
    Json(body): Json<dto::WriteComment>,
) -> Result<Json<dto::ResourceRevision>> {
    write_comment(&ctx, files.as_deref(), &headers, body).await
}

async fn write_comment(
    ctx: &Context,
    files: Option<&SpaceFiles>,
    headers: &HeaderMap,
    mut body: dto::WriteComment,
) -> Result<Json<dto::ResourceRevision>> {
    let card = ctx.resolve(ctx.card_ref()?, WorkspaceAction::Write).await?;
    let target = comment_target(card, ctx.path.comment, body.expected_revision);
    let explicit = if body.card_ids.is_some() || body.card_numbers.is_some() {
        Some(CommentLinks {
            linked_card_ids: body.card_ids.unwrap_or_default(),
            card_numbers: body.card_numbers.unwrap_or_default(),
        })
    } else {
        None
    };
    let attachments = body
        .upload_intent_ids
        .into_iter()
        .map(|intent_id| CommentAttachment {
            intent_id,
            filename: body
                .filenames
                .remove(&intent_id)
                .unwrap_or_else(|| "attachment".into()),
        })
        .collect();
    if !body.filenames.is_empty() {
        return Err(KanbanError::Invalid(
            "filename requires a matching upload intent ID",
        ));
    }
    let origin = app_origin(&ctx.auth)?;
    let (org, workspace) = (
        ctx.scope.organization_id.to_string(),
        ctx.scope.workspace_id.to_string(),
    );
    let org = (!ctx.auth.authority().authorizer().single_organization()).then_some(org.as_str());
    let committed = Kanban::new(&ctx.auth)
        .write_comment(
            files,
            ctx.scope,
            ctx.caller(),
            CommentEdit {
                target,
                idempotency_key: idempotency_key(headers)?,
                content: CommentContent {
                    body: body.body,
                    mentioned_account_ids: body.mentioned_account_ids.into_iter().collect(),
                    mentioned_agent_ids: body.mentioned_agent_ids.into_iter().collect(),
                    explicit,
                },
                link_scope: CardLinkScope {
                    origin: &origin,
                    organization: org,
                    workspace: &workspace,
                },
                attachments,
            },
        )
        .await?;
    committed.hint(&ctx.feed.jobs).await;
    Ok(revision_dto(&committed))
}

pub(super) async fn delete_comment(
    ctx: Context,
    Query(body): Query<dto::ExpectedRevision>,
) -> Result<StatusCode> {
    let card = ctx.resolve(ctx.card_ref()?, WorkspaceAction::Write).await?;
    let comment = revision(required_id(ctx.path.comment)?, body.expected_revision);
    Kanban::new(&ctx.auth)
        .soft_delete_comment(ctx.scope, ctx.caller(), card, comment)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn create_upload(
    ctx: Context,
    Extension(files): Extension<SpaceFiles>,
    headers: HeaderMap,
    Json(body): Json<dto::CreateCommentUpload>,
) -> Result<(StatusCode, Json<SpaceFileUploadIntent>)> {
    let card = ctx.resolve(ctx.card_ref()?, WorkspaceAction::Write).await?;
    let intent = Kanban::new(&ctx.auth)
        .create_comment_upload_intent(
            &files,
            ctx.scope,
            ctx.caller(),
            CommentUpload {
                target: comment_target(card, body.comment_id, body.expected_revision),
                idempotency_key: idempotency_key(&headers)?,
                upload: Upload {
                    operation_id: &body.operation_id,
                    content_type: &body.content_type,
                    size_bytes: body.declared_size_bytes,
                    sha256: &body.sha256,
                },
            },
        )
        .await?;
    let upload = match intent.target {
        UploadTarget::Local => SpaceFileUploadTarget::Local {
            url: format!(
                "{}/organizations/{}/workspaces/{}/cards/{card}/comments/upload-intents/{}/content",
                ctx.credential.surface().base(),
                ctx.path.org,
                ctx.path.workspace,
                intent.intent_id
            ),
        },
        UploadTarget::S3 {
            url,
            content_length,
            checksum_sha256,
        } => SpaceFileUploadTarget::S3 {
            url: url.to_string(),
            content_length,
            checksum_sha256,
        },
    };
    Ok((
        StatusCode::CREATED,
        Json(SpaceFileUploadIntent {
            intent_id: intent.intent_id,
            expires_at: timestamp(intent.expires_at)?,
            upload,
        }),
    ))
}

async fn upload_content(
    ctx: Context,
    Extension(files): Extension<SpaceFiles>,
    body: Body,
) -> Result<StatusCode> {
    let card = ctx.resolve(ctx.card_ref()?, WorkspaceAction::Write).await?;
    let owner = kanban::comment_upload_prefix(card);
    files
        .stage_upload(
            ctx.file_caller(),
            ctx.scope,
            required_id(ctx.path.intent)?,
            Some(UploadOwner::Chat {
                operation_prefix: &owner,
            }),
            body.into_data_stream().map_err(io::Error::other),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel_upload(
    ctx: Context,
    Extension(files): Extension<SpaceFiles>,
) -> Result<StatusCode> {
    let card = ctx.resolve(ctx.card_ref()?, WorkspaceAction::Write).await?;
    files
        .cancel_chat_upload_for_owner(
            ctx.file_caller(),
            ctx.scope,
            required_id(ctx.path.intent)?,
            &kanban::comment_upload_prefix(card),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::FileRead).await?;
    let card = resolve_card(&mut tx, ctx.scope, ctx.card_ref()?).await?;
    let comment = required_id(ctx.path.comment)?;
    let comment_revision = sqlx::query_scalar("SELECT revision FROM card_comments WHERE (organization_id,workspace_id,card_id,id)=($1,$2,$3,$4) AND deleted_at IS NULL")
        .bind(ctx.scope.organization_id).bind(ctx.scope.workspace_id).bind(card).bind(comment)
        .fetch_optional(&mut *tx).await?.ok_or(KanbanError::NotFound)?;
    let cutoff = cutoff(&ctx.auth, &mut tx, ctx.scope).await?;
    let files = kanban::attachment_rows(&mut tx, ctx.scope, card, comment, cutoff)
        .await?
        .into_iter()
        .map(|file| {
            Ok(dto::Attachment {
                id: file.id,
                filename: file.filename,
                size_bytes: file.size_bytes,
                content_type: file.content_type,
                created_at: timestamp(file.created_at)?,
                available: file.available,
                comment_revision,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    snapshot(tx, cursor, files).await
}

async fn details(ctx: Context) -> Result<Response> {
    let id = required_id(ctx.path.id)?;
    let (mut tx, cursor) = ctx.read(WorkspaceAction::FileRead).await?;
    let meta = metadata(&ctx.auth, &mut tx, ctx.scope, id).await?;
    snapshot(tx, cursor, meta.dto(id)?).await
}

async fn remove(ctx: Context, Query(body): Query<dto::ExpectedRevision>) -> Result<StatusCode> {
    let id = required_id(ctx.path.id)?;
    let mut tx = ctx.auth.begin_read().await?;
    ctx.file_caller()
        .authorize(
            ctx.auth.authority(),
            &mut tx,
            ctx.scope,
            WorkspaceAction::Write,
        )
        .await?;
    let meta = metadata(&ctx.auth, &mut tx, ctx.scope, id).await?;
    tx.commit().await?;
    // The attachment-to-comment association is immutable. The final transaction rechecks
    // current visibility, comment ownership and its revision under the Workspace lock.
    Kanban::new(&ctx.auth)
        .delete_comment_attachment(
            ctx.scope,
            ctx.caller(),
            meta.card_id,
            revision(meta.comment_id, body.expected_revision),
            id,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn download(
    ctx: Context,
    Extension(files): Extension<SpaceFiles>,
    Extension(signer): Extension<DownloadSigner>,
) -> Result<Json<SpaceFileDownload>> {
    download_url(&ctx, &files, &signer, None).await
}

async fn preview(
    ctx: Context,
    Extension(files): Extension<SpaceFiles>,
    Extension(signer): Extension<DownloadSigner>,
) -> Result<Json<SpaceFileDownload>> {
    download_url(&ctx, &files, &signer, Some(&app_origin(&ctx.auth)?)).await
}

async fn download_url(
    ctx: &Context,
    files: &SpaceFiles,
    signer: &DownloadSigner,
    preview: Option<&Url>,
) -> Result<Json<SpaceFileDownload>> {
    let id = required_id(ctx.path.id)?;
    let mut tx = ctx.auth.begin_read().await?;
    let (account, _) = ctx
        .file_caller()
        .authorize(
            ctx.auth.authority(),
            &mut tx,
            ctx.scope,
            WorkspaceAction::FileRead,
        )
        .await?;
    let meta = metadata(&ctx.auth, &mut tx, ctx.scope, id).await?;
    if !meta.available {
        return Err(KanbanError::NotFound);
    }
    if let Some(origin) = preview
        && !files
            .object_store()
            .supports_preview(origin, &meta.content_type)
    {
        return Err(KanbanError::Invalid("attachment cannot be previewed"));
    }
    tx.commit().await?;
    ctx.auth.limiter.check("file_download", account, 120)?;
    let disposition = file_http::attachment(&meta.filename);
    let now = OffsetDateTime::now_utc();
    let (target, ttl) = Kanban::new(&ctx.auth)
        .download_comment_attachment(
            files,
            ctx.caller(),
            ChatSource {
                scope: ctx.scope,
                attachment_id: id,
            },
            ChatDownload {
                ttl: file_http::DOWNLOAD_TTL,
                content_disposition: &disposition,
                preview_app_origin: preview,
            },
        )
        .await?;
    Ok(Json(signer.response(
        target,
        ctx.scope,
        id,
        disposition,
        now,
        ttl,
    )?))
}

async fn promote(
    ctx: Context,
    Extension(files): Extension<SpaceFiles>,
    Json(body): Json<dto::PromoteAttachment>,
) -> Result<Json<SpaceFileVersion>> {
    let source = ChatSource {
        scope: ctx.scope,
        attachment_id: required_id(ctx.path.id)?,
    };
    let version = Kanban::new(&ctx.auth)
        .promote_comment_attachment_relative(
            &files,
            ctx.caller(),
            source,
            Promotion {
                uri: &body.path,
                expected_revision: body.expected_revision,
                operation_id: &body.operation_id,
            },
        )
        .await?;
    Ok(Json(file_http::version_dto(version)))
}

const fn comment_target(card_id: Uuid, comment: Option<Uuid>, expected: i64) -> CommentTarget {
    match comment {
        Some(comment) => CommentTarget::Edit {
            card_id,
            comment: revision(comment, expected),
        },
        None => CommentTarget::Create {
            card: revision(card_id, expected),
        },
    }
}

fn app_origin(auth: &AuthService) -> Result<Url> {
    Ok(Url::parse(&auth.origin).map_err(|_| AuthError::Internal)?)
}

async fn cutoff(
    auth: &AuthService,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    scope: WorkspaceScope,
) -> Result<Option<OffsetDateTime>> {
    let retention = auth
        .authority()
        .file_limits(tx, scope.organization_id)
        .await?
        .chat_retention;
    Ok(retention.map(|ttl| OffsetDateTime::now_utc() - ttl))
}

#[derive(sqlx::FromRow)]
struct Metadata {
    card_id: Uuid,
    comment_id: Uuid,
    comment_revision: i64,
    filename: String,
    size_bytes: i64,
    content_type: String,
    created_at: OffsetDateTime,
    available: bool,
}

impl Metadata {
    fn dto(self, id: Uuid) -> Result<dto::Attachment> {
        Ok(dto::Attachment {
            id,
            filename: self.filename,
            size_bytes: self.size_bytes,
            content_type: self.content_type,
            created_at: timestamp(self.created_at)?,
            available: self.available,
            comment_revision: self.comment_revision,
        })
    }
}

async fn metadata(
    auth: &AuthService,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    scope: WorkspaceScope,
    id: Uuid,
) -> Result<Metadata> {
    let cutoff = cutoff(auth, tx, scope).await?;
    metadata_row(tx, scope, id, cutoff).await
}

async fn metadata_row(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Uuid,
    cutoff: Option<OffsetDateTime>,
) -> Result<Metadata> {
    sqlx::query_as("SELECT cc.card_id,a.comment_id,cc.revision AS comment_revision,a.filename,a.size_bytes,a.content_type,a.created_at,
            (a.deleted_at IS NULL AND cc.deleted_at IS NULL AND ($4::timestamptz IS NULL OR a.created_at > $4)) AS available
        FROM attachments a
        JOIN card_comments cc ON (cc.organization_id,cc.workspace_id,cc.id)=(a.organization_id,a.workspace_id,a.comment_id)
        JOIN cards c ON (c.organization_id,c.workspace_id,c.id)=(cc.organization_id,cc.workspace_id,cc.card_id)
        JOIN boards b ON (b.organization_id,b.workspace_id,b.id)=(c.organization_id,c.workspace_id,c.board_id)
        JOIN columns col ON (col.organization_id,col.workspace_id,col.board_id,col.id)=(c.organization_id,c.workspace_id,c.board_id,c.column_id)
        WHERE (a.organization_id,a.workspace_id,a.id)=($1,$2,$3) AND c.archived_at IS NULL AND b.archived_at IS NULL AND col.archived_at IS NULL")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(cutoff).fetch_optional(db).await?.ok_or(KanbanError::NotFound)
}
