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
    ProjectRootsUnavailable,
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
    pub route: WakeupRoute,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum WakeupRoute {
    Managed,
    Greenfield,
    Project {
        project_id: Uuid,
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        mapping: Option<String>,
        /// Single-root session identity; absent on offers from older Core versions.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        primary_root_id: Option<Uuid>,
        /// Present in v2; the complete set is fetched from Machine bindings.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        binding_version: Option<i64>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_project_route_accepts_old_shape_and_adds_an_optional_primary_identity() {
        #[derive(Debug, Deserialize)]
        #[serde(tag = "mode", rename_all = "snake_case")]
        enum OldRoute {
            Project {
                project_id: Uuid,
                name: String,
                mapping: Option<String>,
            },
        }
        let project_id = Uuid::new_v4();
        let primary = Uuid::new_v4();
        let old = serde_json::json!({"mode":"project", "project_id":project_id, "name":"same"});
        let route: WakeupRoute = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(serde_json::to_value(route).unwrap(), old);
        let new = WakeupRoute::Project {
            project_id,
            name: "same".into(),
            mapping: None,
            primary_root_id: Some(primary),
            binding_version: None,
        };
        let new = serde_json::to_value(new).unwrap();
        assert_eq!(new["primary_root_id"], serde_json::json!(primary));
        let OldRoute::Project {
            project_id: read_id,
            name,
            mapping,
        } = serde_json::from_value(new).unwrap();
        assert_eq!(
            (read_id, name.as_str(), mapping),
            (project_id, "same", None)
        );
    }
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
