//! Typed server settings and deferred secret sources.

use std::{
    env,
    ffi::OsString,
    fmt, fs,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    str::FromStr,
    time::Duration,
};

use clap::{ArgAction, Args, Parser, Subcommand, ValueEnum};
use owlspace_types::{CliInstall, CliInstallSource, TenancyMode};
use serde::Deserialize;
use thiserror::Error;

use crate::{
    MigrationMode, SchedulerMode, ServerMode,
    files::store::{DownloadOriginPolicy, ObjectStore, validate_download_origin},
};

pub(crate) const AUDIT_RETENTION_DAYS: std::ops::RangeInclusive<u32> = 1..=36_500;

const STORAGE_KEY: &str = "OWLSPACE_STORAGE_S3_ACCESS_KEY";
const STORAGE_SECRET: &str = "OWLSPACE_STORAGE_S3_SECRET_KEY";

/// Payload storage for Core. A standalone Gateway never opens this backend.
#[derive(Clone, Debug)]
pub enum PayloadStorage {
    Local(PathBuf),
    S3(S3Storage),
}

#[derive(Clone, Debug)]
pub struct S3Storage {
    pub endpoint: url::Url,
    pub bucket: String,
    pub region: String,
    pub access_key: SecretSource,
    pub secret_key: SecretSource,
}

impl PayloadStorage {
    fn load(env: &impl Fn(&str) -> Option<OsString>) -> Result<Option<Self>, ConfigError> {
        let local = env("OWLSPACE_STORAGE_LOCAL_DIR").map(PathBuf::from);
        let endpoint = parse_env(env, "OWLSPACE_STORAGE_S3_ENDPOINT", url::Url::parse)?;
        let bucket = env_text(env, "OWLSPACE_STORAGE_S3_BUCKET")?;
        let region = env_text(env, "OWLSPACE_STORAGE_S3_REGION")?;
        let access_key = secret_env(
            env,
            STORAGE_KEY,
            &[STORAGE_KEY],
            &["OWLSPACE_STORAGE_S3_ACCESS_KEY_FILE"],
        )?;
        let secret_key = secret_env(
            env,
            STORAGE_SECRET,
            &[STORAGE_SECRET],
            &["OWLSPACE_STORAGE_S3_SECRET_KEY_FILE"],
        )?;
        if endpoint.is_none()
            && bucket.is_none()
            && region.is_none()
            && access_key.is_none()
            && secret_key.is_none()
        {
            return Ok(local.map(Self::Local));
        }
        if local.is_some() {
            return Err(ConfigError::ConflictingSources(
                "OWLSPACE_STORAGE_LOCAL_DIR and OWLSPACE_STORAGE_S3_*",
            ));
        }
        let endpoint = endpoint.ok_or(ConfigError::Missing("OWLSPACE_STORAGE_S3_ENDPOINT"))?;
        if !matches!(endpoint.scheme(), "http" | "https")
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
        {
            return Err(ConfigError::InvalidEnv("OWLSPACE_STORAGE_S3_ENDPOINT"));
        }
        Ok(Some(Self::S3(S3Storage {
            endpoint,
            bucket: bucket.ok_or(ConfigError::Missing("OWLSPACE_STORAGE_S3_BUCKET"))?,
            region: region.unwrap_or_else(|| "us-east-1".to_owned()),
            access_key: access_key.ok_or(ConfigError::Missing(STORAGE_KEY))?,
            secret_key: secret_key.ok_or(ConfigError::Missing(STORAGE_SECRET))?,
        })))
    }

    fn validate(
        &self,
        public_origin: &str,
        policy: DownloadOriginPolicy,
    ) -> Result<(), ConfigError> {
        if let Self::S3(s3) = self {
            validate_download_origin(&s3.endpoint, public_origin, policy)
                .map_err(|_| ConfigError::UnsafeStorageDownloadOrigin)?;
        }
        Ok(())
    }

    pub(crate) async fn open(self, public_origin: &str) -> Result<ObjectStore, ConfigError> {
        self.validate(public_origin, DownloadOriginPolicy::Embedded)?;
        match self {
            Self::Local(root) => {
                tokio::fs::create_dir_all(&root)
                    .await
                    .map_err(|_| ConfigError::PayloadStorage)?;
                Ok(ObjectStore::Local(root))
            }
            Self::S3(s3) => ObjectStore::s3(
                s3.endpoint,
                s3.bucket,
                s3.region,
                s3.access_key.resolve(STORAGE_KEY)?.expose().to_owned(),
                s3.secret_key.resolve(STORAGE_SECRET)?.expose().to_owned(),
            )
            .map_err(|_| ConfigError::PayloadStorage),
        }
    }
}

pub(crate) const INTERNAL_SHARED_SECRET: &str = "OWLSPACE_INTERNAL_SHARED_SECRET";

/// Command-line configuration selection and explicit non-secret overrides.
#[derive(Parser)]
#[command(name = "owlspace-server", version, about = "OwlSpace server binary")]
pub struct ConfigArgs {
    /// TOML file to load (overrides `OWLSPACE_CONFIG`).
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// Apply Core migrations using the direct URL and exit without serving.
    #[arg(long)]
    pub migrate_only: bool,

    /// URL path prefix for the embedded PWA; defaults to `/`.
    #[arg(long)]
    pwa_base_path: Option<String>,

    #[command(flatten)]
    overrides: SettingsPatch,

    #[command(subcommand)]
    pub command: Option<ServerCommand>,
}

impl ConfigArgs {
    /// Select the configuration path from `--config`, then `OWLSPACE_CONFIG`.
    ///
    /// Returns `None` if neither is set. Does not read the file.
    #[must_use]
    pub fn config_path(&self) -> Option<PathBuf> {
        self.config_path_from(&|name| env::var_os(name))
    }

    fn config_path_from(&self, env: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
        self.config
            .clone()
            .or_else(|| env("OWLSPACE_CONFIG").map(PathBuf::from))
    }
}

/// Offline operator subcommands for the fixed Organization.
#[derive(Subcommand)]
pub enum ServerCommand {
    /// Manage the single-Organization deployment from its trusted server host.
    Admin {
        #[command(subcommand)]
        command: AdminCommand,
    },
}

/// Trusted administrative operations.
#[derive(Subcommand)]
pub enum AdminCommand {
    /// Grant owner to exactly one OwlAuth account and initialize the Organization if needed.
    GrantOwner(GrantOwnerArgs),
    /// Suspend an account and revoke its human credentials and live work.
    SuspendAccount(AccountIdArgs),
    /// Restore an eligible suspended account without restoring revoked credentials.
    RestoreAccount(AccountIdArgs),
    /// Revoke all Browser sessions without disturbing Machine or delegated access.
    RevokeSessions(AccountIdArgs),
}

/// Exact account selector for account access changes.
#[derive(Args)]
pub struct AccountIdArgs {
    /// The immutable account ID.
    #[arg(long)]
    pub account_id: uuid::Uuid,
}

/// Single selector for `admin grant-owner`.
#[derive(Args)]
#[group(required = true, multiple = false)]
pub struct GrantOwnerArgs {
    #[arg(long)]
    email: Option<String>,
    #[arg(long)]
    account_id: Option<uuid::Uuid>,
    #[arg(long)]
    sub: Option<uuid::Uuid>,
}

impl GrantOwnerArgs {
    /// Resolve the selector validated by the CLI argument group.
    /// # Panics
    /// Panics if an invalid instance bypassed argument parsing.
    #[must_use]
    pub fn into_selector(self) -> crate::auth::OwnerSelector {
        use crate::auth::OwnerSelector;
        match (self.email, self.account_id, self.sub) {
            (Some(email), None, None) => OwnerSelector::Email(email),
            (None, Some(id), None) => OwnerSelector::AccountId(id),
            (None, None, Some(sub)) => OwnerSelector::Subject(sub),
            _ => unreachable!("clap enforces exactly one owner selector"),
        }
    }
}

