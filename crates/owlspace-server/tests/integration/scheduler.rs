use crate::common;
use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use common::postgres_migrated;
use owlspace_server::{
    BuiltServer, NEXT_WAKE_AT_HEADER, SchedulerMode, ServerBuilder, ServerConfig, ServerMode,
    config::{SecretSource, SecretValue},
    jobs::{
        DueJobHook, DueJobOutcome, JobError, JobFuture, MaintenanceHook, MaintenanceHookResult,
    },
    record_next_wake_at,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};
use tokio::{
    sync::{Notify, mpsc, watch},
    time::timeout,
};
use tower::ServiceExt;
use uuid::Uuid;

const TICK: &str = "/internal/jobs/tick";
const MAINTENANCE: &str = "/internal/jobs/maintenance";
const SECRET: &str = "Bearer scheduler-test-canary";
const TIMEOUT: Duration = Duration::from_secs(5);
const IDLE_WINDOW: Duration = Duration::from_millis(70);

fn config(url: String) -> ServerConfig {
    ServerConfig {
        mode: ServerMode::Core,
        database_url: Some(secret(url)),
        maintenance_interval: None,
        ..ServerConfig::default()
    }
}

fn secret(value: impl Into<String>) -> SecretSource {
    SecretSource::Inline(SecretValue::new(value.into()))
}

async fn call(
    app: &Router,
    path: &str,
    authorization: Option<&str>,
    body: &'static str,
) -> Response {
    let mut request = Request::post(path);
    if let Some(authorization) = authorization {
        request = request.header(header::AUTHORIZATION, authorization);
    }
    app.clone()
        .oneshot(request.body(Body::from(body)).unwrap())
        .await
        .unwrap()
}

async fn json_body(response: Response) -> Value {
    let body = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
    serde_json::from_slice(&body).unwrap()
}

#[tokio::test]
async fn job_routes_are_private_and_external_owns_no_core_timers() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let config = config(url);
    let local = ServerBuilder::single_organization(config.clone())
        .build_server()
        .await
        .unwrap();
    assert!(local.scheduler.is_some() && local.drain_worker.is_some());
    let (passes, mut observed) = mpsc::unbounded_channel();
    setup_jobs(&pool).await;
    let external = ServerBuilder::single_organization(ServerConfig {
        mode: ServerMode::Core,
        scheduler: SchedulerMode::External,
        internal_shared_secret: Some(secret("scheduler-test-canary")),
        scheduler_max_wait: Some(Duration::from_millis(1)),
        maintenance_interval: Some(Duration::from_millis(1)),
        ..config
    })
    .with_due_job_hook(TestJobs(Some(passes)))
    .build_server()
    .await
    .unwrap();
    assert!(external.scheduler.is_none() && external.drain_worker.is_none());
    assert!(observed.try_recv().is_err());

    for path in [TICK, MAINTENANCE] {
        assert_eq!(
            call(&local.router, path, None, "{}").await.status(),
            StatusCode::NOT_FOUND
        );
        for unauthorized in [
            None,
            Some("Bearer wrong"),
            Some("Basic scheduler-test-canary"),
            Some("Bearer scheduler-test-canary extra"),
        ] {
            let response = call(&external.router, path, unauthorized, "invalid json").await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(response.headers()[header::WWW_AUTHENTICATE], "Bearer");
        }
        for invalid in ["invalid json", r#"{"max_batch_size":0}"#] {
            assert_eq!(
                call(&external.router, path, Some(SECRET), invalid)
                    .await
                    .status(),
                StatusCode::BAD_REQUEST
            );
        }
        for (request, expected_batch) in [
            ("", 100),
            ("null", 100),
            (r#"{"max_batch_size":4000}"#, 1000),
        ] {
            let response = call(&external.router, path, Some(SECRET), request).await;
            assert_eq!(response.status(), StatusCode::OK);
            assert!(!response.headers().contains_key(NEXT_WAKE_AT_HEADER));
            assert_eq!(
                json_body(response).await,
                json!({"processed": 0, "next_wake_at": null})
            );
            if path == TICK {
                assert_eq!(receive(&mut observed).await.0, expected_batch);
            } else {
                assert!(observed.try_recv().is_err());
            }
        }
    }
    let gateway = ServerBuilder::single_organization(ServerConfig {
        mode: ServerMode::Gateway,
        scheduler: SchedulerMode::External,
        database_url: Some(SecretSource::File("/not-readable-for-gateway".into())),
        ..ServerConfig::default()
    })
    .build_server()
    .await
    .unwrap();
    assert!(gateway.scheduler.is_none() && gateway.jobs.is_none());
    assert_eq!(
        call(&gateway.router, TICK, Some(SECRET), "").await.status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn all_keeps_scheduling_in_process_and_blocks_public_ticks() {
    let Some((_db, url, _pool)) = postgres_migrated().await else {
        return;
    };
    let all = ServerBuilder::single_organization(ServerConfig {
        mode: ServerMode::All,
        ..config(url)
    })
    .build_server()
    .await
    .unwrap();
    assert!(all.scheduler.is_some() && all.private_router.is_none());
    assert_eq!(
        call(&all.router, TICK, Some(SECRET), "").await.status(),
        StatusCode::NOT_FOUND
    );
}

async fn setup_jobs(pool: &PgPool) {
    sqlx::query("CREATE TABLE test_jobs (id uuid PRIMARY KEY, wake_at timestamptz NOT NULL)")
        .execute(pool)
        .await
        .unwrap();
}

async fn insert_job(pool: &PgPool, deadline: OffsetDateTime) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO test_jobs (id, wake_at) VALUES ($1, $2)")
        .bind(Uuid::new_v4())
        .bind(deadline)
        .execute(pool)
        .await?;
    Ok(())
}

struct TestJobs(Option<mpsc::UnboundedSender<(u32, DueJobOutcome)>>);

impl DueJobHook for TestJobs {
    fn run<'a>(&'a self, pool: &'a PgPool, batch: u32) -> JobFuture<'a, DueJobOutcome> {
        Box::pin(async move {
            let processed = sqlx::query(
                "WITH due AS (SELECT id FROM test_jobs
                WHERE wake_at <= clock_timestamp() ORDER BY wake_at LIMIT $1 FOR UPDATE SKIP LOCKED)
                DELETE FROM test_jobs j USING due WHERE j.id = due.id",
            )
            .bind(i64::from(batch))
            .execute(pool)
            .await?
            .rows_affected();
            let next_wake: Option<OffsetDateTime> =
                sqlx::query_scalar("SELECT min(wake_at) FROM test_jobs")
                    .fetch_one(pool)
                    .await?;
            let outcome = DueJobOutcome {
                processed,
                next_wake_at: next_wake,
            };
            if let Some(observed) = &self.0 {
                let _ = observed.send((batch, outcome));
            }
            Ok(outcome)
        })
    }
}

struct FailingHook;

impl DueJobHook for FailingHook {
    fn run<'a>(&'a self, pool: &'a PgPool, _: u32) -> JobFuture<'a, DueJobOutcome> {
        Box::pin(async move {
            sqlx::query("SELECT * FROM unavailable_extension")
                .execute(pool)
                .await?;
            Ok(DueJobOutcome::default())
        })
    }
}

#[derive(Default)]
struct FailOnce(std::sync::atomic::AtomicBool);

impl MaintenanceHook for FailOnce {
    fn run<'a>(&'a self, _: &'a PgPool, _: u32) -> JobFuture<'a, MaintenanceHookResult> {
        Box::pin(async {
            if self.0.swap(true, std::sync::atomic::Ordering::Relaxed) {
                Ok(MaintenanceHookResult::default())
            } else {
                Err(JobError::HookFailed)
            }
        })
    }
}

struct EnqueueOnMaintenance(OffsetDateTime);

impl MaintenanceHook for EnqueueOnMaintenance {
    fn run<'a>(&'a self, pool: &'a PgPool, _: u32) -> JobFuture<'a, MaintenanceHookResult> {
        Box::pin(async move {
            insert_job(pool, self.0).await?;
            Ok(MaintenanceHookResult {
                processed: 1,
                ..MaintenanceHookResult::default()
            })
        })
    }
}

async fn receive<T>(receiver: &mut mpsc::UnboundedReceiver<T>) -> T {
    timeout(TIMEOUT, receiver.recv())
        .await
        .expect("job pass completed")
        .expect("hook still registered")
}

#[tokio::test]
async fn maintenance_isolates_hook_errors_and_sweeps_new_due_work() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    setup_jobs(&pool).await;
    let future = (OffsetDateTime::now_utc() + time::Duration::seconds(10))
        .replace_nanosecond(0)
        .unwrap();
    let (passes, mut observed) = mpsc::unbounded_channel();
    let app = ServerBuilder::single_organization(config(url))
        .with_due_job_hook(FailingHook)
        .with_due_job_hook(TestJobs(Some(passes)))
        .with_maintenance_hook(FailOnce::default())
        .with_maintenance_hook(EnqueueOnMaintenance(future))
        .build_server()
        .await
        .unwrap();
    let jobs = app.jobs.unwrap();
    let before = OffsetDateTime::now_utc();
    let backoff = jobs.run_due_jobs(Some(7)).await.unwrap();
    assert_eq!(receive(&mut observed).await.0, 7);
    let deadline = backoff.next_wake_at.unwrap();
    assert!(deadline >= before + time::Duration::seconds(30));
    assert!(deadline <= OffsetDateTime::now_utc() + time::Duration::seconds(30));

    let result = jobs.run_maintenance(Some(3)).await.unwrap();
    assert_eq!(result.processed, 1);
    assert!(result.next_wake_at.is_some_and(|wake| wake < future));
    assert!(observed.try_recv().is_err());
    let maintenance_retry: OffsetDateTime =
        sqlx::query_scalar("SELECT ready_at FROM maintenance_pass")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        jobs.run_due_jobs(Some(3)).await.unwrap().next_wake_at,
        Some(maintenance_retry.min(future))
    );
    assert_eq!(
        receive(&mut observed).await,
        (
            3,
            DueJobOutcome {
                processed: 0,
                next_wake_at: Some(future)
            }
        )
    );

    // The failed hook retries in the same window; the successful hook is not rerun.
    elapse_extension_retry(&pool).await;
    assert_eq!(jobs.run_maintenance(Some(3)).await.unwrap().processed, 0);

    // A Core pruning failure reaches the caller with the maintenance retry wake,
    // without executing the independent due hook.
    sqlx::query("ALTER TABLE invites RENAME TO unavailable_invites")
        .execute(&pool)
        .await
        .unwrap();
    next_maintenance_window(&pool).await;
    let before = OffsetDateTime::now_utc();
    let Err(JobError::MaintenanceSlice {
        source,
        next_wake_at,
    }) = jobs.run_maintenance(None).await
    else {
        panic!("Core storage failure should preserve its retry deadline");
    };
    assert!(matches!(*source, JobError::Database(_)));
    assert!((before..=OffsetDateTime::now_utc()).contains(&next_wake_at));
    // The healthy producer needs a due tick immediately. The failing kind's
    // retry remains separate from that committed wake.
    let retry_at: OffsetDateTime = sqlx::query_scalar("SELECT ready_at FROM maintenance_pass")
        .fetch_one(&pool)
        .await
        .unwrap();
    let first_retry = time::Duration::seconds(5);
    assert!((before + first_retry..=OffsetDateTime::now_utc() + first_retry).contains(&retry_at));
    assert!(observed.try_recv().is_err());
}

