//! Composio Cloud v3.1: pinned endpoints, bounded HTTP, and typed wire projections.

mod state;

use std::{
    collections::HashSet,
    net::SocketAddr,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use axum::body::Bytes;

use owlspace_types::connectors::{ComposioToolkit, ComposioToolkitPage, ComposioToolkitQuery};
use reqwest::{Client, Method, StatusCode, header::HeaderValue};
use rmcp::model::{CallToolResult, JsonObject};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::time::{Instant, timeout_at};
use url::Url;

use crate::config::ConfigError;

use super::{
    Error,
    remote_mcp::{
        CALL_TIMEOUT, Catalog, CatalogTool, MAX_CATALOG_BYTES, MAX_RESPONSE, MAX_SCHEMA, MAX_TOOLS,
        REFRESH_TIMEOUT, any_json_text, contains_nul,
    },
};

pub(crate) const BASE: &str = "https://backend.composio.dev/api/v3.1";
// Reserve time for Core admission, settlement and the 60-second client deadline.
const EXECUTION_BUDGET: Duration = Duration::from_secs(50);
const CONNECT: &str = "https://connect.composio.dev";

#[derive(Clone)]
pub(crate) struct Endpoints {
    base: Url,
    connect: url::Origin,
    loopback_http: Option<Client>,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            base: Url::parse(BASE).expect("valid Composio base"),
            connect: Url::parse(CONNECT).expect("valid Composio origin").origin(),
            loopback_http: None,
        }
    }
}

impl Endpoints {
    pub(crate) fn for_loopback_test(address: SocketAddr) -> Result<Self, ConfigError> {
        if !address.ip().is_loopback() || address.port() == 0 {
            return Err(ConfigError::Auth(
                "Composio test API requires a loopback IP and port",
            ));
        }
        // Constructing the URL from a SocketAddr excludes credentials, queries, and fragments.
        let base = Url::parse(&format!("http://{address}/api/v3.1"))
            .map_err(|_| ConfigError::Auth("invalid Composio test API address"))?;
        let client = super::remote_mcp::client_builder()
            .no_proxy()
            .build()
            .map_err(|_| ConfigError::Auth("cannot initialize the Composio test HTTP client"))?;
        Ok(Self {
            connect: base.origin(),
            base,
            loopback_http: Some(client),
        })
    }

    fn route(&self, path: &[&str]) -> Url {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("Composio base is hierarchical")
            .extend(path);
        url
    }

    fn validate_link(&self, candidate: &str) -> Result<Url, Failure> {
        let url = Url::parse(candidate).map_err(|_| Failure::InvalidLink)?;
        if url.host().is_none()
            || url.origin() != self.connect
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(Failure::InvalidLink);
        }
        Ok(url)
    }
}

#[derive(Clone, Copy, Debug, thiserror::Error)]
pub(crate) enum Failure {
    #[error("Composio rejected the request")]
    Http(StatusCode),
    #[error("Composio request failed or timed out")]
    Transport,
    #[error("Composio response is invalid")]
    Invalid,
    #[error("Composio response exceeds its size limit")]
    TooLarge,
    #[error("Composio returned an untrusted Connect Link")]
    InvalidLink,
}

impl Failure {
    fn unauthorized(self) -> bool {
        matches!(
            self,
            Self::Http(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
        )
    }

    const fn message(self) -> &'static str {
        match self {
            Self::Http(_) => "Composio rejected the request",
            Self::Transport => "Composio request failed or timed out",
            Self::Invalid => "Composio response is invalid",
            Self::TooLarge => "Composio response exceeds its size limit",
            Self::InvalidLink => "Composio returned an untrusted Connect Link",
        }
    }
}

impl From<Failure> for Error {
    fn from(failure: Failure) -> Self {
        Self::Provider(failure.message())
    }
}

pub(super) fn valid_toolkit_slug(value: &str) -> bool {
    valid_segment(value) && value.bytes().all(|byte| !byte.is_ascii_uppercase())
}

fn valid_segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

pub(super) fn valid_version(value: &str) -> bool {
    value
        .as_bytes()
        .split_first_chunk::<8>()
        .is_some_and(|(date, suffix)| {
            date.iter().all(u8::is_ascii_digit)
                && matches!(suffix, [b'_', a, b] if a.is_ascii_digit() && b.is_ascii_digit())
        })
}

struct Http<'a> {
    client: &'a Client,
    endpoints: &'a Endpoints,
    key: &'a str,
}

