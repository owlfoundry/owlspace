pub(super) mod auth;
pub(crate) mod mcp;

use std::{env, sync::OnceLock, thread, time::Duration};

use owlspace_server::CORE_MIGRATOR;
use sha2::{Digest as _, Sha256};
use sqlx::{
    AssertSqlSafe, ConnectOptions, Connection, PgConnection, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use testcontainers::{
    ContainerAsync, GenericImage, ImageExt,
    bollard::models::PortBinding,
    core::{IntoContainerPort, Mount, WaitFor},
    runners::AsyncRunner,
};
use tokio::sync::OnceCell;
use uuid::Uuid;

/// Ask this test database to send statement logs as notices to new connections.
/// Core disables `SQLx` statement logging, so HTTP fixtures use the server's log instead.
pub(super) async fn trace_core_queries(pool: &PgPool) {
    let database: String = sqlx::query_scalar("SELECT quote_ident(current_database())")
        .fetch_one(pool)
        .await
        .unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "ALTER DATABASE {database} SET log_parameter_max_length = 0;
         ALTER DATABASE {database} SET client_min_messages = 'log';
         ALTER DATABASE {database} SET log_statement = 'all'"
    )))
    .execute(pool)
    .await
    .unwrap();
}

/// Count SQL statements on one request future, without collecting statements from other tests.
pub(super) async fn query_count<T>(work: impl Future<Output = T>) -> (T, usize) {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use tracing::{
        Event,
        field::{Field, Visit},
        instrument::WithSubscriber,
    };
    use tracing_subscriber::{
        Registry,
        layer::{Context, SubscriberExt},
    };

    struct StatementNotice(bool);
    impl Visit for StatementNotice {
        fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}

        fn record_str(&mut self, field: &Field, value: &str) {
            self.0 = field.name() == "message"
                && (value.starts_with("statement: ") || value.starts_with("execute "));
        }
    }

    struct QueryCount(Arc<AtomicUsize>);
    impl tracing_subscriber::Layer<Registry> for QueryCount {
        fn on_event(&self, event: &Event<'_>, _: Context<'_, Registry>) {
            let statement = match event.metadata().target() {
                "sqlx::query" => true,
                "sqlx::postgres::notice" => {
                    let mut notice = StatementNotice(false);
                    event.record(&mut notice);
                    notice.0
                }
                _ => false,
            };
            if statement {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    let count = Arc::new(AtomicUsize::new(0));
    let result = work
        .with_subscriber(Registry::default().with(QueryCount(count.clone())))
        .await;
    (result, count.load(Ordering::Relaxed))
}

fn template_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let mut fingerprint = Sha256::new();
        for migration in CORE_MIGRATOR.iter() {
            fingerprint.update(migration.version.to_be_bytes());
            fingerprint.update(&migration.checksum);
        }
        // Leave headroom below PostgreSQL's 63-byte identifier limit.
        let id = Uuid::from_slice(&fingerprint.finalize()[..16]).unwrap();
        format!("owlspace_template_{}", id.simple())
    })
}

pub fn docker_required() -> bool {
    match env::var("OWLSPACE_REQUIRE_DOCKER").as_deref() {
        Ok("1" | "true" | "TRUE") => true,
        Ok("0" | "false" | "FALSE") | Err(env::VarError::NotPresent) => false,
        _ => panic!("OWLSPACE_REQUIRE_DOCKER must be 0/1 or false/true"),
    }
}

fn ephemeral_ci(options: &PgConnectOptions) -> bool {
    // Only the GitHub-hosted service is disposable; local and remote shared DBs retain cleanup.
    env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && env::var("OWLSPACE_EPHEMERAL_TEST_DB").as_deref() == Ok("1")
        && options.get_host() == "127.0.0.1"
}
const TEMPLATE_LOCK: i64 = i64::from_be_bytes(*b"OWLSTEST");
static SHARED_OPTIONS: OnceCell<PgConnectOptions> = OnceCell::const_new();
static TEMPLATE_READY: OnceCell<()> = OnceCell::const_new();

/// Reserve a loopback port without listening, so connects are refused until this test ends.
pub fn refused_http_url() -> String {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let address = socket.local_addr().unwrap();
    tokio::spawn(async move {
        std::future::pending::<()>().await;
        drop(socket);
    });
    format!("http://{address}")
}

