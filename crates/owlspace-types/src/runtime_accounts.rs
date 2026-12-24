//! Machine-local account slots and bounded runtime usage observations.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(
    Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeAccountProvider {
    Codex,
    Claude,
    Antigravity,
    KimiCode,
    GrokBuild,
    Copilot,
    Qoder,
    Kiro,
    QwenCode,
    Trae,
    #[serde(rename = "opencode")]
    OpenCode,
    MiniMaxCode,
}

impl RuntimeAccountProvider {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Antigravity => "antigravity",
            Self::KimiCode => "kimi_code",
            Self::GrokBuild => "grok_build",
            Self::Copilot => "copilot",
            Self::Qoder => "qoder",
            Self::Kiro => "kiro",
            Self::QwenCode => "qwen_code",
            Self::Trae => "trae",
            Self::OpenCode => "opencode",
            Self::MiniMaxCode => "mini_max_code",
        }
    }

    pub const LOCAL_REGISTRATION: [Self; 7] = [
        Self::Codex,
        Self::KimiCode,
        Self::Claude,
        Self::MiniMaxCode,
        Self::GrokBuild,
        Self::QwenCode,
        Self::OpenCode,
    ];

    #[must_use]
    pub fn supports_local_registration(self) -> bool {
        Self::LOCAL_REGISTRATION.contains(&self)
    }

    #[must_use]
    pub const fn harness(self) -> &'static str {
        match self {
            Self::KimiCode => "kimi-code",
            Self::GrokBuild => "grok-build",
            Self::QwenCode => "qwen-code",
            Self::MiniMaxCode => "minimax-code",
            _ => self.key(),
        }
    }
}

#[test]
fn account_provider_keys_match_wire_names_and_canonical_harnesses() {
    use {RuntimeAccountProvider as Provider, RuntimeLoginProvider as Login};

    for (provider, key, harness) in [
        (Provider::Codex, "codex", "codex"),
        (Provider::Claude, "claude", "claude"),
        (Provider::Antigravity, "antigravity", "antigravity"),
        (Provider::KimiCode, "kimi_code", "kimi-code"),
        (Provider::GrokBuild, "grok_build", "grok-build"),
        (Provider::Copilot, "copilot", "copilot"),
        (Provider::Qoder, "qoder", "qoder"),
        (Provider::Kiro, "kiro", "kiro"),
        (Provider::QwenCode, "qwen_code", "qwen-code"),
        (Provider::Trae, "trae", "trae"),
        (Provider::OpenCode, "opencode", "opencode"),
        (Provider::MiniMaxCode, "mini_max_code", "minimax-code"),
    ] {
        assert_eq!(provider.key(), key);
        assert_eq!(provider.harness(), harness);
        assert_eq!(serde_json::to_value(provider).unwrap(), key);
        let expected_login = match provider {
            Provider::Codex => Some(Login::Codex),
            Provider::KimiCode => Some(Login::KimiCode),
            _ => None,
        };
        assert_eq!(Login::for_account(provider), expected_login, "{key}");
        if let Some(login) = expected_login {
            assert_eq!(login.account(), provider);
            assert_eq!(login.key(), key);
            assert_eq!(login.harness(), harness);
            assert_eq!(serde_json::to_value(login).unwrap(), key);
        }
    }
}

/// Providers with an isolated native device login and identity readback.
#[derive(
    Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeLoginProvider {
    Codex,
    KimiCode,
}

