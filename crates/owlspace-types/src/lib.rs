//! Canonical HTTP DTOs, WebSocket frame schemas, and OpenAPI contracts for OwlSpace.

pub mod administration;
mod administration_openapi;
pub mod auth;
mod auth_openapi;
pub mod automation;
mod automation_openapi;
pub mod channels;
mod channels_openapi;
pub mod cloud_agents;
mod cloud_agents_openapi;
pub mod connectors;
mod connectors_openapi;
pub mod discussion;
pub mod dispatch;
mod dispatch_openapi;
pub mod files;
mod files_openapi;
pub mod fleet;
mod fleet_openapi;
pub mod identity;
mod identity_openapi;
mod instruction_openapi;
/// Itemized Instructions and mutation contracts.
pub mod instructions;
pub mod kanban;
mod kanban_openapi;
pub mod mcp;
pub mod memory;
mod memory_openapi;
pub mod pages;
pub mod portable_path;
pub mod runtime_accounts;
pub mod skills;
mod skills_openapi;
pub mod webhooks;
mod webhooks_openapi;
pub mod ws;
pub use ws::{GatewayPushRequest, GatewayPushResponse};

use auth_openapi::BrowserProofSchemes;
use fleet_openapi::FleetBearerSchemes;
use serde::{Deserialize, Serialize};
use utoipa::{
    Modify, OpenApi, ToSchema,
    openapi::security::{Http, HttpAuthScheme, SecurityScheme},
};
use uuid::Uuid;

/// Deployment tenancy mode advertised by capability discovery.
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

/// Neutral API extension descriptor shared by Browser and Machine discovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ApiCapability {
    /// Stable capability identifier.
    pub id: String,
    /// Origin-relative path where the extension API is mounted.
    pub base_path: String,
}

/// Scope of an extension UI surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceScope {
    /// Account UI.
    Account,
    /// Organization UI.
    Organization,
    /// Workspace UI.
    Workspace,
}

/// Contextual action advertised with an extension surface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ExtensionContextAction {
    /// Stable neutral context identifier (for example, `seats`, `workspaces`, `storage`, `pages_ttl`, `pages_count`, `schedule_interval`).
    pub context: String,
    /// Human-readable action label.
    pub label: String,
    /// Same-origin route path for this contextual action.
    pub href: String,
}

/// Caller-scoped extension surface descriptor returned by Browser discovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ExtensionSurface {
    /// Stable identifier of the extension surface.
    pub surface_id: String,
    /// Scope in which the UI renders the surface.
    pub scope: SurfaceScope,
    /// Organization or Workspace identity for tenant-specific placement. Omit for account surfaces.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope_id: Option<Uuid>,
    /// Navigation slot identifier.
    pub slot: String,
    /// Human-readable navigation label.
    pub label: String,
    /// Same-origin route path for the surface.
    pub href: String,
    /// Optional concise badge label rendered alongside the navigation item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    /// Optional semantic tone for the badge (`neutral`, `accent`, or `warning`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge_tone: Option<String>,
    /// Actions for specific contexts in the surface's scope.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context_actions: Vec<ExtensionContextAction>,
}

/// Caller-scoped label for one Organization in Browser discovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct OrganizationBadge {
    pub organization_id: Uuid,
    pub label: String,
    /// Optional semantic tone, such as `neutral`, `accent`, or `warning`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action_label: Option<String>,
    /// Same-origin absolute path, under the same rules as an extension surface.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action_href: Option<String>,
}

/// Caller-scoped notice returned by Browser discovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct DeploymentNotice {
    /// Stable notice identifier, also used for local dismissal.
    pub notice_id: String,
    /// Severity of the banner.
    pub severity: String,
    /// Human-readable banner message.
    pub message: String,
    /// Optional link associated with the notice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    /// Whether the user may dismiss the notice.
    pub dismissible: bool,
}

/// Neutral fields shared by Browser and Machine capability discovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct DeploymentCapabilities {
    /// Active deployment tenancy mode.
    pub tenancy_mode: TenancyMode,
    /// Whether local email and password authentication is enabled.
    pub auth_local_password: bool,
    /// Whether OwlAuth authentication is enabled.
    pub auth_owlauth: bool,
    /// Neutral API extensions enabled by this deployment.
    pub api_capabilities: Vec<ApiCapability>,
}

/// Release distribution selected by the deployment for Browser enrollment instructions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CliInstallSource {
    Github,
    Cdn,
    Mirror,
}

/// Typed CLI installation guidance. This never supplies an executable script or command template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CliInstall {
    pub source: CliInstallSource,
    /// HTTPS mirror root for the scripts and release assets; present only for Mirror.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    pub auto_upgrade: bool,
}

/// Browser capability discovery payload (`GET /api/browser/capabilities`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CapabilitiesResponse {
    /// Neutral deployment capabilities.
    #[serde(flatten)]
    pub deployment: DeploymentCapabilities,
    /// Whether this deployment accepts public local email and password signup.
    pub auth_local_signup: bool,
    /// Whether permanent files and discussion attachments have a payload store.
    pub space_files_enabled: bool,
    /// Authorized extension surfaces for the current caller.
    pub surfaces: Vec<ExtensionSurface>,
    /// Authorized Organization labels for the current caller.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub organization_badges: Vec<OrganizationBadge>,
    /// Active deployment banners for the current caller.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notices: Option<Vec<DeploymentNotice>>,
    /// VAPID application-server public key when this deployment enables Web Push.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_push_vapid_public_key: Option<String>,
    /// Optional CLI installation preset for this deployment's Browser UI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cli_install: Option<CliInstall>,
}

/// Machine capability discovery payload (`GET /api/machine/capabilities`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct MachineCapabilitiesResponse {
    /// Neutral deployment capabilities.
    #[serde(flatten)]
    pub deployment: DeploymentCapabilities,
    /// Absolute endpoint URL when Remote MCP is available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp_url: Option<String>,
}

/// Browser WebSocket invalidation hint frame (`{ scope, seq }`).
///
/// Registered in the Browser OpenAPI `components.schemas` so `openapi-typescript`
/// emits both HTTP paths and Browser WS types in a single pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct BrowserWsHint {
    /// Workspace or board scope invalidated by the event.
    pub scope: String,
    /// Monotonic workspace event sequence number for public Workspace/Board scopes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
}

