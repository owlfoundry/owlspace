use std::time::Duration;

use owlspace_types::{
    connectors::{ConnectorFilter, ConnectorScope},
    mcp::{MAX_MCP_REQUEST_BYTES, MCP_PATH},
};
use reqwest::{Method, StatusCode, header};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::{ClientError, WorkspaceClient, error::Surface, transport::send_request};

const MCP_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const REQUEST_ID: u64 = 1;

/// Controls how much of each cached tool definition is returned.
#[derive(Clone, Copy, Debug, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorToolDetail {
    #[default]
    Auto,
    Summary,
    Full,
}

/// Selects and pages visible connectors.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct ConnectorListOptions {
    pub scope: ConnectorFilter,
    pub limit: Option<usize>,
    pub offset: usize,
    pub delivery_id: Option<Uuid>,
}

/// Selects and pages cached connector tools.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct ConnectorToolQuery<'a> {
    pub scope: ConnectorFilter,
    pub connector: Option<&'a str>,
    pub detail: ConnectorToolDetail,
    pub limit: Option<usize>,
    pub offset: usize,
    pub delivery_id: Option<Uuid>,
}

/// Identifies an exact tool within a connector namespace.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct ConnectorToolSelector<'a> {
    pub scope: ConnectorScope,
    pub connector: &'a str,
    pub tool: &'a str,
    pub delivery_id: Option<Uuid>,
}

/// The MCP tool result, including structured content on tool errors.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorToolResult {
    pub content: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub structured_content: Option<Value>,
    #[serde(default)]
    pub is_error: bool,
    #[serde(flatten)]
    pub extensions: Map<String, Value>,
}

#[derive(Deserialize)]
struct RpcResponse {
    jsonrpc: String,
    id: u64,
    result: Option<ConnectorToolResult>,
    error: Option<RpcError>,
}

#[derive(Deserialize)]
struct RpcError {
    code: i64,
}

impl<C> WorkspaceClient<C> {
    /// List visible, enabled connectors. Agents need an eligible delivery for Personal connectors.
    ///
    /// # Errors
    /// Returns transport, authorization, or protocol errors.
    pub async fn list_connectors(
        &self,
        options: ConnectorListOptions,
    ) -> Result<ConnectorToolResult, ClientError> {
        self.connector_tool("list_connectors", json!(options), false)
            .await
    }

    /// Browse cached connector tools.
    ///
    /// # Errors
    /// Returns transport, authorization, or protocol errors.
    pub async fn list_connector_tools(
        &self,
        query: ConnectorToolQuery<'_>,
    ) -> Result<ConnectorToolResult, ClientError> {
        self.connector_tool("list_connector_tools", json!(query), false)
            .await
    }

    /// Search cached connector tools.
    ///
    /// # Errors
    /// Returns transport, authorization, or protocol errors.
    pub async fn discover_connector_tools(
        &self,
        search: &str,
        query: ConnectorToolQuery<'_>,
    ) -> Result<ConnectorToolResult, ClientError> {
        let mut arguments = json!(query);
        arguments["query"] = json!(search);
        self.connector_tool("discover_connector_tools", arguments, false)
            .await
    }

    /// Read a cached tool's full definition.
    ///
    /// # Errors
    /// Returns transport, authorization, or protocol errors.
    pub async fn describe_connector_tool(
        &self,
        selector: ConnectorToolSelector<'_>,
    ) -> Result<ConnectorToolResult, ClientError> {
        self.connector_tool("describe_connector_tool", json!(selector), false)
            .await
    }

    /// Invoke a connector tool once. A tool failure is an MCP result with `is_error` set.
    ///
    /// # Errors
    /// Returns authorization or transport errors. Reconcile `UnknownCommit` before retrying.
    pub async fn call_connector_tool(
        &self,
        selector: ConnectorToolSelector<'_>,
        arguments: Map<String, Value>,
    ) -> Result<ConnectorToolResult, ClientError> {
        let mut params = json!(selector);
        params["arguments"] = Value::Object(arguments);
        self.connector_tool("call_tool", params, true).await
    }

