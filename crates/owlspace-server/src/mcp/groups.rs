//! Registered targets behind the three public MCP meta-tools.

use axum::http::{HeaderMap, HeaderName};
use rmcp::model::{
    CacheScope, CallToolRequestParams, ErrorData, JsonObject, ListToolsResult, Tool,
    ToolAnnotations,
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Server, collaboration, connectors, context, read, skills, write};
use crate::authority::WorkspaceAction;

pub(super) const DISCOVER: &str = "discover_tools";
pub(super) const READ: &str = "call_read_tool";
pub(super) const WRITE: &str = "call_write_tool";

pub(super) const GROUPS: &[(&str, &str)] = &[
    (
        "identity",
        "Inspect your identity and authorized Workspaces.",
    ),
    (
        "directory",
        "Find Workspace collaborators and dispatchable Agents.",
    ),
    ("kanban", "Coordinate work on Boards and Cards."),
    (
        "channels",
        "Read and participate in Workspace conversations.",
    ),
    ("inbox", "Review and update your personal Inbox."),
    ("context", "Read and maintain Instructions and Memory."),
    ("skills", "Find and read Workspace Skills."),
    ("files", "Find and share Workspace Files and attachments."),
    (
        "automation",
        "Inspect and manage scheduled or event-driven work.",
    ),
    (
        "connectors",
        "Find and invoke tools provided by configured Connectors.",
    ),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    Read,
    Write,
}