#[tokio::test]
async fn replacement_core_recovers_persisted_bounded_due_work_at_startup() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    setup_jobs(&pool).await;
    let config = config(url);
    let old = ServerBuilder::single_organization(config.clone())
        .with_due_job_hook(TestJobs(None))
        .build_server()
        .await
        .unwrap();
    let past = OffsetDateTime::now_utc() - time::Duration::seconds(1);
    for _ in 0..3 {
        insert_job(&pool, past).await.unwrap();
    }
    let partial = old
        .jobs
        .as_ref()
        .unwrap()
        .run_due_jobs(Some(1))
        .await
        .unwrap();
    assert_eq!(partial.processed, 1);
    assert!(
        partial
            .next_wake_at
            .is_some_and(|when| when <= OffsetDateTime::now_utc())
    );
    drop(old);

    let (passes, mut observed) = mpsc::unbounded_channel();
    let extension_pool = pool.clone();
    let new = ServerBuilder::single_organization(config)
        .with_due_job_hook(TestJobs(Some(passes)))
        .with_extension_routes(move |_| {
            Router::new().route(
                "/extension/jobs",
                post(move || async move {
                    insert_job(&extension_pool, past).await.unwrap();
                    let mut response = StatusCode::CREATED.into_response();
                    record_next_wake_at(
                        &mut response,
                        past.to_offset(UtcOffset::from_hms(5, 30, 0).unwrap()),
                    );
                    response
                }),
            )
        })
        .build_server()
        .await
        .unwrap();
    let (shutdown, signal) = watch::channel(());
    let running = new.scheduler.unwrap().spawn(signal);
    assert_eq!(
        receive(&mut observed).await.1,
        DueJobOutcome {
            processed: 2,
            next_wake_at: None
        }
    );
    assert!(
        timeout(IDLE_WINDOW, observed.recv()).await.is_err(),
        "idle scheduler must not scan"
    );
    let response = call(&new.router, "/extension/jobs", None, "").await;
    assert_eq!(response.status(), StatusCode::CREATED);
    assert!(response.headers().contains_key(NEXT_WAKE_AT_HEADER));
    assert_eq!(
        receive(&mut observed).await.1,
        DueJobOutcome {
            processed: 1,
            next_wake_at: None
        }
    );
    shutdown.send(()).unwrap();
    timeout(TIMEOUT, running).await.unwrap().unwrap();
}

struct FirstPassGate {
    started: Arc<Notify>,
    release: Arc<Notify>,
    deadline: Option<OffsetDateTime>,
}

impl DueJobHook for FirstPassGate {
    fn run<'a>(&'a self, _: &'a PgPool, _: u32) -> JobFuture<'a, DueJobOutcome> {
        Box::pin(async move {
            self.started.notify_one();
            self.release.notified().await;
            Ok(DueJobOutcome {
                processed: 0,
                next_wake_at: self.deadline,
            })
        })
    }
}

#[tokio::test]
async fn earlier_committed_extension_deadline_survives_an_in_flight_tick() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    setup_jobs(&pool).await;
    let config = config(url);
    for later_result in [
        None,
        Some(OffsetDateTime::now_utc() + time::Duration::hours(1)),
    ] {
        let (passes, mut observed) = mpsc::unbounded_channel();
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let past = (OffsetDateTime::now_utc() - time::Duration::seconds(5))
            .replace_nanosecond(0)
            .unwrap();
        let handler_pool = pool.clone();
        // First read the durable queue, then pause that tick before it can return its result.
        let BuiltServer {
            router, scheduler, ..
        } = ServerBuilder::single_organization(config.clone())
            .with_due_job_hook(TestJobs(Some(passes)))
            .with_due_job_hook(FirstPassGate {
                started: started.clone(),
                release: release.clone(),
                deadline: later_result,
            })
            .with_extension_routes(move |_| {
                Router::new().route(
                    "/extension/jobs",
                    post(move || async move {
                        insert_job(&handler_pool, past).await.unwrap();
                        let mut response = StatusCode::CREATED.into_response();
                        record_next_wake_at(&mut response, past + time::Duration::minutes(15));
                        record_next_wake_at(
                            &mut response,
                            past.to_offset(UtcOffset::from_hms(5, 30, 0).unwrap()),
                        );
                        record_next_wake_at(&mut response, past + time::Duration::minutes(1));
                        response
                    }),
                )
            })
            .build_server()
            .await
            .unwrap();
        let (shutdown, signal) = watch::channel(());
        let running = scheduler.unwrap().spawn(signal);
        assert_eq!(receive(&mut observed).await.1, DueJobOutcome::default());
        timeout(TIMEOUT, started.notified()).await.unwrap();
        let response = call(&router, "/extension/jobs", None, "").await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let wake = response.headers()[NEXT_WAKE_AT_HEADER].to_str().unwrap();
        assert!(wake.ends_with('Z'));
        assert_eq!(OffsetDateTime::parse(wake, &Rfc3339).unwrap(), past);
        release.notify_one();
        assert_eq!(
            receive(&mut observed).await.1,
            DueJobOutcome {
                processed: 1,
                next_wake_at: None
            }
        );
        timeout(TIMEOUT, started.notified()).await.unwrap();
        shutdown.send(()).unwrap();
        release.notify_one();
        timeout(TIMEOUT, running).await.unwrap().unwrap();
    }
}

pub(super) async fn next_maintenance_window(pool: &PgPool) {
    let reset = sqlx::query(
        "UPDATE maintenance_pass SET next_start_at=statement_timestamp() WHERE cutoff_at IS NULL",
    )
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(
        reset.rows_affected(),
        1,
        "previous maintenance window drained"
    );
}

async fn elapse_extension_retry(pool: &PgPool) {
    let result = sqlx::query(
        "UPDATE maintenance_pass SET ready_at=clock_timestamp(), extension_retries=$1
         WHERE extension_retries ? '0'",
    )
    .bind(sqlx::types::Json(std::collections::BTreeMap::from([(
        0,
        OffsetDateTime::now_utc() - time::Duration::seconds(1),
    )])))
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(result.rows_affected(), 1, "first hook has a pending retry");
}

pub(super) async fn ready_maintenance_retry(pool: &PgPool) {
    sqlx::query(
        "UPDATE maintenance_pass SET ready_at=statement_timestamp(), kind_stalls=COALESCE(
           (SELECT jsonb_object_agg(key,jsonb_set(value,'{retry_at}',$1)) FROM jsonb_each(kind_stalls)), '{}'::jsonb)
         WHERE cutoff_at IS NOT NULL",
    )
    .bind(sqlx::types::Json(OffsetDateTime::now_utc() - time::Duration::seconds(1)))
    .execute(pool)
    .await
    .unwrap();
}

async fn seed_cleanup_organization(pool: &PgPool) -> (Uuid, Uuid, Uuid) {
    let account = Uuid::new_v4();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO accounts (id, email, display_name) VALUES ($1, 'test@example.test', 'Test')",
    )
    .bind(account)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO local_credentials (account_id, email, password_hash) VALUES ($1, 'test@example.test', '$argon2id$test')")
        .bind(account).execute(&mut *tx).await.unwrap();
    let authority =
        owlspace_server::authority::Authority::new(owlspace_types::TenancyMode::SingleOrganization);
    let org = authority
        .bootstrap_single(&mut tx, account, "Test")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    (account, org.organization_id, org.default_workspace_id)
}

