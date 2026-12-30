//! Core human authentication; extracts browser proof and fences credential use in PostgreSQL.

mod account_change;
mod administration;
pub(crate) mod avatar;
pub(crate) mod delegated;
pub(crate) mod dispatch;
pub(crate) mod extract;
#[cfg(test)]
pub(crate) use crate::feed::put_push_subscription;
pub(crate) mod http;
pub(crate) mod identity;
mod local;
pub(crate) use local::is_password_reset_token;
mod oauth;
mod owlauth;
mod pat;
pub(crate) mod rate_limit;
mod session;
mod webhooks;
pub(crate) mod ws;

use std::sync::Arc;

use axum::{
    Json,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use owlspace_types::{TenancyMode, auth::AuthFailure};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use subtle::ConstantTimeEq as _;
use thiserror::Error;
use tokio::sync::Semaphore;
use url::Url;
use uuid::Uuid;

use crate::{
    authority::{Authority, AuthorityError},
    config::{ConfigError, ServerConfig},
    dispatch::ManagedAgentExecutor,
    jobs::WakeCoordinator,
};

pub use crate::fleet::{
    AgentAuthority, FleetEffects, ManagedAgentRegistration, ManagedMachineRegistration,
};
pub use account_change::{AccountChange, AccountChangeResult, AccountChangeTx, ReactivationProof};
pub use delegated::BearerSurface;
pub(crate) use delegated::{McpCaller, McpPrincipal, VisibleWorkspace};
pub use http::{BrowserMutation, ExactOrigin};
pub(crate) use oauth::MCP_PATH;
pub use owlauth::OwnerSelector;
pub use session::{BrowserSessionCookie, SessionAuthMethod, VerifiedSession};

#[derive(Clone, Copy)]
pub enum Caller<'a> {
    Human(crate::authority::HumanCaller),
    Session(&'a VerifiedSession),
    Agent(&'a str),
    Delegated(&'a str, BearerSurface),
    Managed(&'a crate::dispatch::ManagedToolCaller),
}

impl From<crate::authority::HumanCaller> for Caller<'_> {
    fn from(human: crate::authority::HumanCaller) -> Self {
        Self::Human(human)
    }
}

pub(crate) type Result<T> = std::result::Result<T, AuthError>;
pub(crate) const ISOLATION: &str = "BEGIN ISOLATION LEVEL READ COMMITTED";
const BOOTSTRAP_LOCK: i64 = 0x4f57_4c53_4155_5448;

/// Redacted errors at the human and delegated credential boundary.
#[derive(Debug, Error)]
pub enum AuthError {
    #[error("authentication required")]
    Unauthorized,
    #[error("browser request proof is invalid")]
    BrowserProof,
    #[error("password change required")]
    PasswordChangeRequired,
    #[error("not found")]
    NotFound,
    #[error("invalid authentication request")]
    Invalid,
    #[error("invalid input")]
    InvalidInput,
    #[error("invalid cursor")]
    InvalidCursor,
    #[error("replay cursor expired")]
    CursorExpired,
    #[error("credential already exists")]
    Conflict,
    #[error("rate limit exceeded")]
    RateLimited,
    #[error("outbound webhooks are unconfigured")]
    WebhooksUnconfigured,
    #[error("cloud Agent service is unconfigured")]
    CloudAgentsUnconfigured,
    #[error("cloud Agent provider request failed")]
    CloudProviderRejected,
    #[error("OwlAuth unavailable")]
    ProviderUnavailable,
    #[error("authentication internal error")]
    Internal,
    #[error("authentication configuration is invalid")]
    Configuration(#[from] ConfigError),
    #[error("authentication database operation failed")]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Authority(#[from] AuthorityError),
    #[error("owner selector did not identify an OwlAuth account")]
    OwnerNotFound,
    #[error("email matches multiple accounts; use --account-id or --sub")]
    AmbiguousOwnerEmail,
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        use AuthorityError as A;
        let (status, code) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized"),
            Self::BrowserProof => (StatusCode::FORBIDDEN, "invalid_browser_proof"),
            Self::PasswordChangeRequired => (StatusCode::FORBIDDEN, "password_change_required"),
            Self::Authority(A::OrganizationSuspended) => {
                (StatusCode::FORBIDDEN, "organization_suspended")
            }
            Self::Authority(
                A::QuotaExceeded { details, .. } | A::AccountQuotaExceeded { details },
            ) => {
                return quota_response(*details);
            }
            Self::Authority(A::LastOrgOwner) => (StatusCode::CONFLICT, "last_org_owner"),
            Self::Authority(A::Denied) => (StatusCode::FORBIDDEN, "forbidden"),
            Self::Authority(A::InvalidInvite) => (StatusCode::BAD_REQUEST, "invalid_invite"),
            Self::Invalid | Self::Authority(A::Invalid(_)) => {
                (StatusCode::BAD_REQUEST, "invalid_request")
            }
            Self::InvalidInput => (StatusCode::BAD_REQUEST, "invalid_input"),
            Self::InvalidCursor => (StatusCode::BAD_REQUEST, "invalid_cursor"),
            Self::CursorExpired => (StatusCode::GONE, "cursor_expired"),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Self::Conflict => (StatusCode::CONFLICT, "conflict"),
            Self::Authority(A::IdempotencyConflict) => {
                (StatusCode::CONFLICT, "idempotency_conflict")
            }
            Self::RateLimited => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            Self::WebhooksUnconfigured => {
                (StatusCode::SERVICE_UNAVAILABLE, "webhooks_unconfigured")
            }
            Self::CloudAgentsUnconfigured => {
                (StatusCode::SERVICE_UNAVAILABLE, "cloud_agents_unconfigured")
            }
            Self::CloudProviderRejected => (StatusCode::BAD_GATEWAY, "cloud_provider_rejected"),
            Self::ProviderUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "identity_provider_unavailable",
            ),
            _ => (StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
        };
        let body = AuthFailure::new(code, None);
        let mut response = if code == "organization_suspended" {
            error_with_details(status, body)
        } else {
            (status, Json(body)).into_response()
        };
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            "no-store".parse().expect("static header"),
        );
        response
    }
}

pub(crate) fn quota_response(quota: owlspace_types::auth::QuotaExceeded) -> Response {
    let mut response = error_with_details(StatusCode::CONFLICT, AuthFailure::from(quota));
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    response
}

/// Carry the same caller-visible domain payload through non-HTTP adapters.
pub(crate) fn error_with_details(status: StatusCode, body: impl serde::Serialize) -> Response {
    let details = serde_json::to_value(body).expect("serializable Core error");
    let mut response = (status, Json(details.clone())).into_response();
    response.extensions_mut().insert(details);
    response
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LocalPasswordAuth {
    Disabled,
    Fixed,
    Renewable,
}

impl LocalPasswordAuth {
    fn enabled(self) -> bool {
        self != Self::Disabled
    }

    fn renewable(self) -> bool {
        self == Self::Renewable
    }
}

/// Shared Core state for browser authentication and delegated credential admission.
/// Downstream routers can use it as state or implement `FromRef` for it.
#[derive(Clone)]
pub struct AuthService {
    // Keep the public const authority accessor independent of Arc dereferencing.
    pub(crate) authority: Authority,
    pub(crate) state: Arc<AuthState>,
}

#[derive(Clone)]
pub(crate) struct AuthState {
    pub(crate) pool: PgPool,
    pub(crate) tenancy: TenancyMode,
    pub(crate) origin: Arc<str>,
    pub(crate) base_path: Arc<str>,
    local_password: LocalPasswordAuth,
    signup_enabled: bool,
    pub(crate) web_push_enabled: bool,
    pub(crate) webhook_key: Option<Arc<crate::notifications::webhooks::EncryptionKey>>,
    pub(crate) connectors: crate::connectors::Connectors,
    // Short background claims for the same Workspace should not race their own replica.
    worker_lanes: Arc<[tokio::sync::Mutex<()>; 128]>,
    password_workers: Arc<Semaphore>,
    pub(crate) limiter: Arc<rate_limit::Limiter>,
    owlauth: Option<Arc<owlauth::OwlAuth>>,
    pub(crate) managed_executor: Option<Arc<dyn ManagedAgentExecutor>>,
    pub(crate) cloud_executor: Option<Arc<dyn ManagedAgentExecutor>>,
    pub(crate) cloud_drivers: crate::cloud_agents::CloudDriverRegistry,
    pub(crate) cloud_key: Option<Arc<crate::cloud_agents::EncryptionKey>>,
    pub(crate) dispatch_wake: WakeCoordinator,
    pub(crate) scheduler_wake: Option<WakeCoordinator>,
    pub(crate) viewer_posting_rate_limit: Option<crate::ViewerPostingRateLimit>,
    pub(crate) delivery_instructions: Option<Arc<dyn crate::DeliveryInstructionsProvider>>,
    pub(crate) carrier_gateway: Option<crate::jobs::GatewayClient>,
}

impl AuthService {
    /// Configure startup snapshots without mutating any handle already handed to an adapter.
    pub(crate) fn configure(&mut self) -> &mut AuthState {
        Arc::make_mut(&mut self.state)
    }

    pub(crate) async fn admit_workspace_worker(
        &self,
        scope: crate::authority::WorkspaceScope,
    ) -> tokio::sync::MutexGuard<'_, ()> {
        let lane = usize::from(scope.workspace_id.as_bytes()[15]) % self.state.worker_lanes.len();
        self.state.worker_lanes[lane].lock().await
    }

    pub(crate) fn executor_for(
        &self,
        scope: crate::authority::WorkspaceScope,
        machine_id: Uuid,
        managed: bool,
        byo: bool,
    ) -> Option<&dyn ManagedAgentExecutor> {
        let candidate = if byo {
            self.state.cloud_executor.as_deref()
        } else if managed {
            self.state.managed_executor.as_deref()
        } else {
            None
        };
        candidate.filter(|executor| executor.handles_machine(scope, machine_id))
    }

    /// Publish an explicit usage effect from a wrapper-owned transaction after commit.
    /// For `QuotaRejected`, publish only after successful rollback instead.
    pub async fn publish_usage(&self, event: crate::UsageEvent) {
        self.authority.usage.record(event).await;
    }

    async fn publish_seat_added(&self, organization_id: Uuid) {
        self.publish_usage(crate::UsageEvent::ResourceDelta {
            organization_id,
            workspace_id: None,
            resource: crate::UsageResource::Seat,
            delta: 1,
        })
        .await;
    }

    async fn publish_organization_created(&self, org: crate::authority::Organization) {
        self.publish_seat_added(org.organization_id).await;
        self.publish_usage(crate::UsageEvent::ResourceDelta {
            organization_id: org.organization_id,
            workspace_id: Some(org.default_workspace_id),
            resource: crate::UsageResource::Workspace,
            delta: 1,
        })
        .await;
    }

    /// Roll back a wrapper-owned operation and report a quota rejection only after release.
    pub async fn rollback_authority_error(
        &self,
        tx: Transaction<'_, Postgres>,
        workspace_id: Option<Uuid>,
        error: AuthError,
    ) -> AuthError {
        let released = tx.rollback().await;
        if let Err(error) = released {
            tracing::warn!(%error, "failed to roll back authority operation");
        } else if let AuthError::Authority(AuthorityError::QuotaExceeded {
            organization_id,
            details,
        }) = &error
        {
            self.publish_usage(crate::UsageEvent::QuotaRejected {
                organization_id: *organization_id,
                workspace_id,
                quota: details.as_ref().clone(),
            })
            .await;
        }
        error
    }

    pub(crate) fn new(
        pool: PgPool,
        authority: Authority,
        tenancy: TenancyMode,
        config: &ServerConfig,
    ) -> Result<Self> {
        let origin = parse_origin(&config.public_origin, "OWLSPACE_PUBLIC_ORIGIN")?;
        let outbound_key = config.outbound_webhook_key()?;
        Ok(Self {
            authority,
            state: Arc::new(AuthState {
                pool,
                tenancy,
                origin: origin.origin().ascii_serialization().into(),
                base_path: crate::config::normalize_pwa_base_path(&config.pwa_base_path)?.into(),
                local_password: if !config.auth_local_password_enabled {
                    LocalPasswordAuth::Disabled
                } else if config.auth_local_session_renewal_enabled {
                    LocalPasswordAuth::Renewable
                } else {
                    LocalPasswordAuth::Fixed
                },
                signup_enabled: config.auth_local_signup_enabled,
                web_push_enabled: false,
                webhook_key: None,
                connectors: crate::connectors::Connectors::new(
                    config.connector_allow_private_http,
                    outbound_key,
                )?,
                worker_lanes: Arc::new(std::array::from_fn(|_| tokio::sync::Mutex::new(()))),
                password_workers: Arc::new(Semaphore::new(4)),
                limiter: Arc::default(),
                managed_executor: None,
                cloud_executor: None,
                cloud_drivers: crate::cloud_agents::CloudDriverRegistry::default(),
                cloud_key: outbound_key
                    .map(crate::cloud_agents::EncryptionKey::derive)
                    .map(Arc::new),
                carrier_gateway: None,
                viewer_posting_rate_limit: None,
                delivery_instructions: None,
                scheduler_wake: None,
                dispatch_wake: match config.scheduler {
                    crate::SchedulerMode::Internal => WakeCoordinator::default(),
                    crate::SchedulerMode::External => WakeCoordinator::immediate_only(),
                },
                owlauth: config
                    .auth_owlauth_enabled
                    .then(|| owlauth::OwlAuth::new(config))
                    .transpose()?
                    .map(Arc::new),
            }),
        })
    }

    pub(crate) async fn push_workspace_hint(
        &self,
        scope: crate::authority::WorkspaceScope,
        hint: owlspace_types::BrowserWsHint,
    ) -> Result<()> {
        if let Some(gateway) = &self.state.carrier_gateway {
            let carriers = self
                .authorized_browser_carriers(scope, None, &[])
                .await?
                .into_iter()
                .map(|row| (row.gateway_url, row.principal_id, row.connection_epoch))
                .collect();
            gateway.send_browser(scope, carriers, hint).await;
        }
        Ok(())
    }

    pub(crate) async fn inbox_hints(
        &self,
        scope: crate::authority::WorkspaceScope,
        recipients: impl IntoIterator<Item = uuid::Uuid>,
    ) {
        if let Some(gateway) = &self.state.carrier_gateway {
            let recipients: Vec<_> = recipients.into_iter().collect();
            if let Err(error) = gateway
                .invalidate_accounts(
                    &self.state.pool,
                    scope,
                    &recipients,
                    owlspace_types::BrowserWsHint {
                        scope: "inbox".into(),
                        seq: None,
                    },
                )
                .await
            {
                tracing::warn!(%error, "could not publish Inbox invalidation");
            }
        }
    }

    /// Open the transaction on which a downstream route resolves and rechecks authority.
    /// # Errors
    /// Returns a redacted database failure.
    pub async fn begin(&self) -> Result<Transaction<'_, Postgres>> {
        Ok(crate::migrations::begin_measured(&self.state.pool, ISOLATION).await?)
    }

    /// Read authority and response data from one snapshot without taking row locks.
    /// # Errors
    /// Returns a redacted database failure.
    pub async fn begin_read(&self) -> Result<Transaction<'_, Postgres>> {
        Ok(crate::migrations::begin_measured(
            &self.state.pool,
            "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY",
        )
        .await?)
    }

    /// The same Core authority used by built-in authentication routes.
    #[must_use]
    pub const fn authority(&self) -> &Authority {
        &self.authority
    }
}

