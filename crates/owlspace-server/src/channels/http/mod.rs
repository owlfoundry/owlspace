//! Channel and Agent DM HTTP adapters. Domain services own the authorization fences.

use axum::{
    Extension, Json, Router,
    extract::{FromRequestParts, Path},
    http::{HeaderMap, StatusCode, request::Parts},
    response::{IntoResponse, Response},
    routing::{get, patch, post, put},
};
use owlspace_types::channels as dto;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::auth::{AuthError, AuthService};
use crate::{
    authority::{AuthorityError, WorkspaceAction, WorkspaceAdmission, WorkspaceScope},
    channels::{Caller, ChannelError, Channels, Command, Committed, PostingReader},
    feed::{self, Feed},
    files::{
        SpaceFiles,
        http::{Credential, Surface},
    },
};

mod attachments;
use crate::auth::extract;
pub(crate) mod read;
pub(crate) mod write;

const WORKSPACE: &str = "/organizations/{org}/workspaces/{workspace}";

type Result<T> = std::result::Result<T, ChannelError>;

pub(crate) fn routes(surface: Surface, files: Option<&SpaceFiles>) -> Router<AuthService> {
    let mut routes = Router::new()
        .route("/channels", get(read::list))
        .route("/channels/{channel}", get(read::channel))
        .route("/channels/{channel}/reset-thread", post(write::reset))
        .route(
            "/channels/{channel}/loop-guard/resume",
            post(write::resume_guard),
        )
        .route(
            "/channels/{channel}/messages",
            get(read::history)
                .post(write::append)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .route(
            "/channels/{channel}/messages/{message}",
            get(read::message)
                .patch(write::edit)
                .delete(write::remove)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        );
    routes = routes
        .route(
            "/channels",
            post(write::create).layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .route(
            "/channels/{channel}",
            patch(write::update).layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .route(
            "/channels/{channel}/members/{kind}/{id}",
            put(write::put_member).delete(write::remove_member),
        )
        .route("/channels/{channel}/read-cursor", put(write::mark_read))
        .route("/agent-dms/{agent}", put(write::open_dm))
        .route("/human-dms/{account}", put(write::open_human_dm));
    if matches!(surface, Surface::Browser) {
        routes = routes
            .route(
                "/channel-creation-policy",
                get(read::policies).patch(write::policies),
            )
            .route(
                "/channels/{channel}/dm-visibility",
                put(write::set_dm_visibility),
            );
    }
    if matches!(surface, Surface::Machine) {
        routes = routes.route(
            "/agent-dms/by-account/{account}/messages",
            post(write::send_dm_to_member).layer(crate::auth::http::CONTENT_JSON_LIMIT),
        );
    }
    if let Some(files) = files {
        routes = routes
            .merge(attachments::routes(files))
            .layer(Extension(files.clone()));
    }
    let workspace = Router::new().nest(WORKSPACE, routes.layer(Extension(surface)));
    match surface {
        Surface::Browser => workspace,
        Surface::Machine => Router::new().nest(surface.base(), workspace),
    }
}

#[derive(serde::Deserialize)]
struct RoutePath {
    org: Uuid,
    workspace: Uuid,
    channel: Option<Uuid>,
    message: Option<Uuid>,
    agent: Option<Uuid>,
    account: Option<Uuid>,
    intent: Option<Uuid>,
    kind: Option<dto::ChannelMemberKind>,
    id: Option<Uuid>,
}

struct Context {
    auth: AuthService,
    credential: Credential,
    path: RoutePath,
    scope: WorkspaceScope,
    feed: Feed,
}

impl FromRequestParts<AuthService> for Context {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        auth: &AuthService,
    ) -> std::result::Result<Self, Response> {
        let credential = Credential::from_request_parts(parts, auth)
            .await
            .map_err(IntoResponse::into_response)?;
        let Path(path) = Path::<RoutePath>::from_request_parts(parts, auth)
            .await
            .map_err(IntoResponse::into_response)?;
        let scope = WorkspaceScope {
            organization_id: path.org,
            workspace_id: path.workspace,
        };
        let feed = parts
            .extensions
            .get::<Feed>()
            .cloned()
            .ok_or_else(|| AuthError::Internal.into_response())?;
        Ok(Self {
            auth: auth.clone(),
            credential,
            path,
            scope,
            feed,
        })
    }
}

impl Context {
    fn caller(&self) -> Caller<'_> {
        caller(&self.credential)
    }

    fn service(&self) -> Channels<'_> {
        Channels::new(&self.auth)
    }

    fn channel(&self) -> Result<Uuid> {
        required(self.path.channel)
    }

    async fn read(
        &self,
        action: WorkspaceAction,
    ) -> Result<(Transaction<'_, Postgres>, Option<String>)> {
        let (tx, cursor, _) = self.read_with_admission(action).await?;
        Ok((tx, cursor))
    }

    async fn read_posting(
        &self,
    ) -> Result<(Transaction<'_, Postgres>, Option<String>, PostingReader)> {
        let (mut tx, cursor, admission) = self.read_with_admission(WorkspaceAction::Read).await?;
        let caller = self
            .service()
            .posting_reader(&mut tx, self.scope, self.caller(), admission)
            .await?;
        Ok((tx, cursor, caller))
    }

    async fn read_with_admission(
        &self,
        action: WorkspaceAction,
    ) -> Result<(
        Transaction<'_, Postgres>,
        Option<String>,
        Option<WorkspaceAdmission>,
    )> {
        if let Credential::Browser(session) = &self.credential {
            let (mut tx, admission) =
                feed::read_action(&self.auth, session, self.scope, action).await?;
            let cursor = self
                .feed
                .snapshot_cursor(&mut tx, self.scope, session.account_id(), admission, None)
                .await?;
            Ok((tx, Some(cursor), Some(admission)))
        } else {
            Ok((self.auth.begin_read().await?, None, None))
        }
    }

    async fn apply(&self, command: Command) -> Result<Committed> {
        let committed = self
            .service()
            .apply(self.scope, self.caller(), self.channel()?, command)
            .await?;
        committed.hint(&self.feed.jobs, &self.auth).await;
        Ok(committed)
    }

    async fn hint(&self, channel: Uuid) {
        hint(&self.feed, &self.auth, self.scope, channel).await;
    }
}

