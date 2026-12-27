//! Browser management payloads for scoped outbound webhooks.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// One Organization default or Workspace webhook. Signing keys are write-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct OutboundWebhook {
    pub id: Uuid,
    pub organization_id: Uuid,
    /// Null for an Organization default.
    #[schema(required = true)]
    pub workspace_id: Option<Uuid>,
    /// Selected Workspaces for an Organization registration; null means all.
    #[schema(required = true)]
    pub target_workspace_ids: Option<Vec<Uuid>>,
    pub url: String,
    pub enabled: bool,
    pub event_types: Vec<String>,
    pub revision: i64,
    #[schema(format = DateTime)]
    pub created_at: String,
    #[schema(format = DateTime)]
    pub updated_at: String,
}

/// Registrations in the requested scope and the available event catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct OutboundWebhooksResponse {
    pub webhooks: Vec<OutboundWebhook>,
    pub event_types: Vec<String>,
}

/// Create a new webhook with an immutable HTTPS destination.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateOutboundWebhook {
    pub url: String,
    /// Caller-generated 32-byte HMAC key, encoded as unpadded base64url.
    #[schema(write_only)]
    pub signing_secret: String,
    pub enabled: bool,
    pub event_types: Vec<String>,
    /// Omit or send null to target all Workspaces.
    #[serde(default)]
    pub target_workspace_ids: Option<Vec<Uuid>>,
}

/// Change a registration using its current revision.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateOutboundWebhook {
    pub expected_revision: i64,
    pub enabled: Option<bool>,
    pub event_types: Option<Vec<String>>,
    /// Omit to keep the selection; null restores all Workspaces.
    #[serde(
        default,
        deserialize_with = "crate::kanban::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<Vec<Uuid>>)]
    pub target_workspace_ids: Option<Option<Vec<Uuid>>>,
    /// Replacement 32-byte HMAC key, encoded as unpadded base64url.
    #[schema(write_only)]
    pub signing_secret: Option<String>,
}

/// Redacted record of one delivery, including queued and in-flight work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct WebhookDelivery {
    pub id: Uuid,
    pub event_id: Uuid,
    pub event_type: String,
    pub state: String,
    pub attempt_count: i16,
    #[schema(required = true)]
    pub last_http_status: Option<i16>,
    #[schema(required = true)]
    pub outcome_code: Option<String>,
    #[schema(format = DateTime)]
    pub created_at: String,
    #[schema(required = true, format = DateTime)]
    pub finished_at: Option<String>,
}

/// Newest-first page of a single registration's delivery history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct WebhookDeliveriesResponse {
    pub deliveries: Vec<WebhookDelivery>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
}

/// Workspace switch for Organization default webhooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct WebhookInheritance {
    pub inherit_org_webhooks: bool,
}

/// Compare and set the Workspace switch for Organization default webhooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetWebhookInheritance {
    pub expected: bool,
    pub inherit_org_webhooks: bool,
}
