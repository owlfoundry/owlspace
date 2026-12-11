use crate::{
    auth::AuthFailure,
    auth_openapi::{endpoint, json_endpoint},
    webhooks as dto,
};

macro_rules! operations {
    (($list:ident, $create:ident, $get:ident, $update:ident, $delete:ident, $deliveries:ident),
     ($list_path:literal, $item_path:literal, $deliveries_path:literal), ($($scope:tt),+)) => {
        json_endpoint!($list, get $list_path, 200 "Registrations in this scope and the event catalog" => dto::OutboundWebhooksResponse,
            params($($scope),+), security(("browser_session" = [])));
        json_endpoint!($create, post $list_path, 201 "Webhook created" => dto::OutboundWebhook,
            params($($scope),+), request_body(content = dto::CreateOutboundWebhook), security(("browser_session" = [], "origin" = [], "csrf" = [])));
        json_endpoint!($get, get $item_path, 200 "Webhook registration" => dto::OutboundWebhook,
            params($($scope),+, ("webhook" = Uuid, Path)), security(("browser_session" = [])));
        json_endpoint!($update, patch $item_path, 200 "Webhook updated" => dto::OutboundWebhook,
            params($($scope),+, ("webhook" = Uuid, Path)), request_body(content = dto::UpdateOutboundWebhook), security(("browser_session" = [], "origin" = [], "csrf" = [])));
        endpoint!($delete, delete $item_path, 204 "Webhook and its delivery history deleted",
            params($($scope),+, ("webhook" = Uuid, Path), ("expected_revision" = i64, Query)), security(("browser_session" = [], "origin" = [], "csrf" = [])));
        json_endpoint!($deliveries, get $deliveries_path, 200 "Redacted delivery history, newest first" => dto::WebhookDeliveriesResponse,
            params($($scope),+, ("webhook" = Uuid, Path), ("cursor" = Option<String>, Query), ("limit" = Option<i64>, Query, minimum = 1, maximum = 100)), security(("browser_session" = [])));
    };
}

pub(crate) mod organization {
    use super::{AuthFailure, dto, endpoint, json_endpoint};

    operations!(
        (
            list_organization_webhooks,
            create_organization_webhook,
            get_organization_webhook,
            update_organization_webhook,
            delete_organization_webhook,
            list_organization_webhook_deliveries
        ),
        (
            "/api/browser/v1/organizations/{org}/webhooks",
            "/api/browser/v1/organizations/{org}/webhooks/{webhook}",
            "/api/browser/v1/organizations/{org}/webhooks/{webhook}/deliveries"
        ),
        (("org" = Uuid, Path))
    );
}

pub(crate) mod workspace {
    use super::{AuthFailure, dto, endpoint, json_endpoint};
    use utoipa::OpenApi;

    operations!(
        (
            list_workspace_webhooks,
            create_workspace_webhook,
            get_workspace_webhook,
            update_workspace_webhook,
            delete_workspace_webhook,
            list_workspace_webhook_deliveries
        ),
        (
            "/webhooks",
            "/webhooks/{webhook}",
            "/webhooks/{webhook}/deliveries"
        ),
        (("org" = Uuid, Path), ("workspace" = Uuid, Path))
    );

    json_endpoint!(get_workspace_webhook_inheritance, get "/webhook-inheritance", 200 "Workspace inheritance setting" => dto::WebhookInheritance,
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path)), security(("browser_session" = [])));
    json_endpoint!(set_workspace_webhook_inheritance, put "/webhook-inheritance", 200 "Workspace inheritance setting replaced" => dto::WebhookInheritance,
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path)), request_body(content = dto::SetWebhookInheritance), security(("browser_session" = [], "origin" = [], "csrf" = [])));

    #[derive(OpenApi)]
    #[openapi(paths(
        list_workspace_webhooks,
        create_workspace_webhook,
        get_workspace_webhook,
        update_workspace_webhook,
        delete_workspace_webhook,
        list_workspace_webhook_deliveries,
        get_workspace_webhook_inheritance,
        set_workspace_webhook_inheritance
    ))]
    pub(crate) struct WorkspaceWebhooks;
}
