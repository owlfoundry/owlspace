use axum::{
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::IntoResponse,
};
use owlspace_types::{automation as auto, kanban as dto};
use rmcp::model::{CallToolRequestParams, CallToolResult, ErrorData, Tool, ToolAnnotations};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::{
    Server,
    managed::InvocationCaller,
    read::{self, card_ref},
};
use crate::{
    auth::{
        McpCaller,
        channels::write::message_mutation,
        kanban::write::{card_fields, category, committed_card, location},
    },
    authority::WorkspaceScope,
    automation::{self, schedules::Schedules, triggers::EventTriggers},
    channels::{self, Channels},
    kanban::{self, CardAction, CardChange, Command, Kanban, Revision, links::CardLinkScope},
};

// A single catalog feeds discovery, synchronous routing-header validation, and dispatch.
macro_rules! write_tools {
    ($($name:ident: $description:literal, $mode:ident, $params:literal;)+) => {
        pub(super) fn tool(name: &str) -> Option<Tool> {
            match name { $(stringify!($name) => Some(definition(name, $description, Mode::$mode, $params)),)+ _ => None }
        }
        impl Server {
            pub(super) async fn call_write(&self, caller: &McpCaller, request: CallToolRequestParams, headers: &HeaderMap) -> Result<CallToolResult, ErrorData> {
                self.call_write_as(InvocationCaller::Bearer(caller), request, headers).await
            }

            pub(super) async fn call_write_managed(&self, caller: &crate::dispatch::ManagedToolCaller, request: CallToolRequestParams, headers: &HeaderMap) -> Result<CallToolResult, ErrorData> {
                self.call_write_as(InvocationCaller::Managed(caller), request, headers).await
            }

            async fn call_write_as(&self, caller: InvocationCaller<'_>, mut request: CallToolRequestParams, headers: &HeaderMap) -> Result<CallToolResult, ErrorData> {
                let mut args = request.arguments.take().unwrap_or_default();
                let workspace_id = serde_json::from_value(args.remove("workspace_id").unwrap_or_default())
                    .map_err(|_| invalid("workspace_id must be a UUID"))?;
                let scope = match caller {
                    InvocationCaller::Bearer(caller) if caller.workspaces.contains_key(&workspace_id) => WorkspaceScope { organization_id: caller.organization_id, workspace_id },
                    InvocationCaller::Managed(caller) if caller.scope().workspace_id == workspace_id => caller.scope(),
                    _ => return Err(read::hidden()),
                };
                let value = match request.name.as_ref() {
                    $(stringify!($name) => {
                        let (args, idempotency_key) = if Mode::$mode.requires_key() {
                            let retry: RetryArguments = parse(args)?;
                            (retry.body, retry.idempotency_key)
                        } else {
                            (args, None)
                        };
                        check_fields(&args, $params)?;
                        let call = Write { server: self, caller, scope, headers, idempotency_key: idempotency_key.as_deref() };
                        encode(call.$name(parse(args)?).await?)?
                    },)+
                    _ => return Err(invalid("Unknown tool")),
                };
                Ok(CallToolResult::structured(value))
            }
        }
    }
}

