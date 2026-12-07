//! Core schema installation and read-only runtime verification.

use std::{collections::BTreeMap, time::Duration};

use clap::ValueEnum;
use serde::Deserialize;
use sqlx::{
    ConnectOptions, PgConnection, PgPool, Row,
    migrate::{MigrateError, Migrator},
    postgres::{PgConnectOptions, PgPoolOptions},
};
use thiserror::Error;

use crate::config::{ConfigError, SecretSource};

/// `SQLx` Core migrations compiled into the server. To apply them under the Core
/// advisory lock, use [`apply`] or hold [`CORE_MIGRATION_LOCK_KEY`] on your own direct connection.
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
    /// A required database setting was missing, empty, or unreadable.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// An invalid PostgreSQL URL was supplied.
    #[error("{0} must contain a valid PostgreSQL URL")]
    InvalidDatabaseUrl(&'static str),
    /// PostgreSQL was unreachable or denied the connection.
    #[error("could not connect to PostgreSQL using {0}")]
    Connection(&'static str),
    /// Core migration locking failed.
    #[error("could not acquire the Core migration advisory lock")]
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

pub(crate) async fn runtime_pool(options: PgConnectOptions) -> Result<PgPool, MigrationError> {
    PgPoolOptions::new()
        .max_connections(5)
        .acquire_timeout(DATABASE_TIMEOUT)
        .connect_with(options)
        .await
        .map_err(|_| MigrationError::Connection(RUNTIME_URL))
}

/// Apply embedded Core migrations under the exported lock on one direct PostgreSQL connection.
/// Dropping that dedicated connection releases the lock on failure or cancellation.
///
/// # Errors
/// Returns a redacted error if the direct connection, lock, or migration fails.
pub async fn apply(direct: &SecretSource) -> Result<(), MigrationError> {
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

    // SQLx’s direct entry point keeps this future Send without a pooled Acquire.
    CORE_MIGRATOR
        .run_direct(None, &mut connection, false)
        .await
        .map_err(|error| match error {
            MigrateError::VersionMismatch(version) => MigrationError::Checksum(version),
            MigrateError::VersionMissing(version) => MigrationError::UnexpectedVersion(version),
            MigrateError::Dirty(version) => MigrationError::Dirty(version),
            _ => MigrationError::Apply,
        })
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
    use std::{fs, path::Path};

    use time::{Date, Month, Time};

    use super::CORE_MIGRATOR;

    #[test]
    fn core_migrations_use_valid_forward_only_utc_timestamps() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        let mut versions = Vec::new();
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().expect("ASCII filename");
            assert!(entry.file_type().unwrap().is_file(), "not a file: {name}");
            if name == "README.md" {
                continue;
            }
            versions.push(migration_version(&name));
        }
        versions.sort_unstable();
        assert!(!versions.is_empty(), "Core must include its baseline");
        assert!(versions.windows(2).all(|pair| pair[0] < pair[1]));
        let embedded: Vec<_> = CORE_MIGRATOR
            .iter()
            .map(|migration| migration.version)
            .collect();
        assert_eq!(
            embedded, versions,
            "embedded migrations must match disk in strictly increasing order"
        );
    }

    fn migration_version(name: &str) -> i64 {
        let (stamp, description) = name
            .strip_suffix(".sql")
            .and_then(|stem| stem.split_once('_'))
            .unwrap_or_else(|| panic!("expected YYYYMMDDHHMMSS_<snake_case>.sql, got {name}"));
        assert!(
            stamp.len() == 14 && stamp.bytes().all(|byte| byte.is_ascii_digit()),
            "invalid timestamp in {name}"
        );
        assert!(
            description.starts_with(|c: char| c.is_ascii_lowercase())
                && description
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'),
            "invalid description in {name}"
        );
        let year = stamp[..4].parse().unwrap();
        assert!(year > 0, "invalid year in {name}");
        let month = Month::try_from(stamp[4..6].parse::<u8>().unwrap()).expect("valid UTC month");
        Date::from_calendar_date(year, month, stamp[6..8].parse().unwrap())
            .expect("valid UTC date");
        Time::from_hms(
            stamp[8..10].parse().unwrap(),
            stamp[10..12].parse().unwrap(),
            stamp[12..14].parse().unwrap(),
        )
        .expect("valid UTC time");
        stamp.parse().unwrap()
    }
}