/// Prove that the request reached the account lock before revoking its credential.
pub async fn revoke_while_locked(
    pool: &PgPool,
    account: Uuid,
    browser: bool,
    request: impl std::future::Future<Output = axum::response::Response>,
) -> axum::response::Response {
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut held = pool.begin().await.unwrap();
        let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid() FROM accounts WHERE id=$1 FOR UPDATE")
            .bind(account).fetch_one(&mut *held).await.unwrap();
        let revoke = async {
            loop {
                let waiting: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))")
                    .bind(blocker).fetch_one(pool).await.unwrap();
                if waiting { break; }
                tokio::task::yield_now().await;
            }
            let update = if browser {
                "UPDATE bff_sessions SET revoked_at=clock_timestamp() WHERE account_id=$1"
            } else {
                "UPDATE personal_access_tokens SET revoked_at=clock_timestamp() WHERE account_id=$1"
            };
            sqlx::query(update).bind(account).execute(&mut *held).await.unwrap();
            held.commit().await.unwrap();
        };
        tokio::join!(request, revoke).0
    }).await.expect("request did not wait for the test-held account lock or failed to finish after revocation")
}

pub struct TestDatabase {
    _container: Option<ContainerAsync<GenericImage>>,
    shared: Option<SharedDatabase>,
}

struct SharedDatabase {
    admin: PgConnectOptions,
    name: String,
    reader: Option<String>,
}

impl TestDatabase {
    pub fn new_reader_role(&mut self) -> String {
        let role = format!("test_reader_{}", Uuid::new_v4().simple());
        if let Some(shared) = &mut self.shared {
            shared.reader = Some(role.clone());
        }
        role
    }
}

impl Drop for TestDatabase {
    fn drop(&mut self) {
        let Some(shared) = self.shared.take() else {
            return;
        };
        // Each test has its own Tokio runtime. Join cleanup before that runtime exits.
        thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    let cleanup = async {
                        let mut admin = shared.admin.connect().await?;
                        // Both identifiers were generated from UUIDs by the fixture.
                        sqlx::raw_sql(AssertSqlSafe(format!(
                            "DROP DATABASE {} WITH (FORCE)",
                            shared.name
                        )))
                        .execute(&mut admin)
                        .await?;
                        if let Some(role) = shared.reader {
                            sqlx::raw_sql(AssertSqlSafe(format!("DROP ROLE IF EXISTS {role}")))
                                .execute(&mut admin)
                                .await?;
                        }
                        Ok::<_, sqlx::Error>(())
                    };
                    match tokio::time::timeout(Duration::from_secs(10), cleanup).await {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => eprintln!("could not clean up {}: {error}", shared.name),
                        Err(_) => eprintln!("timed out cleaning up {}", shared.name),
                    }
                });
        })
        .join()
        .expect("join PostgreSQL test cleanup");
    }
}

pub async fn postgres_empty() -> Option<(TestDatabase, String, PgPool)> {
    postgres(false).await
}

pub async fn postgres_migrated() -> Option<(TestDatabase, String, PgPool)> {
    postgres(true).await
}

async fn postgres(migrated: bool) -> Option<(TestDatabase, String, PgPool)> {
    match env::var("OWLSPACE_TEST_POSTGRES_URL") {
        Ok(url) => Some(shared_postgres(&url, migrated).await),
        Err(env::VarError::NotPresent) if docker_required() => {
            Some(container_postgres(migrated).await)
        }
        Err(env::VarError::NotPresent) => {
            eprintln!("PostgreSQL 17 not enabled; use make test-pg");
            None
        }
        Err(error) => panic!("invalid OWLSPACE_TEST_POSTGRES_URL: {error}"),
    }
}

async fn shared_postgres(url: &str, migrated: bool) -> (TestDatabase, String, PgPool) {
    let options = SHARED_OPTIONS
        .get_or_init(|| async {
            let options = url
                .parse::<PgConnectOptions>()
                .expect("valid OWLSPACE_TEST_POSTGRES_URL")
                .database("postgres");
            let pool = wait_for_postgres(&options).await;
            pool.close().await;
            options
        })
        .await;
    let name = format!("test_{}", Uuid::new_v4().simple());
    let template = template_name();
    let mut admin = options.connect().await.unwrap();
    if migrated {
        TEMPLATE_READY
            .get_or_init(|| async { prepare_template(&mut admin, options, template).await })
            .await;
        sqlx::raw_sql(AssertSqlSafe(format!(
            "CREATE DATABASE {name} TEMPLATE {template}"
        )))
        .execute(&mut admin)
        .await
        .unwrap();
    } else {
        sqlx::raw_sql(AssertSqlSafe(format!(
            "CREATE DATABASE {name} TEMPLATE template0"
        )))
        .execute(&mut admin)
        .await
        .unwrap();
    }
    let guard = TestDatabase {
        _container: None,
        shared: (!ephemeral_ci(options)).then(|| SharedDatabase {
            admin: options.clone(),
            name: name.clone(),
            reader: None,
        }),
    };
    let options = options.clone().database(&name);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options.clone())
        .await
        .unwrap();
    (guard, options.to_url_lossy().into(), pool)
}

