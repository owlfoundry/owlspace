//! Browser management of Organization, Workspace, and Personal connectors.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use owlspace_types::{
    connectors::{
        ConnectorDetail, ConnectorFilter, ConnectorList, ConnectorScope, ConnectorSummary,
        ConnectorToolSummary, CreateConnector, UpdateConnector,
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
    connectors::{Directory, Error, search},
};

type Result<T> = std::result::Result<T, Error>;

pub(super) fn routes() -> Router<AuthService> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{connector}", get(detail).patch(update).delete(remove))
        .route("/{connector}/refresh", post(refresh))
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
    let connector = directory.summary(&mut tx, target.connector).await?;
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
    let connectors = directory.list(&mut tx, input.scope.scope(), false).await?;
    tx.commit().await?;
    Ok(Json(ConnectorList { connectors }))
}

async fn detail(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(target): Path<Target>,
) -> Result<Json<ConnectorDetail>> {
    let (mut tx, directory) = reader(&auth, target.context(), &session).await?;
    let connector = directory.summary(&mut tx, target.connector).await?;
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
    let summary = directory.summary(&mut tx, id).await?;
    let target = if refresh && summary.enabled {
        Some(
            auth.connectors
                .prepare(directory.configuration(&mut tx, id).await?)?,
        )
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
    let summary = directory.summary(&mut tx, connector.id).await?;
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
    let prepared = auth
        .connectors
        .prepare(directory.configuration(&mut tx, connector.id).await?)?;
    tx.commit().await?;
    Ok(Json(
        auth.connectors.refresh(&auth, directory, prepared).await?,
    ))
}
