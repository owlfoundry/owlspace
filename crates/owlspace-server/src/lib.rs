//! OwlSpace server library exposing Gateway, Core, and combined runtime modes.

pub mod auth;
pub mod authority;
pub mod config;
pub mod migrations;

use std::{future::Future, pin::Pin, sync::Arc};

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{StatusCode, header, request::Parts},
    routing::{get, post},
};
use clap::ValueEnum;
use owlspace_types::{
    ApiCapability, CapabilitiesResponse, DeploymentCapabilities, DeploymentNotice,
    ExtensionSurface, HealthResponse, InternalJobResponse, InternalTickRequest,
    MachineCapabilitiesResponse, TenancyMode,
};
use serde::Deserialize;
use sqlx::PgPool;
use tower_http::trace::TraceLayer;

pub use config::ServerConfig;
pub use migrations::{CORE_MIGRATION_LOCK_KEY, CORE_MIGRATOR, MigrationMode};

use auth::{AuthService, OwnerSelector};
use authority::Authority;
use config::ConfigError;
use migrations::{DATABASE_TIMEOUT, MigrationError};

/// Runtime role selected by `--mode gateway|core|all`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServerMode {
    /// Thin WebSocket Gateway only (zero database connection).
    Gateway,
    /// Stateless Core HTTP and job execution only.
    Core,
    /// Combined Gateway and Core for development and simple self-hosted setups.
    All,
}

impl ServerMode {
    /// Return the canonical lowercase identifier for this mode.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gateway => "gateway",
            Self::Core => "core",
            Self::All => "all",
        }
    }
}

/// Scheduler timer ownership selected by `--scheduler internal|external`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SchedulerMode {
    /// Self-hosted in-process Tokio wake and maintenance loops.
    Internal,
    /// Hosted external alarm and Cron triggers (`POST /internal/v1/jobs/*`).
    External,
}

/// Browser-only extensions visible to the current caller.
#[derive(Default)]
pub struct BrowserCapabilities {
    /// Navigation surfaces available to this caller.
    pub surfaces: Vec<ExtensionSurface>,
    /// Active notices visible to this caller.
    pub notices: Option<Vec<DeploymentNotice>>,
}

/// Deployment extension capability discovery. Machine requests call only
/// [`Self::api_capabilities`] and never evaluate UI descriptors.
pub trait CapabilitiesProvider: Send + Sync + 'static {
    /// Return public, neutral descriptors of mounted extension APIs.
    fn api_capabilities(&self) -> Vec<ApiCapability> {
        Vec::new()
    }

    /// Return UI descriptors for the Browser caller. A wrapper must verify
    /// caller authority before exposing a scoped descriptor. Unauthenticated
    /// callers may receive only public surfaces and notices.
    fn browser_capabilities<'a>(
        &'a self,
        _request: &'a Parts,
    ) -> Pin<Box<dyn Future<Output = BrowserCapabilities> + Send + 'a>> {
        Box::pin(std::future::ready(BrowserCapabilities::default()))
    }
}

struct OssCapabilities;
impl CapabilitiesProvider for OssCapabilities {}

/// Extra readiness condition evaluated against the existing Core runtime pool.
pub trait ReadinessCheck: Send + Sync + 'static {
    /// Return whether the dependency is ready, without exposing failure details to clients.
    fn check<'a>(&'a self, pool: &'a PgPool) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>>;
}

/// Compose Core and Gateway adapters for an explicitly selected tenancy model.
pub struct ServerBuilder {
    config: ServerConfig,
    tenancy_mode: TenancyMode,
    capabilities: Arc<dyn CapabilitiesProvider>,
    readiness_checks: Vec<Arc<dyn ReadinessCheck>>,
    authority: Authority,
    extension_routes: Vec<Box<dyn FnOnce(AuthService) -> Router + Send>>,
}

