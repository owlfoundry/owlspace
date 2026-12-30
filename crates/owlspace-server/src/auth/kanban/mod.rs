//! Workspace Kanban under the Browser and Machine credential boundaries.

use axum::{
    Extension, Json, Router,
    extract::{FromRequestParts, Path},
    http::{HeaderMap, StatusCode, request::Parts},
    response::{IntoResponse, Response},
    routing::{get, patch, post, put},
};
use owlspace_types::kanban as dto;
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{
    AuthError, AuthService,
    extract::{ApiJson, ApiQuery, invalid_request},
    feed::{self, Feed},
    files::{Credential, Surface},
};
use crate::{
    authority::{WorkspaceAction, WorkspaceScope},
    files::{FileCaller, SpaceFiles},
    kanban::{self, Caller, Committed, Kanban, KanbanError, links::CardReference},
};

mod attachments;
mod automation;
mod organization;
pub(super) mod read;
mod views;
pub(crate) use views::CardQuery;
pub(crate) mod write;

pub(super) const WORKSPACE: &str = "/organizations/{org}/workspaces/{workspace}";

type Result<T> = std::result::Result<T, KanbanError>;

pub(super) fn routes(surface: Surface, files: Option<&SpaceFiles>) -> Router<AuthService> {
    let mut routes = Router::new()
        .route(
            "/boards",
            get(read::boards)
                .post(write::create_board)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .route(
            "/boards/{board}",
            get(read::board)
                .patch(write::update_board)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .route(
            "/boards/{board}/columns",
            get(read::columns)
                .post(write::create_column)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .route(
            "/boards/{board}/columns/{column}",
            patch(write::update_column)
                .delete(write::retire_column)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .route(
            "/boards/{board}/cards",
            get(read::cards)
                .post(write::create_card)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .route("/cards", get(read::cards))
        .route(
            "/cards/{card}",
            get(read::card)
                .patch(write::update_card)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .merge(automation::routes())
        .merge(organization::routes(surface))
        .merge(views::routes(surface))
        .route("/cards/{card}/moves", post(write::move_card))
        .route("/cards/{card}/claims", post(write::claim_card))
        .route("/cards/{card}/dispatch", post(write::dispatch_card))
        .route("/cards/{card}/loop-guard/resume", post(write::resume_guard))
        .route("/cards/{card}/assignees", put(write::replace_assignees))
        .route(
            "/cards/{card}/dependencies/{prerequisite}",
            put(write::add_dependency).delete(write::remove_dependency),
        )
        .route(
            "/cards/{card}/artifacts",
            get(read::artifacts).post(write::create_artifact),
        )
        .route(
            "/cards/{card}/artifacts/{artifact}",
            axum::routing::delete(write::remove_artifact),
        )
        .route(
            "/cards/{card}/comments",
            get(read::comments)
                .post(attachments::create_comment)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .route(
            "/cards/{card}/comments/{comment}",
            get(read::comment)
                .patch(attachments::edit_comment)
                .delete(attachments::delete_comment)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .route("/cards/{card}/activity", get(read::activity))
        .route("/cards/{card}/blocking-gates", post(write::open_gate))
        .route(
            "/cards/{card}/blocking-gates/{gate}/resolve",
            post(write::resolve_gate),
        );
    routes = routes.route("/cards/{card}/follow", get(read::follow).put(write::follow));
    if matches!(surface, Surface::Machine) {
        routes = routes.route("/notify", post(write::notify));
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

#[derive(Deserialize)]
pub(super) struct RoutePath {
    org: Uuid,
    workspace: Uuid,
    schedule: Option<Uuid>,
    trigger: Option<Uuid>,
    run: Option<Uuid>,
    board: Option<Uuid>,
    column: Option<Uuid>,
    card: Option<String>,
    prerequisite: Option<String>,
    comment: Option<Uuid>,
    gate: Option<Uuid>,
    artifact: Option<Uuid>,
    intent: Option<Uuid>,
    pub(super) id: Option<Uuid>,
}

/// Inserted only by the in-process MCP adapter. HTTP clients cannot supply this type.
#[derive(Clone)]
pub(crate) struct McpManaged(pub(crate) std::sync::Arc<crate::dispatch::ManagedToolCaller>);

enum ContextCredential {
    Http(Credential),
    Managed(McpManaged),
}

pub(super) struct Context {
    pub(super) auth: AuthService,
    credential: ContextCredential,
    pub(super) path: RoutePath,
    pub(super) scope: WorkspaceScope,
    pub(super) feed: Feed,
}

impl FromRequestParts<AuthService> for Context {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        auth: &AuthService,
    ) -> std::result::Result<Self, Response> {
        let credential = if let Some(managed) = parts.extensions.get::<McpManaged>() {
            ContextCredential::Managed(managed.clone())
        } else {
            ContextCredential::Http(
                Credential::from_request_parts(parts, auth)
                    .await
                    .map_err(IntoResponse::into_response)?,
            )
        };
        let Path(path) = Path::<RoutePath>::from_request_parts(parts, auth)
            .await
            .map_err(|error| invalid_request(error.status(), error.body_text()))?;
        let scope = WorkspaceScope {
            organization_id: path.org,
            workspace_id: path.workspace,
        };
        if let ContextCredential::Managed(managed) = &credential
            && managed.0.scope() != scope
        {
            return Err(AuthError::NotFound.into_response());
        }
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
    pub(super) fn caller(&self) -> Caller<'_> {
        match &self.credential {
            ContextCredential::Http(credential) => credential.actor(),
            ContextCredential::Managed(managed) => Caller::Managed(&managed.0),
        }
    }

    pub(super) fn http_credential(&self) -> Result<&Credential> {
        match &self.credential {
            ContextCredential::Http(credential) => Ok(credential),
            ContextCredential::Managed(_) => Err(AuthError::NotFound.into()),
        }
    }

    pub(super) fn file_caller(&self) -> Result<FileCaller<'_>> {
        Ok(self.http_credential()?.caller(&self.auth))
    }

    const fn surface(&self) -> Surface {
        match &self.credential {
            ContextCredential::Http(credential) => credential.surface(),
            ContextCredential::Managed(_) => Surface::Machine,
        }
    }

    fn card_ref(&self) -> Result<CardReference> {
        parse_card_id(self.path.card.as_deref().ok_or(KanbanError::NotFound)?)
    }

    pub(super) async fn read(
        &self,
        action: WorkspaceAction,
    ) -> Result<(Transaction<'_, Postgres>, Option<String>)> {
        if let ContextCredential::Managed(managed) = &self.credential {
            let mut tx = managed.0.begin_read(&self.auth, self.scope).await?;
            if action != WorkspaceAction::Read {
                managed.0.authorize_in(&mut tx, self.scope, action).await?;
            }
            return Ok((tx, None));
        }
        if let Credential::Browser(session) = self.http_credential()? {
            let (mut tx, admission) =
                feed::read_action(&self.auth, session, self.scope, action).await?;
            // A Card can be affected by several resource kinds; anchor unfiltered replay.
            let cursor = self
                .feed
                .snapshot_cursor(&mut tx, self.scope, session.account_id(), admission, None)
                .await?;
            Ok((tx, Some(cursor)))
        } else {
            let mut tx = self.auth.begin_read().await?;
            self.file_caller()?
                .authorize(self.auth.authority(), &mut tx, self.scope, action)
                .await?;
            Ok((tx, None))
        }
    }

    // Only resolve immutable Workspace identifiers here. The domain operation independently
    // rechecks live credentials and mutable resource state under its governing locks.
    async fn resolve(&self, card: CardReference, action: WorkspaceAction) -> Result<Uuid> {
        let mut tx = if let ContextCredential::Managed(_) = &self.credential {
            self.read(action).await?.0
        } else {
            let mut tx = self.auth.begin_read().await?;
            self.file_caller()?
                .authorize(self.auth.authority(), &mut tx, self.scope, action)
                .await?;
            tx
        };
        let id = read::resolve_card(&mut tx, self.scope, card).await?;
        tx.commit().await?;
        Ok(id)
    }

    async fn apply(&self, command: kanban::Command) -> Result<Committed> {
        let committed = Kanban::new(&self.auth)
            .apply(self.scope, self.caller(), command)
            .await?;
        committed.hint(&self.feed.jobs).await;
        Ok(committed)
    }
}

pub(super) fn required_id(id: Option<Uuid>) -> Result<Uuid> {
    id.ok_or(KanbanError::NotFound)
}

pub(crate) fn parse_card_id(value: &str) -> Result<CardReference> {
    if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
        return match value.parse::<i64>() {
            Ok(number) if number > 0 => Ok(CardReference::Number(number)),
            _ => Err(KanbanError::Invalid("invalid Card number")),
        };
    }
    if value.len() == 36 && [8, 13, 18, 23].iter().all(|&n| value.as_bytes()[n] == b'-') {
        return Uuid::parse_str(value)
            .map(CardReference::Id)
            .map_err(|_| KanbanError::Invalid("invalid Card identifier"));
    }
    Err(KanbanError::Invalid("invalid Card identifier"))
}

pub(super) async fn snapshot<T: Serialize>(
    tx: Transaction<'_, Postgres>,
    cursor: Option<String>,
    body: T,
) -> Result<Response> {
    Ok(feed::snapshot(tx, cursor, body).await?)
}

fn idempotency_key(headers: &HeaderMap) -> Result<&str> {
    headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .ok_or(KanbanError::Invalid("Idempotency-Key is required"))
}

impl IntoResponse for KanbanError {
    fn into_response(self) -> Response {
        match self {
            Self::Credential(err) => err.into_response(),
            Self::Authority(crate::authority::AuthorityError::IdempotencyConflict) => {
                AuthError::Conflict.into_response()
            }
            Self::Authority(err) => AuthError::from(err).into_response(),
            Self::File(err) => err.into_response(),
            Self::NotFound => AuthError::NotFound.into_response(),
            Self::Invalid(message) => (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"code":"invalid_request", "message":message})),
            )
                .into_response(),
            Self::Revision { current } | Self::DetailRevision { current } => (
                StatusCode::CONFLICT,
                Json(owlspace_types::discussion::RevisionConflict {
                    code: if matches!(self, Self::DetailRevision { .. }) {
                        "revision_conflict"
                    } else {
                        "stale_revision"
                    }
                    .into(),
                    message: Some(self.to_string()),
                    current_revision: Some(current),
                }),
            )
                .into_response(),
            Self::PolicyConflict { current } => (
                StatusCode::CONFLICT,
                Json(dto::AutoArchivePolicyConflict {
                    code: "stale_auto_archive_policy".into(),
                    current_days: current,
                }),
            )
                .into_response(),
            Self::ViewDefaultConflict { current } => (
                StatusCode::CONFLICT,
                Json(dto::SavedViewDefaultConflict {
                    code: "stale_saved_view_default".into(),
                    current_view_id: current,
                }),
            )
                .into_response(),
            Self::LabelNameTaken => (
                StatusCode::CONFLICT,
                Json(serde_json::json!({"code": "label_name_taken"})),
            )
                .into_response(),
            Self::RunFence | Self::GateFence => (
                StatusCode::CONFLICT,
                Json(owlspace_types::auth::AuthFailure::new(
                    if matches!(self, Self::RunFence) {
                        "stale_run_fence"
                    } else {
                        "stale_gate"
                    },
                    None,
                )),
            )
                .into_response(),
            Self::NotifyBurstLimit => AuthError::RateLimited.into_response(),
            Self::Database(error) => {
                tracing::error!(%error, "Kanban HTTP operation failed");
                AuthError::Internal.into_response()
            }
        }
    }
}
