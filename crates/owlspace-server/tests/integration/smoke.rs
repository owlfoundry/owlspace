use crate::common;
use std::{
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use owlspace_server::{
    BrowserCapabilities, BrowserCapabilityCaller, CORE_MIGRATION_LOCK_KEY, CORE_MIGRATOR,
    CapabilitiesProvider, CoreExtension, MigrationMode, ReadinessCheck, ServerBuilder,
    ServerConfig, ServerMode,
    config::{OwlAuthConfig, SecretSource, SecretValue},
    migrations::{self, MigrationError},
};
use owlspace_types::{
    ApiCapability, CliInstall, CliInstallSource, DeploymentNotice, ExtensionContextAction,
    ExtensionSurface, OrganizationBadge, SurfaceScope,
};
use serde_json::{Value, json};
use sqlx::{
    AssertSqlSafe, ConnectOptions, Connection, PgConnection, PgPool, SqlStr,
    migrate::{Migration, MigrationType, Migrator},
    postgres::{PgConnectOptions, PgPoolOptions},
};
use tower::ServiceExt;
use uuid::Uuid;

use common::postgres_empty;

const RUNTIME_ACCOUNTS_VERSION: i64 = 20_261_219_000_001;
const RUNTIME_ACCOUNT_POLICY_VERSION: i64 = 20_261_220_000_001;
const AGENT_CONVERSATIONS_VERSION: i64 = 20_261_221_000_001;
const MANAGED_PRINCIPALS_VERSION: i64 = 20_261_222_000_001;
const MULTI_ROOT_PROJECTS_VERSION: i64 = 20_261_223_110_407;
const NOTIFICATION_UNREAD_URGENCY_VERSION: i64 = 20_261_225_000_001;
const MAINTENANCE_EXTENSION_RETRIES_VERSION: i64 = 20_261_225_000_002;
const MAINTENANCE_STALLS_VERSION: i64 = 20_261_226_143_445;
const FILE_RETIREMENT_SCAN_VERSION: i64 = 20_261_226_161_036;
const ACCOUNT_ACCESS_REVISION_VERSION: i64 = 20_261_223_000_001;
const PROVIDER_SESSION_RENEWAL_VERSION: i64 = 20_261_220_000_002;
const SCOPED_FILES_VERSION: i64 = 20_261_218_000_002;
const AGENT_CONTEXT_BASELINE_VERSION: i64 = 20_261_215_000_006;
const CONNECTORS_VERSION: i64 = 20_261_215_000_007;
const VIEWER_POSTING_VERSION: i64 = 20_261_218_000_001;
const CHANNEL_TAGS_VERSION: i64 = 20_261_229_000_001;
const AGENT_FOLDERS_VERSION: i64 = 20_261_230_000_001;
const DM_VISIBILITY_VERSION: i64 = 20_261_229_000_002;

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
    assert_full_history(&admin).await;

    let mut returned = migrations::apply_and_return_connection(&inline(&url))
        .await
        .unwrap();
    let unlocked: bool = sqlx::query_scalar(
        "SELECT NOT EXISTS (SELECT FROM pg_locks WHERE locktype = 'advisory' AND pid = pg_backend_pid())",
    )
    .fetch_one(&mut returned)
    .await
    .unwrap();
    assert!(unlocked, "the reusable session must hold no advisory locks");
    let mut other = PgConnection::connect(&url).await.unwrap();
    let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
        .bind(CORE_MIGRATION_LOCK_KEY)
        .fetch_one(&mut other)
        .await
        .unwrap();
    assert!(
        acquired,
        "another session can migrate while the returned connection is open"
    );
    other.close().await.unwrap();
    returned.close().await.unwrap();

    assert_read_only_verify_policy(&admin, &reader, &role).await;
}