impl Http<'_> {
    fn request_builder(
        &self,
        method: Method,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<reqwest::RequestBuilder, Failure> {
        let mut key = HeaderValue::from_str(self.key).map_err(|_| Failure::Invalid)?;
        key.set_sensitive(true);
        Ok(self
            .client
            .request(method, self.endpoints.route(path))
            .header("x-api-key", key)
            .query(query))
    }

    async fn request(
        &self,
        method: Method,
        path: &[&str],
        query: &[(&str, &str)],
        body: Option<Value>,
        budget: Option<&mut usize>,
    ) -> Result<Value, Failure> {
        let mut request = self
            .request_builder(method, path, query)?
            .timeout(REFRESH_TIMEOUT);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|_| Failure::Transport)?;
        if !response.status().is_success() {
            return Err(Failure::Http(response.status()));
        }
        self.read_response(response, budget).await
    }

    async fn read_response(
        &self,
        mut response: reqwest::Response,
        budget: Option<&mut usize>,
    ) -> Result<Value, Failure> {
        // Key validation and revocation depend only on status; discard the response body.
        let Some(budget) = budget else {
            return Ok(Value::Null);
        };
        let limit = (*budget).min(MAX_RESPONSE);
        if response
            .content_length()
            .is_some_and(|length| length > limit as u64)
        {
            return Err(Failure::TooLarge);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Transport)? {
            if chunk.len() > limit - bytes.len() {
                return Err(Failure::TooLarge);
            }
            *budget -= chunk.len();
            bytes.extend_from_slice(&chunk);
        }
        let value = serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)?;
        if self.key.len() >= 12
            && (std::str::from_utf8(&bytes).is_ok_and(|text| text.contains(self.key))
                || any_json_text(&value, &|text| text.contains(self.key)))
        {
            return Err(Failure::Invalid);
        }
        Ok(value)
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &[&str],
        query: &[(&str, &str)],
        budget: &mut usize,
    ) -> Result<T, Failure> {
        decode(
            self.request(Method::GET, path, query, None, Some(budget))
                .await?,
        )
    }

    async fn toolkit(&self, slug: &str, budget: &mut usize) -> Result<Toolkit, Failure> {
        let toolkit: Toolkit = self.get(&["toolkits", slug], &[], budget).await?;
        if toolkit.slug != slug {
            return Err(Failure::Invalid);
        }
        Ok(toolkit)
    }

    async fn toolkit_page(
        &self,
        input: ComposioToolkitQuery,
    ) -> Result<ComposioToolkitPage, Error> {
        let limit = input.limit.unwrap_or(50);
        if !(1..=1000).contains(&limit)
            || input
                .search
                .as_ref()
                .is_some_and(|text| text.len() > 512 || text.chars().any(char::is_control))
            || input
                .cursor
                .as_ref()
                .is_some_and(|text| text.len() > 2048 || text.chars().any(char::is_control))
        {
            return Err(Error::Invalid("invalid Composio toolkit query"));
        }
        let limit = limit.to_string();
        let mut query = vec![("sort_by", "alphabetically"), ("limit", &limit)];
        if let Some(search) = input.search.as_deref() {
            query.push(("search", search));
        }
        if let Some(cursor) = input.cursor.as_deref() {
            query.push(("cursor", cursor));
        }
        let page: Page<Toolkit> = self
            .get(&["toolkits"], &query, &mut response_budget())
            .await?;
        Ok(ComposioToolkitPage {
            items: page
                .items
                .into_iter()
                .map(Toolkit::summary)
                .collect::<Result<_, _>>()?,
            next_cursor: page.next_cursor,
        })
    }

    async fn managed_auth_config(&self, slug: &str) -> Result<String, Error> {
        let mut budget = MAX_CATALOG_BYTES;
        if let Some(id) = self.matching_auth_config(slug, &mut budget).await? {
            return Ok(id);
        }
        if !self.toolkit(slug, &mut budget).await?.managed_oauth() {
            return Err(Error::Invalid(
                "Composio toolkit does not support managed OAuth 2",
            ));
        }
        let result = self
            .request(
                Method::POST,
                &["auth_configs"],
                &[],
                Some(json!({
                    "toolkit": {"slug": slug}, "auth_config": {"type": "use_composio_managed_auth"}
                })),
                Some(&mut budget),
            )
            .await;
        match result {
            Ok(value) => {
                let created: CreatedAuthConfig = decode(value)?;
                let config = created.auth_config;
                if created.toolkit.slug != slug
                    || !valid_segment(&config.id)
                    || !config.is_composio_managed
                    || config.auth_scheme != "OAUTH2"
                    || config.is_disabled
                    || config.status != "ENABLED"
                {
                    return Err(Failure::Invalid.into());
                }
                Ok(config.id)
            }
            Err(Failure::Http(StatusCode::CONFLICT)) => self
                .matching_auth_config(slug, &mut budget)
                .await?
                .ok_or(Error::Invalid(
                    "Composio did not return the competing managed auth config",
                )),
            Err(failure) => Err(failure.into()),
        }
    }

    async fn matching_auth_config(
        &self,
        slug: &str,
        budget: &mut usize,
    ) -> Result<Option<String>, Error> {
        let mut cursor = None;
        let mut seen = HashSet::new();
        let mut found = None;
        loop {
            let mut query = vec![("toolkit_slug", slug)];
            if let Some(cursor) = cursor.as_deref() {
                query.push(("cursor", cursor));
            }
            let page: Page<AuthConfig> = self.get(&["auth_configs"], &query, budget).await?;
            for config in page.items {
                if config.toolkit.slug == slug
                    && config.status == "ENABLED"
                    && config.is_composio_managed
                    && config.auth_scheme == "OAUTH2"
                {
                    if !valid_segment(&config.id) {
                        return Err(Failure::Invalid.into());
                    }
                    if found.replace(config.id).is_some() {
                        return Err(Error::Invalid(
                            "Composio returned multiple enabled managed OAuth 2 auth configs for this toolkit",
                        ));
                    }
                }
            }
            cursor = next_cursor(page.next_cursor, &mut seen)?;
            if cursor.is_none() {
                return Ok(found);
            }
        }
    }

    async fn verify(&self, toolkit: &str, saved: &Binding) -> Result<bool, Failure> {
        let account: ConnectedAccount = match self
            .get(
                &["connected_accounts", &saved.connected_account_id],
                &[],
                &mut response_budget(),
            )
            .await
        {
            Ok(account) => account,
            Err(Failure::Http(
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND,
            )) => return Ok(false),
            Err(error) => return Err(error),
        };
        Ok(account.id == saved.connected_account_id
            && account.user_id == saved.user_id
            && account.toolkit.slug == toolkit
            && account.auth_config.id == saved.auth_config_id
            && account.status == "ACTIVE"
            && !account.is_disabled
            && !account.auth_config.is_disabled)
    }

    async fn catalog(&self, slug: &str) -> Result<Catalog, Failure> {
        let mut budget = MAX_CATALOG_BYTES;
        let toolkit = self.toolkit(slug, &mut budget).await?;
        let version = toolkit
            .meta
            .version
            .filter(|version| valid_version(version))
            .ok_or(Failure::Invalid)?;
        let version_filter = format!("toolkit_versions[{slug}]");
        let mut tools = Vec::new();
        let mut names = HashSet::new();
        let mut seen = HashSet::new();
        let mut cursor = None;
        loop {
            let mut query = vec![
                ("toolkit_slug", slug),
                (version_filter.as_str(), version.as_str()),
            ];
            if let Some(cursor) = cursor.as_deref() {
                query.push(("cursor", cursor));
            }
            let page: Page<ProviderTool> = self.get(&["tools"], &query, &mut budget).await?;
            if page.items.len() > MAX_TOOLS - tools.len() {
                return Err(Failure::TooLarge);
            }
            for mut tool in page.items {
                if !tool.matches(slug, &version) || !names.insert(tool.slug.clone()) {
                    return Err(Failure::Invalid);
                }
                if tool.input_parameters.is_none() {
                    let detail: ProviderTool = self
                        .get(
                            &["tools", &tool.slug],
                            &[("version", &version)],
                            &mut budget,
                        )
                        .await?;
                    if detail.slug != tool.slug || !detail.matches(slug, &version) {
                        return Err(Failure::Invalid);
                    }
                    tool = detail;
                }
                tools.push(tool.into_catalog_tool()?);
            }
            cursor = next_cursor(page.next_cursor, &mut seen)?;
            if cursor.is_none() {
                break;
            }
        }
        Ok(Catalog {
            instructions: None,
            provider_version: Some(version),
            tools,
        })
    }

    async fn execute(
        &self,
        tool: &str,
        version: &str,
        binding: &Binding,
        arguments: JsonObject,
        deadline: Instant,
    ) -> Execution {
        let deadline = deadline.min(Instant::now() + CALL_TIMEOUT);
        let dispatched = std::sync::Arc::new(AtomicBool::new(false));
        let response = timeout_at(deadline, async {
            let bytes = serde_json::to_vec(&json!({
                "arguments": arguments, "connected_account_id": binding.connected_account_id,
                "user_id": binding.user_id, "version": version,
            }))
            .map_err(|_| Failure::Invalid)?;
            let request = self
                .request_builder(Method::POST, &["tools", "execute", tool], &[])?
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .header(reqwest::header::CONTENT_LENGTH, bytes.len());
            if Instant::now() >= deadline {
                return Err(Failure::Transport);
            }
            // The HTTP transport takes the JSON body only after admitting the request to a connection.
            let sent = dispatched.clone();
            let body = reqwest::Body::wrap_stream(futures_util::stream::once(async move {
                sent.store(true, Ordering::Relaxed);
                Ok::<_, std::io::Error>(Bytes::from(bytes))
            }));
            let response = request
                .body(body)
                .send()
                .await
                .map_err(|_| Failure::Transport)?;
            if response.status() != StatusCode::OK {
                return Err(Failure::Http(response.status()));
            }
            self.read_response(response, Some(&mut response_budget()))
                .await
        })
        .await
        .unwrap_or(Err(Failure::Transport));
        match response {
            Ok(value) => match decode::<ToolResponse>(value) {
                Ok(ToolResponse {
                    successful: true,
                    data,
                }) => Execution::Success(data),
                Ok(_) => Execution::ToolError,
                Err(_) => Execution::Unknown,
            },
            Err(failure) if failure.unauthorized() => Execution::NeedsAuth,
            Err(Failure::TooLarge) => Execution::TooLarge,
            Err(Failure::Http(status)) if status.is_client_error() => Execution::Rejected,
            Err(Failure::Transport) if !dispatched.load(Ordering::Relaxed) => {
                Execution::NotDispatched
            }
            Err(_) => Execution::Unknown,
        }
    }
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T, Failure> {
    serde_json::from_value(value).map_err(|_| Failure::Invalid)
}