    async fn connector_tool(
        &self,
        name: &str,
        arguments: Value,
        execute: bool,
    ) -> Result<ConnectorToolResult, ClientError> {
        let meta = if execute {
            "call_write_tool"
        } else {
            "call_read_tool"
        };
        let request = json!({
            "jsonrpc":"2.0", "id":REQUEST_ID, "method":"tools/call",
            "params":{"name":meta,"arguments":{
                "tool":format!("connectors.{name}"),"workspace_id":self.workspace,"arguments":arguments,
            }},
        });
        let bytes = serde_json::to_vec(&request).expect("JSON-RPC request serializes");
        if bytes.len() > MAX_MCP_REQUEST_BYTES {
            return Err(ClientError::McpRequestTooLarge);
        }
        let request = self
            .authorize(self.base.request(Method::POST, MCP_PATH))
            .timeout(Duration::from_secs(if execute { 60 } else { 30 }))
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header(header::CONTENT_TYPE, "application/json")
            .header("MCP-Protocol-Version", "2025-11-25")
            .body(bytes);
        let (mut response, _) = send_request(request, Surface::Mcp, !execute)
            .await
            .map_err(|error| match error {
                ClientError::HttpStatus(status) if execute && status.is_server_error() => {
                    ClientError::UnknownCommit
                }
                other => other,
            })?;
        let invalid = || {
            if execute {
                ClientError::UnknownCommit
            } else {
                ClientError::Protocol
            }
        };
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .map(str::trim);
        let sse = match content_type {
            Some(value) if value.eq_ignore_ascii_case("application/json") => false,
            Some(value) if value.eq_ignore_ascii_case("text/event-stream") => true,
            _ => return Err(invalid()),
        };
        if response
            .content_length()
            .is_some_and(|length| length > MCP_RESPONSE_BYTES as u64)
        {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        let mut events = EventStream::default();
        let mut received = 0;
        while let Some(chunk) = response.chunk().await.map_err(|_| invalid())? {
            received += chunk.len();
            if received > MCP_RESPONSE_BYTES {
                return Err(invalid());
            }
            if sse {
                if let Some(message) = events.push(&chunk).map_err(|()| invalid())? {
                    return tool_result(message, invalid());
                }
            } else {
                bytes.extend_from_slice(&chunk);
            }
        }
        if sse {
            return Err(invalid());
        }
        let message = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        tool_result(message, invalid())
    }
}

fn tool_result(
    message: RpcResponse,
    invalid: ClientError,
) -> Result<ConnectorToolResult, ClientError> {
    if message.jsonrpc != "2.0" || message.id != REQUEST_ID {
        return Err(invalid);
    }
    match (message.result, message.error) {
        (Some(result), None) => Ok(result),
        (None, Some(RpcError { code: -32602 })) => {
            Err(ClientError::Validation(StatusCode::BAD_REQUEST))
        }
        (None, Some(RpcError { code: -32002 })) => Err(ClientError::NotFound),
        _ => Err(invalid),
    }
}

#[derive(Default)]
struct EventStream {
    line: Vec<u8>,
    data: Vec<u8>,
    after_cr: bool,
}

impl EventStream {
    fn push(&mut self, chunk: &[u8]) -> Result<Option<RpcResponse>, ()> {
        for &byte in chunk {
            if std::mem::take(&mut self.after_cr) && byte == b'\n' {
                continue;
            }
            if !matches!(byte, b'\r' | b'\n') {
                self.line.push(byte);
                continue;
            }
            self.after_cr = byte == b'\r';
            if let Some(data) = self.line.strip_prefix(b"data:") {
                self.data
                    .extend_from_slice(data.strip_prefix(b" ").unwrap_or(data));
                self.data.push(b'\n');
            } else if self.line.is_empty() && !self.data.is_empty() {
                if !self.data.iter().all(u8::is_ascii_whitespace) {
                    let message: Value = serde_json::from_slice(&self.data).map_err(|_| ())?;
                    // Ignore server requests and notifications. Only a matching response settles this call.
                    if message.get("method").is_none() && message["id"] == REQUEST_ID {
                        return serde_json::from_value(message).map(Some).map_err(|_| ());
                    }
                }
                self.data.clear();
            }
            self.line.clear();
        }
        Ok(None)
    }
}
