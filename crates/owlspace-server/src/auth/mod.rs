//! Core human authentication; extracts browser proof and fences credential use in PostgreSQL.

mod http;
mod local;
mod owlauth;
mod pat;
mod session;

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
};

pub use http::{BrowserMutation, ExactOrigin};
pub use owlauth::OwnerSelector;
pub use pat::PatRequestSurface;
pub use session::{StepUpProof, VerifiedSession};

pub(crate) type Result<T> = std::result::Result<T, AuthError>;
pub(crate) const ISOLATION: &str = "BEGIN ISOLATION LEVEL READ COMMITTED";
const BOOTSTRAP_LOCK: i64 = 0x4f57_4c53_4155_5448;
const PRUNE_LOCK: i64 = 0x4f57_4c53_4155_5449;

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
    #[error("credential already exists")]
    Conflict,
    #[error("rate limit exceeded")]
    RateLimited,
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
            Self::Authority(A::StepUpRequired) => (StatusCode::FORBIDDEN, "step_up_required"),
            Self::Authority(A::OrganizationSuspended) => {
                (StatusCode::FORBIDDEN, "organization_suspended")
            }
            Self::Authority(A::SeatLimit) => (StatusCode::CONFLICT, "seat_limit"),
            Self::Authority(A::LastOrgOwner) => (StatusCode::CONFLICT, "last_org_owner"),
            Self::Authority(A::Denied) => (StatusCode::FORBIDDEN, "forbidden"),
            Self::Authority(A::InvalidInvite) => (StatusCode::BAD_REQUEST, "invalid_invite"),
            Self::Invalid | Self::Authority(A::Invalid(_)) => {
                (StatusCode::BAD_REQUEST, "invalid_request")
            }
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Self::Conflict => (StatusCode::CONFLICT, "conflict"),
            Self::RateLimited => (StatusCode::TOO_MANY_REQUESTS, "rate_limited"),
            Self::ProviderUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "identity_provider_unavailable",
            ),
            _ => (StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
        };
        (
            status,
            [(header::CACHE_CONTROL, "no-store")],
            Json(AuthFailure { code: code.into() }),
        )
            .into_response()
    }
}

/// Shared Core state for browser authentication and delegated credential admission.
/// Downstream routers can use it as state or implement `FromRef` for it.
#[derive(Clone)]
pub struct AuthService {
    pool: PgPool,
    authority: Authority,
    tenancy: TenancyMode,
    origin: Arc<str>,
    base_path: Arc<str>,
    local_enabled: bool,
    signup_enabled: bool,
    password_workers: Arc<Semaphore>,
    owlauth: Option<Arc<owlauth::OwlAuth>>,
}

impl AuthService {
    pub(crate) fn new(
        pool: PgPool,
        authority: Authority,
        tenancy: TenancyMode,
        config: &ServerConfig,
    ) -> Result<Self> {
        let origin = parse_origin(&config.public_origin, "OWLSPACE_PUBLIC_ORIGIN")?;
        let base = &config.pwa_base_path;
        if !base.starts_with('/')
            || base.starts_with("//")
            || base.split('/').any(|part| {
                matches!(part, "." | "..")
                    || !part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            })
            || base.trim_matches('/').contains("//")
        {
            return Err(ConfigError::InvalidEnv("OWLSPACE_PWA_BASE_PATH").into());
        }
        Ok(Self {
            pool,
            authority,
            tenancy,
            origin: origin.origin().ascii_serialization().into(),
            base_path: format!("{}/", base.trim_end_matches('/')).into(),
            local_enabled: config.auth_local_password_enabled,
            signup_enabled: config.auth_local_signup_enabled,
            password_workers: Arc::new(Semaphore::new(4)),
            owlauth: config
                .auth_owlauth_enabled
                .then(|| owlauth::OwlAuth::new(config))
                .transpose()?
                .map(Arc::new),
        })
    }

