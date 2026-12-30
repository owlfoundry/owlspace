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
use owlspace_types::{
    discussion::{Attachment, AttachmentOwner},
    files::SpaceFileUploadIntent,
};
use url::Url;

use super::{
    Context, Result, Uuid, WorkspaceAction, dto, idempotency_key,
    read::resolve_card,
    required_id, snapshot,
    write::{revision, revision_dto},
};
use crate::{
    auth::{AuthError, AuthService},
    files::http as file_http,
    files::{SpaceFiles, Upload, UploadOwner, chat::retention_cutoff, store::ObjectStore},
    kanban::projection::timestamp,
    kanban::{
        self, CommentAttachment, CommentContent, CommentEdit, CommentLinks, CommentTarget,
        CommentUpload, Kanban, KanbanError, links::CardLinkScope,
    },
};

pub(super) fn routes(files: &SpaceFiles) -> Router<AuthService> {
    let mut routes = Router::new()
        .route("/cards/{card}/comments/upload-intents", post(create_upload))
        .route(
            "/cards/{card}/comments/upload-intents/{intent}",
            delete(cancel_upload),
        )
        .route("/cards/{card}/comments/{comment}/attachments", get(list));
    if matches!(files.object_store(), ObjectStore::Local(_)) {
        routes = routes.route(
            "/cards/{card}/comments/upload-intents/{intent}/content",
            put(upload_content).layer(DefaultBodyLimit::disable()),
        );
    }
    routes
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
                    base_path: ctx.auth.state.base_path.trim_end_matches('/'),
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
    Ok((
        StatusCode::CREATED,
        Json(file_http::upload_intent_dto(intent, |id| {
            format!(
                "{}/organizations/{}/workspaces/{}/cards/{card}/comments/upload-intents/{id}/content",
                ctx.surface().base(),
                ctx.path.org,
                ctx.path.workspace,
            )
        })?),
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
            ctx.file_caller()?,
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
            ctx.file_caller()?,
            ctx.scope,
            required_id(ctx.path.intent)?,
            &kanban::comment_upload_prefix(card),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// Share the owner visibility and availability rules with individual metadata reads.
async fn list(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::FileRead).await?;
    let card = resolve_card(&mut tx, ctx.scope, ctx.card_ref()?).await?;
    let comment = required_id(ctx.path.comment)?;
    let comment_revision = sqlx::query_scalar("SELECT revision FROM card_comments WHERE (organization_id,workspace_id,card_id,id)=($1,$2,$3,$4) AND deleted_at IS NULL")
        .bind(ctx.scope.organization_id).bind(ctx.scope.workspace_id).bind(card).bind(comment)
        .fetch_optional(&mut *tx).await?.ok_or(KanbanError::NotFound)?;
    let cutoff = retention_cutoff(&ctx.auth, &mut tx, ctx.scope).await?;
    let owner_can_delete = Kanban::new(&ctx.auth)
        .deletable_comments(&mut tx, ctx.scope, ctx.caller(), &[comment])
        .await?
        .contains(&comment);
    let files = kanban::attachment_rows(&mut tx, ctx.scope, card, comment, cutoff)
        .await?
        .into_iter()
        .map(|file| {
            Ok(Attachment {
                id: file.id,
                filename: file.filename,
                size_bytes: file.size_bytes,
                content_type: file.content_type,
                created_at: timestamp(file.created_at)?,
                available: file.available,
                can_delete: file.available && owner_can_delete,
                owner: AttachmentOwner::CardComment {
                    card_id: card,
                    comment_id: comment,
                    comment_revision,
                },
            })
        })
        .collect::<Result<Vec<_>>>()?;
    snapshot(tx, cursor, files).await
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
    Ok(Url::parse(&auth.state.origin).map_err(|_| AuthError::Internal)?)
}