async fn insert_simple_expiries(pool: &PgPool, account: Uuid, org: Uuid) {
    // Two expired rows per family, with separate expiry timestamps so order is observable.
    sqlx::query("INSERT INTO bff_sessions (id, account_id, verifier, password_version, expires_at)
          SELECT gen_random_uuid(), $1, decode(repeat('00', 32), 'hex'), 1, clock_timestamp() + hours * interval '1 hour'
          FROM (VALUES (-2), (-1), (1)) AS offsets(hours)")
        .bind(account).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO idempotency_records (organization_id, actor_account_id, operation, key, request_hash, result_id, expires_at)
          SELECT $1, $2, 'test', hours::text, decode(repeat('00', 32), 'hex'), gen_random_uuid(), clock_timestamp() + hours * interval '1 hour'
          FROM (VALUES (-2), (-1), (1)) AS offsets(hours)")
        .bind(org).bind(account).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO password_reset_tokens (id, account_id, verifier, password_version, expires_at, consumed_at)
          SELECT gen_random_uuid(), $1, decode(repeat('00', 32), 'hex'), 1, clock_timestamp() + hours * interval '1 hour',
                 CASE WHEN hours = 1 THEN clock_timestamp() END
          FROM (VALUES (-2), (1), (2)) AS offsets(hours)")
        .bind(account).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO invites (organization_id, id, verifier, role, expires_at)
          SELECT $1, gen_random_uuid(), sha256(hours::text::bytea || '-test'), 'viewer', clock_timestamp() + hours * interval '1 hour'
          FROM (VALUES (-2), (-1), (1)) AS offsets(hours)
          UNION ALL SELECT $1, gen_random_uuid(), sha256('non-expiring'), 'viewer', NULL")
        .bind(org).execute(pool).await.unwrap();
}

async fn insert_provider_retention(pool: &PgPool, account: Uuid) -> Vec<Uuid> {
    let subject = Uuid::new_v4();
    sqlx::query("INSERT INTO identity_bindings (project_id, subject, account_id) VALUES ('project', $1, $2)")
        .bind(subject).bind(account).execute(pool).await.unwrap();
    let stale_sessions: Vec<Uuid> = sqlx::query_scalar("INSERT INTO bff_sessions
        (id, account_id, verifier, owlauth_project_id, owlauth_subject, owlauth_app_id,
         provider_session_id, provider_tokens, provider_access_expires_at, refresh_claim, refresh_deadline, expires_at)
        SELECT gen_random_uuid(), $1, sha256('session'), 'project', $2, 'app', gen_random_uuid(),
               'opaque', clock_timestamp(), gen_random_uuid(),
               clock_timestamp() - claim_age * interval '1 hour', clock_timestamp() + ttl * interval '1 hour'
        FROM (VALUES (2, 4), (1, 3)) AS offsets(claim_age, ttl)
        RETURNING id")
        .bind(account).bind(subject).fetch_all(pool).await.unwrap();
    sqlx::query(
        "INSERT INTO webhook_receipts (project_id, app_id, event_id, received_at)
        SELECT 'project', 'app', gen_random_uuid(), clock_timestamp() - days * interval '1 day'
        FROM (VALUES (8), (6)) AS age(days)",
    )
    .execute(pool)
    .await
    .unwrap();
    stale_sessions
}

async fn insert_exchange_codes(pool: &PgPool, ids: (Uuid, Uuid, Uuid)) -> Uuid {
    let (account, org, workspace) = ids;
    let codes: Vec<(Uuid, String)> = sqlx::query_as("INSERT INTO pat_exchange_codes
        (id, account_id, organization_id, verifier, label, surface, expires_at, consumed_at)
        SELECT gen_random_uuid(), $1, $2, sha256(label::bytea), label, 'all', clock_timestamp() + hours * interval '1 hour',
               CASE WHEN label = 'consumed' THEN clock_timestamp() END
        FROM (VALUES ('expired', -1), ('consumed', 1), ('live', 2)) AS source(label, hours)
        RETURNING id, label")
        .bind(account).bind(org).fetch_all(pool).await.unwrap();
    for (id, _) in &codes {
        sqlx::query("INSERT INTO pat_exchange_code_workspaces (organization_id, code_id, workspace_id, scope) VALUES ($1, $2, $3, 'read')")
            .bind(org).bind(id).bind(workspace).execute(pool).await.unwrap();
    }
    let consumed = codes
        .into_iter()
        .find(|(_, label)| label == "consumed")
        .unwrap()
        .0;
    let token_id: Uuid = sqlx::query_scalar(
        "INSERT INTO personal_access_tokens
        (id, account_id, organization_id, verifier, label, surface, setup_id) VALUES
        (gen_random_uuid(), $1, $2, sha256('pat'), 'issued', 'all', $3) RETURNING id",
    )
    .bind(account)
    .bind(org)
    .bind(consumed)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO personal_access_token_workspaces (organization_id, token_id, workspace_id, scope) VALUES ($1, $2, $3, 'read')")
        .bind(org).bind(token_id).bind(workspace).execute(pool).await.unwrap();
    consumed
}

#[tokio::test]
async fn maintenance_drains_expired_connector_flows_on_live_sessions() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (account, org, _) = seed_cleanup_organization(&pool).await;
    let session: Uuid = sqlx::query_scalar("INSERT INTO bff_sessions (id,account_id,verifier,password_version,expires_at)
        VALUES (gen_random_uuid(),$1,decode(repeat('ab',32),'hex'),1,clock_timestamp() + interval '1 hour') RETURNING id")
        .bind(account).fetch_one(&pool).await.unwrap();
    let connector: Uuid = sqlx::query_scalar("INSERT INTO connectors (organization_id,scope,slug,title,endpoint_url,auth_kind,status)
        VALUES ($1,'organization','maintenance','Maintenance','https://example.test','oauth2','needs_auth') RETURNING id")
        .bind(org).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO connector_auth_flows (state_hash,organization_id,connector_id,bff_session_id,configuration_revision,expires_at,encrypted_pending)
        SELECT sha256(minutes::text::bytea),$1,$2,$3,1,clock_timestamp() + minutes * interval '1 minute',decode('ab','hex')
        FROM (VALUES (-2),(-1),(10)) AS offsets(minutes)")
        .bind(org).bind(connector).bind(session).execute(&pool).await.unwrap();
    let runner = ServerBuilder::single_organization(config(url))
        .build_server()
        .await
        .unwrap()
        .jobs
        .unwrap();
    let result = runner.run_maintenance(Some(1)).await.unwrap();
    assert_eq!(result.processed, 2);
    let retained: (i64, bool) = sqlx::query_as(
        "SELECT count(*), bool_and(f.expires_at > clock_timestamp())
        FROM connector_auth_flows f JOIN bff_sessions s ON s.id = f.bff_session_id WHERE s.id = $1",
    )
    .bind(session)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(retained, (1, true));
}

#[tokio::test]
async fn maintenance_prunes_expiry_ordered_bounded_batches_and_preserves_live_references() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let ids = seed_cleanup_organization(&pool).await;
    insert_simple_expiries(&pool, ids.0, ids.1).await;
    let stale_sessions = insert_provider_retention(&pool, ids.0).await;
    let setup_id = insert_exchange_codes(&pool, ids).await;
    let runner = ServerBuilder::single_organization(config(url))
        .build_server()
        .await
        .unwrap()
        .jobs
        .unwrap();

    let mut guard = pool.begin().await.unwrap();
    // A concurrent owner of the oldest row must not block the sweep.
    sqlx::query("SELECT id FROM bff_sessions ORDER BY expires_at LIMIT 1 FOR UPDATE")
        .execute(&mut *guard)
        .await
        .unwrap();
    let first = timeout(TIMEOUT, runner.run_maintenance(Some(1)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.processed, 11);
    assert!(first.next_wake_at.is_some());
    let remaining_keys: Vec<String> =
        sqlx::query_scalar("SELECT key FROM idempotency_records ORDER BY expires_at")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(remaining_keys, ["1"]);
    let codes: Vec<String> =
        sqlx::query_scalar("SELECT label FROM pat_exchange_codes ORDER BY expires_at")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(codes, ["live"]);
    let sessions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM bff_sessions WHERE expires_at <= clock_timestamp()",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(sessions, 2);
    let remaining_stale: i64 =
        sqlx::query_scalar("SELECT count(*) FROM bff_sessions WHERE id=ANY($1)")
            .bind(&stale_sessions)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(remaining_stale, 0);
    guard.rollback().await.unwrap();

    ready_maintenance_retry(&pool).await;
    let second = runner.run_due_jobs(Some(1)).await.unwrap();
    assert_eq!(second.processed, 2);
    assert_eq!(
        runner.run_maintenance(Some(1)).await.unwrap(),
        DueJobOutcome::default()
    );
    let retained: (i64, i64, i64, i64, i64, i64, i64, i64, i64, Option<Uuid>) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM bff_sessions), (SELECT count(*) FROM idempotency_records),
                (SELECT count(*) FROM password_reset_tokens), (SELECT count(*) FROM invites),
                (SELECT count(*) FROM invites WHERE expires_at IS NULL AND role = 'viewer'),
                (SELECT count(*) FROM pat_exchange_codes), (SELECT count(*) FROM pat_exchange_code_workspaces),
                (SELECT count(*) FROM personal_access_token_workspaces), (SELECT count(*) FROM webhook_receipts),
                (SELECT setup_id FROM personal_access_tokens)")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(retained, (1, 1, 1, 2, 1, 1, 1, 1, 1, Some(setup_id)));
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario exercises the pass lease, cutoff, and replay rotation"
)]
async fn maintenance_resumes_a_fixed_cutoff_after_replica_loss_and_rotates_replay() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (account, org, large) = seed_cleanup_organization(&pool).await;
    let small = Uuid::max();
    sqlx::query("INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'Small replay')")
        .bind(org)
        .bind(small)
        .execute(&pool)
        .await
        .unwrap();
    for (workspace, count) in [(large, 1750_i64), (small, 2_i64)] {
        sqlx::query("INSERT INTO workspace_event_heads (organization_id,workspace_id,last_seq) VALUES ($1,$2,$3)
                      ON CONFLICT (organization_id,workspace_id) DO UPDATE SET last_seq=EXCLUDED.last_seq")
            .bind(org).bind(workspace).bind(count).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO workspace_events (organization_id,workspace_id,seq,event_id,event_type,resource_kind,
             resource_id,actor_kind,payload,occurred_at,expires_at)
             SELECT $1,$2,n,gen_random_uuid(),'test','test',gen_random_uuid(),'system','{}',
                statement_timestamp()-interval '2 days',statement_timestamp()-interval '1 day'
             FROM generate_series(1,$3) AS s(n)")
            .bind(org).bind(workspace).bind(count).execute(&pool).await.unwrap();
    }
    let insert_keys = "INSERT INTO idempotency_records
          (organization_id,actor_account_id,operation,key,request_hash,result_id,expires_at)
          SELECT $1,$2,$3,n::text,sha256('fixture'),gen_random_uuid(),$5 FROM generate_series(1,$4) s(n)";
    sqlx::query(insert_keys)
        .bind(org)
        .bind(account)
        .bind("old")
        .bind(1700)
        .bind(OffsetDateTime::now_utc() - time::Duration::days(1))
        .execute(&pool)
        .await
        .unwrap();
    let build = || ServerBuilder::single_organization(config(url.clone())).build_server();
    let first = build().await.unwrap().jobs.unwrap();
    let slice = first.run_maintenance(Some(20)).await.unwrap();
    assert!(slice.next_wake_at.is_some());
    let cutoff: OffsetDateTime = sqlx::query_scalar("SELECT cutoff_at FROM maintenance_pass")
        .fetch_one(&pool)
        .await
        .unwrap();
    let watermarks: Vec<i64> = sqlx::query_scalar(
        "SELECT pruned_before_seq FROM workspace_event_heads ORDER BY workspace_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(watermarks[0] > 0 && watermarks[0] < 1750);
    assert_eq!(
        watermarks[1], 2,
        "small Workspace got a turn before large replay drained"
    );
    let old_before: i64 =
        sqlx::query_scalar("SELECT count(*) FROM idempotency_records WHERE operation='old'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!((1..1700).contains(&old_before));

    // Simulate a stopped replica with an outstanding slice lease. Another Core must
    // advertise that lease's deadline, then resume the exact cutoff when it expires.
    let lease: OffsetDateTime = sqlx::query_scalar(
        "UPDATE maintenance_pass SET lease_token=gen_random_uuid(),
        lease_until=statement_timestamp()+interval '1 minute' RETURNING lease_until",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    drop(first);
    let replacement = build().await.unwrap().jobs.unwrap();
    assert_eq!(
        replacement
            .run_due_jobs(Some(20))
            .await
            .unwrap()
            .next_wake_at,
        Some(lease)
    );
    sqlx::query(
        "UPDATE maintenance_pass SET lease_until=statement_timestamp()-interval '1 second'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut expected_new = 0;
    for i in 0..12 {
        // Already expired when observed by a later slice, yet strictly after the pass cutoff.
        sqlx::query(insert_keys)
            .bind(org)
            .bind(account)
            .bind(format!("new-{i}"))
            .bind(20)
            .bind(cutoff + time::Duration::microseconds(1))
            .execute(&pool)
            .await
            .unwrap();
        expected_new += 20;
        let outcome = replacement.run_due_jobs(Some(20)).await.unwrap();
        let current: Option<OffsetDateTime> =
            sqlx::query_scalar("SELECT cutoff_at FROM maintenance_pass")
                .fetch_one(&pool)
                .await
                .unwrap();
        if current.is_none() {
            assert!(
                outcome.next_wake_at.is_none(),
                "an empty pass must not arm an idle wake"
            );
            break;
        }
        assert_eq!(current, Some(cutoff));
        assert!(outcome.next_wake_at.is_some());
    }
    let retained: (Option<OffsetDateTime>, i64, i64, i64) = sqlx::query_as(
        "SELECT cutoff_at,(SELECT count(*) FROM idempotency_records WHERE operation='old'),
            (SELECT count(*) FROM idempotency_records WHERE operation LIKE 'new-%'),(SELECT count(*) FROM workspace_events)
         FROM maintenance_pass",
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(retained, (None, 0, expected_new, 0));
}

struct GatedMaintenance {
    start: Arc<Notify>,
    shutdown: watch::Receiver<()>,
    future: OffsetDateTime,
}

impl MaintenanceHook for GatedMaintenance {
    fn run<'a>(&'a self, pool: &'a PgPool, _: u32) -> JobFuture<'a, MaintenanceHookResult> {
        Box::pin(async move {
            let mut shutdown = self.shutdown.clone();
            tokio::select! {
                () = self.start.notified() => {
                    insert_job(pool, self.future).await?;
                    Ok(MaintenanceHookResult { processed: 1, ..MaintenanceHookResult::default() })
                }
                _ = shutdown.changed() => Ok(MaintenanceHookResult::default()),
            }
        })
    }
}

struct MoveDeadlineOnObservation(TestJobs);

impl DueJobHook for MoveDeadlineOnObservation {
    fn run<'a>(&'a self, pool: &'a PgPool, batch: u32) -> JobFuture<'a, DueJobOutcome> {
        Box::pin(async move {
            let mut outcome = self.0.run(pool, batch).await?;
            if outcome.next_wake_at.is_some() {
                // Keep the job far in the future until the trailing tick has
                // observed it. Arm the real timer at the last possible moment so
                // setup and PostgreSQL maintenance cannot race the initial check.
                outcome.next_wake_at = Some(
                    sqlx::query_scalar("UPDATE test_jobs SET wake_at = clock_timestamp() + interval '200 milliseconds' RETURNING wake_at")
                        .fetch_one(pool)
                        .await?,
                );
            }
            Ok(outcome)
        })
    }
}

#[tokio::test]
async fn internal_maintenance_arms_observed_work_before_the_next_sweep() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    setup_jobs(&pool).await;
    let (passes, mut observed) = mpsc::unbounded_channel();
    let (shutdown, signal) = watch::channel(());
    let start = Arc::new(Notify::new());
    let future = (OffsetDateTime::now_utc() + time::Duration::hours(1))
        .replace_nanosecond(0)
        .unwrap();
    let app = ServerBuilder::single_organization(ServerConfig {
        maintenance_interval: Some(Duration::from_millis(1)),
        ..config(url)
    })
    .with_due_job_hook(MoveDeadlineOnObservation(TestJobs(Some(passes))))
    .with_maintenance_hook(GatedMaintenance {
        start: start.clone(),
        shutdown: signal.clone(),
        future,
    })
    .build_server()
    .await
    .unwrap();
    let running = app.scheduler.unwrap().spawn(signal);
    assert_eq!(receive(&mut observed).await.1, DueJobOutcome::default());
    // Only one maintenance pass gets the permit; a second cannot produce the wake.
    start.notify_one();
    assert_eq!(
        receive(&mut observed).await.1,
        DueJobOutcome {
            processed: 0,
            next_wake_at: Some(future),
        }
    );
    assert_eq!(
        receive(&mut observed).await.1,
        DueJobOutcome {
            processed: 1,
            next_wake_at: None,
        }
    );
    shutdown.send(()).unwrap();
    timeout(TIMEOUT, running).await.unwrap().unwrap();
}

#[tokio::test]
async fn optional_wait_cap_discovers_a_deadline_without_local_notification() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    setup_jobs(&pool).await;
    let (passes, mut observed) = mpsc::unbounded_channel();
    let app = ServerBuilder::single_organization(ServerConfig {
        scheduler_max_wait: Some(Duration::from_millis(100)),
        ..config(url)
    })
    .with_due_job_hook(TestJobs(Some(passes)))
    .build_server()
    .await
    .unwrap();
    let (shutdown, signal) = watch::channel(());
    let running = app.scheduler.unwrap().spawn(signal);
    assert_eq!(receive(&mut observed).await.1, DueJobOutcome::default());
    insert_job(&pool, OffsetDateTime::now_utc() - time::Duration::SECOND)
        .await
        .unwrap();
    let run = timeout(TIMEOUT, async {
        loop {
            let (_, run) = observed.recv().await.unwrap();
            if run.processed != 0 {
                break run;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(
        run,
        DueJobOutcome {
            processed: 1,
            next_wake_at: None
        }
    );
    shutdown.send(()).unwrap();
    timeout(TIMEOUT, running).await.unwrap().unwrap();
}

#[tokio::test]
async fn scheduler_carrier_round_leaves_due_kicks_and_runs_downstream_hook() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (account, organization, workspace) = seed_cleanup_organization(&pool).await;
    setup_jobs(&pool).await;
    insert_job(&pool, OffsetDateTime::now_utc()).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let callback = format!("http://{}", listener.local_addr().unwrap());
    let gateway = tokio::spawn(async move {
        axum::serve(
            listener,
            Router::new().route(
                "/internal/ws/kick",
                post(|| async { std::future::pending::<StatusCode>().await }),
            ),
        )
        .await
        .unwrap();
    });
    let machine = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO machines (organization_id,id,owner_account_id,installation_id,kind,name)
        VALUES ($1,$2,$3,gen_random_uuid(),'local_daemon','Slow test Gateway')",
    )
    .bind(organization)
    .bind(machine)
    .bind(account)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO ws_connections (organization_id,workspace_id,kind,principal_id,machine_id,
        credential_version,daemon_generation,gateway_url,kick_requested_at,kick_retry_at)
        SELECT $1,$2,'machine',$3::text,$3::uuid,1,gen_random_uuid(),$4,clock_timestamp(),clock_timestamp()
        FROM generate_series(1,100)")
        .bind(organization).bind(workspace).bind(machine.to_string()).bind(callback).execute(&pool).await.unwrap();
    let built = ServerBuilder::single_organization(ServerConfig {
        scheduler: SchedulerMode::External,
        internal_shared_secret: Some(secret("carrier-budget-test")),
        ..config(url)
    })
    .with_due_job_hook(TestJobs(None))
    .build_server()
    .await
    .unwrap();
    let run = timeout(
        Duration::from_secs(12),
        built.jobs.unwrap().run_due_jobs(None),
    )
    .await
    .expect("slow Gateway rounds must not exhaust the scheduler tick")
    .unwrap();
    gateway.abort();
    let due: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM ws_connections WHERE kick_retry_at <= clock_timestamp()",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(due, 68);
    let unfinished: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM ws_connections WHERE kick_lease_until IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(unfinished, 0);
    let due: bool = sqlx::query_scalar("SELECT $1 <= statement_timestamp()")
        .bind(run.next_wake_at.unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(due, "the next wake is due on the database clock");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM test_jobs")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn carrier_expiry_resumes_after_a_busy_prefix() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (account, organization, workspace) = seed_cleanup_organization(&pool).await;
    let machine = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO machines(organization_id,id,owner_account_id,installation_id,kind,name)
        VALUES($1,$2,$3,gen_random_uuid(),'local_daemon','Busy carrier test')",
    )
    .bind(organization)
    .bind(machine)
    .bind(account)
    .execute(&pool)
    .await
    .unwrap();
    let tail: i64 = sqlx::query_scalar("WITH carriers AS (
        INSERT INTO ws_connections(organization_id,workspace_id,kind,principal_id,machine_id,
            credential_version,daemon_generation,gateway_url,pending_expires_at)
        SELECT $1,$2,'machine',$3::text,$3::uuid,1,gen_random_uuid(),$4,statement_timestamp()-interval '1 second'
        FROM generate_series(1,40) RETURNING connection_epoch
        ) SELECT max(connection_epoch) FROM carriers")
        .bind(organization).bind(workspace).bind(machine.to_string()).bind("http://127.0.0.1:9")
        .fetch_one(&pool).await.unwrap();
    let mut locked = pool.begin().await.unwrap();
    sqlx::query(
        "SELECT connection_epoch FROM ws_connections WHERE connection_epoch < $1 FOR UPDATE",
    )
    .bind(tail)
    .execute(&mut *locked)
    .await
    .unwrap();
    let jobs = ServerBuilder::single_organization(ServerConfig {
        scheduler: SchedulerMode::External,
        internal_shared_secret: Some(secret("carrier-fairness-test")),
        ..config(url)
    })
    .build_server()
    .await
    .unwrap()
    .jobs
    .unwrap();
    let now = OffsetDateTime::now_utc();
    let first = jobs.run_due_jobs(Some(1)).await.unwrap();
    assert_eq!(first.processed, 0);
    assert!(first.next_wake_at.unwrap() >= now + time::Duration::seconds(30));
    let second = jobs.run_due_jobs(Some(1)).await.unwrap();
    assert!(
        second.processed > 0,
        "the next scan must reach the unlocked carrier"
    );
    let promoted: bool = sqlx::query_scalar(
        "SELECT kick_requested_at IS NOT NULL FROM ws_connections WHERE connection_epoch=$1",
    )
    .bind(tail)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(promoted);
    locked.rollback().await.unwrap();
}

#[tokio::test]
async fn scheduler_file_maintenance_resumes_after_failure_and_reconciles_tail() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (account, organization, _) = seed_cleanup_organization(&pool).await;
    let (head, bad, good) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
    sqlx::query(
        "INSERT INTO workspaces (organization_id,id,name)
         VALUES ($1,$2,'Retiring'),($1,$3,'Broken'),($1,$4,'Tail')",
    )
    .bind(organization)
    .bind(head)
    .bind(bad)
    .bind(good)
    .execute(&pool)
    .await
    .unwrap();
    seed_retiring_file(&pool, account, organization, head).await;
    sqlx::query(
        "INSERT INTO workspace_usage (organization_id,workspace_id,space_files_bytes)
        VALUES ($1,$2,41),($1,$3,42)",
    )
    .bind(organization)
    .bind(bad)
    .bind(good)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "ALTER TABLE workspace_usage ADD CONSTRAINT test_broken_workspace
        CHECK (workspace_id <> '00000000-0000-0000-0000-000000000002' OR space_files_bytes <> 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let storage = tempfile::tempdir().unwrap();
    let built = ServerBuilder::single_organization(ServerConfig {
        storage: Some(owlspace_server::config::PayloadStorage::Local(
            storage.path().into(),
        )),
        ..config(url)
    })
    .build_server()
    .await
    .unwrap();
    let jobs = built.jobs.unwrap();
    let Err(JobError::FileMaintenance {
        processed: 1,
        failed: 1,
        next_wake_at: Some(wake),
    }) = jobs.run_maintenance(Some(2)).await
    else {
        panic!("a committed file reconciliation must report its wake despite a later failure");
    };
    let gc_due: OffsetDateTime = sqlx::query_scalar(
        "SELECT not_before FROM blob_gc_jobs WHERE storage_key='retired-object'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        wake, gc_due,
        "the committed GC wake precedes the maintenance retry"
    );
    assert_eq!(
        sqlx::query_scalar::<_, Uuid>("SELECT workspace_id FROM file_maintenance_cursor")
            .fetch_one(&pool)
            .await
            .unwrap(),
        bad
    );
    ready_maintenance_retry(&pool).await;
    jobs.run_due_jobs(Some(1)).await.unwrap();
    let tail: i64 =
        sqlx::query_scalar("SELECT space_files_bytes FROM workspace_usage WHERE workspace_id=$1")
            .bind(good)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(tail, 0);
}

#[tokio::test]
async fn files_checkpoint_a_scope_before_the_next_scope_returns() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (_, org, _) = seed_cleanup_organization(&pool).await;
    let first = Uuid::from_u128(1);
    let second = Uuid::from_u128(2);
    sqlx::query(
        "INSERT INTO workspaces(organization_id,id,name) VALUES ($1,$2,'First'),($1,$3,'Slow')",
    )
    .bind(org)
    .bind(first)
    .bind(second)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO workspace_usage(organization_id,workspace_id,space_files_bytes) VALUES ($1,$2,10),($1,$3,10)")
        .bind(org).bind(first).bind(second).execute(&pool).await.unwrap();
    sqlx::raw_sql(
        "CREATE FUNCTION delay_second_scope() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN IF NEW.workspace_id='00000000-0000-0000-0000-000000000002'::uuid THEN
            PERFORM pg_sleep(2.15);
        END IF;
        RETURN NEW; END $$;
        CREATE TRIGGER delay_second_scope BEFORE UPDATE ON workspace_usage
        FOR EACH ROW EXECUTE FUNCTION delay_second_scope();",
    )
    .execute(&pool)
    .await
    .unwrap();
    let storage = tempfile::tempdir().unwrap();
    let built = ServerBuilder::single_organization(ServerConfig {
        storage: Some(owlspace_server::config::PayloadStorage::Local(
            storage.path().into(),
        )),
        ..config(url)
    })
    .build_server()
    .await
    .unwrap();
    let jobs = built.jobs.unwrap();
    let running = tokio::spawn(async move { jobs.run_maintenance(Some(2)).await });
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let cursor: Uuid =
                sqlx::query_scalar("SELECT workspace_id FROM file_maintenance_cursor")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            if cursor == first {
                break;
            }
            assert!(
                !running.is_finished(),
                "the first scope must be saved before the batch returns"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("first scope was checkpointed while second was still running");
    assert!(!running.is_finished());
    running.await.unwrap().unwrap();
    let second_usage: i64 =
        sqlx::query_scalar("SELECT space_files_bytes FROM workspace_usage WHERE workspace_id=$1")
            .bind(second)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        second_usage, 0,
        "a 2.15-second scope fits within the batch budget"
    );
}

#[tokio::test]
async fn file_maintenance_keeps_the_backoff_ramp_across_healthy_pages() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (_, org, _) = seed_cleanup_organization(&pool).await;
    let tail = Uuid::from_u128(u128::MAX);
    sqlx::query(
        "INSERT INTO workspaces (organization_id,id,name)
        SELECT $1::uuid,gen_random_uuid(),'Healthy' FROM generate_series(1,24)
        UNION ALL SELECT $1,$2,'Locked tail'",
    )
    .bind(org)
    .bind(tail)
    .execute(&pool)
    .await
    .unwrap();
    let storage = tempfile::tempdir().unwrap();
    let jobs = ServerBuilder::single_organization(ServerConfig {
        storage: Some(owlspace_server::config::PayloadStorage::Local(
            storage.path().into(),
        )),
        ..config(url)
    })
    .build_server()
    .await
    .unwrap()
    .jobs
    .unwrap();
    sqlx::query(
        "UPDATE maintenance_pass SET cutoff_at=clock_timestamp(), ready_at=clock_timestamp(),
        next_start_at=clock_timestamp()+interval '6 hours', remaining_kinds=1<<6",
    )
    .execute(&pool)
    .await
    .unwrap();
    let mut held = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
        .bind(tail)
        .execute(&mut *held)
        .await
        .unwrap();
    for (stalls, seconds) in [(1, 5), (2, 30), (3, 180)] {
        let before = OffsetDateTime::now_utc();
        let outcome = jobs.run_maintenance(Some(20)).await.unwrap();
        let (persisted, sqlx::types::Json(at)): (i32, sqlx::types::Json<OffsetDateTime>) =
            sqlx::query_as(
                "SELECT (kind_stalls->'6'->>'consecutive_stalls')::integer,
                kind_stalls->'6'->'retry_at' FROM maintenance_pass",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
        let delay = time::Duration::seconds(seconds);
        assert_eq!(
            persisted, stalls,
            "the healthy prefix cannot reset a prior tail stall"
        );
        assert!((before + delay..=OffsetDateTime::now_utc() + delay).contains(&at));
        assert!((outcome.next_wake_at.unwrap() - at).abs() <= time::Duration::microseconds(1));
        ready_maintenance_retry(&pool).await;
    }
    held.rollback().await.unwrap();
    assert_eq!(
        jobs.run_maintenance(Some(20)).await.unwrap().next_wake_at,
        None
    );
    let remaining: (i32, Value) =
        sqlx::query_as("SELECT remaining_kinds,kind_stalls FROM maintenance_pass")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(remaining, (0, json!({})));
}

#[tokio::test]
async fn replacement_maintenance_ignores_retry_state_for_inactive_kinds() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let jobs = ServerBuilder::single_organization(config(url))
        .with_maintenance_hook(FailOnce::default())
        .build_server()
        .await
        .unwrap()
        .jobs
        .unwrap();
    let now = OffsetDateTime::now_utc().replace_nanosecond(0).unwrap();
    let future = now + time::Duration::minutes(3);
    let past = now - time::Duration::minutes(1);
    let pending = json!({"0": {"consecutive_stalls": 3, "retry_at": future}});
    let mut stale = pending.clone();
    stale["6"] = json!({"consecutive_stalls": 1, "retry_at": past});
    sqlx::query(
        "UPDATE maintenance_pass SET cutoff_at=clock_timestamp(), ready_at=clock_timestamp(),
        next_start_at=clock_timestamp()+interval '1 hour',remaining_kinds=1,
        kind_stalls=$1,extension_retries=$2,extension_stalls='{\"0\":1}'",
    )
    .bind(stale)
    .bind(json!({"0": past}))
    .execute(&pool)
    .await
    .unwrap();
    // The old Core cleared Files and Extensions from the mask but did not know their stall state.
    for _ in 0..2 {
        let result = jobs.run_maintenance(None).await.unwrap();
        assert_eq!(result.processed, 0);
        assert_eq!(result.next_wake_at, Some(future));
    }
    let stored: (OffsetDateTime, Value, Value, Value) = sqlx::query_as(
        "SELECT ready_at,kind_stalls,extension_retries,extension_stalls FROM maintenance_pass",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, (future, pending, json!({}), json!({})));
}

#[tokio::test]
async fn replay_maintenance_with_only_busy_workspaces_returns_future_wake() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (_, org, _) = seed_cleanup_organization(&pool).await;
    sqlx::query(
        "WITH scopes AS (
             INSERT INTO workspaces (organization_id,id,name)
             SELECT $1,gen_random_uuid(),'Busy replay '||n FROM generate_series(1,40) AS s(n)
             RETURNING organization_id,id
         ), heads AS (
             INSERT INTO workspace_event_heads (organization_id,workspace_id,last_seq)
             SELECT organization_id,id,1 FROM scopes RETURNING organization_id,workspace_id
         )
         INSERT INTO workspace_events (organization_id,workspace_id,seq,event_id,event_type,
             resource_kind,resource_id,actor_kind,payload,occurred_at,expires_at)
         SELECT organization_id,workspace_id,1,gen_random_uuid(),'test','test',gen_random_uuid(),
             'system','{}',now()-interval '2 days',now()-interval '1 day' FROM heads",
    )
    .bind(org)
    .execute(&pool)
    .await
    .unwrap();
    let mut locked = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE organization_id=$1 FOR UPDATE")
        .bind(org)
        .execute(&mut *locked)
        .await
        .unwrap();
    let jobs = ServerBuilder::single_organization(config(url))
        .build_server()
        .await
        .unwrap()
        .jobs
        .unwrap();
    for seconds in [5, 30] {
        let delay = time::Duration::seconds(seconds);
        ready_maintenance_retry(&pool).await;
        let mut deferred = false;
        // Forty Workspaces cannot all be attempted in a single slice. A full
        // busy lap must still be detected across slice and process boundaries.
        for _ in 0..4 {
            let before = OffsetDateTime::now_utc();
            let pass = jobs.run_maintenance(Some(1)).await.unwrap();
            assert_eq!(pass.processed, 0);
            let wake = pass.next_wake_at.unwrap();
            if wake >= before + delay {
                assert!(wake <= OffsetDateTime::now_utc() + delay, "{wake}");
                deferred = true;
                break;
            }
        }
        assert!(deferred, "a completely busy replay lap must back off");
    }
    locked.commit().await.unwrap();
    ready_maintenance_retry(&pool).await;
    assert!(jobs.run_maintenance(Some(1)).await.unwrap().processed > 0);
}

async fn seed_retiring_file(pool: &PgPool, account: Uuid, organization: Uuid, workspace: Uuid) {
    sqlx::query(
        "WITH path AS (
            INSERT INTO space_paths (organization_id,workspace_id,path_id,canonical_path)
            VALUES ($1,$2,gen_random_uuid(),'retired.txt') RETURNING path_id
         ) INSERT INTO space_file_versions (organization_id,workspace_id,path_id,version_id,
              storage_key,size_bytes,sha256,content_type,created_by_account_id,retirement_requested_at)
         SELECT $1,$2,path_id,gen_random_uuid(),'retired-object',15,repeat('0',64),'text/plain',
                $3,now()-interval '1 day' FROM path",
    )
    .bind(organization)
    .bind(workspace)
    .bind(account)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn failed_due_tick_returns_the_concurrent_file_gc_wake_header() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (account, org, workspace) = seed_cleanup_organization(&pool).await;
    seed_retiring_file(&pool, account, org, workspace).await;
    let mut lock = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE (organization_id,id)=($1,$2) FOR UPDATE")
        .bind(org)
        .bind(workspace)
        .execute(&mut *lock)
        .await
        .unwrap();
    let storage = tempfile::tempdir().unwrap();
    let server = ServerBuilder::single_organization(ServerConfig {
        storage: Some(owlspace_server::config::PayloadStorage::Local(
            storage.path().into(),
        )),
        scheduler: SchedulerMode::External,
        internal_shared_secret: Some(secret("scheduler-tick-file-wake")),
        ..config(url)
    })
    .build_server()
    .await
    .unwrap();
    let retry = server
        .jobs
        .unwrap()
        .run_maintenance(Some(10))
        .await
        .unwrap();
    assert!(retry.next_wake_at.is_some());
    let retired: bool = sqlx::query_scalar(
        "SELECT deleted_at IS NOT NULL FROM space_file_versions WHERE storage_key='retired-object'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!retired, "retirement cannot pass the locked Workspace");
    lock.rollback().await.unwrap();
    ready_maintenance_retry(&pool).await;
    // Break only the due scans; an ordinary tick must still resume the open
    // maintenance slice, which can retire the version and enqueue its GC job.
    sqlx::query("ALTER TABLE due_scan_cursors RENAME TO unavailable_due_scan_cursors")
        .execute(&pool)
        .await
        .unwrap();
    let response = call(
        &server.router,
        TICK,
        Some("Bearer scheduler-tick-file-wake"),
        "{}",
    )
    .await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let wake = OffsetDateTime::parse(
        response.headers()[NEXT_WAKE_AT_HEADER].to_str().unwrap(),
        &Rfc3339,
    )
    .unwrap();
    let gc_due: OffsetDateTime = sqlx::query_scalar(
        "SELECT deleted_at FROM space_file_versions WHERE storage_key='retired-object'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(wake, gc_due, "keep the wake committed by file retirement");
}

#[tokio::test]
async fn maintenance_prunes_terminal_oauth_and_pat_but_keeps_recent_and_live_authority() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (account, org, workspace) = seed_cleanup_organization(&pool).await;
    sqlx::query("INSERT INTO oauth_clients (client_id,registration_method,token_endpoint_auth_method,client_name,redirect_uris,created_at)
        SELECT name,'dcr','none',name,ARRAY[]::text[],now()-interval '31 days'
        FROM unnest(ARRAY['expired','revoked','recent','active','unused']) name")
        .execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO oauth_grants (id,organization_id,account_id,client_id,resource,expires_at,revoked_at)
        SELECT gen_random_uuid(),$1,$2,client,'resource',now()+days*interval '24 hours',now()+revoked*interval '24 hours'
        FROM (VALUES ('expired',-31,NULL::int),('revoked',30,-31),('recent',-29,NULL),('active',2,NULL)) t(client,days,revoked)")
        .bind(org).bind(account).execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO oauth_grant_workspaces (organization_id,grant_id,workspace_id,scope)
        SELECT organization_id,id,$1,'read' FROM oauth_grants",
    )
    .bind(workspace)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO oauth_auth_codes(id,organization_id,grant_id,verifier,redirect_uri,code_challenge_s256,expires_at)
        SELECT gen_random_uuid(),organization_id,id,decode(repeat('ab',32),'hex'),'https://example.test',decode(repeat('ab',32),'hex'),now()+interval '5 minutes'
        FROM oauth_grants WHERE client_id='active'").execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO personal_access_tokens (id,account_id,organization_id,verifier,label,surface,expires_at,revoked_at)
        SELECT gen_random_uuid(),$2,$1,decode(repeat('ab',32),'hex'),label,'all',now()+days*interval '24 hours',now()+revoked*interval '24 hours'
        FROM (VALUES ('expired',-31,NULL::int),('revoked',30,-31),('recent',-29,NULL),('permanent',NULL,NULL)) t(label,days,revoked)")
        .bind(org).bind(account).execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO personal_access_token_workspaces (organization_id,token_id,workspace_id,scope)
        SELECT organization_id,id,$1,'read' FROM personal_access_tokens",
    )
    .bind(workspace)
    .execute(&pool)
    .await
    .unwrap();
    let runner = ServerBuilder::single_organization(config(url))
        .build_server()
        .await
        .unwrap()
        .jobs
        .unwrap();
    for _ in 0..3 {
        ready_maintenance_retry(&pool).await;
        runner.run_maintenance(Some(1)).await.unwrap();
    }
    for query in [
        "SELECT client_id FROM oauth_clients ORDER BY client_id",
        "SELECT client_id FROM oauth_grants ORDER BY client_id",
    ] {
        assert_eq!(
            sqlx::query_scalar::<_, String>(query)
                .fetch_all(&pool)
                .await
                .unwrap(),
            ["active", "recent"]
        );
    }
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT label FROM personal_access_tokens ORDER BY label")
            .fetch_all(&pool)
            .await
            .unwrap(),
        ["permanent", "recent"]
    );
    let retained: (i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM oauth_grant_workspaces),
        (SELECT count(*) FROM personal_access_token_workspaces),(SELECT count(*) FROM oauth_auth_codes)")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(retained, (2, 2, 1));
}

#[tokio::test]
async fn maintenance_audit_defaults_to_indefinite_and_honors_deployment_and_org_policy() {
    use owlspace_server::authority::AuthorityLimits;
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (account, org, _) = seed_cleanup_organization(&pool).await;
    sqlx::query("INSERT INTO audit_events(id,organization_id,actor_account_id,operation,target_id,occurred_at)
        SELECT gen_random_uuid(),$1,$2,label,$2,now()-days*interval '24 hours' FROM (VALUES ('old',40),('medium',5),('fresh',0)) t(label,days)")
        .bind(org).bind(account).execute(&pool).await.unwrap();
    let runner = ServerBuilder::single_organization(config(url.clone()))
        .build_server()
        .await
        .unwrap()
        .jobs
        .unwrap();
    runner.run_maintenance(Some(20)).await.unwrap();
    let remaining = || {
        sqlx::query_scalar::<_,String>("SELECT operation FROM audit_events WHERE operation IN ('old','medium','fresh') ORDER BY operation").fetch_all(&pool)
    };
    assert_eq!(remaining().await.unwrap(), ["fresh", "medium", "old"]);
    let deployment = ServerConfig {
        audit_retention_days: Some(30),
        ..config(url.clone())
    };
    let runner = ServerBuilder::single_organization(deployment.clone())
        .build_server()
        .await
        .unwrap()
        .jobs
        .unwrap();
    next_maintenance_window(&pool).await;
    runner.run_maintenance(Some(20)).await.unwrap();
    assert_eq!(remaining().await.unwrap(), ["fresh", "medium"]);
    let runner = ServerBuilder::single_organization(deployment)
        .with_quota_policy(AuthorityLimits {
            audit_retention_days: Some(1),
            ..AuthorityLimits::default()
        })
        .build_server()
        .await
        .unwrap()
        .jobs
        .unwrap();
    next_maintenance_window(&pool).await;
    runner.run_maintenance(Some(20)).await.unwrap();
    assert_eq!(remaining().await.unwrap(), ["fresh"]);
}

#[tokio::test]
async fn maintenance_audit_retries_busy_organizations_and_locked_rows() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (account, org, _) = seed_cleanup_organization(&pool).await;
    sqlx::query("INSERT INTO audit_events(id,organization_id,actor_account_id,operation,target_id,occurred_at)
        SELECT gen_random_uuid(),$1,$2,'retention-test',$2,now()-n*interval '1 day' FROM generate_series(3,5) n")
        .bind(org).bind(account).execute(&pool).await.unwrap();
    let runner = ServerBuilder::single_organization(ServerConfig {
        audit_retention_days: Some(1),
        ..config(url)
    })
    .build_server()
    .await
    .unwrap()
    .jobs
    .unwrap();
    let count = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM audit_events WHERE operation='retention-test'",
        )
        .fetch_one(&pool)
    };
    let mut busy = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM organizations WHERE id=$1 FOR UPDATE")
        .bind(org)
        .execute(&mut *busy)
        .await
        .unwrap();
    let sweep = runner.run_maintenance(Some(2)).await.unwrap();
    assert!(sweep.next_wake_at.is_some());
    assert_eq!(count().await.unwrap(), 3);
    busy.rollback().await.unwrap();

    let mut held = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM audit_events WHERE operation='retention-test' ORDER BY occurred_at LIMIT 1 FOR UPDATE")
        .execute(&mut *held).await.unwrap();
    ready_maintenance_retry(&pool).await;
    let sweep = runner.run_due_jobs(Some(2)).await.unwrap();
    assert!(sweep.next_wake_at.is_some());
    assert!(count().await.unwrap() < 3, "an unlocked row made progress");
    assert!(
        count().await.unwrap() > 0,
        "the locked row still needs a retry"
    );
    held.rollback().await.unwrap();
    ready_maintenance_retry(&pool).await;
    runner.run_due_jobs(Some(2)).await.unwrap();
    assert_eq!(count().await.unwrap(), 0);
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise the same Workspace from deletion through batched cleanup"
)]
async fn maintenance_keeps_workspace_tombstone_and_drains_aged_business_rows_in_batches() {
    use owlspace_server::authority::{DefaultAccess, HumanCaller, WorkspaceLifecycle};
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (account, org, home) = seed_cleanup_organization(&pool).await;
    let runner = ServerBuilder::single_organization(config(url))
        .build_server()
        .await
        .unwrap()
        .jobs
        .unwrap();
    let authority = &owlspace_server::authority::Authority::new(
        owlspace_types::TenancyMode::SingleOrganization,
    );
    let caller = HumanCaller {
        account_id: account,
    };
    let mut tx = pool.begin().await.unwrap();
    let deleted = authority
        .create_workspace(
            &mut tx,
            caller,
            org,
            "Billing tombstone",
            DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let [project, primary, extra_a, extra_b] = [(); 4].map(|()| Uuid::new_v4());
    sqlx::query("WITH p AS (INSERT INTO workspace_projects (organization_id,workspace_id,id,name,primary_root_id)
        VALUES ($1,$2,$3,'Cleanup project',$4) RETURNING organization_id,workspace_id,id)
        INSERT INTO workspace_project_roots (organization_id,workspace_id,project_id,id,logical_name,match_name,position)
        SELECT p.organization_id,p.workspace_id,p.id,r.id,r.name,r.name,r.position FROM p
        CROSS JOIN (VALUES ($4::uuid,'primary',0),($5::uuid,'extra-a',1),($6::uuid,'extra-b',2)) r(id,name,position)")
        .bind(org).bind(deleted.workspace_id).bind(project).bind(primary).bind(extra_a).bind(extra_b)
        .execute(&pool).await.unwrap();
    sqlx::query("UPDATE workspaces SET default_project_id=$2 WHERE id=$1")
        .bind(deleted.workspace_id)
        .bind(project)
        .execute(&pool)
        .await
        .unwrap();
    let setup = "INSERT INTO memory_files (organization_id,workspace_id,id,scope,path,content,byte_len,updated_by_account_id)
        SELECT $1,$2,gen_random_uuid(),'workspace', name,'body',4,$3 FROM unnest(ARRAY['a.md','b.md','c.md']) name";
    for workspace in [home, deleted.workspace_id] {
        sqlx::query(setup)
            .bind(org)
            .bind(workspace)
            .bind(account)
            .execute(&pool)
            .await
            .unwrap();
    }
    let mut tx = pool.begin().await.unwrap();
    authority
        .set_workspace_lifecycle(&mut tx, caller, deleted, WorkspaceLifecycle::Delete)
        .await
        .unwrap()
        .commit(tx, authority)
        .await
        .unwrap();
    let memory = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM memory_files WHERE (organization_id,workspace_id)=($1,$2)",
        )
        .bind(org)
        .bind(deleted.workspace_id)
        .fetch_one(&pool)
    };
    runner.run_maintenance(Some(1)).await.unwrap();
    assert_eq!(memory().await.unwrap(), 3);
    sqlx::query("UPDATE workspaces SET deleted_at=now()-interval '25 hours' WHERE id=$1")
        .bind(deleted.workspace_id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO blob_gc_jobs (storage_key,organization_id,workspace_id,not_before) VALUES ('later',$1,$2,now()+interval '1 day')")
        .bind(org).bind(deleted.workspace_id).execute(&pool).await.unwrap();
    next_maintenance_window(&pool).await;
    runner.run_maintenance(Some(1)).await.unwrap();
    assert_eq!(memory().await.unwrap(), 3);
    sqlx::query("DELETE FROM blob_gc_jobs WHERE storage_key='later'")
        .execute(&pool)
        .await
        .unwrap();
    next_maintenance_window(&pool).await;
    for _ in 0..6 {
        ready_maintenance_retry(&pool).await;
        runner.run_maintenance(Some(1)).await.unwrap();
    }
    assert_eq!(memory().await.unwrap(), 0);
    let row: (String, String, bool, Option<Uuid>) = sqlx::query_as(
        "SELECT name,status,cleanup_completed_at IS NOT NULL,default_project_id FROM workspaces WHERE id=$1",
    )
    .bind(deleted.workspace_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        row,
        ("Billing tombstone".into(), "deleted".into(), true, None)
    );
    let projects: (i64, i64) = sqlx::query_as(
        "SELECT
        (SELECT count(*) FROM workspace_projects WHERE workspace_id=$1),
        (SELECT count(*) FROM workspace_project_roots WHERE workspace_id=$1)",
    )
    .bind(deleted.workspace_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(projects, (0, 0));
    let kept: (i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM memory_files WHERE workspace_id=$1), (SELECT count(*) FROM audit_events WHERE target_id=$2)")
        .bind(home).bind(deleted.workspace_id).fetch_one(&pool).await.unwrap();
    assert_eq!(kept.0, 3);
    assert!(kept.1 >= 1);
}

#[tokio::test]
async fn maintenance_hook_continues_full_batches_and_resumes_busy_work_on_replacement() {
    use owlspace_server::jobs::MaintenanceContinuation;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Hook {
        calls: Arc<AtomicUsize>,
        retry_at: OffsetDateTime,
    }
    impl MaintenanceHook for Hook {
        fn run<'a>(&'a self, _: &'a PgPool, batch: u32) -> JobFuture<'a, MaintenanceHookResult> {
            Box::pin(async move {
                let (processed, continuation) = match self.calls.fetch_add(1, Ordering::SeqCst) {
                    0 | 1 => (u64::from(batch), MaintenanceContinuation::More),
                    2 => (0, MaintenanceContinuation::RetryAt(self.retry_at)),
                    3 => (1, MaintenanceContinuation::Complete),
                    _ => panic!("the hook already completed this window"),
                };
                Ok(MaintenanceHookResult {
                    processed,
                    continuation,
                })
            })
        }
    }

    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let retry_at = (OffsetDateTime::now_utc() + time::Duration::minutes(1))
        .replace_nanosecond(0)
        .unwrap();
    let build = || {
        ServerBuilder::single_organization(config(url.clone()))
            .with_maintenance_hook(Hook {
                calls: calls.clone(),
                retry_at,
            })
            .build_server()
    };
    let jobs = build().await.unwrap().jobs.unwrap();
    assert_eq!(jobs.run_maintenance(Some(3)).await.unwrap().processed, 6);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        3,
        "two full batches and a busy result"
    );
    let scheduled: OffsetDateTime = sqlx::query_scalar("SELECT ready_at FROM maintenance_pass")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(scheduled, retry_at);
    drop(jobs);
    let replacement = build().await.unwrap().jobs.unwrap();
    assert_eq!(
        replacement
            .run_maintenance(Some(3))
            .await
            .unwrap()
            .next_wake_at,
        Some(retry_at)
    );
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    elapse_extension_retry(&pool).await;
    assert_eq!(
        replacement
            .run_maintenance(Some(3))
            .await
            .unwrap()
            .processed,
        1
    );
    replacement.run_maintenance(Some(3)).await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn maintenance_discards_removed_hooks_before_scheduling_the_next_wake() {
    use owlspace_server::jobs::MaintenanceContinuation;

    struct RetryAt(OffsetDateTime);
    impl MaintenanceHook for RetryAt {
        fn run<'a>(&'a self, _: &'a PgPool, _: u32) -> JobFuture<'a, MaintenanceHookResult> {
            Box::pin(std::future::ready(Ok(MaintenanceHookResult {
                processed: 0,
                continuation: MaintenanceContinuation::RetryAt(self.0),
            })))
        }
    }

    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let now = OffsetDateTime::now_utc().replace_nanosecond(0).unwrap();
    let later = now + time::Duration::hours(1);
    let sooner = now + time::Duration::minutes(1);
    // Keep both retry deadlines inside the same window regardless of wall time.
    sqlx::query(
        "UPDATE maintenance_pass SET cutoff_at=statement_timestamp(), ready_at=statement_timestamp(),
         next_start_at=$1, remaining_kinds=1<<18",
    )
    .bind(later + time::Duration::minutes(1))
    .execute(&pool)
    .await
    .unwrap();
    let jobs = ServerBuilder::single_organization(config(url.clone()))
        .with_maintenance_hook(RetryAt(later))
        .with_maintenance_hook(RetryAt(sooner))
        .build_server()
        .await
        .unwrap()
        .jobs
        .unwrap();
    assert_eq!(
        jobs.run_maintenance(None).await.unwrap().next_wake_at,
        Some(sooner)
    );
    drop(jobs);

    // Elapse the removed hook's retry without waiting for wall time.
    let past = now - time::Duration::seconds(1);
    sqlx::query("UPDATE maintenance_pass SET ready_at=$1, extension_retries=$2")
        .bind(past)
        .bind(sqlx::types::Json(std::collections::BTreeMap::from([
            (0, later),
            (1, past),
        ])))
        .execute(&pool)
        .await
        .unwrap();
    let replacement = ServerBuilder::single_organization(config(url))
        .with_maintenance_hook(RetryAt(later))
        .build_server()
        .await
        .unwrap()
        .jobs
        .unwrap();
    for _ in 0..2 {
        let outcome = replacement.run_maintenance(None).await.unwrap();
        assert_eq!(outcome.processed, 0);
        assert_eq!(outcome.next_wake_at, Some(later));
    }
    let removed_pending: bool =
        sqlx::query_scalar("SELECT extension_retries ? '1' FROM maintenance_pass")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!removed_pending);
}

