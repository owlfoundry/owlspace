use crate::{
    auth::AuthFailure,
    auth_openapi::json_endpoint,
    connectors::{
        ConnectorDetail, ConnectorFilter, ConnectorList, ConnectorOAuthStart, ConnectorPreset,
        ConnectorSummary, CreateConnector, UpdateConnector,
    },
};

json_endpoint!(list_browser_connectors, get "/api/browser/organizations/{org}/workspaces/{workspace}/connectors", 200 "Visible connectors" => ConnectorList,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("scope" = Option<ConnectorFilter>, Query)),
    security(("browser_session" = [])));

json_endpoint!(detail_browser_connector, get "/api/browser/organizations/{org}/workspaces/{workspace}/connectors/{connector}", 200 "Connector metadata and tool summaries" => ConnectorDetail,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("connector" = Uuid, Path)),
    security(("browser_session" = [])));

#[utoipa::path(post, path = "/api/browser/organizations/{org}/workspaces/{workspace}/connectors",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    request_body(content = CreateConnector),
    responses((status = 201, description = "Created connector", body = ConnectorSummary),
        (status = 409, description = "Revision conflict or duplicate slug", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn create_browser_connector() {}

#[utoipa::path(patch, path = "/api/browser/organizations/{org}/workspaces/{workspace}/connectors/{connector}",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("connector" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    request_body(content = UpdateConnector),
    responses((status = 200, description = "Updated connector", body = ConnectorSummary),
        (status = 409, description = "Revision conflict or duplicate slug", body = AuthFailure),
        (status = 503, description = "Retryable: OAuth refresh in progress", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn update_browser_connector() {}

#[utoipa::path(delete, path = "/api/browser/organizations/{org}/workspaces/{workspace}/connectors/{connector}",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("connector" = Uuid, Path), ("expected_revision" = i64, Query)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 204, description = "Deleted connector"),
        (status = 409, description = "Revision conflict or duplicate slug", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn delete_browser_connector() {}

#[utoipa::path(post, path = "/api/browser/organizations/{org}/workspaces/{workspace}/connectors/{connector}/refresh",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("connector" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 200, description = "Connector catalog refresh result", body = ConnectorSummary),
        (status = 409, description = "Revision conflict or duplicate slug", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn refresh_browser_connector() {}

json_endpoint!(list_browser_connectors_at_organization, get "/api/browser/organizations/{org}/connectors", 200 "Visible connectors" => ConnectorList,
    params(("org" = Uuid, Path), ("scope" = Option<ConnectorFilter>, Query)),
    security(("browser_session" = [])));

json_endpoint!(detail_browser_connector_at_organization, get "/api/browser/organizations/{org}/connectors/{connector}", 200 "Connector metadata and tool summaries" => ConnectorDetail,
    params(("org" = Uuid, Path), ("connector" = Uuid, Path)),
    security(("browser_session" = [])));

#[utoipa::path(post, path = "/api/browser/organizations/{org}/connectors",
    params(("org" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    request_body(content = CreateConnector),
    responses((status = 201, description = "Created connector", body = ConnectorSummary),
        (status = 409, description = "Revision conflict or duplicate slug", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn create_browser_connector_at_organization() {}

#[utoipa::path(patch, path = "/api/browser/organizations/{org}/connectors/{connector}",
    params(("org" = Uuid, Path), ("connector" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    request_body(content = UpdateConnector),
    responses((status = 200, description = "Updated connector", body = ConnectorSummary),
        (status = 409, description = "Revision conflict or duplicate slug", body = AuthFailure),
        (status = 503, description = "Retryable: OAuth refresh in progress", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn update_browser_connector_at_organization() {}

#[utoipa::path(delete, path = "/api/browser/organizations/{org}/connectors/{connector}",
    params(("org" = Uuid, Path), ("connector" = Uuid, Path), ("expected_revision" = i64, Query)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 204, description = "Deleted connector"),
        (status = 409, description = "Revision conflict or duplicate slug", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn delete_browser_connector_at_organization() {}

#[utoipa::path(post, path = "/api/browser/organizations/{org}/connectors/{connector}/refresh",
    params(("org" = Uuid, Path), ("connector" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 200, description = "Connector catalog refresh result", body = ConnectorSummary),
        (status = 409, description = "Revision conflict or duplicate slug", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn refresh_browser_connector_at_organization() {}

json_endpoint!(list_connector_presets, get "/api/browser/connectors/presets", 200 "Official connector presets" => Vec<ConnectorPreset>,
    security(("browser_session" = [])));

#[utoipa::path(get, path = "/api/browser/connectors/oauth/callback/{issuer_hash}",
    params(("issuer_hash" = String, Path), ("state" = String, Query), ("code" = Option<String>, Query),
        ("iss" = Option<String>, Query), ("error" = Option<String>, Query)),
    security(("browser_session" = [])),
    responses((status = 303, description = "Redirect to account settings with the authorization outcome",
        headers(("Location" = String), ("Cache-Control" = String), ("Referrer-Policy" = String)))))]
#[allow(dead_code)]
fn connector_oauth_callback() {}

#[utoipa::path(post, path = "/api/browser/organizations/{org}/workspaces/{workspace}/connectors/{connector}/oauth/start",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("connector" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 200, description = "Authorization URL and expiration", body = ConnectorOAuthStart),
        (status = 409, description = "Revision conflict", body = AuthFailure),
        (status = 503, description = "Connector concurrency limit or encryption unavailable", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn connector_oauth_start() {}

#[utoipa::path(post, path = "/api/browser/organizations/{org}/workspaces/{workspace}/connectors/{connector}/oauth/disconnect",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("connector" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 200, description = "Disconnected connector", body = ConnectorSummary),
        (status = 409, description = "Revision conflict", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn connector_oauth_disconnect() {}

#[utoipa::path(post, path = "/api/browser/organizations/{org}/connectors/{connector}/oauth/start",
    params(("org" = Uuid, Path), ("connector" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 200, description = "Authorization URL and expiration", body = ConnectorOAuthStart),
        (status = 409, description = "Revision conflict", body = AuthFailure),
        (status = 503, description = "Connector concurrency limit or encryption unavailable", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn connector_oauth_start_at_organization() {}

#[utoipa::path(post, path = "/api/browser/organizations/{org}/connectors/{connector}/oauth/disconnect",
    params(("org" = Uuid, Path), ("connector" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 200, description = "Disconnected connector", body = ConnectorSummary),
        (status = 409, description = "Revision conflict", body = AuthFailure),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
fn connector_oauth_disconnect_at_organization() {}
