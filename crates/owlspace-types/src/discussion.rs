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

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Attachment {
    pub id: Uuid,
    pub filename: String,
    pub size_bytes: i64,
    pub content_type: String,
    #[schema(format = DateTime)]
    pub created_at: String,
    pub available: bool,
    pub can_delete: bool,
    #[serde(flatten)]
    pub owner: AttachmentOwner,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AttachmentPage {
    pub items: Vec<Attachment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentOwnerKind {
    CardComment,
    ChannelMessage,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "owner_kind", rename_all = "snake_case")]
pub enum AttachmentOwner {
    CardComment {
        card_id: Uuid,
        comment_id: Uuid,
        comment_revision: i64,
    },
    ChannelMessage {
        channel_id: Uuid,
        message_id: Uuid,
        message_revision: i64,
    },
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PromoteAttachment {
    pub path: String,
    pub expected_revision: i64,
    pub operation_id: String,
    #[serde(default)]
    pub target_scope: crate::files::SpaceFileScope,
    pub target_workspace_id: Option<Uuid>,
    pub delivery_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct RevisionConflict {
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Present when the submitted revision is stale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_revision: Option<i64>,
}