impl Effect {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Actor {
    Human,
    Agent,
    Both,
}

impl Actor {
    pub(super) const fn allows(self, is_agent: bool) -> bool {
        match self {
            Self::Human => !is_agent,
            Self::Agent => is_agent,
            Self::Both => true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pool {
    Local32,
    Connector64,
}

#[derive(Clone, Copy)]
pub(super) enum Handler {
    Read,
    Write,
    Context,
    Skill,
    Connector,
    Extension,
    Collaboration(collaboration::Route),
}

#[derive(Clone, Copy)]
pub(super) struct Target {
    pub group: &'static str,
    pub effect: Effect,
    pub action: WorkspaceAction,
    pub actor: Actor,
    pub requires_workspace: bool,
    pub requires_idempotency_key: bool,
    pub sse_progress: bool,
    pub pool: Pool,
    pub handler: Handler,
}

pub(super) struct Builtin {
    pub full_name: &'static str,
    pub name: &'static str,
    pub target: Target,
}

impl Builtin {
    pub(super) fn definition(&self) -> Tool {
        match self.target.handler {
            Handler::Read => read::tool(self.name),
            Handler::Write => write::tool(self.name),
            Handler::Context => context::tool(self.name),
            Handler::Skill => skills::tool(self.name),
            Handler::Connector => connectors::tool(self.name),
            Handler::Collaboration(route) => Some(route.definition(self.name)),
            Handler::Extension => unreachable!("extensions are registered at startup"),
        }
        .expect("registered tool definition")
    }
}

macro_rules! registry {
    ($($group:literal.$name:literal => $handler:ident($action:ident, $effect:ident, $actor:ident, $workspace:literal, $key:literal, $progress:literal, $pool:ident $(, $route:expr)?);)+) => {
        pub(super) const BUILTINS: &[Builtin] = &[$(Builtin {
            full_name: concat!($group, ".", $name),
            name: $name,
            target: Target {
                group: $group,
                effect: Effect::$effect,
                action: WorkspaceAction::$action,
                actor: Actor::$actor,
                requires_workspace: $workspace,
                requires_idempotency_key: $key,
                sse_progress: $progress,
                pool: Pool::$pool,
                handler: Handler::$handler $(($route))?,
            },
        }),+];
    }
}

// Authorization action and observable effect are independent: personal state is a
// write using Read authorization, while Connector inspection requires Write authority.
registry! {
    "identity"."whoami" => Read(Read, Read, Both, false, false, true, Local32);
    "identity"."list_workspaces" => Read(Read, Read, Both, false, false, true, Local32);
    "kanban"."list_boards" => Read(Read, Read, Both, true, false, true, Local32);
    "kanban"."list_columns" => Read(Read, Read, Both, true, false, true, Local32);
    "kanban"."list_cards" => Read(Read, Read, Both, true, false, true, Local32);
    "kanban"."get_card" => Read(Read, Read, Both, true, false, true, Local32);
    "kanban"."get_card_comment" => Read(Read, Read, Both, true, false, true, Local32);
    "kanban"."create_card" => Write(Write, Write, Both, true, false, false, Local32);
    "kanban"."update_card" => Write(Write, Write, Both, true, false, false, Local32);
    "kanban"."move_card" => Write(Write, Write, Both, true, false, false, Local32);
    "kanban"."open_blocking_gate" => Write(Write, Write, Both, true, false, false, Local32);
    "kanban"."resolve_blocking_gate" => Write(Write, Write, Both, true, false, false, Local32);
    "kanban"."add_card_comment" => Write(Write, Write, Both, true, true, false, Local32);
    "channels"."list_channels" => Read(Read, Read, Both, true, false, true, Local32);
    "channels"."get_channel_messages" => Read(Read, Read, Both, true, false, true, Local32);
    "channels"."get_channel_message" => Read(Read, Read, Both, true, false, true, Local32);
    "channels"."send_dm_to_member" => Write(Write, Write, Agent, true, true, false, Local32);
    "channels"."post_channel_message" => Write(Write, Write, Both, true, true, false, Local32);
    "channels"."edit_channel_message" => Write(Write, Write, Both, true, false, false, Local32);
    "directory"."list_members" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/directory/members"));
    "directory"."list_agents" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/directory/agents"));
    "kanban"."create_board" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("post", "/boards"));
    "kanban"."update_board" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("patch", "/boards/{board}"));
    "kanban"."create_column" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("post", "/boards/{board}/columns"));
    "kanban"."update_column" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("patch", "/boards/{board}/columns/{column}"));
    "kanban"."retire_column" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("delete", "/boards/{board}/columns/{column}"));
    "kanban"."assign_card" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("put", "/cards/{card}/assignees"));
    "kanban"."dispatch_card" => Collaboration(Write, Write, Both, true, true, false, Local32, collaboration::Route::new("post", "/cards/{card}/dispatch"));
    "kanban"."claim_card" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("post", "/cards/{card}/claims"));
    "kanban"."get_card_activity" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/cards/{card}/activity"));
    "kanban"."add_card_dependency" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("put", "/cards/{card}/dependencies/{prerequisite}"));
    "kanban"."remove_card_dependency" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("delete", "/cards/{card}/dependencies/{prerequisite}"));
    "kanban"."list_card_artifacts" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/cards/{card}/artifacts"));
    "kanban"."create_card_artifact" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("post", "/cards/{card}/artifacts"));
    "kanban"."remove_card_artifact" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("delete", "/cards/{card}/artifacts/{artifact}"));
    "kanban"."edit_card_comment" => Collaboration(Write, Write, Both, true, true, false, Local32, collaboration::Route::new("patch", "/cards/{card}/comments/{comment}"));
    "kanban"."delete_card_comment" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("delete", "/cards/{card}/comments/{comment}"));
    "kanban"."list_labels" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/labels"));
    "kanban"."create_label" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("post", "/labels"));
    "kanban"."update_label" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("patch", "/labels/{id}").id("label_id"));
    "kanban"."archive_label" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("delete", "/labels/{id}").id("label_id"));
    "kanban"."list_milestones" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/milestones"));
    "kanban"."create_milestone" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("post", "/milestones"));
    "kanban"."update_milestone" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("patch", "/milestones/{id}").id("milestone_id"));
    "kanban"."archive_milestone" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("delete", "/milestones/{id}").id("milestone_id"));
    "kanban"."list_saved_views" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/saved-views"));
    "kanban"."get_saved_view" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/saved-views/{id}").id("view_id"));
    "kanban"."create_saved_view" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("post", "/saved-views"));
    "kanban"."update_saved_view" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("patch", "/saved-views/{id}").id("view_id"));
    "kanban"."delete_saved_view" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("delete", "/saved-views/{id}").id("view_id"));
    "kanban"."get_card_follow" => Collaboration(Read, Read, Human, true, false, true, Local32, collaboration::Route::new("get", "/cards/{card}/follow"));
    "kanban"."set_card_follow" => Collaboration(Read, Write, Human, true, false, false, Local32, collaboration::Route::new("put", "/cards/{card}/follow"));
    "kanban"."resume_card_guard" => Collaboration(Write, Write, Human, true, true, false, Local32, collaboration::Route::new("post", "/cards/{card}/loop-guard/resume"));
    "channels"."get_channel" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/channels/{channel}"));
    "channels"."create_channel" => Collaboration(Write, Write, Human, true, false, false, Local32, collaboration::Route::new("post", "/channels"));
    "channels"."update_channel" => Collaboration(Write, Write, Human, true, false, false, Local32, collaboration::Route::new("patch", "/channels/{channel}"));
    "channels"."set_channel_member" => Collaboration(Write, Write, Human, true, false, false, Local32, collaboration::Route::new("put", "/channels/{channel}/members/{kind}/{id}").id("member_id"));
    "channels"."remove_channel_member" => Collaboration(Write, Write, Human, true, false, false, Local32, collaboration::Route::new("delete", "/channels/{channel}/members/{kind}/{id}").id("member_id"));
    "channels"."mark_channel_read" => Collaboration(Read, Write, Human, true, false, false, Local32, collaboration::Route::new("put", "/channels/{channel}/read-cursor"));
    "channels"."reset_channel_thread" => Collaboration(Write, Write, Human, true, false, false, Local32, collaboration::Route::new("post", "/channels/{channel}/reset-thread"));
    "channels"."resume_channel_guard" => Collaboration(Write, Write, Human, true, true, false, Local32, collaboration::Route::new("post", "/channels/{channel}/loop-guard/resume"));
    "channels"."open_agent_dm" => Collaboration(Write, Write, Human, true, false, false, Local32, collaboration::Route::new("put", "/agent-dms/{agent}"));
    "channels"."open_human_dm" => Collaboration(Read, Write, Human, true, false, false, Local32, collaboration::Route::new("put", "/human-dms/{account}"));
    "channels"."delete_channel_message" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("delete", "/channels/{channel}/messages/{message}"));
    "channels"."create_card_from_message" => Collaboration(Write, Write, Both, true, false, false, Local32, collaboration::Route::new("post", "/boards/{board}/cards").source());
    "inbox"."list_inbox" => Collaboration(Read, Read, Human, true, false, true, Local32, collaboration::Route::new("get", "/inbox"));
    "inbox"."list_inbox_notices" => Collaboration(Read, Read, Human, true, false, true, Local32, collaboration::Route::new("get", "/inbox/notices"));
    "inbox"."mark_read" => Collaboration(Read, Write, Human, true, false, false, Local32, collaboration::Route::new("post", "/inbox/read"));
    "inbox"."mark_done" => Collaboration(Read, Write, Human, true, false, false, Local32, collaboration::Route::new("post", "/inbox/done"));
    "inbox"."reopen" => Collaboration(Read, Write, Human, true, false, false, Local32, collaboration::Route::new("post", "/inbox/reopen"));
    "files"."list_attachments" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/attachments"));
    "context"."get_instructions" => Context(Read, Read, Both, true, false, true, Local32);
    "context"."instruction_list" => Context(Read, Read, Both, true, false, true, Local32);
    "context"."instruction_create" => Context(Write, Write, Both, true, false, false, Local32);
    "context"."instruction_edit" => Context(Write, Write, Both, true, false, false, Local32);
    "context"."instruction_update" => Context(Write, Write, Both, true, false, false, Local32);
    "context"."instruction_delete" => Context(Write, Write, Both, true, false, false, Local32);
    "context"."memory_file_view" => Context(Read, Read, Both, true, false, true, Local32);
    "context"."memory_file_grep" => Context(Read, Read, Both, true, false, true, Local32);
    "context"."memory_file_create" => Context(Write, Write, Both, true, false, false, Local32);
    "context"."memory_file_edit" => Context(Write, Write, Both, true, false, false, Local32);
    "context"."memory_file_append" => Context(Write, Write, Both, true, false, false, Local32);
    "context"."memory_file_move" => Context(Write, Write, Both, true, false, false, Local32);
    "context"."memory_file_delete" => Context(Write, Write, Both, true, false, false, Local32);
    "skills"."list_skills" => Skill(Read, Read, Both, true, false, true, Local32);
    "skills"."read_skill" => Skill(Read, Read, Both, true, false, true, Local32);
    "files"."list_space_files" => Read(Read, Read, Both, true, false, true, Local32);
    "files"."get_space_file_download_url" => Write(Read, Read, Both, true, false, false, Local32);
    "files"."get_attachment_download_url" => Write(Read, Read, Both, true, false, false, Local32);
    "files"."promote_attachment_to_space_file" => Write(Write, Write, Both, true, false, false, Local32);
    "files"."promote_space_file" => Write(Write, Write, Both, true, false, false, Local32);
    "automation"."list_schedules" => Read(Read, Read, Both, true, false, true, Local32);
    "automation"."list_schedule_runs" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/schedules/{schedule}/runs"));
    "automation"."get_schedule_run" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/schedule-runs/{run}"));
    "automation"."list_trigger_runs" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/event-triggers/{trigger}/runs"));
    "automation"."get_trigger_run" => Collaboration(Read, Read, Both, true, false, true, Local32, collaboration::Route::new("get", "/trigger-runs/{run}"));
    "automation"."create_schedule" => Write(AutomationWrite, Write, Both, true, true, false, Local32);
    "automation"."update_schedule" => Write(AutomationWrite, Write, Both, true, true, false, Local32);
    "automation"."set_schedule_state" => Write(AutomationWrite, Write, Both, true, true, false, Local32);
    "automation"."list_event_triggers" => Read(Read, Read, Both, true, false, true, Local32);
    "automation"."create_event_trigger" => Write(AutomationWrite, Write, Both, true, true, false, Local32);
    "automation"."update_event_trigger" => Write(AutomationWrite, Write, Both, true, true, false, Local32);
    "automation"."set_event_trigger_state" => Write(AutomationWrite, Write, Both, true, true, false, Local32);
    "automation"."agent_notify" => Write(Write, Write, Agent, true, true, false, Local32);
    "connectors"."list_connectors" => Connector(Write, Read, Both, true, false, false, Local32);
    "connectors"."list_connector_tools" => Connector(Write, Read, Both, true, false, false, Local32);
    "connectors"."discover_connector_tools" => Connector(Write, Read, Both, true, false, false, Local32);
    "connectors"."describe_connector_tool" => Connector(Write, Read, Both, true, false, false, Local32);
    "connectors"."call_tool" => Connector(Write, Write, Both, true, false, false, Connector64);
}

