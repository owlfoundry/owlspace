use axum::http::StatusCode;
use owlspace_types::{
    automation as auto, channels::ChannelSummary, files::SpaceFileScope, kanban::CardSnapshot,
};
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResult, ContentBlock, ErrorData,
    ListResourcesResult, PaginatedRequestParams, ReadResourceResult, Resource, ResourceContents,
    ResourceTemplate, Tool, ToolAnnotations,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use super::{Server, collaboration, managed::InvocationCaller};
use crate::{
    auth::{AuthError, BearerSurface, McpCaller, McpPrincipal, VisibleWorkspace},
    authority::{HumanCaller, WorkspaceAction, WorkspaceScope},
    automation::{schedules::Schedules, triggers::EventTriggers},
    channels::{
        self,
        projection::{channel_dto, history_page},
    },
    discussion::fragment,
    files::{self, FileCaller, FileRequestScope, PathLookup, VersionRef},
    kanban::{
        self,
        projection::{board_rows, card_snapshot, cards_with_tasks, column_rows, parse_card_id},
    },
};

pub(super) const LIMIT: i64 = 50;
const INLINE_BYTES: usize = 128 * 1024;
const INLINE_HELP: &str =
    "This Space File cannot be inlined as bounded UTF-8 text; use the Space File download tool.";

fn uuid_header(suffix: &str) -> Value {
    json!({"type": "string", "format": "uuid", "x-mcp-header": suffix})
}

pub(super) fn tool(name: &str) -> Option<Tool> {
    let mut properties = Map::new();
    let mut required = Vec::new();
    if !matches!(name, "whoami" | "list_workspaces") {
        properties.insert("workspace_id".into(), uuid_header("Workspace-Id"));
        required.push("workspace_id");
    }
    if name.starts_with("list_") || name == "whoami" {
        properties.insert("cursor".into(), json!({"type": "string"}));
    }
    if name.starts_with("list_") || matches!(name, "get_channel_messages" | "whoami") {
        properties.insert(
            "limit".into(),
            json!({"type": "integer", "minimum": 1, "maximum": 50, "default": 50}),
        );
    }
    let description = match name {
        "whoami" => "Inspect the live identity and capabilities of the presented credential.",
        "list_workspaces" => "List Workspaces accessible with this credential.",
        "list_boards" => "List active Boards in an authorized Workspace.",
        "list_schedules" => "List visible schedules in the Workspace. Continue with next_cursor.",
        "list_event_triggers" => {
            "List visible event triggers in the Workspace. Continue with next_cursor."
        }
        "list_columns" => {
            properties.insert("board_id".into(), uuid_header("Board-Id"));
            required.push("board_id");
            "List a Board's active Columns and the Board revision. Continue with next_cursor."
        }
        "list_cards" => {
            properties.insert("board_id".into(), uuid_header("Board-Id"));
            properties.extend(
                collaboration::card_filters()
                    .as_object()
                    .expect("card filters")
                    .clone(),
            );
            "List Cards with Workspace, Board, Saved View or inline filters. Continue with next_cursor."
        }
        "get_card" => {
            properties.insert("card_id".into(), json!({"type": "string", "description": "Card UUID or a Workspace reference such as #42.", "x-mcp-header": "Card-Id"}));
            required.push("card_id");
            "Read a Card's details, assignees, prerequisites, Blocking Gate, and visible linked discussions."
        }
        "list_channels" => "List visible Channels and DMs in an authorized Workspace.",
        "get_channel_messages" => {
            properties.insert("channel_id".into(), uuid_header("Channel-Id"));
            properties.insert(
                "after_seq".into(),
                json!({"type": "integer", "minimum": 0, "default": 0}),
            );
            required.push("channel_id");
            "Read visible Channel and DM messages in sequence order. Continue with next_after_seq."
        }
        "get_channel_message" | "get_card_comment" => {
            let is_message = name == "get_channel_message";
            let (parent, item) = if is_message {
                ("channel_id", "message_id")
            } else {
                ("card_id", "comment_id")
            };
            properties.insert(parent.into(), if is_message { uuid_header("Channel-Id") } else {
                json!({"type": "string", "description": "Card UUID or a Workspace reference such as #42.", "x-mcp-header": "Card-Id"})
            });
            properties.insert(
                item.into(),
                uuid_header(if is_message {
                    "Message-Id"
                } else {
                    "Comment-Id"
                }),
            );
            required.extend([parent, item]);
            properties.insert(
                "byte_offset".into(),
                json!({"type": "integer", "minimum": 0, "default": 0}),
            );
            properties.insert("revision".into(), json!({"type": "integer", "minimum": 1}));
            "Read a UTF-8 discussion body fragment. Continue with next_byte_offset and the returned revision."
        }
        "list_space_files" => {
            properties.insert(
                "prefix".into(),
                json!({"type": "string", "maxLength": 1024}),
            );
            properties.insert("scope".into(), json!({"type":"string","enum":["workspace","organization","personal"],"default":"workspace"}));
            properties.insert("delivery_id".into(), json!({"type":"string","format":"uuid","description":"Live owner DM or Schedule claim for Agent Personal files"}));
            "List active Space File paths within a drive, optionally by literal prefix."
        }
        _ => return None,
    };
    let schema = json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false});
    Some(
        Tool::new(
            name.to_owned(),
            description,
            schema.as_object().expect("tool schema object").clone(),
        )
        .with_annotations(ToolAnnotations::new().read_only(true)),
    )
}

