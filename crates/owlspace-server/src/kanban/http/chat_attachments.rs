//! HTTP adapter for Chat Files shared by Channels and Kanban.

use axum::{
    Extension, Json, Router,
    extract::Query,
    http::StatusCode,
    response::Response,
    routing::{get, post},
};
use owlspace_types::{
    discussion as dto,
    files::{SpaceFileDownload, SpaceFileVersion},
    kanban::ExpectedRevision,
};
use sqlx::{Postgres, Transaction};
use time::OffsetDateTime;
use url::Url;
use uuid::Uuid;

use crate::auth::{AuthError, AuthService, BearerSurface, extract::ApiQuery};
use crate::feed;
use crate::{
    authority::{HumanCaller, WorkspaceAction, WorkspaceAdmission},
    channels::{ChannelError, Channels, Command, Reader, http as channel_http},
    dispatch::ManagedToolCaller,
    files::{
        SpaceFiles,
        chat::{
            self, ChatDownload, ChatSource, Metadata, Promotion, managed_attachment_reader,
            managed_metadata, metadata, metadata_page, retention_cutoff,
        },
        store::DownloadTarget,
    },
    files::{
        download::{self, DownloadSigner},
        http::{Credential, Surface},
        version_dto,
    },
    kanban::{
        Caller, Kanban, KanbanError,
        http::{Context, required_id, snapshot, write::revision},
    },
};

type Result<T> = std::result::Result<T, KanbanError>;

pub(crate) fn routes(
    surface: Surface,
    files: Option<&SpaceFiles>,
    signer: &DownloadSigner,
) -> Router<AuthService> {
    let mut routes = Router::new().route("/attachments", get(workspace_list));
    if let Some(files) = files {
        routes = routes
            .route("/attachments/{id}", get(details).delete(remove))
            .route("/attachments/{id}/download", post(download))
            .route("/attachments/{id}/preview", post(preview))
            .route("/attachments/{id}/promote", post(promote))
            .layer(Extension(files.clone()))
            .layer(Extension(signer.clone()));
    }
    let workspace = Router::new().nest(
        crate::kanban::http::WORKSPACE,
        routes.layer(Extension(surface)),
    );
    match surface {
        Surface::Browser => workspace,
        Surface::Machine => Router::new().nest(surface.base(), workspace),
    }
}

#[derive(serde::Deserialize)]
pub(super) struct AttachmentQuery {
    limit: Option<u16>,
    cursor: Option<String>,
    owner_kind: Option<dto::AttachmentOwnerKind>,
}

async fn attachment_reader(
    ctx: &Context,
) -> Result<(Transaction<'_, Postgres>, Reader, WorkspaceAdmission)> {
    let result = match ctx.caller() {
        Caller::Session(session) => {
            let (tx, admission) = feed::read(&ctx.auth, session, ctx.scope).await?;
            (
                tx,
                Reader::human(session.account_id(), admission),
                admission,
            )
        }
        Caller::Delegated(bearer, surface) => {
            let mut tx = ctx.auth.begin_read().await?;
            let (account, admission, _) = ctx
                .auth
                .delegated_channel_reader(&mut tx, bearer, surface, ctx.scope)
                .await?;
            (tx, Reader::human(account, admission), admission)
        }
        Caller::Agent(bearer) => {
            let mut tx = ctx.auth.begin_read().await?;
            let agent = ctx
                .auth
                .agent_identity(&mut tx, bearer, ctx.scope, WorkspaceAction::Read)
                .await?;
            let admission = ctx
                .auth
                .authority()
                .authorizer()
                .workspace_admission(
                    &mut tx,
                    HumanCaller {
                        account_id: agent.owner_account_id,
                    },
                    ctx.scope,
                )
                .await?;
            (tx, Reader::agent(agent.agent_id), admission)
        }
        Caller::Human(_) | Caller::Managed(_) => return Err(AuthError::Unauthorized.into()),
    };
    Ok(result)
}

