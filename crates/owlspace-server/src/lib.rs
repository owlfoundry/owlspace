//! OwlSpace server library exposing Gateway, Core, and combined runtime modes.

pub mod auth;
pub mod authority;
pub mod automation;
mod carriers;
pub mod channels;
pub mod cloud_agents;
pub mod config;
mod connectors;
mod context_observations;
mod discussion;
pub mod dispatch;
pub mod events;
pub mod files;
mod gateway;
mod idempotency;
pub mod inbox;
mod instructions;
pub mod jobs;
pub mod kanban;
pub mod mcp;
mod memory;
pub mod migrations;
mod notifications;
mod outbound;
mod presence;
mod pwa;
mod pwa_integrity;
mod skills;

use std::{future::Future, pin::Pin, sync::Arc};

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware,
    routing::get,
};
use clap::ValueEnum;
use owlspace_types::{
    ApiCapability, CapabilitiesResponse, CliInstall, DeploymentCapabilities, DeploymentNotice,
    ExtensionSurface, HealthResponse, MachineCapabilitiesResponse, OrganizationBadge, TenancyMode,
};
use serde::Deserialize;
use sqlx::{PgConnection, PgPool};
use tower_http::trace::TraceLayer;

pub use channels::ViewerPostingRateLimit;
pub use config::{ServerConfig, ServerConfigFile};
pub use dispatch::DeliveryInstructionsProvider;
pub use jobs::{NEXT_WAKE_AT_HEADER, record_next_wake_at};
pub use mcp::catalog::{
    McpExtensionContext, McpExtensionOutcome, McpExtensionProvider, McpExtensionRechecker,
    McpExtensionTool, McpStaticSkill,
};
pub use mcp::{AgentContextQuery, AgentMcp, AgentMcpOutcome};
pub use migrations::{CORE_MIGRATION_LOCK_KEY, CORE_MIGRATOR, MigrationMode};

mod usage;
pub use usage::{
    StoragePool, UsageDelivery, UsageEvent, UsageFuture, UsageResource, UsageResult, UsageSink,
};

use auth::{AuthService, OwnerSelector};
use authority::Authority;
use config::{ConfigError, INTERNAL_SHARED_SECRET, SecretValue};
use files::SpaceFiles;
use gateway::{CoreTarget, Sockets};
use jobs::{
    DueJobHook, GatewayClient, JobRunner, MaintenanceHook, Scheduler, is_bearer_token, job_routes,
    publish_next_wake_at,
};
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
    /// Hosted external alarm and Cron triggers (`POST /internal/jobs/*`).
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

/// An active account authenticated by Core on the capability snapshot.
#[derive(Clone, Copy)]
pub struct BrowserCapabilityCaller {
    pub account_id: uuid::Uuid,
    pub must_change_password: bool,
}

/// Deployment extension capability discovery. Machine requests only use the
/// public API descriptors returned by [`Self::api_capabilities`].
pub trait CapabilitiesProvider: Send + Sync + 'static {
    /// Return public, neutral descriptors of mounted extension APIs.
    fn api_capabilities(&self) -> Vec<ApiCapability> {
        Vec::new()
    }

    /// Return the Browser CLI installer preset. This deployment-wide policy needs no session.
    fn cli_install(&self) -> Option<CliInstall> {
        None
    }

    /// Resolve UI descriptors on Core's repeatable-read, read-only snapshot.
    /// Return scoped data only for an eligible caller. Core authenticates the
    /// session once and supplies an optional language tag, without credentials
    /// or raw request headers. The language tag is also available to anonymous callers.
    fn browser_capabilities<'a>(
        &'a self,
        _caller: Option<BrowserCapabilityCaller>,
        _locale: Option<&'a str>,
        _db: &'a mut PgConnection,
    ) -> Pin<Box<dyn Future<Output = BrowserCapabilities> + Send + 'a>> {
        Box::pin(std::future::ready(BrowserCapabilities::default()))
    }

    /// Resolve Organization labels for an eligible caller on the same snapshot and locale.
    fn organization_badges<'a>(
        &'a self,
        _caller: BrowserCapabilityCaller,
        _locale: Option<&'a str>,
        _db: &'a mut PgConnection,
    ) -> Pin<Box<dyn Future<Output = Vec<OrganizationBadge>> + Send + 'a>> {
        Box::pin(std::future::ready(Vec::new()))
    }
}