#[tokio::test]
async fn maintenance_accepts_a_slow_hook_and_persists_hung_and_empty_hook_backoff() {
    use owlspace_server::jobs::MaintenanceContinuation;

    struct SlowHook;
    impl MaintenanceHook for SlowHook {
        fn run<'a>(&'a self, _: &'a PgPool, _: u32) -> JobFuture<'a, MaintenanceHookResult> {
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(750)).await;
                Ok(MaintenanceHookResult {
                    processed: 100,
                    ..MaintenanceHookResult::default()
                })
            })
        }
    }
    struct HungHook;
    impl MaintenanceHook for HungHook {
        fn run<'a>(&'a self, _: &'a PgPool, _: u32) -> JobFuture<'a, MaintenanceHookResult> {
            Box::pin(std::future::pending())
        }
    }
    struct EmptyHook;
    impl MaintenanceHook for EmptyHook {
        fn run<'a>(&'a self, _: &'a PgPool, _: u32) -> JobFuture<'a, MaintenanceHookResult> {
            Box::pin(std::future::ready(Ok(MaintenanceHookResult {
                processed: 0,
                continuation: MaintenanceContinuation::More,
            })))
        }
    }

    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let build = || {
        ServerBuilder::single_organization(config(url.clone()))
            .with_maintenance_hook(SlowHook)
            .with_maintenance_hook(HungHook)
            .with_maintenance_hook(EmptyHook)
            .build_server()
    };
    let mut jobs = build().await.unwrap().jobs.unwrap();
    let started = tokio::time::Instant::now();
    let first = jobs.run_maintenance(None).await.unwrap();
    assert_eq!(first.processed, 100, "the 750 ms hook completes");
    assert!(started.elapsed() >= Duration::from_secs(4));
    assert_eq!(maintenance_extension_state(&pool, 1).await.0, 1);
    assert_eq!(maintenance_extension_state(&pool, 2).await.0, 1);
    // Advance only the empty hook's due time; a replacement must keep its own
    // failure streak without touching the hung sibling's retry or re-running the slow hook.
    jobs = build().await.unwrap().jobs.unwrap();
    for (count, seconds) in [(2, 30), (3, 180), (4, 900), (5, 3600)] {
        // Keep one fixed cadence boundary comfortably ahead of the test retries.
        let past = OffsetDateTime::now_utc() - time::Duration::seconds(1);
        let (hung_count, hung_at) = maintenance_extension_state(&pool, 1).await;
        let future_hung = hung_at.max(past + time::Duration::minutes(10));
        sqlx::query("UPDATE maintenance_pass SET ready_at=$1, extension_retries=$2, next_start_at=clock_timestamp()+interval '6 hours'")
            .bind(past)
            .bind(sqlx::types::Json(std::collections::BTreeMap::from([(1, future_hung), (2, past)])))
            .execute(&pool).await.unwrap();
        let before = OffsetDateTime::now_utc();
        assert_eq!(jobs.run_maintenance(None).await.unwrap().processed, 0);
        let (observed_count, retry) = maintenance_extension_state(&pool, 2).await;
        let delay = time::Duration::seconds(seconds);
        assert_eq!(observed_count, count);
        assert!((before + delay..=OffsetDateTime::now_utc() + delay).contains(&retry));
        assert_eq!(maintenance_extension_state(&pool, 1).await.0, hung_count);
    }
    let past = OffsetDateTime::now_utc() - time::Duration::seconds(1);
    sqlx::query("UPDATE maintenance_pass SET ready_at=$1, extension_retries=jsonb_set(extension_retries,'{2}',$2)")
        .bind(past).bind(sqlx::types::Json(past)).execute(&pool).await.unwrap();
    jobs.run_maintenance(None).await.unwrap();
    let next_window = sqlx::query_scalar("SELECT next_start_at FROM maintenance_pass")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        maintenance_extension_state(&pool, 2).await,
        (6, next_window)
    );
}

