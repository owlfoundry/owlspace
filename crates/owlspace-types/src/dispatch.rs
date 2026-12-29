//! Delivery lifecycle, Loop Guard policy, and advisory read models.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    channels::Message,
    connectors::DeliveryConnector,
    kanban::{ColumnCategory, MilestoneStatus, Priority},
    skills::SkillScope,
};

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DispatchCard {
    pub expected_revision: i64,
    pub target_agent_id: Uuid,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DispatchCardReceipt {
    pub delivery_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct RetryChannelDeliveryReceipt {
    pub delivery_id: Uuid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LoopGuardPolicy {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[schema(required = true, minimum = 0)]
    pub warning: Option<i32>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[schema(required = true, minimum = 0)]
    pub hard_stop: Option<i32>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetLoopGuardPolicy {
    pub expected: LoopGuardPolicy,
    pub policy: LoopGuardPolicy,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct LoopGuardPolicyConflict {
    pub code: String,
    pub current: LoopGuardPolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LoopGuardSource {
    System,
    Organization,
    Workspace,
    Board,
    Channel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct LoopGuardThreshold {
    pub value: i32,
    pub source: LoopGuardSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct EffectiveLoopGuard {
    pub warning: LoopGuardThreshold,
    pub hard_stop: LoopGuardThreshold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Queued,
    Running,
    Succeeded,
    Failed,
    Superseded,
    Unknown,
}

/// A managed Cloud Agent turn stopped for a human action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CloudInterventionReason {
    ApprovalRequired,
    InterventionRequired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TaskObservation {
    pub delivery_id: Uuid,
    pub status: TaskStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intervention_reason: Option<CloudInterventionReason>,
    #[serde(
        with = "time::serde::rfc3339::option",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub observed_at: Option<OffsetDateTime>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route_resolution: Option<RouteResolution>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RouteResolution {
    GreenfieldFallback,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaimDelivery {
    pub attempt_generation: i64,
    pub carrier_epoch: i64,
    pub applied_binding_version: i64,
    /// Re-offer a single-root Project delivery whose local pin changed before claim.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub project_pin_changed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_account_slot: Option<Uuid>,
    /// When present, confirms the executor enforces managed account selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_account_generation: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReconcileDelivery {
    pub attempt_generation: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliveryClaimFence {
    pub attempt_generation: i64,
    pub claim_generation: Uuid,
    pub carrier_epoch: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ReadDeliveryInput {
    pub attempt_generation: i64,
    pub claim_generation: Uuid,
    pub carrier_epoch: i64,
    /// Omit to re-read the first page of the same fixed range.
    pub cursor: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliveryReportRequest {
    #[serde(flatten)]
    pub fence: DeliveryClaimFence,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route_resolution: Option<RouteResolution>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct RenewDelivery {
    #[serde(flatten)]
    pub fence: DeliveryClaimFence,
    #[serde(default)]
    pub running: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryOutcome {
    Succeeded,
    Failed,
    ProjectRootsUnavailable,
    MultiRootUnsupported,
}

/// Safe diagnostic codes reported by a local ACP executor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryFailureReason {
    AcpAuthenticationRequired,
    AcpNativeAgentRequired,
    AcpInteractiveRequestDeclined,
    AcpPromptStartUnconfirmed,
    AcpSessionUnavailable,
}

impl DeliveryFailureReason {
    const ALL: [Self; 5] = [
        Self::AcpAuthenticationRequired,
        Self::AcpNativeAgentRequired,
        Self::AcpInteractiveRequestDeclined,
        Self::AcpPromptStartUnconfirmed,
        Self::AcpSessionUnavailable,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AcpAuthenticationRequired => "acp_authentication_required",
            Self::AcpNativeAgentRequired => "acp_native_agent_required",
            Self::AcpInteractiveRequestDeclined => "acp_interactive_request_declined",
            Self::AcpPromptStartUnconfirmed => "acp_prompt_start_unconfirmed",
            Self::AcpSessionUnavailable => "acp_session_unavailable",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|reason| reason.as_str() == code)
    }
}

impl<'de> Deserialize<'de> for DeliveryFailureReason {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = String::deserialize(deserializer)?;
        Self::from_code(&code)
            .ok_or_else(|| serde::de::Error::custom("unrecognized delivery failure reason"))
    }
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CompleteDelivery {
    #[serde(flatten)]
    pub fence: DeliveryClaimFence,
    pub terminal_operation_id: Uuid,
    pub outcome: DeliveryOutcome,
    /// Optional diagnostic for a failed local delivery. Does not alter terminal replay identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<DeliveryFailureReason>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliveryCompletion {
    pub outcome: DeliveryOutcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gate_id: Option<Uuid>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub struct DeliveryAccountPin {
    pub slot_id: Option<Uuid>,
    pub generation: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliveryLease {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_account: Option<DeliveryAccountPin>,
    pub claim_generation: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub lease_until: OffsetDateTime,
    /// Present for work claims only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_fence: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DeliveryClaim {
    Held {
        #[serde(flatten)]
        lease: DeliveryLease,
        input: DeliveryInput,
    },
    Redundant,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DeliveryReconciliation {
    Claimable,
    HeldByCaller {
        #[serde(flatten)]
        lease: DeliveryLease,
    },
    TerminalOrSuperseded,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeliveryInput {
    Card(Box<DeliveryCardInput>),
    Channel(Box<DeliveryChannelInput>),
    Automation(Box<AutomationInput>),
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum AutomationInput {
    Schedule(ScheduleDeliveryInput),
    Trigger(TriggerDeliveryInput),
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ScheduleDeliveryInput {
    pub schedule_id: Uuid,
    pub schedule_run_id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub scheduled_for: OffsetDateTime,
    pub config_revision: i64,
    pub prompt: String,
    pub anchor: Option<AutomationAnchorSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<DeliveryContext>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct TriggerDeliveryInput {
    pub trigger_id: Uuid,
    pub trigger_run_id: Uuid,
    pub config_revision: i64,
    pub instructions: String,
    pub source_event: AutomationSourceEvent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<DeliveryContext>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AutomationSourceEvent {
    #[serde(rename = "type")]
    pub event_type: String,
    pub event_id: Uuid,
    pub payload: serde_json::Value,
    pub anchor: Option<AutomationAnchorSummary>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AutomationAnchorSummary {
    pub board_id: Uuid,
    pub board_name: String,
    pub card_id: Option<Uuid>,
    pub card_title: Option<String>,
    pub card_revision: Option<i64>,
    pub card_category: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliveryCardInput {
    pub card_id: Uuid,
    pub board_id: Uuid,
    pub category: ColumnCategory,
    pub revision: i64,
    pub title: String,
    pub description_preview: String,
    pub source: DeliverySourceInput,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triggering_comment: Option<DeliveryCommentPreview>,
    pub priority: Priority,
    pub parent_card: Option<DeliveryRelatedCard>,
    pub milestone: Option<DeliveryMilestone>,
    pub labels: Vec<DeliveryLabel>,
    pub open_gate: Option<DeliveryOpenGate>,
    pub prerequisites: Vec<DeliveryRelatedCard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<DeliveryContext>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliverySourceInput {
    pub kind: Option<String>,
    pub id: Option<Uuid>,
    pub revision: Option<i64>,
    pub latest_input_id: Option<Uuid>,
    pub latest_input_seq: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliveryRelatedCard {
    pub id: Uuid,
    pub board_id: Uuid,
    pub card_number: i64,
    pub title: String,
    pub category: ColumnCategory,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_cancellation_comment: Option<DeliveryCommentPreview>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliveryCommentPreview {
    pub id: Uuid,
    pub revision: i64,
    pub body_preview: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliveryMilestone {
    pub id: Uuid,
    pub name: String,
    pub status: MilestoneStatus,
    #[schema(format = Date)]
    pub target_date: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliveryLabel {
    pub id: Uuid,
    pub name: String,
    pub color: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliveryOpenGate {
    pub id: Uuid,
    pub reason: String,
    pub system_opened: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliveryChannelInput {
    pub channel_id: Uuid,
    pub thread_epoch: i64,
    pub from_seq: i64,
    pub to_seq: i64,
    pub trigger_ref: Option<DeliveryMessageRef>,
    pub messages: Vec<DeliveryChannelEntry>,
    /// Pass this value as `cursor` to read the next page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub omitted_after_seq: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<DeliveryContext>,
}

#[derive(Debug, Default, Serialize, Deserialize, ToSchema)]
pub struct DeliveryContext {
    #[serde(rename = "self", skip_serializing_if = "Option::is_none")]
    pub self_identity: Option<DeliverySelf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<DeliveryMemory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<DeliverySkillEntry>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connectors: Vec<DeliveryConnector>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliverySelf {
    pub agent_id: Uuid,
    pub principal_id: Uuid,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_account_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_display_name: Option<String>,
    pub machine_id: Uuid,
    pub machine_name: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliverySkillEntry {
    pub scope: SkillScope,
    pub slug: String,
    pub description: String,
    pub digest: String,
}

#[derive(Debug, Default, Serialize, Deserialize, ToSchema)]
pub struct DeliveryMemory {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<MemoryContextSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<MemoryContextSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal: Option<MemoryContextSummary>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MemoryContextSummary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always_load: Option<MemoryAlwaysLoad>,
    pub index: Vec<MemoryIndexEntry>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MemoryAlwaysLoad {
    pub content: String,
    pub truncated: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MemoryIndexEntry {
    pub path: String,
    pub description: String,
}

/// Identifies a message version for a revision-fenced discussion read.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
pub struct DeliveryMessageRef {
    pub id: Uuid,
    pub seq: i64,
    pub revision: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum DeliveryChannelEntry {
    Full(Box<DeliveryChannelMessage>),
    Reference(DeliveryMessageRef),
}

impl DeliveryChannelEntry {
    #[must_use]
    pub fn reference(&self) -> DeliveryMessageRef {
        match self {
            Self::Full(row) => DeliveryMessageRef {
                id: row.message.metadata.id,
                seq: row.message.metadata.seq,
                revision: row.message.metadata.revision,
            },
            Self::Reference(reference) => *reference,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliveryChannelMessage {
    #[serde(flatten)]
    pub message: Message,
    pub attachments: Vec<DeliveryChatFile>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct DeliveryChatFile {
    pub id: Uuid,
    pub filename: String,
    pub size_bytes: i64,
    pub content_type: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ClaimDeliveryConflict {
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Present for `binding_stale` only; refresh before retrying this attempt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_binding_version: Option<i64>,
}
