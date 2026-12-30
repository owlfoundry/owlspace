use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use axum::http::{HeaderMap, StatusCode};
use base64::Engine as _;
use owlauth_client::{
    Client, ClientConfig, EmailProofMode, OwlAuthError, PendingLogin, ProviderKind, SessionTokens,
    StartLoginOptions, validate_callback,
};
use owlspace_types::{
    TenancyMode,
    auth::{
        OwlAuthEmailProofMode, OwlAuthLoginRequest, OwlAuthProjection, OwlAuthProjectionEvent,
        OwlAuthProviderKind, OwlAuthPublicConfig, OwlAuthPublicProvider, OwlAuthWebhook,
    },
};
use ring::{aead, hmac, signature};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use sqlx::{PgConnection, Postgres, Transaction};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::sync::Mutex;
use url::Url;
use uuid::Uuid;

use super::{
    AuthError, AuthService, B64, BOOTSTRAP_LOCK, ISOLATION, Result, Secret, advisory, hash,
    local::normalize_email,
    parse_origin, random,
    session::{
        IdleRenewal, PriorSession, SessionLive, VerifiedSession, clear_replaced_push,
        revoke_sessions,
    },
};
use crate::{
    authority::{Authority, AuthorityError, HumanCaller, OrgRole, lock_accounts, put_org_member},
    config::{ConfigError, SecretSource, SecretValue, ServerConfig},
    jobs::{collect_committed_wake, record_committed_wake},
    presence::{request_jobs, with_request_jobs},
};

pub(super) const CALLBACK: &str = "/api/browser/auth/owlauth/callback";
const HANDOFF_LIFETIME_SECONDS: u32 = 600;
const CALLBACK_RECOVERY_SECONDS: u32 = 1200;
pub(super) const PENDING_COOKIE_MAX_AGE: u32 = HANDOFF_LIFETIME_SECONDS + CALLBACK_RECOVERY_SECONDS;

/// Exactly one user selector for the single-Organization operator command.
pub enum OwnerSelector {
    Email(String),
    AccountId(Uuid),
    Subject(Uuid),
}

pub(super) struct OwlAuth {
    avatar_hosts: super::avatar::AvatarHosts,
    client: reqwest::Client,
    runtime: Client,
    public_config: Mutex<Option<(Instant, Option<OwlAuthPublicConfig>)>>,
    origin: Url,
    project_public_id: String,
    project_id: Uuid,
    app_id: String,
    application_id: Uuid,
    server_key: SecretValue,
    seal_key: aead::LessSafeKey,
    webhook_keys: Vec<hmac::Key>,
}

#[derive(Serialize, Deserialize)]
struct LoginState {
    state: String,
    verifier: String,
    expires: i64,
    #[serde(default)]
    return_to: Option<String>,
}

pub(super) enum CallbackFailure {
    Unrelated,
    InvalidPending,
    Cancelled,
    Expired,
    Unavailable,
    Failed,
}

impl CallbackFailure {
    pub(super) fn code(&self) -> &'static str {
        match self {
            Self::Unrelated | Self::InvalidPending | Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
            Self::Unavailable => "unavailable",
        }
    }

    pub(super) fn clear_pending(&self) -> bool {
        !matches!(self, Self::Unrelated)
    }
}

impl From<AuthError> for CallbackFailure {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::ProviderUnavailable => Self::Unavailable,
            _ => Self::Failed,
        }
    }
}

pub(super) struct ValidatedLogin {
    handoff_code: String,
    verifier: String,
    expires: i64,
    return_to: Option<String>,
}

