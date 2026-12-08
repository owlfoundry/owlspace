use std::time::Duration;

use sqlx::{PgPool, postgres::PgPoolOptions};
use testcontainers::{
    ContainerAsync, GenericImage, ImageExt,
    core::{IntoContainerPort, WaitFor},
    runners::AsyncRunner,
};

pub async fn postgres() -> Option<(ContainerAsync<GenericImage>, String, PgPool)> {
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
                !std::env::var("OWLSPACE_REQUIRE_DOCKER")
                    .is_ok_and(|value| matches!(value.as_str(), "1" | "true" | "TRUE")),
                "could not start the required PostgreSQL 17 container: {error}"
            );
            eprintln!("skipping PostgreSQL 17 test (Docker unavailable): {error}");
            return None;
        }
    };
    let host = container.get_host().await.unwrap();
    let port = container.get_host_port_ipv4(5432).await.unwrap();
    let url = format!("postgres://owlspace:owlspace_test@{host}:{port}/owlspace_test");
    let pool = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match PgPoolOptions::new().max_connections(2).connect(&url).await {
                Ok(pool) => break pool,
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    })
    .await
    .expect("PostgreSQL 17 accepts TCP connections");
    let version: String = sqlx::query_scalar("SHOW server_version")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(version.starts_with("17."));
    Some((container, url, pool))
}