    /// Open the transaction on which a downstream route resolves and rechecks authority.
    /// # Errors
    /// Returns a redacted database failure.
    pub async fn begin(&self) -> Result<Transaction<'_, Postgres>> {
        Ok(self.pool.begin_with(ISOLATION).await?)
    }

    /// The same Core authority used by built-in authentication routes.
    #[must_use]
    pub const fn authority(&self) -> &Authority {
        &self.authority
    }

    async fn rate_limit(
        &self,
        bucket: &'static str,
        key: Option<&str>,
        ceiling: i32,
    ) -> Result<()> {
        // A shared deployment limit bounds bursts and storage even when input keys are all distinct.
        let mut tx = self.begin().await?;
        let shared = count_attempt(&mut tx, bucket, &hash(b"deployment"), 300).await?;
        let allowed = if shared {
            if let Some(key) = key {
                count_attempt(&mut tx, bucket, &hash(key.as_bytes()), ceiling).await?
            } else {
                true
            }
        } else {
            false
        };
        tx.commit().await?;
        if allowed {
            self.prune_on_traffic().await;
            Ok(())
        } else {
            Err(AuthError::RateLimited)
        }
    }

    // Across replicas, at most one request per minute pays for cleanup. Run it
    // separately so a failed maintenance query cannot lose a rate-limit write.
    async fn prune_on_traffic(&self) {
        let result = async {
            let mut tx = self.begin().await?;
            let claim: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
                .bind(PRUNE_LOCK)
                .fetch_one(&mut *tx)
                .await?;
            if claim && count_attempt(&mut tx, "auth-prune", &hash(b"deployment"), 1).await? {
                self.prune_expired(&mut tx).await?;
            }
            tx.commit().await?;
            Ok::<_, AuthError>(())
        }
        .await;
        if result.is_err() {
            tracing::warn!("could not prune expired authentication records");
        }
    }

    /// Prune one bounded batch of expired human authentication records.
    /// # Errors
    /// Returns a redacted PostgreSQL failure.
    pub async fn prune_expired(&self, tx: &mut Transaction<'_, Postgres>) -> Result<()> {
        sqlx::raw_sql("DELETE FROM bff_sessions WHERE id IN (SELECT id FROM bff_sessions WHERE expires_at <= clock_timestamp() ORDER BY expires_at LIMIT 2000 FOR UPDATE SKIP LOCKED);
            DELETE FROM bff_sessions WHERE id IN (SELECT id FROM bff_sessions WHERE refresh_deadline <= clock_timestamp() ORDER BY refresh_deadline LIMIT 2000 FOR UPDATE SKIP LOCKED);
            DELETE FROM pat_exchange_codes WHERE id IN (SELECT id FROM pat_exchange_codes WHERE expires_at <= clock_timestamp() ORDER BY expires_at LIMIT 500 FOR UPDATE SKIP LOCKED);
            DELETE FROM password_reset_tokens WHERE id IN (SELECT id FROM password_reset_tokens WHERE expires_at <= clock_timestamp() ORDER BY expires_at LIMIT 500 FOR UPDATE SKIP LOCKED);
            DELETE FROM auth_rate_limits WHERE (bucket, lookup) IN (SELECT bucket, lookup FROM auth_rate_limits WHERE expires_at <= clock_timestamp() ORDER BY expires_at LIMIT 5000 FOR UPDATE SKIP LOCKED);
            DELETE FROM webhook_receipts WHERE (project_id, app_id, event_id) IN (SELECT project_id, app_id, event_id FROM webhook_receipts WHERE received_at <= clock_timestamp() - interval '7 days' ORDER BY received_at LIMIT 500 FOR UPDATE SKIP LOCKED);")
            .execute(&mut **tx).await?;
        Ok(())
    }
}

async fn count_attempt(
    tx: &mut Transaction<'_, Postgres>,
    bucket: &str,
    lookup: &[u8],
    limit: i32,
) -> Result<bool> {
    let allowed: Option<bool> = sqlx::query_scalar("INSERT INTO auth_rate_limits (bucket, lookup, attempts, expires_at)
        VALUES ($1, $2, 1, clock_timestamp() + interval '1 minute')
        ON CONFLICT (bucket, lookup) DO UPDATE
        SET attempts = CASE WHEN auth_rate_limits.expires_at <= clock_timestamp() THEN 1 ELSE auth_rate_limits.attempts + 1 END,
            expires_at = CASE WHEN auth_rate_limits.expires_at <= clock_timestamp() THEN excluded.expires_at ELSE auth_rate_limits.expires_at END
        WHERE auth_rate_limits.attempts < $3 OR auth_rate_limits.expires_at <= clock_timestamp() RETURNING true")
        .bind(bucket).bind(lookup).bind(limit).fetch_optional(&mut **tx).await?;
    Ok(allowed.is_some())
}

async fn advisory(tx: &mut Transaction<'_, Postgres>, key: i64) -> Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(key)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

fn hash(input: &[u8]) -> [u8; 32] {
    Sha256::digest(input).into()
}
fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| AuthError::Internal)?;
    Ok(bytes)
}
fn random_text() -> Result<String> {
    Ok(B64.encode(random::<32>()?))
}

fn matches_digest(left: &[u8], right: &[u8]) -> bool {
    bool::from(left.ct_eq(right))
}

struct Secret {
    id: Uuid,
    entropy: [u8; 32],
}

impl Secret {
    fn mint() -> Result<Self> {
        Ok(Self {
            id: Uuid::new_v4(),
            entropy: random()?,
        })
    }
    fn parse(value: &str, prefix: &str) -> Result<Self> {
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
    fn encode(&self, prefix: &str) -> String {
        format!("{prefix}{}.{}", self.id, B64.encode(self.entropy))
    }
    fn verifier(&self) -> [u8; 32] {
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
