use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use futures_util::{StreamExt, TryStreamExt, stream::BoxStream};
use reqwest::{
    Client, StatusCode,
    header::{self, HeaderName, HeaderValue},
};
use rmcp::{
    RoleClient, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ClientCapabilities,
        ClientJsonRpcMessage, ClientRequest, ContentBlock, Implementation, InitializeRequestParams,
        JsonObject, PaginatedRequestParams, ProtocolVersion, ServerJsonRpcMessage, Tool,
    },
    service::{RunningService, ServiceError},
    transport::{
        StreamableHttpClientTransport,
        common::client_side_sse::NeverRetry,
        streamable_http_client::{
            HttpStatusError, StreamableHttpClient, StreamableHttpClientTransportConfig,
            StreamableHttpError, StreamableHttpPostResponse,
        },
    },
};
use serde_json::{Value, json};
use sse_stream::{Sse, SseStream};
use tokio_util::sync::CancellationToken;

use super::{Prepared, secrets::Headers};

pub(super) const MAX_RESPONSE: usize = 2 * 1024 * 1024;
pub(super) const MAX_CATALOG_BYTES: usize = 4 * 1024 * 1024;
pub(super) const MAX_TOOLS: usize = 1024;
pub(super) const MAX_SCHEMA: usize = 64 * 1024;
const MAX_INSTRUCTIONS: usize = 16 * 1024;
pub(super) const REFRESH_TIMEOUT: Duration = Duration::from_secs(20);
pub(super) const CALL_TIMEOUT: Duration = Duration::from_secs(45);
const SESSION_HEADER: &str = "mcp-session-id";

pub(super) fn client() -> Result<Client, reqwest::Error> {
    client_builder().build()
}

pub(super) fn client_builder() -> reqwest::ClientBuilder {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(5))
        .timeout(CALL_TIMEOUT)
}

#[derive(Clone, Copy, Debug, thiserror::Error)]
pub(super) enum Failure {
    #[error("upstream MCP transport failed")]
    Transport,
    #[error("upstream MCP rejected the OAuth access token")]
    Unauthorized,
    #[error("upstream MCP request timed out")]
    Timeout,
    #[error("upstream MCP response is invalid or exceeds its limit")]
    Response,
    #[error("upstream MCP rejected the request")]
    Rejected,
    #[error("upstream MCP catalog is invalid or exceeds its limits")]
    Catalog,
}

impl Failure {
    pub(super) const fn message(self) -> &'static str {
        match self {
            Self::Transport => "upstream MCP transport failed",
            Self::Unauthorized => "upstream MCP rejected the OAuth access token",
            Self::Timeout => "upstream MCP request timed out",
            Self::Response => "upstream MCP response is invalid or exceeds its limit",
            Self::Rejected => "upstream MCP rejected the request",
            Self::Catalog => "upstream MCP catalog is invalid or exceeds its limits",
        }
    }
}

type WireError = StreamableHttpError<Failure>;
type WireHeaders = HashMap<HeaderName, HeaderValue>;

/// Keep rmcp's handshake and request lifecycle while bounding raw HTTP response bodies.
#[derive(Clone)]
struct BoundedHttp {
    client: Client,
    secrets: Arc<Headers>,
    catalog_bytes: Option<Arc<AtomicUsize>>,
    submitted: Arc<AtomicBool>,
    unauthorized: Arc<AtomicBool>,
}

fn checked_json(bytes: &[u8], headers: &Headers) -> Result<Value, Failure> {
    let mut payload: Value = serde_json::from_slice(bytes).map_err(|_| Failure::Response)?;
    if any_json_text(&payload, &|text| headers.echoes(text)) {
        return Err(Failure::Response);
    }
    if let Some(error) = payload.get_mut("error") {
        let code = error
            .get("code")
            .and_then(Value::as_i64)
            .ok_or(Failure::Response)?;
        *error = json!({"code": code, "message": Failure::Rejected.message()});
    }
    Ok(payload)
}

