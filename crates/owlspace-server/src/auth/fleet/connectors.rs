//! Browser management of Organization, Workspace, and Personal connectors.

use axum::{
    Json, Router,
    extract::{
        Path, Query, State,
        rejection::{PathRejection, QueryRejection},
    },
    http::{StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use owlspace_types::{
    connectors::{
        ConnectorAuthKind, ConnectorDetail, ConnectorFilter, ConnectorList, ConnectorOAuthStart,
        ConnectorScope, ConnectorSummary, ConnectorToolSummary, CreateConnector, UpdateConnector,
    },
    memory::MemoryScope,
};
use serde::Deserialize;
use serde_json::json;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{AuthError, AuthService, VerifiedSession, context::ContextTarget};
use crate::{
    auth::BrowserMutation,
    authority::{
        AuthorizedHuman, InviteScope,
        records::{AuditOutcome, audit},
    },
    connectors::{Directory, Error, presets::PRESETS, search},
};

type Result<T> = std::result::Result<T, Error>;

pub(super) fn routes() -> Router<AuthService> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{connector}", get(detail).patch(update).delete(remove))
        .route("/{connector}/refresh", post(refresh))
        .route("/{connector}/oauth/start", post(oauth_start))
        .route("/{connector}/oauth/disconnect", post(oauth_disconnect))
}

pub(super) fn global_routes() -> Router<AuthService> {
    Router::new()
        .route(
            "/connectors/presets",
            get(|_: VerifiedSession| async { Json(PRESETS) }),
        )
        .route(
            "/connectors/oauth/callback/{issuer_hash}",
            get(oauth_callback).head(|| async { callback_headers(StatusCode::METHOD_NOT_ALLOWED) }),
        )
}

#[derive(Deserialize)]
struct Target {
    org: Uuid,
    workspace: Option<Uuid>,
    connector: Uuid,
}

impl Target {
    fn context(&self) -> ContextTarget {
        ContextTarget {
            org: self.org,
            workspace: self.workspace,
        }
    }
}

#[derive(Deserialize)]
struct List {
    #[serde(default)]
    scope: ConnectorFilter,
}

#[derive(Deserialize)]
struct Delete {
    expected_revision: i64,
}

fn directory(target: ContextTarget, account_id: Uuid) -> Directory {
    Directory {
        organization_id: target.org,
        workspace_id: target.workspace,
        personal: Some(account_id),
    }
}

const fn namespace(scope: ConnectorScope) -> MemoryScope {
    match scope {
        ConnectorScope::Organization => MemoryScope::Organization,
        ConnectorScope::Workspace => MemoryScope::Workspace,
        ConnectorScope::Personal => MemoryScope::Personal,
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, code) = match self {
            Self::Auth(error) => return error.into_response(),
            Self::Database(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "connector_database_error",
            ),
            Self::NotFound => (StatusCode::NOT_FOUND, "connector_not_found"),
            Self::Revision => (StatusCode::CONFLICT, "revision_conflict"),
            Self::SlugExists => (StatusCode::CONFLICT, "connector_slug_exists"),
            Self::Invalid(_) => (StatusCode::BAD_REQUEST, "invalid_connector"),
            Self::Encryption => (
                StatusCode::SERVICE_UNAVAILABLE,
                "connector_encryption_unavailable",
            ),
            Self::NeedsAuth => (StatusCode::CONFLICT, "needs_auth"),
            Self::Busy => (StatusCode::SERVICE_UNAVAILABLE, "connector_busy"),
        };
        (
            status,
            Json(json!({"code": code, "message": self.to_string()})),
        )
            .into_response()
    }
}

async fn reader<'a>(
    auth: &'a AuthService,
    target: ContextTarget,
    session: &VerifiedSession,
) -> Result<(Transaction<'a, Postgres>, Directory)> {
    let mut tx = auth.begin_read().await?;
    let caller = auth.recheck_caller(&mut tx, session).await?;
    target.read_as(auth, &mut tx, caller).await?;
    Ok((tx, directory(target, caller.account_id)))
}

async fn writer<'a>(
    auth: &'a AuthService,
    target: &Target,
    session: &VerifiedSession,
) -> Result<(
    Transaction<'a, Postgres>,
    Directory,
    ConnectorSummary,
    InviteScope,
    AuthorizedHuman,
)> {
    let location = target.context();
    let mut tx = auth.begin().await?;
    let caller = location.fence(auth, &mut tx, session).await?;
    location.read_as(auth, &mut tx, caller).await?;
    let directory = directory(location, caller.account_id);
    let connector = directory
        .summary(&mut tx, target.connector, &auth.connectors)
        .await?;
    let (scope, actor) = location
        .write_as(auth, &mut tx, caller, namespace(connector.scope))
        .await?;
    Ok((tx, directory, connector, scope, actor))
}