const TEMPLATES: &[(&str, &str)] = &[
    ("owlspace://workspace/{workspace_id}", "Workspace summary"),
    (
        "owlspace://organization/{organization_id}/instructions",
        "Organization instructions",
    ),
    (
        "owlspace://organization/{organization_id}/personal/instructions",
        "Personal instructions",
    ),
    (
        "owlspace://workspace/{workspace_id}/instructions",
        "Workspace instructions",
    ),
    (
        "owlspace://workspace/{workspace_id}/instructions/personal",
        "Caller’s Personal Instructions (human credentials)",
    ),
    (
        "owlspace://workspace/{workspace_id}/boards/{board_id}",
        "Board summary",
    ),
    (
        "owlspace://workspace/{workspace_id}/boards/{board_id}/instructions",
        "Board instructions",
    ),
    (
        "owlspace://workspace/{workspace_id}/boards/{board_id}/columns/{column_id}/instructions",
        "Column instructions",
    ),
    (
        "owlspace://workspace/{workspace_id}/cards/{card_id}",
        "Card summary by UUID or Workspace number",
    ),
    (
        "owlspace://workspace/{workspace_id}/channels/{channel_id}/instructions",
        "Channel or Agent DM instructions",
    ),
    (
        "owlspace://workspace/{workspace_id}/machines/{machine_id}/instructions",
        "Machine instructions",
    ),
    (
        "owlspace://workspace/{workspace_id}/machines/{machine_id}/agents/{agent_id}/instructions",
        "Agent instructions",
    ),
    ("space://{workspace_id}/{+path}", "Bounded UTF-8 Space File"),
];

pub(super) fn templates() -> Vec<ResourceTemplate> {
    TEMPLATES
        .iter()
        .map(|(uri, name)| ResourceTemplate::new(*uri, *name))
        .collect()
}