write_tools! {
    create_card: "Create a Card at a revision-fenced Board and Column position.", Add, "board_id:u column_id:u expected_board_revision:i expected_column_revision:i position:i title:s description:s? priority:p? parent_card_id:u? milestone_id:u? label_ids:U? source_channel_id:u? source_message_id:u?";
    update_card: "Update, archive or reopen a Card at its current revision.", Replace, "card_id:c expected_revision:i run_fence:u? action:a title:s? description:s? priority:p? parent_card_id:u? milestone_id:u? label_ids:U?";
    move_card: "Move a Card between revision-fenced Board and Column positions.", Replace, "card_id:c expected_revision:i run_fence:u? from:l to:l position:i";
    open_blocking_gate: "Open a Blocking Gate on a Card at its current revision.", Add, "card_id:c expected_revision:i reason:s";
    resolve_blocking_gate: "Resolve a specific Blocking Gate and select the next Card state.", Replace, "card_id:c gate_id:u expected_revision:i destination:d note:s?";
    add_card_comment: "Add a Card comment with optional mentions and explicit or Markdown Card links.", Retry, "card_id:c expected_revision:i body:s mentioned_account_ids:U? mentioned_agent_ids:U? card_ids:U? card_numbers:I?";
    send_dm_to_member: "Start a DM as this Agent with a Workspace member (epoch 1). For an existing conversation use post_channel_message with its current epoch.", Retry, "account_id:u body:s mentioned_account_ids:U? mentioned_agent_ids:U?";
    post_channel_message: "Post a visible reply in the same Channel or Agent DM at its current thread epoch. Use reply_to_message_id only in public or private Channels.", Retry, "channel_id:u expected_thread_epoch:i reply_to_message_id:u? body:s mentioned_account_ids:U? mentioned_agent_ids:U? card_ids:U? card_numbers:I?";
    edit_channel_message: "Edit your message at its current revision in a visible Channel or Agent DM. Reuse an optional idempotency key to retry the same edit.", Replace, "channel_id:u message_id:u expected_revision:i body:s mentioned_account_ids:U? mentioned_agent_ids:U? card_ids:U? card_numbers:I? idempotency_key:s?";
    get_space_file_download_url: "Issue a short-lived download URL for a Space File version.", Read, "path_id:u version_id:u scope:D? delivery_id:u?";
    get_attachment_download_url: "Issue a short-lived download URL for a visible Chat File attachment.", Read, "attachment_id:u";
    promote_attachment_to_space_file: "Copy a visible Chat File into a revision-fenced Space File path.", Replace, "attachment_id:u scope:W? target_scope:D? target_workspace_id:u? delivery_id:u? path:s expected_revision:i operation_id:s";
    promote_space_file: "Copy a readable immutable Space File version into a revision-fenced destination path.", Replace, "path_id:u version_id:u scope:D? target_scope:D? target_workspace_id:u? delivery_id:u? path:s expected_revision:i operation_id:s";
    agent_notify: "Notify a human about a Card or claimed automation run (Agent Credential required).", Retry, "card_id:c? schedule_run_id:u? trigger_run_id:u? fence:f? title:s? summary:s needs_attention:b?";
    create_schedule: "Create a schedule for authorized target Agents.", AutomationRetry, "name:s timing:t timezone:s prompt:s board_id:u? card_id:c? target_agent_ids:U failure_limit:i?";
    update_schedule: "Replace schedule fields at the expected revision.", AutomationRetryReplace, "schedule_id:u expected_revision:i name:s timing:t timezone:s prompt:s board_id:u? card_id:c? target_agent_ids:U failure_limit:i?";
    set_schedule_state: "Pause, resume, or delete a schedule at the expected revision.", AutomationRetryReplace, "schedule_id:u expected_revision:i state:m";
    create_event_trigger: "Create an event trigger for authorized target Agents.", AutomationRetry, "name:s board_id:u? event_type:e to_column_id:u? instructions:s target_agent_ids:U";
    update_event_trigger: "Replace event trigger fields at the expected revision.", AutomationRetryReplace, "trigger_id:u expected_revision:i name:s board_id:u? event_type:e to_column_id:u? instructions:s target_agent_ids:U";
    set_event_trigger_state: "Pause, resume, or delete an event trigger at the expected revision.", AutomationRetryReplace, "trigger_id:u expected_revision:i state:m";
}

#[derive(Clone, Copy)]
enum Mode {
    Read,
    Add,
    Replace,
    Retry,
    AutomationRetry,
    AutomationRetryReplace,
}

impl Mode {
    const fn requires_key(self) -> bool {
        matches!(
            self,
            Self::Retry | Self::AutomationRetry | Self::AutomationRetryReplace
        )
    }
}

fn definition(name: &str, description: &str, mode: Mode, params: &str) -> Tool {
    let mut properties = Map::from_iter([(
        "workspace_id".into(),
        json!({"type":"string","format":"uuid","x-mcp-header":"Workspace-Id"}),
    )]);
    let mut required = vec!["workspace_id"];
    for field in params.split_whitespace() {
        let (field, ty) = field.split_once(':').expect("field:type");
        let optional = ty.ends_with('?');
        let mut schema = schema(ty.trim_end_matches('?'));
        if name == "update_card" && matches!(field, "parent_card_id" | "milestone_id") {
            schema["type"] = json!(["string", "null"]);
        }
        if !optional {
            required.push(field);
        }
        if let Some(header) = match field {
            "board_id" => Some("Board-Id"),
            "card_id" => Some("Card-Id"),
            "channel_id" => Some("Channel-Id"),
            "schedule_id" => Some("Schedule-Id"),
            "trigger_id" => Some("Trigger-Id"),
            _ => None,
        } {
            schema["x-mcp-header"] = json!(header);
        }
        properties.insert(field.into(), schema);
    }
    let description = if mode.requires_key() {
        properties.insert("idempotency_key".into(), schema("s"));
        format!("{description} Idempotency-Key header or idempotency_key argument required.")
    } else {
        description.to_owned()
    };
    let schema = json!({"type":"object","properties":properties,"required":required,"additionalProperties":false});
    Tool::new(
        name.to_owned(),
        description,
        schema.as_object().unwrap().clone(),
    )
    .with_annotations(
        ToolAnnotations::new()
            .read_only(matches!(mode, Mode::Read))
            .destructive(matches!(mode, Mode::Replace | Mode::AutomationRetryReplace))
            .idempotent(matches!(mode, Mode::Read) || mode.requires_key())
            .open_world(false),
    )
}

