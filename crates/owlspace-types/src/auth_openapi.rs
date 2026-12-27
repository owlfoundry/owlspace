use utoipa::{
    Modify,
    openapi::security::{ApiKey, ApiKeyValue, SecurityScheme},
};

use crate::administration::SessionContext;
use crate::auth::{
    AccountChangeRequest, AccountPage, AccountStatus, AuthFailure, BrowserSession, HumanAccount,
    InviteAcceptance, InviteRegistration, IssuedExchangeCode, IssuedPat, LocalRegistration,
    LocalSetup, OAuthConsentDecision, OAuthConsentRedirect, OAuthConsentResponse,
    OAuthGrantMetadata, OAuthProtocolFailure, OwlAuthLogin, OwlAuthLoginRequest,
    OwlAuthPublicConfig, OwlAuthWebhook, PasswordChange, PasswordLogin, PasswordResetCompletion,
    PasswordResetIssued, PatCredentials, PatExchange, PatRequest,
};

pub(crate) struct BrowserProofSchemes;

impl Modify for BrowserProofSchemes {
    fn modify(&self, api: &mut utoipa::openapi::OpenApi) {
        let components = api.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "browser_session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new("__Host-owlspace-session"))),
        );
        components.add_security_scheme(
            "csrf",
            SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::new("X-OwlSpace-CSRF"))),
        );
        components.add_security_scheme(
            "origin",
            SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::new("Origin"))),
        );
    }
}

pub(crate) struct OptionalAccountDisableBody;

impl Modify for OptionalAccountDisableBody {
    fn modify(&self, api: &mut utoipa::openapi::OpenApi) {
        // Utoipa's Option<T> also admits JSON null. Legacy suspension omits the body entirely.
        let Some(utoipa::openapi::RefOr::T(body)) = api
            .paths
            .paths
            .get_mut("/api/browser/accounts/{account}/disable")
            .and_then(|path| path.post.as_mut())
            .and_then(|post| post.request_body.as_mut())
        else {
            panic!("disable operation declares an inline request body");
        };
        body.required = Some(utoipa::openapi::Required::False);
    }
}

// Browser redirects, mutations, and secret responses all use no-store.
macro_rules! endpoint {
    ($name:ident, $method:ident $path:literal, $status:literal $message:literal $(, $key:ident $value:tt)*) => {
        #[utoipa::path($method, path = $path, operation_id = stringify!($name),
            $($key $value,)*
            responses((status = $status, description = $message, headers(("Cache-Control" = String, description = "no-store"))),
                (status = "default", description = "Authentication or action failed", body = AuthFailure))
        )]
        #[allow(dead_code)]
        fn $name() {}
    };
}

macro_rules! json_endpoint {
    ($name:ident, $method:ident $path:literal, $status:literal $message:literal => $reply:ty $(, $key:ident $value:tt)*) => {
        #[utoipa::path($method, path = $path, operation_id = stringify!($name),
            $($key $value,)*
            responses((status = $status, description = $message, body = $reply, headers(("Cache-Control" = String, description = "no-store"))),
                (status = "default", description = "Authentication or action failed", body = AuthFailure))
        )]
        #[allow(dead_code)]
        fn $name() {}
    };
}

pub(crate) use {endpoint, json_endpoint};

// Request bodies use utoipa's full syntax so the declaration also accepts header/path parameters.
#[utoipa::path(get, path = "/api/browser/setup", operation_id = "setup_available",
    responses((status = 204, description = "First-run setup available", headers(("Cache-Control" = String, description = "no-store"))),
        (status = 404, description = "Setup is unavailable", body = AuthFailure),
        (status = "default", description = "Setup availability check failed", body = AuthFailure)))]
#[allow(dead_code)]
fn setup_available() {}
json_endpoint!(setup, post "/api/browser/setup", 201 "Fixed Organization and its owner created" => HumanAccount,
    request_body (content = LocalSetup), security(("origin" = [])));
json_endpoint!(local_login, post "/api/browser/auth/login", 200 "Local session and CSRF proof" => BrowserSession,
    request_body (content = PasswordLogin), security(("origin" = [])));
json_endpoint!(local_signup, post "/api/browser/auth/signup", 200 "New account session; public signup must be enabled" => BrowserSession,
    request_body (content = LocalRegistration), security(("origin" = [])));