impl ValidatedLogin {
    pub(super) fn ensure_fresh(&self) -> std::result::Result<(), CallbackFailure> {
        if self.expires <= OffsetDateTime::now_utc().unix_timestamp() {
            return Err(CallbackFailure::Expired);
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct ProviderTokens {
    access: String,
    refresh: String,
}

#[derive(Deserialize)]
struct JwtHeader {
    alg: String,
    typ: String,
    kid: String,
}

#[derive(Deserialize)]
struct AccessClaims {
    iss: String,
    aud: String,
    app_id: String,
    sub: Uuid,
    sid: Uuid,
    exp: i64,
    iat: i64,
    nbf: i64,
    #[serde(rename = "typ")]
    token_type: String,
}

struct CheckedTokens {
    tokens: ProviderTokens,
    claims: AccessClaims,
    access_expires: OffsetDateTime,
    session_expires: OffsetDateTime,
    idle_renewal_available: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RotationMode {
    Refresh,
    Renew,
}

enum RotationOutcome {
    Access(ProviderTokens),
    Activity(IdleRenewal),
}

struct RotationClaim {
    id: Uuid,
    deadline: OffsetDateTime,
    tokens: ProviderTokens,
    tx: Transaction<'static, Postgres>,
}

struct CurrentProjection {
    revision: i64,
    fields: OwlAuthProjection,
}

#[derive(Deserialize)]
struct Introspection {
    active: bool,
    project_id: Option<Uuid>,
    application_id: Option<Uuid>,
    user_id: Option<Uuid>,
    session_id: Option<Uuid>,
}

#[derive(Deserialize)]
struct ServerUser {
    project_id: Uuid,
    revision: i64,
    user_id: Uuid,
    status: String,
}

#[derive(Deserialize)]
struct ServerProjection {
    project_id: Uuid,
    application_id: Uuid,
    user_id: Uuid,
    revision: i64,
    #[serde(flatten)]
    fields: OwlAuthProjection,
}

impl OwlAuth {
    const PREVIOUS: &str = "OWLSPACE_OWLAUTH_PREVIOUS_WEBHOOK_SECRET";
    const WEBHOOK: &str = "OWLSPACE_OWLAUTH_WEBHOOK_SECRET";
    const ENC: &str = "OWLSPACE_OWLAUTH_ENCRYPTION_KEY";
    pub(super) fn new(config: &ServerConfig) -> Result<Self> {
        const ORIGIN: &str = "OWLSPACE_OWLAUTH_ORIGIN";
        let config = &config.owlauth;
        let configured_origin = required(config.origin.as_deref(), ORIGIN)?;
        let origin = parse_origin(configured_origin, ORIGIN)?;
        let avatar_hosts =
            super::avatar::AvatarHosts::new(config.avatar_allowed_hosts.as_deref(), &origin)?;
        let project_public_id = public_id(
            config.project_public_id.as_deref(),
            "OWLSPACE_OWLAUTH_PROJECT_PUBLIC_ID",
        )?;
        let app_id = public_id(config.app_id.as_deref(), "OWLSPACE_OWLAUTH_APP_ID")?;
        let publishable = resolve(
            config.publishable_key.as_ref(),
            "OWLSPACE_OWLAUTH_PUBLISHABLE_KEY",
        )?;
        let mut runtime = ClientConfig::new(
            configured_origin,
            &project_public_id,
            &app_id,
            publishable.expose(),
        );
        // Allow HTTP only when the deployment explicitly configured a loopback HTTP origin.
        runtime.allow_insecure_http = origin.scheme() == "http";
        runtime.timeout = Duration::from_secs(8);
        let runtime = Client::new(runtime).map_err(|_| ConfigError::InvalidEnv(ORIGIN))?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|_| AuthError::Internal)?;
        let key = key_bytes(
            &resolve(config.encryption_key.as_ref(), Self::ENC)?,
            Self::ENC,
        )?;
        let seal_key = aead::LessSafeKey::new(
            aead::UnboundKey::new(&aead::AES_256_GCM, &key).map_err(|_| AuthError::Internal)?,
        );
        let raw = key_bytes(
            &resolve(config.webhook_secret.as_ref(), Self::WEBHOOK)?,
            Self::WEBHOOK,
        )?;
        let mut webhook_keys = vec![hmac::Key::new(hmac::HMAC_SHA256, &raw)];
        if let Some(previous) = &config.previous_webhook_secret {
            let raw = key_bytes(&previous.resolve(Self::PREVIOUS)?, Self::PREVIOUS)?;
            webhook_keys.push(hmac::Key::new(hmac::HMAC_SHA256, &raw));
        }
        Ok(Self {
            avatar_hosts,
            client,
            origin,
            seal_key,
            webhook_keys,
            runtime,
            public_config: Mutex::new(None),
            project_public_id,
            project_id: uuid_setting(config.project_id.as_deref(), "OWLSPACE_OWLAUTH_PROJECT_ID")?,
            app_id,
            application_id: uuid_setting(
                config.application_id.as_deref(),
                "OWLSPACE_OWLAUTH_APPLICATION_ID",
            )?,
            server_key: resolve(config.server_key.as_ref(), "OWLSPACE_OWLAUTH_SERVER_KEY")?,
        })
    }

    pub(super) fn session_issuer(&self) -> (&str, &str) {
        (&self.project_public_id, &self.app_id)
    }

    pub(super) fn matches_session(&self, row: &SessionLive) -> bool {
        row.owlauth_project_id.as_ref() == Some(&self.project_public_id)
            && row.owlauth_app_id.as_ref() == Some(&self.app_id)
    }

    async fn profile_avatar(&self, profile: &OwlAuthProjection) -> super::avatar::AvatarUpdate {
        self.avatar_hosts
            .snapshot(profile.picture_url.as_deref())
            .await
    }

    fn path(&self, path: &str) -> Url {
        self.origin
            .join(path)
            .expect("pinned origin and fixed route path")
    }
    async fn config(&self) -> Result<OwlAuthPublicConfig> {
        // Hold the cache lock through a miss so only one request reaches OwlAuth.
        let mut cached = self.public_config.lock().await;
        if let Some((until, config)) = cached.as_ref()
            && *until > Instant::now()
        {
            return config.clone().ok_or(AuthError::ProviderUnavailable);
        }
        let config = self
            .runtime
            .get_config()
            .await
            .ok()
            .map(|config| OwlAuthPublicConfig {
                providers: config
                    .providers
                    .into_iter()
                    .map(|provider| OwlAuthPublicProvider {
                        key: provider.key,
                        display_name: provider.display_name,
                        kind: match provider.kind {
                            ProviderKind::Github => OwlAuthProviderKind::Github,
                            ProviderKind::Feishu => OwlAuthProviderKind::Feishu,
                            ProviderKind::Oidc => OwlAuthProviderKind::Oidc,
                        },
                        brand: provider.brand,
                    })
                    .collect(),
                email_proof_modes: config
                    .email_proof_modes
                    .into_iter()
                    .map(|mode| match mode {
                        EmailProofMode::Otp => OwlAuthEmailProofMode::Otp,
                        EmailProofMode::MagicLink => OwlAuthEmailProofMode::MagicLink,
                    })
                    .collect(),
            });
        // Coalesce waiting callers even when the upstream request fails.
        let ttl = Duration::from_secs(if config.is_some() { 60 } else { 5 });
        *cached = Some((Instant::now() + ttl, config.clone()));
        config.ok_or(AuthError::ProviderUnavailable)
    }

    async fn start(
        &self,
        callback: &str,
        return_to: Option<String>,
        options: StartLoginOptions<'_>,
    ) -> Result<(String, String)> {
        let response = self
            .runtime
            .start_login_with_options(callback, options)
            .await
            .map_err(|error| {
                // Without optional browser input all upstream login parameters come from Core.
                if (options.provider_key.is_some() || options.ui_locale.is_some())
                    && matches!(error.status, Some(400 | 422))
                    && matches!(error.code.as_str(), "invalid_request" | "invalid_input")
                {
                    AuthError::InvalidInput
                } else {
                    AuthError::ProviderUnavailable
                }
            })?;
        let expires = OffsetDateTime::parse(&response.expires_at, &Rfc3339)
            .map_err(|_| AuthError::ProviderUnavailable)?;
        let state = LoginState {
            state: response.state,
            verifier: response.pkce_verifier,
            expires: expires.unix_timestamp().min(
                OffsetDateTime::now_utc().unix_timestamp() + i64::from(HANDOFF_LIFETIME_SECONDS),
            ),
            return_to,
        };
        let url = Url::parse(&response.hosted_url).map_err(|_| AuthError::ProviderUnavailable)?;
        if url.origin() != self.origin.origin()
            || !url.path().starts_with("/auth/interactions/")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err(AuthError::ProviderUnavailable);
        }
        let pending = B64.encode(self.seal(callback.as_bytes(), &state)?);
        Ok((url.into(), pending))
    }

    fn validate_login(
        &self,
        callback: &str,
        pending: &str,
        query: &str,
    ) -> std::result::Result<ValidatedLogin, CallbackFailure> {
        if pending.len() > 3072 {
            return Err(CallbackFailure::InvalidPending);
        }
        let pending = B64
            .decode(pending)
            .map_err(|_| CallbackFailure::InvalidPending)?;
        let state: LoginState = self
            .open(callback.as_bytes(), pending)
            .map_err(|_| CallbackFailure::InvalidPending)?;
        let now = OffsetDateTime::now_utc().unix_timestamp();
        if now >= state.expires + i64::from(CALLBACK_RECOVERY_SECONDS) {
            return Err(CallbackFailure::InvalidPending);
        }
        if query.len() > 2048 {
            return Err(CallbackFailure::Unrelated);
        }
        let mut seen = HashSet::new();
        let mut reported_error = None;
        for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
            if name == "error" {
                reported_error = Some(value);
            }
            if !seen.insert(name) {
                return Err(CallbackFailure::Unrelated);
            }
        }
        if reported_error.is_some() && seen.contains("handoff_code") {
            return Err(CallbackFailure::Unrelated);
        }
        // Reconstitute the SDK validation inputs from the compact, sealed cookie.
        let pending = PendingLogin {
            hosted_url: String::new(),
            expires_at: String::new(),
            redirect_uri: callback.to_owned(),
            state: state.state,
            pkce_verifier: state.verifier,
        };
        let validated = validate_callback(&format!("{callback}?{query}"), &pending);
        let expired = OffsetDateTime::now_utc().unix_timestamp() >= state.expires;
        match (validated, reported_error.as_deref()) {
            (Ok(_), None) if expired => Err(CallbackFailure::Expired),
            (Ok(validated), None) => Ok(ValidatedLogin {
                handoff_code: validated.handoff_code,
                verifier: pending.pkce_verifier,
                expires: state.expires,
                return_to: state.return_to,
            }),
            // The SDK reports callback_error only after verifying the state binding.
            (Err(error), Some(reported)) if error.code == "callback_error" => Err(match reported {
                _ if expired => CallbackFailure::Expired,
                "expired" => CallbackFailure::Expired,
                "access_denied" => CallbackFailure::Cancelled,
                "provider_unavailable" => CallbackFailure::Unavailable,
                _ => CallbackFailure::Failed,
            }),
            _ => Err(CallbackFailure::Unrelated),
        }
    }

    async fn finish(&self, login: &ValidatedLogin) -> Result<(CheckedTokens, CurrentProjection)> {
        let reply = self
            .runtime
            .exchange_handoff_grant(&login.handoff_code, &login.verifier)
            .await
            .map_err(|error| runtime_error(&error))?;
        let checked = self
            .verify_tokens(reply.tokens, reply.idle_renewal_available)
            .await?;
        let user = self
            .runtime
            .current_user(&checked.tokens.access)
            .await
            .map_err(|error| runtime_error(&error))?;
        let subject = user
            .user_id
            .parse::<Uuid>()
            .map_err(|_| AuthError::Unauthorized)?;
        if subject != checked.claims.sub
            || user.projection.user_id != user.user_id
            || user.projection.revision <= 0
        {
            return Err(AuthError::Unauthorized);
        }
        let profile = CurrentProjection {
            revision: user.projection.revision,
            fields: OwlAuthProjection {
                display_name: user.projection.display_name,
                verified_email: user.projection.verified_email,
                picture_url: user.projection.picture_url,
                locale: user.projection.locale,
            },
        };
        Ok((checked, profile))
    }

    async fn verify_tokens(
        &self,
        reply: SessionTokens,
        idle_renewal_available: bool,
    ) -> Result<CheckedTokens> {
        if reply.token_type != "Bearer"
            || reply.access_token.len() > 4096
            || !(1..=4096).contains(&reply.refresh_token.len())
        {
            return Err(AuthError::Unauthorized);
        }
        let (signed, sig) = reply
            .access_token
            .rsplit_once('.')
            .ok_or(AuthError::Unauthorized)?;
        let (head, claims) = signed.split_once('.').ok_or(AuthError::Unauthorized)?;
        let head: JwtHeader = token_part(head)?;
        if head.alg != "EdDSA" || head.typ != "JWT" || head.kid.is_empty() {
            return Err(AuthError::Unauthorized);
        }
        let jwks = self
            .runtime
            .get_jwks()
            .await
            .map_err(|error| runtime_error(&error))?;
        let mut keys = jwks.keys.iter().filter(|key| key.kid == head.kid);
        let key = keys.next().ok_or(AuthError::Unauthorized)?;
        if keys.next().is_some()
            || key.alg != "EdDSA"
            || key.kty != "OKP"
            || key.crv != "Ed25519"
            || key.key_use != "sig"
        {
            return Err(AuthError::Unauthorized);
        }
        let public = B64.decode(&key.x).map_err(|_| AuthError::Unauthorized)?;
        let sig = B64.decode(sig).map_err(|_| AuthError::Unauthorized)?;
        signature::UnparsedPublicKey::new(&signature::ED25519, public)
            .verify(signed.as_bytes(), &sig)
            .map_err(|_| AuthError::Unauthorized)?;
        let claims: AccessClaims = token_part(claims)?;
        let issuer = self.path(&format!("/projects/{}", self.project_public_id));
        let now = OffsetDateTime::now_utc();
        let access_expires =
            OffsetDateTime::from_unix_timestamp(claims.exp).map_err(|_| AuthError::Unauthorized)?;
        let session_expires = OffsetDateTime::parse(&reply.session_expires_at, &Rfc3339)
            .map_err(|_| AuthError::Unauthorized)?;
        let latest = now.unix_timestamp() + 30;
        if claims.iss != issuer.as_str()
            || claims.aud != self.project_public_id
            || claims.app_id != self.app_id
            || claims.token_type != "access"
            || access_expires <= now
            || session_expires < access_expires
            || claims.iat > latest
            || claims.nbf > latest
        {
            return Err(AuthError::Unauthorized);
        }
        Ok(CheckedTokens {
            tokens: ProviderTokens {
                access: reply.access_token,
                refresh: reply.refresh_token,
            },
            claims,
            access_expires,
            session_expires,
            idle_renewal_available,
        })
    }

    fn seal(&self, context: &[u8], value: &impl Serialize) -> Result<Vec<u8>> {
        let nonce = random::<12>()?;
        let mut payload = serde_json::to_vec(value).map_err(|_| AuthError::Internal)?;
        self.seal_key
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(context),
                &mut payload,
            )
            .map_err(|_| AuthError::Internal)?;
        Ok([nonce.as_slice(), &payload].concat())
    }

