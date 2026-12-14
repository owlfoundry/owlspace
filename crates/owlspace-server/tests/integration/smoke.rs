use crate::common;
use std::{
    future::Future,
    path::PathBuf,
    pin::Pin,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header, request::Parts},
};
use owlspace_server::{
    BrowserCapabilities, CORE_MIGRATION_LOCK_KEY, CORE_MIGRATOR, CapabilitiesProvider,
    MigrationMode, ReadinessCheck, ServerBuilder, ServerConfig, ServerMode,
    config::{OwlAuthConfig, SecretSource, SecretValue},
    migrations::{self, MigrationError},
};
use owlspace_types::{ApiCapability, DeploymentNotice, ExtensionSurface, SurfaceScope};
use serde_json::{Value, json};
use sqlx::{
    AssertSqlSafe, ConnectOptions, Connection, PgConnection, PgPool, SqlStr,
    migrate::{Migration, MigrationType, Migrator},
    postgres::{PgConnectOptions, PgPoolOptions},
};
use tower::ServiceExt;
use uuid::Uuid;

use common::postgres_empty;

const PRODUCTION_LIMITS_MIGRATION_VERSION: i64 = 20_261_214_000_005;
const THREE_TIER_MIGRATION_VERSION: i64 = 20_261_214_000_006;

fn inline(url: &str) -> SecretSource {
    SecretSource::Inline(SecretValue::new(url.to_owned()))
}

#[tokio::test]
async fn core_migrations_serialize_and_verify_read_only_against_postgresql_17() {
    let Some((mut db, url, admin)) = postgres_empty().await else {
        return;
    };
    let direct = inline(&url);
    let role = db.new_reader_role();
    let (reader, _) = read_only_pool(&url, &admin, &role).await;
    assert!(matches!(
        migrations::verify(&reader).await,
        Err(MigrationError::MissingHistory)
    ));
    assert!(!history_exists(&admin).await);

    let mut blocker = PgConnection::connect(&url).await.unwrap();
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(CORE_MIGRATION_LOCK_KEY)
        .execute(&mut blocker)
        .await
        .unwrap();
    let concurrent = tokio::spawn(async move {
        tokio::join!(migrations::apply(&direct), migrations::apply(&direct))
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND NOT granted
                  AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
            )
            .fetch_one(&admin)
            .await
            .unwrap();
            if waiting == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("both apply clients wait on the exported Core lock");
    assert!(!history_exists(&admin).await);
    blocker.close().await.unwrap();
    let (one, two) = concurrent.await.unwrap();
    one.unwrap();
    two.unwrap();
    assert_baseline(&admin).await;
    assert_read_only_verify_policy(&admin, &reader, &role).await;
}

#[tokio::test]
async fn appended_migration_preserves_core_history_for_rolling_verification() {
    let Some((_db, url, admin)) = postgres_empty().await else {
        return;
    };
    migrations::apply(&inline(&url)).await.unwrap();
    assert_baseline(&admin).await;

    let mut upgraded: Vec<_> = CORE_MIGRATOR.iter().cloned().collect();
    let next_version = upgraded.last().unwrap().version + 1;
    upgraded.push(Migration::new(
        next_version,
        "test append-only upgrade".into(),
        MigrationType::Simple,
        SqlStr::from_static("CREATE TABLE migration_upgrade_fixture (id bigint PRIMARY KEY)"),
        false,
    ));
    let upgraded = Migrator::with_migrations(upgraded);
    upgraded.run(&admin).await.unwrap();
    upgraded.run(&admin).await.unwrap();

    let applied: bool =
        sqlx::query_scalar("SELECT success FROM _sqlx_migrations WHERE version = $1")
            .bind(next_version)
            .fetch_one(&admin)
            .await
            .unwrap();
    assert!(applied);
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM migration_upgrade_fixture")
        .fetch_one(&admin)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    migrations::verify(&admin).await.unwrap();
}

#[tokio::test]
async fn runtime_config_migration_upgrades_the_four_migration_baseline() {
    let Some((_db, url, admin)) = postgres_empty().await else {
        return;
    };
    let baseline =
        Migrator::with_migrations(CORE_MIGRATOR.iter().take(4).cloned().collect::<Vec<_>>());
    baseline.run(&admin).await.unwrap();
    assert!(matches!(
        migrations::verify(&admin).await,
        Err(MigrationError::MissingVersion(20_261_212_000_005))
    ));

    migrations::apply(&inline(&url)).await.unwrap();
    assert_baseline(&admin).await;
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT column_name FROM information_schema.columns
         WHERE table_schema = 'public' AND table_name IN ('agents', 'machines')
           AND column_name IN ('desired_runtime_config', 'observed_runtime_capabilities', 'observed_runtime_state')
           AND data_type = 'jsonb' AND is_nullable = 'YES' ORDER BY column_name",
    )
    .fetch_all(&admin)
    .await
    .unwrap();
    assert_eq!(
        columns,
        [
            "desired_runtime_config",
            "observed_runtime_capabilities",
            "observed_runtime_state"
        ]
    );
}