#[tokio::test]
async fn appended_migration_preserves_core_history_for_rolling_verification() {
    let Some((_db, url, admin)) = postgres_empty().await else {
        return;
    };
    migrations::apply(&inline(&url)).await.unwrap();
    assert_full_history(&admin).await;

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
#[expect(
    clippy::too_many_lines,
    reason = "exercise the same populated database across both schema boundaries"
)]
async fn agent_folders_upgrade_preserves_v015_inventory_and_cleanup_checkpoints() {
    let Some((_db, url, pool)) = postgres_empty().await else {
        return;
    };
    Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .filter(|m| m.version < MULTI_ROOT_PROJECTS_VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    )
    .run(&pool)
    .await
    .unwrap();
    let (org, space, owner, machine, mapped, unmapped) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO accounts (id,display_name) VALUES ($1,'Owner')")
        .bind(owner)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO organizations (id,kind,name,default_workspace_id) VALUES ($1,'fixed','Upgrade',$2)").bind(org).bind(space).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'Upgrade')")
        .bind(org)
        .bind(space)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO organization_members (organization_id,account_id,role) VALUES ($1,$2,'owner')",
    )
    .bind(org)
    .bind(owner)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO machines (organization_id,id,owner_account_id,installation_id,kind,name) VALUES ($1,$2,$3,$2,'local_daemon','Local')").bind(org).bind(machine).bind(owner).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO workspace_machines (organization_id,workspace_id,machine_id) VALUES ($1,$2,$3)").bind(org).bind(space).bind(machine).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO workspace_projects (organization_id,workspace_id,id,name) VALUES ($1,$2,$3,'Original Name'),($1,$2,$4,'Unmapped')").bind(org).bind(space).bind(mapped).bind(unmapped).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE workspaces SET default_project_id=$3 WHERE (organization_id,id)=($1,$2)")
        .bind(org)
        .bind(space)
        .bind(mapped)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO workspace_project_machines (organization_id,workspace_id,project_id,machine_id,path) VALUES ($1,$2,$3,$4,'/legacy/different-basename')").bind(org).bind(space).bind(mapped).bind(machine).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();

    Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .filter(|m| m.version <= MULTI_ROOT_PROJECTS_VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    )
    .run(&pool)
    .await
    .unwrap();
    let roots: Vec<(Uuid, Uuid, String, String, i64)> = sqlx::query_as(
        "SELECT p.id,p.primary_root_id,r.logical_name,r.match_name,p.revision FROM workspace_projects p JOIN workspace_project_roots r
           ON (p.organization_id,p.workspace_id,p.id,p.primary_root_id)=(r.organization_id,r.workspace_id,r.project_id,r.id) ORDER BY p.name",
    ).fetch_all(&pool).await.unwrap();
    assert_eq!(
        roots,
        [
            (
                mapped,
                mapped,
                "Original Name".into(),
                "Original Name".into(),
                1
            ),
            (unmapped, unmapped, "Unmapped".into(), "Unmapped".into(), 1),
        ]
    );
    let default: Uuid = sqlx::query_scalar("SELECT default_project_id FROM workspaces WHERE id=$1")
        .bind(space)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(default, mapped);

    // The rekeyed mapping can be stale, but a committed project cannot lose its primary.
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("DELETE FROM workspace_project_roots WHERE id=$1")
        .bind(mapped)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert!(
        tx.commit()
            .await
            .unwrap_err()
            .as_database_error()
            .unwrap()
            .is_foreign_key_violation()
    );
    let row: (Uuid, String) =
        sqlx::query_as("SELECT root_id,path FROM workspace_project_machines WHERE project_id=$1")
            .bind(mapped)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(row, (mapped, "/legacy/different-basename".into()));

    Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .filter(|m| m.version < AGENT_FOLDERS_VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    )
    .run(&pool)
    .await
    .unwrap();
    let prior_history: Vec<Vec<u8>> =
        sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations ORDER BY version")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(prior_history.len(), 32);
    let agent = Uuid::new_v4();
    let board = Uuid::new_v4();
    let channel = Uuid::new_v4();
    let before_idempotency = Uuid::new_v4();
    let after_idempotency = Uuid::new_v4();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO agents (organization_id,workspace_id,machine_id,id,owner_account_id,name,delivery_purposes,permissions,default_project_id,desired_runtime_config,observed_runtime_state)
        VALUES ($1,$2,$3,$4,$5,'Local Agent',ARRAY['attention'],ARRAY['read'],$6,$7,$8)")
        .bind(org).bind(space).bind(machine).bind(agent).bind(owner).bind(mapped)
        .bind(json!({"model":"preserved","workspace_directory_mode":"direct"}))
        .bind(json!({"desired_config_revision":2,"effective":{"model":"preserved","workspace_directory_mode":"direct"}}))
        .execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO principals (organization_id,workspace_id,id,kind,agent_id) VALUES ($1,$2,$3,'agent',$3)")
        .bind(org).bind(space).bind(agent).execute(&mut *tx).await.unwrap();
    let suggestions = json!([{"harness":"codex","name":"Indexed","roots":[0,1]}]);
    sqlx::query("INSERT INTO machine_project_directories (organization_id,machine_id,slot,name,path,sources)
        VALUES ($1,$2,2,'Canonical B','C:\\work\\第二','[]'),($1,$2,1,'Canonical A','/legacy/different-basename',$3)")
        .bind(org).bind(machine).bind(&suggestions).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO boards (organization_id,workspace_id,id,name,project_id) VALUES ($1,$2,$3,'Existing board',$4)")
        .bind(org).bind(space).bind(board).bind(mapped).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO channels (organization_id,workspace_id,id,kind,name,posting_policy,project_id)
        VALUES ($1,$2,$3,'public','Existing channel','writers_only',$4)",
    )
    .bind(org)
    .bind(space)
    .bind(channel)
    .bind(mapped)
    .execute(&mut *tx)
    .await
    .unwrap();
    let historical_channel = Uuid::new_v4();
    let historical_message = Uuid::new_v4();
    let historical_failure = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO channels (organization_id,workspace_id,id,kind,name,posting_policy,project_id)
        VALUES ($1,$2,$3,'public','Historical failure','writers_only',$4)",
    )
    .bind(org)
    .bind(space)
    .bind(historical_channel)
    .bind(mapped)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO channel_messages (organization_id,workspace_id,channel_id,id,seq,entry_kind,thread_epoch,author_account_id,body,mentioned_agent_ids)
        VALUES ($1,$2,$3,$4,1,'message',1,$5,'Check the project',ARRAY[$6]::uuid[])")
        .bind(org).bind(space).bind(historical_channel).bind(historical_message).bind(owner).bind(agent).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO deliveries (organization_id,workspace_id,id,machine_id,target_agent_id,purpose,input_kind,actor_kind,authorizer_account_id,correlation_id,channel_id,thread_epoch,source_kind,source_id,route_mode,project_id,state,reason,failure_channel_seq)
        VALUES ($1,$2,$3,$4,$5,'attention','explicit_mention','system',$6,$3,$7,1,'channel_message',$8,'project',$9,'failed','project_roots_unavailable',1)")
        .bind(org).bind(space).bind(historical_failure).bind(machine).bind(agent).bind(owner).bind(historical_channel).bind(historical_message).bind(mapped)
        .execute(&mut *tx).await.unwrap();
    let deadline = time::OffsetDateTime::UNIX_EPOCH + time::Duration::days(32_000);
    for state in ["offered", "receipted", "claimed"] {
        sqlx::query("INSERT INTO deliveries (organization_id,workspace_id,id,machine_id,target_agent_id,purpose,input_kind,actor_kind,authorizer_account_id,correlation_id,channel_id,thread_epoch,route_mode,project_id,state,offer_epoch,receipted_at,attempt_lease_until,claim_by,claim_generation,lease_until)
            VALUES ($1,$2,$3,$4,$5,'attention','explicit_mention','system',$6,$3,$7,1,'project',$8,$9,1,
                CASE WHEN $9 <> 'offered' THEN now() END,CASE WHEN $9='offered' THEN now() END,$10,
                CASE WHEN $9='claimed' THEN gen_random_uuid() END,CASE WHEN $9='claimed' THEN now() END)")
            .bind(org).bind(space).bind(Uuid::new_v4()).bind(machine).bind(agent).bind(owner).bind(channel).bind(mapped).bind(state).bind(deadline)
            .execute(&mut *tx).await.unwrap();
    }
    sqlx::query("INSERT INTO workspaces (organization_id,id,name,status,deleted_at,cleanup_step)
        VALUES ($1,$2,'Before idempotency','deleted',now(),52),($1,$3,'After idempotency','deleted',now(),53)")
        .bind(org).bind(before_idempotency).bind(after_idempotency).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO idempotency_records (organization_id,workspace_id,actor_account_id,operation,key,request_hash,result_id,expires_at)
        VALUES ($1,$2,$3,'upgrade-test','cursor',decode(repeat('00',32),'hex'),$2,now()+interval '1 day')")
        .bind(org).bind(before_idempotency).bind(owner).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();

    migrations::apply(&inline(&url)).await.unwrap();
    assert_full_history(&pool).await;
    let history: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT checksum FROM _sqlx_migrations WHERE version<$1 ORDER BY version",
    )
    .bind(AGENT_FOLDERS_VERSION)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(history, prior_history);
    let inventory: Vec<(String, String, Value)> =
        sqlx::query_as("SELECT name,path,sources FROM machine_folders ORDER BY slot")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        inventory,
        [
            (
                "Canonical A".into(),
                "/legacy/different-basename".into(),
                suggestions
            ),
            ("Canonical B".into(), r"C:\work\第二".into(), json!([])),
        ]
    );
    let stored: (Vec<String>, i64, Value, Value) = sqlx::query_as(
        "SELECT workspace_folders,folders_revision,desired_runtime_config,observed_runtime_state FROM agents WHERE id=$1",
    ).bind(agent).fetch_one(&pool).await.unwrap();
    assert_eq!(
        stored,
        (
            vec![],
            0,
            json!({"model":"preserved"}),
            json!({"desired_config_revision":2,"effective":{"model":"preserved"}})
        )
    );
    let cleanup: Vec<(i16, bool)> = sqlx::query_as("SELECT cleanup_step, EXISTS (SELECT 1 FROM idempotency_records r WHERE r.workspace_id=w.id)
        FROM workspaces w WHERE id IN ($1,$2) ORDER BY cleanup_step")
        .bind(before_idempotency).bind(after_idempotency).fetch_all(&pool).await.unwrap();
    assert_eq!(cleanup, [(51, true), (52, false)]);
    let attempts: Vec<(String, String, bool, bool, Option<i64>, time::OffsetDateTime)> = sqlx::query_as(
        "SELECT state,route_mode,receipted_at IS NOT NULL,offer_epoch IS NOT NULL,offered_folders_revision,claim_by FROM deliveries WHERE channel_id=$1 ORDER BY state",
    ).bind(channel).fetch_all(&pool).await.unwrap();
    assert_eq!(
        attempts,
        [
            ("claimed".into(), "local".into(), true, true, None, deadline),
            (
                "pending".into(),
                "local".into(),
                false,
                false,
                None,
                deadline
            ),
            (
                "pending".into(),
                "local".into(),
                false,
                false,
                None,
                deadline
            ),
        ]
    );
    assert_migrated_folder_failure_is_retryable(
        &url,
        org,
        space,
        historical_channel,
        historical_failure,
    )
    .await;
    let removed: bool = sqlx::query_scalar("SELECT to_regclass('workspace_projects') IS NULL AND to_regclass('workspace_project_roots') IS NULL
        AND to_regclass('workspace_project_machines') IS NULL AND NOT EXISTS (SELECT FROM information_schema.columns
            WHERE table_schema='public' AND table_name IN ('workspaces','agents','boards','cards','channels','deliveries')
              AND column_name IN ('project_id','default_project_id','route_resolution'))")
        .fetch_one(&pool).await.unwrap();
    assert!(removed);
    let valid: Vec<bool> = sqlx::query_scalar("SELECT owlspace_valid_workspace_folders(folders) FROM (VALUES
        (1,ARRAY['/Data','/data','/数据']), (2,ARRAY['/same','/same']), (3,ARRAY['/good',NULL]), (4,ARRAY[['/a'],['/b']]),
        (5,ARRAY[repeat('你',683)]), (6,ARRAY(SELECT '/f/'||x FROM generate_series(1,65) x))) AS f(position,folders) ORDER BY position")
        .fetch_all(&pool).await.unwrap();
    assert_eq!(valid, [true, false, false, false, false, false]);
}

async fn assert_migrated_folder_failure_is_retryable(
    url: &str,
    org: Uuid,
    workspace: Uuid,
    channel: Uuid,
    delivery: Uuid,
) {
    use axum::http::Method;
    use common::auth::{BROWSER, build, call, expect, registration, session};

    let (app, _) = build(ServerConfig {
        mode: ServerMode::All,
        database_url: Some(inline(url)),
        auth_local_password_enabled: true,
        auth_local_signup_enabled: true,
        ..ServerConfig::default()
    })
    .await;
    let (reader, _) = session(
        call(
            &app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("upgrade-reader@example.test"),
            None,
        )
        .await,
    )
    .await;
    let path = format!("{BROWSER}/organizations/{org}/workspaces/{workspace}/channels/{channel}");
    let snapshot = expect(
        call(&app, Method::GET, &path, Value::Null, Some(&reader)).await,
        StatusCode::OK,
    )
    .await;
    let activity = &snapshot["agent_activities"][0];
    assert_eq!(activity["delivery_id"], json!(delivery));
    assert_eq!(activity["status"], "failed");
    assert_eq!(activity["reason"], "folders_unavailable");
    assert_eq!(activity["retryable"], true);
}

#[tokio::test]
async fn connectors_migration_upgrades_the_agent_context_baseline() {
    let Some((_db, url, admin)) = postgres_empty().await else {
        return;
    };
    let previous = Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .filter(|migration| migration.version < CONNECTORS_VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    );
    previous.run(&admin).await.unwrap();
    let history = "SELECT checksum FROM _sqlx_migrations WHERE version <= $1 ORDER BY version";
    let baseline: Vec<Vec<u8>> = sqlx::query_scalar(history)
        .bind(AGENT_CONTEXT_BASELINE_VERSION)
        .fetch_all(&admin)
        .await
        .unwrap();
    let no_connector_tables: bool = sqlx::query_scalar(
        "SELECT to_regclass('connectors') IS NULL AND to_regclass('connector_tools') IS NULL",
    )
    .fetch_one(&admin)
    .await
    .unwrap();
    assert!(no_connector_tables);
    assert!(matches!(
        migrations::verify(&admin).await,
        Err(MigrationError::MissingVersion(CONNECTORS_VERSION))
    ));
    migrations::apply(&inline(&url)).await.unwrap();
    assert_full_history(&admin).await;
    assert_eq!(
        sqlx::query_scalar::<_, Vec<u8>>(history)
            .bind(AGENT_CONTEXT_BASELINE_VERSION)
            .fetch_all(&admin)
            .await
            .unwrap(),
        baseline
    );
}

#[tokio::test]
async fn provider_renewal_migration_preserves_existing_sessions_without_opt_in() {
    let Some((_db, url, admin)) = postgres_empty().await else {
        return;
    };
    let previous = Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .filter(|migration| migration.version < PROVIDER_SESSION_RENEWAL_VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    );
    previous.run(&admin).await.unwrap();
    let (account, subject, local, provider) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    sqlx::query("INSERT INTO accounts (id, display_name) VALUES ($1, 'Member')")
        .bind(account)
        .execute(&admin)
        .await
        .unwrap();
    sqlx::query("INSERT INTO identity_bindings VALUES ('project', $1, $2)")
        .bind(subject)
        .bind(account)
        .execute(&admin)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO bff_sessions (id, account_id, verifier, password_version, expires_at,
         owlauth_project_id, owlauth_subject, owlauth_app_id, provider_session_id, provider_tokens,
         provider_access_expires_at) VALUES
         ($1,$3,decode(repeat('00',32),'hex'),1,'2030-01-01',NULL,NULL,NULL,NULL,NULL,NULL),
         ($2,$3,decode(repeat('00',32),'hex'),NULL,'2030-01-01','project',$4,'app',gen_random_uuid(),
          decode('001122','hex'),'2029-01-01')",
    )
    .bind(local)
    .bind(provider)
    .bind(account)
    .bind(subject)
    .execute(&admin)
    .await
    .unwrap();
    migrations::apply(&inline(&url)).await.unwrap();
    migrations::verify(&admin).await.unwrap();
    assert_full_history(&admin).await;
    let preserved: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM bff_sessions WHERE provider_renew_after IS NULL
         AND provider_rotation_backoff_until IS NULL AND revoked_at IS NULL
         AND expires_at = '2030-01-01' AND ((id = $1 AND password_version = 1)
           OR (id = $2 AND provider_tokens = decode('001122','hex')
             AND provider_access_expires_at = '2029-01-01'))",
    )
    .bind(local)
    .bind(provider)
    .fetch_one(&admin)
    .await
    .unwrap();
    assert_eq!(preserved, 2);
}

