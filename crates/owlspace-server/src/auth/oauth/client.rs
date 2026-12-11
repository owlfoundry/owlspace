use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
};
use owlspace_types::auth::OAuthRegistrationMethod;
use serde::Deserialize;
use serde_json::json;
use url::{Host, Url};
use uuid::Uuid;

use super::{OAuth, OAuthError, OAuthResult};
use crate::{
    auth::{AuthService, http::Source},
    outbound::OutboundUrl,
};

const MAX_CACHE_ENTRIES: usize = 128;
const MAX_TTL: Duration = Duration::from_mins(5);
const CODE_GRANT: &str = "authorization_code";
pub(super) const REFRESH_GRANT: &str = "refresh_token";

#[derive(Clone, sqlx::FromRow)]
pub(super) struct RegisteredClient {
    pub client_name: String,
    pub redirect_uris: Vec<String>,
    pub grant_types: Vec<String>,
}

#[derive(Default)]
pub(super) struct MetadataCache(Mutex<HashMap<String, (Instant, RegisteredClient)>>);

#[derive(Deserialize)]
pub(super) struct Metadata {
    client_id: Option<String>,
    client_name: String,
    redirect_uris: Vec<String>,
    token_endpoint_auth_method: Option<String>,
    grant_types: Option<Vec<String>>,
    response_types: Option<Vec<String>>,
}

impl Metadata {
    fn validate(self, method: OAuthRegistrationMethod) -> OAuthResult<RegisteredClient> {
        let auth_method = self.token_endpoint_auth_method.as_deref();
        let name = self.client_name.trim();
        let mut grant_types = self.grant_types.unwrap_or_else(|| vec![CODE_GRANT.into()]);
        let supported = |grant: &String| matches!(grant.as_str(), CODE_GRANT | REFRESH_GRANT);
        if matches!(method, OAuthRegistrationMethod::Cimd) {
            grant_types.retain(supported);
        }
        if !(auth_method == Some("none")
            || (auth_method.is_none() && matches!(method, OAuthRegistrationMethod::Cimd)))
            || !(1..=100).contains(&name.chars().count())
            || name.chars().any(char::is_control)
            || !(1..=100).contains(&self.redirect_uris.len())
            || self
                .redirect_uris
                .iter()
                .any(|uri| redirect_url(uri).is_none())
            || !grant_types.iter().any(|t| t == CODE_GRANT)
            || !grant_types.iter().all(supported)
            || self
                .response_types
                .as_ref()
                .is_some_and(|types| types.as_slice() != ["code"])
        {
            return Err(OAuthError::Bad("invalid_client_metadata"));
        }
        Ok(RegisteredClient {
            client_name: name.to_owned(),
            redirect_uris: self.redirect_uris,
            grant_types,
        })
    }
}

pub(super) async fn register(
    State(auth): State<AuthService>,
    Source(source): Source,
    body: Result<Json<Metadata>, axum::extract::rejection::JsonRejection>,
) -> OAuthResult<impl IntoResponse> {
    auth.limiter.check("oauth-register", source, 10)?;
    let Json(body) = body.map_err(|_| OAuthError::Bad("invalid_client_metadata"))?;
    let client = body.validate(OAuthRegistrationMethod::Dcr)?;
    let id = format!("owls_dcr_{}", Uuid::new_v4());
    sqlx::query("INSERT INTO oauth_clients (client_id, registration_method, token_endpoint_auth_method, client_name, redirect_uris, grant_types)
        VALUES ($1, 'dcr', 'none', $2, $3, $4)")
        .bind(&id).bind(&client.client_name).bind(&client.redirect_uris).bind(&client.grant_types).execute(&auth.pool).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "client_id": id, "client_name": client.client_name, "redirect_uris": client.redirect_uris,
            "token_endpoint_auth_method": "none", "grant_types": client.grant_types, "response_types": ["code"]
        })),
    ))
}