#[tokio::test]
async fn cloud_agent_migration_upgrades_the_pre_cloud_history() {
    const VERSION: i64 = 20_261_213_050_443;
    let Some((_db, url, admin)) = postgres_empty().await else {
        return;
    };
    let previous = Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .filter(|migration| migration.version < VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    );
    previous.run(&admin).await.unwrap();
    assert!(matches!(
        migrations::verify(&admin).await,
        Err(MigrationError::MissingVersion(VERSION))
    ));
    migrations::apply(&inline(&url)).await.unwrap();
    assert_baseline(&admin).await;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name FROM information_schema.tables WHERE table_schema = 'public'
         AND table_name IN ('cloud_service_connections','cloud_agent_bindings','cloud_context_bindings',
           'cloud_delivery_runs','cloud_webhook_deliveries') ORDER BY table_name",
    ).fetch_all(&admin).await.unwrap();
    assert_eq!(
        tables,
        [
            "cloud_agent_bindings",
            "cloud_context_bindings",
            "cloud_delivery_runs",
            "cloud_service_connections",
            "cloud_webhook_deliveries"
        ]
    );
}

#[tokio::test]
async fn cloud_turn_submit_fence_upgrades_the_cloud_runtime_history() {
    const VERSION: i64 = 20_261_213_050_445;
    let Some((_db, url, admin)) = postgres_empty().await else {
        return;
    };
    let previous = Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .filter(|migration| migration.version < VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    );
    previous.run(&admin).await.unwrap();
    assert!(matches!(
        migrations::verify(&admin).await,
        Err(MigrationError::MissingVersion(VERSION))
    ));
    migrations::apply(&inline(&url)).await.unwrap();
    assert_baseline(&admin).await;
    let column: (String, String, Option<String>) = sqlx::query_as(
        "SELECT data_type, is_nullable, column_default FROM information_schema.columns
         WHERE table_schema='public' AND table_name='cloud_delivery_runs'
           AND column_name='turn_submit_started_at'",
    )
    .fetch_one(&admin)
    .await
    .unwrap();
    assert_eq!(
        column,
        ("timestamp with time zone".into(), "YES".into(), None)
    );
}