    fn open<T: DeserializeOwned>(&self, context: &[u8], mut envelope: Vec<u8>) -> Result<T> {
        let (nonce, encrypted) = envelope
            .split_first_chunk_mut::<12>()
            .ok_or(AuthError::Internal)?;
        let plaintext = self
            .seal_key
            .open_in_place(
                aead::Nonce::assume_unique_for_key(*nonce),
                aead::Aad::from(context),
                encrypted,
            )
            .map_err(|_| AuthError::Internal)?;
        serde_json::from_slice(plaintext).map_err(|_| AuthError::Internal)
    }

    async fn rotate(
        &self,
        tokens: &ProviderTokens,
        mode: RotationMode,
    ) -> Result<Option<CheckedTokens>> {
        let reply = match mode {
            RotationMode::Refresh => self.runtime.refresh_grant(&tokens.refresh).await,
            RotationMode::Renew => self.runtime.renew(&tokens.refresh).await,
        };
        let reply = match reply {
            Ok(reply) => reply,
            // A trusted ingress can explicitly attest that this request never reached
            // Runtime. No other error proves that the refresh generation is untouched.
            Err(error) if error.status == Some(429) && error.code == "request_not_forwarded" => {
                return Ok(None);
            }
            Err(error) => return Err(runtime_error(&error)),
        };
        self.verify_tokens(reply.tokens, reply.idle_renewal_available)
            .await
            .map(Some)
    }

    async fn introspect_access(
        &self,
        token: &str,
        subject: Uuid,
        provider_session: Uuid,
    ) -> Result<()> {
        let outcome: Introspection = read_json(
            self.client
                .post(self.path(&format!(
                    "/v1/projects/{}/tokens/introspect",
                    self.project_id
                )))
                .bearer_auth(self.server_key.expose())
                .json(&json!({ "token": token, "expected_application_id": self.app_id })),
        )
        .await?;
        if outcome.active
            && outcome.project_id == Some(self.project_id)
            && outcome.application_id == Some(self.application_id)
            && outcome.user_id == Some(subject)
            && outcome.session_id == Some(provider_session)
        {
            Ok(())
        } else {
            Err(AuthError::Unauthorized)
        }
    }

    fn verify_webhook(&self, headers: &HeaderMap, raw: &[u8], now: i64) -> Result<Uuid> {
        let id = header(headers, "owlauth-webhook-id")?;
        let event = id.parse::<Uuid>().map_err(|_| AuthError::Unauthorized)?;
        let timestamp = header(headers, "owlauth-webhook-timestamp")?;
        if now.abs_diff(
            timestamp
                .parse::<i64>()
                .map_err(|_| AuthError::Unauthorized)?,
        ) > 300
        {
            return Err(AuthError::Unauthorized);
        }
        let signatures = header(headers, "owlauth-webhook-signature")?;
        if signatures.len() > 192 {
            return Err(AuthError::Unauthorized);
        }
        let signed = [timestamp.as_bytes(), b".", id.as_bytes(), b".", raw].concat();
        let valid = signatures
            .split(',')
            .filter_map(|part| B64.decode(part.trim().strip_prefix("v1=")?).ok())
            .any(|tag| {
                self.webhook_keys
                    .iter()
                    .any(|key| hmac::verify(key, &signed, &tag).is_ok())
            });
        if valid {
            Ok(event)
        } else {
            Err(AuthError::Unauthorized)
        }
    }