fn schema(ty: &str) -> Value {
    let obj = |properties: Value, required: &[&str]| json!({"type":"object","properties":properties,"required":required,"additionalProperties":false});
    let choice = |values: &[&str]| json!({"type":"string","enum":values});
    match ty {
        "u" => json!({"type":"string","format":"uuid"}),
        "c" => {
            json!({"type":"string","description":"Card UUID or Workspace reference such as #42."})
        }
        "i" => json!({"type":"integer"}),
        "s" => json!({"type":"string"}),
        "b" => json!({"type":"boolean"}),
        "U" => json!({"type":"array","items":schema("u")}),
        "I" => json!({"type":"array","items":schema("i")}),
        "a" => choice(&["update", "archive", "reopen"]),
        "p" => choice(&["none", "low", "medium", "high", "urgent"]),
        "d" => choice(&[
            "backlog",
            "ready",
            "active",
            "review",
            "blocked",
            "done",
            "cancelled",
        ]),
        "m" => choice(&["pause", "resume", "delete"]),
        "D" => choice(&["workspace", "organization", "personal"]),
        "W" => choice(&["workspace"]),
        "e" => choice(&automation::triggers::EVENT_TYPES),
        "l" => obj(
            json!({"board_id":schema("u"),"column_id":schema("u"),"expected_board_revision":schema("i"),"expected_column_revision":schema("i")}),
            &[
                "board_id",
                "column_id",
                "expected_board_revision",
                "expected_column_revision",
            ],
        ),
        "f" => obj(
            json!({"attempt_generation":schema("i"),"claim_generation":schema("u"),"carrier_epoch":schema("i")}),
            &["attempt_generation", "claim_generation"],
        ),
        "t" => json!({"type":"object","oneOf":[
            obj(json!({"kind":{"const":"once"},"once_at":{"type":"string","format":"date-time"}}), &["kind","once_at"]),
            obj(json!({"kind":{"const":"interval"},"interval_seconds":schema("i")}), &["kind","interval_seconds"]),
            obj(json!({"kind":{"const":"cron"},"cron_expr":schema("s")}), &["kind","cron_expr"])
        ]}),
        _ => unreachable!("static MCP schema type"),
    }
}

fn check_fields(args: &Map<String, Value>, fields: &str) -> Result<(), ErrorData> {
    if args.keys().any(|key| {
        !fields
            .split_whitespace()
            .any(|field| field.split_once(':').is_some_and(|(name, _)| name == key))
    }) {
        return Err(invalid("Unknown tool argument"));
    }
    Ok(())
}

fn parse<T: DeserializeOwned>(value: Map<String, Value>) -> Result<T, ErrorData> {
    serde_json::from_value(Value::Object(value)).map_err(|_| invalid("Invalid tool arguments"))
}
fn encode(value: impl Serialize) -> Result<Value, ErrorData> {
    serde_json::to_value(value)
        .map_err(|_| ErrorData::internal_error("OwlSpace result serialization failed", None))
}
fn invalid(message: &'static str) -> ErrorData {
    ErrorData::invalid_params(message, None)
}

#[allow(clippy::needless_pass_by_value)]
pub(super) fn failure(error: impl IntoResponse) -> ErrorData {
    let mut response = error.into_response();
    if let Some(details) = response.extensions_mut().remove::<Value>() {
        return ErrorData::invalid_params("OwlSpace rejected the operation", Some(details));
    }
    match response.status() {
        StatusCode::CONFLICT => invalid("Conflict: refresh current state before retrying"),
        StatusCode::TOO_MANY_REQUESTS => invalid("OwlSpace rate or quota limit reached"),
        status if status.is_server_error() => {
            ErrorData::internal_error("OwlSpace operation failed", None)
        }
        StatusCode::NOT_FOUND | StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => read::hidden(),
        _ => invalid("OwlSpace rejected the operation"),
    }
}

#[derive(Deserialize)]
struct Create {
    board_id: Uuid,
    #[serde(flatten)]
    body: dto::CreateCard,
}
#[derive(Deserialize)]
struct Card<T> {
    card_id: String,
    #[serde(flatten)]
    body: T,
}
#[derive(Deserialize)]
struct Resolve {
    gate_id: Uuid,
    #[serde(flatten)]
    body: dto::ResolveBlockingGate,
}
#[derive(Deserialize)]
struct SendDm {
    account_id: Uuid,
    #[serde(flatten)]
    body: Message,
}
#[derive(Deserialize)]
struct Post {
    reply_to_message_id: Option<Uuid>,
    channel_id: Uuid,
    expected_thread_epoch: i64,
    #[serde(flatten)]
    body: Message,
}
#[derive(Deserialize)]
struct Edit {
    channel_id: Uuid,
    message_id: Uuid,
    expected_revision: i64,
    idempotency_key: Option<String>,
    #[serde(flatten)]
    body: Message,
}
#[derive(Deserialize)]
struct Message {
    body: String,
    #[serde(default)]
    mentioned_account_ids: Vec<Uuid>,
    #[serde(default)]
    mentioned_agent_ids: Vec<Uuid>,
    card_ids: Option<Vec<Uuid>>,
    card_numbers: Option<Vec<i64>>,
}
#[derive(Deserialize)]
struct Comment {
    expected_revision: i64,
    #[serde(flatten)]
    body: Message,
}
#[derive(Deserialize)]
struct UpdateSchedule {
    schedule_id: Uuid,
    expected_revision: i64,
    #[serde(flatten)]
    fields: Schedule,
}
#[derive(Deserialize)]
struct Schedule {
    card_id: Option<String>,
    #[serde(flatten)]
    fields: auto::ScheduleFields,
}
#[derive(Deserialize)]
struct UpdateTrigger {
    trigger_id: Uuid,
    expected_revision: i64,
    #[serde(flatten)]
    fields: auto::EventTriggerFields,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Transition {
    Pause,
    Resume,
    Delete,
}
#[derive(Deserialize)]
struct ScheduleState {
    schedule_id: Uuid,
    expected_revision: i64,
    state: Transition,
}
#[derive(Deserialize)]
struct TriggerState {
    trigger_id: Uuid,
    expected_revision: i64,
    state: Transition,
}
#[derive(Deserialize)]
struct SpaceVersion {
    path_id: Uuid,
    version_id: Uuid,
    #[serde(default)]
    scope: owlspace_types::files::SpaceFileScope,
    delivery_id: Option<Uuid>,
}
#[derive(Deserialize)]
struct Attachment {
    attachment_id: Uuid,
}
#[derive(Deserialize)]
struct Promote {
    attachment_id: Uuid,
    #[serde(default)]
    scope: owlspace_types::files::SpaceFileScope,
    #[serde(flatten)]
    body: owlspace_types::discussion::PromoteAttachment,
}

#[derive(Deserialize)]
struct PromoteSpace {
    #[serde(flatten)]
    source: SpaceVersion,
    #[serde(flatten)]
    body: owlspace_types::files::PromoteSpaceFile,
}

#[derive(Deserialize)]
struct RetryArguments {
    idempotency_key: Option<String>,
    #[serde(flatten)]
    body: Map<String, Value>,
}

struct Write<'a> {
    server: &'a Server,
    caller: InvocationCaller<'a>,
    scope: WorkspaceScope,
    headers: &'a HeaderMap,
    idempotency_key: Option<&'a str>,
}

