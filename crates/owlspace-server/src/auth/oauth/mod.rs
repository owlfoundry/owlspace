//! OAuth authorization server for the Remote MCP resource.

mod client;
mod consent;
mod tokens;

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Extension, RawQuery, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Redirect, Response},
    routing::{delete, get, post},
};
use base64::Engine as _;
use owlspace_types::auth::{OAuthAuthorizationQuery, OAuthConsentClient, OAuthRegistrationMethod};
use ring::hmac;
use serde::{Deserialize, Serialize};
use serde_json::json;
use url::form_urlencoded;

use super::{AuthError, AuthService, B64};
use crate::{config::SecretValue, outbound::OutboundHttpClient};

pub(crate) use owlspace_types::mcp::MCP_PATH;
const SPA_CONSENT: &str = "oauth/consent";
const WIRE_SCOPE: &str = "mcp";
const CODE_PREFIX: &str = "owls_oac_";
pub(super) const ACCESS_PREFIX: &str = "owls_oat_";
const REFRESH_PREFIX: &str = "owls_ort_";

pub(super) struct OAuth {
    outbound: OutboundHttpClient,
    cache: client::MetadataCache,
    signing_key: hmac::Key,
}

impl OAuth {
    pub(super) fn new(secret: &SecretValue) -> super::Result<Arc<Self>> {
        let root = hmac::Key::new(hmac::HMAC_SHA256, secret.expose().as_bytes());
        let key = hmac::sign(&root, b"owlspace/oauth-consent/v1");
        Ok(Arc::new(Self {
            outbound: OutboundHttpClient::new().map_err(|_| AuthError::Internal)?,
            cache: client::MetadataCache::default(),
            signing_key: hmac::Key::new(hmac::HMAC_SHA256, key.as_ref()),
        }))
    }
}

pub(super) fn routes(base_path: &str) -> Router<AuthService> {
    Router::new()
        .route(
            "/.well-known/oauth-protected-resource/api/mcp",
            get(exact_resource),
        )
        .route(
            "/.well-known/oauth-protected-resource",
            get(origin_resource),
        )
        .route("/.well-known/oauth-authorization-server", get(discovery))
        .route(&format!("{base_path}oauth/authorize"), get(authorize))
        .route("/api/oauth/register", post(client::register))
        .route(
            "/api/oauth/token",
            post(tokens::token).layer(middleware::from_fn(
                |request: axum::extract::Request, next: middleware::Next| async move {
                    let mut response = next.run(request).await;
                    response
                        .headers_mut()
                        .insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
                    response
                },
            )),
        )
        .route("/api/oauth/revoke", post(tokens::revoke))
}

pub(super) fn browser_routes() -> Router<AuthService> {
    Router::new()
        .route(
            "/oauth/consent",
            get(consent::prepare).post(consent::decide),
        )
        .route(
            "/organizations/{org}/oauth-grants",
            get(consent::list_grants),
        )
        .route(
            "/organizations/{org}/oauth-grants/{grant}",
            delete(consent::revoke_grant),
        )
}

impl AuthService {
    pub(crate) fn mcp_resource(&self) -> String {
        format!("{}{MCP_PATH}", self.state.origin)
    }
}

fn resource_metadata(resource: &str, origin: &str) -> Json<serde_json::Value> {
    Json(
        json!({"resource": resource, "authorization_servers": [origin],
        "scopes_supported": [WIRE_SCOPE], "bearer_methods_supported": ["header"]}),
    )
}

async fn exact_resource(State(auth): State<AuthService>) -> Json<serde_json::Value> {
    resource_metadata(&auth.mcp_resource(), &auth.state.origin)
}

async fn origin_resource(State(auth): State<AuthService>) -> Json<serde_json::Value> {
    resource_metadata(&auth.state.origin, &auth.state.origin)
}

async fn discovery(State(auth): State<AuthService>) -> Json<serde_json::Value> {
    let issuer = auth.state.origin.as_ref();
    Json(json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}{}oauth/authorize", auth.state.base_path),
        "token_endpoint": format!("{issuer}/api/oauth/token"),
        "revocation_endpoint": format!("{issuer}/api/oauth/revoke"),
        "registration_endpoint": format!("{issuer}/api/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "scopes_supported": [WIRE_SCOPE],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true
    }))
}