pub(super) async fn workspace_list(
    ctx: Context,
    files: Option<Extension<SpaceFiles>>,
    ApiQuery(query): ApiQuery<AttachmentQuery>,
) -> Result<Json<dto::AttachmentPage>> {
    let limit = feed::page_limit(query.limit)?;
    let (mut tx, reader, binding) = attachment_feed(&ctx, query.owner_kind).await?;
    let position: Option<(OffsetDateTime, Uuid)> = query
        .cursor
        .as_deref()
        .map(|cursor| ctx.feed.verify(&binding, cursor))
        .transpose()?;
    let cutoff = retention_cutoff(&ctx.auth, &mut tx, ctx.scope).await?;
    let mut rows = metadata_page(
        &mut tx,
        ctx.scope,
        cutoff,
        reader,
        position,
        query.owner_kind,
        limit + 1,
    )
    .await?;
    let next_cursor = if i64::try_from(rows.len()).unwrap_or(i64::MAX) > limit {
        rows.pop();
        rows.last()
            .map(|row| ctx.feed.sign(&binding, (row.created_at, row.id)))
            .transpose()?
    } else {
        None
    };
    let items = if files.is_some() && !reader.managed {
        attachment_dtos(&ctx, &mut tx, rows).await?
    } else {
        rows.into_iter()
            .map(|row| row.dto(false))
            .collect::<crate::files::Result<_>>()?
    };
    tx.commit().await?;
    Ok(Json(dto::AttachmentPage { items, next_cursor }))
}

async fn attachment_feed(
    ctx: &Context,
    kind: Option<dto::AttachmentOwnerKind>,
) -> Result<(Transaction<'_, Postgres>, Reader, Vec<u8>)> {
    if let Caller::Managed(caller) = ctx.caller() {
        let (tx, reader) = managed_attachment_reader(&ctx.auth, ctx.scope, caller).await?;
        let binding = serde_json::to_vec(&(
            ctx.scope.organization_id,
            ctx.scope.workspace_id,
            reader.id,
            caller.generation(),
            ("attachments", "managed", kind),
        ))
        .map_err(|_| AuthError::Internal)?;
        return Ok((tx, reader, binding));
    }
    let (tx, reader, admission) = attachment_reader(ctx).await?;
    let surface = match ctx.http_credential()? {
        Credential::Browser(_) => "browser",
        Credential::Bearer(_, BearerSurface::Machine) => "machine",
        Credential::Bearer(_, BearerSurface::Mcp) => "mcp",
    };
    let binding = feed::binding(
        ctx.scope,
        reader.id,
        admission,
        &("attachments", surface, reader.kind, kind),
    )?;
    Ok((tx, reader, binding))
}

async fn details(ctx: Context) -> Result<Response> {
    let id = required_id(ctx.path.id)?;
    let (mut tx, cursor) = ctx.read(WorkspaceAction::FileRead).await?;
    let meta = readable_metadata(&ctx, &mut tx, id).await?;
    let mut rows = attachment_dtos(&ctx, &mut tx, vec![meta]).await?;
    snapshot(tx, cursor, rows.pop().ok_or(AuthError::Internal)?).await
}

