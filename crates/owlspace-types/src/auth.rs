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
pub struct PasswordConfirmation {
    #[schema(write_only)]
    pub password: String,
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

#[derive(Serialize, Deserialize, ToSchema)]
pub struct BrowserCsrf {
    pub csrf_token: String,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct BrowserSession {
    pub account_id: Uuid,
    pub csrf_token: String,
    pub must_change_password: bool,
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct OwlAuthLogin {
    pub hosted_url: String,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PatSurface {
    #[default]
    McpOnly,
    All,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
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