#[derive(Args, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsPatch {
    /// Server adapter mode.
    #[arg(long, value_enum)]
    mode: Option<ServerMode>,

    /// Scheduler timer ownership mode.
    #[arg(long, value_enum)]
    scheduler: Option<SchedulerMode>,

    /// Maximum Core database pool connections (default: 5; supported: 1–32).
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=32))]
    db_max_connections: Option<u32>,

    /// Maintenance period (default: 6h; use off to disable).
    #[arg(long)]
    maintenance_interval: Option<SchedulerInterval>,

    /// Optional duration cap for waiting on deadlines armed by another Core replica.
    #[arg(long)]
    scheduler_max_wait: Option<SchedulerInterval>,

    /// Maximum number of active event triggers per Workspace (unlimited if omitted).
    #[arg(long)]
    max_active_event_triggers: Option<u32>,

    /// Audit event retention in days (kept indefinitely if omitted).
    #[arg(long)]
    audit_retention_days: Option<u32>,

    /// TCP address to bind.
    #[arg(long)]
    bind: Option<SocketAddr>,

    /// Verify the Core schema or apply migrations before serving.
    #[arg(long, value_enum)]
    migration_mode: Option<MigrationMode>,

    /// Enable built-in email and password authentication.
    #[arg(long, action = ArgAction::Set)]
    auth_local_password_enabled: Option<bool>,

    /// Enable OwlAuth authentication.
    #[arg(long, action = ArgAction::Set)]
    auth_owlauth_enabled: Option<bool>,

    /// Enable public signup via built-in email and password.
    #[arg(long, action = ArgAction::Set)]
    auth_local_signup_enabled: Option<bool>,

    /// Renew the seven-day local password session on foreground activity.
    #[arg(long, action = ArgAction::Set)]
    auth_local_session_renewal_enabled: Option<bool>,
}

impl SettingsPatch {
    fn with_env(&self, env: &impl Fn(&str) -> Option<OsString>) -> Result<Self, ConfigError> {
        Ok(Self {
            mode: cli_or_env(self.mode, || {
                parse_env(env, "OWLSPACE_MODE", |s| ServerMode::from_str(s, false))
            })?,
            scheduler: cli_or_env(self.scheduler, || {
                parse_env(env, "OWLSPACE_SCHEDULER", |s| {
                    SchedulerMode::from_str(s, false)
                })
            })?,
            db_max_connections: cli_or_env(self.db_max_connections, || {
                parse_env(env, "OWLSPACE_DB_MAX_CONNECTIONS", str::parse::<u32>)
            })?,
            maintenance_interval: cli_or_env(self.maintenance_interval, || {
                parse_env(
                    env,
                    "OWLSPACE_MAINTENANCE_INTERVAL",
                    SchedulerInterval::from_str,
                )
            })?,
            scheduler_max_wait: cli_or_env(self.scheduler_max_wait, || {
                parse_env(
                    env,
                    "OWLSPACE_SCHEDULER_MAX_WAIT",
                    SchedulerInterval::from_str,
                )
            })?,
            max_active_event_triggers: cli_or_env(self.max_active_event_triggers, || {
                parse_env(env, "OWLSPACE_MAX_ACTIVE_EVENT_TRIGGERS", str::parse::<u32>)
            })?,
            audit_retention_days: cli_or_env(self.audit_retention_days, || {
                parse_env(env, "OWLSPACE_AUDIT_RETENTION_DAYS", str::parse::<u32>)
            })?,
            bind: cli_or_env(self.bind, || {
                parse_env(env, "OWLSPACE_BIND", SocketAddr::from_str)
            })?,
            migration_mode: cli_or_env(self.migration_mode, || {
                parse_env(env, "OWLSPACE_MIGRATION_MODE", |s| {
                    MigrationMode::from_str(s, false)
                })
            })?,
            auth_local_password_enabled: cli_or_env(self.auth_local_password_enabled, || {
                auth_env(env, "OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED")
            })?,
            auth_owlauth_enabled: cli_or_env(self.auth_owlauth_enabled, || {
                auth_env(env, "OWLSPACE_AUTH_OWLAUTH_ENABLED")
            })?,
            auth_local_signup_enabled: cli_or_env(self.auth_local_signup_enabled, || {
                auth_env(env, "OWLSPACE_AUTH_LOCAL_SIGNUP_ENABLED")
            })?,
            auth_local_session_renewal_enabled: cli_or_env(
                self.auth_local_session_renewal_enabled,
                || auth_env(env, "OWLSPACE_AUTH_LOCAL_SESSION_RENEWAL_ENABLED"),
            )?,
        })
    }
}

#[derive(Clone, Copy)]
struct SchedulerInterval(Option<Duration>);

impl FromStr for SchedulerInterval {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        const INVALID: &str = "expected a duration (e.g. 1h30m) or off";
        const OVERFLOW: &str = "duration is too large";
        const UNITS: [(&str, u64); 5] = [
            ("ms", 1),
            ("s", 1_000),
            ("m", 60_000),
            ("h", 3_600_000),
            ("d", 86_400_000),
        ];

        let mut rest = value.trim();
        if matches!(rest, "0" | "off" | "disabled") {
            return Ok(Self(None));
        }
        if rest.is_empty() {
            return Err(INVALID);
        }
        let mut total_ms = 0_u64;
        while !rest.is_empty() {
            let unit_start = rest.find(|ch: char| !ch.is_ascii_digit()).ok_or(INVALID)?;
            if unit_start == 0 {
                return Err(INVALID);
            }
            let (number, suffix) = rest.split_at(unit_start);
            let (tail, multiplier) = UNITS
                .iter()
                .find_map(|(unit, multiplier)| {
                    suffix.strip_prefix(unit).map(|tail| (tail, *multiplier))
                })
                .ok_or(INVALID)?;
            let amount = number.parse::<u64>().map_err(|_| OVERFLOW)?;
            let millis = amount.checked_mul(multiplier).ok_or(OVERFLOW)?;
            total_ms = total_ms.checked_add(millis).ok_or(OVERFLOW)?;
            rest = tail.trim_start();
        }
        Ok(Self(
            (total_ms != 0).then_some(Duration::from_millis(total_ms)),
        ))
    }
}

impl<'de> Deserialize<'de> for SchedulerInterval {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Value {
            Text(String),
            Integer(u64),
        }

        match Value::deserialize(input)? {
            Value::Text(text) => text.parse().map_err(serde::de::Error::custom),
            Value::Integer(0) => Ok(Self(None)),
            Value::Integer(_) => Err(serde::de::Error::custom(
                "expected a duration string or off",
            )),
        }
    }
}

fn cli_or_env<T>(
    value: Option<T>,
    read_env: impl FnOnce() -> Result<Option<T>, ConfigError>,
) -> Result<Option<T>, ConfigError> {
    if value.is_some() {
        Ok(value)
    } else {
        read_env()
    }
}

/// A credential value with redacted formatting. Use [`Self::expose`] only at its consumer.
#[derive(Clone, Deserialize)]
#[serde(transparent)]
pub struct SecretValue(String);

impl SecretValue {
    /// Wrap a credential for explicit use by its consumer.
    #[must_use]
    pub const fn new(value: String) -> Self {
        Self(value)
    }

    /// Access the credential. Never log or format the returned string.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl fmt::Display for SecretValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[REDACTED]")
    }
}

/// An inline credential or a path to a mounted credential file.
#[derive(Clone)]
pub enum SecretSource {
    /// Credential provided by the secret configuration layer.
    Inline(SecretValue),
    /// Read this file only when the operation needs the winning credential.
    File(PathBuf),
}

impl fmt::Debug for SecretSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl fmt::Display for SecretSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[REDACTED]")
    }
}

impl SecretSource {
    fn from_pair(
        name: &'static str,
        inline: Option<SecretValue>,
        file: Option<PathBuf>,
    ) -> Result<Option<Self>, ConfigError> {
        match (inline, file) {
            (Some(_), Some(_)) => Err(ConfigError::ConflictingSources(name)),
            (Some(value), None) => Ok(Some(Self::Inline(value))),
            (None, Some(path)) => Ok(Some(Self::File(path))),
            (None, None) => Ok(None),
        }
    }

