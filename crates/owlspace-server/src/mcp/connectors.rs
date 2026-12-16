//! Fixed meta-tools for the caller's live connector directory.

use owlspace_types::connectors::{ConnectorDriverKind, ConnectorFilter, ConnectorScope};
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ErrorData, JsonObject, Tool, ToolAnnotations,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{Server, ToolResponseBudget, compact_tool_result, context::claimed_error, read};
use crate::{
    auth::{AuthError, McpCaller, McpPrincipal},
    authority::{WorkspaceAction, WorkspaceScope, records::AuditActor},
    connectors::{
        Directory, Error, ToolFilter,
        search::{self, Detail, PageOptions},
    },
    dispatch::context,
};

pub(super) const CALL: &str = "call_connector_tool";
const LIST: &str = "list_connectors";
const BROWSE: &str = "list_connector_tools";
const SEARCH: &str = "discover_connector_tools";
const DESCRIBE: &str = "describe_connector_tool";
const NAMES: &[&str] = &[LIST, BROWSE, SEARCH, DESCRIBE, CALL];

pub(super) fn recognizes(name: &str) -> bool {
    NAMES.contains(&name)
}

pub(super) fn tools() -> impl Iterator<Item = Tool> {
    NAMES.iter().filter_map(|name| tool(name))
}

