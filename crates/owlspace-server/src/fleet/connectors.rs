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
        ComposioConfigStatus, ComposioToolkit, ComposioToolkitPage, ComposioToolkitQuery,
        ConnectorAuthKind, ConnectorDetail, ConnectorDriverKind, ConnectorFilter, ConnectorList,
        ConnectorOAuthStart, ConnectorScope, ConnectorSummary, ConnectorToolSummary,
        CreateConnector, PutComposioConfig, UpdateConnector,
    },
    memory::MemoryScope,
};
use serde::Deserialize;
use serde_json::json;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::context::ContextTarget;
use crate::auth::{AuthError, AuthService, VerifiedSession};
use crate::{
    auth::BrowserMutation,
    authority::{
        AuthorizedHuman, HumanCaller, InviteScope,
        records::{AuditOutcome, audit},
    },
    connectors::{Configuration, Directory, Error, composio::Flow, presets::PRESETS, search},
};

type Result<T> = std::result::Result<T, Error>;

pub(super) fn routes() -> Router<AuthService> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{connector}", get(detail).patch(update).delete(remove))
        .route("/{connector}/refresh", post(refresh))
        .route("/{connector}/oauth/start", post(oauth_start))
        .route("/{connector}/oauth/disconnect", post(oauth_disconnect))
        .route("/{connector}/oauth/check", post(composio_check))
}