type EventStream = BoxStream<'static, Result<Sse, sse_stream::Error>>;

fn charge_catalog(counter: Option<&AtomicUsize>, bytes: usize) -> Result<(), Failure> {
    if counter.is_some_and(|counter| {
        counter
            .fetch_add(bytes, Ordering::Relaxed)
            .saturating_add(bytes)
            > MAX_CATALOG_BYTES
    }) {
        return Err(Failure::Catalog);
    }
    Ok(())
}

fn checked_sse(
    response: reqwest::Response,
    secrets: Arc<Headers>,
    catalog_bytes: Option<Arc<AtomicUsize>>,
) -> EventStream {
    let mut remaining = MAX_RESPONSE;
    let raw = response
        .bytes_stream()
        .map_err(|_| Failure::Transport)
        .and_then(move |chunk| {
            let result = (|| {
                remaining = remaining
                    .checked_sub(chunk.len())
                    .ok_or(Failure::Response)?;
                charge_catalog(catalog_bytes.as_deref(), chunk.len())?;
                Ok(chunk)
            })();
            std::future::ready(result)
        });
    SseStream::from_bytes_stream(raw)
        .and_then(move |mut event| {
            let mut sanitize = || {
                if let Some(data) = event.data.take().filter(|text| !text.is_empty()) {
                    let payload = checked_json(data.as_bytes(), &secrets)?;
                    let message: ServerJsonRpcMessage =
                        serde_json::from_value(payload).map_err(|_| Failure::Response)?;
                    event.data =
                        Some(serde_json::to_string(&message).map_err(|_| Failure::Response)?);
                }
                // This client does not resume streams; retain only application messages.
                Ok(Sse {
                    data: event.data.take(),
                    ..Default::default()
                })
            };
            std::future::ready(
                sanitize().map_err(|e: Failure| sse_stream::Error::Body(Box::new(e))),
            )
        })
        .boxed()
}

impl StreamableHttpClient for BoundedHttp {
    type Error = Failure;

