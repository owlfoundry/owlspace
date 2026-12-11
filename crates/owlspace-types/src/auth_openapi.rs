use utoipa::{
    Modify,
    openapi::security::{ApiKey, ApiKeyValue, SecurityScheme},
};

use crate::auth::{
    AuthFailure, BrowserSession, HumanAccount, InviteAcceptance, InviteRegistration,
    IssuedExchangeCode, IssuedPat, LocalRegistration, OAuthAuthorizationQuery,
    OAuthConsentDecision, OAuthConsentRedirect, OAuthConsentResponse, OAuthGrantMetadata,
    OAuthProtocolFailure, OwlAuthLogin, OwlAuthWebhook, PasswordChange, PasswordConfirmation,
    PasswordLogin, PasswordResetCompletion, PasswordResetIssued, PatCredentials, PatExchange,
    PatRequest,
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
endpoint!(setup_available, get "/api/browser/v1/setup", 204 "First-run setup available");
endpoint!(setup_page_available, get "/setup", 204 "First-run setup available at the default PWA mount path");
json_endpoint!(setup, post "/setup", 201 "Fixed Organization and its owner created" => HumanAccount,
    request_body (content = LocalRegistration), security(("origin" = [])));
json_endpoint!(local_login, post "/api/browser/v1/auth/login", 200 "Local session and CSRF proof" => BrowserSession,
    request_body (content = PasswordLogin), security(("origin" = [])));
json_endpoint!(local_signup, post "/api/browser/v1/auth/signup", 200 "New account session; public signup must be enabled" => BrowserSession,
    request_body (content = LocalRegistration), security(("origin" = [])));
json_endpoint!(register_with_invite, post "/api/browser/v1/auth/invite-registration", 200 "New account session after atomic invite redemption" => BrowserSession,
    request_body (content = InviteRegistration), security(("origin" = [])));
endpoint!(accept_invite, post "/api/browser/v1/auth/invite", 204 "Invite accepted",
    request_body (content = InviteAcceptance), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(read_session, get "/api/browser/v1/auth/session", 200 "Live local session and CSRF proof" => BrowserSession, security(("browser_session" = [])));
endpoint!(logout, delete "/api/browser/v1/auth/session", 204 "Session revoked",
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(confirm_password, post "/api/browser/v1/auth/confirm-password", 204 "Password confirmed for ten minutes on this session",
    request_body (content = PasswordConfirmation), security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(change_password, post "/api/browser/v1/auth/change-password", 204 "Password changed and previous sessions revoked",
    request_body (content = PasswordChange), security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(complete_password_reset, post "/api/browser/v1/auth/reset-password", 204 "Password reset and previous sessions revoked",
    request_body (content = PasswordResetCompletion), security(("origin" = [])));
json_endpoint!(owner_create_account, post "/api/browser/v1/accounts", 201 "Local member created with password change required" => HumanAccount,
    request_body (content = LocalRegistration), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(owner_issue_reset, post "/api/browser/v1/accounts/{account}/password-reset", 201 "Single-use reset link; fresh step-up required" => PasswordResetIssued,
    params(("account" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(owner_disable_account, post "/api/browser/v1/accounts/{account}/disable", 204 "Account disabled and credentials revoked; fresh step-up required",
    params(("account" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(owlauth_start, post "/api/browser/v1/auth/owlauth/login", 200 "OwlAuth Hosted Auth URL; sets a pending handoff cookie" => OwlAuthLogin,
    security(("origin" = [])));
endpoint!(owlauth_callback, get "/api/browser/v1/auth/owlauth/callback", 303 "BFF session cookie set; redirects to the app entry",
    params(("state" = String, Query), ("handoff_code" = String, Query)));
json_endpoint!(mint_pat, post "/api/browser/v1/pats", 201 "PAT secret shown once; fresh step-up required" => IssuedPat,
    request_body (content = PatRequest), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(mint_code, post "/api/browser/v1/pat-exchange-codes", 201 "Ten-minute setup code shown once; fresh step-up required" => IssuedExchangeCode,
    request_body (content = PatRequest), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(list_pat_credentials, get "/api/browser/v1/organizations/{org}/pat-credentials", 200 "Credential metadata without secrets" => PatCredentials,
    params(("org" = Uuid, Path)), security(("browser_session" = [])));
endpoint!(revoke_pat, delete "/api/browser/v1/organizations/{org}/pats/{id}", 204 "PAT revoked",
    params(("org" = Uuid, Path), ("id" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(cancel_code, delete "/api/browser/v1/organizations/{org}/pat-exchange-codes/{id}", 204 "Unredeemed code cancelled",
    params(("org" = Uuid, Path), ("id" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(exchange_pat, post "/api/machine/v1/pat-exchange", 200 "Code consumed and PAT revealed once" => IssuedPat,
    request_body (content = PatExchange));
endpoint!(owlauth_webhook, post "/api/webhooks/owlauth/v1", 204 "Event durably applied or already accepted",
    request_body (content = OwlAuthWebhook), params(("owlauth-webhook-id" = Uuid, Header),
        ("owlauth-webhook-timestamp" = i64, Header), ("owlauth-webhook-signature" = String, Header)));

#[utoipa::path(get, path = "/api/browser/v1/oauth/consent", operation_id = "prepare_oauth_consent",
    params(OAuthAuthorizationQuery), security(("browser_session" = [])),
    responses((status = 200, description = "Verified client, eligible Workspaces, and a session-bound consent request", body = OAuthConsentResponse,
        headers(("Cache-Control" = String, description = "no-store"))),
        (status = 400, description = "Invalid OAuth authorization request", body = OAuthProtocolFailure),
        (status = "default", description = "Browser authentication or action failed", body = AuthFailure)))]
#[allow(dead_code)]
fn prepare_oauth_consent() {}
json_endpoint!(decide_oauth_consent, post "/api/browser/v1/oauth/consent", 200 "OAuth redirect; approval requires fresh step-up" => OAuthConsentRedirect,
    request_body (content = OAuthConsentDecision), security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(list_oauth_grants, get "/api/browser/v1/organizations/{org}/oauth-grants", 200 "Active grants for the signed-in account" => Vec<OAuthGrantMetadata>,
    params(("org" = Uuid, Path)), security(("browser_session" = [])));
endpoint!(revoke_oauth_grant, delete "/api/browser/v1/organizations/{org}/oauth-grants/{grant}", 204 "OAuth grant family revoked",
    params(("org" = Uuid, Path), ("grant" = Uuid, Path)), security(("browser_session" = [], "origin" = [], "csrf" = [])));
