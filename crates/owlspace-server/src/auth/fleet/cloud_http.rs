use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use owlspace_types::cloud_agents::{
    CloudAgentCreate, CloudBindingPut, CloudConnectionCreate, CloudConnectionUpdate,
    CloudWebhookSecretPut,
};
use serde::Deserialize;
use time::OffsetDateTime;
use uuid::Uuid;

use super::Machine;
use crate::{
    auth::{AuthService, BrowserMutation, Result},
    authority::WorkspaceScope,
    jobs::record_next_wake_at,
};

#[derive(Deserialize)]
struct ConnectionPath {
    org: Uuid,
    machine_id: Uuid,
}

impl ConnectionPath {
    const fn key(&self) -> Machine {
        Machine {
            organization_id: self.org,
            id: self.machine_id,
        }
    }
}

#[derive(Deserialize)]
struct AgentPath {
    org: Uuid,
    workspace: Uuid,
    agent_id: Uuid,
}

impl AgentPath {
    const fn scope(&self) -> WorkspaceScope {
        WorkspaceScope {
            organization_id: self.org,
            workspace_id: self.workspace,
        }
    }
}

pub(in crate::auth) fn browser_routes() -> Router<AuthService> {
    Router::new()
        .route(
            "/organizations/{org}/cloud/connections",
            get(list).post(create),
        )
        .route(
            "/organizations/{org}/cloud/connections/{machine_id}",
            patch(update).delete(disconnect),
        )
        .route(
            "/organizations/{org}/cloud/catalog/{machine_id}",
            get(catalog),
        )
        .route(
            "/organizations/{org}/cloud/refresh/{machine_id}",
            post(refresh),
        )
        .route(
            "/organizations/{org}/cloud/webhooks/{machine_id}",
            get(webhook).put(rotate),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/cloud/agents",
            post(create_agent),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/cloud/binding/{agent_id}",
            get(binding).put(bind).delete(unbind),
        )
}

pub(in crate::auth) fn public_routes() -> Router<AuthService> {
    Router::new().route("/api/cloud-agents/webhooks/{machine_id}", post(ingress))
}

fn response(body: impl IntoResponse, wake: Option<OffsetDateTime>) -> Response {
    let mut response = body.into_response();
    if let Some(wake) = wake {
        record_next_wake_at(&mut response, wake);
    }
    response
}

async fn list(
    State(auth): State<AuthService>,
    Path(org): Path<Uuid>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let session = auth.authenticate(&headers).await?;
    Ok(Json(auth.list_cloud_connections(&session, org).await?))
}

async fn create(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(org): Path<Uuid>,
    Json(input): Json<CloudConnectionCreate>,
) -> Result<Response> {
    let session = auth.verify_provider_session(session).await?;
    let (connection, wake) = auth.create_cloud_connection(&session, org, input).await?;
    Ok(response((StatusCode::CREATED, Json(connection)), wake))
}

async fn update(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<ConnectionPath>,
    Json(input): Json<CloudConnectionUpdate>,
) -> Result<Response> {
    let session = auth.verify_provider_session(session).await?;
    let (connection, wake) = auth
        .update_cloud_connection(&session, path.key(), input)
        .await?;
    Ok(response(Json(connection), wake))
}

async fn disconnect(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<ConnectionPath>,
) -> Result<Response> {
    let wake = auth
        .disconnect_cloud_connection(&session, path.key())
        .await?;
    Ok(response(StatusCode::NO_CONTENT, wake))
}

async fn catalog(
    State(auth): State<AuthService>,
    Path(path): Path<ConnectionPath>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let session = auth.authenticate(&headers).await?;
    Ok(Json(auth.read_cloud_catalog(&session, path.key()).await?))
}

async fn refresh(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<ConnectionPath>,
) -> Result<impl IntoResponse> {
    Ok(Json(
        auth.refresh_cloud_catalog(&session, path.key()).await?,
    ))
}

async fn webhook(
    State(auth): State<AuthService>,
    Path(path): Path<ConnectionPath>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let session = auth.authenticate(&headers).await?;
    Ok(Json(auth.read_cloud_webhook(&session, path.key()).await?))
}

async fn rotate(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<ConnectionPath>,
    Json(input): Json<CloudWebhookSecretPut>,
) -> Result<impl IntoResponse> {
    let session = auth.verify_provider_session(session).await?;
    Ok(Json(
        auth.rotate_cloud_webhook(&session, path.key(), input)
            .await?,
    ))
}

async fn create_agent(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace)): Path<(Uuid, Uuid)>,
    Json(input): Json<CloudAgentCreate>,
) -> Result<Response> {
    let scope = WorkspaceScope {
        organization_id: org,
        workspace_id: workspace,
    };
    let session = auth.verify_provider_session(session).await?;
    let (issued, wake) = auth.create_cloud_agent(&session, scope, input).await?;
    Ok(response((StatusCode::CREATED, Json(issued)), Some(wake)))
}

async fn binding(
    State(auth): State<AuthService>,
    Path(path): Path<AgentPath>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let session = auth.authenticate(&headers).await?;
    Ok(Json(
        auth.read_cloud_binding(&session, path.scope(), path.agent_id)
            .await?,
    ))
}

async fn bind(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<AgentPath>,
    Json(input): Json<CloudBindingPut>,
) -> Result<impl IntoResponse> {
    let session = auth.verify_provider_session(session).await?;
    Ok(Json(
        auth.put_cloud_binding(&session, path.scope(), path.agent_id, input)
            .await?,
    ))
}

async fn unbind(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<AgentPath>,
) -> Result<Response> {
    let wake = auth
        .delete_cloud_binding(&session, path.scope(), path.agent_id)
        .await?;
    Ok(response(StatusCode::NO_CONTENT, Some(wake)))
}

async fn ingress(
    State(auth): State<AuthService>,
    Path(machine): Path<Uuid>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<Response> {
    let wake = auth
        .receive_cloud_webhook(machine, &headers, &bytes)
        .await?;
    Ok(response(StatusCode::NO_CONTENT, wake))
}