    pub(crate) fn resolve(&self, name: &'static str) -> Result<SecretValue, ConfigError> {
        let value = match self {
            Self::Inline(value) => value.clone(),
            Self::File(path) => {
                let contents = fs::read_to_string(path)
                    .map_err(|error| ConfigError::SecretFile(name, error.kind()))?;
                let value = contents
                    .strip_suffix("\r\n")
                    .or_else(|| contents.strip_suffix('\n'))
                    .unwrap_or(&contents);
                SecretValue::new(value.to_owned())
            }
        };
        if value.expose().is_empty() {
            return Err(ConfigError::Empty(name));
        }
        Ok(value)
    }
}

/// Effective typed settings; secret files remain unopened until runtime composition.
#[allow(clippy::struct_excessive_bools)] // Independent deployment switches.
#[derive(Clone, Debug)]
pub struct ServerConfig {
    /// Optional deployment-wide Browser enrollment installer preset.
    pub cli_install: Option<CliInstall>,
    /// Browser Web Push application-server public key (unpadded base64url).
    pub web_push_vapid_public_key: Option<String>,
    /// Browser Web Push application-server private scalar.
    pub web_push_vapid_private_key: Option<SecretSource>,
    /// Browser Web Push VAPID contact URI.
    pub web_push_vapid_subject: Option<String>,
    /// Master key for outbound webhook signing secrets and domain-separated Connector credentials.
    pub webhook_encryption_key: Option<SecretSource>,
    /// Allow HTTP and local Connector endpoints for self-hosted deployments.
    pub connector_allow_private_http: bool,
    /// Server adapter mode.
    pub mode: ServerMode,
    /// Scheduler timer ownership mode.
    pub scheduler: SchedulerMode,
    /// Credential used for private scheduling and socket control.
    pub internal_shared_secret: Option<SecretSource>,
    /// Core origin used by the standalone Gateway.
    pub core_url: Option<String>,
    /// Trusted private Gateway origin used by standalone Core for callbacks.
    pub gateway_url: Option<String>,
    /// Separate listener for Gateway control routes (or All-mode job routes).
    pub gateway_internal_bind: Option<SocketAddr>,
    /// Maximum connections in each Core database pool.
    pub db_max_connections: u32,
    /// Period between maintenance sweeps; `None` disables the internal maintenance loop.
    pub maintenance_interval: Option<Duration>,
    /// Optional self-host cross-replica wait cap. `None` means no idle due-work polling.
    pub scheduler_max_wait: Option<Duration>,
    /// Optional active event-trigger cap per Workspace.
    pub max_active_event_triggers: Option<u32>,
    /// Audit events are kept indefinitely when no retention is configured.
    pub audit_retention_days: Option<u32>,
    /// TCP listener address.
    pub bind: SocketAddr,
    /// Startup migration behavior for Core and All modes.
    pub migration_mode: MigrationMode,
    /// Enable built-in email and password authentication.
    pub auth_local_password_enabled: bool,
    /// Enable OwlAuth authentication.
    pub auth_owlauth_enabled: bool,
    /// Enable public signup via local password authentication.
    pub auth_local_signup_enabled: bool,
    /// Renew the local password session's seven-day idle window on foreground activity.
    pub auth_local_session_renewal_enabled: bool,
    /// Canonical public origin, without a path. Forwarded request headers do not select it.
    pub public_origin: String,
    /// Mount path for first-run setup and human-facing links.
    pub pwa_base_path: String,
    /// Optional Core payload store. Use persistent storage for durable file bytes.
    pub storage: Option<PayloadStorage>,
    /// Optional first-boot local administrator login email.
    pub bootstrap_admin_email: Option<String>,
    /// Optional first-boot local administrator password authority.
    pub bootstrap_admin_password: Option<SecretSource>,
    /// OwlAuth endpoints, identity pins, and dedicated credentials.
    pub owlauth: OwlAuthConfig,
    /// PostgreSQL URL for the runtime pool.
    pub database_url: Option<SecretSource>,
    /// Direct PostgreSQL URL with migration privileges.
    pub migration_database_url: Option<SecretSource>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            mode: ServerMode::All,
            scheduler: SchedulerMode::Internal,
            cli_install: None,
            web_push_vapid_public_key: None,
            web_push_vapid_private_key: None,
            web_push_vapid_subject: None,
            webhook_encryption_key: None,
            connector_allow_private_http: true,
            internal_shared_secret: None,
            core_url: None,
            gateway_url: None,
            gateway_internal_bind: None,
            db_max_connections: 5,
            maintenance_interval: Some(Duration::from_hours(6)),
            scheduler_max_wait: Some(Duration::from_secs(60)),
            max_active_event_triggers: None,
            audit_retention_days: None,
            bind: SocketAddr::from((Ipv4Addr::LOCALHOST, 8080)),
            migration_mode: MigrationMode::Verify,
            auth_local_password_enabled: true,
            auth_owlauth_enabled: false,
            auth_local_signup_enabled: false,
            auth_local_session_renewal_enabled: false,
            public_origin: "http://localhost:8080".into(),
            pwa_base_path: "/".into(),
            storage: None,
            bootstrap_admin_email: None,
            bootstrap_admin_password: None,
            owlauth: OwlAuthConfig::default(),
            database_url: None,
            migration_database_url: None,
        }
    }
}

/// Exact OwlAuth deployment and Application bindings.
#[derive(Clone, Debug, Default)]
pub struct OwlAuthConfig {
    pub origin: Option<String>,
    pub avatar_allowed_hosts: Option<String>,
    pub project_public_id: Option<String>,
    pub project_id: Option<String>,
    pub app_id: Option<String>,
    pub application_id: Option<String>,
    pub publishable_key: Option<SecretSource>,
    pub server_key: Option<SecretSource>,
    pub encryption_key: Option<SecretSource>,
    pub webhook_secret: Option<SecretSource>,
    pub previous_webhook_secret: Option<SecretSource>,
}

/// The file layer of [`ServerConfig`], before applying environment or CLI overrides.
///
/// Deserialization is strict: unknown fields are errors. Use [`Self::default`] when no
/// file is selected. Embedders can remove their own sections before deserializing the
/// remaining settings, then call [`ServerConfig::from_file`] or
/// [`Self::migration_database_url`]. When reporting parser errors, replace them with
/// [`ConfigError::InvalidToml`] because parser diagnostics can include input values.
///
/// # Example
///
/// Read one TOML document and separate an application-owned `[telemetry]` section:
///
/// ```
/// use std::fs;
/// use owlspace_server::{ServerConfig, ServerConfigFile, config::{ConfigArgs, ConfigError}};
/// use serde::Deserialize;
///
/// #[derive(Deserialize)]
/// #[serde(deny_unknown_fields)]
/// struct Telemetry {
///     enabled: bool,
/// }
///
/// fn load(args: &ConfigArgs) -> Result<(ServerConfig, bool), ConfigError> {
///     let mut table = if let Some(path) = args.config_path() {
///         let text = fs::read_to_string(path).map_err(|err| ConfigError::ConfigFile(err.kind()))?;
///         text.parse::<toml::Table>().map_err(|_| ConfigError::InvalidToml)?
///     } else {
///         toml::Table::new()
///     };
///     let telemetry = table.remove("telemetry")
///         .map(toml::Value::try_into::<Telemetry>)
///         .transpose()
///         .map_err(|_| ConfigError::InvalidToml)?;
///     let file: ServerConfigFile = table.try_into().map_err(|_| ConfigError::InvalidToml)?;
///     Ok((ServerConfig::from_file(args, file)?, telemetry.is_some_and(|t| t.enabled)))
/// }
/// ```
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfigFile {
    public_origin: Option<String>,
    core_url: Option<String>,
    gateway_url: Option<String>,
    gateway_internal_bind: Option<SocketAddr>,
    pwa_base_path: Option<String>,
    server: SettingsPatch,
    internal_shared_secret: Option<SecretValue>,
    internal_shared_secret_file: Option<PathBuf>,
    database_url: Option<SecretValue>,
    database_url_file: Option<PathBuf>,
    migration_database_url: Option<SecretValue>,
    migration_database_url_file: Option<PathBuf>,
}

impl ServerConfigFile {
    fn load(
        args: &ConfigArgs,
        env: &impl Fn(&str) -> Option<OsString>,
    ) -> Result<Self, ConfigError> {
        let Some(path) = args.config_path_from(env) else {
            return Ok(Self::default());
        };
        let text =
            fs::read_to_string(path).map_err(|error| ConfigError::ConfigFile(error.kind()))?;
        toml::from_str(&text).map_err(|_| ConfigError::InvalidToml)
    }