/// A replayable, Workspace-authorized event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct WorkspaceEvent {
    pub seq: u64,
    pub event_id: Uuid,
    pub event_type: String,
    pub resource_kind: String,
    pub resource_id: Uuid,
    pub resource_revision: Option<i64>,
    pub actor_kind: String,
    pub actor_id: Option<Uuid>,
    pub audit_event_id: Option<Uuid>,
    pub correlation_id: Option<Uuid>,
    pub causation_id: Option<Uuid>,
    pub payload: serde_json::Value,
    #[schema(format = DateTime)]
    pub occurred_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct WorkspaceEventsResponse {
    pub events: Vec<WorkspaceEvent>,
    pub pruned_before_seq: u64,
    pub last_seq: u64,
    pub next_cursor: String,
    pub snapshot_cursor: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotificationCategory {
    NeedsAction,
    Mention,
    System,
    Update,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InboxNotice {
    pub id: Uuid,
    pub category: NotificationCategory,
    pub reason: String,
    pub anchor_kind: String,
    pub anchor_id: Uuid,
    pub source_kind: String,
    pub source_id: Uuid,
    pub gate_id: Option<Uuid>,
    pub message_id: Option<Uuid>,
    pub comment_id: Option<Uuid>,
    #[schema(format = DateTime)]
    pub resolved_at: Option<String>,
    pub title: Option<String>,
    pub body: Option<String>,
    #[schema(format = DateTime)]
    pub created_at: String,
    #[schema(format = DateTime)]
    pub read_at: Option<String>,
    #[schema(format = DateTime)]
    pub archived_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InboxGroup {
    pub anchor_kind: String,
    pub anchor_id: Uuid,
    pub category: NotificationCategory,
    pub done: bool,
    pub notices: Vec<InboxNotice>,
    pub has_more_notices: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_number: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InboxResponse {
    pub groups: Vec<InboxGroup>,
    pub next_cursor: Option<String>,
    pub unread_group_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InboxSectionGroup {
    pub anchor_kind: String,
    pub anchor_id: Uuid,
    pub category: NotificationCategory,
    pub total_notices: u64,
    pub unread_notices: u64,
    pub latest_notice: InboxNotice,
    pub card_number: Option<u64>,
    pub card_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InboxSection {
    pub category: NotificationCategory,
    pub total_groups: u64,
    pub unread_groups: u64,
    pub groups: Vec<InboxSectionGroup>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InboxSectionsResponse {
    pub unread_group_count: u64,
    pub sections: Vec<InboxSection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InboxNoticesResponse {
    pub notices: Vec<InboxNotice>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationIdsRequest {
    #[schema(min_items = 1, max_items = 100)]
    pub notification_ids: Vec<Uuid>,
}

#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PushSubscriptionKeys {
    pub p256dh: String,
    pub auth: String,
}

#[derive(Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PushSubscriptionRequest {
    #[schema(max_length = 2048)]
    pub endpoint: String,
    pub keys: PushSubscriptionKeys,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PushSubscriptionReceipt {
    pub id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PushSubscriptionsResponse {
    pub subscriptions: Vec<PushSubscriptionReceipt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[allow(clippy::struct_excessive_bools)] // Independent Web Push category toggles.
pub struct NotificationPreferences {
    pub push_needs_action: bool,
    pub push_mention: bool,
    pub push_system: bool,
    pub push_update: bool,
    #[serde(default)]
    pub appear_offline: bool,
}

impl Default for NotificationPreferences {
    fn default() -> Self {
        Self {
            push_needs_action: true,
            push_mention: true,
            push_system: false,
            push_update: false,
            appear_offline: false,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationPreferencesPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub push_needs_action: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub push_mention: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub push_system: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub push_update: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub appear_offline: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HumanPresence {
    Online,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct WorkspaceHuman {
    #[schema(required = true)]
    pub avatar_url: Option<String>,
    pub account_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub principal_id: Option<Uuid>,
    pub display_name: String,
    pub presence: HumanPresence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct WorkspaceHumanRoster {
    pub members: Vec<WorkspaceHuman>,
    pub next_cursor: Option<Uuid>,
}

/// Optional request body for `POST /internal/jobs/tick` and `POST /internal/jobs/maintenance`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InternalTickRequest {
    /// Per-consumer batch size; defaults to 100 and caps at 1000.
    #[schema(minimum = 1)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_batch_size: Option<u32>,
}

/// Response body for `POST /internal/jobs/tick` and `POST /internal/jobs/maintenance`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct InternalJobResponse {
    /// Number of items processed during this invocation, including maintenance when applicable.
    pub processed: u64,
    /// Earliest UTC RFC 3339 wake deadline, including work due now; null when none remains.
    #[schema(required = true, format = DateTime)]
    pub next_wake_at: Option<String>,
}

mod openapi_paths {
    use super::{
        CapabilitiesResponse, HealthResponse, InboxNoticesResponse, InboxResponse,
        InboxSectionsResponse, InternalJobResponse, InternalTickRequest,
        MachineCapabilitiesResponse, NotificationCategory, NotificationIdsRequest,
        NotificationPreferences, NotificationPreferencesPatch, PushSubscriptionReceipt,
        PushSubscriptionRequest, PushSubscriptionsResponse, WorkspaceEventsResponse,
        WorkspaceHumanRoster, auth::AuthFailure,
    };
    #[utoipa::path(
        get,
        path = "/api/browser/organizations/{org}/workspaces/{workspace}/events",
        tag = "browser",
        params(("org" = Uuid, Path, description = "Organization"), ("workspace" = Uuid, Path, description = "Workspace"), ("cursor" = Option<String>, Query), ("since_seq" = Option<u64>, Query), ("limit" = Option<u32>, Query), ("resource_kind" = Option<String>, Query), ("event_type" = Option<String>, Query)),
        security(("browser_session" = [])),
        responses((status = 200, body = WorkspaceEventsResponse), (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure), (status = 410, body = AuthFailure, description = "Replay cursor expired; read a fresh snapshot"))
    )]
    #[allow(dead_code)]
    fn workspace_events() {}

    #[utoipa::path(
        get,
        path = "/api/browser/organizations/{org}/workspaces/{workspace}/inbox",
        tag = "browser",
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("cursor" = Option<String>, Query), ("done" = Option<bool>, Query), ("category" = Option<NotificationCategory>, Query), ("limit" = Option<u32>, Query)),
        security(("browser_session" = [])),
        responses((status = 200, body = InboxResponse), (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure))
    )]
    #[allow(dead_code)]
    fn inbox() {}

    #[utoipa::path(
        get,
        path = "/api/browser/organizations/{org}/workspaces/{workspace}/inbox/sections",
        tag = "browser",
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("category" = Option<NotificationCategory>, Query), ("cursor" = Option<String>, Query, description = "Requires a category"), ("unread_only" = Option<bool>, Query), ("limit" = Option<u16>, Query)),
        security(("browser_session" = [])),
        responses((status = 200, body = InboxSectionsResponse), (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure))
    )]
    #[allow(dead_code)]
    fn inbox_sections() {}

    #[utoipa::path(
        get,
        path = "/api/browser/organizations/{org}/workspaces/{workspace}/inbox/notices",
        tag = "browser",
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("anchor_kind" = String, Query), ("anchor_id" = Uuid, Query), ("cursor" = Option<String>, Query), ("done" = Option<bool>, Query), ("category" = Option<NotificationCategory>, Query), ("limit" = Option<u32>, Query), ("unread_only" = Option<bool>, Query)),
        security(("browser_session" = [])),
        responses((status = 200, body = InboxNoticesResponse), (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure))
    )]
    #[allow(dead_code)]
    fn inbox_notices() {}

    #[utoipa::path(
        post,
        path = "/api/browser/organizations/{org}/workspaces/{workspace}/inbox/read",
        tag = "browser",
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
        security(("browser_session" = [], "origin" = [], "csrf" = [])),
        request_body = NotificationIdsRequest,
        responses((status = 204), (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure))
    )]
    #[allow(dead_code)]
    fn inbox_read() {}

    #[utoipa::path(
        post,
        path = "/api/browser/organizations/{org}/workspaces/{workspace}/inbox/done",
        tag = "browser",
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
        security(("browser_session" = [], "origin" = [], "csrf" = [])),
        request_body = NotificationIdsRequest,
        responses((status = 204), (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure))
    )]
    #[allow(dead_code)]
    fn inbox_done() {}

    #[utoipa::path(
        post,
        path = "/api/browser/organizations/{org}/workspaces/{workspace}/inbox/reopen",
        tag = "browser",
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
        security(("browser_session" = [], "origin" = [], "csrf" = [])),
        request_body = NotificationIdsRequest,
        responses((status = 204), (status = 400, body = AuthFailure), (status = 401, body = AuthFailure), (status = 403, body = AuthFailure))
    )]
    #[allow(dead_code)]
    fn inbox_reopen() {}

    #[utoipa::path(
        get,
        path = "/api/browser/notification-preferences",
        tag = "browser",
        security(("browser_session" = [])),
        responses((status = 200, body = NotificationPreferences), (status = 401), (status = 403))
    )]
    #[allow(dead_code)]
    fn notification_preferences() {}

    #[utoipa::path(
        get, path = "/api/browser/push-subscriptions", tag = "browser",
        security(("browser_session" = [])),
        responses((status = 200, body = PushSubscriptionsResponse), (status = 401), (status = 403))
    )]
    #[allow(dead_code)]
    fn push_subscriptions() {}

    #[utoipa::path(
        put, path = "/api/browser/push-subscriptions", tag = "browser",
        security(("browser_session" = [], "origin" = [], "csrf" = [])), request_body = PushSubscriptionRequest,
        responses((status = 200, body = PushSubscriptionReceipt), (status = 400), (status = 401), (status = 403), (status = 404), (status = 409))
    )]
    #[allow(dead_code)]
    fn put_push_subscription() {}

    #[utoipa::path(
        delete, path = "/api/browser/push-subscriptions", tag = "browser",
        security(("browser_session" = [], "origin" = [], "csrf" = [])), request_body = PushSubscriptionReceipt,
        responses((status = 204), (status = 401), (status = 403))
    )]
    #[allow(dead_code)]
    fn delete_push_subscription() {}

    #[utoipa::path(
        get,
        path = "/api/browser/organizations/{org}/workspaces/{workspace}/members",
        tag = "browser",
        params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("limit" = Option<u32>, Query), ("cursor" = Option<Uuid>, Query)),
        security(("browser_session" = [])),
        responses((status = 200, body = WorkspaceHumanRoster), (status = 400, body = AuthFailure), (status = 401), (status = 403))
    )]
    #[allow(dead_code)]
    fn workspace_human_roster() {}

    #[utoipa::path(
        patch,
        path = "/api/browser/notification-preferences",
        tag = "browser",
        security(("browser_session" = [], "origin" = [], "csrf" = [])),
        request_body = NotificationPreferencesPatch,
        responses((status = 200, body = NotificationPreferences), (status = 401), (status = 403))
    )]
    #[allow(dead_code)]
    fn update_notification_preferences() {}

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
        path = "/api/browser/capabilities",
        tag = "browser",
        responses(
            (status = 200, description = "Deployment capabilities", body = CapabilitiesResponse)
        )
    )]
    #[allow(dead_code)]
    fn browser_capabilities() {}

    #[utoipa::path(
        get,
        path = "/api/machine/capabilities",
        tag = "machine",
        responses(
            (status = 200, description = "Deployment capabilities", body = MachineCapabilitiesResponse)
        )
    )]
    #[allow(dead_code)]
    fn machine_capabilities() {}

    #[utoipa::path(
        post,
        path = "/internal/jobs/tick",
        tag = "internal",
        request_body = Option<InternalTickRequest>,
        security(("internal_bearer" = [])),
        responses(
            (status = 200, description = "Due job tick completed", body = InternalJobResponse,
                headers(("X-OwlSpace-Next-Wake-At" = String, description = "Earliest UTC RFC 3339 deadline, when present"))),
            (status = 400, description = "Invalid job request or batch size"),
            (status = 401, description = "Missing or invalid private Bearer credential"),
            (status = 503, description = "Core job execution failed; retry with backoff")
        )
    )]
    #[allow(dead_code)]
    fn internal_jobs_tick() {}

    #[utoipa::path(
        post,
        path = "/internal/jobs/maintenance",
        tag = "internal",
        request_body = Option<InternalTickRequest>,
        security(("internal_bearer" = [])),
        responses(
            (status = 200, description = "Maintenance sweep completed", body = InternalJobResponse,
                headers(("X-OwlSpace-Next-Wake-At" = String, description = "Earliest UTC RFC 3339 deadline, when present"))),
            (status = 400, description = "Invalid job request or batch size"),
            (status = 401, description = "Missing or invalid private Bearer credential"),
            (status = 503, description = "Core job execution failed; retry with backoff")
        )
    )]
    #[allow(dead_code)]
    fn internal_jobs_maintenance() {}
}