json_endpoint!(register_with_invite, post "/api/browser/auth/invite-registration", 200 "New account session after atomic invite redemption" => BrowserSession,
    request_body (content = InviteRegistration), security(("origin" = [])));
endpoint!(accept_invite, post "/api/browser/auth/invite", 204 "Invite accepted",
    request_body (content = InviteAcceptance), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(read_session, get "/api/browser/auth/session", 200 "Live session, account profile, and authorized scope discovery" => SessionContext, security(("browser_session" = [])));
#[utoipa::path(post, path = "/api/browser/auth/session/renew", operation_id = "renew_session",
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 204, description = "Activity handled; eligible sessions may renew",
        headers(("Cache-Control" = String, description = "no-store"),
            ("X-OwlSpace-Renew-After-Ms" = u32, description = "Optional minimum delay before a new foreground activity attempt"))),
        (status = "default", description = "Authentication or action failed", body = AuthFailure)))]
#[allow(dead_code)]
fn renew_session() {}
endpoint!(logout, delete "/api/browser/auth/session", 204 "Session revoked",
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(change_password, post "/api/browser/auth/change-password", 204 "Password changed and previous sessions revoked",
    request_body (content = PasswordChange), security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(complete_password_reset, post "/api/browser/auth/reset-password", 204 "Password reset and previous sessions revoked",
    request_body (content = PasswordResetCompletion), security(("origin" = [])));
json_endpoint!(owner_create_account, post "/api/browser/accounts", 201 "Local member created with password change required" => HumanAccount,
    request_body (content = LocalRegistration), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(owner_issue_reset, post "/api/browser/accounts/{account}/password-reset", 201 "Single-use reset link" => PasswordResetIssued,
    params(("account" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(owner_list_accounts, get "/api/browser/accounts", 200 "Fixed Organization account page" => AccountPage,
    params(("status" = AccountStatus, Query), ("cursor" = Option<Uuid>, Query), ("limit" = Option<u16>, Query, minimum = 1, maximum = 100)),
    security(("browser_session" = [])));
endpoint!(owner_disable_account, post "/api/browser/accounts/{account}/disable", 204 "Account disabled and credentials revoked",
    params(("account" = Uuid, Path)), request_body(content = AccountChangeRequest, description = "Omit the body for legacy suspension using the current revision under lock."),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(owner_restore_account, post "/api/browser/accounts/{account}/restore", 204 "Account restored",
    params(("account" = Uuid, Path)), request_body(content = AccountChangeRequest),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(owner_revoke_account_sessions, post "/api/browser/accounts/{account}/revoke-sessions", 204 "Browser sessions revoked",
    params(("account" = Uuid, Path)), request_body(content = AccountChangeRequest),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
#[utoipa::path(get, path = "/api/browser/auth/owlauth/config", operation_id = "owlauth_config",
    responses((status = 200, description = "Public OwlAuth sign-in configuration", body = OwlAuthPublicConfig),
        (status = 404, description = "OwlAuth is disabled", body = AuthFailure),
        (status = 429, description = "Source rate limit exceeded", body = AuthFailure),
        (status = 503, description = "OwlAuth configuration is unavailable", body = AuthFailure)))]
#[allow(dead_code)]
fn owlauth_config() {}
#[utoipa::path(post, path = "/api/browser/auth/owlauth/login", operation_id = "owlauth_start",
    request_body(content = Option<OwlAuthLoginRequest>), security(("origin" = [])),
    responses((status = 200, description = "OwlAuth Hosted Auth URL; sets a pending handoff cookie", body = OwlAuthLogin,
        headers(("Cache-Control" = String, description = "no-store"))),
        (status = 400, description = "Invalid sign-in option (invalid_input)", body = AuthFailure),
        (status = 503, description = "OwlAuth could not start sign-in", body = AuthFailure),
        (status = "default", description = "Authentication or action failed", body = AuthFailure)))]
#[allow(dead_code)]
fn owlauth_start() {}
#[utoipa::path(get, path = "/api/browser/auth/owlauth/callback", operation_id = "owlauth_callback",
    params(("state" = String, Query),
        ("handoff_code" = Option<String>, Query, description = "Successful handoff grant"),
        ("error" = Option<String>, Query, description = "Upstream error in place of a handoff grant")),
    responses((status = 303, description = "Redirects to the validated app path on success or to login with a static auth_error on failure; clears the cookie when the pending handoff terminates or is unusable",
        headers(("Cache-Control" = String, description = "no-store"))),
        (status = 429, description = "Source rate limit exceeded", body = AuthFailure)))]
#[allow(dead_code)]
fn owlauth_callback() {}
json_endpoint!(mint_pat, post "/api/browser/pats", 201 "PAT secret shown once" => IssuedPat,
    request_body (content = PatRequest), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(mint_code, post "/api/browser/pat-exchange-codes", 201 "Ten-minute setup code shown once" => IssuedExchangeCode,
    request_body (content = PatRequest), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(list_pat_credentials, get "/api/browser/organizations/{org}/pat-credentials", 200 "Credential metadata without secrets" => PatCredentials,
    params(("org" = Uuid, Path)), security(("browser_session" = [])));
endpoint!(revoke_pat, delete "/api/browser/organizations/{org}/pats/{id}", 204 "PAT revoked",
    params(("org" = Uuid, Path), ("id" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(cancel_code, delete "/api/browser/organizations/{org}/pat-exchange-codes/{id}", 204 "Unredeemed code cancelled",
    params(("org" = Uuid, Path), ("id" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(exchange_pat, post "/api/machine/pat-exchange", 200 "Code consumed and PAT revealed once" => IssuedPat,
    request_body (content = PatExchange));
endpoint!(owlauth_webhook, post "/api/webhooks/owlauth", 204 "Event durably applied or already accepted",
    request_body (content = OwlAuthWebhook), params(("owlauth-webhook-id" = Uuid, Header),
        ("owlauth-webhook-timestamp" = i64, Header), ("owlauth-webhook-signature" = String, Header)));

#[utoipa::path(get, path = "/api/browser/oauth/consent", operation_id = "prepare_oauth_consent",
    params(("client_id" = String, Query), ("redirect_uri" = String, Query),
        ("response_type" = String, Query), ("code_challenge" = String, Query),
        ("code_challenge_method" = String, Query), ("resource" = String, Query),
        ("scope" = Option<String>, Query), ("state" = Option<String>, Query)),
    security(("browser_session" = [])),
    responses((status = 200, description = "Verified client, eligible Workspaces, and a session-bound consent request", body = OAuthConsentResponse,
        headers(("Cache-Control" = String, description = "no-store"))),
        (status = 400, description = "Invalid OAuth authorization request", body = OAuthProtocolFailure),
        (status = "default", description = "Browser authentication or action failed", body = AuthFailure)))]
#[allow(dead_code)]
fn prepare_oauth_consent() {}
json_endpoint!(decide_oauth_consent, post "/api/browser/oauth/consent", 200 "OAuth redirect" => OAuthConsentRedirect,
    request_body (content = OAuthConsentDecision), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(list_oauth_grants, get "/api/browser/organizations/{org}/oauth-grants", 200 "Active grants for the signed-in account" => Vec<OAuthGrantMetadata>,
    params(("org" = Uuid, Path)), security(("browser_session" = [])));
endpoint!(revoke_oauth_grant, delete "/api/browser/organizations/{org}/oauth-grants/{grant}", 204 "OAuth grant family revoked",
    params(("org" = Uuid, Path), ("grant" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));

#[utoipa::path(get, path = "/api/browser/accounts/{account}/avatar", operation_id = "account_avatar",
    params(("account" = uuid::Uuid, Path)), security(("browser_session" = [])),
    responses(
        (status = 200, description = "Visible account avatar", content((AvatarImage = "image/png"), (AvatarImage = "image/jpeg"), (AvatarImage = "image/webp")),
            headers(("ETag" = String), ("Cache-Control" = String, description = "private, no-cache"), ("X-Content-Type-Options" = String, description = "nosniff"))),
        (status = 304, description = "Visible avatar matches If-None-Match",
            headers(("ETag" = String), ("Cache-Control" = String, description = "private, no-cache"), ("X-Content-Type-Options" = String, description = "nosniff"))),
        (status = 404, description = "Avatar missing or not visible", body = AuthFailure),
        (status = "default", description = "Authentication failed", body = AuthFailure)
    )
)]
#[allow(dead_code)]
fn account_avatar() {}

#[derive(utoipa::ToSchema)]
#[schema(value_type = String, format = Binary)]
#[allow(dead_code)]
struct AvatarImage(Vec<u8>);
