use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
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
}

impl ConnectorAuthKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Bearer => "bearer",
            Self::CustomHeaders => "custom_headers",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorDriverKind {
    RemoteMcp,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorStatus {
    Ready,
    Error,
    Disabled,
}

#[derive(Deserialize, ToSchema)]
pub struct ConnectorCredentials {
    #[schema(write_only)]
    pub bearer: Option<String>,
    #[schema(write_only)]
    pub custom_headers: Option<BTreeMap<String, String>>,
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
    pub endpoint_url: String,
    pub auth_kind: ConnectorAuthKind,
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
    #[schema(write_only)]
    pub credentials: Option<ConnectorCredentials>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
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
    pub endpoint_url: String,
    pub auth_kind: ConnectorAuthKind,
    pub header_names: Vec<String>,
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
