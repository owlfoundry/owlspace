//! Real PostgreSQL 17 integration smoke test backed by Testcontainers.
//!
//! When `OWLSPACE_REQUIRE_DOCKER=1` is set (as in `make test-pg` and CI),
//! Docker unavailability fails the test rather than skipping.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use owlspace_server::{AppState, ServerMode, build_router};
use owlspace_types::TenancyMode;
use sqlx::postgres::PgPoolOptions;
use testcontainers::{
    GenericImage, ImageExt,
    core::{IntoContainerPort, WaitFor},
    runners::AsyncRunner,
};
use tower::ServiceExt;

fn docker_required() -> bool {
    std::env::var("OWLSPACE_REQUIRE_DOCKER")
        .is_ok_and(|value| matches!(value.as_str(), "1" | "true" | "TRUE"))
}

#[tokio::test]
async fn readyz_verifies_real_postgresql_17_connection() {
    let image = GenericImage::new("postgres", "17-bookworm")
        .with_exposed_port(5432.tcp())
        .with_wait_for(WaitFor::message_on_stderr(
            "database system is ready to accept connections",
        ))
        .with_env_var("POSTGRES_USER", "owlspace")
        .with_env_var("POSTGRES_PASSWORD", "owlspace_test")
        .with_env_var("POSTGRES_DB", "owlspace_test");

    let container = match image.start().await {
        Ok(container) => container,
        Err(error) => {
            assert!(
                !docker_required(),
                "OWLSPACE_REQUIRE_DOCKER=1 is set but PostgreSQL 17 container failed to start: {error}"
            );
            eprintln!(
                "skipping PostgreSQL 17 integration smoke test (Docker unavailable): {error}"
            );
            return;
        }
    };

    let host = container.get_host().await.expect("resolve container host");
    let port = container
        .get_host_port_ipv4(5432)
        .await
        .expect("resolve container postgres port");
    let url = format!("postgres://owlspace:owlspace_test@{host}:{port}/owlspace_test");

    let mut last_error = None;
    let mut pool = None;
    for _ in 0..20 {
        match PgPoolOptions::new().max_connections(2).connect(&url).await {
            Ok(connected) => {
                pool = Some(connected);
                break;
            }
            Err(error) => {
                last_error = Some(error);
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
        }
    }
    let pool = pool.unwrap_or_else(|| {
        panic!("failed to connect to PostgreSQL 17 test container: {last_error:?}")
    });

    let server_version: String = sqlx::query_scalar("SHOW server_version")
        .fetch_one(&pool)
        .await
        .expect("query server_version");
    assert!(
        server_version.starts_with("17."),
        "expected PostgreSQL 17, got {server_version}"
    );

    let app = build_router(AppState::new(
        ServerMode::Core,
        TenancyMode::SingleOrganization,
        true,
        false,
        Some(pool),
    ));

    let response = app
        .oneshot(
            Request::builder()
                .uri("/readyz")
                .body(Body::empty())
                .expect("build readyz request"),
        )
        .await
        .expect("readyz response");
    assert_eq!(response.status(), StatusCode::OK);
}
