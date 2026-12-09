//! WebSocket transport DTOs shared by the Core and both Gateways.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::BrowserWsHint;

/// Public socket upgrade route for the Browser adapter.
pub const BROWSER_WS_PATH: &str = "/api/browser/v1/ws";
/// Public socket upgrade route for the Machine adapter.
pub const MACHINE_WS_PATH: &str = "/api/machine/v1/ws";

/// Private carrier admission input. Forward the original Browser Cookie and Origin as headers.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WsAuthRequest {
    /// Browser session admission.
    Browser { workspace_id: String },
    /// Machine transport admission. The token is never attached to a socket.
    Machine {
        workspace_id: String,
        generation: String,
        token: String,
    },
}

/// Socket carrier kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CarrierKind {
    Browser,
    Machine,
}

/// Credential-free socket attachment and epoch-scoped kick target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct WsCarrier {
    pub kind: CarrierKind,
    pub workspace_id: String,
    /// Machine ID, local Member ID, or `account:{account_id}`.
    pub principal_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine_id: Option<String>,
    pub epoch: i64,
}

/// Private lifecycle and inbound Machine traffic envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct WsEventRequest {
    pub carrier: WsCarrier,
    pub event: WsEvent,
}

/// Carrier event; Browser adapters send only lifecycle events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsEvent {
    WsOpen,
    WsClosed,
    MachineFrame { frame: serde_json::Value },
}

/// Machine-to-Core control frames implemented by the fleet service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MachineWsFrame {
    BindingAck { binding_version: i64 },
}

/// Core-to-Machine control frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GatewayMachineFrame {
    BindingsChanged { binding_version: i64 },
}

/// Targeted push to one Machine epoch or explicit Workspace Browser recipients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GatewayPushRequest {
    Browser {
        workspace_id: String,
        member_ids: Vec<String>,
        /// Restrict delivery to the exact authorized carrier epochs. Required for Inbox hints.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        epochs: Option<Vec<i64>>,
        hint: BrowserWsHint,
    },
    Machine {
        workspace_id: String,
        machine_id: String,
        epoch: i64,
        frame: serde_json::Value,
    },
}

/// Number of matching sockets that accepted the frame or kick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct GatewayPushResponse {
    pub delivered: u32,
}

/// Reason an addressed carrier could not accept a push.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum GatewayUnavailableReason {
    NotConnected,
    EpochMismatch,
    PendingOpen,
}

/// Structured Gateway response for a missing, stale, or pending carrier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct GatewayUnavailable {
    pub reason: GatewayUnavailableReason,
}

#[utoipa::path(post, path = "/internal/v1/ws/auth", tag = "internal",
    request_body = WsAuthRequest, security(("internal_bearer" = [])),
    responses((status = 200, body = WsCarrier, description = "Pending carrier reserved"),
        (status = 401, description = "Invalid internal or client credentials"),
        (status = 403, description = "Origin or Workspace denied"),
        (status = 503, description = "Core unavailable")))]
#[allow(dead_code)] // OpenAPI metadata entrypoint.
pub(crate) fn auth() {}

#[utoipa::path(post, path = "/internal/v1/ws/event", tag = "internal",
    request_body = WsEventRequest, security(("internal_bearer" = [])),
    responses((status = 204, description = "Event accepted"),
        (status = 401, description = "Invalid internal credentials"),
        (status = 403, description = "Event denied"),
        (status = 410, description = "Carrier no longer authoritative"),
        (status = 503, description = "Core unavailable")))]
#[allow(dead_code)] // OpenAPI metadata entrypoint.
pub(crate) fn event() {}

#[utoipa::path(post, path = "/internal/v1/ws/push", tag = "internal",
    request_body = GatewayPushRequest, security(("internal_bearer" = [])),
    responses((status = 200, body = GatewayPushResponse, description = "Frame delivered"),
        (status = 400, description = "Invalid push address or hint"),
        (status = 401, description = "Invalid internal credentials"),
        (status = 410, body = GatewayUnavailable, description = "Addressed carrier absent"),
        (status = 503, body = GatewayUnavailable, description = "Carrier still opening; retry")))]
#[allow(dead_code)] // OpenAPI metadata entrypoint.
pub(crate) fn push() {}

#[utoipa::path(post, path = "/internal/v1/ws/kick", tag = "internal",
    request_body = WsCarrier, security(("internal_bearer" = [])),
    responses((status = 200, body = GatewayPushResponse, description = "Carrier kicked or already closed"),
        (status = 401, description = "Invalid internal credentials")))]
#[allow(dead_code)] // OpenAPI metadata entrypoint.
pub(crate) fn kick() {}
