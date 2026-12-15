use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorScope {
    Organization,
    Workspace,
    Personal,
}

impl ConnectorScope {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Organization => "organization",
            Self::Workspace => "workspace",
            Self::Personal => "personal",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorFilter {
    #[default]
    All,
    Organization,
    Workspace,
    Personal,
}

impl ConnectorFilter {
    #[must_use]
    pub const fn scope(self) -> Option<ConnectorScope> {
        match self {
            Self::All => None,
            Self::Organization => Some(ConnectorScope::Organization),
            Self::Workspace => Some(ConnectorScope::Workspace),
            Self::Personal => Some(ConnectorScope::Personal),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorAuthKind {
    None,
    Bearer,
    CustomHeaders,
    #[serde(rename = "oauth2")]
    OAuth2,
    #[serde(rename = "composio_oauth")]
    ComposioOAuth,
}

impl ConnectorAuthKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Bearer => "bearer",
            Self::CustomHeaders => "custom_headers",
            Self::OAuth2 => "oauth2",
            Self::ComposioOAuth => "composio_oauth",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorDriverKind {
    #[default]
    RemoteMcp,
    Composio,
}

impl ConnectorDriverKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RemoteMcp => "remote_mcp",
            Self::Composio => "composio",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorStatus {
    Ready,
    Error,
    Disabled,
    NeedsAuth,
}

#[derive(Deserialize, ToSchema)]
pub struct ConnectorCredentials {
    #[schema(write_only)]
    pub bearer: Option<String>,
    #[schema(write_only)]
    pub custom_headers: Option<BTreeMap<String, String>>,
    #[schema(write_only)]
    pub oauth_client: Option<StaticOAuthClient>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TokenEndpointAuthMethod {
    #[default]
    None,
    ClientSecretBasic,
    ClientSecretPost,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct StaticOAuthClient {
    pub issuer: String,
    pub client_id: String,
    #[schema(write_only)]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub token_endpoint_auth_method: TokenEndpointAuthMethod,
    pub scopes: Option<Vec<String>>,
}

#[derive(Deserialize, ToSchema)]
pub struct CreateConnector {
    pub scope: ConnectorScope,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub enabled: Option<bool>,
    #[serde(default)]
    pub refresh: bool,
    #[serde(default)]
    pub driver_kind: ConnectorDriverKind,
    pub endpoint_url: Option<String>,
    pub auth_kind: ConnectorAuthKind,
    pub composio_toolkit_slug: Option<String>,
    pub preset_key: Option<String>,
    #[schema(write_only)]
    pub credentials: Option<ConnectorCredentials>,
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateConnector {
    pub expected_revision: i64,
    pub slug: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub enabled: Option<bool>,
    pub endpoint_url: Option<String>,
    pub auth_kind: Option<ConnectorAuthKind>,
    pub driver_kind: Option<ConnectorDriverKind>,
    pub composio_toolkit_slug: Option<String>,
    #[serde(default, deserialize_with = "nullable_patch")]
    #[schema(value_type = Option<String>)]
    pub preset_key: Option<Option<String>>,
    #[schema(write_only)]
    pub credentials: Option<ConnectorCredentials>,
}

#[expect(
    clippy::option_option,
    reason = "PATCH distinguishes omission, null, and a new preset"
)]
fn nullable_patch<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(d).map(Some)
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the summary exposes independent wire flags, not a state machine"
)]
pub struct ConnectorSummary {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub workspace_id: Option<Uuid>,
    pub scope: ConnectorScope,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub enabled: bool,
    pub driver_kind: ConnectorDriverKind,
    pub composio_toolkit_slug: Option<String>,
    pub endpoint_url: String,
    pub auth_kind: ConnectorAuthKind,
    pub header_names: Vec<String>,
    pub preset_key: Option<String>,
    pub has_secret: bool,
    pub oauth_connected: bool,
    pub oauth_scope: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub oauth_expires_at: Option<OffsetDateTime>,
    pub oauth_has_static_client: bool,
    pub status: ConnectorStatus,
    pub last_error: Option<String>,
    pub configuration_revision: i64,
    pub catalog_revision: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub catalog_refreshed_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub updated_at: OffsetDateTime,
    pub tool_count: i64,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct ConnectorList {
    pub connectors: Vec<ConnectorSummary>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct McpConnectorPage {
    pub items: Vec<McpConnectorSummary>,
    pub total: usize,
    pub next_offset: Option<usize>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct McpConnectorSummary {
    pub scope: ConnectorScope,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub status: ConnectorStatus,
    pub tool_count: i64,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct ConnectorDetail {
    pub connector: ConnectorSummary,
    pub tools: Vec<ConnectorToolSummary>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct ConnectorToolSummary {
    pub tool: String,
    pub description: String,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct DeliveryConnector {
    pub scope: ConnectorScope,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub tool_count: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ConnectorPreset {
    pub key: &'static str,
    pub title: &'static str,
    pub endpoint_url: &'static str,
    pub auth_kind: ConnectorAuthKind,
    pub description: &'static str,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ConnectorOAuthStart {
    pub authorization_url: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub expires_at: OffsetDateTime,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ComposioConfigStatus {
    pub configured: bool,
    pub configuration_revision: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>)]
    pub updated_at: Option<OffsetDateTime>,
}

#[derive(Deserialize, ToSchema)]
pub struct PutComposioConfig {
    #[schema(write_only)]
    pub api_key: String,
    pub expected_revision: Option<i64>,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ComposioToolkitQuery {
    pub search: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u16>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ComposioToolkitPage {
    pub items: Vec<ComposioToolkit>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ComposioToolkit {
    pub slug: String,
    pub name: String,
    pub description: Option<String>,
    pub logo: Option<String>,
    pub auth_schemes: Vec<String>,
    pub composio_managed_oauth_supported: bool,
}