    async fn post_message(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session: Option<Arc<str>>,
        _: Option<String>,
        headers: WireHeaders,
    ) -> Result<StreamableHttpPostResponse, WireError> {
        let mut request = self
            .client
            .post(uri.as_ref())
            .headers(headers.into_iter().collect())
            .header(header::ACCEPT, "application/json, text/event-stream");
        if let Some(session) = &session {
            request = request.header(SESSION_HEADER, session.as_ref());
        }
        if matches!(&message, ClientJsonRpcMessage::Request(request) if matches!(request.request, ClientRequest::CallToolRequest(_)))
        {
            self.submitted.store(true, Ordering::Relaxed);
        }
        let response = request
            .json(&message)
            .send()
            .await
            .map_err(|_| WireError::Client(Failure::Transport))?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            self.unauthorized.store(true, Ordering::Relaxed);
        }
        if status == StatusCode::NOT_FOUND && session.is_some() {
            return Err(WireError::SessionExpired);
        }
        if !status.is_success() {
            return Err(WireError::HttpStatus(HttpStatusError::new(
                status.as_u16(),
                None,
            )));
        }
        if matches!(status, StatusCode::ACCEPTED | StatusCode::NO_CONTENT) {
            return Ok(StreamableHttpPostResponse::Accepted);
        }
        if response
            .content_length()
            .is_some_and(|len| len > MAX_RESPONSE as u64)
        {
            return Err(WireError::ResponseBodyTooLarge {
                max_size: MAX_RESPONSE,
            });
        }
        let session = response
            .headers()
            .get(SESSION_HEADER)
            .map(|value| {
                let text = value
                    .to_str()
                    .map_err(|_| WireError::Client(Failure::Response))?;
                if text.is_empty() || text.len() > 256 {
                    return Err(WireError::Client(Failure::Response));
                }
                Ok(text.to_owned())
            })
            .transpose()?;
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|text| text.split(';').next())
            .map(str::trim);
        match content_type {
            Some(kind) if kind.eq_ignore_ascii_case("application/json") => {
                let mut response = response;
                let mut bytes = Vec::new();
                while let Some(chunk) = response
                    .chunk()
                    .await
                    .map_err(|_| WireError::Client(Failure::Transport))?
                {
                    if chunk.len() > MAX_RESPONSE - bytes.len() {
                        return Err(WireError::ResponseBodyTooLarge {
                            max_size: MAX_RESPONSE,
                        });
                    }
                    charge_catalog(self.catalog_bytes.as_deref(), chunk.len())
                        .map_err(WireError::Client)?;
                    bytes.extend_from_slice(&chunk);
                }
                let message: ServerJsonRpcMessage = serde_json::from_value(
                    checked_json(&bytes, &self.secrets).map_err(WireError::Client)?,
                )
                .map_err(|_| WireError::Client(Failure::Response))?;
                Ok(StreamableHttpPostResponse::Json(message, session))
            }
            Some(kind) if kind.eq_ignore_ascii_case("text/event-stream") => {
                Ok(StreamableHttpPostResponse::Sse(
                    checked_sse(response, self.secrets.clone(), self.catalog_bytes.clone()),
                    session,
                ))
            }
            _ => Err(WireError::UnexpectedContentType(None)),
        }
    }

    async fn delete_session(
        &self,
        uri: Arc<str>,
        session: Arc<str>,
        _: Option<String>,
        headers: WireHeaders,
    ) -> Result<(), WireError> {
        self.client
            .delete(uri.as_ref())
            .headers(headers.into_iter().collect())
            .header(SESSION_HEADER, session.as_ref())
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .map_err(|_| WireError::Client(Failure::Transport))?;
        Ok(())
    }

    fn get_stream(
        &self,
        _: Arc<str>,
        _: Option<Arc<str>>,
        _: Option<String>,
        _: Option<String>,
        _: WireHeaders,
    ) -> impl Future<Output = Result<EventStream, WireError>> {
        std::future::ready(Err(WireError::ServerDoesNotSupportSse))
    }
}

async fn connect(
    http: BoundedHttp,
    target: &Prepared,
    cancel: CancellationToken,
) -> Result<RunningService<RoleClient, InitializeRequestParams>, Failure> {
    let mut config = StreamableHttpClientTransportConfig::with_uri(target.endpoint.as_str());
    config.custom_headers = target.headers.0.iter().cloned().collect();
    config.reinit_on_expired_session = false;
    config.retry_config = Arc::new(NeverRetry::default());
    let transport = StreamableHttpClientTransport::with_client(http, config);
    initialize_params()
        .serve_with_ct(transport, cancel)
        .await
        .map_err(|_| Failure::Transport)
}

fn initialize_params() -> InitializeRequestParams {
    InitializeRequestParams::new(
        ClientCapabilities::default(),
        Implementation::new("owlspace-connectors", env!("CARGO_PKG_VERSION")),
    )
    .with_protocol_version(ProtocolVersion::V_2025_11_25)
}

pub(super) fn initialize_message() -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": initialize_params()})
}

pub(super) struct CatalogTool {
    pub(super) name: String,
    pub(super) description: String,
    pub(super) input_schema: Value,
    pub(super) annotations: Option<Value>,
    pub(super) schema_bytes: i32,
}

pub(super) struct Catalog {
    pub(super) instructions: Option<String>,
    pub(super) provider_version: Option<String>,
    pub(super) tools: Vec<CatalogTool>,
}

pub(super) fn any_json_text(value: &Value, matches: &impl Fn(&str) -> bool) -> bool {
    match value {
        Value::String(text) => matches(text),
        Value::Array(items) => items.iter().any(|item| any_json_text(item, matches)),
        Value::Object(entries) => entries
            .iter()
            .any(|(key, value)| matches(key) || any_json_text(value, matches)),
        _ => false,
    }
}