// A fresh budget for a single response; paginated operations share one mutable budget.
const fn response_budget() -> usize {
    MAX_RESPONSE
}

fn next_cursor(
    cursor: Option<String>,
    seen: &mut HashSet<String>,
) -> Result<Option<String>, Failure> {
    if let Some(next) = cursor.as_ref()
        && (next.is_empty()
            || next.len() > 2048
            || seen.len() == MAX_TOOLS
            || !seen.insert(next.clone()))
    {
        return Err(Failure::Invalid);
    }
    Ok(cursor)
}

#[derive(Deserialize)]
struct Page<T> {
    items: Vec<T>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
struct Toolkit {
    slug: String,
    name: String,
    #[serde(default)]
    auth_schemes: Vec<String>,
    #[serde(default)]
    composio_managed_auth_schemes: Vec<String>,
    #[serde(default)]
    meta: ToolkitMetadata,
}

#[derive(Default, Deserialize)]
struct ToolkitMetadata {
    logo: Option<String>,
    description: Option<String>,
    version: Option<String>,
}

impl Toolkit {
    fn managed_oauth(&self) -> bool {
        self.composio_managed_auth_schemes
            .iter()
            .any(|scheme| scheme.eq_ignore_ascii_case("OAUTH2"))
    }

    fn summary(self) -> Result<ComposioToolkit, Failure> {
        if !valid_toolkit_slug(&self.slug) {
            return Err(Failure::Invalid);
        }
        let supported = self.managed_oauth();
        Ok(ComposioToolkit {
            slug: self.slug,
            name: self.name,
            description: self.meta.description,
            logo: self.meta.logo.filter(|logo| {
                Url::parse(logo).is_ok_and(|url| {
                    url.scheme() == "https"
                        && url.host().is_some()
                        && url.username().is_empty()
                        && url.password().is_none()
                })
            }),
            auth_schemes: self.auth_schemes,
            composio_managed_oauth_supported: supported,
        })
    }
}

#[derive(Deserialize)]
struct ToolkitRef {
    slug: String,
}

#[derive(Deserialize)]
struct AuthConfig {
    id: String,
    toolkit: ToolkitRef,
    auth_scheme: String,
    status: String,
    is_composio_managed: bool,
}

#[derive(Deserialize)]
struct CreatedAuthConfig {
    toolkit: ToolkitRef,
    auth_config: CreatedAuthConfigFields,
}

#[derive(Deserialize)]
struct CreatedAuthConfigFields {
    id: String,
    auth_scheme: String,
    is_composio_managed: bool,
    #[serde(default)]
    is_disabled: bool,
    #[serde(default = "enabled_auth_config_status")]
    status: String,
}

fn enabled_auth_config_status() -> String {
    "ENABLED".to_owned()
}

#[derive(Deserialize)]
struct AuthConfigRef {
    id: String,
    #[serde(default)]
    is_disabled: bool,
}

#[derive(Deserialize)]
struct Link {
    redirect_url: String,
    connected_account_id: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Binding {
    user_id: String,
    auth_config_id: String,
    connected_account_id: String,
    org_key_revision: i64,
    pub(super) connected: bool,
}

#[derive(Deserialize)]
struct ConnectedAccount {
    id: String,
    user_id: String,
    toolkit: ToolkitRef,
    auth_config: AuthConfigRef,
    status: String,
    is_disabled: bool,
}

#[derive(Deserialize)]
struct ProviderTool {
    slug: String,
    description: Option<String>,
    toolkit: ToolkitRef,
    version: String,
    input_parameters: Option<Value>,
}

impl ProviderTool {
    fn matches(&self, toolkit: &str, version: &str) -> bool {
        valid_segment(&self.slug) && self.toolkit.slug == toolkit && self.version == version
    }

