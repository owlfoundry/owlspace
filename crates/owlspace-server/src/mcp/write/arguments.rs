//! Typed argument bodies for the write adapter. Serde remote definitions bind
//! directly to shared DTOs while keeping MCP-specific schema annotations local.

use owlspace_types::{automation as auto, discussion, files, kanban as dto};
use rmcp::schemars::{self, JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};
use time::OffsetDateTime;
use uuid::Uuid;

use super::super::schema;

const CARD_REFERENCE: &str = "Card UUID or Workspace reference such as #42.";

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct Create {
    #[schemars(with = "schema::Uuid")]
    pub(super) board_id: Uuid,
    #[serde(flatten)]
    #[serde(with = "CreateCard")]
    #[schemars(with = "CreateCard")]
    pub(super) body: dto::CreateCard,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct Card<T> {
    #[schemars(extend("description" = CARD_REFERENCE))]
    pub(super) card_id: String,
    #[serde(flatten)]
    pub(super) body: T,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct Resolve {
    #[schemars(with = "schema::Uuid")]
    pub(super) gate_id: Uuid,
    #[serde(flatten)]
    #[serde(with = "ResolveBlockingGate")]
    #[schemars(with = "ResolveBlockingGate")]
    pub(super) body: dto::ResolveBlockingGate,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct SendDm {
    #[schemars(with = "schema::Uuid")]
    pub(super) account_id: Uuid,
    #[serde(flatten)]
    pub(super) body: DmMessage,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct Post {
    #[schemars(with = "Option<schema::Uuid>")]
    pub(super) reply_to_message_id: Option<Uuid>,
    #[schemars(with = "schema::Uuid")]
    pub(super) channel_id: Uuid,
    pub(super) expected_thread_epoch: i64,
    #[serde(flatten)]
    pub(super) body: Message,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct Edit {
    #[schemars(with = "schema::Uuid")]
    pub(super) channel_id: Uuid,
    #[schemars(with = "schema::Uuid")]
    pub(super) message_id: Uuid,
    pub(super) expected_revision: i64,
    pub(super) idempotency_key: Option<String>,
    #[serde(flatten)]
    pub(super) body: Message,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct Message {
    pub(super) body: String,
    #[serde(default)]
    #[schemars(with = "Vec<schema::Uuid>")]
    pub(super) mentioned_account_ids: Vec<Uuid>,
    #[serde(default)]
    #[schemars(with = "Vec<schema::Uuid>")]
    pub(super) mentioned_agent_ids: Vec<Uuid>,
    #[schemars(with = "Option<Vec<schema::Uuid>>")]
    pub(super) card_ids: Option<Vec<Uuid>>,
    pub(super) card_numbers: Option<Vec<i64>>,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct Comment {
    pub(super) expected_revision: i64,
    #[serde(flatten)]
    pub(super) body: Message,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct UpdateSchedule {
    #[schemars(with = "schema::Uuid")]
    pub(super) schedule_id: Uuid,
    pub(super) expected_revision: i64,
    #[serde(flatten)]
    pub(super) fields: Schedule,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct Schedule {
    #[schemars(extend("description" = CARD_REFERENCE))]
    pub(super) card_id: Option<String>,
    #[serde(flatten)]
    #[serde(with = "ScheduleFields")]
    #[schemars(with = "ScheduleFields")]
    pub(super) fields: auto::ScheduleFields,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct UpdateTrigger {
    #[schemars(with = "schema::Uuid")]
    pub(super) trigger_id: Uuid,
    pub(super) expected_revision: i64,
    #[serde(flatten)]
    #[serde(with = "EventTriggerFields")]
    #[schemars(with = "EventTriggerFields")]
    pub(super) fields: auto::EventTriggerFields,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
#[serde(rename_all = "snake_case")]
pub(super) enum Transition {
    Pause,
    Resume,
    Delete,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct ScheduleState {
    #[schemars(with = "schema::Uuid")]
    pub(super) schedule_id: Uuid,
    pub(super) expected_revision: i64,
    pub(super) state: Transition,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct TriggerState {
    #[schemars(with = "schema::Uuid")]
    pub(super) trigger_id: Uuid,
    pub(super) expected_revision: i64,
    pub(super) state: Transition,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct SpaceVersion {
    #[schemars(with = "schema::Uuid")]
    pub(super) path_id: Uuid,
    #[schemars(with = "schema::Uuid")]
    pub(super) version_id: Uuid,
    #[serde(default)]
    #[schemars(schema_with = "space_scope")]
    pub(super) scope: owlspace_types::files::SpaceFileScope,
    #[schemars(with = "Option<schema::Uuid>")]
    pub(super) delivery_id: Option<Uuid>,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct Attachment {
    #[schemars(with = "schema::Uuid")]
    pub(super) attachment_id: Uuid,
}
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct Promote {
    #[schemars(with = "schema::Uuid")]
    pub(super) attachment_id: Uuid,
    #[serde(default)]
    #[schemars(schema_with = "workspace_scope")]
    pub(super) scope: owlspace_types::files::SpaceFileScope,
    #[serde(flatten)]
    #[serde(with = "PromoteAttachment")]
    #[schemars(with = "PromoteAttachment")]
    pub(super) body: owlspace_types::discussion::PromoteAttachment,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct PromoteSpace {
    #[serde(flatten)]
    pub(super) source: SpaceVersion,
    #[serde(flatten)]
    #[serde(with = "PromoteSpaceFile")]
    #[schemars(with = "PromoteSpaceFile")]
    pub(super) body: owlspace_types::files::PromoteSpaceFile,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct RetryArguments {
    pub(super) idempotency_key: Option<String>,
    #[serde(flatten)]
    #[schemars(skip)]
    pub(super) body: Map<String, Value>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct Workspace {
    #[schemars(with = "schema::Uuid")]
    pub(super) workspace_id: Uuid,
    #[serde(flatten)]
    #[schemars(skip)]
    pub(super) body: Map<String, Value>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct DmMessage {
    pub(super) body: String,
    #[serde(default)]
    #[schemars(with = "Vec<schema::Uuid>")]
    pub(super) mentioned_account_ids: Vec<Uuid>,
    #[serde(default)]
    #[schemars(with = "Vec<schema::Uuid>")]
    pub(super) mentioned_agent_ids: Vec<Uuid>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::CardFields")]
#[schemars(crate = "schemars")]
struct CardFields {
    title: String,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::ColumnRevisions")]
#[schemars(crate = "schemars")]
struct ColumnRevisions {
    expected_board_revision: i64,
    expected_column_revision: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::CreateCard")]
#[schemars(crate = "schemars")]
struct CreateCard {
    #[schemars(with = "schema::Uuid")]
    column_id: Uuid,
    #[serde(flatten, with = "ColumnRevisions")]
    #[schemars(with = "ColumnRevisions")]
    revisions: dto::ColumnRevisions,
    position: i64,
    #[schemars(with = "Option<schema::Uuid>")]
    source_channel_id: Option<Uuid>,
    #[schemars(with = "Option<schema::Uuid>")]
    source_message_id: Option<Uuid>,
    #[serde(default)]
    #[schemars(schema_with = "priority")]
    priority: dto::Priority,
    #[schemars(with = "Option<schema::Uuid>")]
    parent_card_id: Option<Uuid>,
    #[schemars(with = "Option<schema::Uuid>")]
    milestone_id: Option<Uuid>,
    #[serde(default)]
    #[schemars(with = "Vec<schema::Uuid>")]
    label_ids: Vec<Uuid>,
    #[serde(flatten, with = "CardFields")]
    #[schemars(with = "CardFields")]
    fields: dto::CardFields,
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::CardRevision")]
#[schemars(crate = "schemars")]
struct CardRevision {
    expected_revision: i64,
    #[schemars(with = "Option<schema::Uuid>")]
    run_fence: Option<Uuid>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::CardLocation")]
#[schemars(crate = "schemars", deny_unknown_fields)]
struct CardLocation {
    #[schemars(with = "schema::Uuid")]
    board_id: Uuid,
    #[schemars(with = "schema::Uuid")]
    column_id: Uuid,
    #[serde(flatten, with = "ColumnRevisions")]
    #[schemars(with = "ColumnRevisions")]
    revisions: dto::ColumnRevisions,
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::MoveCard")]
#[schemars(crate = "schemars")]
struct MoveCardBody {
    #[serde(flatten, with = "CardRevision")]
    #[schemars(with = "CardRevision")]
    revision: dto::CardRevision,
    #[serde(with = "CardLocation")]
    #[schemars(with = "CardLocation")]
    from: dto::CardLocation,
    #[serde(with = "CardLocation")]
    #[schemars(with = "CardLocation")]
    to: dto::CardLocation,
    position: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(crate = "schemars")]
pub(super) struct MoveCard(
    #[serde(with = "MoveCardBody")]
    #[schemars(with = "MoveCardBody")]
    pub(super) dto::MoveCard,
);

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
pub(super) struct OpenBlockingGate {
    pub(super) expected_revision: i64,
    pub(super) reason: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::ResolveBlockingGate")]
#[schemars(crate = "schemars")]
struct ResolveBlockingGate {
    expected_revision: i64,
    #[schemars(schema_with = "column_category")]
    destination: dto::ColumnCategory,
    note: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::UpdateCard", tag = "action", rename_all = "snake_case")]
#[schemars(crate = "schemars", transform = schema::flat_variants)]
enum UpdateBody {
    Update {
        #[serde(flatten, with = "CardRevision")]
        #[schemars(with = "CardRevision")]
        revision: dto::CardRevision,
        #[serde(flatten, with = "CardPatch")]
        #[schemars(with = "CardPatch")]
        fields: dto::CardPatch,
    },
    Archive {
        expected_revision: i64,
    },
    Reopen {
        expected_revision: i64,
    },
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::CardPatch")]
#[schemars(crate = "schemars")]
#[expect(
    clippy::option_option,
    reason = "omission, clear, and replace are distinct patches"
)]
struct CardPatch {
    #[serde(default, deserialize_with = "provided")]
    title: Option<String>,
    #[serde(default, deserialize_with = "provided")]
    description: Option<String>,
    #[serde(default, deserialize_with = "provided")]
    #[schemars(schema_with = "priority")]
    priority: Option<dto::Priority>,
    #[serde(default, deserialize_with = "provided")]
    #[schemars(extend("x-mcp-nullable" = true))]
    #[schemars(with = "Option<Option<schema::Uuid>>")]
    parent_card_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "provided")]
    #[schemars(extend("x-mcp-nullable" = true))]
    #[schemars(with = "Option<Option<schema::Uuid>>")]
    milestone_id: Option<Option<Uuid>>,
    #[serde(default, deserialize_with = "provided")]
    #[schemars(with = "Option<Vec<schema::Uuid>>")]
    label_ids: Option<Vec<Uuid>>,
}

fn provided<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(crate = "schemars")]
pub(super) struct Update(
    #[serde(with = "UpdateBody")]
    #[schemars(with = "UpdateBody")]
    pub(super) dto::UpdateCard,
);

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::NotifyFence", deny_unknown_fields)]
#[schemars(crate = "schemars")]
struct NotifyFence {
    attempt_generation: i64,
    #[schemars(with = "schema::Uuid")]
    claim_generation: Uuid,
    carrier_epoch: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::CardNotifyRequest", deny_unknown_fields)]
#[schemars(crate = "schemars")]
struct CardNotify {
    #[schemars(with = "String", extend("description" = CARD_REFERENCE))]
    card_id: dto::CardIdentifier,
    title: Option<String>,
    summary: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::ScheduleRunNotifyRequest", deny_unknown_fields)]
#[schemars(crate = "schemars")]
struct ScheduleNotify {
    #[schemars(with = "schema::Uuid")]
    schedule_run_id: Uuid,
    title: Option<String>,
    summary: String,
    #[serde(default)]
    needs_attention: bool,
    #[serde(with = "NotifyFence")]
    #[schemars(with = "NotifyFence")]
    fence: dto::NotifyFence,
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::TriggerRunNotifyRequest", deny_unknown_fields)]
#[schemars(crate = "schemars")]
struct TriggerNotify {
    #[schemars(with = "schema::Uuid")]
    trigger_run_id: Uuid,
    title: Option<String>,
    summary: String,
    #[serde(default)]
    needs_attention: bool,
    #[serde(with = "NotifyFence")]
    #[schemars(with = "NotifyFence")]
    fence: dto::NotifyFence,
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "dto::NotifyRequest", untagged)]
#[schemars(crate = "schemars", transform = schema::flat_variants)]
enum NotifyBody {
    Card(
        #[serde(with = "CardNotify")]
        #[schemars(with = "CardNotify")]
        dto::CardNotifyRequest,
    ),
    ScheduleRun(
        #[serde(with = "ScheduleNotify")]
        #[schemars(with = "ScheduleNotify")]
        dto::ScheduleRunNotifyRequest,
    ),
    TriggerRun(
        #[serde(with = "TriggerNotify")]
        #[schemars(with = "TriggerNotify")]
        dto::TriggerRunNotifyRequest,
    ),
}

#[derive(Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(crate = "schemars")]
pub(super) struct Notify(
    #[serde(with = "NotifyBody")]
    #[schemars(with = "NotifyBody")]
    pub(super) dto::NotifyRequest,
);

#[derive(Deserialize, JsonSchema)]
#[serde(
    remote = "auto::ScheduleTiming",
    tag = "kind",
    rename_all = "snake_case",
    deny_unknown_fields
)]
#[schemars(crate = "schemars", extend("type" = "object"))]
enum ScheduleTiming {
    Once {
        #[serde(with = "time::serde::rfc3339")]
        #[schemars(schema_with = "date_time")]
        once_at: OffsetDateTime,
    },
    Interval {
        interval_seconds: i64,
    },
    Cron {
        cron_expr: String,
    },
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "auto::ScheduleFields", deny_unknown_fields)]
#[schemars(crate = "schemars")]
struct ScheduleFields {
    name: String,
    #[serde(with = "ScheduleTiming")]
    #[schemars(with = "ScheduleTiming")]
    timing: auto::ScheduleTiming,
    timezone: String,
    prompt: String,
    #[schemars(with = "Option<schema::Uuid>")]
    board_id: Option<Uuid>,
    // The MCP wrapper decodes the public string reference before its body.
    #[schemars(skip)]
    card_id: Option<Uuid>,
    #[schemars(with = "Vec<schema::Uuid>")]
    target_agent_ids: Vec<Uuid>,
    #[serde(default = "default_failure_limit")]
    failure_limit: i32,
}

const fn default_failure_limit() -> i32 {
    5
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "auto::EventTriggerFields", deny_unknown_fields)]
#[schemars(crate = "schemars")]
struct EventTriggerFields {
    name: String,
    #[schemars(with = "Option<schema::Uuid>")]
    board_id: Option<Uuid>,
    #[schemars(schema_with = "event_type")]
    event_type: String,
    #[schemars(with = "Option<schema::Uuid>")]
    to_column_id: Option<Uuid>,
    instructions: String,
    #[schemars(with = "Vec<schema::Uuid>")]
    target_agent_ids: Vec<Uuid>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(crate = "schemars")]
pub(super) struct EventTrigger(
    #[serde(with = "EventTriggerFields")]
    #[schemars(with = "EventTriggerFields")]
    pub(super) auto::EventTriggerFields,
);

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "discussion::PromoteAttachment")]
#[schemars(crate = "schemars")]
struct PromoteAttachment {
    path: String,
    expected_revision: i64,
    operation_id: String,
    #[serde(default)]
    #[schemars(schema_with = "space_scope")]
    target_scope: files::SpaceFileScope,
    #[schemars(with = "Option<schema::Uuid>")]
    target_workspace_id: Option<Uuid>,
    #[schemars(with = "Option<schema::Uuid>")]
    delivery_id: Option<Uuid>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(remote = "files::PromoteSpaceFile")]
#[schemars(crate = "schemars")]
struct PromoteSpaceFile {
    path: String,
    expected_revision: i64,
    operation_id: String,
    #[serde(default)]
    #[schemars(schema_with = "space_scope")]
    target_scope: files::SpaceFileScope,
    #[schemars(with = "Option<schema::Uuid>")]
    target_workspace_id: Option<Uuid>,
}

fn priority(_: &mut SchemaGenerator) -> Schema {
    use dto::Priority::{High, Low, Medium, None, Urgent};
    json_schema!({ "type": "string", "enum": [None, Low, Medium, High, Urgent] })
}

fn column_category(_: &mut SchemaGenerator) -> Schema {
    use dto::ColumnCategory::{Active, Backlog, Blocked, Cancelled, Done, Ready, Review};
    json_schema!({ "type": "string", "enum": [Backlog, Ready, Active, Review, Blocked, Done, Cancelled] })
}

fn event_type(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "enum": crate::automation::triggers::EVENT_TYPES })
}

fn space_scope(_: &mut SchemaGenerator) -> Schema {
    use files::SpaceFileScope::{Organization, Personal, Workspace};
    json_schema!({ "type": "string", "enum": [Workspace, Organization, Personal] })
}

fn workspace_scope(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "enum": [files::SpaceFileScope::Workspace] })
}

fn date_time(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "format": "date-time" })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, from_value, json};

    use super::*;

    #[test]
    fn card_patch_preserves_explicit_null_and_action_specific_validation() {
        let mut args = json!({
            "card_id": "#42", "action": "update", "expected_revision": 3,
            "parent_card_id": null
        });
        let parsed: Card<Update> = from_value(args.clone()).unwrap();
        let dto::UpdateCard::Update { fields, .. } = parsed.body.0 else {
            panic!("expected a card patch");
        };
        assert_eq!(fields.parent_card_id, Some(None));
        assert!(fields.milestone_id.is_none());

        for field in ["title", "description", "priority", "label_ids"] {
            let mut invalid = args.clone();
            invalid[field] = Value::Null;
            assert!(from_value::<Card<Update>>(invalid).is_err(), "{field}");
        }
        args["action"] = json!("archive");
        args["title"] = json!(false);
        assert!(matches!(
            from_value::<Card<Update>>(args).unwrap().body.0,
            dto::UpdateCard::Archive {
                expected_revision: 3
            }
        ));
    }

    #[test]
    fn notify_preserves_numeric_card_ids_and_unambiguous_run_variants() {
        let card = json!({ "card_id": 42, "summary": "ready" });
        assert!(matches!(
            from_value::<Notify>(card).unwrap().0,
            dto::NotifyRequest::Card(dto::CardNotifyRequest {
                card_id: dto::CardIdentifier::Number(42),
                ..
            })
        ));
        let mut run = json!({
            "schedule_run_id": Uuid::nil(), "summary": "ready",
            "fence": { "attempt_generation": 1, "claim_generation": Uuid::nil() }
        });
        assert!(matches!(
            from_value::<Notify>(run.clone()).unwrap().0,
            dto::NotifyRequest::ScheduleRun(dto::ScheduleRunNotifyRequest {
                needs_attention: false,
                ..
            })
        ));
        run["card_id"] = json!("#42");
        assert!(from_value::<Notify>(run).is_err());
    }

    #[test]
    fn schedule_keeps_string_card_reference_default_and_rfc3339_timing() {
        let mut args = json!({
            "schedule_id": Uuid::nil(), "expected_revision": 2,
            "card_id": "#42", "name": "Check in", "timezone": "UTC",
            "timing": { "kind": "once", "once_at": "2027-01-01T00:00:00Z" },
            "prompt": "Check progress", "target_agent_ids": []
        });
        let parsed: UpdateSchedule = from_value(args.clone()).unwrap();
        assert_eq!(parsed.fields.card_id.as_deref(), Some("#42"));
        assert_eq!(parsed.fields.fields.failure_limit, 5);
        assert!(matches!(
            parsed.fields.fields.timing,
            auto::ScheduleTiming::Once { .. }
        ));
        args["timing"]["interval_seconds"] = json!(3600);
        assert!(from_value::<UpdateSchedule>(args).is_err());
    }
}