    async fn recovery_profile(&self, subject: Uuid) -> Result<(i64, ServerProjection)> {
        let before = self.active_security_revision(subject).await?;
        let projection: ServerProjection = read_json(
            self.client
                .get(self.path(&format!(
                    "/v1/projects/{}/applications/{}/users/{subject}",
                    self.project_id, self.application_id
                )))
                .bearer_auth(self.server_key.expose()),
        )
        .await?;
        if projection.project_id != self.project_id
            || projection.application_id != self.application_id
            || projection.user_id != subject
            || projection.revision < 1
        {
            return Err(AuthError::OwnerNotFound);
        }
        if before != self.active_security_revision(subject).await? {
            return Err(AuthError::OwnerNotFound);
        }
        Ok((before, projection))
    }
    async fn active_security_revision(&self, subject: Uuid) -> Result<i64> {
        let user: ServerUser = read_json(
            self.client
                .get(self.path(&format!("/v1/projects/{}/users/{subject}", self.project_id)))
                .bearer_auth(self.server_key.expose()),
        )
        .await?;
        if user.project_id != self.project_id
            || user.user_id != subject
            || user.status != "active"
            || user.revision < 1
        {
            return Err(AuthError::OwnerNotFound);
        }
        Ok(user.revision)
    }
}

pub(super) struct ProviderReactivation {
    project: String,
    application: String,
    security_revision: i64,
    projection: ServerProjection,
    avatar: super::avatar::AvatarUpdate,
}

impl ProviderReactivation {
    pub(super) fn binding(&self) -> (&str, Uuid) {
        (&self.project, self.projection.user_id)
    }

    pub(super) async fn check_floor(&self, db: &mut PgConnection) -> Result<()> {
        let current: Option<(i64, bool, i64)> = sqlx::query_as(
            "SELECT revision, disabled, disabled_revision FROM projection_revisions
            WHERE (project_id, app_id, subject) = ($1, $2, $3)",
        )
        .bind(&self.project)
        .bind(&self.application)
        .bind(self.projection.user_id)
        .fetch_optional(db)
        .await?;
        let proven = self.projection.revision;
        if self.security_revision < 1
            || current.is_some_and(|(revision, disabled, floor)| {
                revision > proven || floor > proven || (disabled && revision == proven)
            })
        {
            return Err(AuthError::Conflict);
        }
        Ok(())
    }

    pub(super) async fn apply_projection(
        &self,
        db: &mut PgConnection,
        account: Uuid,
    ) -> Result<()> {
        // Fence delayed disable webhooks with the Application projection revision,
        // which is distinct from the user security revision sampled around the read.
        sqlx::query("INSERT INTO projection_revisions (project_id, app_id, subject, revision, disabled, disabled_revision)
            VALUES ($1,$2,$3,$4,false,$4)
            ON CONFLICT (project_id, app_id, subject) DO UPDATE
            SET revision = excluded.revision, disabled = false,
                disabled_revision = GREATEST(projection_revisions.disabled_revision, excluded.revision)")
            .bind(&self.project).bind(&self.application).bind(self.projection.user_id).bind(self.projection.revision).execute(&mut *db).await?;
        update_attributes(db, account, &self.projection.fields).await?;
        self.avatar.apply(db, account, false).await
    }
}

fn is_surface_open(relative: &str) -> bool {
    relative.strip_prefix("open/").is_some_and(|id| {
        !id.is_empty()
            && id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    })
}

#[cfg(test)]
#[test]
fn surface_open_requires_one_literal_ascii_segment() {
    assert!(is_surface_open("open/extension-7"));
    for path in [
        "open/",
        "open/Upper",
        "open/é",
        "open/%62",
        "open/id%2fother",
        "open/id/",
        "open/../id",
        "open/id?",
        "open/id#",
        "open/id\\other",
        "//open/id",
        "https://host/open/id",
        "open/id\n",
    ] {
        assert!(!is_surface_open(path), "{path:?}");
    }
}

impl AuthService {
    pub(super) async fn prepare_provider_reactivation(
        &self,
        project: String,
        subject: Uuid,
    ) -> Result<ProviderReactivation> {
        let provider = self
            .state
            .owlauth
            .as_deref()
            .filter(|provider| provider.project_public_id == project)
            .ok_or(AuthError::ProviderUnavailable)?;
        let (security_revision, projection) =
            provider
                .recovery_profile(subject)
                .await
                .map_err(|error| match error {
                    AuthError::OwnerNotFound => AuthError::Conflict,
                    error => error,
                })?;
        let avatar = provider
            .avatar_hosts
            .snapshot(projection.fields.picture_url.as_deref())
            .await;
        Ok(ProviderReactivation {
            avatar,
            project,
            application: provider.app_id.clone(),
            security_revision,
            projection,
        })
    }

    pub(super) async fn lock_reactivation_subject(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        proof: &ProviderReactivation,
    ) -> Result<()> {
        let provider = self
            .state
            .owlauth
            .as_deref()
            .filter(|provider| {
                provider.project_public_id == proof.project
                    && provider.app_id == proof.application
                    && provider.project_id == proof.projection.project_id
                    && provider.application_id == proof.projection.application_id
            })
            .ok_or(AuthError::ProviderUnavailable)?;
        lock_subject(tx, provider, proof.projection.user_id).await
    }

    fn provider(&self) -> Result<&OwlAuth> {
        self.state.owlauth.as_deref().ok_or(AuthError::NotFound)
    }

    fn owlauth_return_to(&self, target: &str) -> Option<String> {
        const MAX_RETURN_TO: usize = 2048;
        if target.len() > MAX_RETURN_TO
            || target
                .bytes()
                .any(|b| !(b'!'..=b'~').contains(&b) || matches!(b, b'\\' | b'#'))
        {
            return None;
        }
        let relative = target.strip_prefix(self.state.base_path.as_ref())?;
        let validated = if relative
            .strip_prefix("invite/")
            .is_some_and(|token| token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            target.to_owned()
        } else {
            super::oauth::consent_return_to(self, relative)
                .or_else(|| is_surface_open(relative).then(|| target.to_owned()))?
        };
        (validated.len() <= MAX_RETURN_TO).then_some(validated)
    }

    pub(super) async fn owlauth_config(&self) -> Result<OwlAuthPublicConfig> {
        self.provider()?.config().await
    }

    pub(super) async fn start_owlauth(
        &self,
        input: &OwlAuthLoginRequest,
    ) -> Result<(String, String)> {
        self.provider()?
            .start(
                &format!("{}{CALLBACK}", self.state.origin),
                input
                    .return_to
                    .as_deref()
                    .and_then(|path| self.owlauth_return_to(path)),
                StartLoginOptions {
                    provider_key: input.provider_key.as_deref(),
                    ui_locale: input.ui_locale.as_deref(),
                },
            )
            .await
    }

    pub(super) async fn logout_provider_session(
        &self,
        session: &VerifiedSession,
        row: SessionLive,
    ) {
        let (Some(provider), Some(sealed)) = (&self.state.owlauth, row.provider_tokens) else {
            return;
        };
        // Local revocation is already committed; upstream availability cannot prevent logout.
        if let Ok(tokens) = provider.open::<ProviderTokens>(session.id.as_bytes(), sealed) {
            let _ = provider.runtime.logout(&tokens.access).await;
        }
    }

    pub(super) fn validate_owlauth_callback(
        &self,
        pending: &str,
        query: &str,
    ) -> std::result::Result<ValidatedLogin, CallbackFailure> {
        self.provider()
            .map_err(|_| CallbackFailure::Unrelated)?
            .validate_login(&format!("{}{CALLBACK}", self.state.origin), pending, query)
    }

