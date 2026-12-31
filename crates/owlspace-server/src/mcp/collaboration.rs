//! Shared collaboration adapters for routes selected by the MCP target registry.
//!
//! These requests never leave Core. They carry the original MCP bearer via a Rust
//! extension so the domain operation checks live authority on the correct surface.

use std::sync::LazyLock;

use axum::{
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode, header},
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rmcp::model::{CallToolRequestParams, CallToolResult, ErrorData, Tool};
use serde_json::{Map, Value, json};
use tower::ServiceExt as _;
use uuid::Uuid;

use super::{MAX_RESPONSE, Server, groups::invalid, managed::InvocationCaller, read, write};
use crate::{files::http::McpBearer, kanban::http::McpManaged};

/// Bind the shared collaboration adapters for the in-process MCP registry.
pub(super) fn routes(
    auth: &crate::auth::AuthService,
    files: Option<&crate::files::SpaceFiles>,
    signer: &crate::files::download::DownloadSigner,
    feed: crate::feed::Feed,
) -> axum::Router {
    use crate::{channels::http as channels, files::http::Surface, kanban::http as kanban};
    axum::Router::new()
        .merge(crate::feed::machine_routes())
        .merge(crate::fleet::directory::routes())
        .merge(channels::routes(Surface::Machine, files))
        .merge(kanban::routes(Surface::Machine, files))
        .merge(kanban::chat_attachments::routes(
            Surface::Machine,
            files,
            signer,
        ))
        .layer(axum::Extension(feed))
        .with_state(auth.clone())
}

const ROOT: &str = "/api/machine/organizations/{org}/workspaces/{workspace}";
static CONTRACT: LazyLock<Value> = LazyLock::new(owlspace_types::machine_openapi_json);

#[derive(Clone, Copy)]
pub(super) struct Route {
    method: &'static str,
    path: &'static str,
    id: &'static str,
    source: bool,
}

impl Route {
    pub(super) const fn new(method: &'static str, path: &'static str) -> Self {
        Self {
            method,
            path,
            id: "id",
            source: false,
        }
    }

    pub(super) const fn id(mut self, parameter: &'static str) -> Self {
        self.id = parameter;
        self
    }

    pub(super) const fn source(mut self) -> Self {
        self.source = true;
        self
    }

    fn operation(self) -> &'static Value {
        let operation = &CONTRACT["paths"][format!("{ROOT}{}", self.path)][self.method];
        assert!(
            operation.is_object(),
            "unregistered collaboration route {} {}",
            self.method,
            self.path
        );
        operation
    }

    fn body(self) -> &'static Value {
        &self.operation()["requestBody"]["content"]["application/json"]["schema"]
    }

    fn parameter_name(self, name: &str) -> &str {
        match name {
            "board" => "board_id",
            "column" => "column_id",
            "card" => "card_id",
            "prerequisite" => "prerequisite_card_id",
            "channel" => "channel_id",
            "comment" => "comment_id",
            "message" => "message_id",
            "artifact" => "artifact_id",
            "agent" => "agent_id",
            "account" => "account_id",
            "schedule" => "schedule_id",
            "trigger" => "trigger_id",
            "run" => "run_id",
            "Idempotency-Key" => "idempotency_key",
            "id" => self.id,
            name => name,
        }
    }

    fn parameters(self) -> impl Iterator<Item = &'static Value> {
        self.operation()["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| !matches!(p["name"].as_str(), Some("org" | "workspace")))
    }

    pub(super) fn definition(self, name: &str) -> Tool {
        let mut properties = Map::new();
        let mut required = Vec::new();
        for parameter in self.parameters() {
            let argument = self.parameter_name(parameter["name"].as_str().expect("parameter name"));
            let mut schema = parameter["schema"].clone();
            if let Some(description) = parameter.get("description") {
                schema["description"] = description.clone();
            }
            properties.insert(argument.to_owned(), schema);
            if parameter["required"] == true {
                required.push(argument);
            }
        }
        if self.source {
            required.extend(["source_channel_id", "source_message_id"]);
        }
        let mut schema = json!({"type": "object", "properties": properties, "required": required});
        if self.body().is_null() {
            schema["additionalProperties"] = json!(false);
        } else {
            schema["allOf"] = json!([self.body()]);
        }
        attach_definitions(&mut schema);
        let description = name.replace('_', " ");
        Tool::new(
            name.to_owned(),
            description,
            schema.as_object().expect("object schema").clone(),
        )
    }
}