    /// Select the direct PostgreSQL URL source for migration-only execution.
    ///
    /// Applies migration-specific environment overrides. Does not resolve any secret
    /// files or apply serving configuration.
    ///
    /// # Errors
    /// Returns a redacted error for a missing, invalid, or conflicting direct URL source.
    pub fn migration_database_url(&self) -> Result<SecretSource, ConfigError> {
        self.migration_database_url_from(&|name| env::var_os(name))?
            .ok_or(ConfigError::Missing("OWLSPACE_MIGRATION_DATABASE_URL"))
    }

    fn migration_database_url_from(
        &self,
        env: &impl Fn(&str) -> Option<OsString>,
    ) -> Result<Option<SecretSource>, ConfigError> {
        const NAME: &str = "OWLSPACE_MIGRATION_DATABASE_URL";
        Ok(secret_env(
            env,
            NAME,
            &[NAME],
            &["OWLSPACE_MIGRATION_DATABASE_URL_FILE"],
        )?
        .or(SecretSource::from_pair(
            NAME,
            self.migration_database_url.clone(),
            self.migration_database_url_file.clone(),
        )?))
    }
}

pub(crate) fn normalize_pwa_base_path(path: &str) -> Result<String, ConfigError> {
    if !path.starts_with('/')
        || path.contains("//")
        || path.split('/').any(|part| {
            matches!(part, "." | "..")
                || !part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        })
    {
        return Err(ConfigError::InvalidEnv("OWLSPACE_PWA_BASE_PATH"));
    }
    Ok(format!("{}/", path.trim_end_matches('/')))
}

