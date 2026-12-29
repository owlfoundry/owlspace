//! Organization Machine transport and Workspace Agent contracts.

use std::collections::BTreeMap;

use crate::cloud_agents::{CloudProviderKind, CloudWorkspaceScope};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// Maximum number of Unicode characters in an instruction layer.
pub const MAX_INSTRUCTION_CHARS: usize = 32_000;

/// Maximum UTF-8 byte length of a Machine project path.
pub const MAX_PROJECT_PATH_BYTES: usize = 2048;
pub const MAX_PROJECT_DIRECTORIES: usize = 2048;
/// JSON request-body limit for a complete Machine directory report.
pub const MAX_PROJECT_REPORT_BYTES: usize = 10 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MachineKind {
    LocalDaemon,
    ManagedService,
}

/// Who owns a fleet principal and how Core admits its execution.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OwnershipMode {
    OwnerBound,
    WorkspaceShared,
}

impl OwnershipMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OwnerBound => "owner_bound",
            Self::WorkspaceShared => "workspace_shared",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryPurpose {
    Work,
    Attention,
    Automation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentPermission {
    Read,
    Write,
    AutomationWrite,
    Dispatch,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentPresence {
    Online,
    Busy,
    Offline,
    Unknown,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EnrollmentRequest {
    pub kind: MachineKind,
    #[serde(default)]
    #[schema(max_items = 1024)]
    pub workspace_ids: Vec<Uuid>,
    pub recovery_machine_id: Option<Uuid>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct EnrollmentIssued {
    pub code: String,
    pub setup_id: Uuid,
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: String,
}

/// Status of a local enrollment issued to the signed-in account.
#[derive(Serialize, Deserialize, ToSchema)]
pub struct EnrollmentReceipt {
    pub setup_id: Uuid,
    #[schema(format = DateTime)]
    pub expires_at: String,
    #[schema(required = true)]
    pub redeemed_machine_id: Option<Uuid>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EnrollmentInspection {
    #[schema(write_only)]
    pub code: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct EnrollmentApproval {
    pub organization_id: Uuid,
    pub kind: MachineKind,
    pub workspace_ids: Vec<Uuid>,
    pub recovery_machine_id: Option<Uuid>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EnrollmentRedemption {
    #[schema(write_only)]
    pub code: String,
    pub organization_id: Uuid,
    pub machine_id: Uuid,
    pub installation_id: Uuid,
    #[schema(min_length = 1, max_length = 128)]
    pub name: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct MachineCredentialIssued {
    pub organization_id: Uuid,
    pub machine_id: Uuid,
    pub credential: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct MachineRegistration {
    pub organization_id: Uuid,
    pub machine_id: Uuid,
    pub name: String,
    pub kind: MachineKind,
    /// Whether the Machine belongs to the current account.
    pub owned_by_me: bool,
    /// Active attachments visible to this caller.
    pub workspace_ids: Vec<Uuid>,
    pub credential_active: bool,
    pub observed_runtime_capabilities: Option<ObservedMachineRuntimeCapabilities>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DefaultAgentSelection {
    pub default_agent_id: Option<Uuid>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentRegistrationRequest {
    /// A caller-generated stable ID. An already registered ID never issues a secret on retry.
    pub agent_id: Uuid,
    #[schema(min_length = 1, max_length = 128)]
    pub name: String,
    pub permissions: Vec<AgentPermission>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AgentCredentialIssued {
    pub agent_id: Uuid,
    pub credential: String,
}

/// Built-in harnesses that own a structured process and can be approved remotely.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum AutoConnectHarness {
    Claude,
    Codex,
    A13nHarnessUi,
    Antigravity,
    Opencode,
    Gemini,
    Cursor,
    Pi,
    QwenCode,
    KimiCode,
    Codebuddy,
    Qwenpaw,
    Trae,
    Qoder,
    MinimaxCode,
    DeepseekHarness,
    GrokBuild,
    Copilot,
    Kiro,
}

impl AutoConnectHarness {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::A13nHarnessUi => "a13n-harness-ui",
            Self::Antigravity => "antigravity",
            Self::Opencode => "opencode",
            Self::Gemini => "gemini",
            Self::Cursor => "cursor",
            Self::Pi => "pi",
            Self::QwenCode => "qwen-code",
            Self::KimiCode => "kimi-code",
            Self::Codebuddy => "codebuddy",
            Self::Qwenpaw => "qwenpaw",
            Self::Trae => "trae",
            Self::Qoder => "qoder",
            Self::MinimaxCode => "minimax-code",
            Self::DeepseekHarness => "deepseek-harness",
            Self::GrokBuild => "grok-build",
            Self::Copilot => "copilot",
            Self::Kiro => "kiro",
        }
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentAutoConnect {
    /// A stable Agent registration. Reauthorization retains the existing name and permissions.
    pub agent: AgentRegistrationRequest,
    pub harness: AutoConnectHarness,
    /// A fresh UUID for one issuance intent. Reuse after an uncertain response.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent_id: Option<Uuid>,
    /// Replace the latest expired issuance without changing the Agent settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renewal_of: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_project_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_config: Option<AgentRuntimeConfig>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AgentAutoConnectIssued {
    pub agent_id: Uuid,
    pub request_id: Uuid,
    #[schema(format = DateTime)]
    pub expires_at: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentConnectClaim {
    pub request_id: Uuid,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AgentConnectCodeIssued {
    pub agent_id: Uuid,
    pub code: String,
    #[schema(format = DateTime)]
    pub expires_at: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentConnectExchange {
    pub code: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent credential, owner, automation, DM and response facts"
)]
pub struct AgentRegistration {
    pub agent_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_project_id: Option<Uuid>,
    pub name: String,
    pub delivery_purposes: Vec<DeliveryPurpose>,
    pub presence: AgentPresence,
    pub credential_active: bool,
    /// Whether the caller can target this Agent for automation, independent of presence.
    #[serde(default)]
    #[schema(required = true)]
    pub dispatch_eligible: bool,
    /// Whether the current Browser caller can open a new DM with this Agent at this snapshot.
    /// Existing conversation access and posting use the Channel's own authority.
    #[serde(default)]
    #[schema(required = true)]
    pub dm_eligible: bool,
    /// Caller dispatch and Agent attention/read/write eligibility before Channel-specific checks.
    #[serde(default)]
    #[schema(required = true)]
    pub response_eligible: bool,
    pub owner_can_write: bool,
    pub desired_runtime_config: Option<AgentRuntimeConfig>,
    pub observed_runtime_state: Option<ObservedAgentRuntimeState>,
}

/// Browser fleet list entry for a visible attached Machine, including empty Machines.
#[derive(Serialize, Deserialize, ToSchema)]
pub struct WorkspaceMachineAgents {
    pub machine: MachineRegistration,
    pub agents: Vec<AgentRegistration>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct WorkspaceMachine {
    pub provider_kind: Option<CloudProviderKind>,
    pub workspace_scope: Option<CloudWorkspaceScope>,
    pub machine_id: Uuid,
    pub name: String,
    pub kind: MachineKind,
    pub default_agent_id: Option<Uuid>,
    pub agents: Vec<AgentRegistration>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Instructions {
    /// Up to 32,000 Unicode characters.
    #[schema(max_length = 32000)]
    pub instructions: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeConfigSource {
    LocalOverride,
    RemoteDesired,
    AutoDetected,
}

/// Path-free adapter settings. Omitted fields defer to the next configuration source.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentRuntimeConfig {
    #[schema(min_length = 1, max_length = 64)]
    pub harness: Option<String>,
    #[schema(min_length = 1, max_length = 64)]
    pub channel: Option<String>,
    #[schema(min_length = 1, max_length = 128)]
    pub model: Option<String>,
    #[schema(min_length = 1, max_length = 32)]
    pub reasoning_effort: Option<String>,
    #[schema(minimum = 1, maximum = 256)]
    pub max_concurrent_turns: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_directory_mode: Option<WorkspaceDirectoryMode>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub acp_config_options: BTreeMap<String, String>,
}

/// Shape validation for extra ACP settings; authorization and harness policy are separate.
#[must_use]
pub fn valid_acp_config_options(options: &BTreeMap<String, String>) -> bool {
    options.len() <= 16
        && options.iter().all(|(id, value)| {
            !matches!(id.as_str(), "model" | "thought_level" | "reasoning_effort")
                && acp_option_token(id, 64)
                && acp_option_token(value, 128)
        })
}

fn acp_option_token(value: &str, max: usize) -> bool {
    value.len() <= max
        && value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'+'))
}

/// An ACP choice that can be offered without transmitting opaque protocol metadata.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOptionChoice {
    pub value: String,
    pub name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RuntimeConfigOption {
    pub id: String,
    pub name: String,
    pub category: Option<String>,
    pub current_value: Option<String>,
    pub options: Vec<RuntimeOptionChoice>,
}

/// Strip local paths, opaque metadata and unbounded values at both transport boundaries.
#[must_use]
pub fn valid_runtime_option_catalog(options: &[RuntimeConfigOption]) -> bool {
    let label = |value: &str| {
        !value.trim().is_empty()
            && value.len() <= 128
            && !value
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '~'))
    };
    let token = |value: &str| {
        let mut id = value.to_owned();
        normalize_runtime_model_id(&mut id) && id == value
    };
    options.len() <= 18
        && options.iter().enumerate().all(|(index, option)| {
            acp_option_token(&option.id, 64)
                && label(&option.name)
                && option
                    .category
                    .as_deref()
                    .is_none_or(|category| acp_option_token(category, 64))
                && option.current_value.as_deref().is_none_or(token)
                && option.options.len() <= 64
                && options[..index]
                    .iter()
                    .all(|previous| previous.id != option.id)
                && option.options.iter().enumerate().all(|(index, choice)| {
                    token(&choice.value)
                        && label(&choice.name)
                        && option.options[..index]
                            .iter()
                            .all(|previous| previous.value != choice.value)
                })
        })
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceDirectoryMode {
    #[default]
    Direct,
    Isolated,
}

/// Whether the native protocol can attach real project roots to a separate cwd.
#[must_use]
pub fn supports_isolated_runtime(harness: &str, channel: Option<&str>) -> bool {
    match harness {
        "a13n-harness-ui" | "antigravity" | "codex" | "opencode" => true,
        "claude" => channel.is_none_or(|channel| channel == "headless-stream"),
        _ => false,
    }
}

/// Trim a portable native model ID (`model` or `provider/model`) in place.
/// Returns false without changing an invalid value.
pub fn normalize_runtime_model_id(value: &mut String) -> bool {
    let valid_segment = |segment: &str| {
        segment
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
            && segment.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'+')
            })
    };
    let trimmed = value.trim();
    if value.chars().any(char::is_control)
        || trimmed.len() > 128
        || !trimmed.split_once('/').map_or_else(
            || valid_segment(trimmed),
            |(provider, model)| valid_segment(provider) && valid_segment(model),
        )
    {
        return false;
    }
    if value.len() != trimmed.len() {
        *value = trimmed.to_owned();
    }
    true
}

#[test]
fn runtime_model_ids_are_bounded_and_path_free() {
    let max = format!("p/{}", "m".repeat(126));
    for (input, expected) in [
        ("gpt-6.2+preview", "gpt-6.2+preview"),
        (" opencode-go/fixture ", "opencode-go/fixture"),
        ("kimi-code/kimi_k2.6", "kimi-code/kimi_k2.6"),
        (&max, &max),
    ] {
        let mut value = input.to_owned();
        assert!(normalize_runtime_model_id(&mut value), "{input:?}");
        assert_eq!(value, expected);
    }
    let over = format!("{max}x");
    for input in [
        "",
        "   ",
        "/model",
        "provider/",
        "provider//model",
        "provider/model/extra",
        "../model",
        "provider/..",
        "./model",
        "provider/.model",
        "provider/_model",
        "provider/ model",
        "provider/模",
        "C:\\model",
        "mi\n",
        &over,
    ] {
        let mut value = input.to_owned();
        assert!(!normalize_runtime_model_id(&mut value), "{input:?}");
        assert_eq!(value, input);
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DetectedHarness {
    #[schema(min_length = 1, max_length = 64)]
    pub harness: String,
    #[schema(max_items = 64)]
    pub available_channels: Vec<String>,
    #[schema(min_length = 1, max_length = 128)]
    pub version: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ObservedMachineRuntimeCapabilities {
    #[schema(max_items = 1024)]
    pub harnesses: Vec<DetectedHarness>,
    #[schema(value_type = String, format = DateTime)]
    pub reported_at: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ObservedAgentRuntimeState {
    pub effective: AgentRuntimeConfig,
    pub config_source: RuntimeConfigSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_options: Option<Vec<RuntimeConfigOption>>,
    #[schema(value_type = String, format = DateTime)]
    pub reported_at: String,
}

/// Null or an empty configuration clears the desired override.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
pub struct SetAgentRuntimeConfig(pub Option<AgentRuntimeConfig>);

/// Optional fencing header for Machine runtime-state reports.
pub const RUNTIME_STATE_BINDING_VERSION: &str = "x-owlspace-binding-version";

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportRuntimeState {
    #[schema(max_items = 1024)]
    pub harnesses: Vec<DetectedHarness>,
    #[schema(max_items = 2048)]
    pub agents: Vec<ReportAgentRuntimeState>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportAgentRuntimeState {
    pub workspace_id: Uuid,
    pub agent_id: Uuid,
    pub effective: AgentRuntimeConfig,
    pub config_source: RuntimeConfigSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_options: Option<Vec<RuntimeConfigOption>>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectDirectory {
    #[schema(min_length = 1, max_length = 128)]
    pub name: String,
    /// An exact OS-local path of at most 2,048 UTF-8 bytes.
    #[schema(min_length = 1, max_length = 2048)]
    pub path: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectDirectories {
    #[schema(max_items = 2048)]
    pub directories: Vec<ProjectDirectory>,
}

/// Maximum number of harness suggestions in one directory inventory.
pub const MAX_PROJECT_SUGGESTIONS: usize = MAX_PROJECT_DIRECTORIES;
/// Maximum number of ordered roots in a suggested project.
pub const MAX_PROJECT_SUGGESTION_ROOTS: usize = 64;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectDirectoriesV2 {
    #[schema(max_items = 2048)]
    pub directories: Vec<ProjectDirectory>,
    #[schema(max_items = 2048)]
    pub suggestions: Vec<ProjectSuggestion>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectSuggestion {
    #[schema(min_length = 1, max_length = 128)]
    pub harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(min_length = 1, max_length = 128)]
    pub name: Option<String>,
    /// Zero-based indices into the enclosing directory array. The first root is Primary.
    #[schema(min_items = 1, max_items = 64)]
    pub roots: Vec<usize>,
}

mod projects;
pub use projects::*;

#[derive(Serialize, Deserialize, ToSchema)]
pub struct MachineProjectDirectories {
    pub directories: Vec<ProjectDirectory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestions: Option<Vec<ProjectSuggestion>>,
    pub mappings: Vec<MachineProjectMapping>,
    pub projects: Vec<MachineProjectStatus>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct MachineProjectMapping {
    pub project_id: Uuid,
    pub root_id: Uuid,
    pub path: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct WorkspaceProjects {
    pub projects: Vec<WorkspaceProject>,
    pub default_project_id: Option<Uuid>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceProjectName {
    #[schema(min_length = 1, max_length = 128)]
    pub name: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct WorkspaceProject {
    pub project_id: Uuid,
    pub name: String,
    pub revision: i64,
    pub primary_root_id: Uuid,
    pub roots: Vec<ProjectRoot>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DefaultProjectSelection {
    pub default_project_id: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetAgentDefaultProject {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[schema(required = true)]
    pub expected_default_project_id: Option<Uuid>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[schema(required = true)]
    pub default_project_id: Option<Uuid>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectRootMappings {
    pub roots: Vec<ProjectRootMapping>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectRootMapping {
    pub root_id: Uuid,
    /// A reported path of at most 2,048 UTF-8 bytes. Null removes the mapping.
    #[schema(max_length = 2048)]
    pub path: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct MachineBinding {
    pub workspace_id: Uuid,
    pub workspace_name: String,
    pub default_agent_id: Option<Uuid>,
    pub default_project_id: Option<Uuid>,
    pub projects: Vec<BoundProject>,
    #[serde(default)]
    pub agents: Vec<MachineBindingAgent>,
}

/// The stable runtime shape read by v0.14 Machine daemons.
#[derive(Clone, Debug, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MachineBindingRuntimeConfig {
    #[schema(min_length = 1, max_length = 64)]
    pub harness: Option<String>,
    #[schema(min_length = 1, max_length = 64)]
    pub channel: Option<String>,
    #[schema(min_length = 1, max_length = 128)]
    pub model: Option<String>,
    #[schema(min_length = 1, max_length = 32)]
    pub reasoning_effort: Option<String>,
    #[schema(minimum = 1, maximum = 256)]
    pub max_concurrent_turns: Option<u32>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct MachineBindingAgent {
    pub agent_id: Uuid,
    pub name: String,
    pub desired_runtime_config: Option<MachineBindingRuntimeConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desired_workspace_directory_mode: Option<WorkspaceDirectoryMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desired_acp_config_options: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_connect_request_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(format = DateTime)]
    pub auto_connect_expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_connect_harness: Option<AutoConnectHarness>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desired_runtime_account: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_account_policy_revision: Option<i64>,
    #[serde(default)]
    pub runtime_account_generation: i64,
    /// The Agent has an active credential. Its account policy separately fences usage links.
    #[serde(default)]
    pub runtime_account_eligible: bool,
}

impl MachineBindingAgent {
    #[must_use]
    pub fn runtime_config(&self) -> Option<AgentRuntimeConfig> {
        if self.desired_runtime_config.is_none()
            && self.desired_workspace_directory_mode.is_none()
            && self.desired_acp_config_options.is_none()
        {
            return None;
        }
        let base = self.desired_runtime_config.clone().unwrap_or_default();
        Some(AgentRuntimeConfig {
            harness: base.harness,
            channel: base.channel,
            model: base.model,
            reasoning_effort: base.reasoning_effort,
            max_concurrent_turns: base.max_concurrent_turns,
            workspace_directory_mode: self.desired_workspace_directory_mode,
            acp_config_options: self.desired_acp_config_options.clone().unwrap_or_default(),
        })
    }
}

/// Built-in protocols with an explicit, non-session-creating options call.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RuntimeCatalogHarness {
    A13nHarnessUi,
    Codex,
}

impl RuntimeCatalogHarness {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::A13nHarnessUi => "a13n-harness-ui",
            Self::Codex => "codex",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "a13n-harness-ui" => Some(Self::A13nHarnessUi),
            "codex" => Some(Self::Codex),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOptionCatalogRequest {
    pub request_id: Uuid,
    pub harness: RuntimeCatalogHarness,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RuntimeOptionCatalog {
    NotRequested,
    Pending,
    Busy,
    Unavailable,
    Ready { options: Vec<RuntimeConfigOption> },
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportRuntimeOptionCatalog {
    pub request_id: Uuid,
    pub options: Option<Vec<RuntimeConfigOption>>,
}

/// Fixed-size summary used to fence a complete paginated binding read.
#[derive(Serialize, Deserialize, ToSchema)]
pub struct MachineBindingManifest {
    pub organization_id: Uuid,
    pub machine_id: Uuid,
    pub binding_version: i64,
    pub workspace_count: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_option_catalog_request: Option<RuntimeOptionCatalogRequest>,
}

#[derive(Serialize, Deserialize, ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MachineBindingPageQuery {
    pub binding_version: i64,
    /// Omit for the first page; pass back the prior page's opaque cursor verbatim.
    pub cursor: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct MachineBindingPage {
    pub binding_version: i64,
    pub entries: Vec<MachineBindingEntry>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MachineBindingEntry {
    Workspace {
        workspace_id: Uuid,
        name: String,
        default_agent_id: Option<Uuid>,
        default_project_id: Option<Uuid>,
    },
    Agent {
        workspace_id: Uuid,
        agent: MachineBindingAgent,
    },
    ProjectRoot {
        workspace_id: Uuid,
        project_id: Uuid,
        primary_root_id: Uuid,
        position: i16,
        root: ProjectRoot,
        path: Option<String>,
    },
}

/// An assembled snapshot local to the consumer; it is not an endpoint response.
#[derive(Serialize, Deserialize)]
pub struct MachineBindingSnapshot {
    pub organization_id: Uuid,
    pub machine_id: Uuid,
    pub binding_version: i64,
    pub bindings: Vec<MachineBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_option_catalog_request: Option<RuntimeOptionCatalogRequest>,
}