pub(super) fn card_filters() -> Map<String, Value> {
    // Card fields may refer to enum schemas. Inline the few query references so the
    // existing paginated MCP tool owns a standalone schema.
    fn inline(value: &mut Value) {
        if let Some(name) = value["$ref"]
            .as_str()
            .and_then(|reference| reference.strip_prefix("#/$defs/"))
        {
            *value = CONTRACT["components"]["schemas"][name].clone();
        }
        match value {
            Value::Object(map) => map.values_mut().for_each(inline),
            Value::Array(items) => items.iter_mut().for_each(inline),
            _ => {}
        }
    }
    let mut properties = Value::Object(
        Route::new("get", "/cards")
            .definition("list_cards")
            .input_schema["properties"]
            .as_object()
            .expect("card query properties")
            .clone(),
    );
    inline(&mut properties);
    properties
        .as_object_mut()
        .map(std::mem::take)
        .expect("card filters")
}

/// Make the extracted operation schemas standalone. Include only reachable definitions.
fn attach_definitions(schema: &mut Value) {
    fn visit(value: &mut Value, defs: &mut Map<String, Value>) {
        match value {
            Value::Object(object) => {
                if let Some(Value::String(reference)) = object.get_mut("$ref")
                    && let Some(name) = reference.strip_prefix("#/components/schemas/")
                {
                    let name = name.to_owned();
                    *reference = format!("#/$defs/{name}");
                    if !defs.contains_key(&name) {
                        defs.insert(name.clone(), Value::Null);
                        let mut definition = CONTRACT["components"]["schemas"][&name].clone();
                        assert!(!definition.is_null(), "missing collaboration schema {name}");
                        visit(&mut definition, defs);
                        defs.insert(name, definition);
                    }
                }
                object.values_mut().for_each(|value| visit(value, defs));
            }
            Value::Array(items) => items.iter_mut().for_each(|value| visit(value, defs)),
            _ => {}
        }
    }
    let mut definitions = Map::new();
    visit(schema, &mut definitions);
    if !definitions.is_empty() {
        schema["$defs"] = Value::Object(definitions);
    }
}

fn segment(value: &Value) -> Result<String, ErrorData> {
    value
        .as_str()
        .filter(|value| !value.is_empty() && *value != "." && *value != "..")
        .map(|value| {
            utf8_percent_encode(value.trim_start_matches('#'), NON_ALPHANUMERIC).to_string()
        })
        .ok_or_else(|| invalid("Invalid path argument"))
}

pub(super) fn query_string(value: &Value) -> Result<String, ErrorData> {
    match value {
        Value::String(value) => Ok(value.clone()),
        Value::Number(_) | Value::Bool(_) => Ok(value.to_string()),
        Value::Array(values) => values
            .iter()
            .map(query_string)
            .collect::<Result<Vec<_>, _>>()
            .map(|values| values.join(",")),
        _ => Err(invalid("Invalid query argument")),
    }
}

