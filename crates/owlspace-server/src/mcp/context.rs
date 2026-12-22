use owlspace_types::memory::{MemoryFile, MemoryFileList, MemoryScope};
use rmcp::model::{CallToolRequestParams, CallToolResult, ErrorData, Tool, ToolAnnotations};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use sqlx::{Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    Server, ToolResponseBudget,
    read::{database, failure, hidden},
};
use crate::{
    auth::{AuthError, McpCaller, McpPrincipal},
    authority::{AuthorityError, WorkspaceAction, WorkspaceScope, records::AuditActor},
    context_observations::{Claim, Kind, Observation, Refresh},
    dispatch::{DeliveryError, context},
    memory::{self, Change, Memory, Owner, Writer},
};

mod items;

pub(super) fn action(name: &str) -> Option<WorkspaceAction> {
    match name {
        "get_instructions" | "instruction_list" | "memory_file_view" | "memory_file_grep" => {
            Some(WorkspaceAction::Read)
        }
        "memory_file_create" | "memory_file_edit" | "memory_file_append" | "memory_file_move"
        | "memory_file_delete" | "instruction_create" | "instruction_edit"
        | "instruction_update" | "instruction_delete" => Some(WorkspaceAction::Write),
        _ => None,
    }
}

pub(super) fn edit_requires_read(name: &str) -> bool {
    matches!(name, "memory_file_edit" | "instruction_edit")
}

fn tool_metadata(name: &str) -> Option<(&'static str, &'static str, bool)> {
    Some(match name {
        "get_instructions" => (
            "Read authorized Instructions. Agents can read shared and own Machine and Agent layers without a delivery; supply an active delivery_id for claim-specific layers.",
            "board_id:u? column_id:u? channel_id:u? machine_id:u? agent_id:u?",
            true,
        ),
        "instruction_list" => (
            "List Instruction items in a namespace, including disabled items.",
            "",
            true,
        ),
        "instruction_create" => (
            "Create an Instruction item. Agents can write Workspace or owner-exclusive Personal Instructions.",
            "title:s body:s enabled:b?",
            false,
        ),
        "instruction_edit" => (
            "Replace a unique literal in an Instruction body. Requires both read and write access.",
            "id:u old_string:s new_string:s",
            false,
        ),
        "instruction_update" => (
            "Update one or more Instruction fields.",
            "id:u title:s? body:s? enabled:b? position:p?",
            false,
        ),
        "instruction_delete" => ("Delete an Instruction item by ID.", "id:u", false),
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
    })
}