/// Extra readiness condition evaluated against the existing Core runtime pool.
pub trait ReadinessCheck: Send + Sync + 'static {
    /// Return whether the dependency is ready, without exposing failure details to clients.
    fn check<'a>(&'a self, pool: &'a PgPool) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>>;
}

type ExtensionFactory = Box<dyn FnOnce(ExtensionContext) -> ExtensionFuture + Send>;
type ExtensionFuture = Pin<Box<dyn Future<Output = Result<CoreExtension, MigrationError>> + Send>>;

/// A deployment extension assembled on the verified Core pool before serving begins.
#[derive(Default)]
pub struct CoreExtension {
    pub routes: Router,
    pub capabilities: Option<Arc<dyn CapabilitiesProvider>>,
    pub due_hooks: Vec<Arc<dyn DueJobHook>>,
    pub maintenance_hooks: Vec<Arc<dyn MaintenanceHook>>,
    pub mcp: Option<Arc<dyn McpExtensionProvider>>,
}

/// Compose Core and Gateway adapters for an explicitly selected tenancy model.
pub struct ServerBuilder {
    config: ServerConfig,
    tenancy_mode: TenancyMode,
    capabilities: Option<Arc<dyn CapabilitiesProvider>>,
    readiness_checks: Vec<Arc<dyn ReadinessCheck>>,
    due_hooks: Vec<Arc<dyn DueJobHook>>,
    maintenance_hooks: Vec<Arc<dyn MaintenanceHook>>,
    authority: Authority,
    managed_executor: Option<Arc<dyn dispatch::ManagedAgentExecutor>>,
    viewer_posting_rate_limit: Option<ViewerPostingRateLimit>,
    delivery_instructions: Option<Arc<dyn DeliveryInstructionsProvider>>,
    cloud_drivers: cloud_agents::CloudDriverRegistry,
    extension_factory: Option<ExtensionFactory>,
    extension_routes: Vec<Box<dyn FnOnce(ExtensionContext) -> Router + Send>>,
    mcp_extension: Option<Arc<dyn McpExtensionProvider>>,
    test_composio: Option<connectors::composio::Endpoints>,
    #[cfg(test)]
    test_outbound_client: Option<outbound::OutboundHttpClient>,
    #[cfg(test)]
    test_webhook_clock: Option<Arc<std::sync::atomic::AtomicI64>>,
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
        let authority = Authority::new(tenancy_mode)
            .with_audit_retention(config.audit_retention_days)
            .with_quota_policy(authority::AutomationLimits {
                max_active_event_triggers: config.max_active_event_triggers,
                ..authority::AutomationLimits::default()
            });
        let mut cloud_drivers = cloud_agents::CloudDriverRegistry::default();
        cloud_agents::register_builtin_drivers(&mut cloud_drivers);
        Self {
            config,
            tenancy_mode,
            capabilities: None,
            readiness_checks: Vec::new(),
            due_hooks: Vec::new(),
            maintenance_hooks: Vec::new(),
            authority,
            managed_executor: None,
            viewer_posting_rate_limit: None,
            delivery_instructions: None,
            cloud_drivers,
            extension_factory: None,
            extension_routes: Vec::new(),
            mcp_extension: None,
            test_composio: None,
            #[cfg(test)]
            test_outbound_client: None,
            #[cfg(test)]
            test_webhook_clock: None,
        }
    }

    /// Route managed Machines owned by the wrapper through its typed executor.
    #[must_use]
    pub fn with_managed_agent_executor(
        mut self,
        executor: impl dispatch::ManagedAgentExecutor,
    ) -> Self {
        self.managed_executor = Some(Arc::new(executor));
        self
    }

    /// Register a BYO driver for one provider, including its catalog and runtime.
    #[must_use]
    pub fn with_cloud_agent_driver(mut self, driver: impl cloud_agents::CloudAgentDriver) -> Self {
        self.cloud_drivers.register(driver);
        self
    }

    /// Register deployment-specific static Remote MCP tools and Skills.
    #[must_use]
    pub fn with_mcp_extension_provider(mut self, provider: impl McpExtensionProvider) -> Self {
        self.mcp_extension = Some(Arc::new(provider));
        self
    }

    /// Supply deployment-specific descriptors for Browser and Machine discovery.
    #[must_use]
    pub fn with_capabilities_provider(mut self, provider: impl CapabilitiesProvider) -> Self {
        self.capabilities = Some(Arc::new(provider));
        self
    }

    /// Require an additional dependency before Core reports ready.
    #[must_use]
    pub fn with_readiness_check(mut self, check: impl ReadinessCheck) -> Self {
        self.readiness_checks.push(Arc::new(check));
        self
    }

    /// Deliver usage facts to a deployment-owned sink after transaction settlement.
    #[must_use]
    pub fn with_usage_sink(mut self, sink: impl UsageSink) -> Self {
        self.authority.usage = usage::UsageReporter::new(sink);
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

    /// Retire extension-owned state in the Workspace deletion transaction.
    #[must_use]
    pub fn with_workspace_deleted(mut self, hook: impl authority::WorkspaceDeleted) -> Self {
        self.authority = self.authority.with_workspace_deleted(hook);
        self
    }

    /// Register bounded time-sensitive work for both scheduler modes.
    #[must_use]
    pub fn with_due_job_hook(mut self, hook: impl DueJobHook) -> Self {
        self.due_hooks.push(Arc::new(hook));
        self
    }

    /// Register bounded low-frequency maintenance work for both scheduler modes.
    #[must_use]
    pub fn with_maintenance_hook(mut self, hook: impl MaintenanceHook) -> Self {
        self.maintenance_hooks.push(Arc::new(hook));
        self
    }

    /// Assemble the deployment extension from the verified Core pool and narrow service
    /// handles. Return an error here to fail startup; readiness probes are observational.
    #[must_use]
    pub fn with_extension_factory<F>(
        mut self,
        factory: impl FnOnce(ExtensionContext) -> F + Send + 'static,
    ) -> Self
    where
        F: Future<Output = Result<CoreExtension, MigrationError>> + Send + 'static,
    {
        self.extension_factory = Some(Box::new(move |services| Box::pin(factory(services))));
        self
    }

    /// Mount a Core-only extension. Its handlers can extract the shared BFF session and proof,
    /// and call [`record_next_wake_at`] after committing a mutation with a durable deadline.
    #[must_use]
    pub fn with_extension_routes(
        mut self,
        routes: impl FnOnce(ExtensionContext) -> Router + Send + 'static,
    ) -> Self {
        self.extension_routes.push(Box::new(routes));
        self
    }

    /// Route Composio requests and Connect Links to an HTTP mock bound to loopback.
    ///
    /// # Errors
    /// Rejects non-loopback addresses and addresses without a port.
    #[doc(hidden)]
    pub fn with_composio_loopback_test(
        mut self,
        address: std::net::SocketAddr,
    ) -> Result<Self, ConfigError> {
        self.test_composio = Some(connectors::composio::Endpoints::for_loopback_test(address)?);
        Ok(self)
    }

    /// Enable fixed UTC posting limits for Viewers, or leave them disabled with `None`.
    #[must_use]
    pub fn with_viewer_posting_rate_limit(mut self, limit: Option<ViewerPostingRateLimit>) -> Self {
        self.viewer_posting_rate_limit = limit;
        self
    }

    /// Supply an optional instruction layer for delivery input and valid claim rereads.
    #[must_use]
    pub fn with_delivery_instructions_provider(
        mut self,
        provider: impl DeliveryInstructionsProvider,
    ) -> Self {
        self.delivery_instructions = Some(Arc::new(provider));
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

    /// Suspend an account on the migrated fixed Organization Core host.
    /// # Errors
    /// Rejects an incompatible deployment, unknown account, last active owner, or failed commit.
    pub async fn suspend_account(
        self,
        account_id: uuid::Uuid,
    ) -> Result<auth::AccountChangeResult, MigrationError> {
        self.change_account_on_host(account_id, HostAccountChange::Suspend)
            .await
            .map(|(result, _)| result)
    }

    /// Restore an eligible account on the migrated fixed Organization Core host.
    /// # Errors
    /// Rejects an incompatible deployment, unknown account, stale reactivation, or failed commit.
    pub async fn restore_account(
        self,
        account_id: uuid::Uuid,
    ) -> Result<auth::AccountChangeResult, MigrationError> {
        self.change_account_on_host(account_id, HostAccountChange::Restore)
            .await
            .map(|(result, _)| result)
    }

    /// Revoke an account's Browser sessions on the migrated fixed Organization Core host.
    /// # Errors
    /// Rejects an incompatible deployment, unknown account, or failed commit.
    pub async fn revoke_sessions(
        self,
        account_id: uuid::Uuid,
    ) -> Result<auth::AccountChangeResult, MigrationError> {
        self.change_account_on_host(account_id, HostAccountChange::RevokeSessions)
            .await
            .map(|(result, _)| result)
    }

    /// Execute the binary's administrative command and return its stdout line.
    /// # Errors
    /// Returns a configuration, migration, or account change failure.
    #[doc(hidden)]
    pub async fn admin_command(
        self,
        command: config::AdminCommand,
    ) -> Result<String, MigrationError> {
        use config::AdminCommand;
        let (account, operation) = match command {
            AdminCommand::GrantOwner(input) => {
                let id = self.grant_owner(input.into_selector()).await?;
                return Ok(format!("Granted Organization owner to {id}"));
            }
            AdminCommand::SuspendAccount(input) => (input.account_id, HostAccountChange::Suspend),
            AdminCommand::RestoreAccount(input) => (input.account_id, HostAccountChange::Restore),
            AdminCommand::RevokeSessions(input) => {
                (input.account_id, HostAccountChange::RevokeSessions)
            }
        };
        let (result, pending) = self.change_account_on_host(account, operation).await?;
        let pending = pending.map_or_else(|| "unknown".into(), |count| count.to_string());
        Ok(format!(
            "Account {}: disabled={}, revision={}, sessions_revoked={}, kicks_queued={}, kicks_pending={pending}",
            result.account_id,
            result.disabled,
            result.revision,
            result.sessions_revoked,
            result.kicks_queued,
        ))
    }

    async fn change_account_on_host(
        self,
        account: uuid::Uuid,
        operation: HostAccountChange,
    ) -> Result<(auth::AccountChangeResult, Option<i64>), MigrationError> {
        use auth::AccountChange;
        if self.config.mode == ServerMode::Gateway
            || self.tenancy_mode != TenancyMode::SingleOrganization
        {
            return Err(ConfigError::Auth(
                "account administration requires SingleOrganization Core",
            )
            .into());
        }
        self.config.validate_auth(self.tenancy_mode)?;
        let callback = if self.config.mode == ServerMode::Core {
            core_callbacks(
                &self.config,
                internal_secret(&self.config)?.as_ref(),
                &Sockets::default(),
            )?
            .1
        } else {
            None
        };
        let pool = verified_core_pool(&self.config).await?;
        let mut auth = AuthService::new(
            pool.clone(),
            self.authority,
            self.tenancy_mode,
            &self.config,
        )?;
        auth.carrier_gateway = callback.clone();
        let browser_only = matches!(operation, HostAccountChange::RevokeSessions);
        let change = match operation {
            HostAccountChange::Suspend => AccountChange::Suspend,
            HostAccountChange::Restore => {
                AccountChange::Restore(auth.prepare_reactivation(account).await?)
            }
            HostAccountChange::RevokeSessions => AccountChange::RevokeSessions,
        };
        let result = auth.host_account_change(account, change).await?;
        let pending = match jobs::push_account_kicks(
            &pool,
            callback.as_ref(),
            account,
            browser_only,
        )
        .await
        {
            Ok(count) => {
                if count > 0 {
                    tracing::warn!(%account, count, "socket kicks pending for the serving scheduler");
                }
                Some(count)
            }
            Err(error) => {
                tracing::warn!(%account, %error, "account change committed; socket kick status unknown, durable retries remain");
                None
            }
        };
        Ok((result, pending))
    }

    /// Build a router without starting background tasks. Use [`Self::build_server`] to serve
    /// with the configured scheduler.
    ///
    /// # Errors
    /// Fails on invalid configuration or a required Core database operation.
    pub async fn build(self) -> Result<Router, MigrationError> {
        Ok(self.build_server().await?.router)
    }

    /// Build the selected serving adapter and expose the in-process scheduler, when enabled.
    ///
    /// # Errors
    /// Fails on invalid configuration or a required Core database operation.
    #[allow(clippy::too_many_lines)]
    pub async fn build_server(self) -> Result<BuiltServer, MigrationError> {
        let config = self.config;
        config.validate_scheduler()?;
        config.validate_audit_retention()?;
        config.validate_auth(self.tenancy_mode)?;
        let sockets = Sockets::default();
        let secret = internal_secret(&config)?;
        let mut state = AppState {
            mode: config.mode,
            browser: BrowserDiscovery {
                base: CapabilitiesResponse {
                    deployment: DeploymentCapabilities {
                        tenancy_mode: self.tenancy_mode,
                        auth_local_password: config.auth_local_password_enabled,
                        auth_owlauth: config.auth_owlauth_enabled,
                        api_capabilities: Vec::new(),
                    },
                    auth_local_signup: config.auth_local_signup_enabled,
                    space_files_enabled: false,
                    surfaces: Vec::new(),
                    organization_badges: Vec::new(),
                    notices: None,
                    web_push_vapid_public_key: None,
                    cli_install: config.cli_install.clone(),
                },
                provider: None,
            },
            db: None,
            webhook_key: None,
            mcp_url: None,
            browser_auth: None,
            readiness_checks: self.readiness_checks,
        };
        if config.mode == ServerMode::Gateway {
            return build_gateway(&config, state, secret, sockets);
        }
        let pwa = pwa::Pwa::load(&config)?;
        let notifications = notifications::Runners::configure(
            &config,
            #[cfg(test)]
            self.test_outbound_client,
            #[cfg(test)]
            self.test_webhook_clock,
        )?;
        state.webhook_key = notifications
            .webhook
            .as_ref()
            .map(|runner| runner.key.clone());
        state.browser.base.web_push_vapid_public_key = notifications.vapid_public_key;
        let (callback_url, callbacks) = core_callbacks(&config, secret.as_ref(), &sockets)?;
        let pool = core_pool(&config).await?;
        notifications::verify_webhook_setup(&pool, state.webhook_key.as_deref()).await?;
        let files = configured_files(&config, &pool, &self.authority).await?;
        state.browser.base.space_files_enabled = files.is_some();
        let mut auth = AuthService::new(pool.clone(), self.authority, self.tenancy_mode, &config)?;
        if let Some(endpoints) = self.test_composio {
            auth.connectors.composio = endpoints;
        }
        auth.managed_executor = self.managed_executor;
        auth.viewer_posting_rate_limit = self.viewer_posting_rate_limit;
        auth.delivery_instructions = self.delivery_instructions;
        auth.cloud_drivers = self.cloud_drivers;
        auth.web_push_enabled = notifications.push.is_some();
        auth.webhook_key = state.webhook_key.clone();
        auth.carrier_gateway = callbacks.clone();
        let scheduler_wake = jobs::WakeCoordinator::default();
        if config.scheduler == SchedulerMode::Internal {
            auth.scheduler_wake = Some(scheduler_wake.clone());
        }
        let extension_services = |auth: &AuthService| ExtensionContext {
            pool: pool.clone(),
            auth: auth.clone(),
            files: files.clone(),
            wake: scheduler_wake.clone(),
        };
        let mut extension = match self.extension_factory {
            Some(factory) => factory(extension_services(&auth)).await?,
            None => CoreExtension::default(),
        };
        state.browser.provider = extension.capabilities.or(self.capabilities);
        if let Some(provider) = &state.browser.provider {
            state.browser.base.deployment.api_capabilities = provider.api_capabilities();
            if state.browser.base.cli_install.is_none() {
                state.browser.base.cli_install = provider.cli_install();
            }
            state.browser_auth = Some(Arc::new(auth.clone()));
        }
        auth.bootstrap_env(&config).await?;
        let mut due_hooks = self.due_hooks;
        due_hooks.append(&mut extension.due_hooks);
        let mut maintenance_hooks = self.maintenance_hooks;
        maintenance_hooks.append(&mut extension.maintenance_hooks);
        let runtime = Arc::new(cloud_agents::CloudAgentRuntime::new(
            pool.clone(),
            dispatch::Dispatch::new(auth.clone()),
            scheduler_wake.clone(),
        ));
        due_hooks.insert(0, runtime.clone());
        auth.cloud_executor = Some(runtime);
        let jobs = JobRunner::new(
            pool.clone(),
            dispatch::Dispatch::new(auth.clone()),
            callbacks,
            due_hooks,
            maintenance_hooks,
        )
        .with_files(files.clone())
        .with_notifications(notifications.push, notifications.webhook);
        let signing_secret = secret
            .clone()
            .unwrap_or_else(|| SecretValue::new(uuid::Uuid::new_v4().to_string()));
        state.mcp_url = Some(auth.mcp_resource());
        let mcp = AgentMcp::new(
            &jobs,
            files.as_ref(),
            (config.scheduler == SchedulerMode::Internal).then_some(&scheduler_wake),
            &signing_secret,
            extension.mcp.or(self.mcp_extension),
        )?;
        let mut core_api = auth
            .routes(
                &signing_secret,
                jobs.clone(),
                files.as_ref(),
                state.browser.clone(),
            )?
            .merge(mcp::routes(&mcp, &config.public_origin, secret.as_ref()))
            .merge(extension.routes);
        for extension in self.extension_routes {
            core_api = core_api.merge(extension(extension_services(&auth)));
        }
        if let Some(secret) = &secret {
            core_api = core_api.merge(auth::ws::routes(auth, secret, callback_url, jobs.clone()));
            if config.mode == ServerMode::Core {
                core_api = core_api.merge(job_routes(jobs.clone(), secret));
            }
        }
        let scheduler = (config.scheduler == SchedulerMode::Internal).then(|| {
            Scheduler::new(
                jobs.clone(),
                scheduler_wake,
                config.scheduler_max_wait,
                config.maintenance_interval,
            )
        });
        let drain_worker = scheduler.as_ref().map(|_| jobs.drain_worker());
        state.db = Some(pool);
        let base = (config.mode == ServerMode::All).then(|| probes(state.clone()));
        let core = build_router(
            state,
            core_api.fallback(pwa.handler()),
            scheduler.as_ref(),
            drain_worker.as_ref(),
            &jobs,
        );
        let router = base.map_or_else(
            || core.clone(),
            |base| gateway::routes(base, Some(CoreTarget::Local(core.clone())), secret, sockets),
        );
        Ok(BuiltServer {
            router,
            jobs: Some(jobs),
            files,
            mcp: Some(mcp),
            scheduler,
            drain_worker,
            private_router: None,
            private_bind: config.gateway_internal_bind,
        })
    }
}

fn build_gateway(
    config: &ServerConfig,
    state: AppState,
    secret: Option<SecretValue>,
    sockets: Sockets,
) -> Result<BuiltServer, MigrationError> {
    let remote_core = config
        .core_url
        .as_deref()
        .map(|url| {
            if secret.is_none() {
                return Err(ConfigError::Missing(INTERNAL_SHARED_SECRET));
            }
            Ok(CoreTarget::Remote {
                client: gateway::http_client()?,
                origin: gateway::origin(url, "OWLSPACE_CORE_URL")?,
            })
        })
        .transpose()?;
    let private_router = secret
        .as_ref()
        .map(|secret| gateway::internal_routes(sockets.clone(), secret));
    let router = gateway::routes(probes(state), remote_core, secret, sockets);
    Ok(BuiltServer {
        router,
        jobs: None,
        files: None,
        mcp: None,
        scheduler: None,
        drain_worker: None,
        private_router,
        private_bind: config.gateway_internal_bind,
    })
}

/// Core services available to a trusted deployment route adapter.
#[derive(Clone)]
pub struct ExtensionContext {
    /// The verified serving pool; this is the same pool used by Core.
    pub pool: PgPool,
    pub auth: AuthService,
    pub files: Option<SpaceFiles>,
    /// Process-local wake. External schedulers consume response or job outcome deadlines.
    pub wake: jobs::WakeCoordinator,
}

/// Serving adapter and optional Core runtime handles. Building does not start timer tasks.
pub struct BuiltServer {
    /// Router for this serving mode.
    pub router: Router,
    /// Shared Core job service (absent in Gateway mode).
    pub jobs: Option<JobRunner>,
    /// Configured Core file service (absent in Gateway mode or without a payload backend).
    pub files: Option<SpaceFiles>,
    /// In-process Agent tool service (absent in Gateway mode).
    pub mcp: Option<AgentMcp>,
    /// Scheduler owned by this process (absent in external and Gateway modes).
    pub scheduler: Option<Scheduler>,
    /// Post-commit dispatch worker (absent in Gateway mode).
    pub drain_worker: Option<dispatch::DrainWorker>,
    /// Private Gateway callbacks; serve only on trusted ingress.
    pub private_router: Option<Router>,
    /// Configured bind for the private listener, if enabled.
    pub private_bind: Option<std::net::SocketAddr>,
}

async fn configured_files(
    config: &ServerConfig,
    pool: &PgPool,
    authority: &Authority,
) -> Result<Option<SpaceFiles>, ConfigError> {
    let Some(storage) = config.storage.clone() else {
        return Ok(None);
    };
    Ok(Some(SpaceFiles::new(
        pool.clone(),
        authority.clone(),
        storage.open(&config.public_origin).await?,
    )))
}

fn internal_secret(config: &ServerConfig) -> Result<Option<SecretValue>, ConfigError> {
    let secret = config
        .internal_shared_secret
        .as_ref()
        .map(|source| source.resolve(INTERNAL_SHARED_SECRET))
        .transpose()?;
    if secret
        .as_ref()
        .is_some_and(|secret| !is_bearer_token(secret.expose()))
    {
        return Err(ConfigError::InvalidBearerSecret(INTERNAL_SHARED_SECRET));
    }
    Ok(secret.or_else(|| {
        (config.mode == ServerMode::All).then(|| SecretValue::new(uuid::Uuid::new_v4().to_string()))
    }))
}

fn core_callbacks(
    config: &ServerConfig,
    secret: Option<&SecretValue>,
    sockets: &Sockets,
) -> Result<(Option<String>, Option<GatewayClient>), ConfigError> {
    if config.mode == ServerMode::All {
        return Ok((
            Some(jobs::LOCAL_GATEWAY_URL.into()),
            Some(GatewayClient::Local(sockets.clone())),
        ));
    }
    let url = config
        .gateway_url
        .as_deref()
        .map(|url| gateway::origin(url, "OWLSPACE_GATEWAY_URL").map(String::from))
        .transpose()?;
    if url.is_some() && secret.is_none() {
        return Err(ConfigError::Missing(INTERNAL_SHARED_SECRET));
    }
    let client = secret
        .map(|secret| -> Result<_, ConfigError> {
            Ok(GatewayClient::Remote {
                client: gateway::http_client()?,
                secret: secret.clone(),
            })
        })
        .transpose()?;
    Ok((url, client))
}

enum HostAccountChange {
    Suspend,
    Restore,
    RevokeSessions,
}

async fn verified_core_pool(config: &ServerConfig) -> Result<PgPool, MigrationError> {
    let runtime = migrations::runtime_database_options(config.database_url.as_ref())?;
    let pool = migrations::runtime_pool(runtime, config.db_max_connections).await?;
    migrations::verify(&pool).await?;
    Ok(pool)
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
    let pool = migrations::runtime_pool(runtime, config.db_max_connections).await?;
    migrations::verify(&pool).await?;
    Ok(pool)
}

#[derive(Clone)]
pub(crate) struct BrowserDiscovery {
    base: CapabilitiesResponse,
    provider: Option<Arc<dyn CapabilitiesProvider>>,
}

impl BrowserDiscovery {
    pub(crate) async fn resolve(
        &self,
        caller: Option<BrowserCapabilityCaller>,
        headers: &HeaderMap,
        snapshot: &mut PgConnection,
    ) -> CapabilitiesResponse {
        let mut response = self.base.clone();
        if let Some(provider) = &self.provider {
            let locale = browser_locale(headers);
            let extensions = provider
                .browser_capabilities(caller, locale, snapshot)
                .await;
            response.surfaces = extensions.surfaces;
            response.notices = extensions.notices;
            if let Some(caller) = caller.filter(|caller| !caller.must_change_password) {
                response.organization_badges =
                    provider.organization_badges(caller, locale, snapshot).await;
                for badge in &mut response.organization_badges {
                    if badge
                        .action_href
                        .as_deref()
                        .is_some_and(|href| !same_origin_path(href))
                    {
                        badge.action_href = None;
                        badge.action_label = None;
                    }
                }
            }
        }
        response
    }
}

fn browser_locale(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::ACCEPT_LANGUAGE)?.to_str().ok()?.trim();
    // The PWA sends one tag. Accept the leading range from browser defaults too,
    // even when the full Accept-Language list exceeds 64 bytes.
    let tag = value.split([',', ';']).next()?.trim();
    if tag.len() > 64 || !tag.bytes().all(|byte| (b' '..=b'~').contains(&byte)) {
        return None;
    }
    let mut subtags = tag.split('-');
    let primary = subtags.next()?;
    (!primary.is_empty()
        && primary.len() <= 8
        && primary.bytes().all(|byte| byte.is_ascii_alphabetic())
        && subtags.all(|part| {
            !part.is_empty()
                && part.len() <= 8
                && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
        }))
    .then_some(tag)
}

