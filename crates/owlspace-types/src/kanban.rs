//! Browser and Machine wire types for Workspace Kanban and discussion attachments.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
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
    /// Up to 32,000 Unicode characters.
    #[schema(max_length = 32000)]
    pub instructions: String,
    #[serde(default)]
    pub assigned_agent_attention: AssignedAgentAttention,
    pub loop_guard_warning_override: Option<i32>,
    pub loop_guard_hard_stop_override: Option<i32>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<i32>, minimum = 0, maximum = 3650)]
    pub auto_archive_completed_days_override: Option<Option<i32>>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Board {
    pub id: Uuid,
    pub revision: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_loop_guard: Option<crate::dispatch::EffectiveLoopGuard>,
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
pub struct BoardMutation {
    #[serde(flatten)]
    pub revision: ResourceRevision,
    pub effective_loop_guard: crate::dispatch::EffectiveLoopGuard,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ColumnFields {
    pub name: String,
    #[serde(default)]
    /// Up to 32,000 Unicode characters.
    #[schema(max_length = 32000)]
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
    pub priority: Priority,
    #[schema(required = true)]
    pub parent_card_id: Option<Uuid>,
    #[schema(required = true)]
    pub milestone_id: Option<Uuid>,
    pub label_ids: Vec<Uuid>,
    #[schema(required = true, format = DateTime)]
    pub completed_at: Option<String>,
    #[schema(required = true, format = DateTime)]
    pub archived_at: Option<String>,
    #[schema(format = DateTime)]
    pub updated_at: String,
    pub sub_cards_total: i64,
    pub sub_cards_done: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_status: Option<crate::dispatch::TaskObservation>,
    /// Present on Browser card lists so a row does not need a detail request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<CardListSummary>,
    #[serde(flatten)]
    pub fields: CardFields,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CardListSummary {
    pub assignee_principal_ids: Vec<Uuid>,
    /// An unresolved blocking gate exists for this Card.
    pub has_open_gate: bool,
    /// A prerequisite prevents progression under the Card workflow rules.
    pub dependency_blocked: bool,
    /// Number of comments on this Card, excluding deleted comments and links.
    pub comment_count: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CardSnapshot {
    #[serde(flatten)]
    pub card: Card,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_guard_paused: Option<bool>,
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
    pub system_opened: bool,
    pub opened_by_account_id: Option<Uuid>,
    pub opened_by_principal_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CreateCard {
    pub column_id: Uuid,
    #[serde(flatten)]
    pub revisions: ColumnRevisions,
    pub position: i64,
    pub source_channel_id: Option<Uuid>,
    pub source_message_id: Option<Uuid>,
    #[serde(default)]
    pub priority: Priority,
    pub parent_card_id: Option<Uuid>,
    pub milestone_id: Option<Uuid>,
    #[serde(default)]
    pub label_ids: Vec<Uuid>,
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
        fields: CardPatch,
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
    #[serde(flatten)]
    pub metadata: CommentMetadata,
    pub body: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CommentSummary {
    /// True when the summary omits relationship metadata; fetch the detail to read it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schema(required = false)]
    pub metadata_truncated: bool,
    #[serde(flatten)]
    pub metadata: CommentMetadata,
    #[serde(flatten)]
    pub projection: crate::discussion::BodyProjection,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CommentMetadata {
    pub id: Uuid,
    pub card_id: Uuid,
    pub author_account_id: Option<Uuid>,
    pub author_principal_id: Option<Uuid>,
    pub edited_by_account_id: Option<Uuid>,
    pub edited_by_principal_id: Option<Uuid>,
    pub revision: i64,
    pub mentioned_account_ids: Vec<Uuid>,
    pub mentioned_agent_ids: Vec<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mention_deliveries: Vec<crate::discussion::MentionDelivery>,
    pub linked_cards: Vec<LinkedCard>,
    #[schema(format = DateTime)]
    pub created_at: String,
    #[schema(format = DateTime)]
    pub edited_at: Option<String>,
    #[schema(format = DateTime)]
    pub deleted_at: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CommentListQuery {
    pub cursor: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CommentPage {
    pub items: Vec<CommentSummary>,
    pub next_cursor: Option<String>,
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
#[serde(untagged)]
pub enum NotifyRequest {
    Card(CardNotifyRequest),
    ScheduleRun(ScheduleRunNotifyRequest),
    TriggerRun(TriggerRunNotifyRequest),
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CardNotifyRequest {
    pub card_id: CardIdentifier,
    #[schema(max_length = 200)]
    pub title: Option<String>,
    pub summary: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ScheduleRunNotifyRequest {
    pub schedule_run_id: Uuid,
    #[schema(max_length = 200)]
    pub title: Option<String>,
    pub summary: String,
    #[serde(default)]
    pub needs_attention: bool,
    pub fence: NotifyFence,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TriggerRunNotifyRequest {
    pub trigger_run_id: Uuid,
    #[schema(max_length = 200)]
    pub title: Option<String>,
    pub summary: String,
    #[serde(default)]
    pub needs_attention: bool,
    pub fence: NotifyFence,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NotifyFence {
    pub attempt_generation: i64,
    pub claim_generation: Uuid,
    pub carrier_epoch: Option<i64>,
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

// Nullable patches distinguish omission, explicit null, and a value.
#[allow(clippy::option_option)]
pub(crate) fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

fn optional_value<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CardPatch {
    #[serde(
        default,
        deserialize_with = "optional_value",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub title: Option<String>,
    #[serde(
        default,
        deserialize_with = "optional_value",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub description: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<Uuid>)]
    pub project_id: Option<Option<Uuid>>,
    #[serde(
        default,
        deserialize_with = "optional_value",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub priority: Option<Priority>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<Uuid>)]
    pub parent_card_id: Option<Option<Uuid>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<Uuid>)]
    pub milestone_id: Option<Option<Uuid>>,
    #[serde(
        default,
        deserialize_with = "optional_value",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub label_ids: Option<Vec<Uuid>>,
}

macro_rules! kanban_enum {
    ($name:ident, $default:ident $(, $other:ident)*) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            #[default]
            $default,
            $($other),*
        }
    };
}

kanban_enum!(Priority, None, Low, Medium, High, Urgent);
kanban_enum!(MilestoneStatus, Planned, Active, Completed, Cancelled);
kanban_enum!(SavedViewVisibility, Shared, Personal);
kanban_enum!(MilestoneMode, Any, None, Ids, Active);
kanban_enum!(AssigneeMode, Any, None, Ids, Me);
kanban_enum!(DependencyState, Any, Blocked, Clear);
kanban_enum!(ViewLayout, Board, List);
kanban_enum!(
    ViewGroup, Column, None, Board, Category, Priority, Milestone
);
kanban_enum!(ViewSort, Position, Priority, UpdatedAt, CardNumber);
kanban_enum!(SubCardsMode, Flat, HideSubCards, CollapseUnderParent);
kanban_enum!(SavedViewDefaultSource, Builtin, Workspace, Personal);

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MilestoneFields {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub status: MilestoneStatus,
    #[schema(format = Date)]
    pub target_date: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Milestone {
    pub id: Uuid,
    #[serde(flatten)]
    pub fields: MilestoneFields,
    #[schema(required = true, format = DateTime)]
    pub completed_at: Option<String>,
    #[schema(required = true, format = DateTime)]
    pub archived_at: Option<String>,
    pub revision: i64,
    #[schema(format = DateTime)]
    pub created_at: String,
    #[schema(format = DateTime)]
    pub updated_at: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelFields {
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Label {
    pub id: Uuid,
    #[serde(flatten)]
    pub fields: LabelFields,
    #[schema(required = true, format = DateTime)]
    pub archived_at: Option<String>,
    pub revision: i64,
    #[schema(format = DateTime)]
    pub created_at: String,
    #[schema(format = DateTime)]
    pub updated_at: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum DefinitionMutation<T> {
    Definition(T),
    Receipt(DefinitionReceipt),
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DefinitionReceipt {
    pub id: Uuid,
    pub revision: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SavedViewDefinition {
    pub filters: SavedViewFilters,
    pub display: SavedViewDisplay,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SavedViewFilters {
    pub categories: Option<Vec<ColumnCategory>>,
    pub priorities: Option<Vec<Priority>>,
    pub label_ids: Option<Vec<Uuid>>,
    pub milestone_mode: MilestoneMode,
    pub milestone_ids: Vec<Uuid>,
    pub assignee_mode: AssigneeMode,
    pub assignee_ids: Vec<Uuid>,
    pub has_open_gate: Option<bool>,
    pub dependency_state: DependencyState,
    pub include_archived: bool,
    #[schema(minimum = 1)]
    pub completed_within_days: Option<i32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SavedViewDisplay {
    pub layout: ViewLayout,
    pub group_by: ViewGroup,
    pub sort_by: ViewSort,
    pub sub_cards_mode: SubCardsMode,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateSavedView {
    pub name: String,
    pub board_id: Option<Uuid>,
    #[serde(default)]
    pub visibility: SavedViewVisibility,
    pub definition: SavedViewDefinition,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateSavedView {
    pub name: String,
    pub definition: SavedViewDefinition,
    pub expected_revision: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SavedView {
    pub id: Uuid,
    #[schema(required = true)]
    pub board_id: Option<Uuid>,
    pub name: String,
    #[schema(required = true)]
    pub owner_account_id: Option<Uuid>,
    #[schema(required = true)]
    pub created_by_account_id: Option<Uuid>,
    #[schema(required = true)]
    pub created_by_agent_id: Option<Uuid>,
    pub definition: SavedViewDefinition,
    pub revision: i64,
    #[schema(format = DateTime)]
    pub created_at: String,
    #[schema(format = DateTime)]
    pub updated_at: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SavedViewDefault {
    #[schema(required = true)]
    pub board_id: Option<Uuid>,
    pub source: SavedViewDefaultSource,
    #[schema(required = true)]
    pub view_id: Option<Uuid>,
    pub definition: SavedViewDefinition,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSavedViewDefault {
    pub view_id: Uuid,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<Uuid>)]
    pub expected_view_id: Option<Option<Uuid>>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SavedViewDefaultConflict {
    pub code: String,
    #[schema(required = true)]
    pub current_view_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AutoArchivePolicy {
    #[schema(required = true, minimum = 1, maximum = 3650)]
    pub days: Option<i32>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetAutoArchivePolicy {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[schema(required = true, minimum = 1, maximum = 3650)]
    pub days: Option<i32>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[schema(required = true, minimum = 1, maximum = 3650)]
    pub expected_days: Option<i32>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AutoArchivePolicyConflict {
    pub code: String,
    #[schema(required = true)]
    pub current_days: Option<i32>,
}
