//! Browser and Machine wire types for Workspace Channels and Agent DMs.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::kanban::ColumnCategory;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Public,
    Private,
    Dm,
    HumanDm,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelVisibility {
    Public,
    Private,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CreationPolicy {
    MembersAndAdmins,
    AdminsOnly,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
pub struct ChannelCreationPolicy {
    pub public: CreationPolicy,
    pub private: CreationPolicy,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PostingPolicy {
    #[default]
    AllMembers,
    WritersOnly,
    ManagersOnly,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelRole {
    Manager,
    Member,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelMemberKind {
    Human,
    Agent,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ChannelMember {
    pub account_id: Option<Uuid>,
    pub agent_id: Option<Uuid>,
    pub role: ChannelRole,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SetChannelMember {
    pub role: ChannelRole,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Channel {
    pub id: Uuid,
    pub kind: ChannelKind,
    pub name: Option<String>,
    pub topic: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Locale-independent grouping keys in the same order as the displayed tags.
    #[serde(default)]
    pub tag_keys: Vec<String>,
    pub instructions: String,
    pub project_id: Option<Uuid>,
    pub is_default: bool,
    pub default_response_agent_id: Option<Uuid>,
    pub posting_policy: Option<PostingPolicy>,
    pub thread_epoch: i64,
    pub revision: i64,
    pub loop_guard_warning_override: Option<i32>,
    pub loop_guard_hard_stop_override: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_loop_guard: Option<crate::dispatch::EffectiveLoopGuard>,
    pub dm_user_account_id: Option<Uuid>,
    pub dm_agent_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dm_agent_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dm_agent_removed: Option<bool>,
    pub human_low_account_id: Option<Uuid>,
    pub human_high_account_id: Option<Uuid>,
    #[schema(format = DateTime)]
    pub archived_at: Option<String>,
    #[schema(format = DateTime)]
    pub created_at: String,
    #[schema(format = DateTime)]
    pub updated_at: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ChannelSummary {
    #[serde(flatten)]
    pub channel: Channel,
    pub has_unread: bool,
    pub has_unread_mention: bool,
    /// Whether this DM is hidden for the current account through its latest message.
    #[serde(default)]
    #[schema(required = true)]
    pub dm_hidden: bool,
    /// Latest real message sequence (including tombstones), or zero if empty.
    #[serde(default)]
    #[schema(required = true)]
    pub last_message_seq: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_manage: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_send: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ChannelSnapshot {
    #[serde(flatten)]
    pub channel: Channel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_project_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_source: Option<ChannelProjectSource>,
    pub members: Vec<ChannelMember>,
    pub agent_activities: Vec<ChannelAgentActivity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_guard_paused: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_send: Option<bool>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelProjectSource {
    Dm,
    Agent,
    Workspace,
    None,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ChannelAgentActivity {
    pub agent_id: Uuid,
    pub status: ChannelAgentActivityStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<ChannelAgentActivityPhase>,
    pub delivery_id: Uuid,
    pub reason: Option<String>,
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intervention_reason: Option<crate::dispatch::CloudInterventionReason>,
    pub updated_at: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelAgentActivityStatus {
    Thinking,
    Failed,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelAgentActivityPhase {
    Queued,
    Starting,
    Running,
    Failed,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ChannelFields {
    /// Omit to keep the responder, set null to clear it.
    #[serde(
        default,
        deserialize_with = "crate::kanban::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<Uuid>)]
    pub default_response_agent_id: Option<Option<Uuid>>,
    pub name: String,
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    /// Up to 32,000 Unicode characters.
    #[schema(max_length = 32000)]
    pub instructions: String,
    pub project_id: Option<Uuid>,
    #[serde(default)]
    pub posting_policy: PostingPolicy,
    pub loop_guard_warning_override: Option<i32>,
    pub loop_guard_hard_stop_override: Option<i32>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CreateChannel {
    pub kind: ChannelVisibility,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(max_items = 5)]
    pub tags: Option<Vec<String>>,
    #[serde(flatten)]
    pub fields: ChannelFields,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum UpdateChannel {
    Update {
        expected_revision: i64,
        #[serde(flatten)]
        fields: ChannelFields,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schema(max_items = 5)]
        tags: Option<Vec<String>>,
    },
    SetMetadata {
        expected_revision: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Omit to keep the tags, or pass an empty array to clear them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schema(max_items = 5)]
        tags: Option<Vec<String>>,
    },
    SetProject {
        expected_revision: i64,
        project_id: Option<Uuid>,
    },
    MakePrivate {
        expected_revision: i64,
    },
    Archive {
        expected_revision: i64,
    },
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ChannelReadCursor {
    pub last_read_message_seq: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SetDmVisibility {
    pub hidden: bool,
    /// When hiding, the last observed real message sequence. Defaults to the current latest message.
    pub through_seq: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ExpectedThreadEpoch {
    pub expected_thread_epoch: i64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MessageEntryKind {
    Message,
    ContextDivider,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Message {
    #[serde(flatten)]
    pub metadata: MessageMetadata,
    pub body: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MessageSummary {
    /// True when the summary omits relationship metadata; fetch the detail to read it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schema(required = false)]
    pub metadata_truncated: bool,
    #[serde(flatten)]
    pub metadata: MessageMetadata,
    #[serde(flatten)]
    pub projection: crate::discussion::BodyProjection,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MessageMetadata {
    pub reply_to_message_id: Option<Uuid>,
    pub id: Uuid,
    pub channel_id: Uuid,
    pub seq: i64,
    pub entry_kind: MessageEntryKind,
    pub thread_epoch: i64,
    pub author_account_id: Option<Uuid>,
    pub author_principal_id: Option<Uuid>,
    pub mentioned_account_ids: Vec<Uuid>,
    pub mentioned_agent_ids: Vec<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mention_deliveries: Vec<crate::discussion::MentionDelivery>,
    pub edited_by_account_id: Option<Uuid>,
    pub edited_by_principal_id: Option<Uuid>,
    pub revision: i64,
    #[schema(format = DateTime)]
    pub deleted_at: Option<String>,
    #[schema(format = DateTime)]
    pub created_at: String,
    #[schema(format = DateTime)]
    pub edited_at: Option<String>,
    pub linked_cards: Vec<MessageLinkedCard>,
    pub link_locations: Vec<MessageLinkLocation>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MessageLinkedCard {
    pub card_id: Uuid,
    pub card_number: i64,
    pub title: String,
    pub column_category: ColumnCategory,
    pub board_id: Uuid,
    pub archived: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MessageLinkSource {
    Explicit,
    BodyRef,
    CreatedFromMessage,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MessageLinkLocation {
    pub card_id: Uuid,
    pub source: MessageLinkSource,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ChannelMessageRef {
    pub channel_id: Uuid,
    pub message_id: Uuid,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct LinkedDiscussion {
    #[serde(flatten)]
    pub message: ChannelMessageRef,
    pub channel_name: Option<String>,
    pub snippet: String,
    pub created_from_message: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ChannelHistory {
    pub channel: Channel,
    pub messages: Vec<MessageSummary>,
    /// Older entries exist before this window. Use its first sequence as `before_seq`.
    #[serde(default)]
    #[schema(required = true)]
    pub has_earlier: bool,
    /// Another forward page follows this `after_seq` window.
    #[serde(default)]
    #[schema(required = true)]
    pub has_more: bool,
    pub next_after_seq: Option<i64>,
    /// The caller’s first live unread message, projected on Latest or After even if outside the returned window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_unread_seq: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MessageMutation {
    pub id: Uuid,
    pub channel_id: Uuid,
    pub revision: i64,
    /// Omitted from the projection when the caller may write but cannot read the message.
    pub message: Option<Message>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MessageFields {
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub mentioned_account_ids: Vec<Uuid>,
    #[serde(default)]
    pub mentioned_agent_ids: Vec<Uuid>,
    pub card_ids: Option<Vec<Uuid>>,
    pub card_numbers: Option<Vec<i64>>,
    #[serde(default)]
    pub upload_intent_ids: Vec<Uuid>,
    /// File names keyed by upload intent ID.
    #[serde(default)]
    pub filenames: BTreeMap<Uuid, String>,
}

/// Start or reuse the authenticated Agent's DM at epoch 1. After a reset, read
/// the existing conversation and use the normal epoch-fenced Channel endpoint.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SendDmToMember {
    pub body: String,
    #[serde(default)]
    pub mentioned_account_ids: Vec<Uuid>,
    #[serde(default)]
    pub mentioned_agent_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CreateMessage {
    /// Live message in this Channel and thread epoch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to_message_id: Option<Uuid>,
    pub expected_thread_epoch: i64,
    #[serde(flatten)]
    pub fields: MessageFields,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct EditMessage {
    pub expected_revision: i64,
    #[serde(flatten)]
    pub fields: MessageFields,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CreateMessageUpload {
    #[serde(flatten)]
    pub target: MessageUploadTarget,
    pub operation_id: String,
    pub content_type: String,
    pub declared_size_bytes: i64,
    pub sha256: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "target", rename_all = "snake_case")]
pub enum MessageUploadTarget {
    Append {
        expected_thread_epoch: i64,
    },
    Edit {
        message_id: Uuid,
        expected_revision: i64,
    },
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ThreadEpochConflict {
    pub code: String,
    pub current_thread_epoch: i64,
}
