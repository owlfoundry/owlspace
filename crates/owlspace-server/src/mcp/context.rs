use owlspace_types::{
    dispatch::InstructionLayers,
    memory::{MemoryFile, MemoryFileList, MemoryScope},
};
use rmcp::model::{CallToolRequestParams, CallToolResult, ErrorData, Tool, ToolAnnotations};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use sqlx::{Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    Server,
    read::{database, failure, hidden, load_board, workspace, workspace_caller},
};
use crate::{
    auth::{BearerSurface, McpCaller, McpPrincipal},
    authority::{OrgRole, WorkspaceAction, WorkspaceScope},
    channels::Channels,
    dispatch::{
        DeliveryError,
        context::{self, InstructionTargets},
    },
    memory::{self, Change, Memory, Owner, Writer},
};

const TOOLS: &[&str] = &[
    "get_instructions",
    "memory_file_view",
    "memory_file_grep",
    "memory_file_create",
    "memory_file_edit",
    "memory_file_append",
    "memory_file_move",
    "memory_file_delete",
];

pub(super) fn action(name: &str) -> Option<WorkspaceAction> {
    match name {
        "get_instructions" | "memory_file_view" | "memory_file_grep" => Some(WorkspaceAction::Read),
        "memory_file_create" | "memory_file_edit" | "memory_file_append" | "memory_file_move"
        | "memory_file_delete" => Some(WorkspaceAction::Write),
        _ => None,
    }
}

pub(super) fn edit_requires_read(name: &str) -> bool {
    name == "memory_file_edit"
}

pub(super) fn tools() -> impl Iterator<Item = Tool> {
    TOOLS.iter().filter_map(|name| tool(name))
}

pub(super) fn tool(name: &str) -> Option<Tool> {
    let (description, fields, read_only) = match name {
        "get_instructions" => (
            "Read the authorized instruction layers. Agents must supply their active claimed delivery_id.",
            "board_id:u? column_id:u? channel_id:u? machine_id:u? agent_id:u?",
            true,
        ),
        "memory_file_view" => (
            "List Memory files or read a file and its revision. Line bounds are inclusive and 1-based.",
            "path:s? start_line:i? end_line:i?",
            true,
        ),
        "memory_file_grep" => (
            "Search Memory for a case-insensitive literal in bounded lines.",
            "query:s path_prefix:s? limit:i?",
            true,
        ),
        "memory_file_create" => (
            "Create a Memory file at an unused path.",
            "path:s content:s",
            false,
        ),
        "memory_file_edit" => (
            "Replace an exact, unique, nonempty substring in a Memory file. Requires both read and write access.",
            "path:s old_string:s new_string:s",
            false,
        ),
        "memory_file_append" => (
            "Append text starting on a new line, or create a Memory file.",
            "path:s content:s",
            false,
        ),
        "memory_file_move" => (
            "Rename a Memory file to an unused path.",
            "from_path:s to_path:s",
            false,
        ),
        "memory_file_delete" => ("Delete a Memory file by path.", "path:s", false),
        _ => return None,
    };
    let mut properties = Map::from_iter([
        (
            "workspace_id".into(),
            json!({"type":"string","format":"uuid","x-mcp-header":"Workspace-Id"}),
        ),
        (
            "delivery_id".into(),
            json!({"type":"string","format":"uuid","description":"Required for an Agent's Personal Context; use the active claimed delivery."}),
        ),
    ]);
    let mut required = vec!["workspace_id"];
    if name != "get_instructions" {
        properties.insert(
            "scope".into(),
            json!({"type":"string","enum":["organization", "workspace", "personal"]}),
        );
        required.push("scope");
    }
    for field in fields.split_whitespace() {
        let (field, kind) = field.split_once(':').expect("field and type");
        if !kind.ends_with('?') {
            required.push(field);
        }
        let schema = match (field, kind.trim_end_matches('?')) {
            ("limit", _) => json!({"type":"integer","minimum":1,"maximum":100,"default":20}),
            (_, "i") => json!({"type":"integer","minimum":1}),
            (_, "u") => json!({"type":"string","format":"uuid"}),
            _ => json!({"type":"string"}),
        };
        properties.insert(field.into(), schema);
    }
    let schema = Map::from_iter([
        ("type".into(), json!("object")),
        ("properties".into(), json!(properties)),
        ("required".into(), json!(required)),
        ("additionalProperties".into(), json!(false)),
    ]);
    Some(
        Tool::new(name.to_owned(), description, schema).with_annotations(
            ToolAnnotations::new()
                .read_only(read_only)
                .destructive(name == "memory_file_delete")
                .idempotent(read_only)
                .open_world(false),
        ),
    )
}

