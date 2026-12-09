use std::{env, thread, time::Duration};

use owlspace_server::CORE_MIGRATOR;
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

const TEMPLATE: &str = "owlspace_template";
const TEMPLATE_LOCK: i64 = i64::from_be_bytes(*b"OWLSTEST");
static SHARED_OPTIONS: OnceCell<PgConnectOptions> = OnceCell::const_new();
static TEMPLATE_READY: OnceCell<()> = OnceCell::const_new();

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
    #[allow(dead_code, reason = "Only postgres_smoke creates a read-only role")]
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

#[allow(
    dead_code,
    reason = "Only migration smoke tests need an empty database"
)]
pub async fn postgres_empty() -> Option<(TestDatabase, String, PgPool)> {
    postgres(false).await
}

#[allow(
    dead_code,
    reason = "Migration smoke tests always use an empty database"
)]
pub async fn postgres_migrated() -> Option<(TestDatabase, String, PgPool)> {
    postgres(true).await
}

async fn postgres(migrated: bool) -> Option<(TestDatabase, String, PgPool)> {
    match env::var("OWLSPACE_TEST_POSTGRES_URL") {
        Ok(url) => Some(shared_postgres(&url, migrated).await),
        Err(env::VarError::NotPresent) => container_postgres(migrated).await,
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
    let mut admin = options.connect().await.unwrap();
    if migrated {
        TEMPLATE_READY
            .get_or_init(|| async { prepare_template(&mut admin, options).await })
            .await;
        sqlx::raw_sql(AssertSqlSafe(format!(
            "CREATE DATABASE {name} TEMPLATE {TEMPLATE}"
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
        shared: Some(SharedDatabase {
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

async fn prepare_template(admin: &mut PgConnection, options: &PgConnectOptions) {
    // Cargo runs multiple test binaries. Serialize template creation on the maintenance DB.
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(TEMPLATE_LOCK)
        .execute(&mut *admin)
        .await
        .unwrap();
    let allows_connections: Option<bool> =
        sqlx::query_scalar("SELECT datallowconn FROM pg_database WHERE datname = $1")
            .bind(TEMPLATE)
            .fetch_optional(&mut *admin)
            .await
            .unwrap();
    // A template still accepting connections was left by an interrupted migration.
    if allows_connections != Some(false) {
        sqlx::raw_sql("DROP DATABASE IF EXISTS owlspace_template WITH (FORCE)")
            .execute(&mut *admin)
            .await
            .unwrap();
        sqlx::raw_sql("CREATE DATABASE owlspace_template TEMPLATE template0")
            .execute(&mut *admin)
            .await
            .unwrap();
        let mut template = options.clone().database(TEMPLATE).connect().await.unwrap();
        CORE_MIGRATOR
            .run(&mut template)
            .await
            .expect("migrate the shared PostgreSQL template");
        template.close().await.unwrap();
        sqlx::raw_sql("ALTER DATABASE owlspace_template ALLOW_CONNECTIONS false")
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

async fn container_postgres(migrated: bool) -> Option<(TestDatabase, String, PgPool)> {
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
    let container = match image.start().await {
        Ok(container) => container,
        Err(error) => {
            assert!(
                !env::var("OWLSPACE_REQUIRE_DOCKER")
                    .is_ok_and(|value| matches!(value.as_str(), "1" | "true" | "TRUE")),
                "could not start the required PostgreSQL 17 container: {error}"
            );
            eprintln!("skipping PostgreSQL 17 test (Docker unavailable): {error}");
            return None;
        }
    };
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
    Some((
        TestDatabase {
            _container: Some(container),
            shared: None,
        },
        options.to_url_lossy().into(),
        pool,
    ))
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
