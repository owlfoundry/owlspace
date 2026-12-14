//! Browser contracts for bring-your-own cloud managed Agents.

use crate::fleet::AgentPermission;
use serde::{Deserialize, Deserializer, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CloudProviderKind {
    A13nService,
    AnthropicManaged,
    OpenaiAgents,
}

impl CloudProviderKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::A13nService => "a13n_service",
            Self::AnthropicManaged => "anthropic_managed",
            Self::OpenaiAgents => "openai_agents",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CloudWorkspaceScope {
    AllWorkspaces,
    #[default]
    SelectedWorkspaces,
}

impl CloudWorkspaceScope {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AllWorkspaces => "all_workspaces",
            Self::SelectedWorkspaces => "selected_workspaces",
        }
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CloudConnectionCreate {
    pub provider_kind: CloudProviderKind,
    #[schema(min_length = 1, max_length = 128)]
    pub name: String,
    /// Required for A13N Service, optionally with a mounted path prefix. The other providers use their fixed origin.
    pub base_url: Option<String>,
    pub external_scope_id: Option<String>,
    #[schema(write_only)]
    pub api_key: String,
    #[serde(default)]
    #[schema(max_items = 1024)]
    pub workspace_ids: Vec<Uuid>,
    #[serde(default)]
    pub workspace_scope: CloudWorkspaceScope,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CloudConnectionUpdate {
    pub workspace_scope: Option<CloudWorkspaceScope>,
    #[schema(min_length = 1, max_length = 128)]
    pub name: Option<String>,
    pub base_url: Option<String>,
    /// Omit to preserve the current provider scope; null clears it.
    #[serde(
        default,
        deserialize_with = "nullable_patch",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<String>)]
    pub external_scope_id: Option<Option<String>>,
    /// A different key clears verification and catalog data. Live runs must settle before it can be replaced.
    #[schema(write_only)]
    pub api_key: Option<String>,
}

#[expect(
    clippy::option_option,
    reason = "PATCH distinguishes omission, null, and a new scope"
)]
fn nullable_patch<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(d).map(Some)
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CloudConnection {
    pub workspace_scope: CloudWorkspaceScope,
    pub workspace_ids: Vec<Uuid>,
    pub machine_id: Uuid,
    pub owner_account_id: Uuid,
    pub provider_kind: CloudProviderKind,
    pub name: String,
    pub base_url: String,
    pub external_scope_id: Option<String>,
    pub api_key_configured: bool,
    pub webhook_secret_configured: bool,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub catalog_refreshed_at: Option<String>,
}

