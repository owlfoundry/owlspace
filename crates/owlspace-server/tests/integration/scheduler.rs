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
    jobs::{DueJobHook, DueJobOutcome, JobError, JobFuture, MaintenanceHook},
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
            assert_eq!(receive(&mut observed).await.0, expected_batch);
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

impl MaintenanceHook for FailingHook {
    fn run<'a>(&'a self, _: &'a PgPool, _: u32) -> JobFuture<'a, u64> {
        Box::pin(async { Err(JobError::HookFailed) })
    }
}

struct EnqueueOnMaintenance(OffsetDateTime);

impl MaintenanceHook for EnqueueOnMaintenance {
    fn run<'a>(&'a self, pool: &'a PgPool, _: u32) -> JobFuture<'a, u64> {
        Box::pin(async move {
            insert_job(pool, self.0).await?;
            Ok(1)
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
        .with_maintenance_hook(FailingHook)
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
    assert_eq!(
        result,
        DueJobOutcome {
            processed: 1,
            next_wake_at: Some(future)
        }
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

    // Drive a real failure in the Core pruning phase. It is returned to the caller rather
    // than being hidden as a hook retry or running hooks on a failed maintenance pass.
    sqlx::query("ALTER TABLE invites RENAME TO unavailable_invites")
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        jobs.run_maintenance(None).await,
        Err(JobError::Database(_))
    ));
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
    assert_eq!(
        first,
        DueJobOutcome {
            processed: 7,
            next_wake_at: None
        }
    );
    let remaining_keys: Vec<String> =
        sqlx::query_scalar("SELECT key FROM idempotency_records ORDER BY expires_at")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(remaining_keys, ["-1", "1"]);
    let codes: Vec<String> =
        sqlx::query_scalar("SELECT label FROM pat_exchange_codes ORDER BY expires_at")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(codes, ["consumed", "live"]);
    let sessions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM bff_sessions WHERE expires_at <= clock_timestamp()",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(sessions, 1);
    let remaining_stale: Uuid = sqlx::query_scalar(
        "SELECT id FROM bff_sessions WHERE refresh_deadline <= clock_timestamp()",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(remaining_stale, stale_sessions[1]);
    guard.rollback().await.unwrap();

    let second = runner.run_maintenance(Some(1)).await.unwrap();
    assert_eq!(second.processed, 6);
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

struct GatedMaintenance {
    start: Arc<Notify>,
    shutdown: watch::Receiver<()>,
    future: OffsetDateTime,
}

impl MaintenanceHook for GatedMaintenance {
    fn run<'a>(&'a self, pool: &'a PgPool, _: u32) -> JobFuture<'a, u64> {
        Box::pin(async move {
            let mut shutdown = self.shutdown.clone();
            tokio::select! {
                () = self.start.notified() => {
                    insert_job(pool, self.future).await?;
                    Ok(1)
                }
                _ = shutdown.changed() => Ok(0),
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
async fn scheduler_file_maintenance_resumes_after_failure_and_reconciles_tail() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let (_, organization, _) = seed_cleanup_organization(&pool).await;
    let bad = Uuid::from_u128(1);
    let good = Uuid::from_u128(2);
    sqlx::query(
        "INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'Broken'),($1,$3,'Tail')",
    )
    .bind(organization)
    .bind(bad)
    .bind(good)
    .execute(&pool)
    .await
    .unwrap();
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
        CHECK (workspace_id <> '00000000-0000-0000-0000-000000000001' OR space_files_bytes <> 0)",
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
    assert!(matches!(
        jobs.run_maintenance(Some(1)).await,
        Err(JobError::FileMaintenance {
            processed: 0,
            failed: 1,
            ..
        })
    ));
    assert_eq!(
        sqlx::query_scalar::<_, Uuid>("SELECT workspace_id FROM file_maintenance_cursor")
            .fetch_one(&pool)
            .await
            .unwrap(),
        bad
    );
    jobs.run_maintenance(Some(1)).await.unwrap();
    let tail: i64 =
        sqlx::query_scalar("SELECT space_files_bytes FROM workspace_usage WHERE workspace_id=$1")
            .bind(good)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(tail, 0);
}