#[derive(thiserror::Error, Debug)]
enum OAuthError {
    #[error("{0}")]
    Bad(&'static str),
    #[error("OAuth server error")]
    Internal,
    #[error(transparent)]
    Auth(#[from] AuthError),
}

type OAuthResult<T> = std::result::Result<T, OAuthError>;

impl From<sqlx::Error> for OAuthError {
    fn from(_: sqlx::Error) -> Self {
        Self::Internal
    }
}

impl IntoResponse for OAuthError {
    fn into_response(self) -> Response {
        match self {
            Self::Bad(code) => {
                (StatusCode::BAD_REQUEST, Json(json!({"error": code}))).into_response()
            }
            Self::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "server_error"})),
            )
                .into_response(),
            Self::Auth(error) => error.into_response(),
        }
    }
}

fn check_wire_scope(scope: Option<&str>) -> OAuthResult<()> {
    if scope.is_some_and(|scope| scope != WIRE_SCOPE) {
        return Err(OAuthError::Bad("invalid_scope"));
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Authorization {
    client_id: String,
    redirect_uri: String,
    code_challenge: [u8; 32],
    resource: String,
    state: Option<String>,
    scope: Option<String>,
}

impl Authorization {
    fn validate(query: &OAuthAuthorizationQuery, auth: &AuthService) -> OAuthResult<Self> {
        match query.response_type.as_deref() {
            Some("code") => {}
            Some(_) => return Err(OAuthError::Bad("unsupported_response_type")),
            None => return Err(OAuthError::Bad("invalid_request")),
        }
        check_wire_scope(query.scope.as_deref())?;
        let resource = auth.mcp_resource();
        if query.resource.as_deref() != Some(resource.as_str()) {
            return Err(OAuthError::Bad("invalid_target"));
        }
        let code_challenge = query
            .code_challenge
            .as_ref()
            .filter(|s| s.len() == 43)
            .and_then(|s| B64.decode(s).ok())
            .and_then(|bytes| bytes.try_into().ok())
            .filter(|_| query.code_challenge_method.as_deref() == Some("S256"))
            .ok_or(OAuthError::Bad("invalid_request"))?;
        Ok(Self {
            client_id: query.client_id.clone(),
            redirect_uri: query.redirect_uri.clone(),
            code_challenge,
            resource,
            state: query.state.clone(),
            scope: query.scope.clone(),
        })
    }
}

async fn checked_client(
    auth: &AuthService,
    oauth: &OAuth,
    id: &str,
    redirect: &str,
) -> OAuthResult<(client::RegisteredClient, OAuthConsentClient)> {
    let (client, registration_method) = client::resolve(auth, oauth, id).await?;
    if !client::matches_redirect(&client, redirect) {
        return Err(OAuthError::Bad("invalid_request"));
    }
    let identity_host = client::identity_host(match registration_method {
        OAuthRegistrationMethod::Cimd => id,
        OAuthRegistrationMethod::Dcr => redirect,
    })
    .ok_or(OAuthError::Bad("invalid_request"))?;
    let display = OAuthConsentClient {
        client_id: id.into(),
        redirect_uri: redirect.into(),
        registration_method,
        client_name: client.client_name.clone(),
        identity_host,
    };
    Ok((client, display))
}

fn redirect(redirect: &str, origin: &str, state: Option<&str>, name: &str, value: &str) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());
    query.append_pair(name, value).append_pair("iss", origin);
    if let Some(state) = state {
        query.append_pair("state", state);
    }
    let sep = if redirect.contains('?') { '&' } else { '?' };
    format!("{redirect}{sep}{}", query.finish())
}