#[tokio::test]
async fn connectors_baseline_supports_bearer_catalog_and_cascades_oauth_sessions() {
    let Some((_db, _, admin)) = common::postgres_migrated().await else {
        return;
    };
    let (org, workspace, connector, account, session) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut tx = admin.begin().await.unwrap();
    sqlx::query("INSERT INTO organizations (id,kind,name,default_workspace_id) VALUES ($1,'team','Upgrade fixture',$2)")
        .bind(org).bind(workspace).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'Workspace')")
        .bind(org)
        .bind(workspace)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO connectors (organization_id,id,scope,slug,title,endpoint_url,auth_kind,encrypted_secret)
        VALUES ($1,$2,'organization','existing','Existing','https://example.test/mcp','bearer',decode('001122','hex'))")
        .bind(org).bind(connector).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO connector_tools (organization_id,connector_id,tool_name,input_schema,schema_bytes) VALUES ($1,$2,'lookup','{}',2)")
        .bind(org).bind(connector).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO accounts (id, display_name) VALUES ($1, 'Member')")
        .bind(account)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO bff_sessions (id, account_id, verifier, password_version, expires_at)
        VALUES ($1,$2,decode(repeat('ab',32),'hex'),1,statement_timestamp() + interval '1 hour')",
    )
    .bind(session)
    .bind(account)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let preserved: bool = sqlx::query_scalar("SELECT c.auth_kind = 'bearer' AND c.status = 'ready' AND c.token_version = 0
        AND c.refresh_deadline IS NULL AND c.preset_key IS NULL AND c.encrypted_secret = decode('001122','hex')
        FROM connectors c JOIN connector_tools t ON (t.organization_id,t.connector_id) = (c.organization_id,c.id)
        WHERE (c.organization_id,c.id,t.tool_name) = ($1,$2,'lookup')")
        .bind(org).bind(connector).fetch_one(&admin).await.unwrap();
    assert!(preserved);
    let oauth: Uuid = sqlx::query_scalar("INSERT INTO connectors (organization_id,scope,slug,title,endpoint_url,auth_kind,status)
        VALUES ($1,'organization','new-oauth','OAuth','https://example.test/mcp','oauth2','needs_auth') RETURNING id")
        .bind(org).fetch_one(&admin).await.unwrap();
    sqlx::query("INSERT INTO connector_auth_flows (state_hash,organization_id,connector_id,bff_session_id,configuration_revision,expires_at,encrypted_pending)
        VALUES (decode(repeat('00',32),'hex'),$1,$2,$3,1,statement_timestamp() + interval '10 minutes',decode('ab','hex'))")
        .bind(org).bind(oauth).bind(session).execute(&admin).await.unwrap();
    let has_session_index: bool = sqlx::query_scalar(
        "SELECT to_regclass('connector_auth_flows_bff_session_idx') IS NOT NULL",
    )
    .fetch_one(&admin)
    .await
    .unwrap();
    assert!(has_session_index);
    sqlx::query("DELETE FROM bff_sessions WHERE id = $1")
        .bind(session)
        .execute(&admin)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM connector_auth_flows")
            .fetch_one(&admin)
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn core_verify_rejects_a_missing_baseline_module() {
    let Some((_db, url, admin)) = postgres_empty().await else {
        return;
    };
    let incomplete = Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .filter(|migration| migration.version != AGENT_CONTEXT_BASELINE_VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    );
    incomplete.run(&admin).await.unwrap();
    assert!(matches!(
        migrations::verify(&admin).await,
        Err(MigrationError::MissingVersion(
            AGENT_CONTEXT_BASELINE_VERSION
        ))
    ));
    migrations::apply(&inline(&url)).await.unwrap();
    assert_full_history(&admin).await;
}

#[tokio::test]
async fn agent_context_baseline_requires_organization_without_workspace() {
    let Some((_db, _, admin)) = common::postgres_migrated().await else {
        return;
    };
    let account = Uuid::new_v4();
    sqlx::query("INSERT INTO accounts (id, display_name) VALUES ($1, 'Member')")
        .bind(account)
        .execute(&admin)
        .await
        .unwrap();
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
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_owlspace-server"));
    command
        .env_clear()
        .env("OWLSPACE_MIGRATION_DATABASE_URL_FILE", secret_path)
        .env("OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED", "false")
        .env("OWLSPACE_BIND", "invalid")
        .env("OWLSPACE_MODE", "invalid")
        .env("OWLSPACE_DATABASE_URL", "ignored")
        .env("OWLSPACE_CONFIG", "ignored-config.toml")
        .args(["--migrate-only", "--config"])
        .arg(config_path);
    let output = crate::process::collect(command, Duration::from_secs(20), None)
        .await
        .expect("run migrate-only");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_full_history(&admin).await;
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
    assert_eq!(map.remove("surfaces"), Some(json!([])));
    assert!(!map.contains_key("notices"));
    assert_eq!(map.remove("auth_local_signup").unwrap(), json!(false));
    assert_eq!(map.remove("space_files_enabled").unwrap(), json!(false));
    let install = json!({"source": "cdn", "auto_upgrade": true});
    assert_eq!(map.remove("cli_install"), Some(install.clone()));
    assert_eq!(browser, shared);
    let anonymous = json_body(request(&app, "/api/browser/capabilities", false).await).await;
    assert_eq!(anonymous["surfaces"], json!([]));
    assert!(anonymous.get("notices").is_none());
    assert_eq!(anonymous["cli_install"], install);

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

async fn assert_full_history(pool: &PgPool) {
    let versions: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success ORDER BY version")
            .fetch_all(pool)
            .await
            .unwrap();
    assert_eq!(
        versions,
        [
            20_261_215_000_001,
            20_261_215_000_002,
            20_261_215_000_003,
            20_261_215_000_004,
            20_261_215_000_005,
            AGENT_CONTEXT_BASELINE_VERSION,
            CONNECTORS_VERSION,
            VIEWER_POSTING_VERSION,
            SCOPED_FILES_VERSION,
            RUNTIME_ACCOUNTS_VERSION,
            RUNTIME_ACCOUNT_POLICY_VERSION,
            PROVIDER_SESSION_RENEWAL_VERSION,
            AGENT_CONVERSATIONS_VERSION,
            MANAGED_PRINCIPALS_VERSION,
            ACCOUNT_ACCESS_REVISION_VERSION,
            MULTI_ROOT_PROJECTS_VERSION,
            NOTIFICATION_UNREAD_URGENCY_VERSION,
            MAINTENANCE_EXTENSION_RETRIES_VERSION,
            MAINTENANCE_STALLS_VERSION,
            FILE_RETIREMENT_SCAN_VERSION,
            20_261_227_000_001,
            20_261_227_000_002,
            20_261_227_000_003,
            20_261_227_000_004,
            20_261_228_000_001,
            20_261_228_000_002,
            20_261_228_000_003,
            20_261_228_000_004,
            20_261_228_000_005,
            CHANNEL_TAGS_VERSION,
            DM_VISIBILITY_VERSION,
            20_261_229_000_003,
            AGENT_FOLDERS_VERSION,
            20_261_230_000_002,
        ]
    );
    migrations::verify(pool).await.unwrap();
    assert_baseline_tables(pool).await;
    assert_baseline_columns(pool).await;
    assert_baseline_constraints_and_seed(pool).await;
}

async fn assert_baseline_tables(pool: &PgPool) {
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT tablename FROM pg_tables WHERE schemaname = 'public'")
            .fetch_all(pool)
            .await
            .unwrap();
    for table in [
        "accounts",
        "organizations",
        "organization_members",
        "workspaces",
        "principals",
        "bff_sessions",
        "personal_access_tokens",
        "oauth_clients",
        "oauth_grants",
        "oauth_grant_workspaces",
        "oauth_auth_codes",
        "oauth_tokens",
        "idempotency_records",
        "audit_events",
        "machines",
        "workspace_machines",
        "agents",
        "agent_connect_codes",
        "machine_folders",
        "machine_runtime_observations",
        "machine_runtime_slots",
        "machine_runtime_accounts",
        "runtime_device_logins",
        "ws_connections",
        "boards",
        "columns",
        "cards",
        "work_claims",
        "blocking_gates",
        "channels",
        "channel_messages",
        "viewer_posting_rate_limits",
        "space_paths",
        "space_file_versions",
        "card_artifacts",
        "attachments",
        "upload_intents",
        "workspace_usage",
        "file_maintenance_cursor",
        "workspace_event_heads",
        "workspace_events",
        "schedules",
        "schedule_runs",
        "event_triggers",
        "trigger_runs",
        "deliveries",
        "guard_counters",
        "notifications",
        "outbound_webhooks",
        "cloud_service_connections",
        "cloud_agent_bindings",
        "cloud_context_bindings",
        "cloud_delivery_runs",
        "cloud_webhook_receipts",
        "cloud_skill_mappings",
        "instruction_items",
        "delivery_context_observations",
        "memory_files",
        "skills",
        "skill_files",
        "connectors",
        "connector_tools",
        "connector_auth_flows",
        "organization_composio_configs",
    ] {
        assert!(tables.iter().any(|name| name == table), "missing {table}");
    }
    for legacy in [
        "organization_instructions",
        "personal_instructions",
        "workspace_personal_instructions",
    ] {
        assert!(!tables.iter().any(|table| table == legacy));
    }
}

async fn assert_baseline_columns(pool: &PgPool) {
    for (table, column, definition) in [
        ("accounts", "access_revision", ("bigint", "NO", Some("1"))),
        (
            "machines",
            "observed_runtime_capabilities",
            ("jsonb", "YES", None),
        ),
        ("agents", "observed_runtime_state", ("jsonb", "YES", None)),
        ("agents", "desired_runtime_config", ("jsonb", "YES", None)),
        ("machine_folders", "slot", ("smallint", "NO", None)),
        (
            "cloud_service_connections",
            "workspace_scope",
            ("text", "NO", Some("'selected_workspaces'::text")),
        ),
        (
            "cloud_context_bindings",
            "native_skills_mounted",
            ("boolean", "NO", Some("false")),
        ),
        (
            "cloud_delivery_runs",
            "a13n_skill_override",
            ("jsonb", "YES", None),
        ),
        (
            "cloud_delivery_runs",
            "turn_submit_started_at",
            ("timestamp with time zone", "YES", None),
        ),
        ("memory_files", "workspace_id", ("uuid", "YES", None)),
        ("skills", "workspace_id", ("uuid", "YES", None)),
        ("connectors", "composio_toolkit_slug", ("text", "YES", None)),
        ("connector_tools", "provider_version", ("text", "YES", None)),
        (
            "organization_composio_configs",
            "encrypted_api_key",
            ("bytea", "NO", None),
        ),
    ] {
        let (kind, nullable, default): (String, String, Option<String>) = sqlx::query_as(
            "SELECT data_type, is_nullable, column_default FROM information_schema.columns
              WHERE table_schema = 'public' AND table_name = $1 AND column_name = $2",
        )
        .bind(table)
        .bind(column)
        .fetch_one(pool)
        .await
        .unwrap_or_else(|err| panic!("missing {table}.{column}: {err}"));
        assert_eq!(
            (kind.as_str(), nullable.as_str(), default.as_deref()),
            definition,
            "{table}.{column}"
        );
    }
}

async fn assert_baseline_constraints_and_seed(pool: &PgPool) {
    let constraints: std::collections::HashMap<String, String> = sqlx::query_as(
        "SELECT conname::text, pg_get_constraintdef(oid) FROM pg_constraint
          WHERE connamespace = 'public'::regnamespace AND convalidated",
    )
    .fetch_all(pool)
    .await
    .unwrap()
    .into_iter()
    .collect();
    assert!(!constraints.contains_key("workspaces_instructions_check"));
    for table in ["workspace_machines", "agents", "boards", "columns"] {
        assert_eq!(
            constraints
                .get(&format!("{table}_instructions_check"))
                .map(String::as_str),
            Some("CHECK ((char_length(instructions) <= 32000))"),
        );
    }
    for (name, definition) in [
        (
            "machine_project_directories_slot_check",
            "CHECK ((slot >= 1))",
        ),
        (
            "cloud_context_bindings_pkey",
            "PRIMARY KEY (organization_id, workspace_id, id)",
        ),
        ("memory_files_pkey", "PRIMARY KEY (organization_id, id)"),
        ("skills_pkey", "PRIMARY KEY (organization_id, id)"),
        (
            "skill_files_pkey",
            "PRIMARY KEY (organization_id, skill_id, path)",
        ),
        (
            "skill_files_organization_id_skill_id_fkey",
            "FOREIGN KEY (organization_id, skill_id) REFERENCES skills(organization_id, id) ON DELETE CASCADE",
        ),
    ] {
        assert_eq!(
            constraints.get(name).map(String::as_str),
            Some(definition),
            "{name}"
        );
    }
    for name in [
        "organizations_default_workspace_fk",
        "workspace_machines_default_agent_fk",
        "principals_agent_fk",
        "cards_execution_assignee_fk",
        "space_paths_current_version_fk",
        "memory_files_namespace_check",
        "skills_namespace_check",
        "deliveries_transport_refusal_count_range",
        "machines_binding_retry_count_range",
        "cloud_delivery_runs_reconcile_error_count_range",
        "agent_connect_codes_auto_shape",
    ] {
        assert!(constraints.contains_key(name), "missing {name}");
    }
    let cursor: Vec<(Uuid, Uuid)> =
        sqlx::query_as("SELECT organization_id, workspace_id FROM file_maintenance_cursor")
            .fetch_all(pool)
            .await
            .unwrap();
    assert_eq!(cursor, [(Uuid::nil(), Uuid::nil())]);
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

    fn cli_install(&self) -> Option<CliInstall> {
        Some(CliInstall {
            source: CliInstallSource::Cdn,
            base_url: None,
            auto_upgrade: true,
        })
    }

    fn browser_capabilities<'a>(
        &'a self,
        caller: Option<BrowserCapabilityCaller>,
        _locale: Option<&'a str>,
        db: &'a mut PgConnection,
    ) -> Pin<Box<dyn Future<Output = BrowserCapabilities> + Send + 'a>> {
        Box::pin(async move {
            assert_eq!(
                sqlx::query_scalar::<_, String>("SHOW transaction_read_only")
                    .fetch_one(&mut *db)
                    .await
                    .unwrap(),
                "on"
            );
            if caller.is_some_and(|caller| !caller.must_change_password) {
                let organization_id =
                    sqlx::query_scalar("SELECT id FROM organizations WHERE kind = 'fixed'")
                        .fetch_one(db)
                        .await
                        .unwrap();
                BrowserCapabilities {
                    surfaces: vec![ExtensionSurface {
                        surface_id: "example".into(),
                        scope: SurfaceScope::Organization,
                        scope_id: Some(organization_id),
                        slot: "nav".into(),
                        label: "Example".into(),
                        href: "/example".into(),
                        badge: Some("New".into()),
                        badge_tone: Some("accent".into()),
                        context_actions: vec![ExtensionContextAction {
                            context: "seats".into(),
                            label: "Manage seats".into(),
                            href: "/example/seats".into(),
                        }],
                    }],
                    notices: Some(vec![DeploymentNotice {
                        notice_id: "example-notice".into(),
                        severity: "info".into(),
                        message: "Example".into(),
                        href: None,
                        dismissible: true,
                    }]),
                    organization_badges: vec![
                        OrganizationBadge {
                            organization_id,
                            label: "Example status".into(),
                            tone: Some("accent".into()),
                            action_label: Some("Details".into()),
                            action_href: Some("/example".into()),
                        },
                        OrganizationBadge {
                            organization_id,
                            label: "Read only".into(),
                            tone: None,
                            action_label: Some("Unsafe".into()),
                            action_href: Some("//outside.example/path".into()),
                        },
                    ],
                }
            } else {
                BrowserCapabilities::default()
            }
        })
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
async fn scoped_files_upgrade_preserves_workspace_pins_and_rejects_cross_drive_fks() {
    let Some((_db, url, pool)) = postgres_empty().await else {
        return;
    };
    let previous = Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .filter(|m| m.version < SCOPED_FILES_VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    );
    previous.run(&pool).await.unwrap();
    sqlx::raw_sql(r"
        BEGIN;
        INSERT INTO accounts (id,display_name) VALUES ('00000000-0000-0000-0000-000000000001','Owner');
        INSERT INTO organizations (id,kind,name,default_workspace_id)
            VALUES ('00000000-0000-0000-0000-000000000002','team','Upgrade','00000000-0000-0000-0000-000000000003');
        INSERT INTO workspaces (organization_id,id,name) SELECT '00000000-0000-0000-0000-000000000002', id::uuid, name
            FROM (VALUES ('00000000-0000-0000-0000-000000000003','First'),('00000000-0000-0000-0000-000000000004','Second')) AS dest(id,name);
        INSERT INTO workspace_usage (organization_id,workspace_id,space_files_bytes,space_files_reserved_bytes)
            SELECT organization_id,id,10,2 FROM workspaces;
        INSERT INTO space_paths (organization_id,workspace_id,path_id,canonical_path,revision)
            SELECT organization_id,id,'00000000-0000-0000-0000-000000000005','same.txt',1 FROM workspaces;
        INSERT INTO space_file_versions (organization_id,workspace_id,path_id,version_id,storage_key,size_bytes,sha256,content_type,created_by_account_id)
            SELECT organization_id,workspace_id,path_id,workspace_id,workspace_id::text,10,repeat('a',64),'text/plain','00000000-0000-0000-0000-000000000001' FROM space_paths;
        UPDATE space_paths SET current_version_id=workspace_id;
        INSERT INTO boards (organization_id,workspace_id,id,name)
            SELECT organization_id,id,id,'Upgrade' FROM workspaces;
        INSERT INTO columns (organization_id,workspace_id,board_id,id,name,category,position)
            SELECT organization_id,workspace_id,id,id,'Ready','ready',1 FROM boards;
        INSERT INTO cards (organization_id,workspace_id,id,board_id,column_id,card_number,title,position)
            SELECT organization_id,workspace_id,id,board_id,id,1,'Pinned',1 FROM columns;
        INSERT INTO card_artifacts (organization_id,workspace_id,card_id,id,path_id,version_id,title)
            SELECT c.organization_id,c.workspace_id,c.id,c.id,p.path_id,p.current_version_id,'Artifact'
            FROM cards c JOIN space_paths p USING (organization_id,workspace_id);
        COMMIT;").execute(&pool).await.unwrap();
    migrations::apply(&inline(&url)).await.unwrap();
    assert_full_history(&pool).await;
    let counts: (i64,i64,i64,i64) = sqlx::query_as("SELECT space_files_bytes,space_files_reserved_bytes,
        (SELECT count(*) FROM card_artifacts a JOIN space_file_versions v USING (organization_id,workspace_id,path_id,version_id)),
        (SELECT count(DISTINCT path_id) FROM space_paths WHERE scope='workspace' AND ns_id=workspace_id)
        FROM organization_file_usage").fetch_one(&pool).await.unwrap();
    assert_eq!(counts, (20, 4, 2, 1));
    for statement in [
        "INSERT INTO space_paths (organization_id,scope,path_id,canonical_path,current_version_id)
            SELECT organization_id,'organization',path_id,canonical_path,current_version_id FROM space_paths ORDER BY workspace_id LIMIT 1",
        "INSERT INTO space_file_versions (organization_id,scope,path_id,version_id,storage_key,size_bytes,sha256,content_type,created_by_account_id)
            SELECT organization_id,'organization',path_id,version_id,'cross-drive',size_bytes,sha256,content_type,created_by_account_id
            FROM space_file_versions ORDER BY workspace_id LIMIT 1",
        "UPDATE card_artifacts a SET version_id=(SELECT max(workspace_id::text)::uuid FROM space_paths) WHERE a.workspace_id=(SELECT min(workspace_id::text)::uuid FROM space_paths)",
    ] {
        let error = sqlx::query(statement).execute(&pool).await.unwrap_err();
        assert!(error.as_database_error().unwrap().is_foreign_key_violation(), "{error}");
    }
}

#[tokio::test]
async fn agent_conversations_upgrade_preserves_old_channels_and_messages() {
    let Some((_db, url, pool)) = postgres_empty().await else {
        return;
    };
    Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .filter(|m| m.version < AGENT_CONVERSATIONS_VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    )
    .run(&pool)
    .await
    .unwrap();
    sqlx::raw_sql("BEGIN;
        INSERT INTO accounts (id,display_name) VALUES ('00000000-0000-0000-0000-000000000001','Owner');
        INSERT INTO organizations (id,kind,name,default_workspace_id)
            VALUES ('00000000-0000-0000-0000-000000000002','team','Upgrade','00000000-0000-0000-0000-000000000003');
        INSERT INTO workspaces (organization_id,id,name) SELECT id,default_workspace_id,'Existing' FROM organizations;
        INSERT INTO channels (organization_id,workspace_id,id,kind,name,posting_policy,thread_epoch,revision)
            SELECT organization_id,id,id,'public','general','all_members',3,7 FROM workspaces;
        INSERT INTO channel_messages (organization_id,workspace_id,channel_id,id,seq,entry_kind,thread_epoch,author_account_id,body)
            SELECT organization_id,workspace_id,id,id,11,'message',thread_epoch,'00000000-0000-0000-0000-000000000001','Prior post' FROM channels;
        COMMIT;").execute(&pool).await.unwrap();
    migrations::apply(&inline(&url)).await.unwrap();
    assert_full_history(&pool).await;
    let count:i64 = sqlx::query_scalar("SELECT count(*) FROM channels c JOIN channel_messages m
        ON (c.organization_id,c.workspace_id,c.id,c.thread_epoch)=(m.organization_id,m.workspace_id,m.channel_id,m.thread_epoch)
        WHERE c.thread_epoch=3 AND c.revision=7 AND m.seq=11 AND m.body='Prior post'
        AND c.tags = ARRAY[]::text[]
        AND c.default_response_agent_id IS NULL AND c.default_response_revision IS NULL
        AND m.default_response_revision IS NULL AND m.reply_to_message_id IS NULL").fetch_one(&pool).await.unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn extension_factory_uses_verified_pool_and_capability_discovery_does_not_lock_account() {
    use axum::http::Method;
    use common::auth::{PASSWORD, call, login};
    use owlspace_server::jobs::{JobFuture, MaintenanceHook, MaintenanceHookResult};

    struct PoolHook(Arc<PgPool>);
    impl MaintenanceHook for PoolHook {
        fn run<'a>(&'a self, _: &'a PgPool, _: u32) -> JobFuture<'a, MaintenanceHookResult> {
            Box::pin(async move {
                sqlx::query("SELECT 1").execute(self.0.as_ref()).await?;
                Ok(MaintenanceHookResult::default())
            })
        }
    }

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (report_pool, receive_pool) = tokio::sync::oneshot::channel();
    let app = ServerBuilder::single_organization(ServerConfig {
        mode: ServerMode::All,
        database_url: Some(inline(&url)),
        auth_local_password_enabled: true,
        bootstrap_admin_email: Some("capabilities@example.test".into()),
        bootstrap_admin_password: Some(inline(PASSWORD)),
        ..ServerConfig::default()
    })
    .with_extension_factory(|context| async move {
        migrations::verify(&context.pool).await?;
        let pool = Arc::new(context.pool);
        report_pool.send(Arc::downgrade(&pool)).unwrap();
        Ok(CoreExtension {
            capabilities: Some(Arc::new(ExtensionCapabilities)),
            maintenance_hooks: vec![Arc::new(PoolHook(pool))],
            ..CoreExtension::default()
        })
    })
    .build()
    .await
    .unwrap();
    let weak = receive_pool.await.unwrap();
    assert!(weak.upgrade().is_some());
    let (session, body) = login(&app, "capabilities@example.test", PASSWORD).await;
    let account = Uuid::parse_str(body["account_id"].as_str().unwrap()).unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM accounts WHERE id=$1 FOR NO KEY UPDATE")
        .bind(account)
        .execute(&mut *tx)
        .await
        .unwrap();
    let discover = |browser| {
        call(
            &app,
            Method::GET,
            "/api/browser/capabilities",
            Value::Null,
            browser,
        )
    };
    assert!(
        json_body(discover(None).await)
            .await
            .get("organization_badges")
            .is_none()
    );
    let response = tokio::time::timeout(Duration::from_secs(2), discover(Some(&session)))
        .await
        .expect("a read snapshot must not wait on the account writer");
    let browser = json_body(response).await;
    assert_eq!(browser["surfaces"][0]["surface_id"], "example");
    assert_eq!(browser["surfaces"][0]["badge"], "New");
    assert_eq!(browser["surfaces"][0]["badge_tone"], "accent");
    assert_eq!(browser["notices"][0]["notice_id"], "example-notice");
    assert_eq!(browser["organization_badges"][0]["label"], "Example status");
    assert_eq!(browser["organization_badges"][0]["tone"], "accent");
    assert_eq!(browser["organization_badges"][0]["action_label"], "Details");
    assert_eq!(browser["organization_badges"][0]["action_href"], "/example");
    assert_eq!(browser["organization_badges"][1]["label"], "Read only");
    assert!(
        browser["organization_badges"][1]
            .get("action_label")
            .is_none()
    );
    assert!(
        browser["organization_badges"][1]
            .get("action_href")
            .is_none()
    );
    tx.rollback().await.unwrap();
    sqlx::query("UPDATE bff_sessions SET revoked_at=clock_timestamp() WHERE account_id=$1")
        .bind(account)
        .execute(&pool)
        .await
        .unwrap();
    let revoked = json_body(discover(Some(&session)).await).await;
    assert_eq!(revoked["surfaces"], json!([]));
    assert!(revoked.get("notices").is_none());
    assert!(revoked.get("organization_badges").is_none());
    drop(app);
    assert!(
        weak.upgrade().is_none(),
        "router and hook must not retain a cycle"
    );
}

#[tokio::test]
async fn maintenance_stalls_upgrade_preserves_an_open_pass_and_existing_hook_retries() {
    let Some((_db, url, pool)) = postgres_empty().await else {
        return;
    };
    Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .filter(|m| m.version < MAINTENANCE_STALLS_VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    )
    .run(&pool)
    .await
    .unwrap();
    let retries = json!({"17": "2026-12-26T22:00:00Z"});
    // Preserve the historical Extensions bit and the serialized RetryAt time.
    sqlx::query(
        "UPDATE maintenance_pass SET cutoff_at=statement_timestamp(),
        remaining_kinds=262144,extension_retries=$1 WHERE singleton",
    )
    .bind(&retries)
    .execute(&pool)
    .await
    .unwrap();

    migrations::apply(&inline(&url)).await.unwrap();
    assert_full_history(&pool).await;
    let pass: (bool, i32, Value, Value, Value, bool) = sqlx::query_as(
        "SELECT cutoff_at IS NOT NULL, remaining_kinds, extension_retries,
                kind_stalls, extension_stalls, replay_progress FROM maintenance_pass WHERE singleton",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pass, (true, 262_144, retries, json!({}), json!({}), false));
    let queues: Vec<String> = sqlx::query_scalar(
        "SELECT queue FROM due_scan_cursors
        WHERE queue IN ('carrier-expiry','file-retirement','notifications') AND generation=0 ORDER BY queue",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        queues,
        ["carrier-expiry", "file-retirement", "notifications"]
    );
}

#[tokio::test]
async fn push_urgency_index_installs_and_matches_the_top_unread_query_on_pg17() {
    const INDEX: &str = "notifications_unread_anchor_urgency_idx";
    let Some((_db, _url, empty)) = postgres_empty().await else {
        return;
    };
    CORE_MIGRATOR.run(&empty).await.unwrap();
    let installed: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
        .bind(INDEX)
        .fetch_one(&empty)
        .await
        .unwrap();
    assert!(installed);

    let (_db, url, upgrade) = postgres_empty().await.unwrap();
    let previous = Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .filter(|m| m.version <= MULTI_ROOT_PROJECTS_VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    );
    previous.run(&upgrade).await.unwrap();
    sqlx::raw_sql("BEGIN;
        INSERT INTO accounts (id,display_name) VALUES ('00000000-0000-0000-0000-000000000001','Owner');
        INSERT INTO organizations (id,kind,name,default_workspace_id)
            VALUES ('00000000-0000-0000-0000-000000000002','team','Upgrade','00000000-0000-0000-0000-000000000003');
        INSERT INTO workspaces (organization_id,id,name) SELECT id,default_workspace_id,'Existing' FROM organizations;
        INSERT INTO notifications (id,organization_id,workspace_id,recipient_account_id,category,reason,anchor_kind,anchor_id,source_kind,source_id,read_at)
            SELECT gen_random_uuid(),w.organization_id,w.id,'00000000-0000-0000-0000-000000000001',
                CASE n WHEN 1 THEN 'mention' WHEN 2 THEN 'needs_action' ELSE 'update' END,
                'test','card',w.id,'test',gen_random_uuid(),CASE WHEN n>100 THEN clock_timestamp() END
            FROM workspaces w CROSS JOIN generate_series(1,10000) n;
        COMMIT;").execute(&upgrade).await.unwrap();
    migrations::apply(&inline(&url)).await.unwrap();
    assert_full_history(&upgrade).await;
    sqlx::query("ANALYZE notifications")
        .execute(&upgrade)
        .await
        .unwrap();
    let explain: Vec<String> = sqlx::query_scalar("EXPLAIN (ANALYZE, COSTS OFF)
        SELECT u.category FROM (VALUES (
            '00000000-0000-0000-0000-000000000002'::uuid,
            '00000000-0000-0000-0000-000000000003'::uuid,
            '00000000-0000-0000-0000-000000000001'::uuid, 'card'::text,
            '00000000-0000-0000-0000-000000000003'::uuid
        )) AS k(org,workspace,account,kind,anchor) LEFT JOIN LATERAL (
            SELECT n.category FROM notifications n
            WHERE (n.organization_id,n.workspace_id,n.recipient_account_id,n.anchor_kind,n.anchor_id)
                = (k.org,k.workspace,k.account,k.kind,k.anchor)
                AND n.read_at IS NULL AND n.archived_at IS NULL AND n.resolved_at IS NULL
            ORDER BY CASE n.category WHEN 'needs_action' THEN 4 WHEN 'mention' THEN 3 WHEN 'system' THEN 2 ELSE 1 END DESC
            LIMIT 1
        ) u ON true").fetch_all(&upgrade).await.unwrap();
    let explain = explain.join("\n");
    println!("{explain}");
    assert!(explain.contains(INDEX), "{explain}");
    assert!(!explain.contains("Sort"), "{explain}");
}

#[tokio::test]
async fn wave3_expand_migrations_preserve_legacy_rows_without_inventing_state() {
    let Some((_db, url, pool)) = postgres_empty().await else {
        return;
    };
    Migrator::with_migrations(
        CORE_MIGRATOR
            .iter()
            .filter(|m| m.version <= FILE_RETIREMENT_SCAN_VERSION)
            .cloned()
            .collect::<Vec<_>>(),
    )
    .run(&pool)
    .await
    .unwrap();
    let (account, organization, workspace, machine, enrollment, webhook) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO accounts (id,display_name) VALUES ($1,'Legacy')")
        .bind(account)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO organizations (id,kind,name,default_workspace_id) VALUES ($1,'team','Legacy',$2)")
        .bind(organization).bind(workspace).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'Legacy')")
        .bind(organization)
        .bind(workspace)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO organization_members (organization_id,account_id,role) VALUES ($1,$2,'owner')",
    )
    .bind(organization)
    .bind(account)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO machines (organization_id,id,owner_account_id,installation_id,kind,name) VALUES ($1,$2,$3,$2,'local_daemon','Legacy')")
        .bind(organization).bind(machine).bind(account).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO enrollments (id,organization_id,account_id,kind,verifier,expires_at,consumed_at)
        VALUES ($1,$2,$3,'local_daemon',$4,clock_timestamp()+interval '1 minute',clock_timestamp())")
        .bind(enrollment).bind(organization).bind(account).bind([0_u8;32].as_slice()).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO outbound_webhooks (id,organization_id,url,signing_secret_envelope,event_types)
        VALUES ($1,$2,'https://example.test',$3,ARRAY['card.created'])",
    )
    .bind(webhook)
    .bind(organization)
    .bind([0_u8; 61].as_slice())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    migrations::apply(&inline(&url)).await.unwrap();
    assert_full_history(&pool).await;
    let unchanged: (bool, bool, bool, bool) = sqlx::query_as("SELECT
        (SELECT retired_at IS NULL FROM machines WHERE id=$1),
        (SELECT redeemed_machine_id IS NULL AND consumed_at IS NOT NULL FROM enrollments WHERE id=$2),
        (SELECT target_workspace_ids IS NULL AND scope_key=ARRAY[$4::uuid] FROM outbound_webhooks WHERE id=$3),
        (SELECT avatar_bytes IS NULL AND avatar_mime IS NULL AND avatar_sha256 IS NULL FROM accounts WHERE id=$5)")
        .bind(machine).bind(enrollment).bind(webhook).bind(organization).bind(account).fetch_one(&pool).await.unwrap();
    assert_eq!(unchanged, (true, true, true, true));
}
