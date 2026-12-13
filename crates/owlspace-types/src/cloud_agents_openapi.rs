use crate::{
    auth::AuthFailure,
    auth_openapi::{endpoint, json_endpoint},
    cloud_agents as dto,
};

json_endpoint!(list_cloud_connections, get "/api/browser/organizations/{org}/cloud/connections", 200 "Provider connections without secrets" => Vec<dto::CloudConnection>,
    params(("org" = Uuid, Path)), security(("browser_session" = [])));
json_endpoint!(create_cloud_connection, post "/api/browser/organizations/{org}/cloud/connections", 201 "Carrierless Machine and connection created; fresh step-up required" => dto::CloudConnection,
    params(("org" = Uuid, Path)), request_body(content = dto::CloudConnectionCreate), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(update_cloud_connection, patch "/api/browser/organizations/{org}/cloud/connections/{machine_id}", 200 "Connection updated; fresh step-up required" => dto::CloudConnection,
    params(("org" = Uuid, Path), ("machine_id" = Uuid, Path)), request_body(content = dto::CloudConnectionUpdate), security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(disconnect_cloud_connection, delete "/api/browser/organizations/{org}/cloud/connections/{machine_id}", 204 "Connection disconnected and Agent Credentials revoked",
    params(("org" = Uuid, Path), ("machine_id" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(get_cloud_catalog, get "/api/browser/organizations/{org}/cloud/catalog/{machine_id}", 200 "Most recently refreshed provider catalog" => dto::CloudCatalog,
    params(("org" = Uuid, Path), ("machine_id" = Uuid, Path)), security(("browser_session" = [])));
json_endpoint!(refresh_cloud_catalog, post "/api/browser/organizations/{org}/cloud/refresh/{machine_id}", 200 "Provider access verified and catalog refreshed" => dto::CloudCatalog,
    params(("org" = Uuid, Path), ("machine_id" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(create_cloud_agent, post "/api/browser/organizations/{org}/workspaces/{workspace}/cloud/agents", 201 "Unbound Agent and one-time credential; fresh step-up required" => dto::CloudAgentIssued,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)), request_body(content = dto::CloudAgentCreate), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(get_cloud_binding, get "/api/browser/organizations/{org}/workspaces/{workspace}/cloud/binding/{agent_id}", 200 "Current Agent binding and verification status" => dto::CloudBinding,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("agent_id" = Uuid, Path)), security(("browser_session" = [])));
json_endpoint!(put_cloud_binding, put "/api/browser/organizations/{org}/workspaces/{workspace}/cloud/binding/{agent_id}", 200 "Binding verified and saved; fresh step-up required" => dto::CloudBinding,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("agent_id" = Uuid, Path)), request_body(content = dto::CloudBindingPut), security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(delete_cloud_binding, delete "/api/browser/organizations/{org}/workspaces/{workspace}/cloud/binding/{agent_id}", 204 "Binding cleared and Agent Credential revoked",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("agent_id" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(get_cloud_webhook, get "/api/browser/organizations/{org}/cloud/webhooks/{machine_id}", 200 "Public webhook URL and secret configuration status" => dto::CloudWebhookConfig,
    params(("org" = Uuid, Path), ("machine_id" = Uuid, Path)), security(("browser_session" = [])));
json_endpoint!(put_cloud_webhook_secret, put "/api/browser/organizations/{org}/cloud/webhooks/{machine_id}", 200 "Signing secret returned once; fresh step-up required" => dto::CloudWebhookSecretIssued,
    params(("org" = Uuid, Path), ("machine_id" = Uuid, Path)), request_body(content = dto::CloudWebhookSecretPut), security(("browser_session" = [], "origin" = [], "csrf" = [])));

#[utoipa::path(post, path = "/api/cloud-agents/webhooks/{machine_id}", operation_id = "receive_cloud_agent_webhook",
    params(("machine_id" = Uuid, Path), ("webhook-id" = String, Header),
        ("webhook-timestamp" = String, Header), ("webhook-signature" = String, Header)),
    request_body(content = Object, description = "Provider event; the original bytes are signature-verified"),
    responses((status = 204, description = "Verified delivery accepted or already seen"),
        (status = "default", description = "Webhook rejected", body = AuthFailure)))]
#[allow(dead_code)]
fn receive_cloud_agent_webhook() {}