pub(super) fn contains_nul(value: &Value) -> bool {
    any_json_text(value, &|text| text.contains('\0'))
}

fn catalog_tool(tool: Tool, names: &mut HashSet<String>) -> Result<CatalogTool, Failure> {
    let name = tool.name.into_owned();
    let description = tool
        .description
        .map_or_default(std::borrow::Cow::into_owned);
    if name.is_empty()
        || name.len() > 256
        || name.chars().any(char::is_control)
        || description.contains('\0')
        || !names.insert(name.clone())
    {
        return Err(Failure::Catalog);
    }
    let input_schema = Value::Object((*tool.input_schema).clone());
    let encoded = serde_json::to_vec(&input_schema).map_err(|_| Failure::Response)?;
    let annotations = tool
        .annotations
        .map(serde_json::to_value)
        .transpose()
        .map_err(|_| Failure::Response)?;
    if encoded.len() > MAX_SCHEMA
        || contains_nul(&input_schema)
        || annotations.as_ref().is_some_and(contains_nul)
    {
        return Err(Failure::Catalog);
    }
    Ok(CatalogTool {
        name,
        description,
        input_schema,
        annotations,
        schema_bytes: i32::try_from(encoded.len()).map_err(|_| Failure::Catalog)?,
    })
}

pub(super) async fn refresh_catalog(
    client: &Client,
    target: &Prepared,
) -> Result<Catalog, Failure> {
    let cancel = CancellationToken::new();
    let _guard = cancel.clone().drop_guard();
    let catalog_bytes = Arc::new(AtomicUsize::new(0));
    let unauthorized = Arc::new(AtomicBool::new(false));
    let http = BoundedHttp {
        client: client.clone(),
        secrets: target.headers.clone(),
        catalog_bytes: Some(catalog_bytes.clone()),
        submitted: Arc::default(),
        unauthorized: unauthorized.clone(),
    };
    let result = tokio::time::timeout(REFRESH_TIMEOUT, async {
        let service = connect(http, target, cancel).await?;
        let instructions = service
            .peer_info()
            .and_then(|info| info.instructions.clone());
        if instructions
            .as_ref()
            .is_some_and(|text| text.len() > MAX_INSTRUCTIONS || text.contains('\0'))
        {
            return Err(Failure::Catalog);
        }
        let mut tools = Vec::new();
        let mut names = HashSet::new();
        let mut cursors = HashSet::new();
        let mut cursor = None;
        loop {
            let page = service
                .list_tools(
                    cursor
                        .take()
                        .map(|cursor| PaginatedRequestParams::default().with_cursor(Some(cursor))),
                )
                .await
                .map_err(|_| Failure::Transport)?;
            if page.tools.len() > MAX_TOOLS - tools.len() {
                return Err(Failure::Catalog);
            }
            for tool in page.tools {
                tools.push(catalog_tool(tool, &mut names)?);
            }
            let Some(next) = page.next_cursor else { break };
            if cursors.len() == MAX_TOOLS || !cursors.insert(next.clone()) {
                return Err(Failure::Catalog);
            }
            cursor = Some(next);
        }
        Ok(Catalog {
            instructions,
            provider_version: None,
            tools,
        })
    })
    .await
    .unwrap_or(Err(Failure::Timeout));
    // rmcp can surface HTTP and body-limit errors as generic transport failures.
    if target.oauth_token_version.is_some() && unauthorized.load(Ordering::Relaxed) {
        return Err(Failure::Unauthorized);
    }
    if catalog_bytes.load(Ordering::Relaxed) > MAX_CATALOG_BYTES {
        return Err(Failure::Catalog);
    }
    result
}

