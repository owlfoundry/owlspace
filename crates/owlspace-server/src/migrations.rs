//! Core schema installation and read-only runtime verification.

use std::{collections::BTreeMap, time::Duration};

use clap::ValueEnum;
use serde::Deserialize;
use sqlx::{
    ConnectOptions, PgConnection, PgPool, Row, SqlSafeStr as _,
    migrate::{MigrateError, Migrator},
    postgres::{PgConnectOptions, PgPoolOptions},
};
use thiserror::Error;

use crate::config::{ConfigError, SecretSource};

/// `SQLx` Core migrations compiled into the server. To apply them under the Core
/// advisory lock, use [`apply`], [`apply_and_return_connection`], or hold
/// [`CORE_MIGRATION_LOCK_KEY`] on your own direct connection.
pub static CORE_MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Core's session-level PostgreSQL advisory lock key (ASCII `OWLSCORE`).
/// Wrapper extension migrations must use a different key, schema, and history table.
pub const CORE_MIGRATION_LOCK_KEY: i64 = i64::from_be_bytes(*b"OWLSCORE");

pub(crate) const DATABASE_TIMEOUT: Duration = Duration::from_secs(5);

/// Schema startup policy for Core and All modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MigrationMode {
    /// Apply known migrations on the direct connection, then verify over the runtime pool.
    Apply,
    /// Verify the existing schema over the runtime pool without running migrations.
    Verify,
}