pub(crate) async fn hint(feed: &Feed, auth: &AuthService, scope: WorkspaceScope, channel: Uuid) {
    if let Err(error) = feed
        .jobs
        .push_channel_hints(auth, scope, channel, &[])
        .await
    {
        tracing::warn!(%error, "could not publish Channel invalidation");
    }
}

pub(crate) fn caller(credential: &Credential) -> Caller<'_> {
    credential.actor()
}

fn required<T>(value: Option<T>) -> Result<T> {
    value.ok_or(ChannelError::NotFound)
}

fn idempotency_key(headers: &HeaderMap) -> Result<&str> {
    optional_idempotency_key(headers)?.ok_or(ChannelError::Invalid("Idempotency-Key is required"))
}

fn optional_idempotency_key(headers: &HeaderMap) -> Result<Option<&str>> {
    headers
        .get("idempotency-key")
        .map(|value| {
            value
                .to_str()
                .map_err(|_| ChannelError::Invalid("invalid Idempotency-Key"))
        })
        .transpose()
}

impl IntoResponse for ChannelError {
    fn into_response(self) -> Response {
        match self {
            Self::Credential(error) => error.into_response(),
            Self::Authority(AuthorityError::IdempotencyConflict) => {
                AuthError::Conflict.into_response()
            }
            Self::Authority(error) => AuthError::from(error).into_response(),
            Self::File(error) => error.into_response(),
            Self::NotFound => AuthError::NotFound.into_response(),
            Self::Revision { current } => {
                crate::kanban::KanbanError::Revision { current }.into_response()
            }
            Self::DetailRevision { current } => {
                crate::kanban::KanbanError::DetailRevision { current }.into_response()
            }
            Self::ThreadEpoch { current } => epoch_conflict(current),
            Self::Invalid(message) => (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "code": "invalid_request", "message": message
                })),
            )
                .into_response(),
            Self::Database(error) => {
                tracing::error!(%error, "Channel HTTP operation failed");
                AuthError::Internal.into_response()
            }
        }
    }
}

pub(crate) fn epoch_conflict(current: i64) -> Response {
    (
        StatusCode::CONFLICT,
        Json(dto::ThreadEpochConflict {
            code: "stale_thread_epoch".into(),
            current_thread_epoch: current,
        }),
    )
        .into_response()
}
