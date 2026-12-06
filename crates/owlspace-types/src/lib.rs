//! Canonical HTTP DTOs, WebSocket frame schemas, and OpenAPI contracts for OwlSpace.

use serde::{Deserialize, Serialize};
use utoipa::{OpenApi, ToSchema};

/// Deployment tenancy mode advertised by Browser capability discovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TenancyMode {
    /// Fixed single-organization mode used by the open-source binary.
    SingleOrganization,
    /// Multi-organization mode enabled by B2B wrappers.
    MultiOrganization,
}

/// Health or readiness probe response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct HealthResponse {
    /// Service health status (`ok`).
    pub status: String,
    /// Active server mode (`gateway`, `core`, or `all`).
    pub mode: String,
}

/// Caller-scoped neutral extension surface descriptor returned by capability discovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ExtensionSurface {
    /// Stable identifier of the extension surface.
    pub surface_id: String,
    /// Human-readable navigation label.
    pub label: String,
    /// Same-origin route path for the surface.
    pub href: String,
}

/// Browser capability discovery payload (`GET /api/browser/v1/capabilities`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CapabilitiesResponse {
    /// Active deployment tenancy mode.
    pub tenancy_mode: TenancyMode,
    /// Whether local email+password authentication is enabled.
    pub auth_local_password: bool,
    /// Whether OwlAuth OIDC authentication is enabled.
    pub auth_owlauth: bool,
    /// Authorized extension surfaces for the current caller.
    pub surfaces: Vec<ExtensionSurface>,
}

/// Browser WebSocket invalidation hint frame (`{ scope, seq }`).
///
/// Registered in the Browser OpenAPI `components.schemas` so `openapi-typescript`
/// emits both HTTP paths and Browser WS types in a single pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct BrowserWsHint {
    /// Workspace or board scope invalidated by the event.
    pub scope: String,
    /// Monotonic workspace event sequence number.
    pub seq: u64,
}

/// Request body for `POST /internal/v1/jobs/tick`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InternalTickRequest {
    /// Optional bounded batch size override.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_batch_size: Option<u32>,
}

/// Response body for `POST /internal/v1/jobs/tick` and `POST /internal/v1/jobs/maintenance`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InternalJobResponse {
    /// Number of due items processed during this invocation.
    pub processed: u64,
    /// Earliest future RFC 3339 wake deadline if pending scheduled work remains.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_wake_at: Option<String>,
}

/// Internal push request sent from Core to the Thin WS Gateway (`POST /internal/v1/ws/push`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct GatewayPushRequest {
    /// Target Workspace identifier.
    pub workspace_id: String,
    /// Target browser member identifiers to notify.
    pub member_ids: Vec<String>,
    /// Invalidation hint payload forwarded to matching browser sockets.
    pub hint: BrowserWsHint,
}

/// Response body returned by the Thin WS Gateway for `POST /internal/v1/ws/push`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct GatewayPushResponse {
    /// Number of connected sockets that received the push frame.
    pub delivered: u32,
}

mod openapi_paths {
    use super::{
        CapabilitiesResponse, GatewayPushRequest, GatewayPushResponse, HealthResponse,
        InternalJobResponse, InternalTickRequest,
    };

    #[utoipa::path(
        get,
        path = "/healthz",
        tag = "browser",
        responses(
            (status = 200, description = "Service is healthy", body = HealthResponse)
        )
    )]
    #[allow(dead_code)]
    fn healthz() {}

    #[utoipa::path(
        get,
        path = "/api/browser/v1/capabilities",
        tag = "browser",
        responses(
            (status = 200, description = "Deployment capabilities", body = CapabilitiesResponse)
        )
    )]
    #[allow(dead_code)]
    fn browser_capabilities() {}

    #[utoipa::path(
        post,
        path = "/internal/v1/jobs/tick",
        tag = "internal",
        request_body = InternalTickRequest,
        responses(
            (status = 200, description = "Due job tick completed", body = InternalJobResponse)
        )
    )]
    #[allow(dead_code)]
    fn internal_jobs_tick() {}

    #[utoipa::path(
        post,
        path = "/internal/v1/jobs/maintenance",
        tag = "internal",
        responses(
            (status = 200, description = "Maintenance sweep completed", body = InternalJobResponse)
        )
    )]
    #[allow(dead_code)]
    fn internal_jobs_maintenance() {}

    #[utoipa::path(
        post,
        path = "/internal/v1/ws/push",
        tag = "internal",
        request_body = GatewayPushRequest,
        responses(
            (status = 200, description = "Push frame processed", body = GatewayPushResponse)
        )
    )]
    #[allow(dead_code)]
    fn internal_ws_push() {}
}