async fn remove(ctx: Context, Query(body): Query<ExpectedRevision>) -> Result<StatusCode> {
    let id = required_id(ctx.path.id)?;
    let mut tx = ctx.auth.begin_read().await?;
    ctx.file_caller()?
        .authorize(
            ctx.auth.authority(),
            &mut tx,
            ctx.scope,
            WorkspaceAction::Write,
        )
        .await?;
    let meta = metadata(&ctx.auth, &mut tx, ctx.scope, id).await?;
    tx.commit().await?;
    // Ownership is immutable; the selected domain operation rechecks live authority
    // and the owner's revision under the governing locks.
    match meta.owner()? {
        dto::AttachmentOwner::CardComment {
            card_id,
            comment_id,
            ..
        } => {
            Kanban::new(&ctx.auth)
                .delete_comment_attachment(
                    ctx.scope,
                    ctx.caller(),
                    card_id,
                    revision(comment_id, body.expected_revision),
                    id,
                )
                .await?;
        }
        dto::AttachmentOwner::ChannelMessage {
            channel_id,
            message_id,
            ..
        } => {
            let committed = Channels::new(&ctx.auth)
                .apply(
                    ctx.scope,
                    channel_http::caller(ctx.http_credential()?),
                    channel_id,
                    Command::DeleteAttachment {
                        message_id,
                        attachment_id: id,
                        expected_revision: body.expected_revision,
                    },
                )
                .await
                .map_err(channel_error)?;
            committed.hint(&ctx.feed.jobs, &ctx.auth).await;
        }
    }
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
        .file_caller()?
        .authorize(
            ctx.auth.authority(),
            &mut tx,
            ctx.scope,
            WorkspaceAction::FileRead,
        )
        .await?;
    let meta = readable_metadata(ctx, &mut tx, id).await?;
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
    ctx.auth
        .state
        .limiter
        .check("file_download", account, 120)?;
    let disposition = download::attachment(&meta.filename);
    let now = OffsetDateTime::now_utc();
    let source = ChatSource {
        scope: ctx.scope,
        attachment_id: id,
    };
    let request = ChatDownload {
        ttl: download::DOWNLOAD_TTL,
        content_disposition: &disposition,
        preview_app_origin: preview,
    };
    let (target, ttl) = match meta.owner()? {
        dto::AttachmentOwner::CardComment { .. } => {
            Kanban::new(&ctx.auth)
                .download_comment_attachment(files, ctx.caller(), source, request)
                .await?
        }
        dto::AttachmentOwner::ChannelMessage { .. } => Channels::new(&ctx.auth)
            .download_message_attachment(
                files,
                channel_http::caller(ctx.http_credential()?),
                source,
                request,
            )
            .await
            .map_err(channel_error)?,
    };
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
    let mut tx = ctx.read(WorkspaceAction::FileRead).await?.0;
    let owner = readable_metadata(&ctx, &mut tx, source.attachment_id)
        .await?
        .owner()?;
    tx.commit().await?;
    let target = crate::files::FileRequestScope {
        delivery_id: body.delivery_id,
        ..ctx.scope.into()
    }
    .target(body.target_scope, body.target_workspace_id)?;
    let request = Promotion {
        uri: &body.path,
        expected_revision: body.expected_revision,
        operation_id: &body.operation_id,
    };
    let version = match owner {
        dto::AttachmentOwner::CardComment { .. } => {
            Kanban::new(&ctx.auth)
                .promote_comment_attachment_relative(&files, ctx.caller(), source, target, request)
                .await?
        }
        dto::AttachmentOwner::ChannelMessage { channel_id, .. } => {
            let version = Channels::new(&ctx.auth)
                .promote_message_attachment_relative(
                    &files,
                    channel_http::caller(ctx.http_credential()?),
                    source,
                    target,
                    request,
                )
                .await
                .map_err(channel_error)?;
            if target.scope == owlspace_types::files::SpaceFileScope::Workspace {
                channel_http::hint(&ctx.feed, &ctx.auth, ctx.scope, channel_id).await;
            }
            version
        }
    };
    Ok(Json(version_dto(version)))
}

fn app_origin(auth: &AuthService) -> Result<Url> {
    Ok(Url::parse(&auth.state.origin).map_err(|_| AuthError::Internal)?)
}