    pub(super) async fn finish_owlauth(
        &self,
        login: ValidatedLogin,
        prior: Option<PriorSession>,
    ) -> Result<(Secret, Uuid, OffsetDateTime, String)> {
        let provider = self.provider()?;
        let (checked, profile) = provider.finish(&login).await?;
        let subject = checked.claims.sub;
        let avatar = provider.profile_avatar(&profile.fields).await;
        let mut tx = self.begin().await?;
        lock_subject(&mut tx, provider, subject).await?;
        let revision = projection_revision(&mut tx, provider, subject).await?;
        if revision.is_some_and(|(revision, disabled)| {
            profile.revision < revision || (disabled && profile.revision == revision)
        }) {
            return Err(AuthError::Unauthorized);
        }
        let bound = bound_account(&mut tx, provider, subject).await?;
        let advance_profile = revision.is_none_or(|(revision, _)| profile.revision > revision);
        let (account, created_org) = if let Some(account) = bound {
            lock_accounts(&mut tx, &[account, prior.map_or(account, |(id, _)| id)]).await?;
            crate::authority::active_account(&mut tx, account)
                .await
                .map_err(|error| match error {
                    AuthorityError::Denied => AuthError::Unauthorized,
                    error => error.into(),
                })?;
            if advance_profile {
                update_attributes(&mut tx, account, &profile.fields).await?;
            }
            (account, None)
        } else {
            if let Some((prior_account, _)) = prior {
                // The account created below is private to this transaction.
                lock_accounts(&mut tx, &[prior_account]).await?;
            }
            if self.state.local_password.enabled() {
                advisory(&mut tx, BOOTSTRAP_LOCK).await?;
            }
            let (email, name) = attributes(&profile.fields);
            let account = Authority::register_account(&mut tx, email.as_deref(), name).await?;
            sqlx::query(
                "INSERT INTO identity_bindings (project_id, subject, account_id) VALUES ($1,$2,$3)",
            )
            .bind(&provider.project_public_id)
            .bind(subject)
            .bind(account)
            .execute(&mut *tx)
            .await?;
            let org = if self.state.tenancy == TenancyMode::MultiOrganization {
                match self
                    .authority
                    .create_organization(
                        &mut tx,
                        HumanCaller {
                            account_id: account,
                        },
                        name,
                    )
                    .await
                {
                    Ok(org) => Some(org),
                    Err(error) => {
                        return Err(self.rollback_authority_error(tx, None, error.into()).await);
                    }
                }
            } else {
                None
            };
            (account, org)
        };
        avatar
            .apply(&mut tx, account, bound.is_some() && !advance_profile)
            .await?;
        record_projection(&mut tx, provider, subject, profile.revision, false).await?;
        let secret = Secret::mint()?;
        let envelope = provider.seal(secret.id.as_bytes(), &checked.tokens)?;
        let expires_at = sqlx::query_scalar(
            "WITH issued AS MATERIALIZED (SELECT clock_timestamp() AS at),
             bounds AS (SELECT at, LEAST($10, at + interval '168 hours') AS expiry FROM issued)
             INSERT INTO bff_sessions (id, account_id, verifier, owlauth_project_id, owlauth_subject,
                 owlauth_app_id, provider_session_id, provider_tokens, provider_access_expires_at,
                 expires_at, provider_renew_after)
             SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,expiry,
                 CASE WHEN $11 THEN at + LEAST(interval '2 minutes', (expiry - at) / 4) END
             FROM bounds WHERE expiry > at RETURNING expires_at",
        )
        .bind(secret.id).bind(account).bind(secret.verifier().as_slice()).bind(&provider.project_public_id).bind(subject)
        .bind(&provider.app_id).bind(checked.claims.sid).bind(envelope).bind(checked.access_expires).bind(checked.session_expires)
        .bind(checked.idle_renewal_available)
        .fetch_optional(&mut *tx).await?.ok_or(AuthError::Unauthorized)?;
        clear_replaced_push(&mut tx, prior).await?;
        tx.commit().await?;
        if let Some(org) = created_org {
            self.publish_organization_created(org).await;
        }
        let return_to = login
            .return_to
            .and_then(|path| self.owlauth_return_to(&path))
            .unwrap_or_else(|| self.state.base_path.to_string());
        Ok((secret, account, expires_at, return_to))
    }

    pub(super) async fn introspect(
        &self,
        session: &VerifiedSession,
        row: SessionLive,
    ) -> Result<()> {
        let provider = self.provider()?;
        let subject = row.owlauth_subject.ok_or(AuthError::Internal)?;
        let sid = row.provider_session_id.ok_or(AuthError::Internal)?;
        let tokens = if row
            .provider_access_expires_at
            .is_some_and(|expiry| expiry > OffsetDateTime::now_utc())
        {
            provider.open(
                session.id.as_bytes(),
                row.provider_tokens.ok_or(AuthError::Internal)?,
            )?
        } else {
            match self
                .rotate_owlauth_session(session, RotationMode::Refresh)
                .await?
            {
                RotationOutcome::Access(tokens) => tokens,
                RotationOutcome::Activity(_) => return Err(AuthError::Internal),
            }
        };
        provider
            .introspect_access(&tokens.access, subject, sid)
            .await
    }

    pub(super) async fn renew_owlauth_session(
        &self,
        session: &VerifiedSession,
    ) -> Result<IdleRenewal> {
        match self
            .rotate_owlauth_session(session, RotationMode::Renew)
            .await?
        {
            RotationOutcome::Activity(renewal) => Ok(renewal),
            RotationOutcome::Access(_) => Err(AuthError::Internal),
        }
    }

    async fn rotate_owlauth_session(
        &self,
        session: &VerifiedSession,
        mode: RotationMode,
    ) -> Result<RotationOutcome> {
        let provider = self.provider()?;
        let mut tx = crate::migrations::begin_measured(&self.state.pool, ISOLATION).await?;
        lock_accounts(&mut tx, &[session.account_id()]).await?;
        let row = self.check_session(&mut tx, session, false).await?;
        if mode == RotationMode::Renew {
            let Some(after) = row.provider_renew_after else {
                return Ok(RotationOutcome::Activity(IdleRenewal::default()));
            };
            let after = after.max(row.provider_rotation_backoff_until.unwrap_or(after));
            if row.refresh_claim.is_some() || after > row.observed_at {
                let wait = if row.refresh_claim.is_some() {
                    1000
                } else {
                    renewal_wait_ms(after, row.observed_at)
                };
                return Ok(defer_renewal(wait));
            }
        }
        let old = provider.open(
            session.id.as_bytes(),
            row.provider_tokens.ok_or(AuthError::Internal)?,
        )?;
        if mode == RotationMode::Refresh {
            if row
                .provider_access_expires_at
                .is_some_and(|expiry| expiry > row.observed_at)
            {
                return Ok(RotationOutcome::Access(old));
            }
            if row.refresh_claim.is_some()
                || row
                    .provider_rotation_backoff_until
                    .is_some_and(|until| until > row.observed_at)
            {
                return Err(AuthError::ProviderUnavailable);
            }
        }
        let claim = Uuid::new_v4();
        let refresh_deadline: OffsetDateTime = sqlx::query_scalar(
            "UPDATE bff_sessions
             SET refresh_claim = $3, refresh_deadline = clock_timestamp() + interval '30 seconds'
             WHERE (account_id, id) = ($1, $2) AND revoked_at IS NULL
               AND expires_at > clock_timestamp() AND refresh_claim IS NULL
             RETURNING refresh_deadline",
        )
        .bind(session.account_id())
        .bind(session.id)
        .bind(claim)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AuthError::Unauthorized)?;
        // Cap only carriers governed by the BFF lifetime, so settling this claim cannot
        // erase a shorter independent deadline. All carriers also check the live claim.
        sqlx::query(
            "UPDATE ws_connections SET authority_expires_at = $4
            WHERE (account_id, bff_session_id) = ($1, $2) AND authority_expires_at = $3
              AND authority_expires_at > $4 AND kick_requested_at IS NULL",
        )
        .bind(session.account_id())
        .bind(session.id)
        .bind(row.expires_at)
        .bind(refresh_deadline)
        .execute(&mut *tx)
        .await?;
        let claim = RotationClaim {
            id: claim,
            deadline: refresh_deadline.min(row.expires_at),
            tokens: old,
            tx,
        };
        if mode == RotationMode::Refresh {
            return self.run_provider_rotation(session, mode, claim).await;
        }