fn invalid(message: &'static str) -> ErrorData {
    ErrorData::invalid_params(message, None)
}
pub(super) fn hidden() -> ErrorData {
    ErrorData::resource_not_found("Resource not found", None)
}
pub(super) fn internal() -> ErrorData {
    ErrorData::internal_error("OwlSpace read failed", None)
}
pub(super) fn failure(error: impl axum::response::IntoResponse) -> ErrorData {
    match error.into_response().status() {
        StatusCode::NOT_FOUND | StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => hidden(),
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => {
            invalid("Invalid read arguments")
        }
        _ => internal(),
    }
}
#[allow(clippy::needless_pass_by_value)] // Used directly as a Result::map_err adapter.
pub(super) fn database(error: sqlx::Error) -> ErrorData {
    tracing::warn!(%error, "MCP read query failed");
    internal()
}
fn arguments<T: DeserializeOwned>(request: &CallToolRequestParams) -> Result<T, ErrorData> {
    serde_json::from_value(Value::Object(request.arguments.clone().unwrap_or_default()))
        .map_err(|_| invalid("Invalid tool arguments"))
}
pub(super) fn limit(limit: Option<i64>) -> Result<i64, ErrorData> {
    let limit = limit.unwrap_or(LIMIT);
    (1..=LIMIT)
        .contains(&limit)
        .then_some(limit)
        .ok_or_else(|| invalid("Limit must be between 1 and 50"))
}
fn identifier(text: &str) -> Result<Uuid, ErrorData> {
    Uuid::parse_str(text).map_err(|_| invalid("Invalid resource identifier"))
}
pub(super) fn card_ref(text: &str) -> Result<kanban::links::CardReference, ErrorData> {
    parse_card_id(text.strip_prefix('#').unwrap_or(text)).map_err(failure)
}
pub(super) fn workspace_caller(caller: &McpCaller) -> crate::auth::Caller<'_> {
    if caller.is_agent {
        crate::auth::Caller::Agent(caller.token.expose())
    } else {
        crate::auth::Caller::Delegated(caller.token.expose(), BearerSurface::Mcp)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Workspaces {
    cursor: Option<String>,
    limit: Option<i64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkspacePage {
    workspace_id: Uuid,
    cursor: Option<String>,
    limit: Option<i64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Columns {
    workspace_id: Uuid,
    board_id: Uuid,
    cursor: Option<String>,
    limit: Option<i64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cards {
    workspace_id: Uuid,
    board_id: Option<Uuid>,
    cursor: Option<String>,
    limit: Option<i64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Card {
    workspace_id: Uuid,
    card_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    workspace_id: Uuid,
    channel_id: Uuid,
    after_seq: Option<i64>,
    limit: Option<i64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Files {
    workspace_id: Uuid,
    #[serde(default)]
    scope: SpaceFileScope,
    delivery_id: Option<Uuid>,
    prefix: Option<String>,
    cursor: Option<String>,
    limit: Option<i64>,
}

#[derive(Serialize)]
pub(super) struct Page<T> {
    pub(super) items: Vec<T>,
    pub(super) next_cursor: Option<String>,
}
#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Workspace {
    id: Uuid,
    organization_id: Uuid,
    name: String,
    #[sqlx(skip)]
    instructions: String,
}
#[derive(Serialize)]
struct FilePath {
    path: String,
    path_id: Uuid,
    version_id: Option<Uuid>,
    revision: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MessageFragment {
    workspace_id: Uuid,
    channel_id: Uuid,
    message_id: Uuid,
    byte_offset: Option<usize>,
    revision: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommentFragment {
    workspace_id: Uuid,
    card_id: String,
    comment_id: Uuid,
    byte_offset: Option<usize>,
    revision: Option<i64>,
}

fn fragment_start(offset: Option<usize>, revision: Option<i64>) -> Result<usize, ErrorData> {
    let offset = offset.unwrap_or(0);
    if offset > 0 && revision.is_none() {
        return Err(invalid("revision is required for nonzero byte_offset"));
    }
    Ok(offset)
}

fn stale_fragment(current: i64) -> ErrorData {
    ErrorData::invalid_params(
        "Discussion revision conflict",
        Some(json!({
            "code": "revision_conflict", "current_revision": current,
        })),
    )
}

fn read_result(summary: &'static str, data: Value) -> CallToolResult {
    let mut result = CallToolResult::structured(data);
    result.content = vec![ContentBlock::text(summary)];
    result
}

fn serialized(value: impl Serialize) -> Result<Value, ErrorData> {
    serde_json::to_value(value).map_err(|_| internal())
}
fn json_text(value: impl Serialize) -> Result<String, ErrorData> {
    serde_json::to_string(&value).map_err(|_| internal())
}

pub(super) fn cursor_binding(
    caller: &McpCaller,
    selector: impl Serialize,
) -> Result<Vec<u8>, ErrorData> {
    // Tokens and binding details never appear in the cursor itself.
    serde_json::to_vec(&(
        caller.credential_id,
        caller.organization_id,
        &caller.workspaces,
        selector,
    ))
    .map_err(|_| internal())
}

pub(super) fn digest(data: impl Serialize) -> Result<[u8; 32], ErrorData> {
    use sha2::{Digest as _, Sha256};
    Ok(Sha256::digest(serde_json::to_vec(&data).map_err(|_| internal())?).into())
}

pub(super) fn discovery_digest(row: &VisibleWorkspace) -> Result<[u8; 32], ErrorData> {
    let live = row.admission;
    let agent = row.agent.as_ref().map(|agent| {
        let identity = agent.identity;
        (
            identity.agent_id,
            identity.principal_id,
            identity.machine_id,
            &agent.permissions,
        )
    });
    digest((
        row.scope.workspace_id,
        row.account,
        live.principal_id,
        live.org_role,
        live.workspace_role,
        live.default_access,
        live.active,
        agent,
    ))
}

impl Server {
    async fn invocation_binding(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: InvocationCaller<'_>,
        scope: WorkspaceScope,
        principal: Option<&McpPrincipal>,
        selector: impl Serialize,
    ) -> Result<Vec<u8>, ErrorData> {
        match caller {
            InvocationCaller::Bearer(caller) => {
                self.workspace_binding(tx, caller, scope, principal.ok_or_else(hidden)?, selector)
                    .await
            }
            InvocationCaller::Managed(caller) => InvocationCaller::managed_cursor(caller, selector),
        }
    }

    pub(super) async fn workspace_binding(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: &McpCaller,
        scope: WorkspaceScope,
        principal: &McpPrincipal,
        selector: impl Serialize,
    ) -> Result<Vec<u8>, ErrorData> {
        let live = self.workspace_authority(tx, scope, principal).await?;
        cursor_binding(caller, (live, selector))
    }

    pub(super) async fn workspace_authority(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        principal: &McpPrincipal,
    ) -> Result<[u8; 32], ErrorData> {
        let (account_id, agent) = match principal {
            McpPrincipal::Human(actor) => (actor.account_id, None),
            McpPrincipal::Agent(actor) => {
                let permissions: Vec<String> = sqlx::query_scalar("SELECT permissions FROM agents WHERE (organization_id, workspace_id, id) = ($1, $2, $3)")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(actor.agent_id).fetch_one(&mut **tx).await.map_err(database)?;
                (
                    actor.owner_account_id,
                    Some((
                        actor.agent_id,
                        actor.principal_id,
                        actor.machine_id,
                        permissions,
                    )),
                )
            }
        };
        let live = self
            .auth
            .authority()
            .authorizer()
            .workspace_admission(tx, HumanCaller { account_id }, scope)
            .await
            .map_err(|error| failure(AuthError::from(error)))?;
        digest((
            scope.workspace_id,
            account_id,
            live.principal_id,
            live.org_role,
            live.workspace_role,
            live.default_access,
            live.active,
            agent,
        ))
    }
}

impl Server {
    pub(super) fn position<T: DeserializeOwned>(
        &self,
        binding: &[u8],
        cursor: Option<&str>,
    ) -> Result<Option<T>, ErrorData> {
        cursor
            .map(|cursor| {
                self.cursor
                    .verify(binding, cursor)
                    .map_err(|_| invalid("Invalid cursor for current authority and query"))
            })
            .transpose()
    }

    pub(super) fn page<T, P: Serialize>(
        &self,
        binding: &[u8],
        mut items: Vec<T>,
        limit: i64,
        position: impl FnOnce(&T) -> P,
    ) -> Result<Page<T>, ErrorData> {
        let next_cursor = if i64::try_from(items.len()).unwrap_or(i64::MAX) > limit {
            items.pop();
            let last = items.last().expect("positive limit");
            Some(self.cursor.sign(binding, position(last)).map_err(failure)?)
        } else {
            None
        };
        Ok(Page { items, next_cursor })
    }

    pub(super) async fn live_workspaces(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: &McpCaller,
        action: WorkspaceAction,
    ) -> Result<Vec<(WorkspaceScope, McpPrincipal)>, ErrorData> {
        let snapshot = caller
            .discovery_snapshot(&self.auth, tx)
            .await
            .map_err(failure)?;
        Ok(snapshot
            .iter()
            .filter_map(|row| row.admitted(action).map(|principal| (row.scope, principal)))
            .collect())
    }

    async fn workspace_discovery_page(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: &McpCaller,
        surface: &str,
        cursor: Option<&str>,
        page_size: i64,
    ) -> Result<(Vec<Uuid>, Vec<u8>), ErrorData> {
        let rows = caller
            .discovery_snapshot(&self.auth, tx)
            .await
            .map_err(failure)?;
        let read: Vec<_> = rows
            .iter()
            .filter(|row| row.admitted(WorkspaceAction::Read).is_some())
            .collect();
        let live = read
            .iter()
            .map(|row| discovery_digest(row))
            .collect::<Result<Vec<_>, _>>()?;
        let binding = cursor_binding(caller, (surface, digest(live)?))?;
        let after = self.position::<Uuid>(&binding, cursor)?;
        let ids = read
            .into_iter()
            .map(|row| row.scope.workspace_id)
            .filter(|id| after.is_none_or(|after| *id > after))
            .take(usize::try_from(page_size + 1).expect("bounded page size"))
            .collect();
        Ok((ids, binding))
    }

    async fn workspaces_page(
        &self,
        caller: &McpCaller,
        cursor: Option<&str>,
        page_size: i64,
        surface: &str,
    ) -> Result<Page<Workspace>, ErrorData> {
        let mut tx = self.auth.begin_read().await.map_err(failure)?;
        let (ids, binding) = self
            .workspace_discovery_page(&mut tx, caller, surface, cursor, page_size)
            .await?;
        let mut rows = Vec::with_capacity(ids.len());
        for workspace_id in ids {
            rows.push(
                workspace(
                    &mut tx,
                    WorkspaceScope {
                        organization_id: caller.organization_id,
                        workspace_id,
                    },
                )
                .await?,
            );
        }
        tx.commit().await.map_err(database)?;
        self.page(&binding, rows, page_size, |row| row.id)
    }

    pub(super) async fn resources(
        &self,
        caller: &McpCaller,
        params: Option<PaginatedRequestParams>,
    ) -> Result<ListResourcesResult, ErrorData> {
        let cursor = params.as_ref().and_then(|params| params.cursor.as_deref());
        let mut tx = self.auth.begin_read().await.map_err(failure)?;
        let (ids, binding) = self
            .workspace_discovery_page(&mut tx, caller, "resources/list", cursor, LIMIT)
            .await?;
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT id,name FROM workspaces WHERE organization_id=$1 AND id=ANY($2) ORDER BY id",
        )
        .bind(caller.organization_id)
        .bind(ids)
        .fetch_all(&mut *tx)
        .await
        .map_err(database)?;
        tx.commit().await.map_err(database)?;
        let page = self.page(&binding, rows, LIMIT, |(id, _)| *id)?;
        let mut result = ListResourcesResult::with_all_items(
            page.items
                .into_iter()
                .map(|(id, name)| Resource::new(format!("owlspace://workspace/{id}"), name))
                .collect(),
        )
        .with_cache_scope(CacheScope::Private)
        .with_ttl_ms(0);
        result.next_cursor = page.next_cursor;
        Ok(result)
    }

    #[allow(clippy::too_many_arguments)]
    async fn automation_page<T: Serialize>(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: InvocationCaller<'_>,
        scope: WorkspaceScope,
        principal: Option<&McpPrincipal>,
        name: &str,
        args: &WorkspacePage,
        mut rows: Vec<T>,
        id: impl Fn(&T) -> Uuid,
    ) -> Result<Value, ErrorData> {
        let page_size = limit(args.limit)?;
        rows.sort_unstable_by_key(&id);
        let visible = digest(rows.iter().map(&id).collect::<Vec<_>>())?;
        let binding = self
            .invocation_binding(tx, caller, scope, principal, (name, visible))
            .await?;
        let after = self.position::<Uuid>(&binding, args.cursor.as_deref())?;
        rows.retain(|row| after.is_none_or(|after| id(row) > after));
        rows.truncate(usize::try_from(page_size + 1).expect("bounded page size"));
        serialized(self.page(&binding, rows, page_size, id)?)
    }

    pub(super) async fn call_read(
        &self,
        caller: &McpCaller,
        request: CallToolRequestParams,
        modern: bool,
        budget: Option<super::ToolResponseBudget>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call_read_as(InvocationCaller::Bearer(caller), request, modern, budget)
            .await
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Shared read dispatch keeps each tool’s inputs and response together"
    )]
    pub(super) async fn call_read_as(
        &self,
        caller: InvocationCaller<'_>,
        request: CallToolRequestParams,
        modern: bool,
        budget: Option<super::ToolResponseBudget>,
    ) -> Result<CallToolResult, ErrorData> {
        let (summary, data) = match request.name.as_ref() {
            "whoami" => {
                let query = arguments(&request)?;
                let identity = self
                    .auth
                    .whoami(
                        caller.bearer()?.token.expose(),
                        BearerSurface::Mcp,
                        &self.cursor,
                        query,
                    )
                    .await
                    .map_err(failure)?;
                ("Current identity", serialized(identity)?)
            }
            "list_workspaces" => {
                let args: Workspaces = arguments(&request)?;
                let page = self
                    .workspaces_page(
                        caller.bearer()?,
                        args.cursor.as_deref(),
                        limit(args.limit)?,
                        "list_workspaces",
                    )
                    .await?;
                ("Accessible Workspaces", serialized(page)?)
            }
            "list_boards" => {
                let args: WorkspacePage = arguments(&request)?;
                let limit = limit(args.limit)?;
                let mut tx = caller.begin_read(&self.auth).await.map_err(failure)?;
                let (scope, principal) = caller
                    .read_workspace(&self.auth, &mut tx, args.workspace_id)
                    .await
                    .map_err(failure)?;
                let binding = self
                    .invocation_binding(&mut tx, caller, scope, principal.as_ref(), "list_boards")
                    .await?;
                let after = self.position(&binding, args.cursor.as_deref())?;
                let rows = board_rows(&mut tx, scope, None, Some((after, limit + 1)))
                    .await
                    .map_err(failure)?;
                tx.commit().await.map_err(database)?;
                (
                    "Active Boards",
                    serialized(self.page(&binding, rows, limit, |row| row.id)?)?,
                )
            }
            "list_columns" => {
                let args: Columns = arguments(&request)?;
                let limit = limit(args.limit)?;
                let mut tx = caller.begin_read(&self.auth).await.map_err(failure)?;
                let (scope, principal) = caller
                    .read_workspace(&self.auth, &mut tx, args.workspace_id)
                    .await
                    .map_err(failure)?;
                let board = load_board(&mut tx, scope, args.board_id).await?;
                let binding = self
                    .invocation_binding(
                        &mut tx,
                        caller,
                        scope,
                        principal.as_ref(),
                        ("list_columns", board.id, board.revision),
                    )
                    .await?;
                let after = self.position(&binding, args.cursor.as_deref())?;
                let rows = column_rows(&mut tx, scope, board.id, Some((after, limit + 1)))
                    .await
                    .map_err(failure)?;
                tx.commit().await.map_err(database)?;
                let page = self.page(&binding, rows, limit, |row| (row.position, row.id))?;
                (
                    "Active Columns",
                    json!({"items": page.items, "next_cursor": page.next_cursor, "board_revision": board.revision}),
                )
            }
            "list_cards" => {
                let mut filters = request.arguments.clone().unwrap_or_default();
                let selector: Map<_, _> = ["workspace_id", "board_id", "cursor", "limit"]
                    .into_iter()
                    .filter_map(|name| filters.remove(name).map(|value| (name.to_owned(), value)))
                    .collect();
                let args: Cards = serde_json::from_value(Value::Object(selector))
                    .map_err(|_| invalid("Invalid Card list selectors"))?;
                let limit = limit(args.limit)?;
                let mut tx = caller.begin_read(&self.auth).await.map_err(failure)?;
                let (scope, principal) = caller
                    .read_workspace(&self.auth, &mut tx, args.workspace_id)
                    .await
                    .map_err(failure)?;
                let page = if filters.is_empty() {
                    let binding = self
                        .invocation_binding(
                            &mut tx,
                            caller,
                            scope,
                            principal.as_ref(),
                            ("list_cards", args.board_id),
                        )
                        .await?;
                    let after = self
                        .position(&binding, args.cursor.as_deref())?
                        .unwrap_or(0);
                    if let Some(board) = args.board_id {
                        load_board(&mut tx, scope, board).await?;
                    }
                    let rows = kanban::card_page(&mut tx, scope, args.board_id, after, limit + 1)
                        .await
                        .map_err(failure)?;
                    let rows = cards_with_tasks(&mut tx, scope, rows)
                        .await
                        .map_err(failure)?;
                    self.page(&binding, rows, limit, |row| row.card_number)?
                } else {
                    let binding = self
                        .invocation_binding(
                            &mut tx,
                            caller,
                            scope,
                            principal.as_ref(),
                            ("list_cards", args.board_id, &filters),
                        )
                        .await?;
                    let after: Option<Uuid> = self.position(&binding, args.cursor.as_deref())?;
                    for field in [
                        "categories",
                        "priorities",
                        "label_ids",
                        "milestone_ids",
                        "assignee_ids",
                    ] {
                        if let Some(value) = filters.get_mut(field).filter(|value| value.is_array())
                        {
                            *value = Value::String(collaboration::query_string(value)?);
                        }
                    }
                    let query: crate::kanban::projection::CardQuery =
                        serde_json::from_value(Value::Object(filters))
                            .map_err(|_| invalid("Invalid Card list filters"))?;
                    let rows = kanban::Kanban::new(&self.auth)
                        .query_cards(
                            &mut tx,
                            scope,
                            caller.workspace_caller(),
                            args.board_id,
                            query.parse().map_err(failure)?,
                        )
                        .await
                        .map_err(failure)?;
                    let offset = after
                        .map(|id| {
                            rows.iter()
                                .position(|row| row.id == id)
                                .map(|index| index + 1)
                                .ok_or_else(|| invalid("Card page anchor is no longer visible"))
                        })
                        .transpose()?
                        .unwrap_or(0);
                    let rows = rows
                        .into_iter()
                        .skip(offset)
                        .take(usize::try_from(limit + 1).expect("bounded page size"))
                        .collect();
                    let rows = cards_with_tasks(&mut tx, scope, rows)
                        .await
                        .map_err(failure)?;
                    self.page(&binding, rows, limit, |row| row.id)?
                };
                tx.commit().await.map_err(database)?;
                ("Cards", serialized(page)?)
            }
            "get_card" => {
                let args: Card = arguments(&request)?;
                (
                    "Authorized Card details",
                    serialized(
                        self.card_as(caller, args.workspace_id, &args.card_id)
                            .await?,
                    )?,
                )
            }
            "list_channels" => {
                let args: WorkspacePage = arguments(&request)?;
                let limit = limit(args.limit)?;
                let mut tx = caller.begin_read(&self.auth).await.map_err(failure)?;
                let (scope, principal) = caller
                    .read_workspace(&self.auth, &mut tx, args.workspace_id)
                    .await
                    .map_err(failure)?;
                let channels = channels::Channels::new(&self.auth);
                let actor = channels
                    .posting_reader(&mut tx, scope, caller.workspace_caller(), None)
                    .await
                    .map_err(failure)?;
                let visibility = channels::Channels::mcp_visibility(&mut tx, scope, actor.reader)
                    .await
                    .map_err(failure)?;
                let binding = self
                    .invocation_binding(
                        &mut tx,
                        caller,
                        scope,
                        principal.as_ref(),
                        ("list_channels", visibility),
                    )
                    .await?;
                let after = self.position(&binding, args.cursor.as_deref())?;
                let rows =
                    channels::Channels::mcp_list(&mut tx, scope, actor.reader, after, limit + 1)
                        .await
                        .map_err(failure)?;
                let posting = channels
                    .dm_posting(&mut tx, scope, &actor, rows.iter().map(|row| &row.channel))
                    .await
                    .map_err(failure)?;
                let mut summaries = Vec::with_capacity(rows.len());
                for row in rows {
                    let can_send = posting.can_send(&actor, &row.channel);
                    summaries.push(ChannelSummary {
                        channel: channel_dto(row.channel).map_err(failure)?,
                        has_unread: row.has_unread,
                        has_unread_mention: row.has_unread_mention,
                        dm_hidden: row.dm_hidden,
                        last_message_seq: row.last_message_seq,
                        can_manage: None,
                        can_send,
                    });
                }
                tx.commit().await.map_err(database)?;
                (
                    "Visible Channels and Agent DMs",
                    serialized(self.page(&binding, summaries, limit, |row| row.channel.id)?)?,
                )
            }
            "get_channel_messages" => {
                let args: History = arguments(&request)?;
                let limit = limit(args.limit)?;
                let after = args.after_seq.unwrap_or(0);
                if after < 0 {
                    return Err(invalid("after_seq must be nonnegative"));
                }
                let mut tx = caller.begin_read(&self.auth).await.map_err(failure)?;
                let (scope, _) = caller
                    .read_workspace(&self.auth, &mut tx, args.workspace_id)
                    .await
                    .map_err(failure)?;
                let slice = channels::Channels::new(&self.auth)
                    .mcp_history(
                        &mut tx,
                        scope,
                        caller.workspace_caller(),
                        args.channel_id,
                        after,
                        limit,
                    )
                    .await
                    .map_err(failure)?;
                tx.commit().await.map_err(database)?;
                let summary = "Visible conversation messages";
                let header = serde_json::to_vec(&read_result(summary, json!({})))
                    .map_err(|_| internal())?
                    .len()
                    - 2;
                let max = budget.ok_or_else(internal)?.0.saturating_sub(header);
                (
                    summary,
                    serialized(history_page(slice, max).map_err(failure)?)?,
                )
            }
            "get_channel_message" => {
                let args: MessageFragment = arguments(&request)?;
                let start = fragment_start(args.byte_offset, args.revision)?;
                let mut tx = caller.begin_read(&self.auth).await.map_err(failure)?;
                let (scope, _) = caller
                    .read_workspace(&self.auth, &mut tx, args.workspace_id)
                    .await
                    .map_err(failure)?;
                let channel = channels::Channels::new(&self.auth)
                    .mcp_channel(&mut tx, scope, caller.workspace_caller(), args.channel_id)
                    .await
                    .map_err(failure)?;
                if matches!(caller, InvocationCaller::Managed(_))
                    && channel.kind == channels::Kind::Dm
                {
                    let visible: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM channel_messages
                        WHERE (organization_id,workspace_id,channel_id,id,thread_epoch)=($1,$2,$3,$4,$5))")
                        .bind(scope.organization_id).bind(scope.workspace_id).bind(args.channel_id).bind(args.message_id).bind(channel.thread_epoch)
                        .fetch_one(&mut *tx).await.map_err(database)?;
                    if !visible {
                        return Err(hidden());
                    }
                }
                let row = channels::Channels::message_detail(
                    &mut tx,
                    scope,
                    args.channel_id,
                    args.message_id,
                    args.revision,
                    false,
                )
                .await
                .map_err(|error| match error {
                    channels::ChannelError::DetailRevision { current } => stale_fragment(current),
                    other => failure(other),
                })?;
                tx.commit().await.map_err(database)?;
                let data = fragment(row.id, row.revision, &row.body, start)
                    .ok_or_else(|| invalid("byte_offset must address a UTF-8 scalar boundary"))?;
                ("Channel message body fragment", serialized(data)?)
            }
            "get_card_comment" => {
                let args: CommentFragment = arguments(&request)?;
                let start = fragment_start(args.byte_offset, args.revision)?;
                let mut tx = caller.begin_read(&self.auth).await.map_err(failure)?;
                let (scope, _) = caller
                    .read_workspace(&self.auth, &mut tx, args.workspace_id)
                    .await
                    .map_err(failure)?;
                let card = kanban::find_card(&mut tx, scope, card_ref(&args.card_id)?)
                    .await
                    .map_err(failure)?;
                let row =
                    kanban::comment_detail(&mut tx, scope, card.id, args.comment_id, args.revision)
                        .await
                        .map_err(|error| match error {
                            kanban::KanbanError::DetailRevision { current } => {
                                stale_fragment(current)
                            }
                            other => failure(other),
                        })?;
                tx.commit().await.map_err(database)?;
                let data = fragment(row.id, row.revision, &row.body, start)
                    .ok_or_else(|| invalid("byte_offset must address a UTF-8 scalar boundary"))?;
                ("Card comment body fragment", serialized(data)?)
            }
            name @ ("list_schedules" | "list_event_triggers") => {
                let args: WorkspacePage = arguments(&request)?;
                let mut tx = caller.begin_read(&self.auth).await.map_err(failure)?;
                let (scope, principal) = caller
                    .read_workspace(&self.auth, &mut tx, args.workspace_id)
                    .await
                    .map_err(failure)?;
                let mut page = if name == "list_schedules" {
                    let rows = Schedules::list_snapshot(&mut tx, scope)
                        .await
                        .map_err(failure)?;
                    self.automation_page(
                        &mut tx,
                        caller,
                        scope,
                        principal.as_ref(),
                        name,
                        &args,
                        rows.into_iter().map(auto::Schedule::from).collect(),
                        |row| row.id,
                    )
                    .await?
                } else {
                    let rows = EventTriggers::list_snapshot(&mut tx, scope)
                        .await
                        .map_err(failure)?;
                    self.automation_page(
                        &mut tx,
                        caller,
                        scope,
                        principal.as_ref(),
                        name,
                        &args,
                        rows.into_iter().map(auto::EventTrigger::from).collect(),
                        |row| row.id,
                    )
                    .await?
                };
                tx.commit().await.map_err(database)?;
                if modern {
                    page["cacheScope"] = json!("private");
                    page["ttlMs"] = json!(0);
                }
                ("Visible automation definitions", page)
            }
            "list_space_files" => {
                let args: Files = arguments(&request)?;
                (
                    "Active Space File paths",
                    serialized(self.file_paths(caller, args).await?)?,
                )
            }
            _ => return Err(invalid("Unknown tool")),
        };
        let result = read_result(summary, data);
        if let Some(budget) = budget {
            budget.fit(result)
        } else {
            Ok(result)
        }
    }

    pub(super) async fn card(
        &self,
        caller: &McpCaller,
        workspace: Uuid,
        reference: &str,
    ) -> Result<CardSnapshot, ErrorData> {
        self.card_as(InvocationCaller::Bearer(caller), workspace, reference)
            .await
    }

    async fn card_as(
        &self,
        caller: InvocationCaller<'_>,
        workspace: Uuid,
        reference: &str,
    ) -> Result<CardSnapshot, ErrorData> {
        let mut tx = caller.begin_read(&self.auth).await.map_err(failure)?;
        let (scope, _) = caller
            .read_workspace(&self.auth, &mut tx, workspace)
            .await
            .map_err(failure)?;
        let card = card_snapshot(
            &self.auth,
            &mut tx,
            scope,
            caller.workspace_caller(),
            card_ref(reference)?,
            true,
        )
        .await
        .map_err(failure)?;
        tx.commit().await.map_err(database)?;
        Ok(card)
    }

    pub(super) fn file_caller<'a>(&'a self, caller: &'a McpCaller) -> FileCaller<'a> {
        if caller.is_agent {
            FileCaller::Agent(&self.auth, caller.token.expose())
        } else {
            FileCaller::Delegated(&self.auth, caller.token.expose(), BearerSurface::Mcp)
        }
    }

    async fn file_paths(
        &self,
        caller: InvocationCaller<'_>,
        args: Files,
    ) -> Result<Page<FilePath>, ErrorData> {
        let limit = limit(args.limit)?;
        if args
            .prefix
            .as_ref()
            .is_some_and(|prefix| prefix.len() > 1024 || prefix.chars().any(char::is_control))
        {
            return Err(invalid("Invalid Space File prefix"));
        }
        let files = self
            .files
            .as_ref()
            .ok_or_else(|| invalid("Space Files are unavailable"))?;
        let mut tx = caller.begin_read(&self.auth).await.map_err(failure)?;
        let (scope, principal) = caller
            .read_workspace(&self.auth, &mut tx, args.workspace_id)
            .await
            .map_err(failure)?;
        let (namespace, binding) = match caller {
            InvocationCaller::Managed(caller) => {
                let (namespace, _) = files::managed_read_namespace(
                    &mut tx,
                    caller,
                    args.workspace_id,
                    args.scope,
                    args.delivery_id,
                )
                .await
                .map_err(failure)?;
                let binding = InvocationCaller::managed_cursor(
                    caller,
                    (
                        "list_space_files",
                        &args.prefix,
                        args.scope,
                        args.delivery_id,
                    ),
                )?;
                (namespace, binding)
            }
            InvocationCaller::Bearer(caller) => {
                let (namespace, _, generation) = files
                    .authorize_read(
                        &mut tx,
                        self.file_caller(caller),
                        FileRequestScope {
                            scope: args.scope,
                            delivery_id: args.delivery_id,
                            ..scope.into()
                        },
                    )
                    .await
                    .map_err(failure)?;
                let binding = self
                    .workspace_binding(
                        &mut tx,
                        caller,
                        scope,
                        &principal.ok_or_else(hidden)?,
                        (
                            "list_space_files",
                            &args.prefix,
                            args.scope,
                            namespace.owner(),
                            args.delivery_id,
                            generation,
                        ),
                    )
                    .await?;
                (namespace, binding)
            }
        };
        let after: Option<String> = self.position(&binding, args.cursor.as_deref())?;
        let rows = files::list_active_paths(
            &mut tx,
            namespace,
            args.prefix.as_deref(),
            after.as_deref(),
            u32::try_from(limit + 1).expect("bounded limit"),
        )
        .await
        .map_err(failure)?;
        tx.commit().await.map_err(database)?;
        self.page(
            &binding,
            rows.into_iter()
                .map(|row| FilePath {
                    path: row.canonical_path,
                    path_id: row.path_id,
                    version_id: row.current_version_id,
                    revision: row.revision,
                })
                .collect(),
            limit,
            |row| row.path.clone(),
        )
    }

    async fn organization_instruction_resource(
        &self,
        caller: &McpCaller,
        uri: &str,
        rest: &str,
    ) -> Result<ReadResourceResult, ErrorData> {
        let (id, path) = rest.split_once('/').ok_or_else(hidden)?;
        let org = identifier(id)?;
        if org != caller.organization_id {
            return Err(hidden());
        }
        let mut tx = self.auth.begin_read().await.map_err(failure)?;
        let scopes = self
            .live_workspaces(&mut tx, caller, WorkspaceAction::Read)
            .await?;
        let (_, principal) = scopes.first().ok_or_else(hidden)?;
        let text = match (path, principal) {
            ("instructions", _) => {
                crate::instructions::render_layer(&mut tx, org, crate::memory::Owner::Organization)
                    .await
            }
            ("personal/instructions", McpPrincipal::Human(human)) => {
                crate::instructions::render_layer(
                    &mut tx,
                    org,
                    crate::memory::Owner::Personal(human.account_id),
                )
                .await
            }
            _ => return Err(hidden()),
        }
        .map_err(database)?;
        tx.commit().await.map_err(database)?;
        Ok(resource_result(uri, text, "text/plain"))
    }

    pub(super) async fn resource(
        &self,
        caller: &McpCaller,
        uri: &str,
    ) -> Result<ReadResourceResult, ErrorData> {
        if let Some(space) = uri.strip_prefix("space://") {
            let (id, _) = space.split_once('/').ok_or_else(hidden)?;
            return self.space_resource(caller, identifier(id)?, uri).await;
        }
        if let Some(rest) = uri.strip_prefix("owlspace://organization/") {
            return self
                .organization_instruction_resource(caller, uri, rest)
                .await;
        }
        let rest = uri
            .strip_prefix("owlspace://workspace/")
            .ok_or_else(hidden)?;
        self.workspace_resource(caller, uri, rest).await
    }

    async fn workspace_resource(
        &self,
        caller: &McpCaller,
        uri: &str,
        rest: &str,
    ) -> Result<ReadResourceResult, ErrorData> {
        let (id, rest) = rest.split_once('/').unwrap_or((rest, ""));
        let workspace_id = identifier(id)?;
        let path: Vec<_> = rest.split('/').collect();
        if let ["cards", card] = path.as_slice() {
            return Ok(resource_result(
                uri,
                json_text(self.card(caller, workspace_id, card).await?)?,
                "application/json",
            ));
        }
        let mut tx = self.auth.begin_read().await.map_err(failure)?;
        let (scope, principal) = caller
            .read_workspace(&self.auth, &mut tx, workspace_id)
            .await
            .map_err(failure)?;
        let (text, mime) = match path.as_slice() {
            [""] => (
                json_text(workspace(&mut tx, scope).await?)?,
                "application/json",
            ),
            ["instructions"] => (workspace(&mut tx, scope).await?.instructions, "text/plain"),
            ["instructions", "personal"] => {
                let McpPrincipal::Human(human) = principal else {
                    return Err(ErrorData::invalid_params(
                        "Agents must use get_instructions with an active delivery_id for Personal Instructions",
                        None,
                    ));
                };
                (
                    crate::instructions::render_layer(
                        &mut tx,
                        scope.organization_id,
                        crate::memory::Owner::Personal(human.account_id),
                    )
                    .await
                    .map_err(database)?,
                    "text/plain",
                )
            }
            ["boards", board] => (
                json_text(load_board(&mut tx, scope, identifier(board)?).await?)?,
                "application/json",
            ),
            ["boards", board, "instructions"] => (
                load_board(&mut tx, scope, identifier(board)?)
                    .await?
                    .fields
                    .instructions,
                "text/plain",
            ),
            ["boards", board, "columns", column, "instructions"] => {
                let board = identifier(board)?;
                load_board(&mut tx, scope, board).await?;
                let instructions = sqlx::query_scalar("SELECT instructions FROM columns WHERE (organization_id, workspace_id, board_id, id) = ($1, $2, $3, $4) AND archived_at IS NULL")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(board).bind(identifier(column)?).fetch_optional(&mut *tx).await.map_err(database)?.ok_or_else(hidden)?;
                (instructions, "text/plain")
            }
            ["channels", channel, "instructions"] => {
                let channel = channels::Channels::new(&self.auth)
                    .mcp_channel(
                        &mut tx,
                        scope,
                        workspace_caller(caller),
                        identifier(channel)?,
                    )
                    .await
                    .map_err(failure)?;
                (channel.instructions, "text/plain")
            }
            ["machines", machine, "instructions"] => (
                self.fleet(&mut tx, scope, principal, identifier(machine)?, None)
                    .await?,
                "text/plain",
            ),
            ["machines", machine, "agents", agent, "instructions"] => (
                self.fleet(
                    &mut tx,
                    scope,
                    principal,
                    identifier(machine)?,
                    Some(identifier(agent)?),
                )
                .await?,
                "text/plain",
            ),
            _ => return Err(hidden()),
        };
        tx.commit().await.map_err(database)?;
        Ok(resource_result(uri, text, mime))
    }

    async fn fleet(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        principal: McpPrincipal,
        machine: Uuid,
        agent: Option<Uuid>,
    ) -> Result<String, ErrorData> {
        self.auth
            .fleet_instructions_for(tx, scope, principal, machine, agent)
            .await
            .map_err(failure)
    }

    async fn space_resource(
        &self,
        caller: &McpCaller,
        workspace: Uuid,
        uri: &str,
    ) -> Result<ReadResourceResult, ErrorData> {
        let files = self.files.as_ref().ok_or_else(hidden)?;
        let mut tx = self.auth.begin_read().await.map_err(failure)?;
        let (scope, _) = caller
            .read_workspace(&self.auth, &mut tx, workspace)
            .await
            .map_err(failure)?;
        self.file_caller(caller)
            .authorize(
                self.auth.authority(),
                &mut tx,
                scope,
                WorkspaceAction::FileRead,
            )
            .await
            .map_err(failure)?;
        let canonical = files::canonical_path(scope, uri).map_err(failure)?;
        let path = PathLookup::Canonical(&canonical)
            .find(&mut tx, scope)
            .await
            .map_err(failure)?;
        let version = VersionRef {
            path_id: path.path_id,
            version_id: path.current_version_id.ok_or_else(hidden)?,
        };
        let version = files::version_by_ref(&mut tx, scope, version)
            .await
            .map_err(failure)?;
        tx.commit().await.map_err(database)?;
        if usize::try_from(version.size_bytes).map_or(true, |size| size > INLINE_BYTES) {
            return Err(invalid(INLINE_HELP));
        }
        let bytes = files
            .object_store()
            .read_bounded(&version.storage_key, INLINE_BYTES)
            .await
            .map_err(|_| internal())?
            .ok_or_else(|| invalid(INLINE_HELP))?;
        let text = String::from_utf8(bytes).map_err(|_| invalid(INLINE_HELP))?;
        if text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
        {
            return Err(invalid(INLINE_HELP));
        }
        Ok(resource_result(uri, text, "text/plain; charset=utf-8"))
    }
}

fn resource_result(uri: &str, text: String, mime_type: &str) -> ReadResourceResult {
    let mut content = ResourceContents::text(text, uri);
    if let ResourceContents::TextResourceContents {
        mime_type: mime, ..
    } = &mut content
    {
        *mime = Some(mime_type.to_owned());
    }
    ReadResourceResult::new(vec![content])
        .with_cache_scope(CacheScope::Private)
        .with_ttl_ms(0)
}

pub(super) async fn workspace(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<Workspace, ErrorData> {
    let mut workspace: Workspace = sqlx::query_as(
        "SELECT id, organization_id, name FROM workspaces WHERE (organization_id, id) = ($1, $2)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_optional(&mut *db)
    .await
    .map_err(database)?
    .ok_or_else(hidden)?;
    workspace.instructions = crate::instructions::render_layer(
        db,
        scope.organization_id,
        crate::memory::Owner::Workspace(scope.workspace_id),
    )
    .await
    .map_err(database)?;
    Ok(workspace)
}

pub(super) async fn load_board(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    board: Uuid,
) -> Result<owlspace_types::kanban::Board, ErrorData> {
    board_rows(db, scope, Some(board), None)
        .await
        .map_err(failure)?
        .pop()
        .ok_or_else(hidden)
}