/// Configuration failure with a fixed field label, never a user's input.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// The explicitly selected configuration file could not be read.
    #[error("could not read the selected TOML configuration ({0})")]
    ConfigFile(std::io::ErrorKind),
    /// The selected file is malformed or contains an unknown setting.
    #[error("invalid TOML configuration (check syntax and field names/types)")]
    InvalidToml,
    /// Audit retention is outside the supported range.
    #[error("audit_retention_days (OWLSPACE_AUDIT_RETENTION_DAYS) must be in 1..=36500")]
    AuditRetentionDays,
    /// The pool size is outside the supported deployment range.
    #[error("db_max_connections (OWLSPACE_DB_MAX_CONNECTIONS) must be in 1..=32")]
    DatabasePoolSize,
    /// An environment value has the wrong type.
    #[error("invalid environment setting {0}")]
    InvalidEnv(&'static str),
    /// More than one source for the same field was present in one layer.
    #[error("conflicting settings for {0} in the same configuration layer")]
    ConflictingSources(&'static str),
    /// A required setting was absent.
    #[error("{0} is required")]
    Missing(&'static str),
    /// An explicitly configured value was empty.
    #[error("{0} must not be empty")]
    Empty(&'static str),
    /// A selected secret file could not be read.
    #[error("could not read secret file for {0} ({1})")]
    SecretFile(&'static str, std::io::ErrorKind),
    /// The private job credential cannot be sent as a Bearer token.
    #[error("{0} must be a valid Bearer token")]
    InvalidBearerSecret(&'static str),
    /// Enabled providers are incompatible with the deployment tenancy.
    #[error("{0}")]
    Auth(&'static str),
    /// A combined Gateway/Core process owns its scheduler in-process.
    #[error("external scheduling requires --mode core; --mode all uses the internal scheduler")]
    ExternalSchedulerRequiresCore,
    /// Configured storage could not be initialized.
    #[error("could not initialize the configured payload store")]
    PayloadStorage,
    #[error(
        "S3 downloads require a hostname distinct from OWLSPACE_PUBLIC_ORIGIN; HTTPS deployments must use a non-loopback HTTPS endpoint"
    )]
    UnsafeStorageDownloadOrigin,
}

impl ServerConfig {
    pub(crate) fn vapid(&self) -> Result<Option<crate::notifications::vapid::Vapid>, ConfigError> {
        const PRIVATE: &str = "OWLSPACE_WEB_PUSH_VAPID_PRIVATE_KEY";
        let Some((public, private, subject)) = (match (
            self.web_push_vapid_public_key.as_deref(),
            self.web_push_vapid_private_key.as_ref(),
            self.web_push_vapid_subject.as_deref(),
        ) {
            (None, None, None) => None,
            (Some(public), Some(private), Some(subject)) => Some((public, private, subject)),
            _ => {
                return Err(ConfigError::Auth(
                    "VAPID public key, private key and subject must be set together",
                ));
            }
        }) else {
            return Ok(None);
        };
        let private = private.resolve(PRIVATE)?;
        crate::notifications::vapid::Vapid::new(public, private.expose(), subject)
            .map(Some)
            .map_err(|_| ConfigError::Auth("invalid VAPID P-256 key pair or contact URI"))
    }

    pub(crate) fn outbound_webhook_key(&self) -> Result<Option<[u8; 32]>, ConfigError> {
        const KEY: &str = "OWLSPACE_WEBHOOK_ENCRYPTION_KEY";
        self.webhook_encryption_key
            .as_ref()
            .map(|source| {
                let key = source.resolve(KEY)?;
                crate::notifications::vapid::decode(key.expose())
                    .map_err(|_| ConfigError::InvalidEnv(KEY))
            })
            .transpose()
    }

    /// Load defaults, explicitly selected TOML, environment, then CLI overrides.
    ///
    /// # Errors
    /// Returns a redacted error for unreadable or invalid configuration and same-layer conflicts.
    pub fn load(args: &ConfigArgs) -> Result<Self, ConfigError> {
        Self::load_from(args, |name| env::var_os(name))
    }

    fn load_from(
        args: &ConfigArgs,
        env: impl Fn(&str) -> Option<OsString>,
    ) -> Result<Self, ConfigError> {
        let file = ServerConfigFile::load(args, &env)?;
        Self::from_file_with_env(args, file, env)
    }

    /// Load runtime settings from an already parsed file layer.
    ///
    /// Applies defaults, the supplied file layer, the process environment, then CLI
    /// overrides, just like [`Self::load`]. Does not read the path selected by `args`
    /// or resolve secret files.
    ///
    /// # Errors
    /// Returns a redacted error for invalid settings or same-layer conflicts.
    pub fn from_file(args: &ConfigArgs, file: ServerConfigFile) -> Result<Self, ConfigError> {
        Self::from_file_with_env(args, file, |name| env::var_os(name))
    }

    fn from_file_with_env(
        args: &ConfigArgs,
        file: ServerConfigFile,
        env: impl Fn(&str) -> Option<OsString>,
    ) -> Result<Self, ConfigError> {
        let mut config = Self::default();
        config.overlay(&file.server);
        config.overlay(&args.overrides.with_env(&env)?);
        if !(1..=32).contains(&config.db_max_connections) {
            return Err(ConfigError::DatabasePoolSize);
        }
        config.migration_database_url = file.migration_database_url_from(&env)?;
        config.internal_shared_secret = secret_env(
            &env,
            INTERNAL_SHARED_SECRET,
            &[INTERNAL_SHARED_SECRET],
            &["OWLSPACE_INTERNAL_SHARED_SECRET_FILE"],
        )?
        .or(SecretSource::from_pair(
            INTERNAL_SHARED_SECRET,
            file.internal_shared_secret,
            file.internal_shared_secret_file,
        )?);
        config.database_url = secret_env(
            &env,
            "OWLSPACE_DATABASE_URL",
            &["OWLSPACE_DATABASE_URL"],
            &["OWLSPACE_DATABASE_URL_FILE"],
        )?
        .or(SecretSource::from_pair(
            "OWLSPACE_DATABASE_URL",
            file.database_url,
            file.database_url_file,
        )?);
        config.core_url = env_text(&env, "OWLSPACE_CORE_URL")?.or(file.core_url);
        config.gateway_url = env_text(&env, "OWLSPACE_GATEWAY_URL")?.or(file.gateway_url);
        config.gateway_internal_bind =
            parse_env(&env, "OWLSPACE_GATEWAY_INTERNAL_BIND", SocketAddr::from_str)?
                .or(file.gateway_internal_bind);
        config.validate_scheduler()?;
        config.validate_audit_retention()?;
        config.public_origin = env_text(&env, "OWLSPACE_PUBLIC_ORIGIN")?
            .or(file.public_origin)
            .unwrap_or(config.public_origin);
        config.pwa_base_path = normalize_pwa_base_path(&match &args.pwa_base_path {
            Some(path) => path.clone(),
            None => env_text(&env, "OWLSPACE_PWA_BASE_PATH")?
                .or(file.pwa_base_path)
                .unwrap_or(config.pwa_base_path),
        })?;
        config.cli_install = cli_install(&env)?;
        if config.mode != ServerMode::Gateway {
            config.storage = PayloadStorage::load(&env)?;
            if let Some(storage) = &config.storage {
                storage.validate(&config.public_origin, DownloadOriginPolicy::Deployment)?;
            }
            config.load_outbound(&env)?;
        }
        if config.mode != ServerMode::Gateway && config.auth_local_password_enabled {
            config.bootstrap_admin_email = env_text(&env, "OWLSPACE_BOOTSTRAP_ADMIN_EMAIL")?;
            config.bootstrap_admin_password = secret_env(
                &env,
                "OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD",
                &["OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD"],
                &["OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD_FILE"],
            )?;
        }
        if config.mode != ServerMode::Gateway && config.auth_owlauth_enabled {
            let base_secret = |name, file| secret_env(&env, name, &[name], &[file]);
            config.owlauth = OwlAuthConfig {
                origin: env_text(&env, "OWLSPACE_OWLAUTH_ORIGIN")?,
                avatar_allowed_hosts: env_text(&env, "OWLSPACE_AVATAR_ALLOWED_HOSTS")?,
                project_public_id: env_text(&env, "OWLSPACE_OWLAUTH_PROJECT_PUBLIC_ID")?,
                project_id: env_text(&env, "OWLSPACE_OWLAUTH_PROJECT_ID")?,
                app_id: env_text(&env, "OWLSPACE_OWLAUTH_APP_ID")?,
                application_id: env_text(&env, "OWLSPACE_OWLAUTH_APPLICATION_ID")?,
                publishable_key: base_secret(
                    "OWLSPACE_OWLAUTH_PUBLISHABLE_KEY",
                    "OWLSPACE_OWLAUTH_PUBLISHABLE_KEY_FILE",
                )?,
                server_key: base_secret(
                    "OWLSPACE_OWLAUTH_SERVER_KEY",
                    "OWLSPACE_OWLAUTH_SERVER_KEY_FILE",
                )?,
                encryption_key: base_secret(
                    "OWLSPACE_OWLAUTH_ENCRYPTION_KEY",
                    "OWLSPACE_OWLAUTH_ENCRYPTION_KEY_FILE",
                )?,
                webhook_secret: base_secret(
                    "OWLSPACE_OWLAUTH_WEBHOOK_SECRET",
                    "OWLSPACE_OWLAUTH_WEBHOOK_SECRET_FILE",
                )?,
                previous_webhook_secret: base_secret(
                    "OWLSPACE_OWLAUTH_PREVIOUS_WEBHOOK_SECRET",
                    "OWLSPACE_OWLAUTH_PREVIOUS_WEBHOOK_SECRET_FILE",
                )?,
            };
        }
        Ok(config)
    }

    fn load_outbound(
        &mut self,
        env: &impl Fn(&str) -> Option<OsString>,
    ) -> Result<(), ConfigError> {
        self.connector_allow_private_http =
            parse_env(env, "OWLSPACE_CONNECTOR_ALLOW_PRIVATE_HTTP", bool::from_str)?
                .unwrap_or(self.connector_allow_private_http);
        self.web_push_vapid_public_key = env_text(env, "OWLSPACE_WEB_PUSH_VAPID_PUBLIC_KEY")?;
        self.web_push_vapid_private_key = secret_env(
            env,
            "OWLSPACE_WEB_PUSH_VAPID_PRIVATE_KEY",
            &["OWLSPACE_WEB_PUSH_VAPID_PRIVATE_KEY"],
            &["OWLSPACE_WEB_PUSH_VAPID_PRIVATE_KEY_FILE"],
        )?;
        self.web_push_vapid_subject = env_text(env, "OWLSPACE_WEB_PUSH_VAPID_SUBJECT")?;
        self.webhook_encryption_key = secret_env(
            env,
            "OWLSPACE_WEBHOOK_ENCRYPTION_KEY",
            &["OWLSPACE_WEBHOOK_ENCRYPTION_KEY"],
            &["OWLSPACE_WEBHOOK_ENCRYPTION_KEY_FILE"],
        )?;
        Ok(())
    }

    /// Load only the direct PostgreSQL source for `--migrate-only`, not serving settings.
    ///
    /// # Errors
    /// Returns a redacted error for invalid TOML or a missing or conflicting direct URL.
    pub fn load_migration_database_url(args: &ConfigArgs) -> Result<SecretSource, ConfigError> {
        ServerConfigFile::load(args, &|name| env::var_os(name))?.migration_database_url()
    }

    fn overlay(&mut self, layer: &SettingsPatch) {
        self.mode = layer.mode.unwrap_or(self.mode);
        self.scheduler = layer.scheduler.unwrap_or(self.scheduler);
        self.db_max_connections = layer.db_max_connections.unwrap_or(self.db_max_connections);
        if let Some(interval) = layer.maintenance_interval {
            self.maintenance_interval = interval.0;
        }
        if let Some(max_wait) = layer.scheduler_max_wait {
            self.scheduler_max_wait = max_wait.0;
        }
        self.max_active_event_triggers = layer
            .max_active_event_triggers
            .or(self.max_active_event_triggers);
        self.audit_retention_days = layer.audit_retention_days.or(self.audit_retention_days);
        self.bind = layer.bind.unwrap_or(self.bind);
        self.migration_mode = layer.migration_mode.unwrap_or(self.migration_mode);
        self.auth_local_password_enabled = layer
            .auth_local_password_enabled
            .unwrap_or(self.auth_local_password_enabled);
        self.auth_owlauth_enabled = layer
            .auth_owlauth_enabled
            .unwrap_or(self.auth_owlauth_enabled);
        self.auth_local_signup_enabled = layer
            .auth_local_signup_enabled
            .unwrap_or(self.auth_local_signup_enabled);
        self.auth_local_session_renewal_enabled = layer
            .auth_local_session_renewal_enabled
            .unwrap_or(self.auth_local_session_renewal_enabled);
    }

    pub(crate) fn validate_audit_retention(&self) -> Result<(), ConfigError> {
        if self
            .audit_retention_days
            .is_some_and(|days| !AUDIT_RETENTION_DAYS.contains(&days))
        {
            return Err(ConfigError::AuditRetentionDays);
        }
        Ok(())
    }

    pub(crate) fn validate_scheduler(&self) -> Result<(), ConfigError> {
        if self.scheduler == SchedulerMode::External {
            match self.mode {
                ServerMode::All => return Err(ConfigError::ExternalSchedulerRequiresCore),
                ServerMode::Core if self.internal_shared_secret.is_none() => {
                    return Err(ConfigError::Missing(INTERNAL_SHARED_SECRET));
                }
                ServerMode::Core | ServerMode::Gateway => (),
            }
        }
        Ok(())
    }

    pub(crate) fn validate_auth(&self, tenancy_mode: TenancyMode) -> Result<(), ConfigError> {
        if !self.auth_local_password_enabled && !self.auth_owlauth_enabled {
            return Err(ConfigError::Auth(
                "at least one human authentication provider must be enabled",
            ));
        }
        if tenancy_mode == TenancyMode::MultiOrganization && self.auth_local_password_enabled {
            return Err(ConfigError::Auth(
                "multi-organization deployments require OwlAuth and cannot enable local passwords",
            ));
        }
        if self.auth_local_signup_enabled && !self.auth_local_password_enabled {
            return Err(ConfigError::Auth(
                "local signup requires local password authentication",
            ));
        }
        if self.auth_local_session_renewal_enabled && !self.auth_local_password_enabled {
            return Err(ConfigError::Auth(
                "local session renewal requires local password authentication",
            ));
        }
        Ok(())
    }
}

fn cli_install(env: &impl Fn(&str) -> Option<OsString>) -> Result<Option<CliInstall>, ConfigError> {
    let base_url = parse_env(env, "OWLSPACE_CLI_INSTALL_BASE_URL", cli_install_base_url)?;
    let auto_upgrade = auth_env(env, "OWLSPACE_CLI_AUTO_UPGRADE")?.unwrap_or(false);
    Ok((base_url.is_some() || auto_upgrade).then(|| CliInstall {
        source: if base_url.is_some() {
            CliInstallSource::Mirror
        } else {
            CliInstallSource::Github
        },
        base_url,
        auto_upgrade,
    }))
}

fn cli_install_base_url(value: &str) -> Result<String, ()> {
    let host = value.strip_prefix("https://").ok_or(())?;
    if host.starts_with('/')
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
        || value.contains(['\\', '@'])
    {
        return Err(());
    }
    let url = url::Url::parse(value).map_err(|_| ())?;
    if url.host().is_none()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(());
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

fn env_text(
    env: &impl Fn(&str) -> Option<OsString>,
    name: &'static str,
) -> Result<Option<String>, ConfigError> {
    env(name)
        .map(|value| {
            value
                .into_string()
                .map_err(|_| ConfigError::InvalidEnv(name))
        })
        .transpose()
}

fn parse_env<T, E>(
    env: &impl Fn(&str) -> Option<OsString>,
    name: &'static str,
    parse: impl Fn(&str) -> Result<T, E>,
) -> Result<Option<T>, ConfigError> {
    env_text(env, name)?
        .map(|value| parse(&value).map_err(|_| ConfigError::InvalidEnv(name)))
        .transpose()
}

fn auth_env(
    env: &impl Fn(&str) -> Option<OsString>,
    name: &'static str,
) -> Result<Option<bool>, ConfigError> {
    let parse = |value: &str| match value {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(()),
    };
    parse_env(env, name, parse)
}

fn secret_env(
    env: &impl Fn(&str) -> Option<OsString>,
    name: &'static str,
    value_names: &[&'static str],
    file_names: &[&'static str],
) -> Result<Option<SecretSource>, ConfigError> {
    let mut present = value_names
        .iter()
        .chain(file_names)
        .filter(|key| env(key).is_some());
    let Some(key) = present.next() else {
        return Ok(None);
    };
    if present.next().is_some() {
        return Err(ConfigError::ConflictingSources(name));
    }
    if file_names.contains(key) {
        Ok(env(key).map(|path| SecretSource::File(path.into())))
    } else {
        Ok(env_text(env, key)?.map(|value| SecretSource::Inline(SecretValue::new(value))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MigrationMode::Verify;

    fn parse(args: &[&str]) -> ConfigArgs {
        ConfigArgs::try_parse_from(std::iter::once("owlspace-server").chain(args.iter().copied()))
            .expect("valid test arguments")
    }

    fn load(args: &[&str], vars: &[(&str, &str)]) -> Result<ServerConfig, ConfigError> {
        ServerConfig::load_from(&parse(args), |name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).into())
        })
    }

    #[test]
    fn s3_download_host_is_isolated_from_application_session_cookies() {
        let config = |app, endpoint| {
            load(
                &[],
                &[
                    ("OWLSPACE_PUBLIC_ORIGIN", app),
                    ("OWLSPACE_STORAGE_S3_ENDPOINT", endpoint),
                    ("OWLSPACE_STORAGE_S3_BUCKET", "files"),
                    (STORAGE_KEY, "test-key"),
                    (STORAGE_SECRET, "test-secret"),
                ],
            )
        };
        let app = "https://app.example.test";
        for endpoint in [
            "http://downloads.example.test",
            "https://app.example.test:9999/files",
            "https://APP.example.test./files",
            "http://127.0.0.1:9000",
            "https://127.0.0.1:9000",
            "https://[::ffff:127.0.0.1]:9000",
            "https://LOCALHOST.:9000",
            "https://mock.localhost:9000",
        ] {
            assert!(
                matches!(
                    config(app, endpoint),
                    Err(ConfigError::UnsafeStorageDownloadOrigin)
                ),
                "{endpoint}"
            );
        }
        assert!(config(app, "https://downloads.example.test").is_ok());
        assert!(config("http://localhost:8080", "http://127.0.0.1:9000").is_ok());
        assert!(config("http://127.0.0.1:8080", "http://s3:7070").is_ok());
        assert!(matches!(
            config("http://127.0.0.1:8080", "http://127.0.0.1:9000"),
            Err(ConfigError::UnsafeStorageDownloadOrigin)
        ));
    }

    #[test]
    fn cli_install_policy_is_opt_in_and_validates_the_mirror_at_startup() {
        const MIRROR: &str = "OWLSPACE_CLI_INSTALL_BASE_URL";
        const AUTO: &str = "OWLSPACE_CLI_AUTO_UPGRADE";
        assert_eq!(load(&[], &[]).unwrap().cli_install, None);
        assert_eq!(load(&[], &[(AUTO, "false")]).unwrap().cli_install, None);
        assert_eq!(
            load(&[], &[(AUTO, "true")]).unwrap().cli_install,
            Some(CliInstall {
                source: CliInstallSource::Github,
                base_url: None,
                auto_upgrade: true,
            })
        );
        for auto in ["true", "false"] {
            assert_eq!(
                load(
                    &[],
                    &[
                        (MIRROR, "https://updates.example.test:8443/cli/"),
                        (AUTO, auto)
                    ]
                )
                .unwrap()
                .cli_install,
                Some(CliInstall {
                    source: CliInstallSource::Mirror,
                    base_url: Some("https://updates.example.test:8443/cli".into()),
                    auto_upgrade: auto == "true",
                })
            );
        }
        for invalid in [
            "",
            "https:example.test",
            "https:///example.test",
            "http://localhost",
            "https://user@example.test",
            "https://example.test/?",
            "https://example.test/#",
            "https://exa\tmple.test",
            "https://example.test\\other",
        ] {
            assert!(
                matches!(
                    load(&[], &[(MIRROR, invalid)]),
                    Err(ConfigError::InvalidEnv(MIRROR))
                ),
                "{invalid:?}"
            );
        }
        assert!(matches!(
            load(&[], &[(AUTO, "yes")]),
            Err(ConfigError::InvalidEnv(AUTO))
        ));
    }

    #[test]
    fn layers_preserve_defaults_and_explicit_false() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("owlspace.toml");
        fs::write(&file, "internal_shared_secret = 'test-secret'\n[server]\nmode = 'core'\nscheduler = 'external'\nauth_local_password_enabled = true\nauth_owlauth_enabled = true\nauth_local_signup_enabled = true").unwrap();
        let path = file.to_str().unwrap();

        let defaults = load(&[], &[]).unwrap();
        assert_eq!(defaults.mode, ServerMode::All);
        assert_eq!(defaults.migration_mode, Verify);
        assert!(!defaults.auth_local_signup_enabled);

        let toml = load(&[], &[("OWLSPACE_CONFIG", path)]).unwrap();
        assert_eq!(toml.mode, ServerMode::Core);
        assert!(toml.auth_local_signup_enabled);

        let config = load(
            &[
                "--config",
                path,
                "--mode",
                "all",
                "--scheduler",
                "internal",
                "--auth-local-password-enabled=false",
            ],
            &[
                ("OWLSPACE_CONFIG", "/missing/config.toml"),
                ("OWLSPACE_MODE", "gateway"),
                ("OWLSPACE_AUTH_LOCAL_SIGNUP_ENABLED", "false"),
            ],
        )
        .unwrap();
        assert_eq!(config.mode, ServerMode::All);
        assert_eq!(config.scheduler, SchedulerMode::Internal);
        assert_eq!(config.bind, defaults.bind);
        assert!(!config.auth_local_password_enabled);
        assert!(config.auth_owlauth_enabled);
        assert!(!config.auth_local_signup_enabled);
    }

    #[test]
    fn local_session_renewal_is_an_explicit_layered_opt_in() {
        const KEY: &str = "OWLSPACE_AUTH_LOCAL_SESSION_RENEWAL_ENABLED";
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("owlspace.toml");
        fs::write(
            &file,
            "[server]\nauth_local_session_renewal_enabled = true\n",
        )
        .unwrap();
        let path = file.to_str().unwrap();
        assert!(!load(&[], &[]).unwrap().auth_local_session_renewal_enabled);
        assert!(
            load(&["--config", path], &[])
                .unwrap()
                .auth_local_session_renewal_enabled
        );
        assert!(
            !load(&["--config", path], &[(KEY, "0")])
                .unwrap()
                .auth_local_session_renewal_enabled
        );
        assert!(
            load(
                &[
                    "--config",
                    path,
                    "--auth-local-session-renewal-enabled=true"
                ],
                &[(KEY, "false")]
            )
            .unwrap()
            .auth_local_session_renewal_enabled
        );
    }

    #[test]
    fn scheduler_intervals_parse_units_compounds_and_zero() {
        for (input, duration) in [
            ("500ms", Duration::from_millis(500)),
            ("30s", Duration::from_secs(30)),
            ("30m", Duration::from_mins(30)),
            ("6h", Duration::from_hours(6)),
            ("1d", Duration::from_hours(24)),
            ("1h30m", Duration::from_mins(90)),
            (" 1s 500ms ", Duration::from_millis(1_500)),
            ("18446744073709551615ms", Duration::from_millis(u64::MAX)),
        ] {
            assert_eq!(
                input.parse::<SchedulerInterval>().unwrap().0,
                Some(duration)
            );
        }
        for input in ["0", "off", "disabled", "0s", "0h0ms"] {
            assert_eq!(input.parse::<SchedulerInterval>().unwrap().0, None);
        }
    }

    #[test]
    fn scheduler_intervals_reject_invalid_syntax_and_overflow() {
        for input in [
            "", " ", "30", "-1s", "+1s", "1.5h", "1w", "1h30", "30msjunk", "1h-30m",
        ] {
            assert!(input.parse::<SchedulerInterval>().is_err(), "{input:?}");
        }
        for input in [
            "18446744073709551616ms",    // number overflow
            "18446744073709552s",        // unit conversion overflow
            "18446744073709551615ms1ms", // sum overflow
        ] {
            assert_eq!(
                input.parse::<SchedulerInterval>().err(),
                Some("duration is too large")
            );
        }
    }

    #[test]
    fn audit_retention_is_optional_positive_and_follows_config_precedence() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), "[server]\naudit_retention_days = 7").unwrap();
        let path = file.path().to_str().unwrap();
        let env = [("OWLSPACE_AUDIT_RETENTION_DAYS", "30")];
        assert_eq!(load(&[], &[]).unwrap().audit_retention_days, None);
        assert_eq!(
            load(&["--config", path], &[]).unwrap().audit_retention_days,
            Some(7)
        );
        assert_eq!(
            load(&["--config", path], &env)
                .unwrap()
                .audit_retention_days,
            Some(30)
        );
        assert_eq!(
            load(&["--config", path, "--audit-retention-days", "1"], &env)
                .unwrap()
                .audit_retention_days,
            Some(1)
        );
        for invalid in ["0", "36501", "4294967295"] {
            assert!(matches!(
                load(&["--audit-retention-days", invalid], &[]),
                Err(ConfigError::AuditRetentionDays)
            ));
        }
        assert_eq!(
            load(&["--audit-retention-days", "36500"], &[])
                .unwrap()
                .audit_retention_days,
            Some(36_500)
        );
    }

    #[test]
    fn active_event_trigger_cap_follows_config_precedence() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), "[server]\nmax_active_event_triggers = 2").unwrap();
        let path = file.path().to_str().unwrap();
        let env = [("OWLSPACE_MAX_ACTIVE_EVENT_TRIGGERS", "3")];
        assert_eq!(load(&[], &[]).unwrap().max_active_event_triggers, None);
        assert_eq!(
            load(&["--config", path], &[])
                .unwrap()
                .max_active_event_triggers,
            Some(2)
        );
        assert_eq!(
            load(&["--config", path], &env)
                .unwrap()
                .max_active_event_triggers,
            Some(3)
        );
        assert_eq!(
            load(
                &["--config", path, "--max-active-event-triggers", "0"],
                &env
            )
            .unwrap()
            .max_active_event_triggers,
            Some(0)
        );
        assert!(load(&[], &[("OWLSPACE_MAX_ACTIVE_EVENT_TRIGGERS", "-1")]).is_err());
    }

    #[test]
    fn pwa_base_path_follows_precedence_and_rejects_ambiguous_paths() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), "pwa_base_path = '/from-toml'").unwrap();
        let path = file.path().to_str().unwrap();
        let env = [("OWLSPACE_PWA_BASE_PATH", "/from-env")];
        assert_eq!(load(&[], &[]).unwrap().pwa_base_path, "/");
        assert_eq!(
            load(&["--config", path], &[]).unwrap().pwa_base_path,
            "/from-toml/"
        );
        assert_eq!(
            load(&["--config", path], &env).unwrap().pwa_base_path,
            "/from-env/"
        );
        assert_eq!(
            load(&["--config", path, "--pwa-base-path", "/app/"], &env)
                .unwrap()
                .pwa_base_path,
            "/app/"
        );
        for invalid in [
            "",
            "app",
            "//app",
            "/app//",
            "/app//beta",
            "/app/../beta",
            "/./",
            "/app?query",
            "/app#hash",
            "/app/%2f",
            "/app\\x",
        ] {
            assert!(
                load(&["--pwa-base-path", invalid], &[]).is_err(),
                "{invalid:?}"
            );
        }
    }

    #[test]
    fn core_database_pool_bounds_and_config_precedence() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), "[server]\ndb_max_connections = 12").unwrap();
        let path = file.path().to_str().unwrap();
        let env = [("OWLSPACE_DB_MAX_CONNECTIONS", "16")];
        assert_eq!(load(&[], &[]).unwrap().db_max_connections, 5);
        assert_eq!(
            load(&["--config", path], &[]).unwrap().db_max_connections,
            12
        );
        assert_eq!(
            load(&["--config", path], &env).unwrap().db_max_connections,
            16
        );
        for size in ["1", "32"] {
            assert_eq!(
                load(&["--db-max-connections", size], &env)
                    .unwrap()
                    .db_max_connections,
                size.parse::<u32>().unwrap()
            );
        }
        for size in ["0", "33"] {
            assert!(
                ConfigArgs::try_parse_from(["owlspace-server", "--db-max-connections", size])
                    .is_err()
            );
            assert!(load(&[], &[("OWLSPACE_DB_MAX_CONNECTIONS", size)]).is_err());
        }
    }

    #[test]
    fn scheduler_settings_follow_precedence_and_support_explicit_disable() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(
            file.path(),
            "[server]\nmaintenance_interval = '30m'\nscheduler_max_wait = '10s'",
        )
        .unwrap();
        let path = file.path().to_str().unwrap();
        let defaults = load(&[], &[]).unwrap();
        assert_eq!(defaults.maintenance_interval, Some(Duration::from_hours(6)));
        assert_eq!(defaults.scheduler_max_wait, Some(Duration::from_secs(60)));
        let toml = load(&["--config", path], &[]).unwrap();
        assert_eq!(toml.maintenance_interval, Some(Duration::from_mins(30)));
        assert_eq!(toml.scheduler_max_wait, Some(Duration::from_secs(10)));
        let env = [
            ("OWLSPACE_MAINTENANCE_INTERVAL", "disabled"),
            ("OWLSPACE_SCHEDULER_MAX_WAIT", "20s"),
        ];
        let config = load(&["--config", path], &env).unwrap();
        assert_eq!(config.maintenance_interval, None);
        assert_eq!(config.scheduler_max_wait, Some(Duration::from_secs(20)));
        let config = load(
            &[
                "--config",
                path,
                "--maintenance-interval",
                "6h",
                "--scheduler-max-wait",
                "off",
            ],
            &env,
        )
        .unwrap();
        assert_eq!(config.maintenance_interval, defaults.maintenance_interval);
        assert_eq!(config.scheduler_max_wait, None);
        fs::write(file.path(), "[server]\nmaintenance_interval = 0").unwrap();
        assert_eq!(
            load(&["--config", path], &[]).unwrap().maintenance_interval,
            None
        );
        assert!(matches!(
            load(&[], &[("OWLSPACE_MAINTENANCE_INTERVAL", "soon")]),
            Err(ConfigError::InvalidEnv("OWLSPACE_MAINTENANCE_INTERVAL"))
        ));
    }

    #[test]
    fn all_rejects_external_scheduling_even_with_a_private_bind() {
        assert!(matches!(
            load(
                &["--mode", "all", "--scheduler", "external"],
                &[
                    (INTERNAL_SHARED_SECRET, "test-canary"),
                    ("OWLSPACE_GATEWAY_INTERNAL_BIND", "127.0.0.1:8082"),
                ]
            ),
            Err(ConfigError::ExternalSchedulerRequiresCore)
        ));
    }

    #[test]
    fn internal_secret_uses_the_winning_layer_without_resolving_losing_files() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let secret_file = tempfile::NamedTempFile::new().unwrap();
        fs::write(secret_file.path(), "test-canary\r\n").unwrap();
        let path = file.path().to_str().unwrap();
        let file_path = secret_file.path().to_str().unwrap();
        fs::write(file.path(), "internal_shared_secret_file = '/never-opened'").unwrap();
        let args = [
            "--config",
            path,
            "--mode",
            "core",
            "--scheduler",
            "external",
        ];
        let config = load(
            &args,
            &[("OWLSPACE_INTERNAL_SHARED_SECRET_FILE", file_path)],
        )
        .unwrap();
        assert!(!format!("{config:?}").contains(file_path));
        assert_eq!(
            config
                .internal_shared_secret
                .unwrap()
                .resolve(INTERNAL_SHARED_SECRET)
                .unwrap()
                .expose(),
            "test-canary"
        );
        let config = load(&args, &[(INTERNAL_SHARED_SECRET, "test-canary")]).unwrap();
        assert!(!format!("{config:?}").contains("test-canary"));
        assert!(matches!(
            load(
                &args,
                &[
                    (INTERNAL_SHARED_SECRET, "x"),
                    ("OWLSPACE_INTERNAL_SHARED_SECRET_FILE", file_path)
                ]
            ),
            Err(ConfigError::ConflictingSources(INTERNAL_SHARED_SECRET))
        ));
        fs::write(
            file.path(),
            "internal_shared_secret = 'a'\ninternal_shared_secret_file = 'b'",
        )
        .unwrap();
        assert!(matches!(
            load(&args, &[(INTERNAL_SHARED_SECRET, "x")]),
            Err(ConfigError::ConflictingSources(INTERNAL_SHARED_SECRET))
        ));
    }

    #[test]
    fn cli_overrides_skip_invalid_environment_values() {
        let vars = [
            ("OWLSPACE_MODE", "typo"),
            ("OWLSPACE_AUTH_LOCAL_SIGNUP_ENABLED", "typo"),
        ];
        let cli = ["--mode", "gateway", "--auth-local-signup-enabled=false"];
        let config = load(&cli, &vars).unwrap();
        assert_eq!(config.mode, ServerMode::Gateway);
        assert!(!config.auth_local_signup_enabled);
        assert!(matches!(
            load(&cli[2..], &vars),
            Err(ConfigError::InvalidEnv("OWLSPACE_MODE"))
        ));
        assert!(matches!(
            load(&cli[..2], &vars),
            Err(ConfigError::InvalidEnv(
                "OWLSPACE_AUTH_LOCAL_SIGNUP_ENABLED"
            ))
        ));
    }

    #[test]
    fn validates_auth_provider_and_tenancy_combinations() {
        let single = TenancyMode::SingleOrganization;
        let multi = TenancyMode::MultiOrganization;
        let mut config = ServerConfig::default();
        assert!(config.validate_auth(single).is_ok());
        assert!(config.validate_auth(multi).is_err());
        config.auth_owlauth_enabled = true;
        assert!(config.validate_auth(single).is_ok());
        assert!(config.validate_auth(multi).is_err());
        config.auth_local_password_enabled = false;
        assert!(config.validate_auth(multi).is_ok());
        config.auth_local_signup_enabled = true;
        assert!(config.validate_auth(single).is_err());
        config.auth_local_signup_enabled = false;
        config.auth_local_session_renewal_enabled = true;
        assert!(config.validate_auth(single).is_err());
        config.auth_local_session_renewal_enabled = false;
        config.auth_owlauth_enabled = false;
        assert!(config.validate_auth(single).is_err());
    }

    #[test]
    fn secrets_read_only_the_winning_file_and_preserve_whitespace() {
        let temp = tempfile::tempdir().unwrap();
        let config_path = temp.path().join("owlspace.toml");
        let missing = temp.path().join("missing.txt");
        let secret_path = temp.path().join("winning.txt");
        fs::write(&secret_path, " secret with spaces \r\n").unwrap();
        fs::write(
            &config_path,
            format!("database_url_file = {:?}", missing.to_str().unwrap()),
        )
        .unwrap();
        let args = &["--config", config_path.to_str().unwrap()];
        let inline = load(args, &[("OWLSPACE_DATABASE_URL", "winning-inline")]).unwrap();
        assert_eq!(
            inline
                .database_url
                .unwrap()
                .resolve("url")
                .unwrap()
                .expose(),
            "winning-inline"
        );
        let file = load(
            args,
            &[("OWLSPACE_DATABASE_URL_FILE", secret_path.to_str().unwrap())],
        )
        .unwrap();
        assert_eq!(
            file.database_url.unwrap().resolve("url").unwrap().expose(),
            " secret with spaces "
        );
        let without_override = load(args, &[]).unwrap();
        assert!(matches!(
            without_override.database_url.unwrap().resolve("url"),
            Err(ConfigError::SecretFile("url", _))
        ));
    }

    #[test]
    fn rejects_same_layer_secret_conflicts() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("config.toml");
        fs::write(
            &path,
            "database_url = 'hidden-url'\ndatabase_url_file = 'hidden-file'\n",
        )
        .unwrap();
        assert!(matches!(
            load(
                &["--config", path.to_str().unwrap()],
                &[("OWLSPACE_DATABASE_URL", "higher-layer")]
            ),
            Err(ConfigError::ConflictingSources("OWLSPACE_DATABASE_URL"))
        ));
        for (inline, other, field) in [
            (
                "OWLSPACE_MIGRATION_DATABASE_URL",
                "OWLSPACE_MIGRATION_DATABASE_URL_FILE",
                "OWLSPACE_MIGRATION_DATABASE_URL",
            ),
            (
                "OWLSPACE_DATABASE_URL",
                "OWLSPACE_DATABASE_URL_FILE",
                "OWLSPACE_DATABASE_URL",
            ),
        ] {
            assert!(matches!(
                load(&[], &[(inline, "secret"), (other, "other-source")]),
                Err(ConfigError::ConflictingSources(name)) if name == field
            ));
        }
    }

    #[test]
    fn configuration_debug_display_and_errors_redact_user_input() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("canary-config-file");
        fs::write(&path, "database_url = [ 'canary-malformed' ]").unwrap();
        let malformed = load(&["--config", path.to_str().unwrap()], &[]).unwrap_err();
        let invalid_env = load(&[], &[("OWLSPACE_BIND", "canary-invalid-bind")]).unwrap_err();
        let config = load(
            &[],
            &[
                ("OWLSPACE_DATABASE_URL", "canary-runtime-url"),
                ("OWLSPACE_MIGRATION_DATABASE_URL_FILE", "canary-secret-path"),
            ],
        )
        .unwrap();
        let file = config.migration_database_url.as_ref().unwrap();
        let missing = file.resolve("migration URL").unwrap_err();
        let inline = config
            .database_url
            .as_ref()
            .unwrap()
            .resolve("runtime URL")
            .unwrap();
        let output = format!(
            "{config:?} {file} {inline} {inline:?} {malformed:?} {malformed} {invalid_env:?} {invalid_env} {missing:?} {missing}"
        );
        assert!(!output.contains("canary"), "{output}");
        assert!(output.contains("[REDACTED]"));
    }
}