        // A foreground page can disappear after dispatch. Only the owner of an admitted
        // renewal gets a bounded task. It owns commit too, so cancellation cannot strand
        // a committed claim before the sole upstream attempt has even started.
        let auth = self.clone();
        let session = session.clone();
        let jobs = request_jobs();
        let (result, wake) = tokio::spawn(async move {
            let run = Box::pin(auth.run_provider_rotation(&session, mode, claim));
            let work = async {
                if let Some(jobs) = jobs {
                    with_request_jobs(jobs, run).await
                } else {
                    run.await
                }
            };
            let (result, wake) =
                collect_committed_wake(tokio::time::timeout(Duration::from_secs(30), work)).await;
            if let (Some(scheduler), Some(deadline)) = (&auth.state.scheduler_wake, wake) {
                scheduler.arm_earlier(deadline);
            }
            (result.unwrap_or(Err(AuthError::ProviderUnavailable)), wake)
        })
        .await
        .map_err(|_| AuthError::ProviderUnavailable)?;
        if let Some(deadline) = wake {
            record_committed_wake(deadline);
        }
        result
    }

    async fn run_provider_rotation(
        &self,
        session: &VerifiedSession,
        mode: RotationMode,
        claim: RotationClaim,
    ) -> Result<RotationOutcome> {
        let provider = self.provider()?;
        claim.tx.commit().await?;
        record_committed_wake(claim.deadline);
        if mode == RotationMode::Renew
            && let Some(wake) = &self.state.scheduler_wake
        {
            wake.arm_earlier(claim.deadline);
        }
        if claim.deadline <= OffsetDateTime::now_utc() {
            return Err(AuthError::Unauthorized);
        }
        let outcome = provider.rotate(&claim.tokens, mode).await;
        self.finish_provider_rotation(session, provider, claim.id, mode, outcome)
            .await
    }

    async fn finish_provider_rotation(
        &self,
        session: &VerifiedSession,
        provider: &OwlAuth,
        claim: Uuid,
        mode: RotationMode,
        outcome: Result<Option<CheckedTokens>>,
    ) -> Result<RotationOutcome> {
        let mut tx = self.begin().await?;
        lock_accounts(&mut tx, &[session.account_id()]).await?;
        let row = self.check_session(&mut tx, session, false).await?;
        let deadline = row
            .refresh_deadline
            .filter(|_| row.refresh_claim == Some(claim))
            .ok_or(AuthError::Unauthorized)?;
        let claim_expiry = deadline.min(row.expires_at);
        let (expires, after, now, result) = match outcome {
            Ok(Some(rotated))
                if row.provider_session_id == Some(rotated.claims.sid)
                    && row.owlauth_subject == Some(rotated.claims.sub) =>
            {
                let envelope = provider.seal(session.id.as_bytes(), &rotated.tokens)?;
                let (expires, after, now) =
                    store_provider_rotation(&mut tx, session, claim, mode, &rotated, envelope)
                        .await?;
                (expires, after, now, Some(rotated.tokens))
            }
            Ok(None) => {
                let (expires, after, now) = sqlx::query_as(
                    "WITH time AS MATERIALIZED (SELECT clock_timestamp() AS at)
                     UPDATE bff_sessions SET refresh_claim = NULL, refresh_deadline = NULL,
                         provider_rotation_backoff_until = time.at + interval '60 seconds'
                     FROM time WHERE (account_id, id, refresh_claim) = ($1, $2, $3)
                         AND revoked_at IS NULL AND expires_at > time.at AND refresh_deadline > time.at
                     RETURNING expires_at, provider_rotation_backoff_until, time.at",
                )
                .bind(session.account_id()).bind(session.id).bind(claim)
                .fetch_optional(&mut *tx).await?.ok_or(AuthError::Unauthorized)?;
                (expires, after, now, None)
            }
            error => {
                let changes =
                    revoke_sessions(&mut tx, session.account_id(), Some(session.id)).await?;
                changes.commit(tx).await?;
                record_committed_wake(OffsetDateTime::now_utc());
                return Err(match mode {
                    RotationMode::Refresh => error.err().unwrap_or(AuthError::Unauthorized),
                    RotationMode::Renew => AuthError::Unauthorized,
                });
            }
        };
        // Restore carriers still governed by the claim. Preserve expired and kicked
        // carriers, and only shorten unrelated deadlines when the session shrinks.
        let updated = sqlx::query(
            "UPDATE ws_connections SET authority_expires_at = CASE WHEN authority_expires_at = $3
                 THEN $4 ELSE LEAST(authority_expires_at, $4) END
             WHERE (account_id, bff_session_id) = ($1, $2) AND kick_requested_at IS NULL
               AND authority_expires_at > clock_timestamp()
               AND (state <> 'pending' OR pending_expires_at > clock_timestamp())
               AND (authority_expires_at = $3 OR authority_expires_at > $4)",
        )
        .bind(session.account_id())
        .bind(session.id)
        .bind(claim_expiry)
        .bind(expires)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        if updated != 0 {
            record_committed_wake(expires);
        }
        match (mode, result) {
            (RotationMode::Refresh, Some(tokens)) => Ok(RotationOutcome::Access(tokens)),
            (RotationMode::Refresh, None) => Err(AuthError::ProviderUnavailable),
            (RotationMode::Renew, Some(_)) => Ok(RotationOutcome::Activity(IdleRenewal {
                cookie_expires_at: Some(expires),
                retry_after_ms: after.map(|after| renewal_wait_ms(after, now)),
            })),
            (RotationMode::Renew, None) => Ok(defer_renewal(
                after.map_or(60_000, |after| renewal_wait_ms(after, now)),
            )),
        }
    }