pub(super) fn public_tool(name: &str) -> Option<Tool> {
    let workspace = json!({"type":"string","format":"uuid","x-mcp-header":"Workspace-Id"});
    let (description, properties, required) = match name {
        DISCOVER => (
            "Find authorized tool groups, search targets, or request their full argument schemas.",
            json!({
                "workspace_id": {"type":"string","format":"uuid"},
                "group": {"type":"string"}, "query": {"type":"string"},
                "tools": {"type":"array","items":{"type":"string"},"minItems":1,"maxItems":50},
                "detail": {"type":"string","enum":["groups","summary","full"]},
                "cursor": {"type":"string"}, "limit": {"type":"integer","minimum":1,"maximum":50}
            }),
            json!([]),
        ),
        READ | WRITE => (
            if name == READ {
                "Run an authorized read target."
            } else {
                "Run an authorized write target."
            },
            json!({"tool":{"type":"string"},"workspace_id":workspace,"arguments":{"type":"object"}}),
            json!(["tool"]),
        ),
        _ => return None,
    };
    let is_read = name != WRITE;
    let schema = json!({"type":"object","properties":properties,"required":required,"additionalProperties":false});
    Some(
        Tool::new(
            name.to_owned(),
            description,
            schema.as_object().unwrap().clone(),
        )
        .with_annotations(
            ToolAnnotations::new()
                .read_only(is_read)
                .idempotent(is_read)
                .destructive(!is_read)
                .open_world(!is_read),
        ),
    )
}

