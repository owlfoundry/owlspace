use std::io;

use axum::{
    Extension, Json, Router,
    body::Body,
    extract::DefaultBodyLimit,
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{delete, get, post, put},
};
use futures_util::TryStreamExt as _;
use owlspace_types::{
    discussion::{Attachment, AttachmentOwner},
    files::SpaceFileUploadIntent,
};

use super::{
    AuthService, Context, Result, WorkspaceAction, dto, extract::ApiJson, feed, idempotency_key,
    required,
};
use crate::{
    auth::files::upload_intent_dto,
    channels::{MessageTarget, MessageUpload},
    files::{SpaceFiles, Upload, store::ObjectStore},
};

pub(super) fn routes(files: &SpaceFiles) -> Router<AuthService> {
    let mut routes = Router::new()
        .route(
            "/channels/{channel}/messages/upload-intents",
            post(create_upload),
        )
        .route(
            "/channels/{channel}/messages/upload-intents/{intent}",
            delete(cancel),
        )
        .route(
            "/channels/{channel}/messages/{message}/attachments",
            get(list),
        );
    if matches!(files.object_store(), ObjectStore::Local(_)) {
        routes = routes.route(
            "/channels/{channel}/messages/upload-intents/{intent}/content",
            put(stage).layer(DefaultBodyLimit::disable()),
        );
    }
    routes
}

async fn create_upload(
    ctx: Context,
    Extension(files): Extension<SpaceFiles>,
    headers: HeaderMap,
    ApiJson(body): ApiJson<dto::CreateMessageUpload>,
) -> Result<(StatusCode, Json<SpaceFileUploadIntent>)> {
    let channel_id = ctx.channel()?;
    let target = match body.target {
        dto::MessageUploadTarget::Append {
            expected_thread_epoch,
        } => MessageTarget::Append {
            expected_thread_epoch,
        },
        dto::MessageUploadTarget::Edit {
            message_id,
            expected_revision,
        } => MessageTarget::Edit {
            message_id,
            expected_revision,
        },
    };
    let service = ctx.service();
    let key = idempotency_key(&headers);
    if key.is_err() {
        service
            .require_attachment_writer(ctx.scope, ctx.caller())
            .await?;
    }
    let intent = service
        .create_message_upload_intent(
            &files,
            ctx.scope,
            ctx.caller(),
            MessageUpload {
                channel_id,
                target,
                idempotency_key: key?,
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
        Json(upload_intent_dto(intent, |id| {
            format!(
                "{}/organizations/{}/workspaces/{}/channels/{channel_id}/messages/upload-intents/{id}/content",
                ctx.credential.surface().base(),
                ctx.path.org,
                ctx.path.workspace,
            )
        })?),
    ))
}

async fn stage(
    ctx: Context,
    Extension(files): Extension<SpaceFiles>,
    body: Body,
) -> Result<StatusCode> {
    let channel = ctx.channel()?;
    ctx.service()
        .stage_message_upload(
            &files,
            ctx.scope,
            ctx.caller(),
            channel,
            required(ctx.path.intent)?,
            body.into_data_stream().map_err(io::Error::other),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel(ctx: Context, Extension(files): Extension<SpaceFiles>) -> Result<StatusCode> {
    let channel = ctx.channel()?;
    ctx.service()
        .cancel_message_upload_intent(
            &files,
            ctx.scope,
            ctx.caller(),
            channel,
            required(ctx.path.intent)?,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list(ctx: Context) -> Result<Response> {
    let channel_id = ctx.channel()?;
    let message_id = required(ctx.path.message)?;
    let (mut tx, cursor) = ctx.read(WorkspaceAction::FileRead).await?;
    let (message_revision, rows) = ctx
        .service()
        .snapshot_attachments(&mut tx, ctx.scope, ctx.caller(), channel_id, message_id)
        .await?;
    let owner_can_delete = ctx
        .service()
        .deletable_messages(&mut tx, ctx.scope, ctx.caller(), &[message_id])
        .await?
        .contains(&message_id);
    let attachments = rows
        .into_iter()
        .map(|row| {
            Ok(Attachment {
                id: row.id,
                filename: row.filename,
                size_bytes: row.size_bytes,
                content_type: row.content_type,
                created_at: feed::timestamp(row.created_at)?,
                available: row.available,
                can_delete: row.available && owner_can_delete,
                owner: AttachmentOwner::ChannelMessage {
                    channel_id,
                    message_id,
                    message_revision,
                },
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(feed::snapshot(tx, cursor, attachments).await?)
}