async fn prepare_template(admin: &mut PgConnection, options: &PgConnectOptions, name: &str) {
    // Separate test runs may use the same PostgreSQL instance.
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(TEMPLATE_LOCK)
        .execute(&mut *admin)
        .await
        .unwrap();
    let allows_connections: Option<bool> =
        sqlx::query_scalar("SELECT datallowconn FROM pg_database WHERE datname = $1")
            .bind(name)
            .fetch_optional(&mut *admin)
            .await
            .unwrap();
    // A template still accepting connections was left by an interrupted migration.
    if allows_connections != Some(false) {
        sqlx::raw_sql(AssertSqlSafe(format!(
            "DROP DATABASE IF EXISTS {name} WITH (FORCE)"
        )))
        .execute(&mut *admin)
        .await
        .unwrap();
        sqlx::raw_sql(AssertSqlSafe(format!(
            "CREATE DATABASE {name} TEMPLATE template0"
        )))
        .execute(&mut *admin)
        .await
        .unwrap();
        let mut template = options.clone().database(name).connect().await.unwrap();
        CORE_MIGRATOR
            .run(&mut template)
            .await
            .expect("migrate the shared PostgreSQL template");
        template.close().await.unwrap();
        sqlx::raw_sql(AssertSqlSafe(format!(
            "ALTER DATABASE {name} ALLOW_CONNECTIONS false"
        )))
        .execute(&mut *admin)
        .await
        .unwrap();
    }
    sqlx::query("SELECT pg_advisory_unlock($1)")
        .bind(TEMPLATE_LOCK)
        .execute(admin)
        .await
        .unwrap();
}

async fn container_postgres(migrated: bool) -> (TestDatabase, String, PgPool) {
    let image = GenericImage::new("postgres", "17-bookworm")
        .with_exposed_port(5432.tcp())
        .with_wait_for(WaitFor::message_on_stderr(
            "database system is ready to accept connections",
        ))
        .with_label("org.owlspace.test-postgres", "per-test")
        .with_env_var("POSTGRES_USER", "owlspace")
        .with_env_var("POSTGRES_DB", "owlspace_test")
        .with_env_var("POSTGRES_HOST_AUTH_METHOD", "trust")
        .with_env_var(
            "POSTGRES_INITDB_ARGS",
            "--no-sync -c fsync=off -c synchronous_commit=off -c full_page_writes=off \
             -c wal_level=minimal -c max_wal_senders=0 -c track_counts=off \
             -c autovacuum=off -c max_connections=300",
        )
        .with_mount(Mount::tmpfs_mount("/var/lib/postgresql/data"))
        .with_host_config_modifier(|config| {
            config.publish_all_ports = Some(false);
            config.port_bindings = Some(
                [(
                    "5432/tcp".into(),
                    Some(vec![PortBinding {
                        host_ip: Some("127.0.0.1".into()),
                        host_port: Some("0".into()),
                    }]),
                )]
                .into(),
            );
        });
    let container = image
        .start()
        .await
        .expect("start required PostgreSQL 17 container");
    let host = container.get_host().await.unwrap();
    let port = container.get_host_port_ipv4(5432).await.unwrap();
    let options = PgConnectOptions::new()
        .host(&host.to_string())
        .port(port)
        .username("owlspace")
        .database("owlspace_test");
    let pool = wait_for_postgres(&options).await;
    if migrated {
        CORE_MIGRATOR.run(&pool).await.unwrap();
    }
    (
        TestDatabase {
            _container: Some(container),
            shared: None,
        },
        options.to_url_lossy().into(),
        pool,
    )
}

async fn wait_for_postgres(options: &PgConnectOptions) -> PgPool {
    let pool = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match PgPoolOptions::new()
                .max_connections(2)
                .connect_with(options.clone())
                .await
            {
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
    assert!(
        version.starts_with("17."),
        "expected PostgreSQL 17, got {version}"
    );
    pool
}