pub(super) fn list(cursor: Option<&str>) -> Result<ListToolsResult, ErrorData> {
    if cursor.is_some() {
        return Err(invalid("tools/list has no continuation cursor"));
    }
    Ok(ListToolsResult::with_all_items(
        [DISCOVER, READ, WRITE]
            .into_iter()
            .filter_map(public_tool)
            .collect(),
    )
    .with_cache_scope(CacheScope::Private)
    .with_ttl_ms(0))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallArguments {
    tool: String,
    workspace_id: Option<Uuid>,
    #[serde(default)]
    arguments: JsonObject,
}

pub(super) struct Invocation {
    pub target: Target,
    pub request: CallToolRequestParams,
}

impl Server {
    pub(super) fn decode_target(
        &self,
        request: &CallToolRequestParams,
        headers: &HeaderMap,
    ) -> Result<Invocation, ErrorData> {
        let expected = match request.name.as_ref() {
            READ => Effect::Read,
            WRITE => Effect::Write,
            _ => return Err(invalid("Unknown meta-tool")),
        };
        let mut args: CallArguments =
            serde_json::from_value(Value::Object(request.arguments.clone().unwrap_or_default()))
                .map_err(|_| invalid("Invalid tool envelope"))?;
        if args.arguments.contains_key("workspace_id") {
            return Err(invalid("workspace_id belongs only in the tool envelope"));
        }
        let (target, name) =
            if let Some(builtin) = BUILTINS.iter().find(|item| item.full_name == args.tool) {
                (builtin.target, builtin.name.to_owned())
            } else if let Some(tool) = self.catalog.tools.get(&args.tool) {
                (tool.target(), args.tool)
            } else {
                return Err(invalid("Unknown target tool"));
            };
        if target.effect != expected {
            return Err(invalid("Target effect does not match the meta-tool"));
        }
        if target.requires_workspace != args.workspace_id.is_some() {
            return Err(invalid(if target.requires_workspace {
                "Target requires workspace_id"
            } else {
                "Target does not accept workspace_id"
            }));
        }
        let header =
            super::single_value(headers, HeaderName::from_static("mcp-param-workspace-id"))
                .map_err(|()| {
                    ErrorData::header_mismatch("Repeated Mcp-Param-Workspace-Id", None)
                })?;
        if let Some(header) = header
            && header
                .to_str()
                .ok()
                .and_then(|value| Uuid::parse_str(value).ok())
                .is_none_or(|id| Some(id) != args.workspace_id)
        {
            return Err(ErrorData::header_mismatch(
                "Mcp-Param-Workspace-Id does not match workspace_id",
                None,
            ));
        }
        if let Some(workspace_id) = args.workspace_id {
            args.arguments
                .insert("workspace_id".into(), json!(workspace_id));
        }
        Ok(Invocation {
            target,
            request: CallToolRequestParams::new(name).with_arguments(args.arguments),
        })
    }
}

pub(super) fn invalid(message: &'static str) -> ErrorData {
    ErrorData::invalid_params(message, None)
}

pub(super) fn argument_schema(definition: &Tool) -> Value {
    let mut schema = Value::Object((*definition.input_schema).clone());
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        properties.remove("workspace_id");
    }
    if let Some(required) = schema.get_mut("required").and_then(Value::as_array_mut) {
        required.retain(|item| item != "workspace_id");
    }
    schema
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_targets_have_standalone_schemas() {
        let mut names = std::collections::HashSet::new();
        for builtin in BUILTINS {
            assert!(names.insert(builtin.full_name));
            let schema = argument_schema(&builtin.definition());
            assert_eq!(schema["type"], "object", "{}", builtin.full_name);
            assert!(schema["properties"].get("workspace_id").is_none());
            let name = builtin.full_name;
            let serialized = schema.to_string();
            assert!(!serialized.contains("x-mcp-header"), "{name}");
            if !matches!(
                builtin.target.handler,
                Handler::Collaboration(_) | Handler::Extension
            ) {
                assert!(!serialized.contains(r#""$ref""#), "{name}");
                assert!(!serialized.contains(r#""$defs""#), "{name}");
                assert_eq!(schema["additionalProperties"], false, "{name}");
                let properties = schema["properties"].as_object().expect(name);
                for field in schema["required"].as_array().expect(name) {
                    assert!(
                        properties.contains_key(field.as_str().expect(name)),
                        "{name}: {field}"
                    );
                }
            }
        }
    }

    #[test]
    fn typed_reads_and_connector_variants_keep_their_discovery_contracts() {
        let discover = |name| {
            let builtin = BUILTINS
                .iter()
                .find(|builtin| builtin.full_name == name)
                .expect(name);
            argument_schema(&builtin.definition())
        };
        let files = discover("files.list_space_files");
        assert_eq!(files["properties"]["scope"]["default"], "workspace");
        assert_eq!(
            files["properties"]["prefix"],
            json!({"type":"string","maxLength":1024})
        );
        assert_eq!(
            files["properties"]["limit"],
            json!({"type":"integer","minimum":1,"maximum":50,"default":50})
        );
        let cards = discover("kanban.list_cards");
        assert_eq!(cards["required"], json!([]));
        assert_eq!(
            cards["properties"]["board_id"],
            json!({"type":"string","format":"uuid"})
        );
        assert_eq!(cards["properties"]["priorities"]["type"], "array");
        let skill = discover("skills.read_skill");
        assert_eq!(skill["required"], json!(["scope", "slug"]));
        assert_eq!(skill["properties"]["path"]["default"], "SKILL.md");
        let browse = discover("connectors.list_connector_tools");
        let search = discover("connectors.discover_connector_tools");
        assert!(browse["properties"].get("query").is_none());
        assert_eq!(browse["properties"]["detail"]["default"], "auto");
        assert_eq!(search["required"], json!(["query"]));
        let describe = discover("connectors.describe_connector_tool");
        let call = discover("connectors.call_tool");
        assert!(describe["properties"].get("arguments").is_none());
        let mut required = call["required"].as_array().unwrap().clone();
        required.sort_by_cached_key(Value::to_string);
        assert_eq!(required, ["arguments", "connector", "scope", "tool"]);
        assert_eq!(call["properties"]["arguments"], json!({"type": "object"}));
        for name in [READ, WRITE] {
            let public = public_tool(name).unwrap();
            assert_eq!(
                public.input_schema["properties"]["workspace_id"]["x-mcp-header"],
                "Workspace-Id"
            );
        }
    }

    #[test]
    fn typed_arguments_preserve_discovery_projections() {
        let discover = |name| {
            let builtin = BUILTINS
                .iter()
                .find(|builtin| builtin.full_name == name)
                .expect(name);
            argument_schema(&builtin.definition())
        };
        let update = discover("kanban.update_card");
        let mut required = update["required"].as_array().unwrap().clone();
        required.sort_by_cached_key(Value::to_string);
        assert_eq!(required, ["action", "card_id", "expected_revision"]);
        let fields = update["properties"].as_object().unwrap();
        assert_eq!(
            fields["action"],
            json!({"type":"string","enum":["update","archive","reopen"]})
        );
        for (field, property) in fields {
            if matches!(field.as_str(), "parent_card_id" | "milestone_id") {
                assert_eq!(property["type"], json!(["string", "null"]), "{field}");
            } else {
                assert!(property["type"].is_string(), "{field}: {property}");
            }
        }
        assert!(fields.contains_key("parent_card_id") && fields.contains_key("milestone_id"));

        let notify = discover("automation.agent_notify");
        assert_eq!(notify["required"], json!(["summary"]));
        let fields = &notify["properties"];
        assert_eq!(
            fields["card_id"],
            json!({"type":"string","description":"Card UUID or Workspace reference such as #42."})
        );
        assert_eq!(fields["fence"]["additionalProperties"], false);

        let schedule = discover("automation.create_schedule");
        let timing = &schedule["properties"]["timing"];
        assert_eq!(timing["type"], "object");
        let branches = timing["oneOf"].as_array().unwrap();
        assert_eq!(branches.len(), 3);
        for (branch, kind) in branches.iter().zip(["once", "interval", "cron"]) {
            assert_eq!(branch["properties"]["kind"], json!({"const":kind}));
        }
        assert_eq!(branches[0]["properties"]["once_at"]["format"], "date-time");
        assert_eq!(schedule["properties"]["idempotency_key"]["type"], "string");
        assert!(
            !schedule["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|field| field == "idempotency_key")
        );

        let promotion = discover("files.promote_attachment_to_space_file");
        assert_eq!(
            promotion["properties"]["scope"]["enum"],
            json!(["workspace"])
        );
        assert_eq!(
            promotion["properties"]["target_scope"]["enum"],
            json!(["workspace", "organization", "personal"])
        );

        let grep = discover("context.memory_file_grep");
        assert_eq!(
            grep["properties"]["limit"],
            json!({"type":"integer","minimum":1,"maximum":100,"default":20})
        );
        let instruction = discover("context.instruction_update");
        assert_eq!(
            instruction["properties"]["position"],
            json!({"type":"integer","minimum":i32::MIN,"maximum":i32::MAX})
        );
    }
}