    pub(super) async fn accept_webhook(&self, headers: &HeaderMap, raw: &[u8]) -> Result<()> {
        let provider = self.provider()?;
        let id =
            provider.verify_webhook(headers, raw, OffsetDateTime::now_utc().unix_timestamp())?;
        let payload: OwlAuthWebhook =
            serde_json::from_slice(raw).map_err(|_| AuthError::Invalid)?;
        let disabled = matches!(payload, OwlAuthWebhook::Disabled(_));
        let event = match payload {
            // OwlAuth's test payload omits Project and uses the internal Application UUID.
            OwlAuthWebhook::Test {
                event_id,
                application_id,
            } if event_id == id && application_id == provider.application_id => None,
            OwlAuthWebhook::Test { .. } => return Err(AuthError::Unauthorized),
            OwlAuthWebhook::Created(event)
            | OwlAuthWebhook::Updated(event)
            | OwlAuthWebhook::Disabled(event) => {
                if !event_matches(&event, provider, id) {
                    return Err(AuthError::Unauthorized);
                }
                Some(event)
            }
        };
        let avatar = match event.as_ref() {
            Some(event) if !disabled => {
                provider
                    .avatar_hosts
                    .snapshot(event.projection.picture_url.as_deref())
                    .await
            }
            _ => super::avatar::AvatarUpdate::Unavailable,
        };
        let mut tx = self.begin().await?;
        let mut effects = None;
        let receipt = sqlx::query("INSERT INTO webhook_receipts (project_id, app_id, event_id) VALUES ($1,$2,$3) ON CONFLICT DO NOTHING")
            .bind(&provider.project_public_id).bind(&provider.app_id).bind(id).execute(&mut *tx).await?;
        if receipt.rows_affected() == 1
            && let Some(event) = event
        {
            lock_subject(&mut tx, provider, event.user_id).await?;
            if projection_revision(&mut tx, provider, event.user_id)
                .await?
                .is_some_and(|(revision, _)| event.projection_revision.saturating_sub(revision) > 1)
            {
                tracing::warn!(subject = %event.user_id, revision = event.projection_revision, "OwlAuth projection revision gap");
            }
            let applied = if disabled {
                record_disable(&mut tx, provider, event.user_id, event.projection_revision).await?
            } else {
                record_projection(
                    &mut tx,
                    provider,
                    event.user_id,
                    event.projection_revision,
                    false,
                )
                .await?
            };
            if applied
                && let Some(account) = bound_account(&mut tx, provider, event.user_id).await?
            {
                lock_accounts(&mut tx, &[account]).await?;
                if disabled {
                    if self.state.tenancy == TenancyMode::SingleOrganization
                        && let Some(org) = self.authority.fixed_organization(&mut tx).await?
                    {
                        self.authority
                            .lock_org_exclusive(&mut tx, org.organization_id)
                            .await?;
                    }
                    // Newer profile events do not restore local admission. Revoke even
                    // when a newer profile arrived first, without rolling its fields back.
                    effects = Some(self.apply_upstream_disable(&mut tx, account).await?);
                } else {
                    update_attributes(&mut tx, account, &event.projection).await?;
                    let active: bool =
                        sqlx::query_scalar("SELECT status = 'active' FROM accounts WHERE id = $1")
                            .bind(account)
                            .fetch_one(&mut *tx)
                            .await?;
                    if active {
                        avatar.apply(&mut tx, account, false).await?;
                    }
                }
            }
        }
        if let Some(effects) = effects {
            effects.commit(tx, self).await?;
        } else {
            tx.commit().await?;
        }
        Ok(())
    }

    /// Assign the fixed Organization owner from a verified OwlAuth binding.
    /// # Errors
    /// Rejects invalid mode, missing/ambiguous selectors, or a still-disabled upstream user.
    pub async fn grant_owner(&self, selector: OwnerSelector) -> Result<Uuid> {
        let provider = self.provider()?;
        if self.state.tenancy != TenancyMode::SingleOrganization {
            return Err(AuthorityError::Tenancy.into());
        }
        let selector = match selector {
            OwnerSelector::Email(email) => OwnerSelector::Email(normalize_email(&email)?),
            selector => selector,
        };
        let (account, subject, disabled) =
            select_owner(&mut *self.state.pool.acquire().await?, provider, &selector).await?;
        let recovered = if disabled {
            Some(self.prepare_reactivation(account).await?)
        } else {
            None
        };
        let mut tx = self.begin().await?;
        lock_subject(&mut tx, provider, subject).await?;
        lock_accounts(&mut tx, &[account]).await?;
        // Serialize operator grants for different subjects during first Organization creation.
        advisory(&mut tx, BOOTSTRAP_LOCK).await?;
        let (current, current_subject, now_disabled) =
            select_owner(&mut tx, provider, &selector).await?;
        if (current, current_subject) != (account, subject) {
            return Err(AuthError::OwnerNotFound);
        }
        let effects = if now_disabled {
            let proof = recovered.ok_or(AuthError::OwnerNotFound)?;
            // Fixed membership writers serialize before Workspace carrier and work fences.
            if let Some(org) = self.authority.fixed_organization(&mut tx).await? {
                self.authority
                    .lock_org_exclusive(&mut tx, org.organization_id)
                    .await?;
            }
            Some(self.restore_locked_account(&mut tx, account, proof).await?)
        } else {
            None
        };
        if let Some(org) = self.authority.fixed_organization(&mut tx).await? {
            self.authority
                .lock_org_exclusive(&mut tx, org.organization_id)
                .await?;
            if crate::authority::org_role(&mut tx, org.organization_id, account).await?
                != Some(OrgRole::Owner)
            {
                self.authority
                    .check_organization_owner(&mut tx, org.organization_id, account)
                    .await?;
                put_org_member(&mut tx, org.organization_id, account, OrgRole::Owner).await?;
            }
        } else {
            self.authority
                .bootstrap_single(&mut tx, account, "OwlSpace")
                .await?;
        }
        if let Some(effects) = effects {
            effects.commit(tx, self).await?;
        } else {
            tx.commit().await?;
        }
        Ok(account)
    }
}

async fn select_owner(
    db: &mut PgConnection,
    provider: &OwlAuth,
    selector: &OwnerSelector,
) -> Result<(Uuid, Uuid, bool)> {
    let (account, subject, email) = match selector {
        OwnerSelector::AccountId(id) => (Some(*id), None, None),
        OwnerSelector::Subject(id) => (None, Some(*id), None),
        OwnerSelector::Email(email) => (None, None, Some(email)),
    };
    let rows: Vec<(Uuid, Option<Uuid>, bool, bool)> = sqlx::query_as(
        "SELECT a.id, b.subject, a.status = 'disabled', a.disabled_by_owlauth FROM accounts a
        LEFT JOIN identity_bindings b ON b.account_id = a.id AND b.project_id = $1
        WHERE a.id = $2 OR b.subject = $3 OR a.email = $4 LIMIT 2",
    )
    .bind(&provider.project_public_id)
    .bind(account)
    .bind(subject)
    .bind(email)
    .fetch_all(db)
    .await?;
    match rows.as_slice() {
        [(account, Some(subject), disabled, recoverable)] if !disabled || *recoverable => {
            Ok((*account, *subject, *disabled))
        }
        [_, _, ..] => Err(AuthError::AmbiguousOwnerEmail),
        _ => Err(AuthError::OwnerNotFound),
    }
}

fn event_matches(event: &OwlAuthProjectionEvent, provider: &OwlAuth, id: Uuid) -> bool {
    event.event_id == id
        && event.project_id == provider.project_public_id
        && event.application_id == provider.app_id
        && event.projection_schema == 1
        && event.projection_revision > 0
        && event.user_revision > 0
}

fn attributes(profile: &OwlAuthProjection) -> (Option<String>, &str) {
    let email = profile
        .verified_email
        .as_deref()
        .and_then(|email| normalize_email(email).ok());
    let name = profile
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty() && name.len() <= 200 && !name.contains('\0'))
        .unwrap_or("OwlAuth user");
    (email, name)
}

async fn update_attributes(
    db: &mut PgConnection,
    account: Uuid,
    profile: &OwlAuthProjection,
) -> Result<()> {
    let (email, name) = attributes(profile);
    sqlx::query("UPDATE accounts SET email = $2, display_name = $3 WHERE id = $1")
        .bind(account)
        .bind(email)
        .bind(name)
        .execute(db)
        .await?;
    Ok(())
}

async fn lock_subject(
    tx: &mut Transaction<'_, Postgres>,
    provider: &OwlAuth,
    subject: Uuid,
) -> Result<()> {
    let input = format!("owlspace:owlauth:{}:{subject}", provider.project_public_id);
    let mut key = [0; 8];
    key.copy_from_slice(&hash(input.as_bytes())[..8]);
    advisory(tx, i64::from_be_bytes(key)).await
}