impl ServerBuilder {
    /// Compose the open-source deployment with one fixed Organization.
    #[must_use]
    pub fn single_organization(config: ServerConfig) -> Self {
        Self::new(config, TenancyMode::SingleOrganization)
    }

    /// Compose a downstream multi-organization deployment. OwlAuth is required.
    #[must_use]
    pub fn multi_organization(config: ServerConfig) -> Self {
        Self::new(config, TenancyMode::MultiOrganization)
    }

    fn new(config: ServerConfig, tenancy_mode: TenancyMode) -> Self {
        Self {
            config,
            tenancy_mode,
            capabilities: Arc::new(OssCapabilities),
            readiness_checks: Vec::new(),
            authority: Authority::new(tenancy_mode),
            extension_routes: Vec::new(),
        }
    }

    /// Supply deployment-specific descriptors for Browser and Machine discovery.
    #[must_use]
    pub fn with_capabilities_provider(mut self, provider: impl CapabilitiesProvider) -> Self {
        self.capabilities = Arc::new(provider);
        self
    }

    /// Require an additional dependency before Core reports ready.
    #[must_use]
    pub fn with_readiness_check(mut self, check: impl ReadinessCheck) -> Self {
        self.readiness_checks.push(Arc::new(check));
        self
    }

    /// Evaluate authentication-related writes with the deployment's transactional quota policy.
    #[must_use]
    pub fn with_quota_policy(mut self, quota: impl authority::QuotaPolicy) -> Self {
        self.authority = self.authority.with_quota_policy(quota);
        self
    }

    /// Initialize deployment policy in the Organization creation transaction, before quota checks.
    #[must_use]
    pub fn with_organization_created(mut self, hook: impl authority::OrganizationCreated) -> Self {
        self.authority = self.authority.with_organization_created(hook);
        self
    }

    /// Mount a Core-only extension. Its handlers can extract the shared BFF session and proof.
    #[must_use]
    pub fn with_extension_routes(
        mut self,
        routes: impl FnOnce(AuthService) -> Router + Send + 'static,
    ) -> Self {
        self.extension_routes.push(Box::new(routes));
        self
    }

    /// Grant owner access from the server host after verifying migrations.
    /// # Errors
    /// Returns a configuration, migration, or owner resolution failure.
    pub async fn grant_owner(self, selector: OwnerSelector) -> Result<uuid::Uuid, MigrationError> {
        self.config.validate_auth(self.tenancy_mode)?;
        if self.config.mode == ServerMode::Gateway || !self.config.auth_owlauth_enabled {
            return Err(ConfigError::Auth(
                "grant-owner requires OwlAuth and Core database configuration",
            )
            .into());
        }
        let db = core_pool(&self.config).await?;
        let auth = AuthService::new(db, self.authority, self.tenancy_mode, &self.config)?;
        Ok(auth.grant_owner(selector).await?)
    }

    /// Validate configuration and prepare the selected serving adapter.
    ///
    /// # Errors
    /// Fails if auth configuration or a required Core database operation fails.
    pub async fn build(self) -> Result<Router, MigrationError> {
        let config = self.config;
        config.validate_auth(self.tenancy_mode)?;
        let mut auth_routes = Router::new();
        let db = if config.mode == ServerMode::Gateway {
            None
        } else {
            let pool = core_pool(&config).await?;
            let auth = AuthService::new(pool.clone(), self.authority, self.tenancy_mode, &config)?;
            auth.bootstrap_env(&config).await?;
            auth_routes = auth.routes();
            for extension in self.extension_routes {
                auth_routes = auth_routes.merge(extension(auth.clone()));
            }
            Some(pool)
        };
        Ok(build_router(
            AppState {
                mode: config.mode,
                deployment: DeploymentCapabilities {
                    tenancy_mode: self.tenancy_mode,
                    auth_local_password: config.auth_local_password_enabled,
                    auth_owlauth: config.auth_owlauth_enabled,
                    api_capabilities: self.capabilities.api_capabilities(),
                },
                db,
                capabilities: self.capabilities,
                readiness_checks: self.readiness_checks,
            },
            auth_routes,
        ))
    }
}