async fn list(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(target): Path<ContextTarget>,
    Query(input): Query<List>,
) -> Result<Json<ConnectorList>> {
    let (mut tx, directory) = reader(&auth, target, &session).await?;
    if target.workspace.is_none() && input.scope.scope() == Some(ConnectorScope::Workspace) {
        return Err(Error::NotFound);
    }
    let connectors = directory
        .list(&mut tx, input.scope.scope(), false, &auth.connectors)
        .await?;
    tx.commit().await?;
    Ok(Json(ConnectorList { connectors }))
}

async fn detail(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(target): Path<Target>,
) -> Result<Json<ConnectorDetail>> {
    let (mut tx, directory) = reader(&auth, target.context(), &session).await?;
    let connector = directory
        .summary(&mut tx, target.connector, &auth.connectors)
        .await?;
    let tools = directory
        .browser_tools(&mut tx, connector.id)
        .await?
        .into_iter()
        .map(|(tool, description)| ConnectorToolSummary {
            tool,
            description: search::description(&description),
        })
        .collect();
    tx.commit().await?;
    Ok(Json(ConnectorDetail { connector, tools }))
}

async fn create(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(location): Path<ContextTarget>,
    Json(input): Json<CreateConnector>,
) -> Result<(StatusCode, Json<ConnectorSummary>)> {
    let mut tx = auth.begin().await?;
    let caller = location.fence(&auth, &mut tx, &session).await?;
    let (scope, actor) = location
        .write_as(&auth, &mut tx, caller, namespace(input.scope))
        .await?;
    let directory = directory(location, caller.account_id);
    let refresh = input.refresh;
    let id = auth.connectors.create(&mut tx, directory, input).await?;
    audit(
        &mut tx,
        scope,
        actor,
        id,
        AuditOutcome::Fleet("connector.create"),
    )
    .await
    .map_err(AuthError::from)?;
    let summary = directory.summary(&mut tx, id, &auth.connectors).await?;
    let target = if refresh && summary.enabled && summary.auth_kind != ConnectorAuthKind::OAuth2 {
        Some(directory.configuration(&mut tx, id).await?)
    } else {
        None
    };
    tx.commit().await?;
    let summary = if let Some(target) = target {
        match auth.connectors.refresh(&auth, directory, target).await {
            Ok(refreshed) => refreshed,
            Err(Error::Busy | Error::Revision) => summary,
            Err(error) => return Err(error),
        }
    } else {
        summary
    };
    Ok((StatusCode::CREATED, Json(summary)))
}

async fn update(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(target): Path<Target>,
    Json(input): Json<UpdateConnector>,
) -> Result<Json<ConnectorSummary>> {
    let (mut tx, directory, connector, scope, actor) = writer(&auth, &target, &session).await?;
    auth.connectors
        .update(&mut tx, directory, connector.id, input)
        .await?;
    audit(
        &mut tx,
        scope,
        actor,
        connector.id,
        AuditOutcome::Fleet("connector.update"),
    )
    .await
    .map_err(AuthError::from)?;
    let summary = directory
        .summary(&mut tx, connector.id, &auth.connectors)
        .await?;
    tx.commit().await?;
    Ok(Json(summary))
}

async fn remove(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(target): Path<Target>,
    Query(input): Query<Delete>,
) -> Result<StatusCode> {
    let (mut tx, directory, connector, scope, actor) = writer(&auth, &target, &session).await?;
    directory
        .remove(&mut tx, connector.id, input.expected_revision)
        .await?;
    audit(
        &mut tx,
        scope,
        actor,
        connector.id,
        AuditOutcome::Fleet("connector.delete"),
    )
    .await
    .map_err(AuthError::from)?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn refresh(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(target): Path<Target>,
) -> Result<Json<ConnectorSummary>> {
    let (mut tx, directory, connector, _, _) = writer(&auth, &target, &session).await?;
    if !connector.enabled {
        return Err(Error::Invalid(
            "enable the connector before refreshing its catalog",
        ));
    }
    let configuration = directory.configuration(&mut tx, connector.id).await?;
    tx.commit().await?;
    Ok(Json(
        auth.connectors
            .refresh(&auth, directory, configuration)
            .await?,
    ))
}

async fn oauth_start(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(target): Path<Target>,
) -> Result<impl IntoResponse> {
    let (mut tx, directory, _, _, _) = writer(&auth, &target, &session).await?;
    let configuration = directory.configuration(&mut tx, target.connector).await?;
    tx.commit().await?;
    let start = auth
        .connectors
        .oauth_start(&configuration, &auth.origin)
        .await?;
    let (mut tx, _, _, _, _) = writer(&auth, &target, &session).await?;
    let expires_at = auth
        .connectors
        .save_oauth_flow(&mut tx, &configuration, session.session_id(), &start)
        .await?;
    tx.commit().await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(ConnectorOAuthStart {
            authorization_url: start.authorization_url,
            expires_at,
        }),
    ))
}

