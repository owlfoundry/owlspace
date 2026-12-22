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
use owlspace_types::files::{SpaceFileDownload, SpaceFileUploadIntent, SpaceFileVersion};
use sqlx::{AssertSqlSafe, PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use url::Url;

use super::{
    Context, DownloadSigner, Result, Uuid, WorkspaceAction, WorkspaceScope, dto, idempotency_key,
    read::{resolve_card, timestamp},
    required_id, snapshot,
    write::{revision, revision_dto},
};
use crate::{
    auth::{
        AuthError, AuthService, BearerSurface, Caller, channels as channel_http, extract::ApiQuery,
        feed, files as file_http,
    },
    authority::{HumanCaller, WorkspaceAdmission},
    channels::{ChannelError, Channels, Command, Reader},
    dispatch::ManagedToolCaller,
    files::{
        SpaceFiles, Upload, UploadOwner,
        chat::{ChatDownload, ChatFile, ChatSource, Promotion},
        store::{DownloadTarget, ObjectStore},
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
                    base_path: ctx.auth.base_path.trim_end_matches('/'),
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
    let cutoff = cutoff(&ctx.auth, &mut tx, ctx.scope).await?;
    let predicate = attachment_visibility("$6", "$7", 10);
    let mut rows: Vec<Metadata> = sqlx::query_as(AssertSqlSafe(format!(
        concat!(
            attachment_metadata!(),
            " AND ($4::timestamptz IS NULL OR (a.created_at, a.id) < ($4, $5))
          AND ($8::boolean IS NULL OR (a.comment_id IS NOT NULL) = $8)
          AND (a.message_id IS NULL OR {predicate})
          ORDER BY a.created_at DESC, a.id DESC LIMIT $9"
        ),
        predicate = predicate
    )))
    .bind(ctx.scope.organization_id)
    .bind(ctx.scope.workspace_id)
    .bind(cutoff)
    .bind(position.map(|(created, _)| created))
    .bind(position.map(|(_, id)| id))
    .bind(reader.id)
    .bind(reader.kind)
    .bind(
        query
            .owner_kind
            .map(|kind| matches!(kind, dto::AttachmentOwnerKind::CardComment)),
    )
    .bind(limit + 1)
    .bind(reader.managed)
    .bind(reader.discussion.map(|(anchor, _)| anchor))
    .bind(reader.discussion.map(|(_, epoch)| epoch))
    .fetch_all(&mut *tx)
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
            .collect::<Result<_>>()?
    };
    tx.commit().await?;
    Ok(Json(dto::AttachmentPage { items, next_cursor }))
}

// Attachments inherit their discussion's visibility. For a claim-bound read, the
// attachment's owning DM message must also belong to the live thread epoch.
fn attachment_visibility(id: &str, kind: &str, first: u32) -> String {
    let scope = Reader::scoped_sql("ch", id, kind, first);
    format!(
        "({scope} AND (NOT ${first}::bool OR ch.kind <> 'dm' OR m.thread_epoch=ch.thread_epoch))"
    )
}

async fn managed_attachment_reader<'a>(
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
        super::Credential::Browser(_) => "browser",
        super::Credential::Bearer(_, BearerSurface::Machine) => "machine",
        super::Credential::Bearer(_, BearerSurface::Mcp) => "mcp",
    };
    let binding = feed::binding(
        ctx.scope,
        reader.id,
        admission,
        &("attachments", surface, reader.kind, kind),
    )?;
    Ok((tx, reader, binding))
}

async fn list(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::FileRead).await?;
    let card = resolve_card(&mut tx, ctx.scope, ctx.card_ref()?).await?;
    let comment = required_id(ctx.path.comment)?;
    let comment_revision = sqlx::query_scalar("SELECT revision FROM card_comments WHERE (organization_id,workspace_id,card_id,id)=($1,$2,$3,$4) AND deleted_at IS NULL")
        .bind(ctx.scope.organization_id).bind(ctx.scope.workspace_id).bind(card).bind(comment)
        .fetch_optional(&mut *tx).await?.ok_or(KanbanError::NotFound)?;
    let cutoff = cutoff(&ctx.auth, &mut tx, ctx.scope).await?;
    let owner_can_delete = Kanban::new(&ctx.auth)
        .deletable_comments(&mut tx, ctx.scope, ctx.caller(), &[comment])
        .await?
        .contains(&comment);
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
                can_delete: file.available && owner_can_delete,
                owner: dto::AttachmentOwner::CardComment {
                    card_id: card,
                    comment_id: comment,
                    comment_revision,
                },
            })
        })
        .collect::<Result<Vec<_>>>()?;
    snapshot(tx, cursor, files).await
}