impl Write<'_> {
    fn key(&self) -> Result<&str, ErrorData> {
        idempotency_key(self.headers, self.idempotency_key)
    }
}

pub(super) fn idempotency_key<'a>(
    headers: &'a HeaderMap,
    argument: Option<&'a str>,
) -> Result<&'a str, ErrorData> {
    let invalid_key = || invalid("Invalid Idempotency-Key header or idempotency_key argument");
    let header = super::single_value(headers, HeaderName::from_static("idempotency-key"))
        .map_err(|()| invalid("Supply at most one Idempotency-Key header"))?
        .map(HeaderValue::to_str)
        .transpose()
        .map_err(|_| invalid_key())?;
    if header
        .into_iter()
        .chain(argument)
        .any(|key| key.trim() != key)
    {
        return Err(invalid_key());
    }
    match (header, argument) {
        (Some(header), Some(arg)) if header != arg => Err(invalid(
            "Idempotency-Key header conflicts with idempotency_key argument",
        )),
        (Some(header), _) => Ok(header),
        (None, Some(arg)) => {
            // Match the HTTP header's character rules; Core validates length and deduplicates.
            HeaderValue::from_str(arg).map_err(|_| invalid_key())?;
            Ok(arg)
        }
        (None, None) => Err(invalid(
            "Idempotency-Key header or idempotency_key argument required",
        )),
    }
}