async fn maintenance_extension_state(pool: &PgPool, hook: i32) -> (i32, OffsetDateTime) {
    let (count, retry): (i32, sqlx::types::Json<OffsetDateTime>) = sqlx::query_as(
        "SELECT (extension_stalls->>$1)::integer, extension_retries->$1 FROM maintenance_pass",
    )
    .bind(hook.to_string())
    .fetch_one(pool)
    .await
    .unwrap();
    (count, retry.0)
}

#[tokio::test]
async fn due_tick_keeps_a_healthy_deadline_when_a_sibling_fails() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    setup_jobs(&pool).await;
    let deadline = (OffsetDateTime::now_utc() + time::Duration::minutes(15))
        .replace_nanosecond(0)
        .unwrap();
    insert_job(&pool, deadline).await.unwrap();
    let built = ServerBuilder::single_organization(ServerConfig {
        scheduler: SchedulerMode::External,
        internal_shared_secret: Some(secret("scheduler-test-canary")),
        ..config(url)
    })
    .with_due_job_hook(TestJobs(None))
    .build_server()
    .await
    .unwrap();
    sqlx::query("ALTER TABLE runtime_device_logins RENAME TO unavailable_device_logins")
        .execute(&pool)
        .await
        .unwrap();
    let response = call(&built.router, TICK, Some(SECRET), "").await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let wake = response
        .headers()
        .get("x-owlspace-next-wake-at")
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(
        OffsetDateTime::parse(wake, &time::format_description::well_known::Rfc3339).unwrap(),
        deadline
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn file_tail_yield_preserves_history_and_resumes_the_unattempted_scope() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (_, org, _) = seed_cleanup_organization(&pool).await;
    let (first, second) = (Uuid::from_u128(1), Uuid::from_u128(2));
    sqlx::query(
        "INSERT INTO workspaces(organization_id,id,name) VALUES ($1,$2,'First'),($1,$3,'Second')",
    )
    .bind(org)
    .bind(first)
    .bind(second)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO workspace_usage(organization_id,workspace_id,space_files_bytes) VALUES ($1,$2,10),($1,$3,10)")
        .bind(org).bind(first).bind(second).execute(&pool).await.unwrap();
    let storage = tempfile::tempdir().unwrap();
    let jobs = ServerBuilder::single_organization(ServerConfig {
        storage: Some(owlspace_server::config::PayloadStorage::Local(
            storage.path().into(),
        )),
        ..config(url)
    })
    .build_server()
    .await
    .unwrap()
    .jobs
    .unwrap();
    let history = json!({"6":{"consecutive_stalls":2,"retry_at":OffsetDateTime::now_utc()-time::Duration::seconds(1)}});
    sqlx::query(
        "UPDATE maintenance_pass SET cutoff_at=clock_timestamp(), ready_at=clock_timestamp(),
        next_start_at=clock_timestamp()+interval '6 hours', remaining_kinds=1<<6, kind_stalls=$1",
    )
    .bind(&history)
    .execute(&pool)
    .await
    .unwrap();

    let mut blocked = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE file_maintenance_cursor IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *blocked)
        .await
        .unwrap();
    sqlx::query("UPDATE file_maintenance_cursor SET needs_retry=true")
        .execute(&mut *blocked)
        .await
        .unwrap();
    let (yielded, ()) = tokio::join!(jobs.run_maintenance(Some(20)), async {
        crate::feeds::wait_for_lock(&pool, "SELECT organization_id,scope_order,workspace_id,needs_revisit,needs_retry FROM file_maintenance_cursor").await;
        tokio::time::sleep(Duration::from_millis(2800)).await;
        blocked.commit().await.unwrap();
    });
    assert_eq!(yielded.unwrap().processed, 0);
    let state: (i32, i16, Value, Uuid, bool) = sqlx::query_as(
        "SELECT remaining_kinds,next_kind,kind_stalls,workspace_id,needs_retry
        FROM maintenance_pass CROSS JOIN file_maintenance_cursor",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state, (1 << 6, 7, history, Uuid::nil(), true));

    sqlx::raw_sql(
        "CREATE FUNCTION fail_first_reconciliation() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN IF NEW.workspace_id='00000000-0000-0000-0000-000000000001'::uuid THEN
            PERFORM pg_sleep(2.8);
            RAISE EXCEPTION 'fixture accounting failure';
        END IF;
        RETURN NEW; END $$;
        CREATE TRIGGER fail_first_reconciliation BEFORE UPDATE ON workspace_usage
            FOR EACH ROW EXECUTE FUNCTION fail_first_reconciliation();",
    )
    .execute(&pool)
    .await
    .unwrap();
    ready_maintenance_retry(&pool).await;
    let result = jobs.run_maintenance(Some(20)).await;
    assert!(
        matches!(
            result,
            Err(JobError::FileMaintenance {
                processed: 0,
                failed: 1,
                ..
            })
        ),
        "{result:?}"
    );
    let state: (i32, Uuid, bool, i64) = sqlx::query_as(
        "SELECT (kind_stalls->'6'->>'consecutive_stalls')::integer,workspace_id,needs_retry,
        (SELECT space_files_bytes FROM workspace_usage WHERE workspace_id=$1)
        FROM maintenance_pass CROSS JOIN file_maintenance_cursor",
    )
    .bind(second)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state, (3, first, true, 10));
    sqlx::query("DROP TRIGGER fail_first_reconciliation ON workspace_usage")
        .execute(&pool)
        .await
        .unwrap();
    ready_maintenance_retry(&pool).await;
    jobs.run_maintenance(Some(20)).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT space_files_bytes FROM workspace_usage WHERE workspace_id=$1"
        )
        .bind(second)
        .fetch_one(&pool)
        .await
        .unwrap(),
        0
    );
}