/// Only picker metadata is projected; provider credentials and authoring configuration stay upstream.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct CloudCatalogResource {
    pub id: String,
    #[schema(required = true)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct A13nCatalogAgent {
    pub id: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub revisions: Vec<CloudCatalogResource>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct AnthropicCatalogAgent {
    pub id: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub versions: Vec<i64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnthropicEnvironmentKind {
    Cloud,
    SelfHosted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnthropicNetworkingMode {
    Limited,
    Unrestricted,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct AnthropicNetworkingSummary {
    pub mode: AnthropicNetworkingMode,
    pub allowed_hosts: Vec<String>,
    pub allow_package_managers: Option<bool>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct AnthropicPackageSummary {
    pub apt: Vec<String>,
    pub npm: Vec<String>,
    pub pip: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct AnthropicCatalogEnvironment {
    pub id: String,
    pub name: Option<String>,
    pub kind: AnthropicEnvironmentKind,
    pub networking: Option<AnthropicNetworkingSummary>,
    pub packages: Option<AnthropicPackageSummary>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "provider_kind", rename_all = "snake_case")]
pub enum CloudProviderCatalog {
    A13nService {
        agents: Vec<A13nCatalogAgent>,
        environments: Vec<CloudCatalogResource>,
        environment_templates: Vec<CloudCatalogResource>,
        browsers: Vec<CloudCatalogResource>,
        memories: Vec<CloudCatalogResource>,
        connections: Vec<CloudCatalogResource>,
    },
    AnthropicManaged {
        agents: Vec<AnthropicCatalogAgent>,
        environments: Vec<AnthropicCatalogEnvironment>,
        vaults: Vec<CloudCatalogResource>,
    },
    OpenaiAgents {
        agents: Vec<CloudCatalogResource>,
        environment_templates: Vec<CloudCatalogResource>,
        vaults: Vec<CloudCatalogResource>,
    },
}

impl CloudProviderCatalog {
    #[must_use]
    pub const fn provider_kind(&self) -> CloudProviderKind {
        match self {
            Self::A13nService { .. } => CloudProviderKind::A13nService,
            Self::AnthropicManaged { .. } => CloudProviderKind::AnthropicManaged,
            Self::OpenaiAgents { .. } => CloudProviderKind::OpenaiAgents,
        }
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CloudCatalog {
    pub machine_id: Uuid,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub refreshed_at: Option<String>,
    pub catalog: Option<CloudProviderCatalog>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CloudAgentCreate {
    pub machine_id: Uuid,
    /// A caller-generated stable ID. Retrying an existing ID never returns a credential.
    pub agent_id: Uuid,
    #[schema(min_length = 1, max_length = 128)]
    pub name: String,
    pub permissions: Vec<AgentPermission>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CloudAgentIssued {
    pub agent_id: Uuid,
    pub credential: String,
    pub mcp_url: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum A13nEnvironmentSelection {
    AgentDefault,
    ThreadInstance { environment_id: String },
    RunExisting { environment_id: String },
    RunFresh { template_id: String },
    RunNone,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct A13nEnvironmentMount {
    pub name: String,
    pub environment_id: String,
    pub working_directory: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum A13nMemoryAccess {
    Read,
    Write,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct A13nMemoryMount {
    pub name: String,
    pub memory_id: String,
    pub access: A13nMemoryAccess,
    pub recall: Option<bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnthropicMemoryAccess {
    ReadOnly,
    ReadWrite,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum AnthropicSessionResource {
    #[serde(rename = "github_repository")]
    GitHubRepository {
        url: String,
        reference: Option<String>,
        mount_path: Option<String>,
    },
    File {
        file_id: String,
        mount_path: Option<String>,
    },
    MemoryStore {
        memory_store_id: String,
        access: Option<AnthropicMemoryAccess>,
        instructions: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OpenaiContainerSize {
    Small,
    Medium,
    Large,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenaiEnvironmentOverride {
    pub container_size: Option<OpenaiContainerSize>,
    pub desktop_enabled: Option<bool>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum OpenaiEnvironmentSelection {
    Template {
        environment_template_id: String,
        #[serde(rename = "override")]
        settings: Option<OpenaiEnvironmentOverride>,
    },
    SelfHosted {
        workspace_directory: String,
        #[serde(default)]
        capability_directories: Vec<String>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "provider_kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CloudAgentBinding {
    A13nService {
        remote_agent_id: String,
        revision_id: Option<String>,
        environment: A13nEnvironmentSelection,
        #[serde(default)]
        extra_environment_mounts: Vec<A13nEnvironmentMount>,
        #[serde(default)]
        browser_ids: Vec<String>,
        #[serde(default)]
        memory_mounts: Vec<A13nMemoryMount>,
    },
    AnthropicManaged {
        remote_agent_id: String,
        version: Option<i64>,
        environment_id: String,
        #[serde(default)]
        vault_ids: Vec<String>,
        resources: Option<Vec<AnthropicSessionResource>>,
    },
    OpenaiAgents {
        remote_agent_id: String,
        environment: Option<OpenaiEnvironmentSelection>,
        #[serde(default)]
        vault_ids: Vec<String>,
    },
}

impl CloudAgentBinding {
    #[must_use]
    pub const fn provider_kind(&self) -> CloudProviderKind {
        match self {
            Self::A13nService { .. } => CloudProviderKind::A13nService,
            Self::AnthropicManaged { .. } => CloudProviderKind::AnthropicManaged,
            Self::OpenaiAgents { .. } => CloudProviderKind::OpenaiAgents,
        }
    }
}

const fn default_auto_approve() -> bool {
    true
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CloudBindingPut {
    pub binding: CloudAgentBinding,
    #[serde(default = "default_auto_approve")]
    #[schema(default = true)]
    pub auto_approve: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CloudBinding {
    pub agent_id: Uuid,
    pub machine_id: Uuid,
    pub provider_kind: CloudProviderKind,
    pub binding: Option<CloudAgentBinding>,
    pub binding_revision: Option<i64>,
    pub auto_approve: bool,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub verified_at: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CloudWebhookSecretPut {
    /// Omit to generate a new Standard Webhooks signing secret.
    #[schema(write_only)]
    pub webhook_secret: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CloudWebhookConfig {
    pub webhook_url: String,
    pub secret_configured: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct CloudWebhookSecretIssued {
    pub webhook_url: String,
    pub secret_configured: bool,
    pub webhook_secret: String,
}