async fn core_pool(config: &ServerConfig) -> Result<PgPool, MigrationError> {
    let runtime = migrations::runtime_database_options(config.database_url.as_ref())?;
    if config.migration_mode == MigrationMode::Apply {
        let direct = config
            .migration_database_url
            .as_ref()
            .ok_or(ConfigError::Missing("OWLSPACE_MIGRATION_DATABASE_URL"))?;
        migrations::apply(direct).await?;
    }
    let pool = migrations::runtime_pool(runtime).await?;
    migrations::verify(&pool).await?;
    Ok(pool)
}

#[derive(Clone)]
struct AppState {
    mode: ServerMode,
    deployment: DeploymentCapabilities,
    db: Option<PgPool>,
    capabilities: Arc<dyn CapabilitiesProvider>,
    readiness_checks: Vec<Arc<dyn ReadinessCheck>>,
}

impl AppState {
    async fn is_ready(&self, pool: &PgPool) -> bool {
        if migrations::verify(pool).await.is_err() {
            return false;
        }
        for check in &self.readiness_checks {
            if !check.check(pool).await {
                return false;
            }
        }
        true
    }
}

fn build_router(state: AppState, auth_routes: Router) -> Router {
    let mut router = Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz));
    if state.mode != ServerMode::Gateway {
        router = router
            .route("/api/browser/v1/capabilities", get(browser_capabilities))
            .route("/api/machine/v1/capabilities", get(machine_capabilities))
            .route("/internal/v1/jobs/tick", post(internal_jobs_tick))
            .route(
                "/internal/v1/jobs/maintenance",
                post(internal_jobs_maintenance),
            );
    }
    router
        .with_state(state)
        .merge(auth_routes)
        .layer(
            TraceLayer::new_for_http().make_span_with(|request: &Request| {
                // Login callback query strings and reset/invite paths can contain one-time secrets.
                let route = request
                    .extensions()
                    .get::<axum::extract::MatchedPath>()
                    .map_or("unmatched", axum::extract::MatchedPath::as_str);
                tracing::debug_span!("http_request", method = %request.method(), route)
            }),
        )
}

async fn healthz(State(state): State<AppState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_owned(),
        mode: state.mode.as_str().to_owned(),
    })
}

async fn readyz(
    State(state): State<AppState>,
) -> Result<Json<HealthResponse>, (StatusCode, &'static str)> {
    if let Some(pool) = &state.db
        && !tokio::time::timeout(DATABASE_TIMEOUT, state.is_ready(pool))
            .await
            .unwrap_or(false)
    {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "Core not ready"));
    }
    Ok(healthz(State(state)).await)
}

async fn browser_capabilities(
    State(state): State<AppState>,
    request: Request,
) -> (
    [(header::HeaderName, &'static str); 1],
    Json<CapabilitiesResponse>,
) {
    let (parts, _) = request.into_parts();
    let browser = state.capabilities.browser_capabilities(&parts).await;
    (
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(CapabilitiesResponse {
            deployment: state.deployment.clone(),
            surfaces: browser.surfaces,
            notices: browser.notices,
        }),
    )
}

async fn machine_capabilities(State(state): State<AppState>) -> Json<MachineCapabilitiesResponse> {
    Json(MachineCapabilitiesResponse {
        deployment: state.deployment.clone(),
        // Set this when the Remote MCP endpoint is mounted; do not advertise a stub.
        mcp_url: None,
    })
}

async fn internal_jobs_tick(
    Json(_request): Json<InternalTickRequest>,
) -> Json<InternalJobResponse> {
    Json(InternalJobResponse {
        processed: 0,
        next_wake_at: None,
    })
}

async fn internal_jobs_maintenance() -> Json<InternalJobResponse> {
    Json(InternalJobResponse {
        processed: 0,
        next_wake_at: None,
    })
}
