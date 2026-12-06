//! OwlSpace server library exposing Gateway, Core, and combined runtime modes.

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use clap::ValueEnum;
use owlspace_types::{
    CapabilitiesResponse, HealthResponse, InternalJobResponse, InternalTickRequest, TenancyMode,
};
use sqlx::PgPool;
use tower_http::trace::TraceLayer;

/// Runtime role selected by `--mode gateway|core|all`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SchedulerMode {
    /// Self-hosted in-process Tokio wake and maintenance loops.
    Internal,
    /// Hosted external alarm and Cron triggers (`POST /internal/v1/jobs/*`).
    External,
}

/// Shared application state for the walking-skeleton router.
#[derive(Debug, Clone)]
pub struct AppState {
    mode: ServerMode,
    tenancy_mode: TenancyMode,
    auth_local_password: bool,
    auth_owlauth: bool,
    db: Option<PgPool>,
}

impl AppState {
    /// Construct a new server state.
    #[must_use]
    pub const fn new(
        mode: ServerMode,
        tenancy_mode: TenancyMode,
        auth_local_password: bool,
        auth_owlauth: bool,
        db: Option<PgPool>,
    ) -> Self {
        Self {
            mode,
            tenancy_mode,
            auth_local_password,
            auth_owlauth,
            db,
        }
    }

    /// Return the configured server mode.
    #[must_use]
    pub const fn mode(&self) -> ServerMode {
        self.mode
    }
}

/// Build the Axum HTTP router for the given [`AppState`].
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/api/browser/v1/capabilities", get(capabilities))
        .route("/internal/v1/jobs/tick", post(internal_jobs_tick))
        .route(
            "/internal/v1/jobs/maintenance",
            post(internal_jobs_maintenance),
        )
        .layer(TraceLayer::new_for_http())
        .with_state(state)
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
    if let Some(pool) = &state.db {
        sqlx::query_scalar::<_, i32>("SELECT 1")
            .fetch_one(pool)
            .await
            .map_err(|_| (StatusCode::SERVICE_UNAVAILABLE, "database unavailable"))?;
    }
    Ok(Json(HealthResponse {
        status: "ok".to_owned(),
        mode: state.mode.as_str().to_owned(),
    }))
}

async fn capabilities(State(state): State<AppState>) -> Json<CapabilitiesResponse> {
    Json(CapabilitiesResponse {
        tenancy_mode: state.tenancy_mode,
        auth_local_password: state.auth_local_password,
        auth_owlauth: state.auth_owlauth,
        surfaces: Vec::new(),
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

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use owlspace_types::{CapabilitiesResponse, HealthResponse, TenancyMode};
    use tower::ServiceExt;

    use super::{AppState, ServerMode, build_router};

    #[tokio::test]
    async fn healthz_and_capabilities_match_single_org_defaults() {
        let app = build_router(AppState::new(
            ServerMode::All,
            TenancyMode::SingleOrganization,
            true,
            false,
            None,
        ));

        let health_response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/healthz")
                    .body(Body::empty())
                    .expect("build health request"),
            )
            .await
            .expect("health response");
        assert_eq!(health_response.status(), StatusCode::OK);
        let health_body = to_bytes(health_response.into_body(), usize::MAX)
            .await
            .expect("read health body");
        let health: HealthResponse =
            serde_json::from_slice(&health_body).expect("decode health response");
        assert_eq!(health.status, "ok");
        assert_eq!(health.mode, "all");

        let caps_response = app
            .oneshot(
                Request::builder()
                    .uri("/api/browser/v1/capabilities")
                    .body(Body::empty())
                    .expect("build capabilities request"),
            )
            .await
            .expect("capabilities response");
        assert_eq!(caps_response.status(), StatusCode::OK);
        let caps_body = to_bytes(caps_response.into_body(), usize::MAX)
            .await
            .expect("read capabilities body");
        let caps: CapabilitiesResponse =
            serde_json::from_slice(&caps_body).expect("decode capabilities response");
        assert_eq!(caps.tenancy_mode, TenancyMode::SingleOrganization);
        assert!(caps.auth_local_password);
        assert!(!caps.auth_owlauth);
        assert_eq!(caps.surfaces, Vec::new());
    }
}
