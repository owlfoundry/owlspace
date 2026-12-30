//! WebSocket transport DTOs shared by the Core and both Gateways.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{BrowserWsHint, fleet::DeliveryPurpose};

/// Public socket upgrade route for the Browser adapter.
pub const BROWSER_WS_PATH: &str = "/api/browser/ws";
/// Public socket upgrade route for the Machine adapter.
pub const MACHINE_WS_PATH: &str = "/api/machine/ws";

/// Machine upgrade response header naming the assigned carrier epoch.
pub const MACHINE_CARRIER_EPOCH_HEADER: &str = "x-owlspace-carrier-epoch";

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
    MachineFrame { frame: MachineWsFrame },
}

/// Machine-to-Core control frames carried by the authenticated socket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MachineWsFrame {
    BindingAck {
        binding_version: i64,
    },
    Receipt {
        delivery_id: Uuid,
        attempt_generation: i64,
    },
    NotAccepted {
        delivery_id: Uuid,
        attempt_generation: i64,
        folders_revision: i64,
        reason: WakeupRefusalReason,
        #[serde(skip_serializing_if = "Option::is_none")]
        blocker_delivery_id: Option<Uuid>,
        #[serde(skip_serializing_if = "Option::is_none")]
        blocker_claim_generation: Option<Uuid>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WakeupRefusalReason {
    Capacity,
    Draining,
    Incompatible,
    FoldersUnavailable,
    MultiRootUnsupported,
    Deferred,
}

/// Core-to-Machine control frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GatewayMachineFrame {
    BindingsChanged { binding_version: i64 },
    Wakeup(Box<WakeupOffer>),
}

pub const WAKEUP_WIRE_VERSION: u32 = 3;

/// Credential-free admission envelope. Authorized input is fetched after claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct WakeupOffer {
    pub wire_version: u32,
    pub delivery_id: Uuid,
    pub attempt_generation: i64,
    pub workspace_id: Uuid,
    pub machine_id: Uuid,
    pub target_agent_id: Uuid,
    pub purpose: DeliveryPurpose,
    #[serde(with = "time::serde::rfc3339")]
    pub claim_by: OffsetDateTime,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_epoch: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation_run_id: Option<Uuid>,
    pub folders_revision: i64,
    #[schema(max_items = 64)]
    pub folder_keys: Vec<String>,
    pub route: WakeupRoute,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum WakeupRoute {
    Managed,
    Local,
}

/// Targeted push to one Machine epoch or explicit Workspace Browser recipients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GatewayPushRequest {
    Browser {
        workspace_id: String,
        member_ids: Vec<String>,
        /// Exact authorized carrier epochs for this Browser hint.
        #[schema(min_items = 1)]
        #[serde(deserialize_with = "nonempty_epochs")]
        epochs: Vec<i64>,
        hint: BrowserWsHint,
    },
    Machine {
        workspace_id: String,
        machine_id: String,
        epoch: i64,
        frame: GatewayMachineFrame,
    },
}

fn nonempty_epochs<'de, D: serde::Deserializer<'de>>(decoder: D) -> Result<Vec<i64>, D::Error> {
    let epochs = Vec::deserialize(decoder)?;
    if epochs.is_empty() {
        return Err(serde::de::Error::custom("epochs must be nonempty"));
    }
    Ok(epochs)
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

#[utoipa::path(get, path = "/api/browser/ws", tag = "browser",
    params(("workspace_id" = Uuid, Query)), security(("browser_session" = [], "origin" = [])),
    responses((status = 101, description = "Browser workspace invalidation socket"),
        (status = 400, description = "Invalid workspace query or WebSocket upgrade"),
        (status = 401, description = "Invalid Browser session cookies"),
        (status = 403, description = "Origin or Workspace denied"),
        (status = 503, description = "Gateway or Core unavailable")))]
#[allow(dead_code)]
pub(crate) fn browser_socket() {}

#[utoipa::path(get, path = "/api/machine/ws", tag = "fleet",
    params(("workspace_id" = Uuid, Query), ("generation" = Uuid, Query)), security(("machine_bearer" = [])),
    responses((status = 101, description = "Machine socket with the assigned carrier epoch",
        headers(("X-OwlSpace-Carrier-Epoch" = i64, description = "Use this epoch for delivery requests on this carrier"))),
        (status = 401, description = "Invalid Machine transport credential"),
        (status = 403, description = "Workspace carrier denied")))]
#[allow(dead_code)]
pub(crate) fn machine_socket() {}

#[utoipa::path(post, path = "/internal/ws/auth", tag = "internal",
    request_body = WsAuthRequest, security(("internal_bearer" = [])),
    responses((status = 200, body = WsCarrier, description = "Pending carrier reserved",
        headers(("X-OwlSpace-Next-Wake-At" = OffsetDateTime, description = "Optional next scheduler wake in RFC 3339 format"))),
        (status = 401, description = "Invalid internal or client credentials"),
        (status = 403, description = "Origin or Workspace denied"),
        (status = 503, description = "Core unavailable")))]
#[allow(dead_code)] // OpenAPI metadata entrypoint.
pub(crate) fn auth() {}

#[utoipa::path(post, path = "/internal/ws/event", tag = "internal",
    request_body = WsEventRequest, security(("internal_bearer" = [])),
    responses((status = 204, description = "Event accepted",
        headers(("X-OwlSpace-Next-Wake-At" = OffsetDateTime, description = "Optional next scheduler wake in RFC 3339 format"))),
        (status = 401, description = "Invalid internal credentials"),
        (status = 403, description = "Event denied"),
        (status = 410, description = "Carrier no longer authoritative"),
        (status = 503, description = "Core unavailable")))]
#[allow(dead_code)] // OpenAPI metadata entrypoint.
pub(crate) fn event() {}

#[utoipa::path(post, path = "/internal/ws/push", tag = "internal",
    request_body = GatewayPushRequest, security(("internal_bearer" = [])),
    responses((status = 200, body = GatewayPushResponse, description = "Frame delivered"),
        (status = 400, description = "Invalid push address or hint"),
        (status = 401, description = "Invalid internal credentials"),
        (status = 410, body = GatewayUnavailable, description = "Addressed carrier absent"),
        (status = 503, body = GatewayUnavailable, description = "Carrier still opening; retry")))]
#[allow(dead_code)] // OpenAPI metadata entrypoint.
pub(crate) fn push() {}

#[utoipa::path(post, path = "/internal/ws/kick", tag = "internal",
    request_body = WsCarrier, security(("internal_bearer" = [])),
    responses((status = 200, body = GatewayPushResponse, description = "Carrier kicked or already closed"),
        (status = 401, description = "Invalid internal credentials")))]
#[allow(dead_code)] // OpenAPI metadata entrypoint.
pub(crate) fn kick() {}