/// Redacted Core migration and PostgreSQL startup failures.
#[derive(Debug, Error)]
pub enum MigrationError {
    /// The embedded PWA did not match its verified artifact.
    #[error("invalid embedded PWA: {0}")]
    Pwa(String),
    /// An embedded or downstream MCP registration is invalid.
    #[error("invalid MCP catalog: {0}")]
    McpCatalog(String),
    /// A deployment extension failed its build-time verification.
    #[error("Core extension startup failed: {0}")]
    Extension(&'static str),
    /// A required database setting was missing, empty, or unreadable.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// Human authentication could not initialize or complete its operator action.
    #[error(transparent)]
    Auth(#[from] crate::auth::AuthError),
    /// An invalid PostgreSQL URL was supplied.
    #[error("{0} must contain a valid PostgreSQL URL")]
    InvalidDatabaseUrl(&'static str),
    /// PostgreSQL was unreachable or denied the connection.
    #[error("could not connect to PostgreSQL using {0}")]
    Connection(&'static str),
    /// A Core migration advisory lock operation failed.
    #[error("Core migration advisory lock operation failed")]
    Lock,
    /// `SQLx` could not apply Core migrations.
    #[error("could not apply Core migrations")]
    Apply,
    /// PostgreSQL lacks the Core migration history table.
    #[error("Core migration history is absent; apply Core migrations first")]
    MissingHistory,
    /// The runtime role could not read the Core history table.
    #[error("could not read the Core migration history")]
    ReadHistory,
    /// A migration required by this build is absent.
    #[error("required Core migration {0} is missing; apply Core migrations first")]
    MissingVersion(i64),
    /// An applied migration differs from the embedded migration.
    #[error("Core migration {0} checksum does not match this build")]
    Checksum(i64),
    /// A migration is marked unsuccessful in the database.
    #[error("Core migration {0} is marked unsuccessful")]
    Dirty(i64),
    /// An unknown migration is not compatible with the current mode and version history.
    #[error("Core migration {0} is unexpected for this build")]
    UnexpectedVersion(i64),
}

const RUNTIME_URL: &str = "OWLSPACE_DATABASE_URL";
const DIRECT_URL: &str = "OWLSPACE_MIGRATION_DATABASE_URL";

fn database_options(
    source: Option<&SecretSource>,
    name: &'static str,
) -> Result<PgConnectOptions, MigrationError> {
    let value = source.ok_or(ConfigError::Missing(name))?.resolve(name)?;
    let url = value.expose();
    if !(url.starts_with("postgres://") || url.starts_with("postgresql://")) {
        return Err(MigrationError::InvalidDatabaseUrl(name));
    }
    // SQLx can log the values of unknown URL parameters while parsing the DSN.
    tracing::subscriber::with_default(tracing::subscriber::NoSubscriber::default(), || {
        url.parse::<PgConnectOptions>()
    })
    .map(ConnectOptions::disable_statement_logging)
    .map_err(|_| MigrationError::InvalidDatabaseUrl(name))
}

pub(crate) fn runtime_database_options(
    source: Option<&SecretSource>,
) -> Result<PgConnectOptions, MigrationError> {
    database_options(source, RUNTIME_URL)
}

pub(crate) async fn runtime_pool(
    options: PgConnectOptions,
    max_connections: u32,
) -> Result<PgPool, MigrationError> {
    if !(1..=32).contains(&max_connections) {
        return Err(ConfigError::DatabasePoolSize.into());
    }
    PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_slow_threshold(std::time::Duration::from_millis(250))
        .acquire_timeout(DATABASE_TIMEOUT)
        .connect_with(options)
        .await
        .map_err(|_| MigrationError::Connection(RUNTIME_URL))
}

/// Measure admission separately from SQL execution on Core request transactions.
pub(crate) async fn begin_measured(
    pool: &PgPool,
    isolation: &'static str,
) -> sqlx::Result<sqlx::Transaction<'static, sqlx::Postgres>> {
    let start = std::time::Instant::now();
    let connection = pool.acquire().await;
    tracing::trace!(
        db_pool_acquire_seconds = start.elapsed().as_secs_f64(),
        acquired = connection.is_ok(),
        "Core database pool acquisition"
    );
    sqlx::Transaction::begin(connection?, Some(isolation.into_sql_str())).await
}

/// Apply embedded Core migrations under the exported lock on one direct PostgreSQL connection.
/// The operator must provide a direct DSN, not a pooler endpoint. Dropping the
/// dedicated connection releases the lock on failure or cancellation.
///
/// # Errors
/// Returns a redacted error if the direct connection, lock, or migration fails.
pub async fn apply(direct: &SecretSource) -> Result<(), MigrationError> {
    apply_locked(direct).await.map(drop)
}

/// Apply Core migrations, then return the direct connection with the Core lock released.
///
/// An embedder can use this connection to run its own migrations under a distinct advisory
/// lock, schema, and migration history. The connection is dropped on error or cancellation.
///
/// # Errors
/// Returns a redacted error if connection, locking, migration, or lock release fails.
pub async fn apply_and_return_connection(
    direct: &SecretSource,
) -> Result<PgConnection, MigrationError> {
    let mut connection = apply_locked(direct).await?;
    let released: bool = sqlx::query_scalar("SELECT pg_advisory_unlock($1)")
        .bind(CORE_MIGRATION_LOCK_KEY)
        .fetch_one(&mut connection)
        .await
        .map_err(|_| MigrationError::Lock)?;
    if !released {
        return Err(MigrationError::Lock);
    }
    Ok(connection)
}

async fn apply_locked(direct: &SecretSource) -> Result<PgConnection, MigrationError> {
    let options = database_options(Some(direct), DIRECT_URL)?;
    let mut connection: PgConnection = tokio::time::timeout(DATABASE_TIMEOUT, options.connect())
        .await
        .map_err(|_| MigrationError::Connection(DIRECT_URL))?
        .map_err(|_| MigrationError::Connection(DIRECT_URL))?;
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(CORE_MIGRATION_LOCK_KEY)
        .execute(&mut connection)
        .await
        .map_err(|_| MigrationError::Lock)?;

    // SQLx takes its own advisory lock after the Core lock, preserving `sqlx migrate` compatibility.
    CORE_MIGRATOR
        .run_direct(None, &mut connection, false)
        .await
        .map_err(|error| match error {
            MigrateError::VersionMismatch(version) => MigrationError::Checksum(version),
            MigrateError::VersionMissing(version) => MigrationError::UnexpectedVersion(version),
            MigrateError::Dirty(version) => MigrationError::Dirty(version),
            _ => MigrationError::Apply,
        })?;
    Ok(connection)
}

/// Check Core migration history with a single read-only query through the runtime pool.
///
/// A rolling replacement may leave a successfully applied suffix of newer migrations.
/// Deployments must apply only backward-compatible schema changes while older replicas serve.
///
/// # Errors
/// Returns a redacted error for missing, unreadable, incomplete, or incompatible history.
pub async fn verify(pool: &PgPool) -> Result<(), MigrationError> {
    // Use the simple query protocol, so a transaction pooler cannot reassign
    // the server connection between preparing and executing this SELECT.
    let rows = sqlx::raw_sql(
        "SELECT version, success, encode(checksum, 'hex') AS checksum
         FROM _sqlx_migrations ORDER BY version",
    )
    .fetch_all(pool)
    .await
    .map_err(|error| {
        if error
            .as_database_error()
            .and_then(sqlx::error::DatabaseError::code)
            .as_deref()
            == Some("42P01")
        {
            MigrationError::MissingHistory
        } else {
            MigrationError::ReadHistory
        }
    })?;

    let expected: BTreeMap<_, _> = CORE_MIGRATOR
        .iter()
        .filter(|migration| !migration.migration_type.is_down_migration())
        .map(|migration| (migration.version, migration.checksum.as_ref()))
        .collect();
    let highest = expected.last_key_value().map_or(0, |(&version, _)| version);
    let mut remaining = expected;
    for row in rows {
        let version = row
            .try_get::<i64, _>("version")
            .map_err(|_| MigrationError::ReadHistory)?;
        let success = row
            .try_get::<bool, _>("success")
            .map_err(|_| MigrationError::ReadHistory)?;
        if !success {
            return Err(MigrationError::Dirty(version));
        }
        if let Some(expected_checksum) = remaining.remove(&version) {
            let checksum: &str = row
                .try_get("checksum")
                .map_err(|_| MigrationError::ReadHistory)?;
            if checksum != hex::encode(expected_checksum) {
                return Err(MigrationError::Checksum(version));
            }
        } else if version <= highest {
            return Err(MigrationError::UnexpectedVersion(version));
        }
    }
    if let Some((version, _)) = remaining.first_key_value() {
        return Err(MigrationError::MissingVersion(*version));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::CORE_MIGRATOR;

    #[test]
    fn embedded_versions_are_nonempty_and_strictly_increasing() {
        let versions: Vec<_> = CORE_MIGRATOR
            .iter()
            .map(|migration| migration.version)
            .collect();
        versions.first().expect("Core must include its baseline");
        assert!(versions.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