fn invalid(message: &'static str) -> ErrorData {
    ErrorData::invalid_params(message, None)
}

pub(super) fn claimed_error(error: DeliveryError) -> ErrorData {
    match error {
        DeliveryError::NotFound | DeliveryError::Stale => {
            invalid("Supply an active claimed delivery_id for this Agent")
        }
        error => super::write::failure(error),
    }
}

fn caller_scope(caller: &McpCaller, workspace_id: Uuid) -> Result<WorkspaceScope, ErrorData> {
    if !caller.workspaces.contains_key(&workspace_id) {
        return Err(hidden());
    }
    Ok(WorkspaceScope {
        organization_id: caller.organization_id,
        workspace_id,
    })
}

#[derive(Deserialize)]
struct Instructions {
    workspace_id: Uuid,
    delivery_id: Option<Uuid>,
    #[serde(flatten)]
    targets: InstructionTargets,
}

#[derive(Deserialize)]
struct Selection {
    workspace_id: Uuid,
    scope: MemoryScope,
    delivery_id: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct View {
    path: Option<String>,
    start_line: Option<usize>,
    end_line: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grep {
    query: String,
    path_prefix: Option<String>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Content {
    path: String,
    content: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    path: String,
    old_string: String,
    new_string: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    from_path: String,
    to_path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    path: String,
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, ErrorData> {
    serde_json::from_value(args).map_err(|_| invalid("Invalid tool arguments"))
}

impl Server {
    pub(super) async fn call_context(
        &self,
        caller: &McpCaller,
        request: CallToolRequestParams,
    ) -> Result<CallToolResult, ErrorData> {
        let mut args = request.arguments.unwrap_or_default();
        let name = request.name.as_ref();
        if name == "get_instructions" {
            let layers = self
                .get_instructions(caller, parse(Value::Object(args))?)
                .await?;
            return Ok(CallToolResult::structured(json!(layers)));
        }
        let selector = ["workspace_id", "scope", "delivery_id"]
            .into_iter()
            .filter_map(|key| args.remove(key).map(|value| (key.into(), value)))
            .collect();
        let selection: Selection = parse(Value::Object(selector))?;
        let workspace_id = selection.workspace_id;
        let action = action(name).ok_or_else(|| invalid("Unknown context tool"))?;
        let (mut tx, memory, writer) = self.memory_transaction(caller, selection, action).await?;
        // Match failures can disclose whether a literal exists in the file.
        if edit_requires_read(name) {
            caller
                .read_workspace(&self.auth, &mut tx, workspace_id)
                .await
                .map_err(failure)?;
        }
        let result = memory_operation(&mut tx, memory, writer, name, Value::Object(args)).await?;
        // Domain errors are returned from the tool; a failed change does not commit.
        if !result.is_error.unwrap_or(false) {
            tx.commit().await.map_err(database)?;
        }
        Ok(result)
    }

    async fn memory_transaction(
        &self,
        caller: &McpCaller,
        selection: Selection,
        action: WorkspaceAction,
    ) -> Result<(Transaction<'_, Postgres>, Memory, Writer), ErrorData> {
        let scope = caller_scope(caller, selection.workspace_id)?;
        let bearer = caller.token.expose();
        if caller.is_agent
            && selection.scope == MemoryScope::Organization
            && action != WorkspaceAction::Read
        {
            return Err(invalid("Agents cannot modify Organization Memory"));
        }
        if caller.is_agent && selection.scope == MemoryScope::Personal {
            let id = selection.delivery_id.ok_or_else(|| {
                invalid("Agent Personal Memory requires an active claimed delivery_id")
            })?;
            let run = context::claimed(&self.auth, scope, bearer, id, action)
                .await
                .map_err(claimed_error)?;
            if !run.access.personal_memory {
                return Err(invalid(
                    "This delivery does not grant Personal Memory access",
                ));
            }
            return Ok((
                run.tx,
                Memory {
                    organization_id: scope.organization_id,
                    owner: Owner::Personal(run.agent.owner_account_id),
                },
                Writer::Agent(run.agent.agent_id),
            ));
        }
        let read = action == WorkspaceAction::Read;
        let mut tx = if read {
            self.auth.begin_read().await
        } else {
            self.auth.begin().await
        }
        .map_err(failure)?;
        let (owner, writer) = if caller.is_agent {
            let agent = self
                .auth
                .authorize_agent(&mut tx, bearer, scope, action)
                .await
                .map_err(super::write::failure)?;
            let owner = if selection.scope == MemoryScope::Organization {
                Owner::Organization
            } else {
                Owner::Workspace(scope.workspace_id)
            };
            (owner, Writer::Agent(agent.agent_id))
        } else {
            let human = self
                .auth
                .authorize_bearer(&mut tx, bearer, BearerSurface::Mcp, scope, action)
                .await
                .map_err(super::write::failure)?;
            if !read
                && selection.scope == MemoryScope::Organization
                && human.organization_role < OrgRole::Admin
            {
                return Err(super::write::failure(crate::auth::AuthError::from(
                    crate::authority::AuthorityError::Denied,
                )));
            }
            if !read
                && selection.scope == MemoryScope::Personal
                && human.organization_role < OrgRole::Member
            {
                return Err(super::write::failure(crate::auth::AuthError::from(
                    crate::authority::AuthorityError::Denied,
                )));
            }
            let owner = match selection.scope {
                MemoryScope::Organization => Owner::Organization,
                MemoryScope::Workspace => Owner::Workspace(scope.workspace_id),
                MemoryScope::Personal => Owner::Personal(human.account_id),
            };
            (owner, Writer::Human(human.account_id))
        };
        Ok((
            tx,
            Memory {
                organization_id: scope.organization_id,
                owner,
            },
            writer,
        ))
    }

    async fn get_instructions(
        &self,
        caller: &McpCaller,
        args: Instructions,
    ) -> Result<InstructionLayers, ErrorData> {
        if caller.is_agent {
            let scope = caller_scope(caller, args.workspace_id)?;
            let id = args.delivery_id.ok_or_else(|| {
                invalid("Agents must supply an active claimed delivery_id to get_instructions")
            })?;
            let mut run = context::claimed(
                &self.auth,
                scope,
                caller.token.expose(),
                id,
                WorkspaceAction::Read,
            )
            .await
            .map_err(claimed_error)?;
            let targets = run.instruction_targets().await.map_err(database)?;
            if !args.targets.within(targets) {
                return Err(invalid(
                    "Instruction selectors must match the claimed delivery",
                ));
            }
            let layers = context::delivery_layers(
                &mut run.tx,
                scope,
                targets,
                run.access
                    .personal_instructions
                    .then_some(run.agent.owner_account_id),
            )
            .await
            .map_err(database)?;
            run.tx.commit().await.map_err(database)?;
            return Ok(layers);
        }
        self.human_instructions(caller, args.workspace_id, args.targets)
            .await
    }

    async fn human_instructions(
        &self,
        caller: &McpCaller,
        workspace_id: Uuid,
        targets: InstructionTargets,
    ) -> Result<InstructionLayers, ErrorData> {
        let mut tx = self.auth.begin_read().await.map_err(failure)?;
        let (scope, principal) = caller
            .read_workspace(&self.auth, &mut tx, workspace_id)
            .await
            .map_err(failure)?;
        let McpPrincipal::Human(human) = principal else {
            return Err(hidden());
        };
        let mut layers = InstructionLayers {
            organization: Some(
                memory::organization_instructions(&mut tx, scope.organization_id)
                    .await
                    .map_err(database)?,
            ),
            workspace: Some(workspace(&mut tx, scope).await?.instructions),
            personal: Some(
                memory::personal_instructions(&mut tx, scope.organization_id, human.account_id)
                    .await
                    .map_err(database)?,
            ),
            ..Default::default()
        };
        if let Some(board) = targets.board_id {
            layers.board = Some(load_board(&mut tx, scope, board).await?.fields.instructions);
        }
        if let Some(column) = targets.column_id {
            layers.column = Some(sqlx::query_scalar("SELECT c.instructions FROM columns c JOIN boards b
                ON (b.organization_id, b.workspace_id, b.id) = (c.organization_id, c.workspace_id, c.board_id)
                WHERE (c.organization_id, c.workspace_id, c.id) = ($1, $2, $3)
                AND ($4::uuid IS NULL OR c.board_id = $4) AND c.archived_at IS NULL AND b.archived_at IS NULL")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(column).bind(targets.board_id)
                .fetch_optional(&mut *tx).await.map_err(database)?.ok_or_else(hidden)?);
        }
        if let Some(channel) = targets.channel_id {
            layers.channel = Some(
                Channels::new(&self.auth)
                    .mcp_channel(&mut tx, scope, workspace_caller(caller), channel)
                    .await
                    .map_err(failure)?
                    .instructions,
            );
        }
        let machine = match (targets.machine_id, targets.agent_id) {
            (Some(machine), _) => Some(machine),
            (None, Some(agent)) => Some(
                sqlx::query_scalar(
                    "SELECT machine_id FROM agents
                WHERE (organization_id, workspace_id, id) = ($1, $2, $3) AND removed_at IS NULL",
                )
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(agent)
                .fetch_optional(&mut *tx)
                .await
                .map_err(database)?
                .ok_or_else(hidden)?,
            ),
            (None, None) => None,
        };
        if let Some(machine) = machine {
            layers.machine = Some(
                self.auth
                    .fleet_instructions_for(
                        &mut tx,
                        scope,
                        McpPrincipal::Human(human),
                        machine,
                        None,
                    )
                    .await
                    .map_err(failure)?,
            );
            if let Some(agent) = targets.agent_id {
                layers.agent = Some(
                    self.auth
                        .fleet_instructions_for(
                            &mut tx,
                            scope,
                            McpPrincipal::Human(human),
                            machine,
                            Some(agent),
                        )
                        .await
                        .map_err(failure)?,
                );
            }
        }
        tx.commit().await.map_err(database)?;
        Ok(layers)
    }
}

async fn memory_operation(
    tx: &mut Transaction<'_, Postgres>,
    memory: Memory,
    writer: Writer,
    name: &str,
    args: Value,
) -> Result<CallToolResult, ErrorData> {
    let result = match name {
        "memory_file_view" => {
            let view: View = parse(args)?;
            if let Some(path) = view.path {
                view_file(tx, memory, &path, view.start_line, view.end_line).await?
            } else {
                if view.start_line.is_some() || view.end_line.is_some() {
                    return Err(invalid("Line bounds require a path"));
                }
                Ok(json!(MemoryFileList {
                    items: memory.list(tx).await.map_err(database)?
                }))
            }
        }
        "memory_file_grep" => {
            let input: Grep = parse(args)?;
            let limit = input.limit.unwrap_or(20);
            if !(1..=100).contains(&limit) || input.query.is_empty() {
                return Err(invalid(
                    "Supply a nonempty query and a limit between 1 and 100",
                ));
            }
            memory
                .grep(
                    tx,
                    &input.query,
                    input.path_prefix.as_deref().unwrap_or_default(),
                    limit,
                )
                .await
                .map(|matches| json!({"matches":matches}))
        }
        "memory_file_create" | "memory_file_append" => {
            let input: Content = parse(args)?;
            let change = if name == "memory_file_create" {
                Change::Create(&input.content)
            } else {
                Change::Append(&input.content)
            };
            memory
                .change(tx, writer, &input.path, change)
                .await
                .map(write_receipt)
        }
        "memory_file_edit" => {
            let input: Edit = parse(args)?;
            memory
                .change(
                    tx,
                    writer,
                    &input.path,
                    Change::Edit {
                        old: &input.old_string,
                        new: &input.new_string,
                    },
                )
                .await
                .map(write_receipt)
        }
        "memory_file_move" => {
            let input: Move = parse(args)?;
            memory
                .change(tx, writer, &input.from_path, Change::Move(&input.to_path))
                .await
                .map(write_receipt)
        }
        "memory_file_delete" => {
            let input: Delete = parse(args)?;
            memory
                .change(tx, writer, &input.path, Change::Delete(None))
                .await
                .map(|_| json!({"deleted":true}))
        }
        _ => return Err(invalid("Unknown context tool")),
    };
    match result {
        Ok(value) => Ok(CallToolResult::structured(value)),
        Err(error) => memory_error(error).map(CallToolResult::structured_error),
    }
}

#[derive(Serialize)]
struct WriteReceipt {
    path: String,
    revision: i64,
    byte_len: i32,
    #[serde(with = "time::serde::rfc3339")]
    updated_at: OffsetDateTime,
}

fn write_receipt(file: Option<MemoryFile>) -> Value {
    let summary = file
        .expect("successful create, append, edit or move returns a file")
        .summary;
    json!(WriteReceipt {
        path: summary.path,
        revision: summary.revision,
        byte_len: summary.byte_len,
        updated_at: summary.updated_at,
    })
}

async fn view_file(
    tx: &mut Transaction<'_, Postgres>,
    memory: Memory,
    path: &str,
    start: Option<usize>,
    end: Option<usize>,
) -> Result<Result<Value, memory::Error>, ErrorData> {
    let first = start.unwrap_or(1);
    if first == 0 || end.is_some_and(|end| end < first) {
        return Err(invalid("Line bounds must be positive and ordered"));
    }
    Ok(memory.read(tx, path).await.map(|mut file| {
        let total = file.content.lines().count();
        if start.is_some() || end.is_some() {
            let count = end.unwrap_or(total).saturating_sub(first - 1);
            file.content = file
                .content
                .lines()
                .skip(first - 1)
                .take(count)
                .collect::<Vec<_>>()
                .join("\n");
        }
        let mut value = json!(file);
        value["total_lines"] = json!(total);
        value
    }))
}

fn memory_error(error: memory::Error) -> Result<Value, ErrorData> {
    let (code, revision) = match error {
        memory::Error::Database(error) => return Err(database(error)),
        memory::Error::Forbidden => ("forbidden", None),
        memory::Error::NotFound => ("not_found", None),
        memory::Error::Exists => ("already_exists", None),
        memory::Error::Revision => ("revision_conflict", None),
        memory::Error::Path => ("invalid_path", None),
        memory::Error::Content => ("invalid_content", None),
        memory::Error::Full => ("memory_full", None),
        memory::Error::EmptyEdit => ("invalid_old_string", None),
        memory::Error::NoMatch { revision } => ("no_match", Some(revision)),
        memory::Error::AmbiguousMatch { revision } => ("ambiguous_match", Some(revision)),
    };
    let mut value = json!({"code": code, "message": error.to_string()});
    if let Some(revision) = revision {
        value["revision"] = json!(revision);
    }
    Ok(value)
}