/// Browser OpenAPI 3.1 contract consumed by the embedded PWA.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "OwlSpace Browser API",
        description = "Same-origin Browser HTTP contract and WebSocket hint schemas for the OwlSpace PWA."
    ),
    paths(openapi_paths::healthz, openapi_paths::browser_capabilities,
        openapi_paths::workspace_events, openapi_paths::inbox, openapi_paths::inbox_sections, openapi_paths::inbox_notices,
        openapi_paths::inbox_read, openapi_paths::inbox_done, openapi_paths::inbox_reopen,
        openapi_paths::notification_preferences, openapi_paths::update_notification_preferences,
        openapi_paths::push_subscriptions, openapi_paths::put_push_subscription, openapi_paths::delete_push_subscription,
        openapi_paths::workspace_human_roster,
        administration_openapi::update_profile,
        administration_openapi::create_organization,
        administration_openapi::rename_organization,
        administration_openapi::list_organization_members,
        administration_openapi::set_organization_member,
        administration_openapi::remove_organization_member,
        administration_openapi::create_workspace,
        administration_openapi::update_workspace,
        administration_openapi::archive_workspace,
        administration_openapi::reopen_workspace,
        administration_openapi::delete_workspace,
        administration_openapi::list_workspace_memberships,
        administration_openapi::set_workspace_membership,
        administration_openapi::remove_workspace_membership,
        administration_openapi::list_workspace_groups,
        administration_openapi::create_workspace_group,
        administration_openapi::rename_workspace_group,
        administration_openapi::delete_workspace_group,
        administration_openapi::add_group_principal,
        administration_openapi::remove_group_principal,
        administration_openapi::list_organization_invites,
        administration_openapi::revoke_organization_invite,
        administration_openapi::mint_organization_invite,
        administration_openapi::list_workspace_invites,
        administration_openapi::revoke_workspace_invite,
        administration_openapi::mint_workspace_invite,
        administration_openapi::preview_invite,
        auth_openapi::setup, auth_openapi::setup_available, ws::browser_socket,
        auth_openapi::local_login, auth_openapi::local_signup, auth_openapi::register_with_invite,
        auth_openapi::accept_invite, auth_openapi::read_session, auth_openapi::renew_session, auth_openapi::logout,
        auth_openapi::change_password, auth_openapi::complete_password_reset,
        auth_openapi::account_avatar, auth_openapi::owner_create_account, auth_openapi::owner_issue_reset, auth_openapi::owner_list_accounts,
        auth_openapi::owner_disable_account, auth_openapi::owner_restore_account, auth_openapi::owner_revoke_account_sessions,
        auth_openapi::owlauth_config, auth_openapi::owlauth_start, auth_openapi::owlauth_callback,
        auth_openapi::mint_pat, auth_openapi::mint_code, auth_openapi::list_pat_credentials,
        auth_openapi::revoke_pat, auth_openapi::cancel_code,
        auth_openapi::prepare_oauth_consent, auth_openapi::decide_oauth_consent,
        auth_openapi::list_oauth_grants, auth_openapi::revoke_oauth_grant,
        cloud_agents_openapi::list_cloud_connections,
        cloud_agents_openapi::create_cloud_connection,
        cloud_agents_openapi::update_cloud_connection,
        cloud_agents_openapi::disconnect_cloud_connection,
        cloud_agents_openapi::get_cloud_catalog,
        cloud_agents_openapi::refresh_cloud_catalog,
        cloud_agents_openapi::create_cloud_agent,
        cloud_agents_openapi::get_cloud_binding,
        cloud_agents_openapi::put_cloud_binding,
        cloud_agents_openapi::delete_cloud_binding,
        cloud_agents_openapi::get_cloud_webhook,
        cloud_agents_openapi::put_cloud_webhook_secret,
        fleet_openapi::issue_enrollment,
        fleet_openapi::enrollment_receipt,
        fleet_openapi::list_organization_machines,
        fleet_openapi::list_workspace_machines,
        fleet_openapi::list_workspace_agents,
        fleet_openapi::get_machine,
        fleet_openapi::retire_machine,
        fleet_openapi::revoke_machine,
        fleet_openapi::get_binding,
        fleet_openapi::attach_machine,
        fleet_openapi::detach_machine,
        fleet_openapi::set_default_agent,
        fleet_openapi::list_agents,
        fleet_openapi::get_agent,
        fleet_openapi::register_agent,
        fleet_openapi::issue_agent_connect_code,
        fleet_openapi::issue_auto_connect,
        fleet_openapi::replace_agent_connect_code,
        fleet_openapi::remove_agent,
        fleet_openapi::replace_agent_credential,
        fleet_openapi::revoke_agent,
        fleet_openapi::get_agent_instructions,
        fleet_openapi::set_agent_instructions,
        fleet_openapi::set_agent_runtime_config,
        fleet_openapi::runtime_option_catalog,
        fleet_openapi::refresh_runtime_option_catalog,
        fleet_openapi::runtime_accounts,
        fleet_openapi::agent_runtime_usage,
        fleet_openapi::set_runtime_usage_sharing,
        fleet_openapi::set_runtime_account_policy,
        fleet_openapi::start_runtime_login,
        fleet_openapi::renew_runtime_login,
        fleet_openapi::cancel_runtime_login,
        fleet_openapi::get_machine_instructions,
        fleet_openapi::set_machine_instructions,
        fleet_openapi::grant_group_machine,
        fleet_openapi::remove_group_machine,
        instruction_openapi::list_organization_instructions,
        instruction_openapi::create_organization_instruction,
        instruction_openapi::update_organization_instruction,
        instruction_openapi::delete_organization_instruction,
        instruction_openapi::list_workspace_instructions,
        instruction_openapi::create_workspace_instruction,
        instruction_openapi::update_workspace_instruction,
        instruction_openapi::delete_workspace_instruction,
        instruction_openapi::list_personal_instructions,
        instruction_openapi::create_personal_instruction,
        instruction_openapi::update_personal_instruction,
        instruction_openapi::delete_personal_instruction,
        memory_openapi::list_memory_files,
        memory_openapi::list_memory_files_at_organization,
        memory_openapi::get_memory_file,
        memory_openapi::get_memory_file_at_organization,
        memory_openapi::put_memory_file,
        memory_openapi::put_memory_file_at_organization,
        memory_openapi::delete_memory_file,
        memory_openapi::delete_memory_file_at_organization,
        skills_openapi::list_browser_skills,
        skills_openapi::list_browser_skills_at_organization,
        skills_openapi::get_browser_skill,
        skills_openapi::get_browser_skill_at_organization,
        skills_openapi::create_browser_skill,
        skills_openapi::create_browser_skill_at_organization,
        skills_openapi::update_browser_skill,
        skills_openapi::update_browser_skill_at_organization,
        skills_openapi::delete_browser_skill,
        skills_openapi::delete_browser_skill_at_organization,
        connectors_openapi::list_browser_connectors,
        connectors_openapi::detail_browser_connector,
        connectors_openapi::create_browser_connector,
        connectors_openapi::update_browser_connector,
        connectors_openapi::delete_browser_connector,
        connectors_openapi::refresh_browser_connector,
        connectors_openapi::list_browser_connectors_at_organization,
        connectors_openapi::detail_browser_connector_at_organization,
        connectors_openapi::create_browser_connector_at_organization,
        connectors_openapi::update_browser_connector_at_organization,
        connectors_openapi::delete_browser_connector_at_organization,
        connectors_openapi::refresh_browser_connector_at_organization,
        connectors_openapi::list_connector_presets,
        connectors_openapi::connector_oauth_callback,
        connectors_openapi::connector_oauth_start,
        connectors_openapi::connector_oauth_start_at_organization,
        connectors_openapi::connector_oauth_disconnect,
        connectors_openapi::connector_oauth_disconnect_at_organization,
        connectors_openapi::get_composio_config,
        connectors_openapi::put_composio_config,
        connectors_openapi::delete_composio_config,
        connectors_openapi::list_composio_toolkits,
        connectors_openapi::get_composio_toolkit,
        connectors_openapi::composio_callback,
        connectors_openapi::composio_check,
        connectors_openapi::composio_check_at_organization,
        fleet_openapi::get_agent_folders,
        fleet_openapi::set_agent_folders,
        dispatch_openapi::get_organization_loop_guard,
        dispatch_openapi::set_organization_loop_guard,
        webhooks_openapi::organization::list_organization_webhooks,
        webhooks_openapi::organization::create_organization_webhook,
        webhooks_openapi::organization::get_organization_webhook,
        webhooks_openapi::organization::update_organization_webhook,
        webhooks_openapi::organization::delete_organization_webhook,
        webhooks_openapi::organization::list_organization_webhook_deliveries,
        files_openapi::get_organization_usage,
        files_openapi::get_personal_file_usage,
        files_openapi::set_default_personal_file_quota,
        files_openapi::set_member_personal_file_quota,
        files_openapi::get_local_space_file_download,
    ),
    nest((path = "/api/browser/organizations/{org}", api = files_openapi::organization::OrganizationFiles),
        (path = "/api/browser/organizations/{org}/workspaces/{workspace}", api = files_openapi::browser::WorkspaceFiles),
        (path = "/api/browser/organizations/{org}/workspaces/{workspace}", api = kanban_openapi::browser::WorkspaceKanban),
        (path = "/api/browser/organizations/{org}/workspaces/{workspace}", api = channels_openapi::browser::WorkspaceChannels),
        (path = "/api/browser/organizations/{org}/workspaces/{workspace}", api = dispatch_openapi::browser::WorkspaceDispatch),
        (path = "/api/browser/organizations/{org}/workspaces/{workspace}", api = automation_openapi::browser::WorkspaceAutomation),
        (path = "/api/browser/organizations/{org}/workspaces/{workspace}", api = webhooks_openapi::workspace::WorkspaceWebhooks)),
    modifiers(&BrowserProofSchemes),
    components(schemas(
        channels::ChannelMemberKind,
        fleet::RuntimeCatalogHarness,
        discussion::AttachmentOwnerKind,
        connectors::ConnectorFilter,
        memory::MemoryScope,
        skills::SkillFilter,
        TenancyMode,
        HealthResponse,
        ApiCapability,
        DeploymentCapabilities,
        SurfaceScope,
        ExtensionSurface,
        ExtensionContextAction,
        OrganizationBadge,
        DeploymentNotice,
        CapabilitiesResponse,
        pages::PagesListResponse,
        pages::PagePublishRequest,
        pages::PagePublishResumeRequest,
        pages::PagePublishResponse,
        pages::PageConfigureRequest,
        pages::PageConfigureResponse,
        pages::PageUnpublishRequest,
        pages::PageUnpublishResponse,
        BrowserWsHint,
        WorkspaceEvent,
        WorkspaceEventsResponse,
        NotificationCategory,
        InboxNotice,
        InboxGroup,
        InboxResponse,
        InboxSectionGroup,
        InboxSection,
        InboxSectionsResponse,
        InboxNoticesResponse,
        NotificationIdsRequest,
        NotificationPreferences,
        NotificationPreferencesPatch,
    ))
)]
pub struct BrowserOpenApi;