impl Write<'_> {
    async fn card_id(
        &self,
        card: &str,
        allow_archived: bool,
        action: crate::authority::WorkspaceAction,
    ) -> Result<Uuid, ErrorData> {
        let mut tx = self
            .caller
            .begin_read(&self.server.auth)
            .await
            .map_err(failure)?;
        match self.caller {
            InvocationCaller::Managed(caller) => {
                caller
                    .authorize_in(&mut tx, self.scope, action)
                    .await
                    .map_err(failure)?;
            }
            InvocationCaller::Bearer(caller) => {
                self.server
                    .file_caller(caller)
                    .authorize(self.server.auth.authority(), &mut tx, self.scope, action)
                    .await
                    .map_err(failure)?;
            }
        }
        let card =
            kanban::find_card_with_archived(&mut tx, self.scope, card_ref(card)?, allow_archived)
                .await
                .map_err(failure)?;
        tx.commit().await.map_err(read::database)?;
        Ok(card.id)
    }

    async fn channel(&self, channel: Uuid) -> Result<(), ErrorData> {
        let mut tx = self
            .caller
            .begin_read(&self.server.auth)
            .await
            .map_err(failure)?;
        Channels::new(&self.server.auth)
            .mcp_channel(&mut tx, self.scope, self.caller.workspace_caller(), channel)
            .await
            .map_err(failure)?;
        tx.commit().await.map_err(read::database)
    }

    async fn apply(&self, command: Command) -> Result<kanban::Committed, ErrorData> {
        let committed = Kanban::new(&self.server.auth)
            .apply(self.scope, self.caller.workspace_caller(), command)
            .await
            .map_err(failure)?;
        committed.hint(&self.server.jobs).await;
        Ok(committed)
    }

    async fn change(
        &self,
        card: &str,
        expected: i64,
        run_fence: Option<Uuid>,
        action: CardAction,
    ) -> Result<kanban::Committed, ErrorData> {
        let id = self
            .card_id(
                card,
                matches!(action, CardAction::Reopen),
                crate::authority::WorkspaceAction::Write,
            )
            .await?;
        self.apply(Command::Card(CardChange {
            card: Revision { id, expected },
            run_fence,
            action,
        }))
        .await
    }

    async fn create_card(&self, args: Create) -> Result<dto::CardMutation, ErrorData> {
        let body = args.body;
        if let Some(channel) = body.source_channel_id {
            self.channel(channel).await?;
        }
        let result = self
            .apply(Command::CreateCard(kanban::NewCard {
                location: location(args.board_id, body.column_id, &body.revisions),
                position: body.position,
                fields: card_fields(body.fields),
                organization: kanban::CardOrganization {
                    priority: body.priority.into(),
                    parent_card_id: body.parent_card_id,
                    milestone_id: body.milestone_id,
                    label_ids: body.label_ids,
                },
                source_channel_id: body.source_channel_id,
                source_message_id: body.source_message_id,
            }))
            .await?;
        if let Some(channel) = body.source_channel_id {
            self.hint_channel(channel).await;
        }
        committed_card(result).map_err(failure)
    }

    async fn update_card(
        &self,
        args: Card<dto::UpdateCard>,
    ) -> Result<dto::CardMutation, ErrorData> {
        let (expected, fence, action) = match args.body {
            dto::UpdateCard::Update { revision, fields } => (
                revision.expected_revision,
                revision.run_fence,
                CardAction::Update(kanban::CardUpdate {
                    title: fields.title,
                    description: fields.description,

                    priority: fields.priority.map(Into::into),
                    parent_card_id: fields.parent_card_id,
                    milestone_id: fields.milestone_id,
                    label_ids: fields.label_ids,
                }),
            ),
            dto::UpdateCard::Archive { expected_revision } => {
                (expected_revision, None, CardAction::Archive)
            }
            dto::UpdateCard::Reopen { expected_revision } => {
                (expected_revision, None, CardAction::Reopen)
            }
        };
        committed_card(self.change(&args.card_id, expected, fence, action).await?).map_err(failure)
    }

    async fn move_card(&self, args: Card<dto::MoveCard>) -> Result<dto::CardMutation, ErrorData> {
        let body = args.body;
        let action = CardAction::Move {
            from: location(
                body.from.board_id,
                body.from.column_id,
                &body.from.revisions,
            ),
            to: location(body.to.board_id, body.to.column_id, &body.to.revisions),
            position: body.position,
        };
        committed_card(
            self.change(
                &args.card_id,
                body.revision.expected_revision,
                body.revision.run_fence,
                action,
            )
            .await?,
        )
        .map_err(failure)
    }

    async fn open_blocking_gate(
        &self,
        args: Card<dto::OpenBlockingGate>,
    ) -> Result<dto::OpenedBlockingGate, ErrorData> {
        let result = self
            .change(
                &args.card_id,
                args.body.expected_revision,
                None,
                CardAction::OpenGate {
                    reason: args.body.reason,
                },
            )
            .await?;
        let gate_id = result
            .gate_id
            .ok_or_else(|| ErrorData::internal_error("Missing gate receipt", None))?;
        Ok(dto::OpenedBlockingGate {
            gate_id,
            card: committed_card(result).map_err(failure)?,
        })
    }

    async fn resolve_blocking_gate(
        &self,
        args: Card<Resolve>,
    ) -> Result<dto::CardMutation, ErrorData> {
        let action = CardAction::ResolveGate {
            expected_gate: Some(args.body.gate_id),
            destination: category(args.body.body.destination),
            note: args.body.body.note,
        };
        committed_card(
            self.change(
                &args.card_id,
                args.body.body.expected_revision,
                None,
                action,
            )
            .await?,
        )
        .map_err(failure)
    }

    async fn add_card_comment(&self, args: Card<Comment>) -> Result<Value, ErrorData> {
        let id = self
            .card_id(
                &args.card_id,
                false,
                crate::authority::WorkspaceAction::Write,
            )
            .await?;
        let body = args.body.body;
        let links = kanban::CommentLinks {
            linked_card_ids: body.card_ids.unwrap_or_default(),
            card_numbers: body.card_numbers.unwrap_or_default(),
        };
        let origin = url::Url::parse(&self.server.auth.origin).expect("validated public origin");
        let org = self.scope.organization_id.to_string();
        let workspace = self.scope.workspace_id.to_string();
        let committed = Kanban::new(&self.server.auth)
            .write_comment(
                None,
                self.scope,
                self.caller.workspace_caller(),
                kanban::CommentEdit {
                    target: kanban::CommentTarget::Create {
                        card: Revision {
                            id,
                            expected: args.body.expected_revision,
                        },
                    },
                    idempotency_key: self.key()?,
                    content: kanban::CommentContent {
                        body: body.body,
                        mentioned_account_ids: body.mentioned_account_ids.into_iter().collect(),
                        mentioned_agent_ids: body.mentioned_agent_ids.into_iter().collect(),
                        explicit: Some(links),
                    },
                    attachments: Vec::new(),
                    link_scope: self.link_scope(&origin, &org, &workspace),
                },
            )
            .await
            .map_err(failure)?;
        committed.hint(&self.server.jobs).await;
        Ok(json!({
            "comment_id": committed.id,
            "card_id": id,
            "card_revision": args.body.expected_revision,
            "comment_revision": committed.revision,
        }))
    }

    fn link_scope<'a>(
        &'a self,
        origin: &'a url::Url,
        org: &'a str,
        workspace: &'a str,
    ) -> CardLinkScope<'a> {
        CardLinkScope {
            origin,
            base_path: self.server.auth.base_path.trim_end_matches('/'),
            organization: (!self
                .server
                .auth
                .authority()
                .authorizer()
                .single_organization())
            .then_some(org),
            workspace,
        }
    }

    async fn hint_channel(&self, channel: Uuid) {
        if let Err(error) = self
            .server
            .jobs
            .push_channel_hints(&self.server.auth, self.scope, channel, &[])
            .await
        {
            tracing::warn!(%error, "could not publish Channel invalidation");
        }
    }

    async fn send_dm_to_member(
        &self,
        args: SendDm,
    ) -> Result<owlspace_types::channels::MessageMutation, ErrorData> {
        let origin = url::Url::parse(&self.server.auth.origin).expect("validated public origin");
        let org = self.scope.organization_id.to_string();
        let workspace = self.scope.workspace_id.to_string();
        let result = Channels::new(&self.server.auth)
            .with_link_scope(self.link_scope(&origin, &org, &workspace))
            .send_dm_to_member(
                self.scope,
                self.caller.workspace_caller(),
                args.account_id,
                args.body.into(),
                self.key()?,
            )
            .await
            .map_err(failure)?;
        result.hint(&self.server.jobs, &self.server.auth).await;
        message_mutation(result).map_err(failure)
    }

    async fn post_channel_message(
        &self,
        args: Post,
    ) -> Result<owlspace_types::channels::MessageMutation, ErrorData> {
        self.message(
            args.channel_id,
            channels::Command::Append {
                expected_thread_epoch: args.expected_thread_epoch,
                content: channels::Content {
                    reply_to_message_id: args.reply_to_message_id,
                    ..args.body.into()
                },
            },
            Some(self.key()?),
        )
        .await
    }

    async fn edit_channel_message(
        &self,
        args: Edit,
    ) -> Result<owlspace_types::channels::MessageMutation, ErrorData> {
        self.message(
            args.channel_id,
            channels::Command::Edit {
                message_id: args.message_id,
                expected_revision: args.expected_revision,
                content: args.body.into(),
            },
            args.idempotency_key.as_deref(),
        )
        .await
    }

    async fn message(
        &self,
        channel: Uuid,
        command: channels::Command,
        key: Option<&str>,
    ) -> Result<owlspace_types::channels::MessageMutation, ErrorData> {
        let origin = url::Url::parse(&self.server.auth.origin).expect("validated public origin");
        let org = self.scope.organization_id.to_string();
        let workspace = self.scope.workspace_id.to_string();
        let result = Channels::new(&self.server.auth)
            .with_link_scope(self.link_scope(&origin, &org, &workspace))
            .apply_command(
                self.scope,
                self.caller.workspace_caller(),
                channel,
                command,
                key,
            )
            .await
            .map_err(failure)?;
        result.hint(&self.server.jobs, &self.server.auth).await;
        message_mutation(result).map_err(failure)
    }

    async fn agent_notify(
        &self,
        args: dto::NotifyRequest,
    ) -> Result<dto::NotifyResponse, ErrorData> {
        use crate::dispatch::{RunAnchor, RunNotifier};
        let kanban::Caller::Agent(bearer) = self.caller.workspace_caller() else {
            return Err(read::hidden());
        };
        let key = self.key()?;
        let (anchor, fence, summary, title, attention) = match args {
            dto::NotifyRequest::Card(input) => {
                let card = match input.card_id {
                    dto::CardIdentifier::Text(text) => text,
                    dto::CardIdentifier::Number(number) => number.to_string(),
                };
                let id = self
                    .card_id(&card, false, crate::authority::WorkspaceAction::Write)
                    .await?;
                let committed = Kanban::new(&self.server.auth)
                    .notify(
                        self.scope,
                        bearer,
                        id,
                        kanban::Notify {
                            title: input.title.as_deref(),
                            body: &input.summary,
                            idempotency_key: key,
                        },
                        kanban::NotifyLimit::default(),
                    )
                    .await
                    .map_err(failure)?;
                self.server
                    .auth
                    .inbox_hints(self.scope, committed.hint_recipients)
                    .await;
                return Ok(dto::NotifyResponse { id: committed.id });
            }
            dto::NotifyRequest::ScheduleRun(input) => (
                RunAnchor::Schedule(input.schedule_run_id),
                input.fence,
                input.summary,
                input.title,
                input.needs_attention,
            ),
            dto::NotifyRequest::TriggerRun(input) => (
                RunAnchor::Trigger(input.trigger_run_id),
                input.fence,
                input.summary,
                input.title,
                input.needs_attention,
            ),
        };
        let id = self
            .server
            .jobs
            .dispatch()
            .notify_agent_run(
                self.scope,
                RunNotifier::Mcp(bearer),
                anchor,
                fence,
                kanban::Notify {
                    title: title.as_deref(),
                    body: &summary,
                    idempotency_key: key,
                },
                attention,
            )
            .await
            .map_err(failure)?;
        Ok(dto::NotifyResponse { id })
    }

    async fn schedule_fields(
        &self,
        mut schedule: Schedule,
    ) -> Result<automation::schedules::ScheduleFields, ErrorData> {
        if let Some(card) = schedule.card_id {
            schedule.fields.card_id = Some(
                self.card_id(&card, false, crate::authority::WorkspaceAction::Read)
                    .await?,
            );
        }
        Ok(schedule.fields.into())
    }

    async fn create_schedule(&self, args: Schedule) -> Result<automation::Revision, ErrorData> {
        Schedules::new(&self.server.auth)
            .create(
                self.scope,
                self.caller.workspace_caller(),
                &self.schedule_fields(args).await?,
                self.key()?,
            )
            .await
            .map_err(failure)
    }

    async fn update_schedule(
        &self,
        args: UpdateSchedule,
    ) -> Result<automation::Revision, ErrorData> {
        let expected = automation::Revision {
            id: args.schedule_id,
            revision: args.expected_revision,
        };
        Schedules::new(&self.server.auth)
            .update(
                self.scope,
                self.caller.workspace_caller(),
                expected,
                &self.schedule_fields(args.fields).await?,
                self.key()?,
            )
            .await
            .map_err(failure)
    }

    async fn set_schedule_state(
        &self,
        args: ScheduleState,
    ) -> Result<automation::Revision, ErrorData> {
        let service = Schedules::new(&self.server.auth);
        let expected = automation::Revision {
            id: args.schedule_id,
            revision: args.expected_revision,
        };
        let caller = self.caller.workspace_caller();
        let key = self.key()?;
        match args.state {
            Transition::Pause => service.pause(self.scope, caller, expected, key).await,
            Transition::Resume => service.resume(self.scope, caller, expected, key).await,
            Transition::Delete => service.delete(self.scope, caller, expected, key).await,
        }
        .map_err(failure)
    }

    async fn create_event_trigger(
        &self,
        args: auto::EventTriggerFields,
    ) -> Result<automation::Revision, ErrorData> {
        EventTriggers::new(&self.server.auth)
            .create(
                self.scope,
                self.caller.workspace_caller(),
                &args.into(),
                self.key()?,
            )
            .await
            .map_err(failure)
    }

    async fn update_event_trigger(
        &self,
        args: UpdateTrigger,
    ) -> Result<automation::Revision, ErrorData> {
        let expected = automation::Revision {
            id: args.trigger_id,
            revision: args.expected_revision,
        };
        EventTriggers::new(&self.server.auth)
            .update(
                self.scope,
                self.caller.workspace_caller(),
                expected,
                &args.fields.into(),
                self.key()?,
            )
            .await
            .map_err(failure)
    }

    async fn set_event_trigger_state(
        &self,
        args: TriggerState,
    ) -> Result<automation::Revision, ErrorData> {
        let service = EventTriggers::new(&self.server.auth);
        let expected = automation::Revision {
            id: args.trigger_id,
            revision: args.expected_revision,
        };
        let caller = self.caller.workspace_caller();
        let key = self.key()?;
        match args.state {
            Transition::Pause => service.pause(self.scope, caller, expected, key).await,
            Transition::Resume => service.resume(self.scope, caller, expected, key).await,
            Transition::Delete => service.delete(self.scope, caller, expected, key).await,
        }
        .map_err(failure)
    }
}