pub(super) fn organization_routes() -> Router<AuthService> {
    routes()
        .route(
            "/composio/config",
            get(composio_status)
                .put(put_composio_config)
                .delete(delete_composio_config),
        )
        .route("/composio/toolkits", get(composio_toolkits))
        .route("/composio/toolkits/{slug}", get(composio_toolkit))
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
        .route(
            "/connectors/composio/callback",
            get(composio_callback)
                .head(|| async { callback_headers(StatusCode::METHOD_NOT_ALLOWED) }),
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
struct ExpectedRevision {
    expected_revision: i64,
}

impl ExpectedRevision {
    fn validate(self) -> Result<i64> {
        if self.expected_revision <= 0 {
            return Err(Error::Invalid("expected_revision must be positive"));
        }
        Ok(self.expected_revision)
    }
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
            Self::Provider(_) => (StatusCode::BAD_GATEWAY, "connector_provider_error"),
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

async fn preflight(
    auth: &AuthService,
    target: &Target,
    session: &VerifiedSession,
) -> Result<(Directory, Configuration)> {
    let location = target.context();
    let (mut tx, directory) = reader(auth, location, session).await?;
    let configuration = directory.configuration(&mut tx, target.connector).await?;
    let caller = HumanCaller {
        account_id: session.account_id(),
    };
    location
        .check_write_as(auth, &mut tx, caller, namespace(configuration.scope))
        .await?;
    tx.commit().await?;
    Ok((directory, configuration))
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
    let caller = auth.fence_session(&mut tx, session).await?;
    location.read_as(auth, &mut tx, caller).await?;
    let directory = directory(location, caller.account_id);
    let connector = directory
        .summary(&mut tx, target.connector, &auth.state.connectors)
        .await?;
    let (scope, actor) = location
        .write_connector_as(auth, &mut tx, caller, namespace(connector.scope))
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
        .list(&mut tx, input.scope.scope(), &auth.state.connectors)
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
        .summary(&mut tx, target.connector, &auth.state.connectors)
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
    let caller = auth.fence_session(&mut tx, &session).await?;
    let (scope, actor, limits) = location
        .write_with_limits(&auth, &mut tx, caller, namespace(input.scope))
        .await?;
    let directory = directory(location, caller.account_id);
    if let Some(limit) = limits.max_connectors_per_namespace {
        let (workspace, owner) = directory.namespace(input.scope)?;
        let kind = input.scope.as_str();
        let count = match input.scope {
            ConnectorScope::Organization => sqlx::query_scalar(
                "SELECT count(*) FROM connectors WHERE organization_id = $1 AND scope = 'organization'",
            ).bind(location.org),
            ConnectorScope::Workspace => sqlx::query_scalar(
                "SELECT count(*) FROM connectors WHERE organization_id = $1 AND scope = 'workspace' AND workspace_id = $2",
            ).bind(location.org).bind(workspace),
            ConnectorScope::Personal => sqlx::query_scalar(
                "SELECT count(*) FROM connectors WHERE organization_id = $1 AND scope = 'personal' AND owner_account_id = $2",
            ).bind(location.org).bind(owner),
        };
        let current: i64 = count.fetch_one(&mut *tx).await?;
        if current >= limit {
            let error = limits.namespace_rejection(
                location.org,
                kind,
                "max_connectors_per_namespace",
                limit,
                Some(current),
            );
            return Err(auth
                .rollback_authority_error(tx, workspace, error.into())
                .await
                .into());
        }
    }
    let refresh = input.refresh;
    let id = auth
        .state
        .connectors
        .create(&mut tx, directory, input)
        .await?;
    audit(
        &mut tx,
        scope,
        actor,
        id,
        AuditOutcome::Fleet("connector.create"),
    )
    .await
    .map_err(AuthError::from)?;
    let summary = directory
        .summary(&mut tx, id, &auth.state.connectors)
        .await?;
    let target = if refresh
        && summary.enabled
        && !matches!(
            summary.auth_kind,
            ConnectorAuthKind::OAuth2 | ConnectorAuthKind::ComposioOAuth
        ) {
        Some(directory.configuration(&mut tx, id).await?)
    } else {
        None
    };
    tx.commit().await?;
    let summary = if let Some(target) = target {
        match auth
            .state
            .connectors
            .refresh(&auth, directory, target)
            .await
        {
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
    auth.state
        .connectors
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
        .summary(&mut tx, connector.id, &auth.state.connectors)
        .await?;
    tx.commit().await?;
    Ok(Json(summary))
}

async fn remove(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(target): Path<Target>,
    Query(input): Query<ExpectedRevision>,
) -> Result<StatusCode> {
    let (mut tx, directory, connector, scope, actor) = writer(&auth, &target, &session).await?;
    directory
        .remove(&mut tx, connector.id, input.validate()?)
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
    let (directory, configuration) = preflight(&auth, &target, &session).await?;
    if !configuration.enabled {
        return Err(Error::Invalid(
            "enable the connector before refreshing its catalog",
        ));
    }
    Ok(Json(
        auth.state
            .connectors
            .refresh(&auth, directory, configuration)
            .await?,
    ))
}

async fn oauth_start(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(target): Path<Target>,
) -> Result<impl IntoResponse> {
    let (_, configuration) = preflight(&auth, &target, &session).await?;
    let (authorization_url, expires_at) =
        if configuration.driver_kind == ConnectorDriverKind::Composio {
            let start = auth
                .state
                .connectors
                .start_composio(&auth, &configuration, &auth.state.origin, target.workspace)
                .await?;
            let (mut tx, directory, _, _, _) = writer(&auth, &target, &session).await?;
            let configuration = directory.configuration(&mut tx, target.connector).await?;
            let expires_at = auth
                .state
                .connectors
                .save_composio_flow(&mut tx, &configuration, session.session_id(), &start)
                .await?;
            tx.commit().await?;
            (start.authorization_url, expires_at)
        } else {
            let start = auth
                .state
                .connectors
                .oauth_start(&configuration, &auth.state.origin)
                .await?;
            let (mut tx, _, _, _, _) = writer(&auth, &target, &session).await?;
            let expires_at = auth
                .state
                .connectors
                .save_oauth_flow(&mut tx, &configuration, session.session_id(), &start)
                .await?;
            tx.commit().await?;
            (start.authorization_url, expires_at)
        };
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(ConnectorOAuthStart {
            authorization_url,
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
    callback_redirect(&auth, connected)
}

fn callback_redirect(auth: &AuthService, connected: bool) -> impl IntoResponse + use<> {
    let status = if connected { "connected" } else { "error" };
    callback_headers(Redirect::to(&format!(
        "{}account?oauth={status}",
        auth.state.base_path
    )))
}

async fn complete_oauth(
    auth: &AuthService,
    session: &VerifiedSession,
    issuer_hash: &str,
    query: Callback,
) -> Result<()> {
    let permit = auth.state.connectors.try_io_permit()?;
    let (org, connector, revision, pending) = auth
        .state
        .connectors
        .read_oauth_flow(auth, session.session_id(), &query.state)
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
    let (mut tx, directory, _, _, _) = writer(auth, &target, session).await?;
    let configuration = directory.configuration(&mut tx, connector).await?;
    let revision = auth
        .state
        .connectors
        .claim_oauth_flow(
            &mut tx,
            &configuration,
            revision,
            session.session_id(),
            &query.state,
        )
        .await?;
    tx.commit().await?;

    let tokens = auth.state.connectors.oauth_exchange(pending, &code).await;
    drop(permit);
    let tokens = tokens?;
    let (mut tx, directory, _, scope, actor) = writer(auth, &target, session).await?;
    let configuration = directory.configuration(&mut tx, connector).await?;
    auth.state
        .connectors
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
        .state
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
    input: std::result::Result<Query<ExpectedRevision>, QueryRejection>,
) -> Result<Json<ConnectorSummary>> {
    let Query(input) = input.map_err(|_| Error::Invalid("expected_revision must be positive"))?;
    let expected_revision = input.validate()?;
    let (mut tx, directory, connector, scope, actor) = writer(&auth, &target, &session).await?;
    let configuration = directory.configuration(&mut tx, connector.id).await?;
    configuration.require_revision(expected_revision)?;
    let composio = configuration.driver_kind == ConnectorDriverKind::Composio;
    if composio {
        auth.state
            .connectors
            .clear_composio_binding(&mut tx, &configuration)
            .await?;
    } else {
        auth.state
            .connectors
            .oauth_disconnect(&mut tx, &configuration)
            .await?;
    }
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
        .summary(&mut tx, connector.id, &auth.state.connectors)
        .await?;
    tx.commit().await?;
    if composio {
        auth.state
            .connectors
            .revoke_composio(&auth, &configuration)
            .await;
    }
    Ok(Json(summary))
}

#[derive(Deserialize)]
struct ComposioCallback {
    state: String,
}

async fn composio_callback(
    State(auth): State<AuthService>,
    session: std::result::Result<VerifiedSession, AuthError>,
    query: std::result::Result<Query<ComposioCallback>, QueryRejection>,
) -> impl IntoResponse {
    let connected = match (session, query) {
        (Ok(session), Ok(Query(query))) => async {
            let flow = auth
                .state
                .connectors
                .take_composio_flow(&auth, session.session_id(), &query.state)
                .await?;
            let target = Target {
                org: flow.organization_id,
                workspace: flow.workspace(),
                connector: flow.connector_id,
            };
            verify_composio(&auth, &session, &target, Some(flow)).await
        }
        .await
        .is_ok(),
        _ => false,
    };
    callback_redirect(&auth, connected)
}

async fn composio_check(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(target): Path<Target>,
) -> Result<Json<ConnectorSummary>> {
    Ok(Json(verify_composio(&auth, &session, &target, None).await?))
}

async fn verify_composio(
    auth: &AuthService,
    session: &VerifiedSession,
    target: &Target,
    flow: Option<Flow>,
) -> Result<ConnectorSummary> {
    let (_, configuration) = preflight(auth, target, session).await?;
    let verified = auth
        .state
        .connectors
        .verify_composio_pending(auth, &configuration, flow)
        .await?;
    let (mut tx, directory, _, scope, actor) = writer(auth, target, session).await?;
    auth.state
        .connectors
        .finish_composio_flow(&mut tx, &configuration, verified)
        .await?;
    audit(
        &mut tx,
        scope,
        actor,
        target.connector,
        AuditOutcome::Fleet("connector.oauth.connect"),
    )
    .await
    .map_err(AuthError::from)?;
    let configuration = directory.configuration(&mut tx, target.connector).await?;
    let connected = directory
        .summary(&mut tx, target.connector, &auth.state.connectors)
        .await?;
    tx.commit().await?;
    match auth
        .state
        .connectors
        .refresh(auth, directory, configuration)
        .await
    {
        Ok(refreshed) => Ok(refreshed),
        Err(Error::NeedsAuth) => Err(Error::NeedsAuth),
        Err(_) => Ok(connected),
    }
}

async fn composio_admin<'a>(
    auth: &'a AuthService,
    org: Uuid,
    session: &VerifiedSession,
) -> Result<Transaction<'a, Postgres>> {
    let location = ContextTarget {
        org,
        workspace: None,
    };
    let mut tx = auth.begin().await?;
    let caller = auth.fence_session(&mut tx, session).await?;
    location
        .write_connector_as(auth, &mut tx, caller, MemoryScope::Organization)
        .await?;
    Ok(tx)
}

async fn composio_status(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(location): Path<ContextTarget>,
) -> Result<Json<ComposioConfigStatus>> {
    let (mut tx, _) = reader(&auth, location, &session).await?;
    let status = auth
        .state
        .connectors
        .composio_status(&mut tx, location.org)
        .await?;
    tx.commit().await?;
    Ok(Json(status))
}

async fn put_composio_config(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(location): Path<ContextTarget>,
    Json(input): Json<PutComposioConfig>,
) -> Result<Json<ComposioConfigStatus>> {
    let (mut tx, _) = reader(&auth, location, &session).await?;
    let caller = HumanCaller {
        account_id: session.account_id(),
    };
    location
        .check_write_as(&auth, &mut tx, caller, MemoryScope::Organization)
        .await?;
    let status = auth
        .state
        .connectors
        .composio_status(&mut tx, location.org)
        .await?;
    if input.expected_revision != status.configuration_revision {
        return Err(Error::Revision);
    }
    tx.commit().await?;
    auth.state
        .connectors
        .validate_composio_key(&input.api_key)
        .await?;
    let mut tx = composio_admin(&auth, location.org, &session).await?;
    let status = auth
        .state
        .connectors
        .put_composio_key(
            &mut tx,
            location.org,
            &input.api_key,
            input.expected_revision,
        )
        .await?;
    tx.commit().await?;
    Ok(Json(status))
}

async fn delete_composio_config(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(location): Path<ContextTarget>,
    Query(input): Query<ExpectedRevision>,
) -> Result<StatusCode> {
    let mut tx = composio_admin(&auth, location.org, &session).await?;
    auth.state
        .connectors
        .delete_composio_key(&mut tx, location.org, input.expected_revision)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ComposioToolkitPath {
    org: Uuid,
    slug: String,
}

async fn composio_toolkits(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(location): Path<ContextTarget>,
    Query(query): Query<ComposioToolkitQuery>,
) -> Result<Json<ComposioToolkitPage>> {
    let (tx, _) = reader(&auth, location, &session).await?;
    tx.commit().await?;
    Ok(Json(
        auth.state
            .connectors
            .composio_toolkits(&auth, location.org, query)
            .await?,
    ))
}

async fn composio_toolkit(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(target): Path<ComposioToolkitPath>,
) -> Result<Json<ComposioToolkit>> {
    let (tx, _) = reader(
        &auth,
        ContextTarget {
            org: target.org,
            workspace: None,
        },
        &session,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(
        auth.state
            .connectors
            .composio_toolkit(&auth, target.org, &target.slug)
            .await?,
    ))
}