/// Machine OpenAPI 3.1 contract for CLI and Machine clients.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "OwlSpace Machine API",
        description = "Machine and Agent HTTP contract."
    ),
    paths(
        identity_openapi::whoami,
        identity_openapi::members,
        identity_openapi::agents,
        identity_openapi::inbox,
        identity_openapi::inbox_notices,
        identity_openapi::inbox_read,
        identity_openapi::inbox_done,
        identity_openapi::inbox_reopen,
        openapi_paths::machine_capabilities, auth_openapi::exchange_pat, ws::machine_socket,
        skills_openapi::list_machine_skills,
        skills_openapi::get_machine_skill,
        fleet_openapi::inspect_enrollment,
        fleet_openapi::redeem_enrollment,
        fleet_openapi::exchange_agent_connect_code,
        fleet_openapi::claim_auto_connect,
        fleet_openapi::binding_manifest,
        fleet_openapi::binding_page,
        fleet_openapi::publish_folder_inventory,
        fleet_openapi::report_runtime_state,
        fleet_openapi::report_runtime_option_catalog,
        fleet_openapi::report_runtime_accounts,
        fleet_openapi::claim_runtime_login,
        fleet_openapi::update_runtime_login,
        fleet_openapi::agent_workspace_instructions,
        fleet_openapi::bearer_machine_instructions,
        fleet_openapi::bearer_agent_instructions,
    ),
    nest((path = "/api/machine/organizations/{org}/workspaces/{workspace}", api = files_openapi::machine::WorkspaceFiles),
        (path = "/api/machine/organizations/{org}/workspaces/{workspace}", api = kanban_openapi::machine::WorkspaceKanban),
        (path = "/api/machine/organizations/{org}/workspaces/{workspace}", api = channels_openapi::machine::WorkspaceChannels),
        (path = "/api/machine/organizations/{org}/workspaces/{workspace}", api = dispatch_openapi::machine::WorkspaceDispatch),
        (path = "/api/machine/organizations/{org}/workspaces/{workspace}", api = automation_openapi::machine::WorkspaceAutomation)),
    modifiers(&FleetBearerSchemes),
    components(schemas(
        TenancyMode,
        ApiCapability,
        DeploymentCapabilities,
        MachineCapabilitiesResponse,
        pages::PagesListResponse,
        pages::PagePublishRequest,
        pages::PagePublishResumeRequest,
        pages::PagePublishResponse,
        pages::PageConfigureRequest,
        pages::PageConfigureResponse,
        pages::PageUnpublishRequest,
        pages::PageUnpublishResponse,
        skills::SkillFilter,
        discussion::AttachmentOwnerKind,
    ))
)]
pub struct MachineOpenApi;