pub(super) fn tool(name: &str) -> Option<Tool> {
    let (description, fields, read_only) = tool_metadata(name)?;
    let mut properties = Map::from_iter([
        (
            "workspace_id".into(),
            json!({"type":"string","format":"uuid","x-mcp-header":"Workspace-Id"}),
        ),
        (
            "delivery_id".into(),
            json!({"type":"string","format":"uuid","description":"Supply the active claimed delivery for Personal Context and to keep version observations across related reads and writes."}),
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
            (_, "p") => json!({"type":"integer","minimum":i32::MIN,"maximum":i32::MAX}),
            (_, "b") => json!({"type":"boolean"}),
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
                .destructive(matches!(name, "memory_file_delete" | "instruction_delete"))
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

struct Access<'a> {
    tx: Transaction<'a, Postgres>,
    scope: WorkspaceScope,
    owner: Owner,
    writer: Writer,
    actor: AuditActor,
    claim: Option<Claim>,
    can_read: bool,
}

impl Server {
    pub(super) async fn call_managed_context_read(
        &self,
        caller: &crate::dispatch::ManagedToolCaller,
        request: CallToolRequestParams,
        budget: ToolResponseBudget,
    ) -> Result<CallToolResult, ErrorData> {
        let scope = caller.scope();
        let mut args = request.arguments.unwrap_or_default();
        let name = request.name.as_ref();
        let mut tx = caller
            .begin_read(&self.auth, scope)
            .await
            .map_err(failure)?;
        let (result, observed) = if name == "get_instructions" {
            let selectors: items::Instructions = parse(Value::Object(args))?;
            let (xml, observed) = caller
                .instructions_in(&self.auth, &mut tx, selectors.for_managed(caller)?)
                .await
                .map_err(failure)?;
            (
                CallToolResult::structured(json!({"instructions": xml.unwrap_or_default()})),
                observed,
            )
        } else {
            let selector = ["workspace_id", "scope", "delivery_id"]
                .into_iter()
                .filter_map(|key| args.remove(key).map(|value| (key.into(), value)))
                .collect();
            let selection: Selection = parse(Value::Object(selector))?;
            if selection.workspace_id != scope.workspace_id
                || selection
                    .delivery_id
                    .is_some_and(|id| id != caller.delivery_id())
                || selection.scope == MemoryScope::Personal
            {
                return Err(hidden());
            }
            let owner = if selection.scope == MemoryScope::Organization {
                Owner::Organization
            } else {
                Owner::Workspace(scope.workspace_id)
            };
            if name == "instruction_list" {
                items::managed_instruction_items(
                    &mut tx,
                    crate::instructions::Namespace {
                        organization_id: scope.organization_id,
                        owner,
                    },
                    caller.observation_claim(),
                    Value::Object(args),
                )
                .await?
            } else {
                let memory = Memory {
                    organization_id: scope.organization_id,
                    owner,
                };
                read_memory(&mut tx, memory, name, Value::Object(args)).await?
            }
        };
        let result = budget.fit(result)?;
        if !caller
            .observation_claim()
            .record(&mut tx, &observed)
            .await
            .map_err(database)?
        {
            return budget.fit(observation_limit());
        }
        caller
            .authorize_in(&mut tx, scope, WorkspaceAction::Read)
            .await
            .map_err(failure)?;
        tx.commit().await.map_err(database)?;
        Ok(result)
    }

    pub(super) async fn call_context(
        &self,
        caller: &McpCaller,
        request: CallToolRequestParams,
        budget: ToolResponseBudget,
    ) -> Result<CallToolResult, ErrorData> {
        let mut args = request.arguments.unwrap_or_default();
        let name = request.name.as_ref();
        if name == "get_instructions" {
            return self
                .get_instructions(caller, parse(Value::Object(args))?, budget)
                .await;
        }
        let selector = ["workspace_id", "scope", "delivery_id"]
            .into_iter()
            .filter_map(|key| args.remove(key).map(|value| (key.into(), value)))
            .collect();
        let selection: Selection = parse(Value::Object(selector))?;
        let action = action(name).ok_or_else(|| invalid("Unknown context tool"))?;
        let kind = if name.starts_with("instruction_") {
            Kind::Instruction
        } else {
            Kind::Memory
        };
        let access = self
            .context_access(caller, selection, action, kind, edit_requires_read(name))
            .await?;
        let args = Value::Object(args);
        match kind {
            Kind::Instruction => self.instruction_operation(access, name, args, budget).await,
            Kind::Memory if action == WorkspaceAction::Read => {
                let Access {
                    mut tx,
                    scope,
                    owner,
                    claim,
                    ..
                } = access;
                let memory = Memory {
                    organization_id: scope.organization_id,
                    owner,
                };
                let (result, observed) = read_memory(&mut tx, memory, name, args).await?;
                self.finish_context_read(tx, claim, &observed, result, budget)
                    .await
            }
            Kind::Memory => write_memory(access, name, args, budget).await,
        }
    }

    async fn finish_context_read(
        &self,
        tx: Transaction<'_, Postgres>,
        claim: Option<Claim>,
        observed: &[Observation],
        result: CallToolResult,
        budget: ToolResponseBudget,
    ) -> Result<CallToolResult, ErrorData> {
        let result = budget.fit(result)?;
        tx.commit().await.map_err(database)?;
        if let Some(claim) = claim {
            match claim.refresh(&self.auth, observed).await.map_err(failure)? {
                Refresh::Recorded => (),
                Refresh::Stale => return Err(claimed_error(DeliveryError::Stale)),
                Refresh::Limit => return Ok(observation_limit()),
            }
        }
        Ok(result)
    }

    async fn context_access(
        &self,
        caller: &McpCaller,
        selection: Selection,
        action: WorkspaceAction,
        kind: Kind,
        requires_read: bool,
    ) -> Result<Access<'_>, ErrorData> {
        let scope = caller_scope(caller, selection.workspace_id)?;
        let bearer = caller.token.expose();
        let read = action == WorkspaceAction::Read;
        if caller.is_agent && selection.scope == MemoryScope::Organization && !read {
            return Err(invalid(match kind {
                Kind::Instruction => "Agents cannot modify Organization Instructions",
                Kind::Memory => "Agents cannot modify Organization Memory",
            }));
        }
        let (mut tx, principal, claim) = if caller.is_agent
            && let Some(id) = selection.delivery_id
        {
            let run = context::claimed(
                &self.auth,
                scope,
                bearer,
                id,
                (!read).then_some(selection.scope),
            )
            .await
            .map_err(claimed_error)?;
            let claim = run.observation_claim().map_err(claimed_error)?;
            let allowed = if matches!(kind, Kind::Instruction) && read {
                run.access.personal_instructions
            } else {
                run.access.personal_memory
            };
            if selection.scope == MemoryScope::Personal && !allowed {
                return Err(invalid(
                    "This delivery does not grant the requested Personal Context access",
                ));
            }
            (run.tx, McpPrincipal::Agent(run.agent), Some(claim))
        } else {
            if caller.is_agent && selection.scope == MemoryScope::Personal {
                return Err(invalid(
                    "Agent Personal Context requires an active claimed delivery_id",
                ));
            }
            let mut tx = if read {
                self.auth.begin_read().await
            } else {
                self.auth.begin().await
            }
            .map_err(failure)?;
            let principal = if caller.is_agent {
                McpPrincipal::Agent(
                    self.auth
                        .authorize_workspace_context_agent(&mut tx, bearer, scope, action)
                        .await
                        .map_err(super::write::failure)?,
                )
            } else {
                let human = self
                    .auth
                    .authorize_context_bearer(&mut tx, bearer, scope, action, selection.scope)
                    .await
                    .map_err(super::write::failure)?;
                McpPrincipal::Human(human)
            };
            (tx, principal, None)
        };
        let (account, writer, actor) = match principal {
            McpPrincipal::Agent(agent) => (
                agent.owner_account_id,
                Writer::Agent(agent.agent_id),
                AuditActor::Agent(agent.principal_id),
            ),
            McpPrincipal::Human(human) => (
                human.account_id,
                Writer::Human(human.account_id),
                AuditActor::Human(human),
            ),
        };
        let owner = match selection.scope {
            MemoryScope::Organization => Owner::Organization,
            MemoryScope::Workspace => Owner::Workspace(scope.workspace_id),
            MemoryScope::Personal => Owner::Personal(account),
        };
        let can_read = self
            .context_can_read(caller, &mut tx, scope, read, requires_read)
            .await?;
        Ok(Access {
            tx,
            scope,
            owner,
            writer,
            actor,
            claim,
            can_read,
        })
    }

    async fn context_can_read(
        &self,
        caller: &McpCaller,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        read: bool,
        requires_read: bool,
    ) -> Result<bool, ErrorData> {
        if read {
            return Ok(true);
        }
        match caller
            .read_workspace(&self.auth, tx, scope.workspace_id)
            .await
        {
            Ok(_) => Ok(true),
            Err(
                AuthError::NotFound
                | AuthError::Unauthorized
                | AuthError::Authority(AuthorityError::Denied),
            ) if !requires_read => Ok(false),
            Err(error) => Err(failure(error)),
        }
    }
}

fn tool_error(code: &str, message: &str, current: Option<Value>) -> CallToolResult {
    let mut value = json!({"code": code, "message": message});
    if let Some(current) = current {
        value["current"] = current;
    }
    CallToolResult::structured_error(value)
}

fn read_conflict(reread: &str, current: Option<Value>) -> CallToolResult {
    tool_error(
        "read_conflict",
        &format!(
            "The content changed since you last saw it. Reread with {reread} before retrying."
        ),
        current,
    )
}

fn observation_limit() -> CallToolResult {
    tool_error(
        "observation_limit",
        "The claim has reached its context observation limit",
        None,
    )
}

async fn read_memory(
    tx: &mut Transaction<'_, Postgres>,
    memory: Memory,
    name: &str,
    args: Value,
) -> Result<(CallToolResult, Vec<Observation>), ErrorData> {
    let mut observed = Vec::new();
    let value = match name {
        "memory_file_view" => {
            let view: View = parse(args)?;
            if let Some(path) = view.path {
                let first = view.start_line.unwrap_or(1);
                if first == 0 || view.end_line.is_some_and(|end| end < first) {
                    return Err(invalid("Line bounds must be positive and ordered"));
                }
                match memory.read_observed(tx, &path).await {
                    Ok((file, observation)) => {
                        observed.push(observation);
                        file.map(|file| {
                            file_lines(file, first, view.start_line.is_some(), view.end_line)
                        })
                        .ok_or(memory::Error::NotFound)
                    }
                    Err(error) => Err(error),
                }
            } else {
                if view.start_line.is_some() || view.end_line.is_some() {
                    return Err(invalid("Line bounds require a path"));
                }
                let (items, observations) = memory.list_observed(tx).await.map_err(database)?;
                observed = observations;
                Ok(json!(MemoryFileList { items }))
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
                .map(|matches| {
                    let mut seen = std::collections::HashSet::new();
                    for entry in &matches {
                        if seen.insert(&entry.path) {
                            observed.push(memory.observation(&entry.path, Some(entry.version)));
                        }
                    }
                    json!({"matches": matches})
                })
        }
        _ => return Err(invalid("Unknown Memory read tool")),
    };
    Ok((memory_result(value, None)?, observed))
}

async fn write_memory(
    access: Access<'_>,
    name: &str,
    args: Value,
    budget: ToolResponseBudget,
) -> Result<CallToolResult, ErrorData> {
    let Access {
        mut tx,
        scope,
        owner,
        writer,
        claim,
        can_read,
        ..
    } = access;
    let memory = Memory {
        organization_id: scope.organization_id,
        owner,
    };
    let input: MemoryChange = match name {
        "memory_file_create" => MemoryChange::Create(parse(args)?),
        "memory_file_append" => MemoryChange::Append(parse(args)?),
        "memory_file_edit" => MemoryChange::Edit(parse(args)?),
        "memory_file_move" => MemoryChange::Move(parse(args)?),
        "memory_file_delete" => MemoryChange::Delete(parse(args)?),
        _ => return Err(invalid("Unknown Memory write tool")),
    };
    let (path, change) = input.change();
    let destination = match change {
        Change::Move(dest) => Some(dest),
        _ => None,
    };
    if let Some(claim) = claim {
        for path in std::iter::once(path).chain(destination) {
            let current = match memory.observe(&mut tx, path).await {
                Ok(current) => current,
                Err(error) => return budget.fit(memory_result(Err(error), None)?),
            };
            if !claim.agrees(&mut tx, &current).await.map_err(database)? {
                let current = memory_current(&mut tx, memory, path, can_read).await?;
                return budget.fit(read_conflict("memory_file_view", current));
            }
        }
    }
    let file = match memory.change(&mut tx, writer, path, change).await {
        Ok(file) => file,
        Err(error @ memory::Error::Database(_)) => return memory_result(Err(error), None),
        Err(error) => {
            let path = if matches!(error, memory::Error::Exists) {
                destination.unwrap_or(path)
            } else {
                path
            };
            let current = memory_current(&mut tx, memory, path, can_read).await?;
            return budget.fit(memory_result(Err(error), current)?);
        }
    };
    let value = if file.is_some() {
        write_receipt(file)
    } else {
        json!({"deleted": true})
    };
    let result = budget.fit(CallToolResult::structured(value))?;
    if let Some(claim) = claim {
        let mut observed = Vec::new();
        for path in std::iter::once(path).chain(destination) {
            match memory.observe(&mut tx, path).await {
                Ok(observation) => observed.push(observation),
                Err(error) => return budget.fit(memory_result(Err(error), None)?),
            }
        }
        if !claim.record(&mut tx, &observed).await.map_err(database)? {
            return Ok(observation_limit());
        }
    }
    tx.commit().await.map_err(database)?;
    Ok(result)
}

async fn memory_current(
    tx: &mut Transaction<'_, Postgres>,
    memory: Memory,
    path: &str,
    can_read: bool,
) -> Result<Option<Value>, ErrorData> {
    if !can_read {
        return Ok(None);
    }
    match memory.read(tx, path).await {
        Ok(file) => Ok(Some(json!(file))),
        Err(memory::Error::Database(error)) => Err(database(error)),
        Err(_) => Ok(None),
    }
}

enum MemoryChange {
    Create(Content),
    Append(Content),
    Edit(Edit),
    Move(Move),
    Delete(Delete),
}

impl MemoryChange {
    fn change(&self) -> (&str, Change<'_>) {
        match self {
            Self::Create(input) => (&input.path, Change::Create(&input.content)),
            Self::Append(input) => (&input.path, Change::Append(&input.content)),
            Self::Edit(input) => (
                &input.path,
                Change::Edit {
                    old: &input.old_string,
                    new: &input.new_string,
                },
            ),
            Self::Move(input) => (&input.from_path, Change::Move(&input.to_path)),
            Self::Delete(input) => (&input.path, Change::Delete(None)),
        }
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

fn file_lines(
    mut file: MemoryFile,
    first: usize,
    bounded_start: bool,
    end: Option<usize>,
) -> Value {
    let total = file.content.lines().count();
    if bounded_start || end.is_some() {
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
}

fn memory_result(
    result: Result<Value, memory::Error>,
    current: Option<Value>,
) -> Result<CallToolResult, ErrorData> {
    match result {
        Ok(value) => Ok(CallToolResult::structured(value)),
        Err(error) => {
            let mut value = memory_error(error)?;
            if let Some(current) = current {
                value["current"] = current;
            }
            Ok(CallToolResult::structured_error(value))
        }
    }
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