impl Server {
    #[expect(
        clippy::too_many_lines,
        reason = "one static route dispatch with shared HTTP validation"
    )]
    pub(super) async fn call_collaboration(
        &self,
        caller: InvocationCaller<'_>,
        request: CallToolRequestParams,
        route: Route,
        headers: &HeaderMap,
        requires_key: bool,
    ) -> Result<CallToolResult, ErrorData> {
        let mut args = request.arguments.unwrap_or_default();
        let workspace_id: Uuid =
            serde_json::from_value(args.remove("workspace_id").ok_or_else(read::internal)?)
                .map_err(|_| read::internal())?;
        let organization_id = match caller {
            InvocationCaller::Bearer(caller) if caller.workspaces.contains_key(&workspace_id) => {
                caller.organization_id
            }
            InvocationCaller::Managed(caller) if caller.scope().workspace_id == workspace_id => {
                caller.scope().organization_id
            }
            _ => return Err(read::hidden()),
        };
        if route.source
            && ["source_channel_id", "source_message_id"]
                .iter()
                .any(|f| !args.get(*f).is_some_and(Value::is_string))
        {
            return Err(invalid(
                "Supply both source_channel_id and source_message_id",
            ));
        }
        let mut path = format!(
            "/api/machine/organizations/{organization_id}/workspaces/{workspace_id}{}",
            route.path
        );
        let mut query = Vec::new();
        let mut outgoing = Request::builder().method(route.method.to_ascii_uppercase().as_str());
        for parameter in route.parameters() {
            let name = parameter["name"].as_str().expect("parameter name");
            let arg_name = route.parameter_name(name);
            let value = args.remove(arg_name).filter(|value| !value.is_null());
            match parameter["in"].as_str() {
                Some("path") => {
                    let value = value.ok_or_else(|| invalid("Missing path argument"))?;
                    path = path.replace(&format!("{{{name}}}"), &segment(&value)?);
                }
                Some("query") => {
                    if let Some(value) = value {
                        query.push((name, query_string(&value)?));
                    } else if parameter["required"] == true {
                        return Err(invalid("Missing query argument"));
                    }
                }
                Some("header") if name == "Idempotency-Key" => {
                    let argument = value
                        .as_ref()
                        .map(|value| {
                            value
                                .as_str()
                                .ok_or_else(|| invalid("Invalid idempotency_key"))
                        })
                        .transpose()?;
                    if requires_key || argument.is_some() || headers.contains_key("idempotency-key")
                    {
                        outgoing =
                            outgoing.header(name, write::idempotency_key(headers, argument)?);
                    }
                }
                _ => return Err(read::internal()),
            }
        }
        if !query.is_empty() {
            path.push('?');
            path.push_str(
                &url::form_urlencoded::Serializer::new(String::new())
                    .extend_pairs(query)
                    .finish(),
            );
        }
        let body = if route.body().is_null() {
            if !args.is_empty() {
                return Err(invalid("Unexpected target arguments"));
            }
            Body::empty()
        } else {
            outgoing = outgoing.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&args).map_err(|_| read::internal())?)
        };
        let outgoing = match caller {
            InvocationCaller::Bearer(caller) => outgoing.extension(McpBearer(caller.token.clone())),
            InvocationCaller::Managed(caller) => {
                outgoing.extension(McpManaged(std::sync::Arc::new(caller.clone())))
            }
        };
        let request = outgoing
            .uri(path)
            .body(body)
            .map_err(|_| read::internal())?;
        let response = self
            .collaboration
            .clone()
            .oneshot(request)
            .await
            .expect("infallible router");
        let status = response.status();
        let bytes = to_bytes(response.into_body(), MAX_RESPONSE)
            .await
            .map_err(|_| read::internal())?;
        if status.is_success() {
            let value = if bytes.is_empty() {
                json!({"ok": true})
            } else {
                serde_json::from_slice(&bytes).map_err(|_| read::internal())?
            };
            return Ok(CallToolResult::structured(if value.is_array() {
                json!({"items": value})
            } else {
                value
            }));
        }
        let details = serde_json::from_slice(&bytes).ok();
        match status {
            StatusCode::NOT_FOUND | StatusCode::UNAUTHORIZED => Err(read::hidden()),
            StatusCode::CONFLICT => Ok(CallToolResult::structured_error(
                details.unwrap_or_else(|| json!({"code": "conflict"})),
            )),
            StatusCode::FORBIDDEN
            | StatusCode::TOO_MANY_REQUESTS
            | StatusCode::INSUFFICIENT_STORAGE
            | StatusCode::BAD_REQUEST
            | StatusCode::UNPROCESSABLE_ENTITY => Err(ErrorData::invalid_params(
                "Target rejected the request",
                details,
            )),
            _ => Err(read::internal()),
        }
    }
}