    fn into_catalog_tool(self) -> Result<CatalogTool, Failure> {
        let schema = self.input_parameters.ok_or(Failure::Invalid)?;
        let description = self.description.unwrap_or_default();
        if schema.get("type").and_then(Value::as_str) != Some("object")
            || schema
                .get("properties")
                .is_some_and(|value| !value.is_object())
            || schema.get("required").is_some_and(|value| {
                !value
                    .as_array()
                    .is_some_and(|items| items.iter().all(Value::is_string))
            })
            || contains_nul(&schema)
            || description.contains('\0')
        {
            return Err(Failure::Invalid);
        }
        let size = serde_json::to_vec(&schema)
            .map_err(|_| Failure::Invalid)?
            .len();
        if size > MAX_SCHEMA {
            return Err(Failure::TooLarge);
        }
        Ok(CatalogTool {
            name: self.slug,
            description,
            input_schema: schema,
            annotations: None,
            schema_bytes: i32::try_from(size).map_err(|_| Failure::TooLarge)?,
        })
    }
}

#[derive(Deserialize)]
struct ToolResponse {
    successful: bool,
    data: Option<Value>,
}

pub(super) enum Execution {
    Success(Option<Value>),
    ToolError,
    NeedsAuth,
    TooLarge,
    Rejected,
    NotDispatched,
    Unknown,
}

impl Execution {
    pub(super) const fn outcome(&self) -> &'static str {
        match self {
            Self::Success(_) => "success",
            Self::ToolError => "tool_error",
            Self::NeedsAuth | Self::NotDispatched => "not_executed",
            Self::Rejected => "upstream_error",
            Self::Unknown | Self::TooLarge => "outcome_unknown",
        }
    }