/// Browser OpenAPI 3.1 contract consumed by the embedded PWA.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "OwlSpace Browser API",
        version = "0.0.0-dev",
        description = "Same-origin Browser HTTP contract and WebSocket hint schemas for the OwlSpace PWA."
    ),
    paths(openapi_paths::healthz, openapi_paths::browser_capabilities,),
    components(schemas(
        TenancyMode,
        HealthResponse,
        ExtensionSurface,
        CapabilitiesResponse,
        BrowserWsHint,
    ))
)]
pub struct BrowserOpenApi;

/// Internal Gateway/Core OpenAPI 3.1 contract consumed by the Cloudflare Worker adapter.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "OwlSpace Internal Gateway/Core API",
        version = "0.0.0-dev",
        description = "Authenticated internal Gateway, scheduler, and Core HTTP contract."
    ),
    paths(
        openapi_paths::internal_jobs_tick,
        openapi_paths::internal_jobs_maintenance,
        openapi_paths::internal_ws_push,
    ),
    components(schemas(
        BrowserWsHint,
        InternalTickRequest,
        InternalJobResponse,
        GatewayPushRequest,
        GatewayPushResponse,
    ))
)]
pub struct InternalOpenApi;

/// Export the Browser OpenAPI 3.1 document with explicit plane metadata.
///
/// # Panics
///
/// Panics only if serializing the in-memory `utoipa` OpenAPI struct fails, which
/// cannot occur for valid schema definitions.
#[must_use]
pub fn browser_openapi_json() -> serde_json::Value {
    let mut value =
        serde_json::to_value(BrowserOpenApi::openapi()).expect("serialize browser openapi");
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "x-owlspace-plane".to_owned(),
            serde_json::Value::String("browser".to_owned()),
        );
    }
    value
}

/// Export the Internal Gateway/Core OpenAPI 3.1 document with explicit plane metadata.
///
/// # Panics
///
/// Panics only if serializing the in-memory `utoipa` OpenAPI struct fails, which
/// cannot occur for valid schema definitions.
#[must_use]
pub fn internal_openapi_json() -> serde_json::Value {
    let mut value =
        serde_json::to_value(InternalOpenApi::openapi()).expect("serialize internal openapi");
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "x-owlspace-plane".to_owned(),
            serde_json::Value::String("internal".to_owned()),
        );
    }
    value
}

#[cfg(test)]
mod tests {
    use super::{browser_openapi_json, internal_openapi_json};

    #[test]
    fn browser_contract_isolates_internal_paths_and_includes_ws_hint() {
        let doc = browser_openapi_json();
        assert_eq!(doc["x-owlspace-plane"], "browser");
        let paths = doc["paths"].as_object().expect("paths object");
        assert!(paths.contains_key("/api/browser/v1/capabilities"));
        assert!(paths.keys().all(|path| !path.starts_with("/internal/")));
        assert!(paths.keys().all(|path| !path.starts_with("/api/machine/")));

        let schemas = doc["components"]["schemas"]
            .as_object()
            .expect("schemas object");
        assert!(schemas.contains_key("BrowserWsHint"));
    }

    #[test]
    fn internal_contract_isolates_browser_paths() {
        let doc = internal_openapi_json();
        assert_eq!(doc["x-owlspace-plane"], "internal");
        let paths = doc["paths"].as_object().expect("paths object");
        assert!(paths.contains_key("/internal/v1/jobs/tick"));
        assert!(paths.contains_key("/internal/v1/jobs/maintenance"));
        assert!(paths.contains_key("/internal/v1/ws/push"));
        assert!(paths.keys().all(|path| !path.starts_with("/api/browser/")));
    }
}
