//! Outbound OAuth for a Connector's remote MCP resource.
mod state;

use std::time::Duration;

use ::url::{Url, form_urlencoded};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use owlspace_types::connectors::{
    ConnectorAuthKind, ConnectorCredentials, StaticOAuthClient, TokenEndpointAuthMethod,
};
use reqwest::{Client, Response, StatusCode, header};
use ring::{digest, rand};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Connectors, Error, secrets, store::Configuration, url};

pub(crate) const CALLBACK_PATH: &str = "/api/browser/connectors/oauth/callback";
const DISCOVERY_ERROR: Error = Error::Invalid("connector OAuth discovery failed");
const DOCUMENT_LIMIT: usize = 64 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(8);
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Stored {
    Static(StaticOAuthClient),
    Connected(Bundle),
}

impl Stored {
    fn into_static(self) -> Option<StaticOAuthClient> {
        match self {
            Self::Static(client) => Some(client),
            Self::Connected(bundle) if bundle.static_client => Some(bundle.client),
            Self::Connected(_) => None,
        }
    }

    pub(super) const fn has_static_client(&self) -> bool {
        match self {
            Self::Static(_) => true,
            Self::Connected(bundle) => bundle.static_client,
        }
    }
}

#[derive(Deserialize, Serialize)]
pub(super) struct Bundle {
    issuer: String,
    resource: String,
    token_endpoint: String,
    client: StaticOAuthClient,
    static_client: bool,
    access_token: String,
    refresh_token: Option<String>,
    pub(super) expires_at: Option<OffsetDateTime>,
    scope: Option<String>,
}

impl Bundle {
    fn apply(&mut self, response: TokenResponse) {
        let scope = response.scope.as_deref().or(self.scope.as_deref());
        self.scope = safe_scope(
            scope,
            [
                Some(self.access_token.as_str()),
                Some(response.access_token.as_str()),
                self.refresh_token.as_deref(),
                response.refresh_token.as_deref(),
                self.client.client_secret.as_deref(),
            ],
        );
        self.access_token = response.access_token;
        self.refresh_token = response.refresh_token.or(self.refresh_token.take());
        self.expires_at = response
            .expires_in
            .map(|seconds| OffsetDateTime::now_utc() + time::Duration::seconds(i64::from(seconds)));
    }

    pub(super) fn public_scope(&self) -> Option<String> {
        safe_scope(
            self.scope.as_deref(),
            [
                Some(self.access_token.as_str()),
                self.refresh_token.as_deref(),
                self.client.client_secret.as_deref(),
            ],
        )
    }

    fn headers(self) -> Result<secrets::Headers, Error> {
        secrets::Headers::oauth(
            &self.access_token,
            [self.refresh_token, self.client.client_secret]
                .into_iter()
                .flatten()
                .collect(),
        )
    }
}

fn safe_scope<'a>(
    scope: Option<&str>,
    secrets: impl IntoIterator<Item = Option<&'a str>>,
) -> Option<String> {
    let scope = scope.filter(|scope| valid_scope(scope))?;
    secrets
        .into_iter()
        .flatten()
        .filter(|secret| !secret.is_empty())
        .all(|secret| !scope.contains(secret))
        .then(|| scope.to_owned())
}

pub(super) fn stored(
    key: Option<&secrets::Key>,
    binding: &secrets::Binding<'_>,
    encrypted: Option<&[u8]>,
) -> Result<Option<Stored>, Error> {
    encrypted
        .map(|secret| key.ok_or(Error::Encryption)?.open(binding, None, secret))
        .transpose()
}

pub(super) fn encrypt_static(
    key: Option<&secrets::Key>,
    binding: &secrets::Binding<'_>,
    credentials: Option<ConnectorCredentials>,
    allow_private: bool,
) -> Result<Option<Vec<u8>>, Error> {
    let client = match credentials {
        None => return Ok(None),
        Some(ConnectorCredentials {
            oauth_client: Some(client),
            bearer: None,
            custom_headers: None,
        }) => client,
        _ => return Err(Error::Invalid("credentials must match auth_kind")),
    };
    let scopes_valid = client
        .scopes
        .as_ref()
        .is_none_or(|scopes| join_scopes(scopes).is_some());
    if !client_value(&client.client_id)
        || !client_value(&client.issuer)
        || !checked_url(&client.issuer, allow_private).is_ok_and(|issuer| issuer.query().is_none())
        || !scopes_valid
        || match client.token_endpoint_auth_method {
            TokenEndpointAuthMethod::None => client.client_secret.is_some(),
            _ => !client.client_secret.as_deref().is_some_and(client_value),
        }
    {
        return Err(Error::Invalid("invalid static OAuth client credentials"));
    }
    key.ok_or(Error::Encryption)?
        .seal(binding, None, &Stored::Static(client))
        .map(Some)
}