async fn attachment_dtos(
    ctx: &Context,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    rows: Vec<Metadata>,
) -> Result<Vec<dto::Attachment>> {
    let comments: Vec<_> = rows
        .iter()
        .filter(|row| row.available)
        .filter_map(|row| row.comment_id)
        .collect();
    let messages: Vec<_> = rows
        .iter()
        .filter(|row| row.available)
        .filter_map(|row| row.message_id)
        .collect();
    let comment_ids = Kanban::new(&ctx.auth)
        .deletable_comments(tx, ctx.scope, ctx.caller(), &comments)
        .await?;
    let message_ids = Channels::new(&ctx.auth)
        .deletable_messages(
            tx,
            ctx.scope,
            channel_http::caller(ctx.http_credential()?),
            &messages,
        )
        .await
        .map_err(channel_error)?;
    rows.into_iter()
        .map(|row| {
            let can_delete = row.available
                && (row.comment_id.is_some_and(|id| comment_ids.contains(&id))
                    || row.message_id.is_some_and(|id| message_ids.contains(&id)));
            row.dto(can_delete).map_err(KanbanError::from)
        })
        .collect()
}

async fn readable_metadata(
    ctx: &Context,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: Uuid,
) -> Result<Metadata> {
    Ok(chat::readable_metadata(
        &ctx.auth,
        tx,
        ChatSource {
            scope: ctx.scope,
            attachment_id: id,
        },
        ctx.http_credential().ok().map(channel_http::caller),
    )
    .await?)
}

pub(crate) async fn mcp_managed_attachment(
    auth: &AuthService,
    caller: &ManagedToolCaller,
    source: ChatSource,
) -> Result<Metadata> {
    let (mut tx, reader) = managed_attachment_reader(auth, source.scope, caller).await?;
    let row = managed_metadata(auth, &mut tx, reader, source).await?;
    tx.commit().await?;
    Ok(row)
}

pub(crate) async fn mcp_managed_download(
    auth: &AuthService,
    files: &SpaceFiles,
    caller: &ManagedToolCaller,
    source: ChatSource,
) -> Result<(DownloadTarget, std::time::Duration, String)> {
    let (mut tx, reader) = managed_attachment_reader(auth, source.scope, caller).await?;
    let metadata = managed_metadata(auth, &mut tx, reader, source).await?;
    auth.state.limiter.check("file_download", reader.id, 120)?;
    let file = chat::live_payload(&mut tx, source).await?;
    let disposition = download::attachment(&metadata.filename);
    let (target, ttl) = files
        .download_authorized_chat_file(
            tx,
            source,
            file,
            ChatDownload {
                ttl: download::DOWNLOAD_TTL,
                content_disposition: &disposition,
                preview_app_origin: None,
            },
        )
        .await?;
    Ok((target, ttl, disposition))
}

pub(crate) async fn mcp_attachment(
    auth: &AuthService,
    file_caller: crate::files::FileCaller<'_>,
    channel_caller: crate::channels::Caller<'_>,
    source: ChatSource,
    download: bool,
) -> Result<Metadata> {
    let mut tx = auth.begin_read().await?;
    let (account, _) = file_caller
        .authorize(
            auth.authority(),
            &mut tx,
            source.scope,
            WorkspaceAction::FileRead,
        )
        .await?;
    let row = chat::readable_mcp_metadata(auth, &mut tx, source, channel_caller).await?;
    tx.commit().await?;
    if download {
        auth.state.limiter.check("file_download", account, 120)?;
    }
    Ok(row)
}

fn channel_error(error: ChannelError) -> KanbanError {
    match error {
        ChannelError::Authority(error) => error.into(),
        ChannelError::Credential(error) => error.into(),
        ChannelError::File(error) => error.into(),
        ChannelError::Database(error) => error.into(),
        ChannelError::Invalid(message) => KanbanError::Invalid(message),
        ChannelError::NotFound => KanbanError::NotFound,
        ChannelError::Revision { current } => KanbanError::Revision { current },
        ChannelError::DetailRevision { current } => KanbanError::DetailRevision { current },
        ChannelError::ThreadEpoch { current } => {
            crate::files::FileError::ChatThreadEpoch { current }.into()
        }
    }
}