#[tokio::test]
async fn personal_context_migration_upgrades_the_pre_context_history() {
    const VERSION: i64 = 20_261_214_000_001;
    let Some((_db, url, admin)) = postgres_empty().await else {
        return;
    };
    let previous = Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .take_while(|migration| migration.version < VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    );
    previous.run(&admin).await.unwrap();
    assert!(matches!(
        migrations::verify(&admin).await,
        Err(MigrationError::MissingVersion(VERSION))
    ));
    migrations::apply(&inline(&url)).await.unwrap();
    assert_baseline(&admin).await;
    let tables: Vec<String> = sqlx::query_scalar("SELECT table_name FROM information_schema.tables
        WHERE table_schema = 'public' AND table_name IN ('memory_files', 'personal_instructions', 'organization_instructions') ORDER BY table_name")
        .fetch_all(&admin).await.unwrap();
    assert_eq!(
        tables,
        [
            "memory_files",
            "organization_instructions",
            "personal_instructions"
        ]
    );
}

#[tokio::test]
async fn cloud_scope_and_connect_code_migration_upgrades_the_prior_history() {
    const PREVIOUS_VERSION: i64 = 20_261_214_000_003;
    const VERSION: i64 = 20_261_214_000_004;
    let Some((_db, url, admin)) = postgres_empty().await else {
        return;
    };
    let previous = Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .take_while(|migration| migration.version <= PREVIOUS_VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    );
    previous.run(&admin).await.unwrap();
    let applied: i64 = sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations")
        .fetch_one(&admin)
        .await
        .unwrap();
    assert_eq!(applied, PREVIOUS_VERSION);
    assert!(matches!(
        migrations::verify(&admin).await,
        Err(MigrationError::MissingVersion(VERSION))
    ));
    migrations::apply(&inline(&url)).await.unwrap();
    assert_baseline(&admin).await;
    let added: (String, bool) = sqlx::query_as("SELECT column_default, to_regclass('agent_connect_codes') IS NOT NULL
        FROM information_schema.columns WHERE table_schema='public' AND table_name='cloud_service_connections'
        AND column_name='workspace_scope'").fetch_one(&admin).await.unwrap();
    assert_eq!(added, ("'selected_workspaces'::text".to_string(), true));
}

#[tokio::test]
async fn three_tier_migration_keeps_the_latest_personal_context_and_its_files() {
    const PREVIOUS: i64 = PRODUCTION_LIMITS_MIGRATION_VERSION;
    const VERSION: i64 = THREE_TIER_MIGRATION_VERSION;
    let Some((_db, url, admin)) = postgres_empty().await else {
        return;
    };
    let previous = Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .take_while(|migration| migration.version <= PREVIOUS)
            .cloned()
            .collect::<Vec<_>>(),
    );
    previous.run(&admin).await.unwrap();
    let applied: i64 = sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations")
        .fetch_one(&admin)
        .await
        .unwrap();
    assert_eq!(applied, PREVIOUS);
    let [org, first, second, account] = std::array::from_fn(|_| uuid::Uuid::new_v4());
    let mut tx = admin.begin().await.unwrap();
    sqlx::query("INSERT INTO organizations (id, kind, name, default_workspace_id) VALUES ($1,'team','Org',$2)")
        .bind(org).bind(first).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'First'),($1,$3,'Second')",
    )
    .bind(org)
    .bind(first)
    .bind(second)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO accounts (id,display_name) VALUES ($1,'Member')")
        .bind(account)
        .execute(&mut *tx)
        .await
        .unwrap();
    for (workspace, text, age) in [(first, "old", 2_i32), (second, "new", 1)] {
        sqlx::query("INSERT INTO workspace_personal_instructions (organization_id,workspace_id,account_id,instructions,updated_at)
            VALUES ($1,$2,$3,$4,now()-make_interval(days => $5))")
            .bind(org).bind(workspace).bind(account).bind(text).bind(age).execute(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO memory_files (organization_id,workspace_id,id,scope,owner_account_id,path,content,byte_len,updated_at,revision)
            VALUES ($1,$2,gen_random_uuid(),'personal',$3,'MEMORY.md',$4,3,now()-make_interval(days => $5),CASE WHEN $5 = 2 THEN 7 ELSE 1 END)")
            .bind(org).bind(workspace).bind(account).bind(text).bind(age).execute(&mut *tx).await.unwrap();
        let id: uuid::Uuid = sqlx::query_scalar("INSERT INTO skills (organization_id,workspace_id,id,scope,owner_account_id,slug,description,digest,total_bytes,file_count,updated_at)
            VALUES ($1,$2,gen_random_uuid(),'personal',$3,'notes',$4,repeat('0',64),3,1,now()-make_interval(days => $5)) RETURNING id")
            .bind(org).bind(workspace).bind(account).bind(text).bind(age).fetch_one(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO skill_files (organization_id,workspace_id,skill_id,path,content,byte_len,sha256)
            VALUES ($1,$2,$3,'SKILL.md',$4,3,repeat('0',64))")
            .bind(org).bind(workspace).bind(id).bind(text.as_bytes()).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
    assert!(matches!(
        migrations::verify(&admin).await,
        Err(MigrationError::MissingVersion(VERSION))
    ));
    migrations::apply(&inline(&url)).await.unwrap();
    assert_baseline(&admin).await;
    let instructions: Vec<String> = sqlx::query_scalar(
        "SELECT instructions FROM personal_instructions WHERE organization_id=$1 AND account_id=$2",
    )
    .bind(org)
    .bind(account)
    .fetch_all(&admin)
    .await
    .unwrap();
    assert_eq!(instructions, ["new"]);
    let memory: Vec<(String, Option<uuid::Uuid>, i64)> = sqlx::query_as("SELECT content,workspace_id,revision FROM memory_files WHERE organization_id=$1 AND owner_account_id=$2")
        .bind(org).bind(account).fetch_all(&admin).await.unwrap();
    assert_eq!(memory, [("new".into(), None, 8)]);
    let skills: Vec<(String, Option<uuid::Uuid>, Vec<u8>)> = sqlx::query_as("SELECT description,workspace_id,content FROM skills s JOIN skill_files f
        ON (f.organization_id,f.skill_id)=(s.organization_id,s.id) WHERE s.organization_id=$1 AND owner_account_id=$2")
        .bind(org).bind(account).fetch_all(&admin).await.unwrap();
    assert_eq!(skills, [("new".into(), None, b"new".to_vec())]);
    let old_table: bool =
        sqlx::query_scalar("SELECT to_regclass('workspace_personal_instructions') IS NOT NULL")
            .fetch_one(&admin)
            .await
            .unwrap();
    assert!(!old_table);
    assert_context_requires_organization(&admin, account).await;
}

async fn assert_context_requires_organization(admin: &PgPool, account: uuid::Uuid) {
    // The nullable Workspace foreign key cannot enforce Organization existence.
    let missing_org = uuid::Uuid::new_v4();
    for (scope, owner) in [("organization", None), ("personal", Some(account))] {
        for (query, constraint) in [
            (
                "INSERT INTO memory_files (organization_id,id,scope,owner_account_id,path,content,byte_len)
                 VALUES ($1,gen_random_uuid(),$2,$3,'orphan.md','',0)",
                "memory_files_organization_id_fkey",
            ),
            (
                "INSERT INTO skills (organization_id,id,scope,owner_account_id,slug,description,digest,total_bytes,file_count)
                 VALUES ($1,gen_random_uuid(),$2,$3,'orphan','Orphan',repeat('0',64),0,1)",
                "skills_organization_id_fkey",
            ),
        ] {
            let err = sqlx::query(query)
                .bind(missing_org)
                .bind(scope)
                .bind(owner)
                .execute(admin)
                .await
                .unwrap_err();
            let err = err.as_database_error().expect("foreign key rejection");
            assert!(err.is_foreign_key_violation(), "{err}");
            assert_eq!(err.constraint(), Some(constraint));
        }
    }
}

#[tokio::test]
async fn migrate_only_needs_only_the_direct_secret_and_exits() {
    let Some((_db, url, admin)) = postgres_empty().await else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let secret_path = directory.path().join("direct-url");
    std::fs::write(&secret_path, format!("{url}\n")).unwrap();
    let config_path = directory.path().join("migration.toml");
    std::fs::write(&config_path, "database_url = 'unused'\ndatabase_url_file = 'unused'\nmigration_database_url_file = 'unused'\n[server]\nbind = '192.0.2.1:8080'\n").unwrap();
    let output = tokio::task::spawn_blocking(move || {
        Command::new(env!("CARGO_BIN_EXE_owlspace-server"))
            .env_clear()
            .env("OWLSPACE_MIGRATION_DATABASE_URL_FILE", secret_path)
            .env("OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED", "false")
            .env("OWLSPACE_BIND", "invalid")
            .env("OWLSPACE_MODE", "invalid")
            .env("OWLSPACE_DATABASE_URL", "ignored")
            .env("DATABASE_URL", "also ignored")
            .env("OWLSPACE_CONFIG", "ignored-config.toml")
            .args(["--migrate-only", "--config"])
            .arg(config_path)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_baseline(&admin).await;
}

#[tokio::test]
async fn core_builder_verifies_schema_and_keeps_browser_extensions_out_of_machine_discovery() {
    let Some((mut db, url, admin)) = postgres_empty().await else {
        return;
    };
    let role = db.new_reader_role();
    let (_, runtime_url) = read_only_pool(&url, &admin, &role).await;
    let mut config = ServerConfig {
        mode: ServerMode::Core,
        auth_local_password_enabled: false,
        auth_owlauth_enabled: true,
        owlauth: OwlAuthConfig {
            origin: Some("http://127.0.0.1:8888".into()),
            project_public_id: Some("test-project".into()),
            project_id: Some(uuid::Uuid::new_v4().to_string()),
            app_id: Some("test-app".into()),
            application_id: Some(uuid::Uuid::new_v4().to_string()),
            publishable_key: Some(inline("test-publishable-key")),
            server_key: Some(inline("test-server-key")),
            encryption_key: Some(inline("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")),
            webhook_secret: Some(inline("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")),
            ..OwlAuthConfig::default()
        },
        database_url: Some(inline(&runtime_url)),
        migration_database_url: Some(SecretSource::File(PathBuf::from("/unreadable"))),
        ..ServerConfig::default()
    };
    assert!(matches!(
        ServerBuilder::multi_organization(config.clone())
            .build()
            .await,
        Err(MigrationError::MissingHistory)
    ));
    assert!(!history_exists(&admin).await);

    config.migration_database_url = Some(inline(&url));
    config.migration_mode = MigrationMode::Apply;
    // Bootstrap a fresh database before granting the read-only role access to the history.
    // Then exercise apply startup against the same history and separate serving role.
    migrations::apply(&inline(&url)).await.unwrap();
    grant_history(&admin, &role).await;
    // Startup and readiness can verify a stored envelope without write permissions.
    sqlx::raw_sql(AssertSqlSafe(format!(
        "GRANT SELECT (id, organization_id, workspace_id, signing_secret_envelope) ON outbound_webhooks TO {role}"
    )))
    .execute(&admin)
    .await
    .unwrap();
    let ready = Arc::new(AtomicBool::new(false));
    let app = ServerBuilder::multi_organization(config)
        .with_readiness_check(ExtensionReady(Arc::clone(&ready)))
        .with_capabilities_provider(ExtensionCapabilities)
        .build()
        .await
        .unwrap();

    assert_eq!(
        request(&app, "/healthz", false).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        request(&app, "/readyz", false).await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    ready.store(true, Ordering::Relaxed);
    assert_eq!(
        request(&app, "/readyz", false).await.status(),
        StatusCode::OK
    );

    let machine = json_body(request(&app, "/api/machine/capabilities", true).await).await;
    let shared = json!({
        "tenancy_mode": "multi_organization", "auth_local_password": false, "auth_owlauth": true,
        "api_capabilities": [{"id": "example", "base_path": "/api/example"}]
    });
    let mut machine_expected = shared.clone();
    machine_expected["mcp_url"] = json!("http://localhost:8080/api/mcp");
    assert_eq!(machine, machine_expected);

    let browser = request(&app, "/api/browser/capabilities", true).await;
    assert_eq!(
        browser.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    let mut browser = json_body(browser).await;
    let map = browser.as_object_mut().unwrap();
    assert_eq!(map.remove("surfaces").unwrap()[0]["surface_id"], "example");
    assert_eq!(
        map.remove("notices").unwrap()[0]["notice_id"],
        "example-notice"
    );
    assert_eq!(map.remove("auth_local_signup").unwrap(), json!(false));
    assert_eq!(browser, shared);
    let anonymous = json_body(request(&app, "/api/browser/capabilities", false).await).await;
    assert_eq!(anonymous["surfaces"], json!([]));
    assert!(anonymous.get("notices").is_none());

    sqlx::query("UPDATE _sqlx_migrations SET success = false WHERE version = $1")
        .bind(baseline_version())
        .execute(&admin)
        .await
        .unwrap();
    assert_eq!(
        request(&app, "/readyz", false).await.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
}

async fn history_exists(pool: &PgPool) -> bool {
    sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn assert_baseline(pool: &PgPool) {
    let mut versions: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success ORDER BY version")
            .fetch_all(pool)
            .await
            .unwrap();
    assert_eq!(versions.pop(), Some(THREE_TIER_MIGRATION_VERSION));
    assert_eq!(
        versions,
        [
            20_261_212_000_001,
            20_261_212_000_002,
            20_261_212_000_003,
            20_261_212_000_004,
            20_261_212_000_005,
            20_261_213_050_442,
            20_261_213_050_443,
            20_261_213_050_444,
            20_261_213_050_445,
            20_261_214_000_001,
            20_261_214_000_002,
            20_261_214_000_003,
            20_261_214_000_004,
            20_261_214_000_005,
        ]
    );
    migrations::verify(pool).await.unwrap();
}

fn baseline_version() -> i64 {
    CORE_MIGRATOR
        .iter()
        .next()
        .expect("compiled Core baseline")
        .version
}

async fn read_only_pool(url: &str, admin: &PgPool, role: &str) -> (PgPool, String) {
    // The test database guard generates this identifier from a UUID.
    sqlx::raw_sql(AssertSqlSafe(format!(
        "CREATE ROLE {role} LOGIN PASSWORD 'reader';
         ALTER ROLE {role} SET default_transaction_read_only = on;
         ALTER ROLE {role} SET bytea_output = escape"
    )))
    .execute(admin)
    .await
    .unwrap();
    let options = url
        .parse::<PgConnectOptions>()
        .unwrap()
        .username(role)
        .password("reader");
    let reader = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options.clone())
        .await
        .unwrap();
    (reader, options.to_url_lossy().into())
}

async fn grant_history(admin: &PgPool, role: &str) {
    sqlx::raw_sql(AssertSqlSafe(format!(
        "GRANT SELECT ON _sqlx_migrations TO {role}"
    )))
    .execute(admin)
    .await
    .unwrap();
}

async fn assert_read_only_verify_policy(admin: &PgPool, reader: &PgPool, role: &str) {
    grant_history(admin, role).await;
    migrations::verify(reader)
        .await
        .expect("the runtime role can verify despite read-only PostgreSQL transactions");
    let baseline = baseline_version();
    let newest = CORE_MIGRATOR.iter().last().unwrap().version;
    let extension_version = newest + 1;
    for version in [0_i64, extension_version] {
        sqlx::query("INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) VALUES ($1, 'fixture', true, ''::bytea, 0)")
            .bind(version).execute(admin).await.unwrap();
    }
    assert!(matches!(
        migrations::verify(reader).await,
        Err(MigrationError::UnexpectedVersion(0))
    ));
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = 0")
        .execute(admin)
        .await
        .unwrap();
    migrations::verify(reader)
        .await
        .expect("allow a successfully applied newer suffix");
    sqlx::query("UPDATE _sqlx_migrations SET success = false WHERE version = $1")
        .bind(extension_version)
        .execute(admin)
        .await
        .unwrap();
    assert!(
        matches!(migrations::verify(reader).await, Err(MigrationError::Dirty(version)) if version == extension_version)
    );
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = $1")
        .bind(extension_version)
        .execute(admin)
        .await
        .unwrap();
    sqlx::query("UPDATE _sqlx_migrations SET checksum = ''::bytea WHERE version = $1")
        .bind(baseline)
        .execute(admin)
        .await
        .unwrap();
    assert!(matches!(
        migrations::verify(reader).await,
        Err(MigrationError::Checksum(version)) if version == baseline
    ));
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = $1")
        .bind(baseline)
        .execute(admin)
        .await
        .unwrap();
    assert!(matches!(
        migrations::verify(reader).await,
        Err(MigrationError::MissingVersion(version)) if version == baseline
    ));
    let restored: i64 =
        sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE version = $1")
            .bind(baseline)
            .fetch_one(admin)
            .await
            .unwrap();
    assert_eq!(restored, 0);
}

struct ExtensionReady(Arc<AtomicBool>);
impl ReadinessCheck for ExtensionReady {
    fn check<'a>(&'a self, pool: &'a PgPool) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async move {
            self.0.load(Ordering::Relaxed)
                && sqlx::query_scalar::<_, String>("SHOW transaction_read_only")
                    .fetch_one(pool)
                    .await
                    .is_ok_and(|mode| mode == "on")
        })
    }
}

struct ExtensionCapabilities;
impl CapabilitiesProvider for ExtensionCapabilities {
    fn api_capabilities(&self) -> Vec<ApiCapability> {
        vec![ApiCapability {
            id: "example".into(),
            base_path: "/api/example".into(),
        }]
    }

    fn browser_capabilities<'a>(
        &'a self,
        request: &'a Parts,
    ) -> Pin<Box<dyn Future<Output = BrowserCapabilities> + Send + 'a>> {
        assert_eq!(request.uri.path(), "/api/browser/capabilities");
        let browser = if request.headers.contains_key("x-test-caller") {
            BrowserCapabilities {
                surfaces: vec![ExtensionSurface {
                    surface_id: "example".into(),
                    scope: SurfaceScope::Workspace,
                    slot: "nav".into(),
                    label: "Example".into(),
                    href: "/example".into(),
                }],
                notices: Some(vec![DeploymentNotice {
                    notice_id: "example-notice".into(),
                    severity: "info".into(),
                    message: "Example".into(),
                    href: None,
                    dismissible: true,
                }]),
            }
        } else {
            BrowserCapabilities::default()
        };
        Box::pin(std::future::ready(browser))
    }
}

async fn request(app: &Router, path: &str, caller: bool) -> axum::response::Response {
    let mut request = Request::get(path);
    if caller {
        request = request.header("x-test-caller", "visible");
    }
    app.clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn json_body(response: axum::response::Response) -> Value {
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 8_192).await.unwrap();
    serde_json::from_slice(&body).unwrap()
}

#[tokio::test]
async fn core_identity_baseline_includes_remote_mcp_oauth_tables() {
    let Some((_db, url, pool)) = postgres_empty().await else {
        return;
    };
    let before: Option<String> = sqlx::query_scalar("SELECT to_regclass('oauth_grants')::text")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(before, None);
    migrations::apply(&inline(&url)).await.unwrap();
    assert_baseline(&pool).await;
    for table in [
        "oauth_clients",
        "oauth_grants",
        "oauth_grant_workspaces",
        "oauth_auth_codes",
        "oauth_tokens",
    ] {
        let present: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
            .bind(table)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(present, "missing {table}");
    }
}

#[tokio::test]
async fn production_limits_upgrade_existing_history() {
    let Some((_db, url, admin)) = postgres_empty().await else {
        return;
    };
    let previous = Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .take_while(|m| m.version < PRODUCTION_LIMITS_MIGRATION_VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    );
    previous.run(&admin).await.unwrap();
    assert!(matches!(
        migrations::verify(&admin).await,
        Err(MigrationError::MissingVersion(
            PRODUCTION_LIMITS_MIGRATION_VERSION
        ))
    ));
    migrations::apply(&inline(&url)).await.unwrap();
    assert_baseline(&admin).await;
    let widened: i64 = sqlx::query_scalar("SELECT count(*) FROM pg_constraint WHERE conname IN
        ('workspaces_instructions_check','workspace_machines_instructions_check','agents_instructions_check','boards_instructions_check','columns_instructions_check')
        AND pg_get_constraintdef(oid) LIKE '%32000%'").fetch_one(&admin).await.unwrap();
    assert_eq!(widened, 5);
    let cursor: (Uuid, Uuid) =
        sqlx::query_as("SELECT organization_id, workspace_id FROM file_maintenance_cursor")
            .fetch_one(&admin)
            .await
            .unwrap();
    assert_eq!(cursor, (Uuid::nil(), Uuid::nil()));
}