async fn advisory(tx: &mut Transaction<'_, Postgres>, key: i64) -> Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(key)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub(crate) fn parse_bearer(headers: &axum::http::HeaderMap) -> Result<&str> {
    let mut headers = headers.get_all(header::AUTHORIZATION).iter();
    let (scheme, value) = headers
        .next()
        .and_then(|part| part.to_str().ok())
        .and_then(|part| part.split_once(' '))
        .ok_or(AuthError::Unauthorized)?;
    if !scheme.eq_ignore_ascii_case("bearer") || value.is_empty() || headers.next().is_some() {
        return Err(AuthError::Unauthorized);
    }
    Ok(value)
}

pub(crate) fn hash(input: &[u8]) -> [u8; 32] {
    Sha256::digest(input).into()
}
fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| AuthError::Internal)?;
    Ok(bytes)
}
pub(crate) fn matches_digest(left: &[u8], right: &[u8]) -> bool {
    bool::from(left.ct_eq(right))
}

pub(crate) struct Secret {
    pub(crate) id: Uuid,
    entropy: [u8; 32],
}

impl Secret {
    pub(crate) fn mint() -> Result<Self> {
        Ok(Self {
            id: Uuid::new_v4(),
            entropy: random()?,
        })
    }
    pub(crate) fn parse(value: &str, prefix: &str) -> Result<Self> {
        let value = value.strip_prefix(prefix).ok_or(AuthError::Unauthorized)?;
        // The fixed length also bounds decoding on all admission paths.
        if value.len() != 80 {
            return Err(AuthError::Unauthorized);
        }
        let (id, entropy) = value.split_once('.').ok_or(AuthError::Unauthorized)?;
        let id = Uuid::parse_str(id).map_err(|_| AuthError::Unauthorized)?;
        let entropy = B64
            .decode(entropy)
            .map_err(|_| AuthError::Unauthorized)?
            .try_into()
            .map_err(|_| AuthError::Unauthorized)?;
        Ok(Self { id, entropy })
    }
    pub(crate) fn encode(&self, prefix: &str) -> String {
        format!("{prefix}{}.{}", self.id, B64.encode(self.entropy))
    }
    pub(crate) fn verifier(&self) -> [u8; 32] {
        hash(&self.entropy)
    }
}

