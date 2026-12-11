use std::{path::PathBuf, process::Command};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use owlspace_server::{
    MigrationMode, ServerBuilder, ServerConfig, ServerMode, config::SecretSource,
};
use tower::ServiceExt;

#[tokio::test]
async fn gateway_skips_database_and_migrations_even_with_unusable_settings() {
    let missing = SecretSource::File(PathBuf::from("/missing-test-secret"));
    let app = ServerBuilder::single_organization(ServerConfig {
        mode: ServerMode::Gateway,
        migration_mode: MigrationMode::Apply,
        database_url: Some(missing.clone()),
        migration_database_url: Some(missing.clone()),
        web_push_vapid_private_key: Some(missing.clone()),
        webhook_encryption_key: Some(missing),
        ..ServerConfig::default()
    })
    .build()
    .await
    .expect("Gateway never resolves database URLs");
    assert_eq!(status(app.clone(), "/healthz").await, StatusCode::OK);
    assert_eq!(status(app, "/readyz").await, StatusCode::OK);
}

#[tokio::test]
async fn multi_organization_cannot_bypass_auth_validation() {
    let config = ServerConfig {
        mode: ServerMode::Gateway,
        ..ServerConfig::default()
    };
    assert!(
        ServerBuilder::multi_organization(config)
            .build()
            .await
            .is_err()
    );
}

#[tokio::test]
async fn core_and_all_require_a_runtime_database() {
    for mode in [ServerMode::Core, ServerMode::All] {
        let config = ServerConfig {
            mode,
            ..ServerConfig::default()
        };
        let result = ServerBuilder::single_organization(config).build().await;
        assert!(matches!(
            result,
            Err(owlspace_server::migrations::MigrationError::Config(
                owlspace_server::config::ConfigError::Missing("OWLSPACE_DATABASE_URL")
            ))
        ));
    }
}

#[test]
fn notification_configuration_fails_before_connecting_to_postgres() {
    let public =
        "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8";
    let key = "yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw";
    let partial = [("OWLSPACE_WEB_PUSH_VAPID_PUBLIC_KEY", public)];
    let mismatched = [
        partial[0],
        (
            "OWLSPACE_WEB_PUSH_VAPID_PRIVATE_KEY",
            "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94",
        ),
        (
            "OWLSPACE_WEB_PUSH_VAPID_SUBJECT",
            "mailto:push@example.test",
        ),
    ];
    let invalid_subject = [
        partial[0],
        ("OWLSPACE_WEB_PUSH_VAPID_PRIVATE_KEY", key),
        ("OWLSPACE_WEB_PUSH_VAPID_SUBJECT", "https:///"),
    ];
    let invalid_webhook = [("OWLSPACE_WEBHOOK_ENCRYPTION_KEY", "redaction-canary")];
    for (env, diagnostic) in [
        (
            partial.as_slice(),
            "VAPID public key, private key and subject must be set together",
        ),
        (
            mismatched.as_slice(),
            "invalid VAPID P-256 key pair or contact URI",
        ),
        (
            invalid_subject.as_slice(),
            "invalid VAPID P-256 key pair or contact URI",
        ),
        (
            invalid_webhook.as_slice(),
            "invalid environment setting OWLSPACE_WEBHOOK_ENCRYPTION_KEY",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_owlspace-server"))
            .args(["--mode", "core"])
            .env_clear()
            .envs(env.iter().copied())
            .output()
            .unwrap();
        assert!(!output.status.success());
        let logs = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(logs.contains(diagnostic), "{logs}");
        assert!(!logs.contains("OWLSPACE_DATABASE_URL"));
        assert!(!logs.contains("redaction-canary"));
        assert!(!logs.contains(key));
    }
}

#[test]
fn external_scheduler_fails_closed_for_core_and_all() {
    for (mode, expected) in [
        ("core", "OWLSPACE_INTERNAL_SHARED_SECRET is required"),
        ("all", "external scheduling requires --mode core"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_owlspace-server"))
            .env_clear()
            .args(["--mode", mode, "--scheduler", "external"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(expected)
                || String::from_utf8_lossy(&output.stderr).contains(expected)
        );
    }
}

#[test]
fn split_gateway_requires_a_private_callback_listener() {
    let output = Command::new(env!("CARGO_BIN_EXE_owlspace-server"))
        .env_clear()
        .env("OWLSPACE_CORE_URL", "http://127.0.0.1:1")
        .env("OWLSPACE_INTERNAL_SHARED_SECRET", "test-gateway-only")
        .args(["--mode", "gateway", "--bind", "127.0.0.1:0"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let logs = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(logs.contains("OWLSPACE_GATEWAY_INTERNAL_BIND is required"));
    assert!(!logs.contains("owlspace-server listening"));
}

#[test]
fn external_scheduler_rejects_unusable_credentials_without_leaking_them() {
    let output = Command::new(env!("CARGO_BIN_EXE_owlspace-server"))
        .env_clear()
        .env("OWLSPACE_INTERNAL_SHARED_SECRET", "canary,invalid")
        .args(["--mode", "core", "--scheduler", "external"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let logs = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(logs.contains("OWLSPACE_INTERNAL_SHARED_SECRET must be a valid Bearer token"));
    assert!(!logs.contains("canary"));
}

#[test]
fn credential_values_cannot_enter_cli_diagnostics() {
    let binary = env!("CARGO_BIN_EXE_owlspace-server");
    for args in ["--database-url=postgresql://canary", "--bind=canary"] {
        let output = Command::new(binary).arg(args).output().unwrap();
        assert!(!output.status.success());
        assert!(!String::from_utf8_lossy(&output.stderr).contains("canary"));
        assert!(!String::from_utf8_lossy(&output.stdout).contains("canary"));
    }
    let output = Command::new(binary)
        .env_clear()
        .env(
            "OWLSPACE_MIGRATION_DATABASE_URL",
            "postgresql://canary:canary@localhost:1/db?canary=canary&sslmode=canary",
        )
        .args(["--migrate-only"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("canary"));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("canary"));
}

async fn status(app: Router, uri: &'static str) -> StatusCode {
    app.oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap()
        .status()
}
