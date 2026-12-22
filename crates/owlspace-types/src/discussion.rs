//! Shared wire contracts for discussion reads.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct BodyProjection {
    /// An exact UTF-8 prefix of at most 8,192 bytes.
    pub body: String,
    /// Byte length of the full UTF-8 body.
    pub body_bytes: usize,
    pub body_truncated: bool,
}

/// Public outcome for an Agent mentioned by the discussion entry.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MentionDelivery {
    pub agent_id: Uuid,
    pub status: MentionDeliveryStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<MentionDeliveryReason>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MentionDeliveryStatus {
    Queued,
    Running,
    Succeeded,
    Failed,
    NotAwakened,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MentionDeliveryReason {
    NotScheduled,
    DeliveryFailed,
    BusinessSkipDisabled,
    BusinessSkipInsufficientCapacity,
    BusinessSkipCapacityContended,
    ApprovalRequired,
    InterventionRequired,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct DetailQuery {
    pub expected_revision: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BodyFragment {
    pub id: Uuid,
    pub revision: i64,
    pub body: String,
    pub body_bytes: usize,
    pub byte_offset: usize,
    pub next_byte_offset: Option<usize>,
}