pub(super) enum Execution {
    Complete(CallToolResult),
    Failed {
        failure: Failure,
        submitted: bool,
        outcome_unknown: bool,
    },
}

impl Execution {
    pub(super) const fn unauthorized(&self) -> bool {
        matches!(
            self,
            Self::Failed {
                failure: Failure::Unauthorized,
                ..
            }
        )
    }

    pub(super) fn outcome(&self) -> &'static str {
        match self {
            Self::Complete(result) if result.is_error == Some(true) => "tool_error",
            Self::Complete(_) => "success",
            Self::Failed {
                outcome_unknown: true,
                ..
            } => "outcome_unknown",
            Self::Failed {
                submitted: false, ..
            } => "not_executed",
            Self::Failed { .. } => "upstream_error",
        }
    }

    pub(super) fn result(self) -> CallToolResult {
        match self {
            Self::Complete(result) => result,
            Self::Failed {
                failure,
                submitted,
                outcome_unknown,
            } => {
                let message = if outcome_unknown {
                    "The upstream tool may have executed. Inspect external state before retrying."
                } else {
                    failure.message()
                };
                CallToolResult::structured_error(
                    json!({"status": "error", "code": "connector_call_failed",
                    "message": message, "executed": if outcome_unknown { None } else { Some(submitted) }, "outcome_unknown": outcome_unknown}),
                )
            }
        }
    }
}

pub(super) async fn call_tool(
    client: &Client,
    target: &Prepared,
    name: &str,
    arguments: JsonObject,
) -> Execution {
    let cancel = CancellationToken::new();
    let _guard = cancel.clone().drop_guard();
    let submitted = Arc::new(AtomicBool::new(false));
    let unauthorized = Arc::new(AtomicBool::new(false));
    let http = BoundedHttp {
        client: client.clone(),
        secrets: target.headers.clone(),
        catalog_bytes: None,
        submitted: submitted.clone(),
        unauthorized: unauthorized.clone(),
    };
    let result = tokio::time::timeout(CALL_TIMEOUT, async {
        let service = connect(http, target, cancel).await?;
        match service.call_tool_once(CallToolRequestParams::new(name.to_owned()).with_arguments(arguments)).await {
            Ok(CallToolResponse::Complete(result)) => Ok(result),
            Ok(_) => Ok(CallToolResult::error(vec![ContentBlock::text("The upstream tool requires a continuation or task, which connector calls do not support.")])),
            Err(ServiceError::McpError(_)) => Err(Failure::Rejected),
            Err(_) => Err(Failure::Transport),
        }
    }).await.unwrap_or(Err(Failure::Timeout));
    if target.oauth_token_version.is_some() && unauthorized.load(Ordering::Relaxed) {
        return Execution::Failed {
            failure: Failure::Unauthorized,
            submitted: false,
            outcome_unknown: false,
        };
    }
    match result {
        Ok(result) => Execution::Complete(result),
        Err(failure) => {
            let submitted = submitted.load(Ordering::Relaxed);
            Execution::Failed {
                failure,
                submitted,
                outcome_unknown: submitted && !matches!(failure, Failure::Rejected),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_rejects_nul_in_nested_schema_keys_values_and_annotations() {
        let clean = json!({"name":"fixture", "inputSchema":{"type":"object"}});
        let decode =
            |value| catalog_tool(serde_json::from_value(value).unwrap(), &mut HashSet::new());
        assert!(decode(clean.clone()).is_ok());
        for (field, invalid) in [
            (
                "inputSchema",
                json!({"properties":{"nested\0key":{"type":"string"}}}),
            ),
            (
                "inputSchema",
                json!({"allOf":[{"description":"nested\0value"}]}),
            ),
            ("annotations", json!({"title":"annotation\0title"})),
        ] {
            let mut value = clean.clone();
            value[field] = invalid;
            assert!(matches!(decode(value), Err(Failure::Catalog)), "{field}");
        }
    }
}