pub(super) fn tool(name: &str) -> Option<Tool> {
    let description = match name {
        LIST => {
            "List enabled connectors in the Workspace. Use next_offset to continue. Agent Personal connectors require a live, owner-authorized delivery."
        }
        BROWSE => {
            "Browse cached connector tools. Use next_offset to continue; request full detail only when needed."
        }
        SEARCH => {
            "Find connector tools by name, description, connector, or input parameters. Auto detail returns a full definition for a small, unique exact match."
        }
        DESCRIBE => {
            "Return the complete input schema, annotations, and upstream instructions for one visible connector tool."
        }
        CALL => {
            "Run one visible connector tool with the described arguments. If the outcome is unknown, inspect external state before retrying."
        }
        _ => return None,
    };
    let mut properties = Map::from_iter([
        (
            "workspace_id".into(),
            json!({"type":"string","format":"uuid","x-mcp-header":"Workspace-Id"}),
        ),
        (
            "delivery_id".into(),
            json!({"type":"string","format":"uuid"}),
        ),
        (
            "scope".into(),
            json!({"type":"string","enum": if matches!(name, DESCRIBE | CALL) {
            json!(["organization","workspace","personal"])
        } else { json!(["all","organization","workspace","personal"]) }}),
        ),
    ]);
    let mut required = vec!["workspace_id"];
    if name != LIST {
        properties.insert("connector".into(), json!({"type":"string"}));
    }
    if matches!(name, BROWSE | SEARCH) {
        properties.insert(
            "detail".into(),
            json!({"type":"string","enum":["auto","summary","full"],"default":"auto"}),
        );
    }
    if matches!(name, LIST | BROWSE | SEARCH) {
        properties.insert(
            "limit".into(),
            json!({"type":"integer","minimum":1,"maximum":search::PAGE_LIMIT,"default":search::PAGE_LIMIT}),
        );
        properties.insert(
            "offset".into(),
            json!({"type":"integer","minimum":0,"default":0}),
        );
    }
    if name == SEARCH {
        properties.insert("query".into(), json!({"type":"string"}));
        required.push("query");
    }
    if matches!(name, DESCRIBE | CALL) {
        properties.insert("tool".into(), json!({"type":"string"}));
        required.extend(["scope", "connector", "tool"]);
    }
    if name == CALL {
        properties.insert("arguments".into(), json!({"type":"object"}));
        required.push("arguments");
    }
    let schema = Map::from_iter([
        ("type".into(), json!("object")),
        ("properties".into(), Value::Object(properties)),
        ("required".into(), json!(required)),
        ("additionalProperties".into(), json!(false)),
    ]);
    let definition = Tool::new(name.to_owned(), description, schema);
    Some(if name == CALL {
        definition
    } else {
        definition.with_annotations(
            ToolAnnotations::new()
                .read_only(true)
                .idempotent(true)
                .open_world(false),
        )
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    workspace_id: Uuid,
    delivery_id: Option<Uuid>,
    #[serde(default)]
    scope: ConnectorFilter,
    limit: Option<usize>,
    #[serde(default)]
    offset: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Browse {
    workspace_id: Uuid,
    delivery_id: Option<Uuid>,
    #[serde(default)]
    scope: ConnectorFilter,
    connector: Option<String>,
    query: Option<String>,
    #[serde(default)]
    detail: Detail,
    limit: Option<usize>,
    #[serde(default)]
    offset: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selected {
    workspace_id: Uuid,
    delivery_id: Option<Uuid>,
    scope: ConnectorScope,
    connector: String,
    tool: String,
    arguments: Option<JsonObject>,
}

struct Access<'a> {
    tx: Transaction<'a, Postgres>,
    scope: WorkspaceScope,
    actor: AuditActor,
    directory: Directory,
}

fn parse<T: DeserializeOwned>(arguments: Option<JsonObject>) -> Result<T, ErrorData> {
    serde_json::from_value(Value::Object(arguments.unwrap_or_default()))
        .map_err(|_| ErrorData::invalid_params("Invalid connector tool arguments", None))
}

fn store_error(error: Error) -> ErrorData {
    match error {
        Error::Invalid(message) => ErrorData::invalid_params(message, None),
        Error::Encryption | Error::Busy => ErrorData::internal_error(error.to_string(), None),
        _ => read::failure(error),
    }
}

fn needs_auth() -> CallToolResult {
    CallToolResult::structured_error(json!({
        "status": "unavailable", "code": "needs_auth", "field": "connector", "executed": false,
        "message": "Connector requires OAuth authorization."
    }))
}

fn directory_result(data: Value) -> CallToolResult {
    let mut response = CallToolResult::structured(data);
    compact_tool_result(
        &mut response,
        "See the structured connector directory result.",
    );
    response
}

impl Server {
    async fn connector_access(
        &self,
        caller: &McpCaller,
        workspace: Uuid,
        delivery: Option<Uuid>,
    ) -> Result<Access<'_>, ErrorData> {
        let mut tx = self.auth.begin_read().await.map_err(read::failure)?;
        let (scope, principal) = caller
            .workspace_in_snapshot(&self.auth, &mut tx, workspace, WorkspaceAction::Write)
            .await
            .map_err(read::failure)?;
        self.auth
            .authority()
            .check_write_access(&mut tx, scope.organization_id)
            .await
            .map_err(|error| read::failure(AuthError::from(error)))?;
        let (actor, personal) = match principal {
            McpPrincipal::Human(human) => (human.into(), Some(human.account_id)),
            McpPrincipal::Agent(agent) => {
                let owner = if let Some(id) = delivery {
                    context::personal_connector_owner(&self.auth, &mut tx, scope, agent, id)
                        .await
                        .map_err(claimed_error)?
                } else {
                    None
                };
                (AuditActor::Agent(agent.principal_id), owner)
            }
        };
        Ok(Access {
            tx,
            scope,
            actor,
            directory: Directory {
                organization_id: scope.organization_id,
                workspace_id: Some(workspace),
                personal,
            },
        })
    }

    pub(super) async fn call_connector(
        &self,
        caller: &McpCaller,
        request: CallToolRequestParams,
        budget: Option<ToolResponseBudget>,
    ) -> Result<CallToolResult, ErrorData> {
        match request.name.as_ref() {
            LIST => {
                self.connectors_list(caller, parse(request.arguments)?)
                    .await
            }
            BROWSE | SEARCH => {
                self.connectors_browse(caller, parse(request.arguments)?, request.name == SEARCH)
                    .await
            }
            DESCRIBE | CALL => {
                self.connector_selected(caller, parse(request.arguments)?, budget)
                    .await
            }
            _ => unreachable!("connector tool routing"),
        }
    }

    async fn connectors_list(
        &self,
        caller: &McpCaller,
        input: List,
    ) -> Result<CallToolResult, ErrorData> {
        let mut access = self
            .connector_access(caller, input.workspace_id, input.delivery_id)
            .await?;
        let limit = search::page_limit(input.limit).map_err(store_error)?;
        let page = access
            .directory
            .mcp_list(&mut access.tx, input.scope.scope(), input.offset, limit)
            .await
            .map_err(store_error)?;
        access.tx.commit().await.map_err(read::database)?;
        Ok(directory_result(json!(page)))
    }

    async fn connectors_browse(
        &self,
        caller: &McpCaller,
        input: Browse,
        discover: bool,
    ) -> Result<CallToolResult, ErrorData> {
        let query = match (discover, input.query.as_deref()) {
            (true, Some(query)) if query.len() <= 2048 => query,
            (false, None) => "",
            _ => {
                return Err(ErrorData::invalid_params(
                    "Provide a search query of at most 2048 bytes only to discover_connector_tools",
                    None,
                ));
            }
        };
        let mut access = self
            .connector_access(caller, input.workspace_id, input.delivery_id)
            .await?;
        let limit = search::page_limit(input.limit).map_err(store_error)?;
        let scope = input.scope.scope();
        let selector = if let Some(slug) = input.connector {
            let ids = access
                .directory
                .resolve(&mut access.tx, scope, &slug)
                .await
                .map_err(store_error)?;
            if ids.is_empty() {
                return Ok(directory_result(search::unavailable("connector", false)));
            }
            Some(ids)
        } else {
            None
        };
        let page = access
            .directory
            .tool_page(
                &mut access.tx,
                ToolFilter {
                    scope,
                    ids: selector.as_deref(),
                    tool: None,
                },
                query,
                PageOptions {
                    detail: input.detail,
                    limit,
                    offset: input.offset,
                },
            )
            .await
            .map_err(store_error)?;
        access.tx.commit().await.map_err(read::database)?;
        Ok(directory_result(page))
    }

    async fn connector_selected(
        &self,
        caller: &McpCaller,
        input: Selected,
        budget: Option<ToolResponseBudget>,
    ) -> Result<CallToolResult, ErrorData> {
        let execute = budget.is_some();
        if execute != input.arguments.is_some() {
            return Err(ErrorData::invalid_params(
                "Only call_connector_tool requires an arguments object",
                None,
            ));
        }
        let mut access = self
            .connector_access(caller, input.workspace_id, input.delivery_id)
            .await?;
        let ids = access
            .directory
            .resolve(&mut access.tx, Some(input.scope), &input.connector)
            .await
            .map_err(store_error)?;
        let unavailable = |field| {
            let result = search::unavailable(field, execute);
            if execute {
                CallToolResult::structured_error(result)
            } else {
                directory_result(result)
            }
        };
        let Some(&id) = ids.first() else {
            return Ok(unavailable("connector"));
        };
        if let (Some(arguments), Some(budget)) = (input.arguments, budget) {
            let config = access
                .directory
                .configuration(&mut access.tx, id)
                .await
                .map_err(store_error)?;
            if config.needs_auth() {
                return Ok(needs_auth());
            }
            let Some(provider_version) = access
                .directory
                .tool_version(&mut access.tx, id, &input.tool)
                .await
                .map_err(store_error)?
            else {
                return Ok(unavailable("tool"));
            };
            access.tx.commit().await.map_err(read::database)?;
            let composio = config.driver_kind == ConnectorDriverKind::Composio;
            let mut result = self
                .auth
                .connectors
                .call(
                    &self.auth,
                    (access.scope, access.actor),
                    config,
                    input.tool,
                    provider_version,
                    arguments,
                )
                .await
                .or_else(|error| match error {
                    Error::NeedsAuth => Ok(needs_auth()),
                    _ => Err(store_error(error)),
                })?;
            if budget.fits(&result)? {
                return Ok(result);
            }
            if composio && result.is_error != Some(true) {
                // Only Composio success text is a mirror built by Core. Remote MCP content belongs to the provider.
                compact_tool_result(&mut result, "Tool result; see structuredContent.");
                if budget.fits(&result)? {
                    return Ok(result);
                }
            }
            Ok(CallToolResult::structured_error(json!({
                "status": "error", "code": "response_too_large", "executed": true,
                "message": "The upstream tool executed, but its result exceeds the MCP response limit. Inspect external state before retrying."
            })))
        } else {
            let page = access
                .directory
                .tool_page(
                    &mut access.tx,
                    ToolFilter {
                        scope: Some(input.scope),
                        ids: Some(&ids),
                        tool: Some(&input.tool),
                    },
                    "",
                    PageOptions {
                        detail: Detail::Full,
                        ..PageOptions::default()
                    },
                )
                .await
                .map_err(store_error)?;
            access.tx.commit().await.map_err(read::database)?;
            if page["total"] == 0 {
                return Ok(unavailable("tool"));
            }
            Ok(directory_result(page))
        }
    }
}
