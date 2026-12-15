#[path = "../../owlspace-cli/tests/fixtures/process.rs"]
mod process;

use std::{path::PathBuf, time::Duration};
use tokio::process::Command;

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

#[tokio::test]
async fn notification_configuration_fails_before_connecting_to_postgres() {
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
        let mut command = Command::new(env!("CARGO_BIN_EXE_owlspace-server"));
        command
            .args(["--mode", "core"])
            .env_clear()
            .envs(env.iter().copied());
        let output = process::collect(command, Duration::from_secs(15), None)
            .await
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

#[tokio::test]
async fn external_scheduler_fails_closed_for_core_and_all() {
    for (mode, expected) in [
        ("core", "OWLSPACE_INTERNAL_SHARED_SECRET is required"),
        ("all", "external scheduling requires --mode core"),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_owlspace-server"));
        command
            .env_clear()
            .args(["--mode", mode, "--scheduler", "external"]);
        let output = process::collect(command, Duration::from_secs(15), None)
            .await
            .unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(expected)
                || String::from_utf8_lossy(&output.stderr).contains(expected)
        );
    }
}

#[tokio::test]
async fn split_gateway_requires_a_private_callback_listener() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_owlspace-server"));
    command
        .env_clear()
        .env("OWLSPACE_CORE_URL", "http://127.0.0.1:1")
        .env("OWLSPACE_INTERNAL_SHARED_SECRET", "test-gateway-only")
        .args(["--mode", "gateway", "--bind", "127.0.0.1:0"]);
    let output = process::collect(command, Duration::from_secs(15), None)
        .await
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

#[tokio::test]
async fn external_scheduler_rejects_unusable_credentials_without_leaking_them() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_owlspace-server"));
    command
        .env_clear()
        .env("OWLSPACE_INTERNAL_SHARED_SECRET", "canary,invalid")
        .args(["--mode", "core", "--scheduler", "external"]);
    let output = process::collect(command, Duration::from_secs(15), None)
        .await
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

#[tokio::test]
async fn credential_values_cannot_enter_cli_diagnostics() {
    let binary = env!("CARGO_BIN_EXE_owlspace-server");
    for args in ["--database-url=postgresql://canary", "--bind=canary"] {
        let mut command = Command::new(binary);
        command.arg(args);
        let output = process::collect(command, Duration::from_secs(15), None)
            .await
            .unwrap();
        assert!(!output.status.success());
        assert!(!String::from_utf8_lossy(&output.stderr).contains("canary"));
        assert!(!String::from_utf8_lossy(&output.stdout).contains("canary"));
    }
    let mut command = Command::new(binary);
    command
        .env_clear()
        .env(
            "OWLSPACE_MIGRATION_DATABASE_URL",
            "postgresql://canary:canary@localhost:1/db?canary=canary&sslmode=canary",
        )
        .args(["--migrate-only"]);
    let output = process::collect(command, Duration::from_secs(15), None)
        .await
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

#[tokio::test]
async fn bounded_command_kills_descendants_and_collects_both_pipes() {
    use std::io::Write as _;
    const TEST: &str = "bounded_command_kills_descendants_and_collects_both_pipes";
    const ROLE: &str = "OWLSPACE_PROCESS_TEST_ROLE";
    const LOCK: &str = "OWLSPACE_PROCESS_TEST_LOCK";
    let executable = std::env::current_exe().unwrap();
    match std::env::var(ROLE).as_deref() {
        Ok("parent") => {
            // Exit the leader once the descendant holds the pipes and the lock.
            let mut child = std::process::Command::new(executable)
                .args(["--exact", TEST, "--nocapture"])
                .env(ROLE, "descendant")
                .spawn()
                .unwrap();
            let path = std::env::var_os(LOCK).unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while !std::path::Path::new(&path)
                .with_extension("ready")
                .is_file()
            {
                assert!(std::time::Instant::now() < deadline, "descendant not ready");
                assert!(
                    child.try_wait().unwrap().is_none(),
                    "descendant exited before readiness"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            // The descendant is intentionally still alive when the leader exits.
            std::process::exit(0);
        }
        Ok("descendant") => {
            let path = std::env::var_os(LOCK).unwrap();
            let lock = std::fs::File::open(&path).unwrap();
            lock.lock_shared().unwrap();
            std::io::stdout().write_all(&vec![b'a'; 80_000]).unwrap();
            std::io::stderr().write_all(&vec![b'b'; 80_000]).unwrap();
            println!("stdout fixture ready");
            eprintln!("stderr fixture ready");
            std::fs::write(std::path::Path::new(&path).with_extension("ready"), "").unwrap();
            std::thread::sleep(Duration::from_secs(12));
        }
        _ => {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("descendant.lock");
            let lock = std::fs::File::create(&path).unwrap();
            let mut command = Command::new(executable);
            command
                .args(["--exact", TEST, "--nocapture"])
                .env(ROLE, "parent")
                .env(LOCK, path);
            let error = process::collect(command, Duration::from_secs(2), None)
                .await
                .unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
            let diagnostic = error.to_string();
            assert!(
                diagnostic.contains("stdout fixture ready")
                    && diagnostic.contains("stderr fixture ready")
            );
            tokio::time::timeout(Duration::from_secs(1), async {
                loop {
                    match lock.try_lock() {
                        Ok(()) => break,
                        Err(std::fs::TryLockError::WouldBlock) => tokio::task::yield_now().await,
                        Err(error) => panic!("cannot inspect descendant lock: {error}"),
                    }
                }
            })
            .await
            .expect("descendant still holds its process-owned lock after timeout");
        }
    }
}