impl RuntimeLoginProvider {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::KimiCode => "kimi_code",
        }
    }

    #[must_use]
    pub const fn for_account(provider: RuntimeAccountProvider) -> Option<Self> {
        match provider {
            RuntimeAccountProvider::Codex => Some(Self::Codex),
            RuntimeAccountProvider::KimiCode => Some(Self::KimiCode),
            _ => None,
        }
    }

    #[must_use]
    pub const fn account(self) -> RuntimeAccountProvider {
        match self {
            Self::Codex => RuntimeAccountProvider::Codex,
            Self::KimiCode => RuntimeAccountProvider::KimiCode,
        }
    }

    #[must_use]
    pub const fn harness(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::KimiCode => "kimi-code",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeUsageStatus {
    Available,
    SignedOut,
    Unavailable,
    Expired,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeQuotaBucket {
    Codex,
    CodexSpark,
    CodexReserve,
    CodexOther,
    CodexAdditional,
    ClaudePlan,
    ClaudeOpus,
    ClaudeSonnet,
    ClaudeApps,
    OpenCodeRolling,
    OpenCodeWeekly,
    OpenCodeMonthly,
    KimiPlan,
    KimiMonthly,
    KimiCode,
    GrokPlan,
    GrokMonthly,
    CopilotPremium,
    CopilotChat,
    CopilotCompletions,
    KiroPlan,
    KiroAddOn,
    QoderPlan,
    QoderAddOn,
    QwenPlan,
    TraePersonalPlan,
    TraeEmployeePlan,
    Gemini,
    ClaudeAndGpt,
    GeminiArgon,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RuntimeQuotaWindow {
    pub bucket: Option<RuntimeQuotaBucket>,
    /// Null when the provider explicitly reports exhausted quota without a measured percentage.
    pub used_percent: Option<f64>,
    pub duration_minutes: Option<u32>,
    /// Provider-reported UTC Unix seconds.
    pub resets_at: Option<i64>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "UPPERCASE")]
pub enum RuntimeCurrency {
    Usd,
    Eur,
    Cny,
    Gbp,
    Jpy,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RuntimeBalance {
    /// A provider-reported decimal amount in the specified currency.
    pub amount: String,
    pub currency: RuntimeCurrency,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RuntimeUsage {
    pub status: RuntimeUsageStatus,
    pub windows: Vec<RuntimeQuotaWindow>,
    pub balance: Option<RuntimeBalance>,
    /// Provider credits, without a currency or implied cash value.
    pub credits: Option<String>,
}

/// Upper bound for transient observations, including up to 32 isolated slots.
pub const MAX_RUNTIME_ACCOUNT_OBSERVATIONS: usize = 48;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeNativeLogin {
    SignedIn,
    SignedOut,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RuntimeAccountObservation {
    pub slot_id: Uuid,
    pub provider: RuntimeAccountProvider,
    /// This slot is isolated and a fresh native process confirmed its login.
    pub selectable: bool,
    /// Current native login evidence for the Machine owner; absent when unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_login: Option<RuntimeNativeLogin>,
    /// Machine-owner alias, entered locally and excluded from the shared Agent view.
    #[serde(default)]
    pub alias: Option<String>,
    /// UTC Unix seconds when the daemon obtained the native result, not a retry time.
    pub observed_at: i64,
    pub usage: RuntimeUsage,
}

/// Account labels identify local slots without copying provider identities.
#[must_use]
pub fn valid_runtime_account_alias(alias: &str) -> bool {
    (1..=32).contains(&alias.len())
        && alias.trim() == alias
        && alias
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && alias
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b" -_".contains(&c))
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RuntimeAccountLink {
    pub workspace_id: Uuid,
    pub agent_id: Uuid,
    pub slot_id: Uuid,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportRuntimeAccounts {
    /// Explicit local registrations, in the order verified on this Machine.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_registrations: Vec<RuntimeAccountRegistration>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unregistered_slots: Vec<Uuid>,
    pub binding_version: i64,
    pub sequence: i64,
    pub device_login_providers: Vec<RuntimeLoginProvider>,
    /// Local profile consent, independent of remote sign-in support.
    pub enabled: bool,
    pub accounts: Vec<RuntimeAccountObservation>,
    pub links: Vec<RuntimeAccountLink>,
    /// Renamed local homes awaiting a durable Core decision, even if their observations failed.
    #[serde(default)]
    pub unconfirmed_slots: Vec<Uuid>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RuntimeAccountRegistration {
    pub slot_id: Uuid,
    pub provider: RuntimeAccountProvider,
}

/// Durable decisions for the requested unconfirmed slot IDs. Omitted IDs are still pending.
#[derive(Debug, Default, Deserialize, Serialize, ToSchema)]
pub struct RuntimeAccountReportReceipt {
    pub confirmed_slots: Vec<Uuid>,
    pub rejected_slots: Vec<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unregistered_slots: Vec<Uuid>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct RuntimeAccountSummary {
    pub provider: RuntimeAccountProvider,
    pub usage: RuntimeUsage,
    /// UTC Unix seconds when the daemon obtained the native result.
    pub observed_at: i64,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct AgentRuntimeUsage {
    /// Returned only to the owner.
    pub share_runtime_usage: Option<bool>,
    pub desired_slot_id: Option<Uuid>,
    /// Only the Machine owner sees the policy and effective slot identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<RuntimeAccountPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_slot_id: Option<Uuid>,
    pub account: Option<RuntimeAccountSummary>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetRuntimeUsageSharing {
    pub share_runtime_usage: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuntimeAccountChoice {
    NativeDefault,
    Managed {
        /// Absent only for a migrated selection whose registration was already missing.
        provider: Option<RuntimeAccountProvider>,
        ordered_slot_ids: Vec<Uuid>,
        selected_slot_id: Option<Uuid>,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub struct RuntimeAccountPolicy {
    pub revision: i64,
    pub choice: RuntimeAccountChoice,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetRuntimeAccountPolicy {
    pub expected_revision: i64,
    pub choice: RuntimeAccountChoice,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct MachineRuntimeAccounts {
    /// Durable registrations, in Machine registration order, independent of observations.
    #[serde(default)]
    pub registered_slots: Vec<RuntimeAccountRegistration>,
    pub device_login_providers: Vec<RuntimeLoginProvider>,
    pub reporting: RuntimeAccountReporting,
    pub accounts: Vec<RuntimeAccountObservation>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeAccountReporting {
    Unreported,
    Disabled,
    Enabled,
    Offline,
    Stale,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeLoginStatus {
    Pending,
    Running,
    Publishing,
    Succeeded,
    Failed,
    Cancelled,
    Expired,
}

/// A fixed first-party page identifier, never an arbitrary URL from a Machine.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeDevicePage {
    Codex,
    KimiChina,
    KimiGlobal,
}

impl RuntimeDevicePage {
    #[must_use]
    pub const fn provider(self) -> RuntimeLoginProvider {
        match self {
            Self::Codex => RuntimeLoginProvider::Codex,
            Self::KimiChina | Self::KimiGlobal => RuntimeLoginProvider::KimiCode,
        }
    }
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StartRuntimeLogin {
    pub provider: RuntimeLoginProvider,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RuntimeDeviceChallenge {
    pub page: RuntimeDevicePage,
    /// Standard provider-issued user code, not the private device or callback code.
    pub user_code: String,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct RuntimeLogin {
    pub provider: RuntimeLoginProvider,
    pub status: RuntimeLoginStatus,
    pub challenge: Option<RuntimeDeviceChallenge>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct RuntimeLoginClaim {
    pub provider: RuntimeLoginProvider,
    pub operation_id: Uuid,
    pub claim_id: Uuid,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum RuntimeLoginUpdate {
    Renew {
        claim_id: Uuid,
    },
    Challenge {
        claim_id: Uuid,
        challenge: RuntimeDeviceChallenge,
    },
    Prepared {
        claim_id: Uuid,
    },
    Failed {
        claim_id: Uuid,
    },
}