// Parse the destination independently: duplicate client or redirect fields make it
// untrusted; malformed remaining fields are reported back to a trusted destination.
fn authorization_query(raw: &str, strict: bool) -> OAuthResult<(OAuthAuthorizationQuery, bool)> {
    let mut pairs = std::collections::HashMap::new();
    let mut invalid = false;
    for encoded in raw.split('&') {
        let Some((name, value)) = form_urlencoded::parse(encoded.as_bytes()).next() else {
            continue;
        };
        let name = match name.as_ref() {
            "client_id" => "client_id",
            "redirect_uri" => "redirect_uri",
            "response_type" => "response_type",
            "code_challenge" => "code_challenge",
            "code_challenge_method" => "code_challenge_method",
            "resource" => "resource",
            "scope" => "scope",
            "state" => "state",
            _ => {
                invalid |= strict;
                continue;
            }
        };
        let bad_encoding = encoded.as_bytes().iter().enumerate().any(|(i, byte)| {
            *byte == b'%'
                && !encoded
                    .as_bytes()
                    .get(i + 1..i + 3)
                    .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
        }) || value.chars().any(|c| c.is_control() || c == '\u{fffd}');
        if bad_encoding && matches!(name, "client_id" | "redirect_uri") {
            return Err(OAuthError::Bad("invalid_request"));
        }
        invalid |= bad_encoding;
        match pairs.entry(name) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(value.into_owned());
            }
            std::collections::hash_map::Entry::Occupied(_) => {
                if matches!(name, "client_id" | "redirect_uri") {
                    return Err(OAuthError::Bad("invalid_request"));
                }
                invalid = true;
            }
        }
    }
    Ok((
        OAuthAuthorizationQuery {
            client_id: pairs
                .remove("client_id")
                .ok_or(OAuthError::Bad("invalid_request"))?,
            redirect_uri: pairs
                .remove("redirect_uri")
                .ok_or(OAuthError::Bad("invalid_request"))?,
            response_type: pairs.remove("response_type"),
            code_challenge: pairs.remove("code_challenge"),
            code_challenge_method: pairs.remove("code_challenge_method"),
            resource: pairs.remove("resource"),
            scope: pairs.remove("scope"),
            state: pairs.remove("state"),
        },
        invalid,
    ))
}

fn consent_location(auth: &AuthService, query: OAuthAuthorizationQuery) -> String {
    let mut encoded = form_urlencoded::Serializer::new(String::new());
    encoded.extend_pairs(
        [
            ("client_id", Some(query.client_id)),
            ("redirect_uri", Some(query.redirect_uri)),
            ("response_type", query.response_type),
            ("code_challenge", query.code_challenge),
            ("code_challenge_method", query.code_challenge_method),
            ("resource", query.resource),
            ("scope", query.scope),
            ("state", query.state),
        ]
        .into_iter()
        .filter_map(|(key, value)| value.map(|v| (key, v))),
    );
    format!("{}{SPA_CONSENT}?{}", auth.state.base_path, encoded.finish())
}

pub(super) fn consent_return_to(auth: &AuthService, path: &str) -> Option<String> {
    let (path, raw_query) = path.split_once('?')?;
    if path != SPA_CONSENT {
        return None;
    }
    let (query, invalid) = authorization_query(raw_query, true).ok()?;
    if invalid || query.client_id.is_empty() || client::redirect_url(&query.redirect_uri).is_none()
    {
        return None;
    }
    Authorization::validate(&query, auth).ok()?;
    Some(consent_location(auth, query))
}

async fn authorize(
    State(auth): State<AuthService>,
    Extension(oauth): Extension<Arc<OAuth>>,
    RawQuery(raw): RawQuery,
) -> OAuthResult<Response> {
    let (query, invalid) = authorization_query(raw.as_deref().unwrap_or_default(), false)?;
    checked_client(&auth, &oauth, &query.client_id, &query.redirect_uri).await?;
    let validated = if invalid {
        Err(OAuthError::Bad("invalid_request"))
    } else {
        Authorization::validate(&query, &auth)
    };
    match validated {
        Ok(_) => Ok(Redirect::to(&consent_location(&auth, query)).into_response()),
        Err(OAuthError::Bad(code)) => Ok(Redirect::to(&redirect(
            &query.redirect_uri,
            &auth.state.origin,
            query.state.as_deref(),
            "error",
            code,
        ))
        .into_response()),
        Err(error) => Err(error),
    }
}