fn client_value(value: &str) -> bool {
    !value.is_empty() && value.len() <= 4096 && !value.chars().any(char::is_control)
}

fn join_scopes(scopes: &[String]) -> Option<String> {
    if scopes.iter().any(|scope| scope.contains(' ')) {
        return None;
    }
    let joined = scopes.join(" ");
    valid_scope(&joined).then_some(joined)
}

fn valid_scope(value: &str) -> bool {
    value.len() <= 2048
        && value.split(' ').all(|token| {
            !token.is_empty()
                && token
                    .bytes()
                    .all(|b| matches!(b, 0x21 | 0x23..=0x5b | 0x5d..=0x7e))
        })
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Pending {
    pkce_verifier: String,
    issuer: String,
    issuer_hash: String,
    resource: String,
    token_endpoint: String,
    client: StaticOAuthClient,
    static_client: bool,
    redirect_uri: String,
    scope: Option<String>,
    require_iss: bool,
    pub(crate) return_workspace_id: Option<Uuid>,
}

impl Pending {
    pub(crate) fn verify_issuer(&self, issuer_hash: &str, iss: Option<&str>) -> Result<(), Error> {
        if issuer_hash != self.issuer_hash || iss.map_or(self.require_iss, |iss| iss != self.issuer)
        {
            return Err(DISCOVERY_ERROR);
        }
        Ok(())
    }
}

pub(crate) struct Start {
    pub(super) pending: Pending,
    pub(super) state_hash: [u8; 32],
    pub(crate) authorization_url: String,
}

pub(super) fn hash_state(state: &str) -> Result<[u8; 32], Error> {
    let mut bytes = [0; 32];
    if state.len() != 43 || URL_SAFE_NO_PAD.decode_slice(state, &mut bytes).ok() != Some(32) {
        return Err(DISCOVERY_ERROR);
    }
    Ok(sha256(&bytes))
}

fn sha256(value: &[u8]) -> [u8; 32] {
    digest::digest(&digest::SHA256, value)
        .as_ref()
        .try_into()
        .expect("SHA-256 length")
}

#[derive(Deserialize)]
struct ResourceMetadata {
    resource: String,
    authorization_servers: Vec<String>,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

#[derive(Deserialize)]
struct ServerMetadata {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: Option<String>,
    #[serde(default)]
    code_challenge_methods_supported: Vec<String>,
    #[serde(default)]
    authorization_response_iss_parameter_supported: bool,
}

#[derive(Default)]
struct Challenge {
    resource_metadata: Option<String>,
    scope: Option<String>,
}

fn bearer_challenge(value: &str) -> Option<Challenge> {
    // A header can contain multiple challenges and commas inside quoted parameters.
    let (mut quoted, mut escaped, mut bearer) = (false, false, false);
    let mut result = None;
    for part in value.split(|c| match (c, quoted, escaped) {
        (_, _, true) => {
            escaped = false;
            false
        }
        ('\\', true, false) => {
            escaped = true;
            false
        }
        ('"', _, false) => {
            quoted = !quoted;
            false
        }
        (',', false, false) => true,
        _ => false,
    }) {
        let part = part.trim();
        let boundary = part.find([' ', '\t', '=']).unwrap_or(part.len());
        let (token, rest) = part.split_at(boundary);
        let item = if rest.trim_start().starts_with('=') {
            part
        } else {
            bearer = token.eq_ignore_ascii_case("Bearer");
            rest.trim_start()
        };
        if !bearer {
            continue;
        }
        let challenge = result.get_or_insert_with(Challenge::default);
        let Some((name, value)) = item.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .unwrap_or(value);
        if name.trim_end().eq_ignore_ascii_case("resource_metadata") {
            challenge.resource_metadata = Some(value.to_owned());
        } else if name.trim_end().eq_ignore_ascii_case("scope") && valid_scope(value) {
            challenge.scope = Some(value.to_owned());
        }
    }
    result
}

fn checked_url(value: &str, allow_private: bool) -> Result<Url, Error> {
    let canonical = url::parse(value, allow_private).map_err(|_| DISCOVERY_ERROR)?;
    Url::parse(&canonical).map_err(|_| DISCOVERY_ERROR)
}

fn well_known(base: &Url, name: &str, path: &str) -> Url {
    let mut result = base.clone();
    result.set_path(&format!("/.well-known/{name}{path}"));
    result.set_query(None);
    result
}

async fn get(http: &Client, url: Url, allow_private: bool) -> Result<Response, Error> {
    let mut url = checked_url(url.as_str(), allow_private)?;
    for _ in 0..=2 {
        let response = http
            .get(url.clone())
            .timeout(HTTP_TIMEOUT)
            .send()
            .await
            .map_err(|_| DISCOVERY_ERROR)?;
        if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
            return Ok(response);
        }
        let location = response
            .headers()
            .get(header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .filter(|raw| {
                !raw.chars()
                    .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
            })
            .ok_or(DISCOVERY_ERROR)?;
        let next = url.join(location).map_err(|_| DISCOVERY_ERROR)?;
        let next = checked_url(next.as_str(), allow_private)?;
        if next.origin() != url.origin() {
            return Err(DISCOVERY_ERROR);
        }
        url = next;
    }
    Err(DISCOVERY_ERROR)
}

async fn small_json<T: DeserializeOwned>(mut response: Response) -> Option<T> {
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|len| len > DOCUMENT_LIMIT as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > DOCUMENT_LIMIT - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).ok()
}

async fn discover_resource(
    http: &Client,
    resource: &Url,
    allow_private: bool,
) -> Result<(ResourceMetadata, Option<String>), Error> {
    let response = http
        .post(checked_url(resource.as_str(), allow_private)?)
        .header(header::ACCEPT, "application/json, text/event-stream")
        .json(&super::remote_mcp::initialize_message())
        .timeout(HTTP_TIMEOUT)
        .send()
        .await;
    let challenge = match response {
        Ok(response) if response.status() == StatusCode::UNAUTHORIZED => response
            .headers()
            .get_all(header::WWW_AUTHENTICATE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .filter_map(bearer_challenge)
            .max_by_key(|value| value.resource_metadata.is_some()),
        _ => None,
    }
    .unwrap_or_default();
    let candidates = if let Some(location) = challenge.resource_metadata {
        vec![checked_url(&location, allow_private)?]
    } else {
        let name = "oauth-protected-resource";
        let root = well_known(resource, name, "");
        let mut path = well_known(resource, name, resource.path().trim_end_matches('/'));
        path.set_query(resource.query());
        if path == root {
            vec![root]
        } else {
            vec![path, root]
        }
    };
    for candidate in candidates {
        if let Ok(response) = get(http, candidate, allow_private).await
            && let Some(metadata) = small_json::<ResourceMetadata>(response).await
        {
            if checked_url(&metadata.resource, allow_private)? != *resource {
                return Err(DISCOVERY_ERROR);
            }
            return Ok((metadata, challenge.scope));
        }
    }
    Err(DISCOVERY_ERROR)
}

async fn discover_server(
    http: &Client,
    issuer: &str,
    allow_private: bool,
) -> Result<ServerMetadata, Error> {
    let base = checked_url(issuer, allow_private)?;
    if base.query().is_some() {
        return Err(DISCOVERY_ERROR);
    }
    let path = base.path().trim_end_matches('/');
    let mut candidates = vec![
        well_known(&base, "oauth-authorization-server", path),
        well_known(&base, "openid-configuration", path),
    ];
    if !path.is_empty() {
        let mut appended = base.clone();
        appended.set_path(&format!("{path}/.well-known/openid-configuration"));
        candidates.push(appended);
    }
    for candidate in candidates {
        if let Ok(response) = get(http, candidate, allow_private).await
            && let Some(metadata) = small_json::<ServerMetadata>(response).await
        {
            if metadata.issuer != issuer
                || !metadata
                    .code_challenge_methods_supported
                    .iter()
                    .any(|method| method == "S256")
            {
                return Err(DISCOVERY_ERROR);
            }
            return Ok(metadata);
        }
    }
    Err(DISCOVERY_ERROR)
}

#[derive(Deserialize)]
struct DynamicClient {
    client_id: String,
    token_endpoint_auth_method: Option<TokenEndpointAuthMethod>,
}

async fn register(
    http: &Client,
    endpoint: Url,
    issuer: &str,
    redirect_uri: &str,
) -> Result<StaticOAuthClient, Error> {
    let response = http
        .post(endpoint)
        .timeout(HTTP_TIMEOUT)
        .json(&serde_json::json!({
            "client_name": "OwlSpace",
            "redirect_uris": [redirect_uri],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none"
        }))
        .send()
        .await
        .map_err(|_| Error::Invalid("connector OAuth client registration failed"))?;
    let client = small_json::<DynamicClient>(response)
        .await
        .filter(|client| {
            client_value(&client.client_id)
                && client.token_endpoint_auth_method.unwrap_or_default()
                    == TokenEndpointAuthMethod::None
        })
        .ok_or(Error::Invalid("connector OAuth client registration failed"))?;
    Ok(StaticOAuthClient {
        issuer: issuer.to_owned(),
        client_id: client.client_id,
        client_secret: None,
        token_endpoint_auth_method: TokenEndpointAuthMethod::None,
        scopes: None,
    })
}

impl Connectors {
    pub(crate) async fn oauth_start(
        &self,
        configuration: &Configuration,
        public_origin: &str,
    ) -> Result<Start, Error> {
        if configuration.auth_kind != ConnectorAuthKind::OAuth2 || !configuration.enabled {
            return Err(Error::Invalid(
                "enable an OAuth 2 connector before authorizing it",
            ));
        }
        let key = self.key.as_ref().ok_or(Error::Encryption)?;
        let static_client = stored(
            Some(key),
            &configuration.binding(),
            configuration.encrypted_secret.as_deref(),
        )?
        .and_then(Stored::into_static);
        let _permit = self.try_io_permit()?;
        tokio::time::timeout(
            DISCOVERY_TIMEOUT,
            self.discover_oauth(configuration, public_origin, static_client),
        )
        .await
        .map_err(|_| DISCOVERY_ERROR)?
    }

    async fn discover_oauth(
        &self,
        configuration: &Configuration,
        origin: &str,
        static_client: Option<StaticOAuthClient>,
    ) -> Result<Start, Error> {
        let resource = checked_url(&configuration.endpoint_url, self.allow_private_http)?;
        let (protected, challenged_scope) =
            discover_resource(&self.http, &resource, self.allow_private_http).await?;
        let issuer = match &static_client {
            Some(client) => protected
                .authorization_servers
                .iter()
                .find(|issuer| *issuer == &client.issuer),
            None => protected.authorization_servers.first(),
        }
        .ok_or(DISCOVERY_ERROR)?;
        let server = discover_server(&self.http, issuer, self.allow_private_http).await?;
        let mut authorization =
            checked_url(&server.authorization_endpoint, self.allow_private_http)?;
        let token_endpoint = checked_url(&server.token_endpoint, self.allow_private_http)?;
        // The issuer identifier is compared as an exact string (including a trailing slash).
        let issuer_hash = hex::encode(&sha256(issuer.as_bytes())[..16]);
        let redirect_uri = format!("{origin}{CALLBACK_PATH}/{issuer_hash}");
        let configured = static_client.is_some();
        let client = if let Some(client) = static_client {
            client
        } else {
            let endpoint = server.registration_endpoint.ok_or(Error::Invalid(
                "authorization server does not support dynamic registration; configure static OAuth client credentials",
            ))?;
            register(
                &self.http,
                checked_url(&endpoint, self.allow_private_http)?,
                issuer,
                &redirect_uri,
            )
            .await?
        };
        let scope = client
            .scopes
            .as_ref()
            .map(|scopes| scopes.join(" "))
            .or(challenged_scope)
            .or_else(|| join_scopes(&protected.scopes_supported));
        let state = rand::generate::<[u8; 32]>(&rand::SystemRandom::new())
            .map_err(|_| Error::Encryption)?
            .expose();
        let verifier = rand::generate::<[u8; 32]>(&rand::SystemRandom::new())
            .map_err(|_| Error::Encryption)?
            .expose();
        let pkce_verifier = URL_SAFE_NO_PAD.encode(verifier);
        let encoded_state = URL_SAFE_NO_PAD.encode(state);
        let challenge = URL_SAFE_NO_PAD.encode(sha256(pkce_verifier.as_bytes()));
        let params = [
            ("response_type", "code"),
            ("client_id", &client.client_id),
            ("redirect_uri", &redirect_uri),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", &encoded_state),
            ("resource", resource.as_str()),
        ];
        if authorization
            .query_pairs()
            .any(|(key, _)| key == "scope" || params.iter().any(|(name, _)| *name == key))
        {
            return Err(DISCOVERY_ERROR);
        }
        authorization.query_pairs_mut().extend_pairs(params);
        if let Some(scope) = &scope {
            authorization.query_pairs_mut().append_pair("scope", scope);
        }
        Ok(Start {
            authorization_url: authorization.into(),
            state_hash: sha256(&state),
            pending: Pending {
                pkce_verifier,
                issuer: issuer.clone(),
                issuer_hash,
                resource: resource.into(),
                token_endpoint: token_endpoint.into(),
                client,
                static_client: configured,
                redirect_uri,
                scope,
                require_iss: server.authorization_response_iss_parameter_supported,
                return_workspace_id: configuration.workspace_id,
            },
        })
    }

    pub(crate) async fn oauth_exchange(
        &self,
        pending: Pending,
        code: &str,
    ) -> Result<Exchanged, Error> {
        let response = self
            .token_request(
                &pending.client,
                &pending.token_endpoint,
                &pending.resource,
                vec![
                    ("grant_type", "authorization_code"),
                    ("code", code),
                    ("redirect_uri", &pending.redirect_uri),
                    ("code_verifier", &pending.pkce_verifier),
                ],
            )
            .await
            .ok_or(Error::Invalid("connector OAuth token exchange failed"))?;
        let mut bundle = Bundle {
            issuer: pending.issuer,
            resource: pending.resource,
            token_endpoint: pending.token_endpoint,
            client: pending.client,
            static_client: pending.static_client,
            access_token: String::new(),
            refresh_token: None,
            expires_at: None,
            scope: pending.scope,
        };
        bundle.apply(response);
        Ok(Exchanged(bundle))
    }

    async fn token_request<'a>(
        &self,
        client: &'a StaticOAuthClient,
        endpoint: &str,
        resource: &'a str,
        mut fields: Vec<(&'a str, &'a str)>,
    ) -> Option<TokenResponse> {
        let endpoint = checked_url(endpoint, self.allow_private_http).ok()?;
        let _resource = checked_url(resource, self.allow_private_http).ok()?;
        let mut request = self.http.post(endpoint).timeout(HTTP_TIMEOUT);
        fields.push(("resource", resource));
        match client.token_endpoint_auth_method {
            TokenEndpointAuthMethod::None => fields.push(("client_id", &client.client_id)),
            TokenEndpointAuthMethod::ClientSecretBasic => {
                request = request.basic_auth(
                    form_component(&client.client_id),
                    Some(form_component(client.client_secret.as_deref()?)),
                );
            }
            TokenEndpointAuthMethod::ClientSecretPost => {
                fields.extend([
                    ("client_id", client.client_id.as_str()),
                    ("client_secret", client.client_secret.as_deref()?),
                ]);
            }
        }
        let form = form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        let response = request
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form)
            .send()
            .await
            .ok()?;
        small_json::<TokenResponse>(response)
            .await
            .filter(|response| {
                response.token_type.eq_ignore_ascii_case("Bearer")
                    && !response.access_token.is_empty()
                    && response.access_token.len() <= 8192
                    && response.access_token.bytes().all(|b| b.is_ascii_graphic())
                    && response.refresh_token.as_deref().is_none_or(client_value)
                    && response.expires_in != Some(0)
            })
    }
}

pub(crate) struct Exchanged(pub(super) Bundle);

fn form_component(value: &str) -> String {
    form_urlencoded::Serializer::new(String::new())
        .append_key_only(value)
        .finish()
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    token_type: String,
    refresh_token: Option<String>,
    expires_in: Option<u32>,
    scope: Option<String>,
}