async fn details(ctx: Context) -> Result<Response> {
    let id = required_id(ctx.path.id)?;
    let (mut tx, cursor) = ctx.read(WorkspaceAction::FileRead).await?;
    let meta = readable_metadata(&ctx, &mut tx, id).await?;
    let mut rows = attachment_dtos(&ctx, &mut tx, vec![meta]).await?;
    snapshot(tx, cursor, rows.pop().ok_or(AuthError::Internal)?).await
}

async fn remove(ctx: Context, Query(body): Query<dto::ExpectedRevision>) -> Result<StatusCode> {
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
    ctx.auth.limiter.check("file_download", account, 120)?;
    let disposition = file_http::attachment(&meta.filename);
    let now = OffsetDateTime::now_utc();
    let source = ChatSource {
        scope: ctx.scope,
        attachment_id: id,
    };
    let request = ChatDownload {
        ttl: file_http::DOWNLOAD_TTL,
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
    Ok(kanban::attachments::retention_cutoff(auth, tx, scope).await?)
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
            row.dto(can_delete)
        })
        .collect()
}

#[derive(sqlx::FromRow)]
pub(crate) struct Metadata {
    id: Uuid,
    card_id: Option<Uuid>,
    comment_id: Option<Uuid>,
    channel_id: Option<Uuid>,
    message_id: Option<Uuid>,
    owner_revision: i64,
    pub(crate) filename: String,
    size_bytes: i64,
    content_type: String,
    created_at: OffsetDateTime,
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

    fn dto(self, can_delete: bool) -> Result<dto::Attachment> {
        let owner = self.owner()?;
        Ok(dto::Attachment {
            id: self.id,
            filename: self.filename,
            size_bytes: self.size_bytes,
            content_type: self.content_type,
            created_at: timestamp(self.created_at)?,
            available: self.available,
            can_delete,
            owner,
        })
    }
}

async fn readable_metadata(
    ctx: &Context,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: Uuid,
) -> Result<Metadata> {
    let row = metadata(&ctx.auth, tx, ctx.scope, id).await?;
    if let Some(channel) = row.channel_id {
        Channels::new(&ctx.auth)
            .readable_channel(
                tx,
                ctx.scope,
                channel_http::caller(ctx.http_credential()?),
                channel,
            )
            .await
            .map_err(channel_error)?;
    }
    Ok(row)
}

pub(crate) async fn mcp_managed_attachment(
    auth: &AuthService,
    caller: &ManagedToolCaller,
    source: ChatSource,
) -> Result<Metadata> {
    let (mut tx, reader) = managed_attachment_reader(auth, source.scope, caller).await?;
    let row = managed_attachment_metadata(auth, &mut tx, reader, source).await?;
    tx.commit().await?;
    Ok(row)
}

async fn managed_attachment_metadata(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    reader: Reader,
    source: ChatSource,
) -> Result<Metadata> {
    let cutoff = cutoff(auth, tx, source.scope).await?;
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
    .ok_or(KanbanError::NotFound)
}

pub(crate) async fn mcp_managed_download(
    auth: &AuthService,
    files: &SpaceFiles,
    caller: &ManagedToolCaller,
    source: ChatSource,
) -> Result<(DownloadTarget, std::time::Duration, String)> {
    let (mut tx, reader) = managed_attachment_reader(auth, source.scope, caller).await?;
    let metadata = managed_attachment_metadata(auth, &mut tx, reader, source).await?;
    auth.limiter.check("file_download", reader.id, 120)?;
    let file: ChatFile = sqlx::query_as(
        "SELECT id AS attachment_id,storage_key,size_bytes,sha256,content_type,created_at,true AS visible
         FROM attachments WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND deleted_at IS NULL",
    ).bind(source.scope.organization_id).bind(source.scope.workspace_id).bind(source.attachment_id)
     .fetch_optional(&mut *tx).await?.ok_or(KanbanError::NotFound)?;
    let disposition = file_http::attachment(&metadata.filename);
    let (target, ttl) = files
        .download_authorized_chat_file(
            tx,
            source,
            file,
            ChatDownload {
                ttl: file_http::DOWNLOAD_TTL,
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
    let row = metadata(auth, &mut tx, source.scope, source.attachment_id).await?;
    if let Some(channel) = row.channel_id {
        Channels::new(auth)
            .mcp_channel(&mut tx, source.scope, channel_caller, channel)
            .await
            .map_err(channel_error)?;
    }
    if !row.available {
        return Err(KanbanError::NotFound);
    }
    tx.commit().await?;
    if download {
        auth.limiter.check("file_download", account, 120)?;
    }
    Ok(row)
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
    sqlx::query_as(concat!(attachment_metadata!(), " AND a.id = $4"))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(cutoff)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(KanbanError::NotFound)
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
