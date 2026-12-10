//! Browser and Machine wire types for Workspace Kanban and discussion attachments.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ColumnCategory {
    Backlog,
    Ready,
    Active,
    Review,
    Blocked,
    Done,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssignedAgentAttention {
    #[default]
    OnlyMention,
    All,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct BoardFields {
    pub name: String,
    pub project_id: Option<Uuid>,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub assigned_agent_attention: AssignedAgentAttention,
    pub loop_guard_warning_override: Option<i32>,
    pub loop_guard_hard_stop_override: Option<i32>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Board {
    pub id: Uuid,
    pub revision: i64,
    #[serde(flatten)]
    pub fields: BoardFields,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct UpdateBoard {
    pub expected_revision: i64,
    #[serde(flatten)]
    pub fields: BoardFields,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ColumnFields {
    pub name: String,
    #[serde(default)]
    pub instructions: String,
    pub position: i64,
    #[serde(default)]
    pub make_default: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Column {
    pub id: Uuid,
    pub board_id: Uuid,
    pub revision: i64,
    pub category: ColumnCategory,
    pub name: String,
    pub instructions: String,
    pub position: i64,
    pub is_default_for_category: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CreateColumn {
    pub expected_board_revision: i64,
    pub category: ColumnCategory,
    #[serde(flatten)]
    pub fields: ColumnFields,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ColumnRevisions {
    pub expected_board_revision: i64,
    pub expected_column_revision: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct UpdateColumn {
    #[serde(flatten)]
    pub revisions: ColumnRevisions,
    #[serde(flatten)]
    pub fields: ColumnFields,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct RetireColumn {
    #[serde(flatten)]
    pub revisions: ColumnRevisions,
    pub migration: Option<ColumnMigration>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ColumnMutation {
    pub column_id: Uuid,
    pub board_revision: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ColumnMigration {
    pub destination: ResourceRevision,
    pub cards: Vec<ResourceRevision>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ResourceRevision {
    pub id: Uuid,
    pub revision: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CardFields {
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub project_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Card {
    pub id: Uuid,
    #[schema(minimum = 1)]
    pub card_number: i64,
    pub board_id: Uuid,
    pub column_id: Uuid,
    pub category: ColumnCategory,
    pub position: i64,
    pub revision: i64,
    pub eligibility_generation: i64,
    pub execution_agent_id: Option<Uuid>,
    #[serde(flatten)]
    pub fields: CardFields,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CardSnapshot {
    #[serde(flatten)]
    pub card: Card,
    pub assignee_principal_ids: Vec<Uuid>,
    pub prerequisite_ids: Vec<Uuid>,
    pub blocking_gate: Option<BlockingGate>,
    pub linked_comments: Vec<LinkedComment>,
    pub linked_discussions: Vec<crate::channels::LinkedDiscussion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_channel_message: Option<crate::channels::ChannelMessageRef>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct BlockingGate {
    pub id: Uuid,
    pub reason: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CreateCard {
    pub column_id: Uuid,
    #[serde(flatten)]
    pub revisions: ColumnRevisions,
    pub position: i64,
    pub source_channel_id: Option<Uuid>,
    pub source_message_id: Option<Uuid>,
    #[serde(flatten)]
    pub fields: CardFields,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CardRevision {
    pub expected_revision: i64,
    pub run_fence: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum UpdateCard {
    Update {
        #[serde(flatten)]
        revision: CardRevision,
        #[serde(flatten)]
        fields: CardFields,
    },
    Archive {
        expected_revision: i64,
    },
    Reopen {
        expected_revision: i64,
    },
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CardLocation {
    pub board_id: Uuid,
    pub column_id: Uuid,
    #[serde(flatten)]
    pub revisions: ColumnRevisions,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MoveCard {
    #[serde(flatten)]
    pub revision: CardRevision,
    pub from: CardLocation,
    pub to: CardLocation,
    pub position: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ClaimCard {
    pub expected_revision: i64,
    /// Human credentials select the claimant; an Agent claims for itself.
    pub agent_id: Option<Uuid>,
}

/// A Card snapshot when the writer can read it, otherwise only the write receipt.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum CardMutation {
    Card(Box<Card>),
    Receipt(CardWriteReceipt),
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CardWriteReceipt {
    pub id: Uuid,
    pub card_number: i64,
    pub revision: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CardClaim {
    pub card: CardMutation,
    pub run_fence: Uuid,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ReplaceAssignees {
    #[serde(flatten)]
    pub revision: CardRevision,
    pub principal_ids: Vec<Uuid>,
    pub execution: ExecutionSelection,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExecutionSelection {
    Keep,
    Select { agent_id: Uuid },
    Clear,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct OpenBlockingGate {
    pub expected_revision: i64,
    pub reason: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct OpenedBlockingGate {
    pub card: CardMutation,
    pub gate_id: Uuid,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ResolveBlockingGate {
    pub expected_revision: i64,
    pub destination: ColumnCategory,
    pub note: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ArtifactTarget {
    SpaceFile { path_id: Uuid, version_id: Uuid },
    Https { url: String },
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CreateArtifact {
    pub expected_revision: i64,
    pub title: String,
    pub target: ArtifactTarget,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Artifact {
    pub id: Uuid,
    pub title: String,
    pub target: ArtifactTarget,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ArtifactMutation {
    pub artifact_id: Uuid,
    pub card_revision: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ExpectedRevision {
    pub expected_revision: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Comment {
    pub id: Uuid,
    pub card_id: Uuid,
    pub author_account_id: Option<Uuid>,
    pub author_principal_id: Option<Uuid>,
    pub edited_by_account_id: Option<Uuid>,
    pub edited_by_principal_id: Option<Uuid>,
    pub body: String,
    pub revision: i64,
    pub mentioned_account_ids: Vec<Uuid>,
    pub mentioned_agent_ids: Vec<Uuid>,
    pub linked_cards: Vec<LinkedCard>,
    #[schema(format = DateTime)]
    pub created_at: String,
    #[schema(format = DateTime)]
    pub edited_at: Option<String>,
    #[schema(format = DateTime)]
    pub deleted_at: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct LinkedCard {
    pub card_id: Uuid,
    pub card_number: i64,
    pub title: String,
    pub column_category: ColumnCategory,
    pub board_id: Uuid,
    pub archived: bool,
    pub sources: Vec<CardLinkSource>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct LinkedComment {
    pub comment_id: Uuid,
    pub card_id: Uuid,
    pub sources: Vec<CardLinkSource>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardLinkSource {
    Explicit,
    BodyRef,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct WriteComment {
    /// Card revision for create; comment revision for edit.
    pub expected_revision: i64,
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
    pub filenames: std::collections::BTreeMap<Uuid, String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CreateCommentUpload {
    /// Card revision for a new comment; comment revision when `comment_id` is present.
    pub expected_revision: i64,
    pub comment_id: Option<Uuid>,
    pub operation_id: String,
    pub content_type: String,
    pub declared_size_bytes: i64,
    pub sha256: String,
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
    #[serde(flatten)]
    pub owner: AttachmentOwner,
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
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CardActivity {
    pub id: Uuid,
    pub actor_account_id: Option<Uuid>,
    pub actor_principal_id: Option<Uuid>,
    pub principal_kind: String,
    pub card_revision: i64,
    pub operation: String,
    pub summary: serde_json::Value,
    pub schedule_run_id: Option<Uuid>,
    pub event_id: Option<Uuid>,
    #[schema(format = DateTime)]
    pub created_at: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FollowState {
    Following,
    Unfollowed,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CardFollow {
    pub state: FollowState,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum CardIdentifier {
    /// Hyphenated UUID or positive decimal Card number represented as text.
    Text(String),
    Number(i64),
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NotifyRequest {
    pub card_id: CardIdentifier,
    #[schema(max_length = 200)]
    pub title: Option<String>,
    pub summary: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct NotifyResponse {
    pub id: Uuid,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct KanbanConflict {
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Present when the submitted revision is stale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_revision: Option<i64>,
}