#[derive(Deserialize)]
struct Callback {
    state: String,
    code: Option<String>,
    iss: Option<String>,
    error: Option<String>,
}

fn callback_headers(response: impl IntoResponse) -> impl IntoResponse {
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        response,
    )
}

async fn oauth_callback(
    State(auth): State<AuthService>,
    session: std::result::Result<VerifiedSession, AuthError>,
    path: std::result::Result<Path<String>, PathRejection>,
    query: std::result::Result<Query<Callback>, QueryRejection>,
) -> impl IntoResponse {
    let connected = match (session, path, query) {
        (Ok(session), Ok(Path(issuer_hash)), Ok(Query(query))) => {
            complete_oauth(&auth, &session, &issuer_hash, query)
                .await
                .is_ok()
        }
        _ => false,
    };
    let status = if connected { "connected" } else { "error" };
    callback_headers(Redirect::to(&format!(
        "{}account?oauth={status}",
        auth.base_path
    )))
}

async fn complete_oauth(
    auth: &AuthService,
    session: &VerifiedSession,
    issuer_hash: &str,
    query: Callback,
) -> Result<()> {
    let (org, connector, revision, pending) = auth
        .connectors
        .take_oauth_flow(auth, session.session_id(), &query.state)
        .await?;
    pending.verify_issuer(issuer_hash, query.iss.as_deref())?;
    let code = query
        .code
        .filter(|code| !code.is_empty() && query.error.is_none())
        .ok_or(Error::Invalid("OAuth authorization was not completed"))?;
    let target = Target {
        org,
        workspace: pending.return_workspace_id,
        connector,
    };
    let mut tx = auth.begin_read().await?;
    let caller = auth.recheck_caller(&mut tx, session).await?;
    let context = target.context();
    context.read_as(auth, &mut tx, caller).await?;
    let summary = directory(context, caller.account_id)
        .summary(&mut tx, connector, &auth.connectors)
        .await?;
    context
        .check_write_as(auth, &mut tx, caller, namespace(summary.scope))
        .await?;
    if summary.configuration_revision != revision
        || !summary.enabled
        || summary.auth_kind != ConnectorAuthKind::OAuth2
    {
        return Err(Error::Revision);
    }
    tx.commit().await?;

    let tokens = auth.connectors.oauth_exchange(pending, &code).await?;
    let (mut tx, directory, _, scope, actor) = writer(auth, &target, session).await?;
    let configuration = directory.configuration(&mut tx, connector).await?;
    auth.connectors
        .finish_oauth_flow(&mut tx, &configuration, revision, tokens)
        .await?;
    audit(
        &mut tx,
        scope,
        actor,
        connector,
        AuditOutcome::Fleet("connector.oauth.connect"),
    )
    .await
    .map_err(AuthError::from)?;
    let configuration = directory.configuration(&mut tx, connector).await?;
    tx.commit().await?;
    if let Err(Error::NeedsAuth) = auth
        .connectors
        .refresh(auth, directory, configuration)
        .await
    {
        return Err(Error::NeedsAuth);
    }
    Ok(())
}

async fn oauth_disconnect(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(target): Path<Target>,
) -> Result<Json<ConnectorSummary>> {
    let (mut tx, directory, connector, scope, actor) = writer(&auth, &target, &session).await?;
    let configuration = directory.configuration(&mut tx, connector.id).await?;
    auth.connectors
        .oauth_disconnect(&mut tx, &configuration)
        .await?;
    audit(
        &mut tx,
        scope,
        actor,
        connector.id,
        AuditOutcome::Fleet("connector.oauth.disconnect"),
    )
    .await
    .map_err(AuthError::from)?;
    let summary = directory
        .summary(&mut tx, connector.id, &auth.connectors)
        .await?;
    tx.commit().await?;
    Ok(Json(summary))
}