fn parse_origin(value: &str, field: &'static str) -> Result<Url> {
    let url = Url::parse(value).map_err(|_| ConfigError::InvalidEnv(field))?;
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if !(url.scheme() == "https" || url.scheme() == "http" && loopback)
        || url.host().is_none()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(ConfigError::InvalidEnv(field).into());
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::{Secret, parse_origin};

    #[test]
    fn secret_verifier_is_independent_of_lookup_id_but_requires_the_right_prefix() {
        let secret = Secret::mint().unwrap();
        let encoded = secret.encode("owls_mcp_");
        let decoded = Secret::parse(&encoded, "owls_mcp_").unwrap();
        assert_eq!(decoded.id, secret.id);
        assert_eq!(decoded.verifier(), secret.verifier());
        assert!(Secret::parse(&encoded, "owls_pat_").is_err());
        assert!(Secret::parse(&format!("{encoded}="), "owls_mcp_").is_err());
        assert!(Secret::parse(&format!("owls_mcp_{}", secret.id), "owls_mcp_").is_err());
    }

    #[test]
    fn browser_origin_does_not_accept_credentials_paths_or_cleartext_public_hosts() {
        for value in [
            "https://owl.example",
            "http://localhost:8080",
            "http://[::1]:8080",
        ] {
            assert!(parse_origin(value, "TEST_ORIGIN").is_ok());
        }
        for value in [
            "http://owl.example",
            "https://user:secret@owl.example",
            "https://owl.example/setup",
            "https://owl.example/?state=value",
            "https://owl.example/#state",
        ] {
            assert!(parse_origin(value, "TEST_ORIGIN").is_err());
        }
    }
}