fn same_origin_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && !path
            .bytes()
            .any(|byte| byte == b'\\' || byte <= b' ' || byte == 127)
}

#[derive(Clone)]
struct AppState {
    mode: ServerMode,
    browser: BrowserDiscovery,
    db: Option<PgPool>,
    webhook_key: Option<Arc<notifications::webhooks::EncryptionKey>>,
    mcp_url: Option<String>,
    browser_auth: Option<Arc<AuthService>>,
    readiness_checks: Vec<Arc<dyn ReadinessCheck>>,
}

impl AppState {
    async fn is_ready(&self, pool: &PgPool) -> bool {
        if migrations::verify(pool).await.is_err() {
            return false;
        }
        if notifications::verify_webhook_setup(pool, self.webhook_key.as_deref())
            .await
            .is_err()
        {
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

fn probes(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .with_state(state)
}

fn build_router(
    state: AppState,
    core_routes: Router,
    scheduler: Option<&Scheduler>,
    drain: Option<&dispatch::DrainWorker>,
    jobs: &JobRunner,
) -> Router {
    let router = Router::new()
        .route("/api/browser/capabilities", get(browser_capabilities))
        .route("/api/machine/capabilities", get(machine_capabilities))
        .with_state(state.clone())
        .merge(probes(state))
        .merge(core_routes.layer(middleware::from_fn_with_state(
            jobs.clone(),
            presence::publish_committed,
        )))
        .layer(middleware::from_fn_with_state(
            drain
                .map(dispatch::DrainWorker::wake_coordinator)
                .into_iter()
                .chain(scheduler.map(Scheduler::wake_coordinator))
                .collect::<Vec<_>>(),
            publish_next_wake_at,
        ));
    router.layer(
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
    let response = if let Some(auth) = &state.browser_auth
        && let Ok(mut snapshot) = auth.begin_read().await
    {
        let caller = auth
            .capability_caller(&mut snapshot, request.headers())
            .await;
        state
            .browser
            .resolve(caller, request.headers(), &mut snapshot)
            .await
    } else {
        state.browser.base
    };
    (
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(response),
    )
}

async fn machine_capabilities(State(state): State<AppState>) -> Json<MachineCapabilitiesResponse> {
    Json(MachineCapabilitiesResponse {
        deployment: state.browser.base.deployment,
        mcp_url: state.mcp_url.clone(),
    })
}