    pub(super) fn result(self) -> Result<CallToolResult, Error> {
        let (code, executed, message) = match self {
            Self::Success(data) => {
                return Ok(CallToolResult::structured(
                    json!({"successful": true, "data": data}),
                ));
            }
            Self::ToolError => (
                "connector_call_failed",
                json!(true),
                "Composio reported a tool failure.",
            ),
            Self::NeedsAuth => return Err(Error::NeedsAuth),
            Self::TooLarge => (
                "response_too_large",
                json!("unknown"),
                "The upstream response exceeds the size limit. Inspect external state before retrying.",
            ),
            Self::Rejected => (
                "connector_call_failed",
                json!(false),
                "Composio rejected the tool request.",
            ),
            Self::NotDispatched => (
                "connector_call_failed",
                json!(false),
                "Composio tool execution could not be dispatched.",
            ),
            Self::Unknown => (
                "outcome_unknown",
                json!("unknown"),
                "The upstream tool may have executed. Inspect external state before retrying.",
            ),
        };
        Ok(CallToolResult::structured_error(
            json!({"status": "error", "code": code, "executed": executed, "message": message}),
        ))
    }
}

pub(crate) use state::Flow;
pub(super) use state::stored;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_endpoints_require_a_loopback_socket() {
        for address in ["0.0.0.0:8080", "192.0.2.1:8080", "127.0.0.1:0"] {
            assert!(Endpoints::for_loopback_test(address.parse().unwrap()).is_err());
        }
    }

    #[test]
    fn production_connect_links_require_the_exact_https_origin() {
        let endpoints = Endpoints::default();
        assert!(
            endpoints
                .validate_link("https://connect.composio.dev/authorize?token=x")
                .is_ok()
        );
        for url in [
            "http://connect.composio.dev/authorize",
            "blob:https://connect.composio.dev/authorize",
            "https://connect.composio.dev:444/authorize",
            "https://connect.composio.dev.example.test/authorize",
            "https://connect.composio.dev@example.test/authorize",
            "https://user@connect.composio.dev/authorize",
        ] {
            assert!(endpoints.validate_link(url).is_err());
        }
    }
}