pub(super) async fn resolve(
    auth: &AuthService,
    oauth: &OAuth,
    id: &str,
) -> OAuthResult<(RegisteredClient, OAuthRegistrationMethod)> {
    if id.starts_with("owls_dcr_") && id.len() == "owls_dcr_".len() + 36 {
        let client = sqlx::query_as("SELECT client_name, redirect_uris, grant_types FROM oauth_clients
            WHERE client_id = $1 AND registration_method = 'dcr' AND token_endpoint_auth_method = 'none'")
            .bind(id).fetch_optional(&auth.pool).await?.ok_or(OAuthError::Bad("invalid_client"))?;
        Ok((client, OAuthRegistrationMethod::Dcr))
    } else {
        let url = metadata_url(id).ok_or(OAuthError::Bad("invalid_client"))?;
        oauth
            .cimd(id, url)
            .await
            .map(|client| (client, OAuthRegistrationMethod::Cimd))
    }
}

impl OAuth {
    async fn cimd(&self, id: &str, url: OutboundUrl) -> OAuthResult<RegisteredClient> {
        if let Some((_, client)) = self
            .cache
            .0
            .lock()
            .map_err(|_| OAuthError::Internal)?
            .get(id)
            .filter(|(expires, _)| *expires > Instant::now())
        {
            return Ok(client.clone());
        }
        let (headers, body) = self
            .outbound
            .get(url, 64 * 1024)
            .await
            .ok_or(OAuthError::Bad("invalid_client"))?;
        let client = cimd_metadata(id, &body)?;
        let ttl = cache_ttl(&headers);
        if !ttl.is_zero() {
            let mut cache = self.cache.0.lock().map_err(|_| OAuthError::Internal)?;
            let now = Instant::now();
            cache.retain(|_, (expires, _)| *expires > now);
            if cache.len() >= MAX_CACHE_ENTRIES
                && !cache.contains_key(id)
                && let Some(oldest) = cache
                    .iter()
                    .min_by_key(|(_, (expires, _))| *expires)
                    .map(|(id, _)| id.clone())
            {
                cache.remove(&oldest);
            }
            cache.insert(id.to_owned(), (now + ttl, client.clone()));
        }
        Ok(client)
    }
}

fn cimd_metadata(id: &str, body: &[u8]) -> OAuthResult<RegisteredClient> {
    let metadata: Metadata =
        serde_json::from_slice(body).map_err(|_| OAuthError::Bad("invalid_client_metadata"))?;
    if metadata.client_id.as_deref() != Some(id) {
        return Err(OAuthError::Bad("invalid_client_metadata"));
    }
    metadata.validate(OAuthRegistrationMethod::Cimd)
}

fn cache_ttl(headers: &HeaderMap) -> Duration {
    let mut ttl = MAX_TTL;
    for header in headers.get_all(header::CACHE_CONTROL) {
        let Ok(value) = header.to_str() else {
            return Duration::ZERO;
        };
        for directive in value.split(',').map(str::trim) {
            let (name, value) = directive.split_once('=').unwrap_or((directive, ""));
            if name.eq_ignore_ascii_case("no-store") || name.eq_ignore_ascii_case("no-cache") {
                return Duration::ZERO;
            }
            if name.eq_ignore_ascii_case("max-age") {
                let Ok(seconds) = value.trim().trim_matches('"').parse() else {
                    return Duration::ZERO;
                };
                ttl = ttl.min(Duration::from_secs(seconds));
            }
        }
    }
    let age = headers
        .get(header::AGE)
        .and_then(|age| age.to_str().ok())
        .and_then(|age| age.parse().ok())
        .unwrap_or(0);
    ttl.saturating_sub(Duration::from_secs(age))
}

fn metadata_url(id: &str) -> Option<OutboundUrl> {
    // Check the original path before WHATWG URL parsing removes dot segments.
    let (_, rest) = id.split_once("://")?;
    let (authority_path, _) = rest.split_once('?').unwrap_or((rest, ""));
    let (_, path) = authority_path.split_once('/')?;
    if path.is_empty()
        || path.split('/').any(|component| {
            matches!(
                component.to_ascii_lowercase().replace("%2e", ".").as_str(),
                "." | ".."
            )
        })
    {
        return None;
    }
    OutboundUrl::parse(id).ok()
}

pub(super) fn redirect_url(raw: &str) -> Option<Url> {
    if raw.len() > 2048 || !raw.bytes().all(|b| b.is_ascii_graphic() && b != b'\\') {
        return None;
    }
    let (scheme, rest) = raw.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let url = Url::parse(raw).ok()?;
    if authority.is_empty()
        || authority.contains('@')
        || authority.ends_with(':')
        || url.host().is_none()
        || url.fragment().is_some()
        || url.port() == Some(0)
        || url
            .query_pairs()
            .any(|(key, _)| matches!(key.as_ref(), "code" | "error" | "iss" | "state"))
        || !(scheme == "https" || loopback(raw).is_some())
    {
        return None;
    }
    Some(url)
}

// Keep the original host spelling and path/query; the only permitted difference is the port.
fn loopback(raw: &str) -> Option<(&str, &str)> {
    let rest = raw.strip_prefix("http://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    for host in ["127.0.0.1", "[::1]"] {
        if let Some(port) = authority.strip_prefix(host)
            && (port.is_empty()
                || port
                    .strip_prefix(':')
                    .is_some_and(|port| port.parse::<u16>().is_ok()))
        {
            return Some((host, tail));
        }
    }
    None
}

pub(super) fn matches_redirect(client: &RegisteredClient, requested: &str) -> bool {
    redirect_url(requested).is_some()
        && client.redirect_uris.iter().any(|registered| {
            registered == requested
                || loopback(requested).is_some_and(|parts| Some(parts) == loopback(registered))
        })
}

pub(super) fn identity_host(uri: &str) -> Option<String> {
    match Url::parse(uri).ok()?.host()? {
        Host::Domain(host) => Some(host.into()),
        host => Some(host.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_and_redirect_policies() {
        for bad in [
            "https://example.net/",
            "https://example.net/%2e./client",
            "https://example.net/a/./client",
            "https://localhost/client",
            "https://x.internal/a",
            "https://[::1]/client",
            "https://example.net/a#x",
        ] {
            assert!(metadata_url(bad).is_none(), "{bad}");
        }
        assert!(metadata_url("https://example.net/client.json").is_some());
        let client = RegisteredClient {
            client_name: "Native".into(),
            grant_types: vec!["authorization_code".into()],
            redirect_uris: vec![
                "http://127.0.0.1:8080/cb?x=y".into(),
                "https://example.net/cb".into(),
                "http://[::1]/cb".into(),
            ],
        };
        for good in [
            "http://127.0.0.1:9000/cb?x=y",
            "https://example.net/cb",
            "http://[::1]:456/cb",
        ] {
            assert!(matches_redirect(&client, good), "{good}");
        }
        for bad in [
            "http://127.0.0.1:8080/cb?x=z",
            "https://example.net:443/cb",
            "http://localhost:8080/cb",
            "http://127.1:8080/cb?x=y",
            "https://example.net/cb#f",
            "http://[::1]:0/cb",
        ] {
            assert!(!matches_redirect(&client, bad), "{bad}");
        }
    }

    #[test]
    fn metadata_document_must_self_identify_as_a_public_client() {
        let id = "https://example.net/client.json";
        let mut doc = json!({"client_id": id, "client_name": "Client", "redirect_uris": ["https://example.net/cb"],
            "logo_uri": "https://example.net/never-fetched", "jwks_uri": "https://example.net/never-fetched"});
        let decode = |doc: &serde_json::Value| cimd_metadata(id, doc.to_string().as_bytes());
        assert_eq!(decode(&doc).unwrap().client_name, "Client");
        assert_eq!(decode(&doc).unwrap().grant_types, ["authorization_code"]);
        doc["grant_types"] = json!(["authorization_code", "refresh_token", "client_credentials"]);
        assert_eq!(
            decode(&doc).unwrap().grant_types,
            ["authorization_code", "refresh_token"]
        );
        doc["client_id"] = json!("https://EXAMPLE.net/client.json");
        assert!(decode(&doc).is_err());
        doc["client_id"] = json!(id);
        doc["token_endpoint_auth_method"] = json!("client_secret_basic");
        assert!(decode(&doc).is_err());
        doc["token_endpoint_auth_method"] = json!("none");
        assert!(decode(&doc).is_ok());
        doc["redirect_uris"] = json!([]);
        assert!(decode(&doc).is_err());
    }

    #[test]
    fn metadata_cache_honors_downstream_directives() {
        let mut headers = HeaderMap::new();
        assert_eq!(cache_ttl(&headers), MAX_TTL);
        headers.insert(
            header::CACHE_CONTROL,
            "public, max-age=120".parse().unwrap(),
        );
        headers.insert(header::AGE, "60".parse().unwrap());
        assert_eq!(cache_ttl(&headers), Duration::from_secs(60));
        headers.append(header::CACHE_CONTROL, "no-store".parse().unwrap());
        assert!(cache_ttl(&headers).is_zero());
    }
}
