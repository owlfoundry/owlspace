//! Workspace automation configuration and history wire models.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ScheduleTiming {
    Once {
        #[serde(with = "time::serde::rfc3339")]
        once_at: OffsetDateTime,
    },
    Interval {
        interval_seconds: i64,
    },
    Cron {
        cron_expr: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AutomationState {
    Active,
    Paused,
    Completed,
    Deleted,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ScheduleFields {
    pub name: String,
    pub timing: ScheduleTiming,
    pub timezone: String,
    pub prompt: String,
    pub board_id: Option<Uuid>,
    pub card_id: Option<Uuid>,
    pub target_agent_ids: Vec<Uuid>,
    #[serde(default = "default_failure_limit")]
    pub failure_limit: i32,
}

const fn default_failure_limit() -> i32 {
    5
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EventTriggerFields {
    pub name: String,
    pub board_id: Option<Uuid>,
    pub event_type: String,
    pub to_column_id: Option<Uuid>,
    pub instructions: String,
    pub target_agent_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct UpdateSchedule {
    pub expected_revision: i64,
    #[serde(flatten)]
    pub fields: ScheduleFields,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct UpdateEventTrigger {
    pub expected_revision: i64,
    #[serde(flatten)]
    pub fields: EventTriggerFields,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AutomationFence {
    pub expected_revision: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct AutomationRevision {
    pub id: Uuid,
    pub revision: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Schedule {
    pub id: Uuid,
    pub revision: i64,
    pub state: AutomationState,
    #[serde(flatten)]
    pub fields: ScheduleFields,
    #[serde(with = "time::serde::rfc3339::option")]
    pub next_run_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub retry_at: Option<OffsetDateTime>,
    pub consecutive_failures: i32,
    pub authorizer_account_id: Option<Uuid>,
    pub authorizer_principal_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct EventTrigger {
    pub id: Uuid,
    pub revision: i64,
    pub state: AutomationState,
    #[serde(flatten)]
    pub fields: EventTriggerFields,
    pub authorizer_account_id: Option<Uuid>,
    pub authorizer_principal_id: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ScheduleRun {
    pub id: Uuid,
    pub schedule_id: Uuid,
    pub schedule_revision: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub scheduled_for: OffsetDateTime,
    pub state: String,
    pub selected_agent_id: Option<Uuid>,
    pub prompt: String,
    pub board_id: Option<Uuid>,
    pub card_id: Option<Uuid>,
    pub authorizer_account_id: Option<Uuid>,
    pub authorizer_principal_id: Option<Uuid>,
    pub correlation_id: Uuid,
    pub reason: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub retry_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub terminal_at: Option<OffsetDateTime>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct TriggerRun {
    pub id: Uuid,
    pub trigger_id: Uuid,
    pub trigger_revision: i64,
    pub source_event_id: Uuid,
    pub source_event_type: String,
    pub source_event_payload: serde_json::Value,
    pub source_actor_kind: String,
    pub source_actor_account_id: Option<Uuid>,
    pub source_actor_principal_id: Option<Uuid>,
    pub state: String,
    pub selected_agent_id: Option<Uuid>,
    pub instructions: String,
    pub board_id: Option<Uuid>,
    pub card_id: Option<Uuid>,
    pub authorizer_account_id: Option<Uuid>,
    pub authorizer_principal_id: Option<Uuid>,
    pub correlation_id: Uuid,
    pub causation_id: Option<Uuid>,
    pub reason: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub retry_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub terminal_at: Option<OffsetDateTime>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum AutomationConflict {
    StaleRevision {
        message: String,
        current_revision: i64,
    },
    QuotaExceeded {
        scope: String,
        metric: String,
        limit: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        current: Option<i64>,
    },
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunHistoryQuery {
    pub limit: Option<u32>,
    pub cursor: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ScheduleRunHistory {
    pub runs: Vec<ScheduleRun>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct TriggerRunHistory {
    pub runs: Vec<TriggerRun>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}