/// Public webhook ingress OpenAPI 3.1 contract.
#[derive(OpenApi)]
#[openapi(
    info(title = "OwlSpace Webhook API"),
    paths(
        auth_openapi::owlauth_webhook,
        cloud_agents_openapi::receive_cloud_agent_webhook
    )
)]
pub struct WebhookOpenApi;

/// Export the public webhook OpenAPI 3.1 document with explicit plane metadata.
/// # Panics
/// Panics only if serializing the in-memory OpenAPI definition fails.
#[must_use]
pub fn webhook_openapi_json() -> serde_json::Value {
    openapi_json::<WebhookOpenApi>("webhook")
}

struct InternalBearerScheme;

impl Modify for InternalBearerScheme {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = &mut openapi.components {
            components.add_security_scheme(
                "internal_bearer",
                SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer)),
            );
        }
    }
}

/// Internal Gateway/Core OpenAPI 3.1 contract consumed by the Cloudflare Worker adapter.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "OwlSpace Internal Gateway/Core API",
        description = "Authenticated internal Gateway, scheduler, and Core HTTP contract."
    ),
    paths(
        openapi_paths::internal_jobs_tick,
        openapi_paths::internal_jobs_maintenance,
        ws::auth,
        ws::event,
        ws::push,
        ws::kick,
    ),
    modifiers(&InternalBearerScheme),
    components(schemas(
        BrowserWsHint,
        InternalTickRequest,
        InternalJobResponse,
        GatewayPushRequest,
        GatewayPushResponse,
        ws::GatewayUnavailable,
        ws::GatewayUnavailableReason,
        ws::GatewayMachineFrame,
        ws::CarrierKind,
        ws::WsCarrier,
        ws::WsAuthRequest,
        ws::WsEventRequest,
        ws::WsEvent,
        ws::MachineWsFrame,
        ws::WakeupOffer,
        fleet::DeliveryPurpose,
        ws::WakeupRoute,
        ws::WakeupRefusalReason,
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
    openapi_json::<BrowserOpenApi>("browser")
}

/// Export the Machine OpenAPI 3.1 document with explicit plane metadata.
///
/// # Panics
/// Panics only if serializing the in-memory OpenAPI definition fails.
#[must_use]
pub fn machine_openapi_json() -> serde_json::Value {
    openapi_json::<MachineOpenApi>("machine")
}

/// Export the Internal Gateway/Core OpenAPI 3.1 document with explicit plane metadata.
///
/// # Panics
/// Panics only if serializing the in-memory OpenAPI definition fails.
#[must_use]
pub fn internal_openapi_json() -> serde_json::Value {
    openapi_json::<InternalOpenApi>("internal")
}

fn openapi_json<D: OpenApi>(plane: &str) -> serde_json::Value {
    let mut value = serde_json::to_value(D::openapi()).expect("serialize OpenAPI document");
    value["x-owlspace-plane"] = serde_json::Value::String(plane.to_owned());
    value
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use super::{
        browser_openapi_json, internal_openapi_json, machine_openapi_json, webhook_openapi_json,
    };

    static BROWSER_OPENAPI: LazyLock<serde_json::Value> = LazyLock::new(browser_openapi_json);
    static MACHINE_OPENAPI: LazyLock<serde_json::Value> = LazyLock::new(machine_openapi_json);

    #[test]
    fn extension_surface_optional_fields_round_trip() {
        let legacy = serde_json::json!({
            "surface_id": "example",
            "scope": "organization",
            "slot": "navigation",
            "label": "Example",
            "href": "/example"
        });
        let mut surface: super::ExtensionSurface = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(surface.scope_id, None);
        assert_eq!(surface.badge, None);
        assert_eq!(surface.badge_tone, None);
        assert_eq!(serde_json::to_value(&surface).unwrap(), legacy);
        surface.scope_id = Some(uuid::Uuid::from_u128(1));
        surface.badge = Some("Example status".into());
        surface.badge_tone = Some("accent".into());
        surface.context_actions.push(super::ExtensionContextAction {
            context: "seats".into(),
            label: "Manage seats".into(),
            href: "/example/seats".into(),
        });
        let scoped = serde_json::to_value(&surface).unwrap();
        assert_eq!(scoped["scope_id"], "00000000-0000-0000-0000-000000000001");
        assert_eq!(scoped["badge"], "Example status");
        assert_eq!(scoped["badge_tone"], "accent");
        assert_eq!(
            scoped["context_actions"],
            serde_json::json!([
                { "context": "seats", "label": "Manage seats", "href": "/example/seats" }
            ])
        );
        assert_eq!(
            serde_json::from_value::<super::ExtensionSurface>(scoped).unwrap(),
            surface
        );
    }

    #[test]
    fn browser_contract_isolates_internal_paths_and_includes_ws_hint() {
        let doc = &*BROWSER_OPENAPI;
        assert_eq!(doc["x-owlspace-plane"], "browser");
        let paths = doc["paths"].as_object().expect("paths object");
        assert!(paths.contains_key("/api/browser/capabilities"));
        assert!(paths.keys().all(|path| !path.starts_with("/internal/")));
        assert!(paths.keys().all(|path| !path.starts_with("/api/machine/")));

        let schemas = doc["components"]["schemas"]
            .as_object()
            .expect("schemas object");
        assert!(schemas.contains_key("BrowserWsHint"));
    }

    #[test]
    fn browser_account_disable_requires_the_revisioned_body() {
        let body = &BROWSER_OPENAPI["paths"]["/api/browser/accounts/{account}/disable"]["post"]["requestBody"];
        assert_eq!(body["required"], true);
        assert_eq!(
            BROWSER_OPENAPI["components"]["schemas"]["AccountChangeRequest"]["required"],
            serde_json::json!(["expected_revision"])
        );
        assert_eq!(
            body["content"]["application/json"]["schema"],
            serde_json::json!({"$ref": "#/components/schemas/AccountChangeRequest"})
        );
    }

    #[test]
    fn browser_setup_and_consent_contracts_describe_the_api_not_the_spa() {
        let document = &*BROWSER_OPENAPI;
        let paths = document["paths"].as_object().unwrap();
        assert!(!paths.contains_key("/setup"));
        assert!(
            paths["/api/browser/setup"]["get"]["responses"]
                .get("404")
                .is_some()
        );
        assert!(
            paths["/api/browser/setup"]["post"]["responses"]
                .get("201")
                .is_some()
        );
        let parameters = paths["/api/browser/oauth/consent"]["get"]["parameters"]
            .as_array()
            .unwrap();
        let mut parameters: Vec<_> = parameters
            .iter()
            .map(|p| {
                (
                    p["name"].as_str().unwrap(),
                    p["in"].as_str().unwrap(),
                    p["required"].as_bool().unwrap_or(false),
                )
            })
            .collect();
        parameters.sort_unstable();
        assert_eq!(
            parameters,
            [
                ("client_id", "query", true),
                ("code_challenge", "query", true),
                ("code_challenge_method", "query", true),
                ("redirect_uri", "query", true),
                ("resource", "query", true),
                ("response_type", "query", true),
                ("scope", "query", false),
                ("state", "query", false),
            ]
        );
        assert_eq!(
            paths["/api/browser/auth/session"]["get"]["responses"]["200"]["content"]["application/json"]
                ["schema"]["$ref"],
            "#/components/schemas/SessionContext"
        );
    }

    #[test]
    fn machine_contract_has_optional_mcp_url_and_no_browser_descriptors() {
        let doc = &*MACHINE_OPENAPI;
        assert_eq!(doc, &machine_openapi_json());
        assert_eq!(doc["x-owlspace-plane"], "machine");
        let paths = doc["paths"].as_object().expect("paths object");
        assert!(paths.keys().all(|path| path.starts_with("/api/machine/")));
        assert_eq!(
            paths["/api/machine/bindings"]["get"]["security"][0],
            serde_json::json!({"machine_bearer": []})
        );
        assert!(
            paths["/api/machine/organizations/{org}/workspaces/{workspace}/instructions"]["get"]
                ["security"]
                .as_array()
                .unwrap()
                .iter()
                .all(|option| option.get("machine_bearer").is_none())
        );
        assert!(paths.contains_key("/api/machine/capabilities"));
        assert!(paths.contains_key("/api/machine/pat-exchange"));
        assert_eq!(
            doc["components"]["schemas"]["PatExchange"]["additionalProperties"],
            false
        );
        let schemas = doc["components"]["schemas"]
            .as_object()
            .expect("schemas object");
        assert!(!schemas.contains_key("ExtensionSurface"));
        assert!(!schemas.contains_key("DeploymentNotice"));
        let mcp_fields = &schemas["MachineCapabilitiesResponse"]["allOf"][1];
        assert!(mcp_fields["properties"].get("mcp_url").is_some());
        assert!(mcp_fields.get("required").is_none());
    }

    #[test]
    fn file_contract_keeps_cookieless_download_and_replay_in_their_own_surfaces() {
        let browser = &*BROWSER_OPENAPI;
        let browser_paths = &browser["paths"];
        let browser_root = "/api/browser/organizations/{org}/workspaces/{workspace}";
        assert_eq!(
            browser_paths["/downloads/{token}"]["get"]["security"],
            serde_json::json!([{}])
        );
        assert!(browser_paths[format!("{browser_root}/space-files")]["get"]["responses"]["200"]
            ["headers"].get("x-owlspace-replay-cursor").is_some());

        let machine = &*MACHINE_OPENAPI;
        let machine_paths = &machine["paths"];
        let machine_root = "/api/machine/organizations/{org}/workspaces/{workspace}";
        let listing = &machine_paths[format!("{machine_root}/space-files")]["get"];
        assert_eq!(
            listing["security"],
            serde_json::json!([{"scoped_pat": []}, {"agent_bearer": []}])
        );
        assert!(listing["responses"]["200"].get("headers").is_none());
        assert!(
            machine_paths
                .get(format!("{machine_root}/events"))
                .is_none()
        );
    }

    #[test]
    fn kanban_contract_separates_browser_and_agent_operations() {
        let browser = &*BROWSER_OPENAPI;
        let machine = &*MACHINE_OPENAPI;
        let b = "/api/browser/organizations/{org}/workspaces/{workspace}";
        let m = "/api/machine/organizations/{org}/workspaces/{workspace}";
        let path = "/cards/{card}";
        let browser_card = &browser["paths"][format!("{b}{path}")];
        let machine_card = &machine["paths"][format!("{m}{path}")];
        assert!(
            browser_card["get"]["responses"]["200"]["headers"]
                .get("x-owlspace-replay-cursor")
                .is_some()
        );
        assert!(
            machine_card["get"]["responses"]["200"]
                .get("headers")
                .is_none()
        );
        assert_eq!(
            browser_card["patch"]["security"],
            serde_json::json!([{"browser_session": [], "csrf": [], "origin": []}])
        );
        assert_eq!(
            machine_card["patch"]["security"],
            serde_json::json!([{"scoped_pat": []}, {"agent_bearer": []}])
        );
        let follow = &browser["paths"][format!("{b}{path}/follow")];
        assert!(follow.get("put").is_some() && follow.get("delete").is_none());
        assert!(
            follow["get"]["responses"]["200"]["headers"]
                .get("x-owlspace-replay-cursor")
                .is_some()
        );
        let machine_follow = &machine["paths"][format!("{m}{path}/follow")];
        for method in ["get", "put"] {
            assert_eq!(
                machine_follow[method]["security"],
                serde_json::json!([{"scoped_pat": []}])
            );
        }
        assert!(machine_follow.get("delete").is_none());
        assert!(
            machine_follow["get"]["responses"]["200"]
                .get("headers")
                .is_none()
        );
        assert!(browser["paths"].get(format!("{b}/notify")).is_none());
        let notify = &machine["paths"][format!("{m}/notify")]["post"];
        assert_eq!(
            notify["security"],
            serde_json::json!([{"agent_bearer": []}])
        );
        assert!(notify["responses"].get("429").is_some());
    }

    #[test]
    fn saved_views_contract_uses_csv_lists_and_browser_only_policy_writes() {
        for (surface, doc) in [
            ("browser", &*BROWSER_OPENAPI),
            ("machine", &*MACHINE_OPENAPI),
        ] {
            let browser = surface == "browser";
            let prefix = format!("/api/{surface}/organizations/{{org}}/workspaces/{{workspace}}");
            for path in ["/cards", "/boards/{board}/cards"] {
                let get = &doc["paths"][format!("{prefix}{path}")]["get"];
                let params = get["parameters"].as_array().unwrap();
                for list in [
                    "categories",
                    "priorities",
                    "label_ids",
                    "milestone_ids",
                    "assignee_ids",
                ] {
                    let param = params.iter().find(|p| p["name"] == list).unwrap();
                    assert_eq!(param["in"], "query");
                    assert_eq!(param["style"], "form");
                    assert_eq!(param["explode"], false);
                }
                assert_eq!(
                    get["responses"]["200"]["headers"]
                        .get("x-owlspace-replay-cursor")
                        .is_some(),
                    browser
                );
            }
            for owner in ["personal", "workspace"] {
                let path = doc["paths"].get(format!("{prefix}/saved-view-defaults/{owner}"));
                assert_eq!(path.is_some(), browser);
                if let Some(path) = path {
                    assert!(path.get("put").is_some() && path.get("delete").is_some());
                }
            }
            let policy = &doc["paths"][format!("{prefix}/auto-archive-policy")];
            assert!(policy.get("get").is_some());
            assert_eq!(policy.get("put").is_some(), browser);
            let schemas = &doc["components"]["schemas"];
            for name in [
                "SavedViewDefinition",
                "SavedViewFilters",
                "SavedViewDisplay",
                "DefinitionReceipt",
            ] {
                assert_eq!(schemas[name]["additionalProperties"], false);
            }
        }
    }

    #[test]
    fn kanban_attachment_write_conflicts_include_workflow_and_file_errors() {
        for (surface, doc) in [
            ("browser", &*BROWSER_OPENAPI),
            ("machine", &*MACHINE_OPENAPI),
        ] {
            let prefix = format!("/api/{surface}/organizations/{{org}}/workspaces/{{workspace}}");
            for (method, path) in [
                ("post", "/cards/{card}/comments"),
                ("patch", "/cards/{card}/comments/{comment}"),
                ("post", "/cards/{card}/comments/upload-intents"),
                ("post", "/attachments/{id}/promote"),
            ] {
                assert_eq!(
                    doc["paths"][format!("{prefix}{path}")][method]["responses"]["409"]["content"]
                        ["application/json"]["schema"]["$ref"],
                    "#/components/schemas/KanbanAttachmentConflict"
                );
            }
            assert_eq!(
                doc["components"]["schemas"]["KanbanAttachmentConflict"]["anyOf"],
                serde_json::json!([
                    {"$ref":"#/components/schemas/RevisionConflict"},
                    {"$ref":"#/components/schemas/SpaceFileConflict"},
                ])
            );
        }
    }

    #[test]
    fn channel_contract_separates_credentials_cursors_and_conflict_schemas() {
        let browser = &*BROWSER_OPENAPI;
        let machine = &*MACHINE_OPENAPI;
        let b = "/api/browser/organizations/{org}/workspaces/{workspace}";
        let m = "/api/machine/organizations/{org}/workspaces/{workspace}";
        let timeline = "/channels/{channel}/messages";
        let browser_timeline = &browser["paths"][format!("{b}{timeline}")];
        let machine_timeline = &machine["paths"][format!("{m}{timeline}")];
        assert!(
            browser_timeline["get"]["responses"]["200"]["headers"]
                .get("x-owlspace-replay-cursor")
                .is_some()
        );
        assert!(
            machine_timeline["get"]["responses"]["200"]
                .get("headers")
                .is_none()
        );
        assert_eq!(
            browser_timeline["post"]["security"],
            serde_json::json!([{"browser_session":[],"csrf":[],"origin":[]}])
        );
        assert_eq!(
            machine_timeline["post"]["security"],
            serde_json::json!([{"scoped_pat":[]},{"agent_bearer":[]}])
        );
        for route in [
            "/agent-dms/{agent}",
            "/human-dms/{account}",
            "/channels/{channel}/read-cursor",
        ] {
            assert!(browser["paths"].get(format!("{b}{route}")).is_some());
            assert_eq!(
                machine["paths"][format!("{m}{route}")]["put"]["security"],
                serde_json::json!([{"scoped_pat": []}])
            );
        }
        let visibility = "/channels/{channel}/dm-visibility";
        assert_eq!(
            browser["paths"][format!("{b}{visibility}")]["put"]["security"],
            serde_json::json!([{"browser_session":[],"csrf":[],"origin":[]}])
        );
        assert!(machine["paths"].get(format!("{m}{visibility}")).is_none());
        assert!(
            browser["paths"]
                .get(format!("{b}/channel-creation-policy"))
                .is_some()
        );
        assert!(
            machine["paths"]
                .get(format!("{m}/channel-creation-policy"))
                .is_none()
        );
        for (prefix, doc) in [(b, browser), (m, machine)] {
            let upload = &doc["paths"][format!("{prefix}{timeline}/upload-intents")]["post"];
            assert_eq!(
                upload["responses"]["409"]["content"]["application/json"]["schema"]["$ref"],
                "#/components/schemas/MessageWriteConflict"
            );
            assert_eq!(
                doc["components"]["schemas"]["MessageWriteConflict"]["anyOf"],
                serde_json::json!([
                    {"$ref":"#/components/schemas/RevisionConflict"},
                    {"$ref":"#/components/schemas/ThreadEpochConflict"},
                    {"$ref":"#/components/schemas/SpaceFileConflict"},
                ])
            );
        }
    }

    #[test]
    fn webhook_contract_does_not_export_browser_or_machine_paths() {
        let doc = webhook_openapi_json();
        assert_eq!(doc["x-owlspace-plane"], "webhook");
        let paths = doc["paths"].as_object().expect("paths object");
        let mut paths: Vec<_> = paths.keys().map(String::as_str).collect();
        paths.sort_unstable();
        assert_eq!(
            paths,
            [
                "/api/cloud-agents/webhooks/{machine_id}",
                "/api/webhooks/owlauth"
            ]
        );
    }

    #[test]
    fn internal_contract_isolates_browser_paths() {
        let doc = internal_openapi_json();
        assert_eq!(doc["x-owlspace-plane"], "internal");
        let paths = doc["paths"].as_object().expect("paths object");
        for path in ["/internal/jobs/tick", "/internal/jobs/maintenance"] {
            let route = &paths[path]["post"];
            assert_eq!(
                route["security"],
                serde_json::json!([{"internal_bearer": []}])
            );
            assert_ne!(route["requestBody"]["required"], true);
            for status in ["200", "400", "401", "503"] {
                assert!(route["responses"].get(status).is_some());
            }
        }
        assert_eq!(
            doc["components"]["securitySchemes"]["internal_bearer"]["scheme"],
            "bearer"
        );
        assert_eq!(
            serde_json::to_value(super::InternalJobResponse {
                processed: 0,
                next_wake_at: None
            })
            .unwrap(),
            serde_json::json!({ "processed": 0, "next_wake_at": null })
        );
        assert!(paths.contains_key("/internal/ws/push"));
        assert!(paths.keys().all(|path| !path.starts_with("/api/browser/")));
    }
}