async fn bound_account(
    db: &mut PgConnection,
    provider: &OwlAuth,
    subject: Uuid,
) -> Result<Option<Uuid>> {
    Ok(sqlx::query_scalar(
        "SELECT account_id FROM identity_bindings WHERE project_id = $1 AND subject = $2",
    )
    .bind(&provider.project_public_id)
    .bind(subject)
    .fetch_optional(db)
    .await?)
}

async fn projection_revision(
    db: &mut PgConnection,
    provider: &OwlAuth,
    subject: Uuid,
) -> Result<Option<(i64, bool)>> {
    Ok(sqlx::query_as("SELECT revision, disabled FROM projection_revisions WHERE project_id = $1 AND app_id = $2 AND subject = $3")
        .bind(&provider.project_public_id).bind(&provider.app_id).bind(subject).fetch_optional(db).await?)
}

async fn record_projection(
    db: &mut PgConnection,
    provider: &OwlAuth,
    subject: Uuid,
    revision: i64,
    disabled: bool,
) -> Result<bool> {
    let result = sqlx::query("INSERT INTO projection_revisions (project_id, app_id, subject, revision, disabled) VALUES ($1,$2,$3,$4,$5)
        ON CONFLICT (project_id, app_id, subject) DO UPDATE SET revision = excluded.revision, disabled = excluded.disabled
        WHERE projection_revisions.revision < excluded.revision")
        .bind(&provider.project_public_id).bind(&provider.app_id).bind(subject).bind(revision).bind(disabled).execute(db).await?;
    Ok(result.rows_affected() == 1)
}

async fn record_disable(
    db: &mut PgConnection,
    provider: &OwlAuth,
    subject: Uuid,
    revision: i64,
) -> Result<bool> {
    let result = sqlx::query("INSERT INTO projection_revisions (project_id, app_id, subject, revision, disabled, disabled_revision) VALUES ($1,$2,$3,$4,true,$4)
        ON CONFLICT (project_id, app_id, subject) DO UPDATE
        SET disabled_revision = excluded.disabled_revision,
            disabled = projection_revisions.disabled OR excluded.revision > projection_revisions.revision,
            revision = GREATEST(projection_revisions.revision, excluded.revision)
        WHERE projection_revisions.disabled_revision < excluded.disabled_revision")
        .bind(&provider.project_public_id).bind(&provider.app_id).bind(subject).bind(revision).execute(db).await?;
    Ok(result.rows_affected() == 1)
}

fn header<'a>(headers: &'a HeaderMap, name: &'static str) -> Result<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values
        .next()
        .ok_or(AuthError::Unauthorized)?
        .to_str()
        .map_err(|_| AuthError::Unauthorized)?;
    if values.next().is_some() {
        return Err(AuthError::Unauthorized);
    }
    Ok(value)
}

fn token_part<T: DeserializeOwned>(part: &str) -> Result<T> {
    let json = B64.decode(part).map_err(|_| AuthError::Unauthorized)?;
    serde_json::from_slice(&json).map_err(|_| AuthError::Unauthorized)
}

async fn store_provider_rotation(
    db: &mut PgConnection,
    session: &VerifiedSession,
    claim: Uuid,
    mode: RotationMode,
    rotated: &CheckedTokens,
    envelope: Vec<u8>,
) -> Result<(OffsetDateTime, Option<OffsetDateTime>, OffsetDateTime)> {
    sqlx::query_as(
        "WITH time AS MATERIALIZED (SELECT clock_timestamp() AS at),
         bounds AS (
             SELECT id, time.at,
                 CASE WHEN $8 THEN LEAST($6, time.at + interval '168 hours')
                      ELSE LEAST($6, expires_at) END AS expiry
             FROM bff_sessions CROSS JOIN time
             WHERE (account_id, id, refresh_claim) = ($1, $2, $3) AND revoked_at IS NULL
                 AND expires_at > time.at AND refresh_deadline > time.at
         )
         UPDATE bff_sessions s SET provider_tokens = $4, provider_access_expires_at = $5,
             expires_at = bounds.expiry, refresh_claim = NULL, refresh_deadline = NULL,
             provider_rotation_backoff_until = NULL,
             provider_renew_after = CASE WHEN $7 THEN
                 CASE WHEN $8 THEN bounds.at + LEAST(interval '2 minutes', (bounds.expiry - bounds.at) / 4)
                      ELSE COALESCE(s.provider_renew_after, bounds.at) END END
         FROM bounds WHERE s.id = bounds.id AND bounds.expiry > bounds.at
         RETURNING s.expires_at, s.provider_renew_after, bounds.at",
    )
    .bind(session.account_id()).bind(session.id).bind(claim).bind(envelope)
    .bind(rotated.access_expires).bind(rotated.session_expires).bind(rotated.idle_renewal_available)
    .bind(mode == RotationMode::Renew)
    .fetch_optional(db).await?.ok_or(AuthError::Unauthorized)
}

fn renewal_wait_ms(after: OffsetDateTime, now: OffsetDateTime) -> u32 {
    u32::try_from((after - now).whole_milliseconds().clamp(0, 300_000))
        .expect("the response pacing hint is at most five minutes")
}

fn defer_renewal(wait_ms: u32) -> RotationOutcome {
    RotationOutcome::Activity(IdleRenewal {
        retry_after_ms: Some(wait_ms),
        ..IdleRenewal::default()
    })
}

fn runtime_error(error: &OwlAuthError) -> AuthError {
    if error.code == "invalid_response" {
        AuthError::ProviderUnavailable
    } else if matches!(error.status, Some(400 | 401 | 403 | 404 | 409)) {
        AuthError::Unauthorized
    } else {
        AuthError::ProviderUnavailable
    }
}

async fn read_json<T: DeserializeOwned>(request: reqwest::RequestBuilder) -> Result<T> {
    let mut response = request
        .send()
        .await
        .map_err(|_| AuthError::ProviderUnavailable)?;
    if !response.status().is_success() {
        return Err(match response.status() {
            StatusCode::UNAUTHORIZED
            | StatusCode::FORBIDDEN
            | StatusCode::BAD_REQUEST
            | StatusCode::NOT_FOUND
            | StatusCode::CONFLICT => AuthError::Unauthorized,
            _ => AuthError::ProviderUnavailable,
        });
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| AuthError::ProviderUnavailable)?
    {
        if body.len() + chunk.len() > 64 * 1024 {
            return Err(AuthError::ProviderUnavailable);
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| AuthError::ProviderUnavailable)
}

fn required<'a>(value: Option<&'a str>, field: &'static str) -> Result<&'a str> {
    value.ok_or(ConfigError::Missing(field).into())
}
fn uuid_setting(value: Option<&str>, field: &'static str) -> Result<Uuid> {
    required(value, field)?
        .parse()
        .map_err(|_| ConfigError::InvalidEnv(field).into())
}
fn public_id(value: Option<&str>, field: &'static str) -> Result<String> {
    let id = required(value, field)?;
    if !(1..=128).contains(&id.len())
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    {
        return Err(ConfigError::InvalidEnv(field).into());
    }
    Ok(id.to_owned())
}
fn resolve(value: Option<&SecretSource>, field: &'static str) -> Result<SecretValue> {
    Ok(value.ok_or(ConfigError::Missing(field))?.resolve(field)?)
}
fn key_bytes(value: &SecretValue, field: &'static str) -> Result<[u8; 32]> {
    B64.decode(value.expose())
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(ConfigError::InvalidEnv(field).into())
}