impl From<Message> for channels::Content {
    fn from(body: Message) -> Self {
        Self {
            reply_to_message_id: None,
            body: body.body,
            mentioned_account_ids: body.mentioned_account_ids,
            mentioned_agent_ids: body.mentioned_agent_ids,
            card_ids: body.card_ids,
            card_numbers: body.card_numbers,
        }
    }
}

impl Write<'_> {
    fn files(&self) -> Result<&crate::files::SpaceFiles, ErrorData> {
        self.server
            .files
            .as_ref()
            .ok_or_else(|| invalid("Space Files are unavailable"))
    }

    fn absolute_download(
        &self,
        mut download: owlspace_types::files::SpaceFileDownload,
    ) -> owlspace_types::files::SpaceFileDownload {
        if download.url.starts_with('/') {
            download.url.insert_str(0, &self.server.auth.origin);
        }
        download
    }

    async fn get_space_file_download_url(
        &self,
        args: SpaceVersion,
    ) -> Result<owlspace_types::files::SpaceFileDownload, ErrorData> {
        let auth = &self.server.auth;
        let files = self.files()?;
        let signer = &self.server.downloads;
        let reference = crate::files::VersionRef {
            path_id: args.path_id,
            version_id: args.version_id,
        };
        let download = match self.caller {
            InvocationCaller::Managed(caller) => {
                crate::auth::files::managed_space_download(
                    auth,
                    files,
                    signer,
                    caller,
                    args.scope,
                    args.delivery_id,
                    reference,
                )
                .await
            }
            InvocationCaller::Bearer(caller) => {
                crate::auth::files::space_download(
                    auth,
                    files,
                    signer,
                    self.server.file_caller(caller),
                    crate::files::FileRequestScope {
                        scope: args.scope,
                        delivery_id: args.delivery_id,
                        ..self.scope.into()
                    },
                    reference,
                )
                .await
            }
        }
        .map_err(failure)?;
        Ok(self.absolute_download(download))
    }

    async fn promote_space_file(
        &self,
        args: PromoteSpace,
    ) -> Result<owlspace_types::files::SpaceFileVersion, ErrorData> {
        use crate::files::{CopySource, FileRequestScope, VersionRef, chat::Promotion};
        let source = FileRequestScope {
            scope: args.source.scope,
            delivery_id: args.source.delivery_id,
            ..self.scope.into()
        };
        let target = source
            .target(args.body.target_scope, args.body.target_workspace_id)
            .map_err(failure)?;
        let version = self
            .files()?
            .copy_to_space(
                self.server.file_caller(self.caller.bearer()?),
                CopySource::Space(
                    source,
                    VersionRef {
                        path_id: args.source.path_id,
                        version_id: args.source.version_id,
                    },
                ),
                target,
                Promotion {
                    uri: &args.body.path,
                    expected_revision: args.body.expected_revision,
                    operation_id: &args.body.operation_id,
                },
            )
            .await
            .map_err(failure)?;
        Ok(crate::auth::files::version_dto(version))
    }

    async fn get_attachment_download_url(
        &self,
        args: Attachment,
    ) -> Result<owlspace_types::files::SpaceFileDownload, ErrorData> {
        use crate::auth::attachments::mcp_managed_download;
        use crate::files::chat::ChatSource;
        let source = ChatSource {
            scope: self.scope,
            attachment_id: args.attachment_id,
        };
        let (target, ttl, disposition) = match self.caller {
            InvocationCaller::Managed(caller) => {
                mcp_managed_download(&self.server.auth, self.files()?, caller, source)
                    .await
                    .map_err(failure)?
            }
            InvocationCaller::Bearer(_) => self.bearer_attachment_download(source).await?,
        };
        let download = self
            .server
            .downloads
            .response(
                target,
                self.scope,
                args.attachment_id,
                disposition,
                time::OffsetDateTime::now_utc(),
                ttl,
            )
            .map_err(failure)?;
        Ok(self.absolute_download(download))
    }

    async fn bearer_attachment_download(
        &self,
        source: crate::files::chat::ChatSource,
    ) -> Result<
        (
            crate::files::store::DownloadTarget,
            std::time::Duration,
            String,
        ),
        ErrorData,
    > {
        use crate::auth::{attachments::mcp_attachment, files as wire};
        use crate::files::chat::ChatDownload;
        let files = self.files()?;
        let auth = &self.server.auth;
        let meta = mcp_attachment(
            auth,
            self.server.file_caller(self.caller.bearer()?),
            self.caller.workspace_caller(),
            source,
            true,
        )
        .await
        .map_err(failure)?;
        let disposition = wire::attachment(&meta.filename);
        let request = ChatDownload {
            ttl: wire::DOWNLOAD_TTL,
            content_disposition: &disposition,
            preview_app_origin: None,
        };
        let (target, ttl) = match meta.owner().map_err(failure)? {
            owlspace_types::discussion::AttachmentOwner::CardComment { .. } => Kanban::new(auth)
                .download_comment_attachment(files, self.caller.workspace_caller(), source, request)
                .await
                .map_err(failure)?,
            owlspace_types::discussion::AttachmentOwner::ChannelMessage { .. } => {
                Channels::new(auth)
                    .download_message_attachment(
                        files,
                        self.caller.workspace_caller(),
                        source,
                        request,
                    )
                    .await
                    .map_err(failure)?
            }
        };
        Ok((target, ttl, disposition))
    }

    async fn promote_attachment_to_space_file(
        &self,
        args: Promote,
    ) -> Result<owlspace_types::files::SpaceFileVersion, ErrorData> {
        use crate::auth::attachments::{mcp_attachment, mcp_managed_attachment};
        use crate::files::chat::{ChatSource, Promotion};
        if args.scope != owlspace_types::files::SpaceFileScope::Workspace {
            return Err(invalid("Chat File sources are Workspace-scoped"));
        }
        let files = self.files()?;
        let auth = &self.server.auth;
        let source = ChatSource {
            scope: self.scope,
            attachment_id: args.attachment_id,
        };
        let meta = match self.caller.workspace_caller() {
            crate::kanban::Caller::Managed(caller) => {
                mcp_managed_attachment(auth, caller, source).await
            }
            caller => {
                mcp_attachment(
                    auth,
                    self.server.file_caller(self.caller.bearer()?),
                    caller,
                    source,
                    false,
                )
                .await
            }
        }
        .map_err(failure)?;
        let target = crate::files::FileRequestScope {
            delivery_id: args.body.delivery_id,
            ..self.scope.into()
        }
        .target(args.body.target_scope, args.body.target_workspace_id)
        .map_err(failure)?;
        let request = Promotion {
            uri: &args.body.path,
            expected_revision: args.body.expected_revision,
            operation_id: &args.body.operation_id,
        };
        let version = match meta.owner().map_err(failure)? {
            owlspace_types::discussion::AttachmentOwner::CardComment { .. } => Kanban::new(auth)
                .promote_comment_attachment_relative(
                    files,
                    self.caller.workspace_caller(),
                    source,
                    target,
                    request,
                )
                .await
                .map_err(failure)?,
            owlspace_types::discussion::AttachmentOwner::ChannelMessage { channel_id, .. } => {
                let version = Channels::new(auth)
                    .promote_message_attachment_relative(
                        files,
                        self.caller.workspace_caller(),
                        source,
                        target,
                        request,
                    )
                    .await
                    .map_err(failure)?;
                if target.scope == owlspace_types::files::SpaceFileScope::Workspace {
                    self.hint_channel(channel_id).await;
                }
                version
            }
        };
        Ok(crate::auth::files::version_dto(version))
    }
}
