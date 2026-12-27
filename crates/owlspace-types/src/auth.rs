//! Human authentication and delegated credential wire contracts.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordLogin {
    pub email: String,
    #[schema(write_only)]
    pub password: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LocalRegistration {
    pub email: String,
    pub display_name: String,
    #[schema(write_only)]
    pub password: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LocalSetup {
    pub email: String,
    pub display_name: String,
    #[schema(write_only)]
    pub password: String,
    /// Defaults to OwlSpace when omitted or blank.
    pub organization_name: Option<String>,
    /// Defaults to the Organization name when omitted or blank.
    pub workspace_name: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct InviteRegistration {
    pub registration: LocalRegistration,
    #[schema(write_only)]
    pub token: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct InviteAcceptance {
    #[schema(write_only)]
    pub token: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordChange {
    #[schema(write_only)]
    pub current_password: String,
    #[schema(write_only)]
    pub new_password: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordResetCompletion {
    #[schema(write_only)]
    pub token: String,
    #[schema(write_only)]
    pub new_password: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct PasswordResetIssued {
    pub reset_path: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct HumanAccount {
    pub account_id: Uuid,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    Active,
    Disabled,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AccountSummary {
    #[schema(required = true)]
    pub avatar_url: Option<String>,
    pub account_id: Uuid,
    pub display_name: String,
    pub role: crate::administration::OrgRole,
    pub status: AccountStatus,
    pub revision: i64,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AccountPage {
    pub items: Vec<AccountSummary>,
    pub next_cursor: Option<Uuid>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountChangeRequest {
    pub expected_revision: i64,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct BrowserSession {
    pub account_id: Uuid,
    pub csrf_token: String,
    pub must_change_password: bool,
}

#[derive(Default, Serialize, Deserialize, ToSchema)]
pub struct OwlAuthLoginRequest {
    pub return_to: Option<String>,
    #[schema(min_length = 1, max_length = 64, pattern = "^[A-Za-z0-9._-]+$")]
    pub provider_key: Option<String>,
    #[schema(min_length = 2, max_length = 35, pattern = "^[A-Za-z0-9-]+$")]
    pub ui_locale: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OwlAuthLogin {
    pub hosted_url: String,
}

#[derive(Clone, Serialize, Deserialize, ToSchema)]
pub struct OwlAuthPublicConfig {
    pub providers: Vec<OwlAuthPublicProvider>,
    pub email_proof_modes: Vec<OwlAuthEmailProofMode>,
}

#[derive(Clone, Serialize, Deserialize, ToSchema)]
pub struct OwlAuthPublicProvider {
    pub key: String,
    pub display_name: String,
    pub kind: OwlAuthProviderKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand: Option<String>,
}

#[derive(Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OwlAuthProviderKind {
    Github,
    Feishu,
    Oidc,
}

#[derive(Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OwlAuthEmailProofMode {
    Otp,
    MagicLink,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PatSurface {
    #[default]
    McpOnly,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PatScope {
    Read,
    /// Includes reads; use `read` to delegate only reads.
    Write,
}

#[derive(Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PatWorkspace {
    pub workspace_id: Uuid,
    pub scope: PatScope,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PatRequest {
    pub organization_id: Uuid,
    #[schema(min_items = 1, max_items = 100)]
    pub workspaces: Vec<PatWorkspace>,
    #[schema(min_length = 1, max_length = 100)]
    pub label: String,
    #[serde(default)]
    #[schema(default = "mcp_only")]
    pub surface: PatSurface,
    #[schema(format = DateTime)]
    pub expires_at: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct PatMetadata {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub workspaces: Vec<PatWorkspace>,
    pub label: String,
    pub surface: PatSurface,
    #[schema(format = DateTime)]
    pub expires_at: Option<String>,
    pub setup_id: Option<Uuid>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct IssuedPat {
    pub pat: PatMetadata,
    pub token: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct ExchangeCodeMetadata {
    pub setup_id: Uuid,
    pub organization_id: Uuid,
    pub workspaces: Vec<PatWorkspace>,
    pub label: String,
    pub surface: PatSurface,
    #[schema(format = DateTime)]
    pub expires_at: String,
    #[schema(format = DateTime)]
    pub pat_expires_at: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct IssuedExchangeCode {
    pub exchange: ExchangeCodeMetadata,
    pub code: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct PatCredentials {
    pub pats: Vec<PatMetadata>,
    pub pending_codes: Vec<ExchangeCodeMetadata>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PatExchange {
    #[schema(write_only)]
    pub code: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct AuthFailure {
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metric: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manage_url: Option<String>,
}

impl AuthFailure {
    #[must_use]
    pub fn new(code: impl Into<String>, message: Option<String>) -> Self {
        Self {
            code: code.into(),
            message,
            scope: None,
            metric: None,
            limit: None,
            current: None,
            manage_url: None,
        }
    }
}

/// Details common to quota rejections on every transport.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct QuotaExceeded {
    pub scope: String,
    pub metric: String,
    pub limit: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manage_url: Option<String>,
}

impl From<QuotaExceeded> for AuthFailure {
    fn from(quota: QuotaExceeded) -> Self {
        Self {
            scope: Some(quota.scope),
            metric: Some(quota.metric),
            limit: Some(quota.limit),
            current: quota.current,
            manage_url: quota.manage_url,
            ..Self::new("quota_exceeded", None)
        }
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OwlAuthProjection {
    pub display_name: Option<String>,
    pub verified_email: Option<String>,
    pub picture_url: Option<String>,
    pub locale: Option<String>,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "event_type")]
pub enum OwlAuthWebhook {
    #[serde(rename = "webhook.test")]
    Test {
        event_id: Uuid,
        application_id: Uuid,
    },
    #[serde(rename = "user.projection.created")]
    Created(OwlAuthProjectionEvent),
    #[serde(rename = "user.projection.updated")]
    Updated(OwlAuthProjectionEvent),
    #[serde(rename = "user.projection.disabled")]
    Disabled(OwlAuthProjectionEvent),
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OwlAuthProjectionEvent {
    pub event_id: Uuid,
    pub project_id: String,
    pub application_id: String,
    pub user_id: Uuid,
    pub user_revision: i64,
    pub projection_revision: i64,
    pub projection_schema: u32,
    pub occurred_at: String,
    pub projection: OwlAuthProjection,
}

/// Standard authorization parameters accepted by OwlSpace's OAuth consent API.
#[derive(Clone, Serialize, Deserialize, ToSchema)]
pub struct OAuthAuthorizationQuery {
    pub client_id: String,
    pub redirect_uri: String,
    pub response_type: Option<String>,
    pub code_challenge: Option<String>,
    pub code_challenge_method: Option<String>,
    pub resource: Option<String>,
    pub scope: Option<String>,
    pub state: Option<String>,
}

#[derive(Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OAuthRegistrationMethod {
    Cimd,
    Dcr,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OAuthConsentClient {
    pub client_id: String,
    pub registration_method: OAuthRegistrationMethod,
    pub client_name: String,
    /// The CIMD client's hostname, or the selected redirect hostname for DCR.
    pub identity_host: String,
    pub redirect_uri: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OAuthEligibleWorkspace {
    pub workspace_id: Uuid,
    pub workspace_name: String,
    pub scopes: Vec<PatScope>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OAuthEligibleOrganization {
    pub organization_id: Uuid,
    pub organization_name: String,
    pub workspaces: Vec<OAuthEligibleWorkspace>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OAuthConsentResponse {
    pub client: OAuthConsentClient,
    pub organizations: Vec<OAuthEligibleOrganization>,
    pub request_token: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "decision", rename_all = "snake_case", deny_unknown_fields)]
pub enum OAuthConsentDecision {
    Approve {
        request_token: String,
        organization_id: Uuid,
        #[schema(min_items = 1, max_items = 100)]
        workspaces: Vec<PatWorkspace>,
    },
    Deny {
        request_token: String,
    },
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OAuthConsentRedirect {
    pub redirect_url: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OAuthGrantMetadata {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub client_id: String,
    pub registration_method: OAuthRegistrationMethod,
    pub client_name: String,
    pub resource: String,
    #[schema(format = DateTime)]
    pub created_at: String,
    #[schema(format = DateTime)]
    pub expires_at: String,
    pub workspaces: Vec<PatWorkspace>,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OAuthProtocolFailure {
    pub error: String,
}
