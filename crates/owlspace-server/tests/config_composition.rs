#[path = "../../owlspace-cli/tests/fixtures/process.rs"]
mod process;

use std::{env, fs, path::Path, time::Duration};
use tokio::process::Command;

use clap::Parser;
use owlspace_server::{
    ServerConfig, ServerConfigFile, ServerMode,
    config::{ConfigArgs, ConfigError, SecretSource},
    migrations::{self, MigrationError},
};

fn split(text: &str) -> Result<ServerConfigFile, ConfigError> {
    let mut table: toml::Table = text.parse().map_err(|_| ConfigError::InvalidToml)?;
    if let Some(telemetry) = table.remove("telemetry") {
        assert_eq!(telemetry.get("enabled"), Some(&toml::Value::Boolean(true)));
    }
    table.try_into().map_err(|_| ConfigError::InvalidToml)
}

#[tokio::test]
async fn config_composition_in_isolated_environment() {
    const CHILD: &str = "OWLSPACE_TEST_CONFIG_COMPOSITION_CHILD";
    const COMPLETE: &str = "completed config composition assertions";
    if env::var_os(CHILD).is_some() {
        assert_config_composition().await;
        println!("{COMPLETE}");
        return;
    }

    let mut command = Command::new(env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "config_composition_in_isolated_environment",
            "--nocapture",
        ])
        .env_clear()
        .env(CHILD, "1")
        .env("OWLSPACE_CONFIG", "unused-environment-config.toml")
        .env("OWLSPACE_PWA_BASE_PATH", "/env")
        .env("OWLSPACE_DB_MAX_CONNECTIONS", "11")
        .env("OWLSPACE_DATABASE_URL", "synthetic-winner");
    let result = process::collect(command, Duration::from_secs(15), None)
        .await
        .unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success() && stdout.contains(COMPLETE),
        "{stdout}{stderr}"
    );
}

async fn assert_config_composition() {
    let no_args = ConfigArgs::parse_from(["test"]);
    assert_eq!(
        no_args.config_path().as_deref(),
        Some(Path::new("unused-environment-config.toml"))
    );
    assert!(matches!(
        ServerConfigFile::default().migration_database_url(),
        Err(ConfigError::Missing("OWLSPACE_MIGRATION_DATABASE_URL"))
    ));
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("composed.toml");
    let args = ConfigArgs::parse_from([
        "test",
        "--config",
        path.to_str().unwrap(),
        "--pwa-base-path",
        "/cli",
    ]);
    assert_eq!(args.config_path().as_deref(), Some(path.as_path()));

    let direct = tmp.path().join("canary-direct-file");
    let runtime = tmp.path().join("canary-missing-runtime-file");
    let core = format!(
        "pwa_base_path = '/toml'\n\
         database_url_file = {:?}\nmigration_database_url_file = {:?}\n\
         [server]\nmode = 'core'\ndb_max_connections = 8\n",
        runtime.to_str().unwrap(),
        direct.to_str().unwrap(),
    );
    fs::write(&path, format!("{core}[telemetry]\nenabled = true\n")).unwrap();
    let source = fs::read_to_string(args.config_path().unwrap()).unwrap();
    let file = split(&source).unwrap();
    let config = ServerConfig::from_file(&args, file).unwrap();
    assert_eq!(config.mode, ServerMode::Core);
    assert_eq!(config.db_max_connections, 11);
    assert_eq!(config.pwa_base_path, "/cli/");
    assert!(config.auth_local_password_enabled);
    assert!(matches!(
        config.database_url.as_ref(),
        Some(SecretSource::Inline(value)) if value.expose() == "synthetic-winner"
    ));
    assert!(matches!(
        config.migration_database_url.as_ref(),
        Some(SecretSource::File(path)) if path == &direct
    ));
    assert!(matches!(
        ServerConfig::load(&args),
        Err(ConfigError::InvalidToml)
    ));

    fs::write(&path, core).unwrap();
    let standalone = ServerConfig::load(&args).unwrap();
    assert_eq!(format!("{config:?}"), format!("{standalone:?}"));
    let migration = ServerConfig::load_migration_database_url(&args).unwrap();
    assert!(matches!(&migration, SecretSource::File(path) if path == &direct));

    // Migrate-only ignores serving-source conflicts, and resolving it opens only the
    // chosen migration file. An invalid DSN makes the assertion independent of PostgreSQL.
    let broken_serving = format!("database_url = 'canary-inline'\n{source}");
    let file = split(&broken_serving).unwrap();
    let migration = file.migration_database_url().unwrap();
    assert!(matches!(
        ServerConfig::from_file(&args, file),
        Err(ConfigError::ConflictingSources("OWLSPACE_DATABASE_URL"))
    ));
    let missing = migrations::apply(&migration).await.unwrap_err();
    assert!(matches!(
        missing,
        MigrationError::Config(ConfigError::SecretFile(
            "OWLSPACE_MIGRATION_DATABASE_URL",
            _
        ))
    ));
    fs::write(direct, "canary-invalid-dsn\n").unwrap();
    assert!(matches!(
        migrations::apply(&migration).await,
        Err(MigrationError::InvalidDatabaseUrl(
            "OWLSPACE_MIGRATION_DATABASE_URL"
        ))
    ));
    assert!(!format!("{config:?} {missing:?} {missing}").contains("canary"));
}

#[test]
fn composition_rejects_unknown_fields_and_redacts_parser_errors() {
    for text in [
        "canary_unknown = 'canary-value'",
        "[server]\ncanary_unknown = 'canary-value'",
        "database_url = ['canary-value']",
        "migration_database_url = 'canary-unclosed",
    ] {
        let Err(error) = split(text) else {
            panic!("invalid configuration accepted");
        };
        assert!(matches!(error, ConfigError::InvalidToml));
        assert!(!format!("{error:?} {error}").contains("canary"));
    }
}
