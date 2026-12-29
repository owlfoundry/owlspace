use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU8, AtomicU16, Ordering},
};

use axum::{
    Json, Router,
    http::{Method, StatusCode},
    routing::post,
};
use owlspace_server::{
    BuiltServer, ServerBuilder, ServerMode,
    config::ServerConfig,
    dispatch::{
        AgentPresence, AttemptFence, AttentionBlocker, Availability, CarrierFence, Claim,
        ClaimFence, CompletionOutcome, DeliveryError, DeliveryInput, DeliveryTransport,
        ExecutionTarget, ExecutorFuture, ManagedAgentExecutor, ManagedClaim, Offer, Reconciliation,
        Refusal, TaskStatus, TransportDisposition, UnavailableReason,
    },
};
use owlspace_types::dispatch::DeliveryChannelEntry;
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio::{net::TcpListener, sync::watch, task::JoinHandle};

use super::*;
use crate::common::auth::{Browser, secret};

pub(super) async fn core(
    url: String,
    builder: impl FnOnce(ServerBuilder) -> ServerBuilder,
) -> BuiltServer {
    core_with_gateway(url, None, builder).await
}

async fn core_with_gateway(
    url: String,
    gateway_url: Option<String>,
    builder: impl FnOnce(ServerBuilder) -> ServerBuilder,
) -> BuiltServer {
    builder(ServerBuilder::single_organization(ServerConfig {
        gateway_url,
        database_url: Some(secret(url)),
        mode: ServerMode::Core,
        internal_shared_secret: Some(secret("dispatch-integration-private")),
        ..ServerConfig::default()
    }))
    .build_server()
    .await
    .unwrap()
}

pub(super) struct Gateway {
    url: String,
    status: Arc<AtomicU16>,
    pushes: Arc<Mutex<Vec<Value>>>,
    task: JoinHandle<()>,
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Gateway {
    pub(super) async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let status = Arc::new(AtomicU16::new(200));
        let pushes = Arc::new(Mutex::new(Vec::new()));
        let (s, p) = (status.clone(), pushes.clone());
        let app = Router::new().route(
            "/internal/ws/push",
            post(move |Json(body): Json<Value>| {
                let (s, p) = (s.clone(), p.clone());
                async move {
                    p.lock().unwrap().push(body);
                    match s.load(Ordering::Relaxed) {
                        410 => (StatusCode::GONE, Json(json!({"reason":"not_connected"}))),
                        503 => (
                            StatusCode::SERVICE_UNAVAILABLE,
                            Json(json!({"reason":"pending_open"})),
                        ),
                        _ => (StatusCode::OK, Json(json!({"delivered":1}))),
                    }
                }
            }),
        );
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Self {
            url,
            status,
            pushes,
            task,
        }
    }

    fn wakeup(&self, delivery: Uuid, epoch: i64, generation: i64) -> Option<Value> {
        self.pushes
            .lock()
            .unwrap()
            .iter()
            .find(|push| {
                let frame = &push["frame"];
                push["epoch"] == epoch
                    && frame["type"] == "wakeup"
                    && frame["delivery_id"] == json!(delivery)
                    && frame["attempt_generation"] == generation
            })
            .cloned()
    }
}

pub(super) async fn open_carrier(
    f: &Fixture,
    agent: Uuid,
    gateway: &Gateway,
    local: bool,
) -> (Uuid, i64) {
    let machine: Uuid = sqlx::query_scalar("SELECT machine_id FROM agents WHERE id=$1")
        .bind(agent)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    if local {
        sqlx::query("UPDATE machines SET kind='local_daemon' WHERE id=$1")
            .bind(machine)
            .execute(&f.pool)
            .await
            .unwrap();
    }
    sqlx::query(
        "INSERT INTO machine_credentials(id,organization_id,machine_id,verifier,credential_version)
        VALUES (gen_random_uuid(),$1,$2,decode(repeat('00',32),'hex'),1) ON CONFLICT DO NOTHING",
    )
    .bind(f.scope.organization_id)
    .bind(machine)
    .execute(&f.pool)
    .await
    .unwrap();
    let epoch=sqlx::query_scalar("INSERT INTO ws_connections(organization_id,workspace_id,kind,principal_id,machine_id,
        credential_version,daemon_generation,gateway_url,state) VALUES($1,$2,'machine',$3::uuid::text,$3,1,gen_random_uuid(),$4,'open') RETURNING connection_epoch")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(machine).bind(&gateway.url).fetch_one(&f.pool).await.unwrap();
    (machine, epoch)
}

pub(super) async fn reserved(f: &Fixture, target: Uuid) -> (Card, Uuid) {
    let board = f.board("Delivery test").await;
    let card = f.create(human(f.owner), board, "PRIVATE card title").await;
    let card = f.move_default(&card, Category::Ready).await;
    let id = f
        .kanban()
        .dispatch_card(
            f.scope,
            human(f.owner),
            rev(card.id, card.revision),
            target,
            &format!("dispatch-{}", card.id),
        )
        .await
        .unwrap()
        .delivery_id
        .unwrap();
    (card, id)
}

pub(super) async fn from_offer(f: &Fixture, id: Uuid) -> CarrierFence {
    let (machine_id,carrier_epoch,attempt_generation):(Uuid,i64,i64)=sqlx::query_as("SELECT machine_id,offer_epoch,attempt_generation FROM deliveries WHERE id=$1 AND state='offered'")
        .bind(id).fetch_one(&f.pool).await.unwrap();
    CarrierFence {
        machine_id,
        carrier_epoch,
        attempt: AttemptFence {
            workspace: f.scope,
            delivery_id: id,
            attempt_generation,
        },
    }
}

async fn row(f: &Fixture, id: Uuid) -> (String, i64, Option<OffsetDateTime>) {
    sqlx::query_as("SELECT state,attempt_generation,claim_by FROM deliveries WHERE id=$1")
        .bind(id)
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

async fn due(f: &Fixture, id: Uuid) {
    sqlx::query("UPDATE deliveries SET retry_at=clock_timestamp()-interval '1 second' WHERE id=$1")
        .bind(id)
        .execute(&f.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn hot_drain_and_recovery_share_offer_deadline_and_transport_dispositions() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    let (_, epoch) = open_carrier(&f, target.agent_id, &gateway, true).await;
    let built = core(url, std::convert::identity).await;
    let jobs = built.jobs.unwrap();
    assert_eq!(jobs.run_due_jobs(None).await.unwrap().next_wake_at, None);
    let (_, id) = reserved(&f, target.agent_id).await;
    let worker = built.drain_worker.unwrap();
    let (stop, shutdown) = watch::channel(());
    worker
        .wake_coordinator()
        .arm_earlier(OffsetDateTime::now_utc());
    let task = worker.spawn(shutdown);
    let body = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(push) = gateway.wakeup(id, epoch, 1) {
                break push;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the first attempt must push a wakeup to the selected carrier");
    stop.send(()).unwrap();
    task.await.unwrap();
    let (before, generation, deadline) = row(&f, id).await;
    assert_eq!(before, "offered");
    assert_eq!(generation, 1);
    assert_eq!(body["epoch"], epoch);
    let fields = body["frame"].as_object().unwrap();
    assert_eq!(fields.len(), 12);
    assert_eq!(fields["type"], "wakeup");
    assert_eq!(fields["target_agent_id"], target.agent_id.to_string());
    assert_eq!(fields["route"], json!({"mode":"greenfield"}));
    assert!(!body.to_string().contains("PRIVATE"));
    // Model retained observation metadata at the offer boundary to exercise both
    // same-generation retry and generation advance on this exact delivery row.
    sqlx::query("UPDATE deliveries SET route_resolution='greenfield_fallback' WHERE id=$1")
        .bind(id)
        .execute(&f.pool)
        .await
        .unwrap();
    let resolution = || {
        sqlx::query_scalar::<_, Option<String>>(
            "SELECT route_resolution FROM deliveries WHERE id=$1",
        )
        .bind(id)
        .fetch_one(&f.pool)
    };
    gateway.status.store(503, Ordering::Relaxed);
    due(&f, id).await;
    assert_eq!(jobs.run_due_jobs(None).await.unwrap().processed, 1);
    assert_eq!(row(&f, id).await, (before.clone(), generation, deadline));
    assert_eq!(
        resolution().await.unwrap().as_deref(),
        Some("greenfield_fallback")
    );
    gateway.status.store(410, Ordering::Relaxed);
    due(&f, id).await;
    jobs.run_due_jobs(None).await.unwrap();
    let gone: bool = sqlx::query_scalar(
        "SELECT NOT EXISTS(SELECT 1 FROM ws_connections WHERE connection_epoch=$1)",
    )
    .bind(epoch)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert!(gone);
    assert_eq!(row(&f, id).await, (before.clone(), generation, deadline));
    gateway.status.store(200, Ordering::Relaxed);
    open_carrier(&f, target.agent_id, &gateway, true).await;
    due(&f, id).await;
    jobs.run_due_jobs(None).await.unwrap();
    assert_eq!(row(&f, id).await, (before, generation + 1, deadline));
    assert_eq!(resolution().await.unwrap(), None);
}

#[tokio::test]
async fn external_tick_returns_the_settled_five_second_retry() {
    use axum::{body::Body, http::Request};
    use owlspace_server::{NEXT_WAKE_AT_HEADER, SchedulerMode};
    use time::format_description::well_known::Rfc3339;
    use tower::ServiceExt as _;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    gateway.status.store(503, Ordering::Relaxed);
    let target = agent(&f, DeliveryPurpose::Work).await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let built = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(secret(url)),
        mode: ServerMode::Core,
        scheduler: SchedulerMode::External,
        internal_shared_secret: Some(secret("dispatch-integration-private")),
        ..ServerConfig::default()
    })
    .build_server()
    .await
    .unwrap();
    assert!(built.scheduler.is_none() && built.drain_worker.is_none());

    let (_, id) = reserved(&f, target.agent_id).await;
    assert_eq!(row(&f, id).await.0, "pending");
    assert!(gateway.pushes.lock().unwrap().is_empty());

    let now =
        || sqlx::query_scalar::<_, OffsetDateTime>("SELECT clock_timestamp()").fetch_one(&f.pool);
    let start = now().await.unwrap();
    let response = built
        .router
        .oneshot(
            Request::post("/internal/jobs/tick")
                .header("authorization", "Bearer dispatch-integration-private")
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    let end = now().await.unwrap();
    let header = OffsetDateTime::parse(
        response.headers()[NEXT_WAKE_AT_HEADER].to_str().unwrap(),
        &Rfc3339,
    )
    .unwrap();
    let body = crate::common::auth::expect(response, StatusCode::OK).await;
    let (retry, has_lease): (OffsetDateTime, bool) = sqlx::query_as("SELECT retry_at, attempt_lease_until IS NOT NULL FROM deliveries WHERE id=$1 AND state='offered'")
        .bind(id).fetch_one(&f.pool).await.unwrap();
    assert!(!has_lease);
    assert_eq!(gateway.pushes.lock().unwrap().len(), 1);
    assert_eq!(header, retry);
    assert_eq!(
        OffsetDateTime::parse(body["next_wake_at"].as_str().unwrap(), &Rfc3339).unwrap(),
        retry
    );
    let delay = time::Duration::seconds(5);
    assert!((start + delay..=end + delay).contains(&retry));
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one carrier and project cover the offer, configuration fence and terminal refusals"
)]
async fn multi_root_offers_keep_the_project_and_stop_retrying_on_refusal() {
    use crate::common::auth::{PASSWORD, call, expect, login};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    let (machine, epoch) = open_carrier(&f, target.agent_id, &gateway, true).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let (project, primary, extra) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    sqlx::query("WITH p AS (INSERT INTO workspace_projects
        (organization_id,workspace_id,id,name,primary_root_id) VALUES($1,$2,$3,'Project',$4)
        RETURNING organization_id,workspace_id,id) INSERT INTO workspace_project_roots
        (organization_id,workspace_id,project_id,id,logical_name,match_name,position)
        SELECT p.organization_id,p.workspace_id,p.id,root.id,root.name,root.name,root.position FROM p
        CROSS JOIN (VALUES($4::uuid,'frontend',0),($5::uuid,'backend',1)) root(id,name,position)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(project).bind(primary).bind(extra)
        .execute(&f.pool).await.unwrap();
    sqlx::query("UPDATE workspaces SET default_project_id=$2 WHERE id=$1")
        .bind(f.scope.workspace_id)
        .bind(project)
        .execute(&f.pool)
        .await
        .unwrap();
    let (_, first) = reserved(&f, target.agent_id).await;
    jobs.run_due_jobs(None).await.unwrap();
    let frame = gateway.wakeup(first, epoch, 1).unwrap();
    let version: i64 = sqlx::query_scalar("SELECT binding_version FROM machines WHERE id=$1")
        .bind(machine)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(frame["frame"]["wire_version"], 2);
    assert_eq!(
        frame["frame"]["route"],
        json!({"mode":"project","project_id":project,
        "binding_version":version})
    );

    let (browser, _) = login(&f.app, "owner@example.test", PASSWORD).await;
    let endpoint = format!(
        "/api/browser/organizations/{}/workspaces/{}/projects/{project}",
        f.scope.organization_id, f.scope.workspace_id
    );
    for (revision, flip) in [(1, false), (2, true)] {
        expect(
            call(
                &f.app,
                Method::PUT,
                &endpoint,
                json!({
                    "expected_revision":revision,"name":"Renamed",
                    "roots":[{"root_id":primary,"logical_name":"frontend","primary":!flip},
                        {"root_id":extra,"logical_name":"backend","primary":flip}]
                }),
                Some(&browser),
            )
            .await,
            StatusCode::OK,
        )
        .await;
        let (state, route_project, reason): (String, Option<Uuid>, Option<String>) =
            sqlx::query_as("SELECT state,project_id,reason FROM deliveries WHERE id=$1")
                .bind(first)
                .fetch_one(&f.pool)
                .await
                .unwrap();
        assert_eq!(route_project, Some(project));
        if flip {
            assert_eq!(
                (state.as_str(), reason.as_deref()),
                ("superseded", Some("project_route_changed"))
            );
        } else {
            assert_eq!((state.as_str(), reason.as_deref()), ("offered", None));
        }
    }
    let new_version: i64 = sqlx::query_scalar("SELECT binding_version FROM machines WHERE id=$1")
        .bind(machine)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(new_version, version + 1);
    for (refusal, reason) in [
        (
            Refusal::ProjectRootsUnavailable,
            "project_roots_unavailable",
        ),
        (Refusal::MultiRootUnsupported, "multi_root_unsupported"),
    ] {
        let (_, next) = reserved(&f, target.agent_id).await;
        jobs.run_due_jobs(None).await.unwrap();
        assert_eq!(
            gateway.wakeup(next, epoch, 1).unwrap()["frame"]["route"]["binding_version"],
            new_version
        );
        assert_eq!(
            jobs.dispatch()
                .not_accepted(from_offer(&f, next).await, refusal)
                .await
                .unwrap(),
            TransportDisposition::Refused
        );
        let settled: (String, String, Option<OffsetDateTime>) =
            sqlx::query_as("SELECT state,reason,retry_at FROM deliveries WHERE id=$1")
                .bind(next)
                .fetch_one(&f.pool)
                .await
                .unwrap();
        assert_eq!(settled, ("failed".into(), reason.into(), None));
    }
}

async fn machine_event(
    app: &Router,
    offer: CarrierFence,
    frame: Value,
) -> axum::response::Response {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt as _;
    let machine = offer.machine_id;
    let event = json!({
        "carrier":{"kind":"machine","workspace_id":offer.attempt.workspace.workspace_id,"principal_id":machine,"machine_id":machine,"epoch":offer.carrier_epoch},
        "event":{"type":"machine_frame","frame":frame}
    });
    app.clone()
        .oneshot(
            Request::post("/internal/ws/event")
                .header("authorization", "Bearer dispatch-integration-private")
                .header("content-type", "application/json")
                .body(Body::from(event.to_string()))
                .unwrap(),
        )
        .await
        .unwrap()
}

fn refusal_frame(offer: CarrierFence, reason: &str, confirmed: bool) -> Value {
    let mut frame = json!({"type":"not_accepted","delivery_id":offer.attempt.delivery_id,
        "attempt_generation":offer.attempt.attempt_generation,"reason":reason});
    if confirmed {
        frame["confirmed_incompatible"] = json!(true);
    }
    frame
}

fn event_wake(response: &axum::response::Response) -> OffsetDateTime {
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    OffsetDateTime::parse(
        response.headers()[owlspace_server::NEXT_WAKE_AT_HEADER]
            .to_str()
            .unwrap(),
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap()
}

#[tokio::test]
async fn websocket_admission_backoff_preserves_dirty_generation_and_duplicate_receipt_deadline() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let built = core_with_gateway(url, Some(gateway.url.clone()), std::convert::identity).await;
    let jobs = built.jobs.unwrap();
    let (_, id) = reserved(&f, target.agent_id).await;
    let dirty = || {
        sqlx::query_as::<_, (i64, Option<OffsetDateTime>)>(
            "SELECT status_dirty_generation,status_dirty_at FROM deliveries WHERE id=$1",
        )
        .bind(id)
        .fetch_one(&f.pool)
    };
    let now =
        || sqlx::query_scalar::<_, OffsetDateTime>("SELECT clock_timestamp()").fetch_one(&f.pool);
    jobs.run_due_jobs(None).await.unwrap();
    let episode = dirty().await.unwrap();
    for (delay, reason) in [
        (5, "capacity"),
        (15, "draining"),
        (30, "capacity"),
        (60, "draining"),
        (120, "capacity"),
        (120, "capacity"),
    ] {
        let offer = from_offer(&f, id).await;
        let before = now().await.unwrap();
        let response =
            machine_event(&built.router, offer, refusal_frame(offer, reason, false)).await;
        let after = now().await.unwrap();
        let retry: OffsetDateTime =
            sqlx::query_scalar("SELECT retry_at FROM deliveries WHERE id=$1")
                .bind(id)
                .fetch_one(&f.pool)
                .await
                .unwrap();
        let base = time::Duration::seconds(delay);
        assert!(
            (before + base..=after + base + time::Duration::milliseconds(500)).contains(&retry)
        );
        assert_eq!(event_wake(&response), retry);
        assert_eq!(dirty().await.unwrap(), episode);
        due(&f, id).await;
        jobs.run_due_jobs(None).await.unwrap();
    }
    let offer = from_offer(&f, id).await;
    let receipt = json!({"type":"receipt","delivery_id":id,"attempt_generation":offer.attempt.attempt_generation});
    let deadline = row(&f, id).await.2.unwrap();
    for _ in 0..2 {
        assert_eq!(
            event_wake(&machine_event(&built.router, offer, receipt.clone()).await),
            deadline
        );
        assert_eq!(dirty().await.unwrap(), episode);
    }
    let rejected = machine_event(
        &built.router,
        offer,
        refusal_frame(offer, "incompatible", true),
    )
    .await;
    assert_eq!(rejected.status(), StatusCode::NO_CONTENT);
    assert_eq!(row(&f, id).await.0, "receipted");
    assert_eq!(dirty().await.unwrap(), episode);
}

#[tokio::test]
async fn websocket_incompatible_ends_confirmed_offers_and_two_legacy_refusals() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let built = core_with_gateway(url, Some(gateway.url.clone()), std::convert::identity).await;
    let jobs = built.jobs.unwrap();
    for confirmed in [true, false] {
        let (card, id) = reserved(&f, target.agent_id).await;
        jobs.run_due_jobs(None).await.unwrap();
        if !confirmed {
            let offer = from_offer(&f, id).await;
            let wake = event_wake(
                &machine_event(
                    &built.router,
                    offer,
                    refusal_frame(offer, "incompatible", false),
                )
                .await,
            );
            assert!(wake > OffsetDateTime::now_utc());
            assert_eq!(row(&f, id).await.0, "pending");
            due(&f, id).await;
            jobs.run_due_jobs(None).await.unwrap();
        }
        let offer = from_offer(&f, id).await;
        let wake = event_wake(
            &machine_event(
                &built.router,
                offer,
                refusal_frame(offer, "incompatible", confirmed),
            )
            .await,
        );
        assert!(wake <= OffsetDateTime::now_utc());
        let settled: (String, String) =
            sqlx::query_as("SELECT state,reason FROM deliveries WHERE id=$1")
                .bind(id)
                .fetch_one(&f.pool)
                .await
                .unwrap();
        assert_eq!(settled, ("failed".into(), "executor_refused".into()));
        assert_eq!(f.state(card.id).await.0, Category::Blocked);
    }

    let (_, racing) = reserved(&f, target.agent_id).await;
    jobs.run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, racing).await;
    let receipt = json!({"type":"receipt","delivery_id":racing,"attempt_generation":offer.attempt.attempt_generation});
    let (accepted, refused) = tokio::join!(
        machine_event(&built.router, offer, receipt),
        machine_event(
            &built.router,
            offer,
            refusal_frame(offer, "incompatible", true)
        ),
    );
    assert_eq!(refused.status(), StatusCode::NO_CONTENT);
    if accepted.status() == StatusCode::NO_CONTENT {
        assert_eq!(row(&f, racing).await.0, "receipted");
    } else {
        assert_eq!(accepted.status(), StatusCode::FORBIDDEN);
        assert_eq!(row(&f, racing).await.0, "failed");
    }
}

#[tokio::test]
async fn ordinary_refusals_keep_the_first_claim_deadline_until_expiry() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let (card, id) = reserved(&f, target.agent_id).await;
    jobs.run_due_jobs(None).await.unwrap();
    let (_, first_generation, first_claim_by) = row(&f, id).await;
    assert!(first_claim_by.is_some());
    let pending_since = || {
        sqlx::query_scalar::<_, OffsetDateTime>("SELECT pending_since FROM deliveries WHERE id=$1")
            .bind(id)
            .fetch_one(&f.pool)
    };
    let initial_pending = pending_since().await.unwrap();
    for (index, refusal) in [Refusal::Capacity, Refusal::Draining, Refusal::Incompatible]
        .into_iter()
        .enumerate()
    {
        let offer = from_offer(&f, id).await;
        assert_eq!(
            offer.attempt.attempt_generation,
            first_generation + i64::try_from(index).unwrap()
        );
        assert_eq!(
            jobs.dispatch().not_accepted(offer, refusal).await.unwrap(),
            TransportDisposition::Refused
        );
        let (state, generation, deadline) = row(&f, id).await;
        assert_eq!(
            (state.as_str(), generation, deadline),
            ("pending", offer.attempt.attempt_generation, first_claim_by)
        );
        assert_eq!(pending_since().await.unwrap(), initial_pending);
        if index < 2 {
            due(&f, id).await;
            jobs.run_due_jobs(None).await.unwrap();
            assert_eq!(row(&f, id).await.2, first_claim_by);
        }
    }
    sqlx::query("UPDATE deliveries SET claim_by=clock_timestamp()-interval '1 second',retry_at=clock_timestamp()+interval '1 hour' WHERE id=$1")
        .bind(id).execute(&f.pool).await.unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let (state, reason): (String, String) =
        sqlx::query_as("SELECT state,reason FROM deliveries WHERE id=$1")
            .bind(id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(
        (state.as_str(), reason.as_str()),
        ("failed", "claim_deadline_expired")
    );
    assert_eq!(f.state(card.id).await.0, Category::Blocked);
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one claimed-work lifecycle covers completion and natural expiry"
)]
async fn claimed_work_can_write_renew_complete_and_expire_after_an_active_cross_board_move() {
    use owlspace_server::kanban::{CardChange, CardUpdate, links::CardReference};
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let dispatch = jobs.dispatch();
    let destination = f.board("Destination").await;
    let other_project = Uuid::new_v4();
    sqlx::query("WITH p AS (INSERT INTO workspace_projects (organization_id,workspace_id,id,name,primary_root_id) VALUES ($1,$2,$3,'Destination project', $3) RETURNING organization_id,workspace_id,id,name) INSERT INTO workspace_project_roots (organization_id,workspace_id,project_id,id,logical_name,match_name,position) SELECT organization_id,workspace_id,id,id,name,name,0 FROM p").bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(other_project).execute(&f.pool).await.unwrap();
    sqlx::query("UPDATE boards SET project_id=$2 WHERE id=$1")
        .bind(destination)
        .bind(other_project)
        .execute(&f.pool)
        .await
        .unwrap();
    for expire_lease in [false, true] {
        let (card, id) = reserved(&f, target.agent_id).await;
        jobs.run_due_jobs(None).await.unwrap();
        let offer = from_offer(&f, id).await;
        let Claim::Held { lease, .. } = dispatch
            .claim(
                &target.credential,
                offer.attempt,
                Some(FIXTURE_BINDING_VERSION),
            )
            .await
            .unwrap()
        else {
            panic!("expected work claim")
        };
        let fence = ClaimFence {
            attempt: offer.attempt,
            claim_generation: lease.claim_generation,
            carrier_epoch: Some(offer.carrier_epoch),
        };
        let active = f
            .kanban()
            .get_card(f.scope, human(f.owner), CardReference::Id(card.id))
            .await
            .unwrap()
            .card;
        let moved = f
            .move_to(&active, f.location(destination, Category::Active).await)
            .await;
        assert_eq!(moved.board_id, destination);
        let binding: (Uuid, Option<Uuid>, String) =
            sqlx::query_as("SELECT board_id,project_id,state FROM deliveries WHERE id=$1")
                .bind(id)
                .fetch_one(&f.pool)
                .await
                .unwrap();
        assert_eq!(binding, (card.board_id, None, "claimed".into()));
        let renewed = dispatch
            .renew(&target.credential, fence, true)
            .await
            .unwrap();
        assert_eq!(renewed.run_fence, lease.run_fence);
        assert!(renewed.lease_until >= lease.lease_until);
        let updated = f
            .apply(
                Caller::Agent(&target.credential),
                Command::Card(CardChange {
                    card: rev(moved.id, moved.revision),
                    run_fence: lease.run_fence,
                    action: CardAction::Update(CardUpdate {
                        title: Some("Written under retained fence".into()),
                        ..Default::default()
                    }),
                }),
            )
            .await
            .unwrap()
            .card
            .unwrap();
        assert_eq!(updated.title, "Written under retained fence");
        if expire_lease {
            expire(&f, id, "lease_until").await;
            jobs.run_due_jobs(None).await.unwrap();
            assert_eq!(row(&f, id).await.0, "failed");
            let snapshot = f
                .kanban()
                .get_card(f.scope, human(f.owner), CardReference::Id(card.id))
                .await
                .unwrap()
                .card;
            assert_eq!(
                (snapshot.board_id, snapshot.category),
                (destination, Category::Blocked)
            );
            assert!(
                dispatch
                    .renew(&target.credential, fence, true)
                    .await
                    .is_err()
            );
        } else {
            dispatch
                .complete(
                    &target.credential,
                    fence,
                    Uuid::new_v4(),
                    CompletionOutcome::Succeeded,
                )
                .await
                .unwrap();
            assert_eq!(row(&f, id).await.0, "succeeded");
        }
    }
}

#[tokio::test]
async fn direct_claim_preserves_selection_and_transport_refusal_cannot_overwrite_it() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let (card, id) = reserved(&f, target.agent_id).await;
    let selection: (Option<Uuid>, Option<Uuid>) = sqlx::query_as(
        "SELECT authorizer_account_id,authorizer_principal_id FROM deliveries WHERE id=$1",
    )
    .bind(id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let transport = from_offer(&f, id).await;
    let d = jobs.dispatch();
    assert!(matches!(
        d.claim(&target.credential, transport.attempt, Some(-1))
            .await,
        Err(DeliveryError::BindingStale { .. })
    ));
    assert_eq!(
        d.reconcile(&target.credential, transport.attempt)
            .await
            .unwrap(),
        Reconciliation::Claimable
    );
    let Claim::Held {
        lease,
        input: DeliveryInput::Card(input),
    } = d
        .claim(
            &target.credential,
            transport.attempt,
            Some(FIXTURE_BINDING_VERSION),
        )
        .await
        .unwrap()
    else {
        panic!("work claim")
    };
    assert_eq!(input.category, Category::Active);
    assert!(lease.run_fence.is_some());
    let recorded: (Option<Uuid>, Option<Uuid>) = sqlx::query_as(
        "SELECT authorizer_account_id,authorizer_principal_id FROM work_claims WHERE card_id=$1",
    )
    .bind(card.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(selection, recorded);
    let (ack, refusal) = tokio::join!(
        d.receipt(transport),
        d.not_accepted(transport, Refusal::Capacity)
    );
    assert_eq!(ack.unwrap(), TransportDisposition::AlreadyAccepted);
    assert_eq!(refusal.unwrap(), TransportDisposition::AlreadyAccepted);
    assert_eq!(
        d.reconcile(&target.credential, transport.attempt)
            .await
            .unwrap(),
        Reconciliation::HeldByCaller(lease)
    );
    let fence = ClaimFence {
        attempt: transport.attempt,
        claim_generation: lease.claim_generation,
        carrier_epoch: Some(transport.carrier_epoch),
    };
    let op = Uuid::new_v4();
    let done = d
        .complete(&target.credential, fence, op, CompletionOutcome::Failed)
        .await
        .unwrap();
    assert_eq!(
        d.complete(&target.credential, fence, op, CompletionOutcome::Failed)
            .await
            .unwrap(),
        done
    );
    assert!(matches!(
        d.complete(&target.credential, fence, op, CompletionOutcome::Succeeded)
            .await,
        Err(DeliveryError::TerminalConflict)
    ));
    assert!(d.report(&target.credential, fence, None).await.is_err());
    let (system_opened, opener): (bool, Option<Uuid>) =
        sqlx::query_as("SELECT system_opened,opener_principal_id FROM blocking_gates WHERE id=$1")
            .bind(done.gate_id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!((system_opened, opener), (false, Some(target.agent_id)));
    let history:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM card_activity WHERE card_id=$1 AND principal_kind='agent' AND actor_principal_id=$2 AND operation='gate_opened')")
        .bind(card.id).bind(target.agent_id).fetch_one(&f.pool).await.unwrap();
    assert!(history);
}

async fn channel_delivery(f: &Fixture, message: Uuid) -> Uuid {
    sqlx::query_scalar("SELECT id FROM deliveries WHERE source_id=$1")
        .bind(message)
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

async fn claim_attention(
    f: &Fixture,
    jobs: &owlspace_server::jobs::JobRunner,
    id: Uuid,
    agent: &AgentCredentialIssued,
) -> (ClaimFence, Box<owlspace_server::dispatch::ChannelInput>) {
    let transport = from_offer(f, id).await;
    let attempt = transport.attempt;
    let Claim::Held {
        lease,
        input: DeliveryInput::Channel(input),
    } = jobs
        .dispatch()
        .claim(&agent.credential, attempt, None)
        .await
        .unwrap()
    else {
        panic!("expected attention claim")
    };
    assert_eq!(lease.run_fence, None);
    (
        ClaimFence {
            attempt,
            claim_generation: lease.claim_generation,
            carrier_epoch: Some(transport.carrier_epoch),
        },
        input,
    )
}

async fn expire(f: &Fixture, id: Uuid, column: &str) {
    let statement = match column {
        "claim_by" => {
            "UPDATE deliveries SET claim_by=clock_timestamp()-interval '1 second' WHERE id=$1"
        }
        "lease_until" => {
            "UPDATE deliveries SET lease_until=clock_timestamp()-interval '1 second' WHERE id=$1"
        }
        _ => panic!("unexpected deadline"),
    };
    sqlx::query(statement)
        .bind(id)
        .execute(&f.pool)
        .await
        .unwrap();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn parked_channel_offer_waits_for_the_exact_blocker_across_epochs() {
    use super::http::{owner, root};
    use crate::{channels::http::Credential, common::auth::BROWSER};
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    open_carrier(&f, target.agent_id, &gateway, false).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let channels = Channels::new(&f.auth);
    let human = channels::Caller::Human(account(&f));
    let mut channel = channel(&f, Kind::Public, "Attention").await;
    let msg = send(
        &f,
        &channels,
        human,
        &channel,
        "First turn",
        Some(target.agent_id),
    )
    .await
    .message_id
    .unwrap();
    let blocker = channel_delivery(&f, msg).await;
    jobs.run_due_jobs(None).await.unwrap();
    let (claim, _) = claim_attention(&f, &jobs, blocker, &target).await;
    channel = channels
        .apply(
            f.scope,
            human,
            channel.id,
            channels::Command::Reset {
                expected_thread_epoch: channel.thread_epoch,
            },
        )
        .await
        .unwrap()
        .channel
        .unwrap();
    let msg = send(
        &f,
        &channels,
        human,
        &channel,
        "Second turn",
        Some(target.agent_id),
    )
    .await
    .message_id
    .unwrap();
    let parked = channel_delivery(&f, msg).await;
    jobs.run_due_jobs(None).await.unwrap();
    let transport = from_offer(&f, parked).await;
    let referral = AttentionBlocker {
        delivery_id: blocker,
        claim_generation: claim.claim_generation,
    };
    assert_eq!(
        jobs.dispatch()
            .not_accepted(transport, Refusal::Deferred(referral))
            .await
            .unwrap(),
        TransportDisposition::Parked
    );
    let timers:(Option<OffsetDateTime>,Option<OffsetDateTime>,Option<OffsetDateTime>,Option<OffsetDateTime>)=
        sqlx::query_as("SELECT retry_at,claim_by,attempt_lease_until,lease_until FROM deliveries WHERE id=$1 AND state='parked'").bind(parked).fetch_one(&f.pool).await.unwrap();
    assert_eq!(timers, (None, None, None, None));
    let browser = owner(&f).await;
    let path = format!("{}/channels/{}", root(&f, BROWSER), channel.id);
    let activity = super::retry::activities(&f.app, Credential::Browser(&browser), &path).await;
    assert_eq!(activity[0]["status"], "thinking");
    assert_eq!(activity[0]["delivery_id"], json!(parked));
    assert!(
        jobs.dispatch()
            .read_delivery_input(&target.credential, claim, None, 1)
            .await
            .is_err()
    );
    expire(&f, blocker, "lease_until").await;
    jobs.run_due_jobs(None).await.unwrap();
    assert_eq!(row(&f, parked).await.0, "pending");
    jobs.run_due_jobs(None).await.unwrap();
    let fresh = from_offer(&f, parked).await;
    assert_eq!(
        fresh.attempt.attempt_generation,
        transport.attempt.attempt_generation + 1
    );
    assert!(
        jobs.dispatch()
            .claim(&target.credential, transport.attempt, None)
            .await
            .is_err()
    );
    assert_eq!(
        jobs.dispatch()
            .reconcile(&target.credential, transport.attempt)
            .await
            .unwrap(),
        Reconciliation::TerminalOrSuperseded
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one conversation exercises all three project precedence levels"
)]
async fn local_dm_project_precedence_supersedes_only_changed_unclaimed_routes() {
    use crate::common::auth::{PASSWORD, call, expect, login};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    let (machine, epoch) = open_carrier(&f, target.agent_id, &gateway, true).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let (browser, _) = login(&f.app, "owner@example.test", PASSWORD).await;
    let base = format!(
        "/api/browser/organizations/{}/workspaces/{}",
        f.scope.organization_id, f.scope.workspace_id
    );
    let mut projects = Vec::new();
    for name in ["Workspace default", "Agent default", "DM override"] {
        let response = expect(
            call(
                &f.app,
                Method::POST,
                &format!("{base}/projects"),
                json!({"name":name}),
                Some(&browser),
            )
            .await,
            StatusCode::CREATED,
        )
        .await;
        projects.push(Uuid::parse_str(response["project_id"].as_str().unwrap()).unwrap());
    }
    let [workspace, agent_project, explicit] = projects.try_into().unwrap();
    sqlx::query("UPDATE workspaces SET default_project_id=$2 WHERE id=$1")
        .bind(f.scope.workspace_id)
        .bind(workspace)
        .execute(&f.pool)
        .await
        .unwrap();
    let set_agent = |expected, selection| {
        let f = &f;
        let browser = &browser;
        let endpoint = format!(
            "{base}/machines/{machine}/agents/{}/default-project",
            target.agent_id
        );
        async move {
            expect(
                call(
                    &f.app,
                    Method::PUT,
                    &endpoint,
                    json!({"expected_default_project_id":expected,"default_project_id":selection}),
                    Some(browser),
                )
                .await,
                StatusCode::NO_CONTENT,
            )
            .await;
        }
    };
    let channels = Channels::new(&f.auth);
    let caller = channels::Caller::Human(account(&f));
    let first = channels
        .send_dm(
            f.scope,
            caller,
            target.agent_id,
            1,
            message("Workspace", None),
        )
        .await
        .unwrap();
    let mut dm = first.channel.unwrap();
    let assert_route = |delivery, state, project| {
        let f = &f;
        async move {
            let row: (String, Option<Uuid>, Option<String>) =
                sqlx::query_as("SELECT state,project_id,reason FROM deliveries WHERE id=$1")
                    .bind(delivery)
                    .fetch_one(&f.pool)
                    .await
                    .unwrap();
            assert_eq!(row.0, state);
            assert_eq!(row.1, Some(project));
            if state == "superseded" {
                assert_eq!(row.2.as_deref(), Some("project_route_changed"));
            }
        }
    };
    let first_id = channel_delivery(&f, first.message_id.unwrap()).await;
    jobs.run_due_jobs(None).await.unwrap();
    assert_route(first_id, "offered", workspace).await;
    set_agent(None, Some(agent_project)).await;
    assert_route(first_id, "superseded", workspace).await;

    let second = send(&f, &channels, caller, &dm, "Agent", None).await;
    let second_id = channel_delivery(&f, second.message_id.unwrap()).await;
    jobs.run_due_jobs(None).await.unwrap();
    assert_route(second_id, "offered", agent_project).await;
    let frame = gateway.wakeup(second_id, epoch, 1).unwrap();
    assert_eq!(frame["frame"]["require_project_root"], true);
    assert_eq!(frame["frame"]["route"]["project_id"], json!(agent_project));

    dm = channels
        .apply(
            f.scope,
            caller,
            dm.id,
            channels::Command::SetProject {
                expected_revision: dm.revision,
                project_id: Some(explicit),
            },
        )
        .await
        .unwrap()
        .channel
        .unwrap();
    assert_route(second_id, "superseded", agent_project).await;
    let third = send(&f, &channels, caller, &dm, "Explicit", None).await;
    let third_id = channel_delivery(&f, third.message_id.unwrap()).await;
    jobs.run_due_jobs(None).await.unwrap();
    assert_route(third_id, "offered", explicit).await;
    set_agent(Some(agent_project), None).await;
    assert_route(third_id, "offered", explicit).await;
}

#[tokio::test]
async fn dm_claim_pages_its_fixed_range_and_failure_notifies_only_the_owner() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    let (_, epoch) = open_carrier(&f, target.agent_id, &gateway, false).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let channels = Channels::new(&f.auth);
    let human = channels::Caller::Human(account(&f));
    let first = channels
        .send_dm(
            f.scope,
            human,
            target.agent_id,
            1,
            message("PRIVATE DM", None),
        )
        .await
        .unwrap();
    let dm = first.channel.unwrap();
    for n in 2..=27 {
        send(&f, &channels, human, &dm, &format!("Message {n}"), None).await;
    }
    let id = channel_delivery(&f, first.message_id.unwrap()).await;
    jobs.run_due_jobs(None).await.unwrap();
    let offer = gateway
        .wakeup(id, epoch, 1)
        .expect("the first DM attempt must push a wakeup to the selected carrier");
    assert_eq!(offer["frame"]["channel_id"], dm.id.to_string());
    assert!(offer["frame"].get("card_id").is_none());
    assert!(!offer.to_string().contains(&f.owner.to_string()));
    assert!(!offer.to_string().contains("PRIVATE DM"));
    let (claim, input) = claim_attention(&f, &jobs, id, &target).await;
    assert_eq!((input.from_seq, input.to_seq), (0, 27));
    assert_eq!(input.messages.len(), 24);
    let at: i64=sqlx::query_scalar("SELECT position_seq FROM channel_read_cursors WHERE channel_id=$1 AND agent_id=$2 AND thread_epoch=1")
        .bind(dm.id).bind(target.agent_id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(at, 27);
    send(&f, &channels, human, &dm, "Beyond the fixed range", None).await;
    let page = jobs
        .dispatch()
        .read_delivery_input(&target.credential, claim, input.omitted_after_seq, 10)
        .await
        .unwrap();
    assert_eq!(
        page.messages
            .iter()
            .map(|entry| match entry {
                DeliveryChannelEntry::Full(row) => row.message.metadata.seq,
                DeliveryChannelEntry::Reference(_) => panic!("small messages must be complete"),
            })
            .collect::<Vec<_>>(),
        vec![25, 26, 27]
    );
    let another = agent(&f, DeliveryPurpose::Attention).await;
    assert!(matches!(
        jobs.dispatch()
            .reconcile(&another.credential, claim.attempt)
            .await,
        Err(DeliveryError::NotFound)
    ));
    jobs.dispatch()
        .complete(
            &target.credential,
            claim,
            Uuid::new_v4(),
            CompletionOutcome::Failed,
        )
        .await
        .unwrap();
    let recipients: Vec<Uuid> = sqlx::query_scalar(
        "SELECT recipient_account_id FROM notifications WHERE source_id=$1 AND category='system'",
    )
    .bind(id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(recipients, vec![f.owner]);
}

#[tokio::test]
async fn dispatch_large_candidates_preserve_the_ordered_bounded_prefix() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    open_carrier(&f, target.agent_id, &gateway, false).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let delivery = Channels::new(&f.auth)
        .send_dm(
            f.scope,
            channels::Caller::Human(account(&f)),
            target.agent_id,
            1,
            message("Start", None),
        )
        .await
        .unwrap();
    let dm = delivery.channel.unwrap();
    let first_id = delivery.message_id.unwrap();
    let id = channel_delivery(&f, first_id).await;
    sqlx::query("UPDATE channel_messages SET body=repeat('x',2095104) WHERE id=$1")
        .bind(first_id)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO channel_messages (organization_id,workspace_id,channel_id,id,seq,entry_kind,thread_epoch,author_account_id,body)
        SELECT $1,$2,$3,gen_random_uuid(),n,'message',1,$4,CASE WHEN n=102 THEN 'End' ELSE repeat('x',2095104) END
        FROM generate_series(2,102) AS n")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(dm.id).bind(f.owner)
        .execute(&f.pool).await.unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let (claim, first) = claim_attention(&f, &jobs, id, &target).await;
    let [DeliveryChannelEntry::Reference(head)] = first.messages.as_slice() else {
        panic!("an oversize head must be returned by reference");
    };
    assert_eq!((head.id, head.seq, head.revision), (first_id, 1, 1));
    assert_eq!(first.omitted_after_seq, Some(1));
    assert_eq!(first.to_seq, 102);

    let mut after = first.omitted_after_seq;
    for first_seq in [2, 6] {
        let page = jobs
            .dispatch()
            .read_delivery_input(&target.credential, claim, after, 100)
            .await
            .unwrap();
        assert_eq!(page.messages.len(), 4);
        for (seq, entry) in (first_seq..).zip(&page.messages) {
            let DeliveryChannelEntry::Full(row) = entry else {
                panic!("continuation must load the full message");
            };
            assert_eq!(row.message.metadata.seq, seq);
            assert_eq!(row.message.body.len(), 2_095_104);
        }
        assert!(serde_json::to_vec(&page).unwrap().len() <= 8 * 1024 * 1024);
        assert_eq!(page.omitted_after_seq, Some(first_seq + 3));
        after = page.omitted_after_seq;
    }
    let tail = jobs
        .dispatch()
        .read_delivery_input(&target.credential, claim, Some(101), 100)
        .await
        .unwrap();
    let [DeliveryChannelEntry::Full(last)] = tail.messages.as_slice() else {
        panic!("expected the tail");
    };
    assert_eq!(last.message.metadata.seq, 102);
    assert_eq!(last.message.body, "End");
    assert_eq!(tail.omitted_after_seq, None);
}

#[tokio::test]
async fn removed_channel_mention_cannot_claim_an_already_written_offer() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    open_carrier(&f, target.agent_id, &gateway, false).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let channel = channel(&f, Kind::Public, "Source validity").await;
    let channels = Channels::new(&f.auth);
    let human = channels::Caller::Human(account(&f));
    let first = send(
        &f,
        &channels,
        human,
        &channel,
        "Mention",
        Some(target.agent_id),
    )
    .await;
    let msg = first.message_id.unwrap();
    let id = channel_delivery(&f, msg).await;
    jobs.run_due_jobs(None).await.unwrap();
    let transport = from_offer(&f, id).await;
    channels
        .apply(
            f.scope,
            human,
            channel.id,
            channels::Command::Edit {
                message_id: msg,
                expected_revision: first.revision,
                content: message("Mention removed", None),
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        jobs.dispatch()
            .claim(&target.credential, transport.attempt, None)
            .await,
        Err(DeliveryError::Stale)
    ));
    assert_eq!(row(&f, id).await.0, "superseded");
}

struct Executor {
    pool: sqlx::PgPool,
    claims: Arc<Mutex<Vec<ManagedClaim>>>,
    offline: Arc<AtomicBool>,
    availability: Arc<AtomicU8>,
}

async fn assert_unlocked(pool: &sqlx::PgPool, scope: owlspace_server::authority::WorkspaceScope) {
    let mut tx = pool.begin().await.unwrap();
    // A rejected call may still be completing its asynchronous rollback on another
    // connection. A bounded wait distinguishes that from a lock held by the caller.
    sqlx::query("SET LOCAL lock_timeout = '1s'")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE (organization_id,id)=($1,$2) FOR UPDATE")
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

impl ManagedAgentExecutor for Executor {
    fn handles_machine(&self, _: owlspace_server::authority::WorkspaceScope, _: Uuid) -> bool {
        true
    }
    fn check_availability(&self, target: ExecutionTarget) -> ExecutorFuture<'_, Availability> {
        Box::pin(async move {
            assert_unlocked(&self.pool, target.workspace).await;
            if self.offline.load(Ordering::Relaxed) {
                return Availability::Unavailable(UnavailableReason::Offline);
            }
            match self.availability.load(Ordering::Relaxed) {
                1 => Availability::Unavailable(UnavailableReason::Capacity),
                2 => Availability::Unavailable(UnavailableReason::Draining),
                3 => std::future::pending().await,
                _ => Availability::Available,
            }
        })
    }
    fn deliver(&self, offer: Offer, claim: ManagedClaim) -> ExecutorFuture<'_, DeliveryTransport> {
        Box::pin(async move {
            let scope = sqlx::query_as::<_, (Uuid, Uuid)>(
                "SELECT organization_id,id FROM workspaces WHERE id=$1",
            )
            .bind(offer.workspace_id)
            .fetch_one(&self.pool)
            .await
            .unwrap();
            assert_unlocked(
                &self.pool,
                owlspace_server::authority::WorkspaceScope {
                    organization_id: scope.0,
                    workspace_id: scope.1,
                },
            )
            .await;
            self.claims.lock().unwrap().push(claim);
            DeliveryTransport::Delivered
        })
    }
}

#[tokio::test]
async fn managed_delivery_and_availability_run_after_commit_and_status_is_advisory() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    let claims = Arc::new(Mutex::new(Vec::new()));
    let availability = Arc::new(AtomicU8::new(1));
    let jobs = core(url, |builder| {
        builder.with_managed_agent_executor(Executor {
            pool: f.pool.clone(),
            claims: claims.clone(),
            offline: Arc::default(),
            availability: availability.clone(),
        })
    })
    .await
    .jobs
    .unwrap();
    let (card, id) = reserved(&f, target.agent_id).await;
    let d = jobs.dispatch();
    assert_eq!(
        d.agent_presence(f.scope, account(&f), target.agent_id)
            .await
            .unwrap(),
        AgentPresence::Online
    );
    availability.store(0, Ordering::Relaxed);
    jobs.run_due_jobs(None).await.unwrap();
    let handle = claims.lock().unwrap().pop().unwrap();
    let Claim::Held { lease, .. } = handle.claim().await.unwrap() else {
        panic!("managed executor claim")
    };
    availability.store(2, Ordering::Relaxed);
    assert_eq!(
        d.agent_presence(f.scope, account(&f), target.agent_id)
            .await
            .unwrap(),
        AgentPresence::Busy
    );
    availability.store(3, Ordering::Relaxed);
    assert_eq!(
        d.agent_presence(f.scope, account(&f), target.agent_id)
            .await
            .unwrap(),
        AgentPresence::Unknown
    );
    availability.store(0, Ordering::Relaxed);
    assert_eq!(
        d.card_task(f.scope, account(&f), card.id)
            .await
            .unwrap()
            .unwrap()
            .status,
        TaskStatus::Queued
    );
    let revision = f.state(card.id).await.1;
    handle.report(lease.claim_generation).await.unwrap();
    handle.report(lease.claim_generation).await.unwrap();
    let (dirty, notified): (i64, i64) = sqlx::query_as(
        "SELECT status_dirty_generation,status_notified_generation FROM deliveries WHERE id=$1",
    )
    .bind(id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(dirty - notified, 2);
    assert_eq!(jobs.run_due_jobs(None).await.unwrap().processed, 1);
    assert_eq!(jobs.run_due_jobs(None).await.unwrap().processed, 0);
    assert_eq!(f.state(card.id).await.1, revision);
    expire(&f, id, "lease_until").await;
    assert_eq!(
        d.card_task(f.scope, account(&f), card.id)
            .await
            .unwrap()
            .unwrap()
            .status,
        TaskStatus::Unknown
    );
    jobs.run_due_jobs(None).await.unwrap();
    assert_eq!(
        d.card_task(f.scope, account(&f), card.id)
            .await
            .unwrap()
            .unwrap()
            .status,
        TaskStatus::Failed
    );
}

async fn disconnect(f: &Fixture, epoch: i64) {
    sqlx::query("DELETE FROM ws_connections WHERE connection_epoch=$1")
        .bind(epoch)
        .execute(&f.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn durable_receipt_and_held_claim_survive_carrier_reconnect() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    let (_, old_epoch) = open_carrier(&f, target.agent_id, &gateway, true).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let (_, id) = reserved(&f, target.agent_id).await;
    jobs.run_due_jobs(None).await.unwrap();
    let transport = from_offer(&f, id).await;
    let d = jobs.dispatch();
    assert_eq!(
        d.receipt(transport).await.unwrap(),
        TransportDisposition::Accepted
    );
    disconnect(&f, old_epoch).await;
    let (_, current) = open_carrier(&f, target.agent_id, &gateway, true).await;
    assert_eq!(
        d.reconcile(&target.credential, transport.attempt)
            .await
            .unwrap(),
        Reconciliation::Claimable
    );
    assert!(d.not_accepted(transport, Refusal::Capacity).await.is_err());
    let Claim::Held { lease, .. } = d
        .claim(
            &target.credential,
            transport.attempt,
            Some(FIXTURE_BINDING_VERSION),
        )
        .await
        .unwrap()
    else {
        panic!("held work")
    };
    disconnect(&f, current).await;
    let (_, current) = open_carrier(&f, target.agent_id, &gateway, true).await;
    assert_eq!(
        d.reconcile(&target.credential, transport.attempt)
            .await
            .unwrap(),
        Reconciliation::HeldByCaller(lease)
    );
    let fence = ClaimFence {
        attempt: transport.attempt,
        claim_generation: lease.claim_generation,
        carrier_epoch: Some(old_epoch),
    };
    assert!(d.renew(&target.credential, fence, true).await.is_err());
    let fence = ClaimFence {
        carrier_epoch: Some(current),
        ..fence
    };
    assert!(
        d.renew(&target.credential, fence, true)
            .await
            .unwrap()
            .lease_until
            >= lease.lease_until
    );
    d.complete(
        &target.credential,
        fence,
        Uuid::new_v4(),
        CompletionOutcome::Succeeded,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn refusal_receipt_and_claim_serialize_on_the_same_offer() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let (_, id) = reserved(&f, target.agent_id).await;
    jobs.run_due_jobs(None).await.unwrap();
    let t = from_offer(&f, id).await;
    let d = jobs.dispatch();
    let (claim, receipt, refusal) = tokio::join!(
        d.claim(&target.credential, t.attempt, Some(FIXTURE_BINDING_VERSION)),
        d.receipt(t),
        d.not_accepted(t, Refusal::Draining)
    );
    match refusal.unwrap() {
        TransportDisposition::Refused => {
            assert!(claim.is_err() && receipt.is_err());
            assert_eq!(row(&f, id).await.0, "pending");
            due(&f, id).await;
            jobs.run_due_jobs(None).await.unwrap();
            assert_eq!(
                from_offer(&f, id).await.attempt.attempt_generation,
                t.attempt.attempt_generation + 1
            );
        }
        TransportDisposition::AlreadyAccepted => {
            assert!(matches!(claim.unwrap(), Claim::Held { .. }));
            assert!(receipt.is_ok());
            assert_eq!(row(&f, id).await.0, "claimed");
        }
        other => panic!("unexpected disposition: {other:?}"),
    }
}

#[tokio::test]
async fn work_claim_returns_current_card_context_and_routes_never_retarget() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    let (machine, epoch) = open_carrier(&f, target.agent_id, &gateway, true).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let (card, old) = reserved(&f, target.agent_id).await;
    let parent = f.create(human(f.owner), card.board_id, "Parent card").await;
    let (milestone, label, project) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    for statement in [
        "INSERT INTO milestones(organization_id,workspace_id,id,name) VALUES($1,$2,$3,'Milestone')",
        "INSERT INTO labels(organization_id,workspace_id,id,name,color) VALUES($1,$2,$3,'Label','#333333')",
        "WITH p AS (INSERT INTO workspace_projects (organization_id,workspace_id,id,name,primary_root_id) VALUES ($1,$2,$3,'new-project', $3) RETURNING organization_id,workspace_id,id,name) INSERT INTO workspace_project_roots (organization_id,workspace_id,project_id,id,logical_name,match_name,position) SELECT organization_id,workspace_id,id,id,name,name,0 FROM p",
    ].into_iter().zip([milestone,label,project]) {
        sqlx::query(statement.0).bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(statement.1).execute(&f.pool).await.unwrap();
    }
    sqlx::query("INSERT INTO machine_project_directories(organization_id,machine_id,name,path,slot) VALUES($1,$2,'new-project','/route/new-project',1)")
        .bind(f.scope.organization_id).bind(machine).execute(&f.pool).await.unwrap();
    sqlx::query("UPDATE cards SET parent_card_id=$2,milestone_id=$3,priority='high' WHERE id=$1")
        .bind(card.id)
        .bind(parent.id)
        .bind(milestone)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO card_labels(organization_id,workspace_id,card_id,label_id) VALUES($1,$2,$3,$4)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(card.id).bind(label).execute(&f.pool).await.unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let t = from_offer(&f, old).await;
    let before = f.state(card.id).await;
    let current = f
        .kanban()
        .get_card(
            f.scope,
            human(f.owner),
            owlspace_server::kanban::links::CardReference::Id(card.id),
        )
        .await
        .unwrap()
        .card;
    f.action(
        human(f.owner),
        &current,
        CardAction::Update(owlspace_server::kanban::CardUpdate {
            project_id: Some(Some(project)),
            ..Default::default()
        }),
    )
    .await
    .unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    assert!(matches!(
        jobs.dispatch()
            .claim(&target.credential, t.attempt, Some(FIXTURE_BINDING_VERSION))
            .await,
        Err(DeliveryError::RoutingStale)
    ));
    let (next,target_id,next_epoch):(Uuid,Uuid,i64)=sqlx::query_as("SELECT id,target_agent_id,eligibility_generation FROM deliveries WHERE card_id=$1 AND state='pending'")
        .bind(card.id).fetch_one(&f.pool).await.unwrap();
    assert_ne!(next, old);
    assert_eq!(target_id, target.agent_id);
    assert!(next_epoch > before.2);
    jobs.run_due_jobs(None).await.unwrap();
    let t = from_offer(&f, next).await;
    assert_eq!(t.carrier_epoch, epoch);
    let Claim::Held {
        input: DeliveryInput::Card(input),
        ..
    } = jobs
        .dispatch()
        .claim(&target.credential, t.attempt, Some(FIXTURE_BINDING_VERSION))
        .await
        .unwrap()
    else {
        panic!("Card input")
    };
    assert_eq!(input.parent_card.unwrap()["id"], parent.id.to_string());
    assert_eq!(input.milestone.unwrap()["id"], milestone.to_string());
    assert_eq!(input.labels[0]["id"], label.to_string());
    assert_eq!(input.priority, owlspace_server::kanban::Priority::High);
}

async fn browser(f: &Fixture, gateway: &Gateway, revoked: bool) -> i64 {
    sqlx::query("UPDATE local_credentials SET must_change_password=false WHERE account_id=$1")
        .bind(f.owner)
        .execute(&f.pool)
        .await
        .unwrap();
    let session:Uuid=sqlx::query_scalar("INSERT INTO bff_sessions(id,account_id,verifier,password_version,expires_at,revoked_at)
        SELECT gen_random_uuid(),account_id,decode(repeat('00',32),'hex'),password_version,clock_timestamp()+interval '1 hour',
            CASE WHEN $2 THEN clock_timestamp() END FROM local_credentials WHERE account_id=$1 RETURNING id")
        .bind(f.owner).bind(revoked).fetch_one(&f.pool).await.unwrap();
    sqlx::query_scalar("INSERT INTO ws_connections(organization_id,workspace_id,kind,principal_id,account_id,
        bff_session_id,gateway_url,authority_expires_at,state) VALUES($1,$2,'browser',
        COALESCE((SELECT id::text FROM members WHERE (organization_id,workspace_id,account_id)=($1,$2,$3) AND active),'account:'||$3::uuid::text),
        $3,$4,$5,clock_timestamp()+interval '1 hour','open') RETURNING connection_epoch")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(f.owner).bind(session).bind(&gateway.url).fetch_one(&f.pool).await.unwrap()
}

#[tokio::test]
async fn coalesced_status_hints_only_reach_current_browser_sessions() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let (allowed, revoked) = (
        browser(&f, &gateway, false).await,
        browser(&f, &gateway, true).await,
    );
    assert_ne!(allowed, revoked);
    let target = agent(&f, DeliveryPurpose::Work).await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let (_, id) = reserved(&f, target.agent_id).await;
    jobs.run_due_jobs(None).await.unwrap();
    let t = from_offer(&f, id).await;
    let d = jobs.dispatch();
    let Claim::Held { lease, .. } = d
        .claim(&target.credential, t.attempt, Some(FIXTURE_BINDING_VERSION))
        .await
        .unwrap()
    else {
        panic!("work claim")
    };
    let fence = ClaimFence {
        attempt: t.attempt,
        claim_generation: lease.claim_generation,
        carrier_epoch: Some(t.carrier_epoch),
    };
    d.report(&target.credential, fence, None).await.unwrap();
    d.report(&target.credential, fence, None).await.unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let pushes = gateway.pushes.lock().unwrap();
    let ticks: Vec<_> = pushes
        .iter()
        .filter(|e| e["kind"] == "browser" && e["hint"]["seq"].is_null())
        .collect();
    // One hint covers reservation/offer and one covers the claim plus its coalesced reports.
    assert_eq!(ticks.len(), 2);
    for tick in ticks {
        assert_eq!(tick["epochs"], json!([allowed]));
        assert_eq!(tick["hint"]["scope"], "workspace");
        assert!(tick["hint"]["seq"].is_null());
        assert!(!tick.to_string().contains(&id.to_string()));
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "Exercise the same settled phase and invalidation on actual Channel and DM claims"
)]
async fn channel_and_dm_only_show_running_after_a_fresh_report_and_republish_status() {
    use super::{
        http::{owner, root},
        retry::activities,
    };
    use crate::{channels::http::Credential, common::auth::BROWSER};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let allowed = browser(&f, &gateway, false).await;
    let revoked = browser(&f, &gateway, true).await;
    let owner = owner(&f).await;
    let auth = Credential::Browser(&owner);
    let channels = Channels::new(&f.auth);
    let caller = channels::Caller::Human(account(&f));
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let dispatch = jobs.dispatch();
    for dm in [false, true] {
        let target = agent(&f, DeliveryPurpose::Attention).await;
        open_carrier(&f, target.agent_id, &gateway, true).await;
        let room = if dm {
            channels
                .send_dm(
                    f.scope,
                    caller,
                    target.agent_id,
                    1,
                    message("Run this", None),
                )
                .await
                .unwrap()
                .channel
                .unwrap()
        } else {
            let room = channel(&f, Kind::Public, "Run stage test").await;
            send(
                &f,
                &channels,
                caller,
                &room,
                "Run this",
                Some(target.agent_id),
            )
            .await;
            room
        };
        let path = format!("{}/channels/{}", root(&f, BROWSER), room.id);
        let queued = activities(&f.app, auth, &path).await;
        assert_eq!(queued[0]["phase"], "queued");
        let id = Uuid::parse_str(queued[0]["delivery_id"].as_str().unwrap()).unwrap();
        jobs.run_due_jobs(None).await.unwrap();
        let offer = from_offer(&f, id).await;
        let Claim::Held { lease, .. } = dispatch
            .claim(
                &target.credential,
                offer.attempt,
                Some(FIXTURE_BINDING_VERSION),
            )
            .await
            .unwrap()
        else {
            panic!("attention claim")
        };
        assert_eq!(
            activities(&f.app, auth, &path).await[0]["phase"],
            "starting"
        );
        jobs.run_due_jobs(None).await.unwrap();
        gateway.pushes.lock().unwrap().clear();
        let fence = ClaimFence {
            attempt: offer.attempt,
            claim_generation: lease.claim_generation,
            carrier_epoch: Some(offer.carrier_epoch),
        };
        dispatch
            .report(&target.credential, fence, None)
            .await
            .unwrap();
        dispatch
            .report(&target.credential, fence, None)
            .await
            .unwrap();
        assert_eq!(activities(&f.app, auth, &path).await[0]["phase"], "running");
        jobs.run_due_jobs(None).await.unwrap();
        jobs.run_due_jobs(None).await.unwrap();
        {
            let pushes = gateway.pushes.lock().unwrap();
            let ticks: Vec<_> = pushes.iter().filter(|e| e["kind"] == "browser").collect();
            assert_eq!(ticks.len(), 1, "one durable Running invalidation");
            assert_eq!(ticks[0]["epochs"], json!([allowed]));
            assert!(
                !ticks[0]["epochs"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(revoked))
            );
        }
        sqlx::query("UPDATE deliveries SET task_observed_at=clock_timestamp()-interval '6 minutes' WHERE id=$1")
            .bind(id).execute(&f.pool).await.unwrap();
        assert_eq!(
            activities(&f.app, auth, &path).await[0]["phase"],
            "starting"
        );
    }
}

#[tokio::test]
async fn private_attention_is_busy_only_for_readers_who_can_see_it() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let channel = channel(&f, Kind::Private, "Private turn").await;
    let (reader, _) = f.person("member", Some("viewer")).await;
    let reader = HumanCaller { account_id: reader };
    let human = channels::Caller::Human(account(&f));
    let channels = Channels::new(&f.auth);
    channels
        .apply(
            f.scope,
            human,
            channel.id,
            channels::Command::SetMember {
                participant: Participant::Agent(target.agent_id),
                role: Role::Member,
            },
        )
        .await
        .unwrap();
    let msg = send(
        &f,
        &channels,
        human,
        &channel,
        "Private",
        Some(target.agent_id),
    )
    .await
    .message_id
    .unwrap();
    let id = channel_delivery(&f, msg).await;
    jobs.run_due_jobs(None).await.unwrap();
    let attempt = from_offer(&f, id).await.attempt;
    assert!(matches!(
        jobs.dispatch()
            .claim(&target.credential, attempt, Some(FIXTURE_BINDING_VERSION))
            .await
            .unwrap(),
        Claim::Held { .. }
    ));
    assert_eq!(
        jobs.dispatch()
            .agent_presence(f.scope, account(&f), target.agent_id)
            .await
            .unwrap(),
        AgentPresence::Busy
    );
    assert_eq!(
        jobs.dispatch()
            .agent_presence(f.scope, reader, target.agent_id)
            .await
            .unwrap(),
        AgentPresence::Online
    );
}

#[tokio::test]
async fn managed_executor_can_park_and_unpark_without_a_websocket() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    let claims = Arc::new(Mutex::new(Vec::new()));
    let built = core(url, |builder| {
        builder.with_managed_agent_executor(Executor {
            pool: f.pool.clone(),
            claims: claims.clone(),
            offline: Arc::default(),
            availability: Arc::default(),
        })
    })
    .await;
    let jobs = built.jobs.unwrap();
    let channel = channel(&f, Kind::Public, "Managed turns").await;
    let human = channels::Caller::Human(account(&f));
    let channels = Channels::new(&f.auth);
    let msg = send(
        &f,
        &channels,
        human,
        &channel,
        "First managed",
        Some(target.agent_id),
    )
    .await
    .message_id
    .unwrap();
    let blocker = channel_delivery(&f, msg).await;
    jobs.run_due_jobs(None).await.unwrap();
    let handle = claims.lock().unwrap().pop().unwrap();
    assert_eq!(
        handle.receipt().await.unwrap(),
        TransportDisposition::Accepted
    );
    let Claim::Held { lease, .. } = handle.claim().await.unwrap() else {
        panic!("managed attention claim")
    };
    let msg = send(
        &f,
        &channels,
        human,
        &channel,
        "Second managed",
        Some(target.agent_id),
    )
    .await
    .message_id
    .unwrap();
    let parked = channel_delivery(&f, msg).await;
    jobs.run_due_jobs(None).await.unwrap();
    let waiting = claims.lock().unwrap().pop().unwrap();
    assert_eq!(
        waiting
            .not_accepted(Refusal::Deferred(AttentionBlocker {
                delivery_id: blocker,
                claim_generation: lease.claim_generation
            }))
            .await
            .unwrap(),
        TransportDisposition::Parked
    );
    handle
        .complete(
            lease.claim_generation,
            Uuid::new_v4(),
            CompletionOutcome::Succeeded,
        )
        .await
        .unwrap();
    assert_eq!(row(&f, parked).await.0, "pending");
    let (stop, shutdown) = watch::channel(());
    let worker = built.drain_worker.unwrap().spawn(shutdown);
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if !claims.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    stop.send(()).unwrap();
    worker.await.unwrap();
    assert!(waiting.claim().await.is_err());
    let fresh = claims.lock().unwrap().pop().unwrap();
    assert!(matches!(fresh.claim().await.unwrap(), Claim::Held { .. }));
}

#[tokio::test]
async fn a_lost_second_dm_claim_response_can_recover_its_fixed_input() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    let (_, epoch) = open_carrier(&f, target.agent_id, &gateway, false).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let channels = Channels::new(&f.auth);
    let human = channels::Caller::Human(account(&f));
    let first = channels
        .send_dm(f.scope, human, target.agent_id, 1, message("First", None))
        .await
        .unwrap();
    let dm = first.channel.unwrap();
    let id = channel_delivery(&f, first.message_id.unwrap()).await;
    jobs.run_due_jobs(None).await.unwrap();
    let (first, _) = claim_attention(&f, &jobs, id, &target).await;
    let d = jobs.dispatch();
    d.complete(
        &target.credential,
        first,
        Uuid::new_v4(),
        CompletionOutcome::Succeeded,
    )
    .await
    .unwrap();
    let second = send(&f, &channels, human, &dm, "Second", None).await;
    let next = channel_delivery(&f, second.message_id.unwrap()).await;
    jobs.run_due_jobs(None).await.unwrap();
    let t = from_offer(&f, next).await;
    drop(d.claim(&target.credential, t.attempt, None).await.unwrap());
    send(&f, &channels, human, &dm, "Third", None).await;
    let Reconciliation::HeldByCaller(lease) =
        d.reconcile(&target.credential, t.attempt).await.unwrap()
    else {
        panic!("lost response must reconcile")
    };
    let fence = ClaimFence {
        attempt: t.attempt,
        claim_generation: lease.claim_generation,
        carrier_epoch: Some(epoch),
    };
    let page = d
        .read_delivery_input(&target.credential, fence, None, 10)
        .await
        .unwrap();
    assert_eq!((page.from_seq, page.to_seq), (1, 2));
    let [DeliveryChannelEntry::Full(message)] = page.messages.as_slice() else {
        panic!("expected the single full message from the claimed range");
    };
    assert_eq!(message.message.metadata.id, second.message_id.unwrap());
}

#[tokio::test]
async fn expired_unclaimed_work_gates_only_the_current_eligible_card() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let (eligible, id) = reserved(&f, target.agent_id).await;
    let (stale, old) = reserved(&f, target.agent_id).await;
    jobs.run_due_jobs(None).await.unwrap();
    expire(&f, id, "claim_by").await;
    let stale = f
        .kanban()
        .get_card(
            f.scope,
            human(f.owner),
            owlspace_server::kanban::links::CardReference::Id(stale.id),
        )
        .await
        .unwrap()
        .card;
    f.move_default(&stale, Category::Backlog).await;
    jobs.run_due_jobs(None).await.unwrap();
    assert_eq!(f.state(eligible.id).await.0, Category::Blocked);
    let gate: (bool, Option<Uuid>) = sqlx::query_as(
        "SELECT system_opened,opener_principal_id FROM blocking_gates WHERE card_id=$1",
    )
    .bind(eligible.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(gate, (true, None));
    assert_eq!(row(&f, id).await.0, "failed");
    assert_eq!(f.state(stale.id).await.0, Category::Backlog);
    assert_eq!(row(&f, old).await.0, "superseded");
}

async fn assert_detached_claim_hint(f: &Fixture, gateway: &Gateway, card: &Card, epoch: i64) {
    let seq: i64 = sqlx::query_scalar(
        "SELECT max(seq) FROM workspace_events WHERE event_type='card.moved' AND resource_id=$1",
    )
    .bind(card.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    let hint = json!({"scope": format!("board:{}", card.board_id), "seq": seq});
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if gateway
                .pushes
                .lock()
                .unwrap()
                .iter()
                .any(|push| push["hint"] == hint && push["epochs"] == json!([epoch]))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("detached managed claim publishes only to the authorized carrier");
}

#[tokio::test]
async fn restarted_managed_dispatch_recovers_held_card_input_and_settles() {
    use super::gateway_http::assert_presence;
    use crate::common::auth::BROWSER;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let target = agent(&f, DeliveryPurpose::Work).await;
    let agent_id = target.agent_id;
    let machine_id: Uuid = sqlx::query_scalar("SELECT machine_id FROM agents WHERE id=$1")
        .bind(agent_id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let claims = Arc::new(Mutex::new(Vec::new()));
    let offline = Arc::new(AtomicBool::new(false));
    let configure = |builder: ServerBuilder| {
        builder.with_managed_agent_executor(Executor {
            pool: f.pool.clone(),
            claims: claims.clone(),
            offline: offline.clone(),
            availability: Arc::default(),
        })
    };
    let (card, id) = reserved(&f, agent_id).await;
    let first = core(url.clone(), configure).await;
    let owner = super::http::owner(&f).await;
    let gateway = Gateway::start().await;
    let epoch = browser(&f, &gateway, false).await;
    browser(&f, &gateway, true).await;
    let binding = format!("{}/machines/{machine_id}", super::http::root(&f, BROWSER));
    assert_presence(&first.router, &binding, agent_id, &[(&owner, "online")]).await;
    first
        .jobs
        .as_ref()
        .unwrap()
        .run_due_jobs(None)
        .await
        .unwrap();
    let handle = claims.lock().unwrap().pop().unwrap();
    let Claim::Held { lease, .. } = handle.claim().await.unwrap() else {
        panic!("managed Card claim")
    };
    assert_detached_claim_hint(&f, &gateway, &card, epoch).await;
    let attempt_generation: i64 =
        sqlx::query_scalar("SELECT attempt_generation FROM deliveries WHERE id=$1")
            .bind(id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    drop((handle, first));
    let restarted = core(url, configure).await;
    let d = restarted.jobs.as_ref().unwrap().dispatch();
    let target = ExecutionTarget {
        workspace: f.scope,
        machine_id,
        agent_id,
    };
    let attempt = AttemptFence {
        workspace: f.scope,
        delivery_id: id,
        attempt_generation,
    };
    let recovered = d.managed_claim(target, attempt).unwrap();
    let Reconciliation::HeldByCaller(reconciled) = recovered.reconcile().await.unwrap() else {
        panic!("managed reconciliation did not recover the held claim")
    };
    assert_eq!(reconciled.claim_generation, lease.claim_generation);
    let DeliveryInput::Card(input) = recovered
        .read_delivery_input(lease.claim_generation, None, 24)
        .await
        .unwrap()
    else {
        panic!("managed recovery returned non-Card input")
    };
    assert_eq!(input.card_id, card.id);
    assert_presence(&restarted.router, &binding, agent_id, &[(&owner, "busy")]).await;
    offline.store(true, Ordering::Relaxed);
    assert_presence(
        &restarted.router,
        &binding,
        agent_id,
        &[(&owner, "offline")],
    )
    .await;
    recovered
        .renew(lease.claim_generation, false)
        .await
        .unwrap();
    recovered.report(lease.claim_generation).await.unwrap();
    let done = recovered
        .complete(
            lease.claim_generation,
            Uuid::new_v4(),
            CompletionOutcome::Succeeded,
        )
        .await
        .unwrap();
    assert_eq!(done.outcome, CompletionOutcome::Succeeded);
    offline.store(false, Ordering::Relaxed);
    assert_presence(&restarted.router, &binding, agent_id, &[(&owner, "online")]).await;
}

#[tokio::test]
async fn local_acp_diagnostic_is_validated_retained_projected_and_manually_retryable() {
    use super::{
        http::{DeliveryHttp, owner, root},
        retry::{activities, retry},
    };
    use crate::{channels::http::Credential, common::auth::BROWSER};
    use axum::http::StatusCode as S;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let owner = owner(&f).await;
    let auth = Credential::Browser(&owner);
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    let (_, epoch) = open_carrier(&f, target.agent_id, &gateway, true).await;
    let built = core(url, std::convert::identity).await;
    let jobs = built.jobs.unwrap();
    let first = Channels::new(&f.auth)
        .send_dm(
            f.scope,
            channels::Caller::Human(account(&f)),
            target.agent_id,
            1,
            message("Check the Agent", None),
        )
        .await
        .unwrap();
    let parent = channel_delivery(&f, first.message.unwrap().id).await;
    let path = format!(
        "{}/channels/{}",
        root(&f, BROWSER),
        first.channel.unwrap().id
    );
    jobs.run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, parent).await;
    let http = DeliveryHttp::new(
        &f,
        &built.router,
        &target.credential,
        parent,
        offer.attempt.attempt_generation,
        epoch,
    );
    let claim = http.claim(FIXTURE_BINDING_VERSION, S::OK).await;
    let mut body = http.fence(&claim);
    body["terminal_operation_id"] = json!(Uuid::new_v4());
    body["outcome"] = json!("failed");
    body["failure_reason"] = json!("/private/home/peer-output");
    let invalid = http
        .post("complete", body.clone(), S::UNPROCESSABLE_ENTITY)
        .await;
    assert_eq!(invalid["code"], "invalid_request");
    assert!(!invalid.to_string().contains("/private/home/peer-output"));
    body["failure_reason"] = json!("acp_prompt_start_unconfirmed");
    let mut wrong_outcome = body.clone();
    wrong_outcome["outcome"] = json!("succeeded");
    assert_eq!(
        http.post("complete", wrong_outcome, S::BAD_REQUEST).await["code"],
        "invalid_failure_reason"
    );
    let mut wrong_claim = body.clone();
    wrong_claim["claim_generation"] = json!(Uuid::new_v4());
    assert_eq!(
        http.post("complete", wrong_claim, S::CONFLICT).await["code"],
        "stale_delivery"
    );
    let done = http.post("complete", body.clone(), S::OK).await;
    assert_eq!(done, json!({"outcome":"failed"}));
    body["failure_reason"] = json!("acp_session_unavailable");
    assert_eq!(http.post("complete", body.clone(), S::OK).await, done);
    body.as_object_mut().unwrap().remove("failure_reason");
    assert_eq!(http.post("complete", body, S::OK).await, done);

    jobs.run_due_jobs(None).await.unwrap();
    let failure = &activities(&f.app, auth, &path).await[0];
    assert_eq!(failure["delivery_id"], json!(parent));
    assert_eq!(failure["status"], "failed");
    assert_eq!(failure["reason"], "acp_prompt_start_unconfirmed");
    assert_eq!(failure["intervention_reason"], Value::Null);
    assert_eq!(failure["retryable"], true);
    assert_eq!(
        retry(&f.app, auth, &path, parent, Some("manual-acp-retry"))
            .await
            .status(),
        S::ACCEPTED
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn dm_retry_inherits_claim_after_executor_failure_and_an_unclaimed_retry() {
    use super::{
        http::{owner, root},
        retry::{activities, retry},
    };
    use crate::{
        channels::http::{Credential, uid},
        common::auth::{BROWSER, expect},
    };
    use axum::http::StatusCode as S;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let owner = owner(&f).await;
    let auth = Credential::Browser(&owner);
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    open_carrier(&f, target.agent_id, &gateway, false).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let channels = Channels::new(&f.auth);
    let human = channels::Caller::Human(account(&f));
    let first = channels
        .send_dm(
            f.scope,
            human,
            target.agent_id,
            1,
            message("Fixed replay", None),
        )
        .await
        .unwrap();
    let dm = first.channel.unwrap();
    let source = first.message.unwrap();
    let parent = channel_delivery(&f, source.id).await;
    jobs.run_due_jobs(None).await.unwrap();
    let (claim, input) = claim_attention(&f, &jobs, parent, &target).await;
    jobs.dispatch()
        .complete(
            &target.credential,
            claim,
            Uuid::new_v4(),
            CompletionOutcome::Failed,
        )
        .await
        .unwrap();
    let path = format!("{}/channels/{}", root(&f, BROWSER), dm.id);
    let failed = activities(&f.app, auth, &path).await;
    assert_eq!(failed[0]["reason"], "executor_failed");
    let child = uid(&expect(
        retry(&f.app, auth, &path, parent, Some("after-executor-failure")).await,
        S::ACCEPTED,
    )
    .await["delivery_id"]);

    sqlx::query(
        "UPDATE deliveries SET reserved_at=clock_timestamp()-interval '17 minutes' WHERE id=$1",
    )
    .bind(parent)
    .execute(&f.pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE deliveries SET reserved_at=clock_timestamp()-interval '16 minutes',pending_since=clock_timestamp()-interval '16 minutes' WHERE id=$1",
    )
    .bind(child)
    .execute(&f.pool)
    .await
    .unwrap();
    due(&f, child).await;
    jobs.run_due_jobs(None).await.unwrap();
    let failed = activities(&f.app, auth, &path).await;
    assert_eq!(failed[0]["reason"], "delivery_deadline_expired");
    assert_eq!(failed[0]["delivery_id"], json!(child));
    let grandchild = uid(&expect(
        retry(&f.app, auth, &path, child, Some("after-offer-expiration")).await,
        S::ACCEPTED,
    )
    .await["delivery_id"]);
    let (of, from, to): (Uuid, i64, i64) = sqlx::query_as(
        "SELECT retry_of_delivery_id,replay_from_seq,replay_to_seq FROM deliveries WHERE id=$1",
    )
    .bind(grandchild)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!((of, from, to), (child, input.from_seq, input.to_seq));

    jobs.run_due_jobs(None).await.unwrap();
    let attempt = from_offer(&f, grandchild).await.attempt;
    channels
        .apply(
            f.scope,
            human,
            dm.id,
            channels::Command::Delete {
                message_id: source.id,
                expected_revision: source.revision,
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        jobs.dispatch()
            .claim(&target.credential, attempt, None)
            .await
            .unwrap(),
        Claim::Redundant
    ));
    assert_eq!(activities(&f.app, auth, &path).await, json!([]));
}

#[tokio::test]
async fn dispatch_due_skips_busy_workspace_without_spending_attempts() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let mut f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let scope_a = f.scope;
    let target = agent(&f, DeliveryPurpose::Work).await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let (_, a) = reserved(&f, target.agent_id).await;
    let pending = || {
        sqlx::query_as::<_, (String, i64, Option<OffsetDateTime>)>(
            "SELECT state,attempt_generation,retry_at FROM deliveries WHERE id=$1",
        )
        .bind(a)
        .fetch_one(&f.pool)
    };
    let baseline = pending().await.unwrap();
    assert_eq!((baseline.0.as_str(), baseline.1), ("pending", 0));
    let mut tx = f.auth.begin().await.unwrap();
    f.scope = f
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            account(&f),
            scope_a.organization_id,
            "Healthy delivery queue",
            owlspace_server::authority::DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let target = agent(&f, DeliveryPurpose::Work).await;
    open_carrier(&f, target.agent_id, &gateway, true).await;
    let (_, b) = reserved(&f, target.agent_id).await;
    let jobs = core(url.clone(), |builder| builder).await.jobs.unwrap();
    let replica = core(url, |builder| builder).await.jobs.unwrap();
    let mut locked = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE (organization_id,id)=($1,$2) FOR UPDATE")
        .bind(scope_a.organization_id)
        .bind(scope_a.workspace_id)
        .execute(&mut *locked)
        .await
        .unwrap();
    jobs.run_due_jobs(Some(1)).await.unwrap();
    from_offer(&f, b).await;
    let before = OffsetDateTime::now_utc();
    let deadline = replica
        .run_due_jobs(Some(1))
        .await
        .unwrap()
        .next_wake_at
        .unwrap();
    assert!(
        deadline > before && deadline <= before + time::Duration::seconds(2),
        "{deadline}"
    );
    assert_eq!(pending().await.unwrap(), baseline);
    locked.commit().await.unwrap();
    replica.run_due_jobs(Some(1)).await.unwrap();
    assert_eq!(from_offer(&f, a).await.attempt.attempt_generation, 1);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn managed_dm_retry_pins_first_claim_across_a_preclaim_timeout() {
    use super::{
        http::{DeliveryHttp, owner, root},
        retry::retry,
    };
    use crate::{
        channels::http::{Credential, uid},
        common::auth::{BROWSER, expect},
    };
    use axum::http::StatusCode as S;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let owner = owner(&f).await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    let gateway = Gateway::start().await;
    let (machine, _) = open_carrier(&f, target.agent_id, &gateway, true).await;
    let built = core(url, std::convert::identity).await;
    let jobs = built.jobs.unwrap();
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    sqlx::query("INSERT INTO machine_runtime_slots (organization_id,machine_id,slot_id,provider) SELECT $1,$2,unnest($3::uuid[]),'codex'")
        .bind(f.scope.organization_id).bind(machine).bind(&[first,second][..]).execute(&f.pool).await.unwrap();
    let select = async |slot| {
        sqlx::query("UPDATE agents SET allowed_runtime_accounts=$2, runtime_account_provider='codex', desired_runtime_account=$3, runtime_account_generation=runtime_account_generation+1 WHERE id=$1")
            .bind(target.agent_id).bind(&[first,second][..]).bind(slot).execute(&f.pool).await.unwrap();
        sqlx::query_scalar::<_, i64>("UPDATE machines SET binding_version=binding_version+1 WHERE id=$1 RETURNING binding_version")
            .bind(machine).fetch_one(&f.pool).await.unwrap()
    };
    let version = select(first).await;
    let sent = Channels::new(&f.auth)
        .send_dm(
            f.scope,
            channels::Caller::Human(account(&f)),
            target.agent_id,
            1,
            message("First executable replay", None),
        )
        .await
        .unwrap();
    let parent = channel_delivery(&f, sent.message.unwrap().id).await;
    let expire_pending = async |id| {
        sqlx::query("UPDATE deliveries SET reserved_at=clock_timestamp()-interval '16 minutes',pending_since=clock_timestamp()-interval '16 minutes' WHERE id=$1")
            .bind(id).execute(&f.pool).await.unwrap();
        due(&f, id).await;
        jobs.run_due_jobs(None).await.unwrap();
    };
    let read_pin = |id| {
        sqlx::query_as::<_, (Option<Uuid>,Option<i64>,Option<i64>,Option<i64>)>(
        "SELECT runtime_account_slot,runtime_account_generation,replay_from_seq,replay_to_seq FROM deliveries WHERE id=$1")
        .bind(id).fetch_one(&f.pool)
    };
    let path = format!(
        "{}/channels/{}",
        root(&f, BROWSER),
        sent.channel.unwrap().id
    );
    let retry_manually = async |id, key| {
        uid(&expect(
            retry(&f.app, Credential::Browser(&owner), &path, id, Some(key)).await,
            S::ACCEPTED,
        )
        .await["delivery_id"])
    };
    let api = |id, carrier: CarrierFence| {
        DeliveryHttp::new(
            &f,
            &built.router,
            &target.credential,
            id,
            carrier.attempt.attempt_generation,
            carrier.carrier_epoch,
        )
    };
    let claim_body = |api: &DeliveryHttp<'_>, binding, slot, generation| {
        json!({
        "attempt_generation":api.attempt,"carrier_epoch":api.epoch,"applied_binding_version":binding,
        "runtime_account_slot":slot,"runtime_account_generation":generation})
    };

    expire_pending(parent).await;
    let child = retry_manually(parent, "first-after-offline-timeout").await;
    assert_eq!(read_pin(child).await.unwrap(), (None, None, None, None));
    jobs.run_due_jobs(None).await.unwrap();
    let child_api = api(child, from_offer(&f, child).await);
    let old_claim = claim_body(&child_api, version, first, None::<i64>);
    assert_eq!(
        child_api.post("claim", old_claim, S::CONFLICT).await["code"],
        "runtime_account_blocked"
    );
    let claimed = child_api
        .post(
            "claim",
            claim_body(&child_api, version, first, Some(1)),
            S::OK,
        )
        .await;
    let mut failed = child_api.fence(&claimed);
    failed["terminal_operation_id"] = json!(Uuid::new_v4());
    failed["outcome"] = json!("failed");
    child_api.post("complete", failed, S::OK).await;

    let grandchild = retry_manually(child, "after-claimed-failure").await;
    let pin = read_pin(grandchild).await.unwrap();
    assert_eq!((pin.0, pin.1), (Some(first), Some(1)));
    assert!(pin.2.is_some() && pin.3.is_some());
    sqlx::query(
        "UPDATE deliveries SET reserved_at=clock_timestamp()-interval '17 minutes' WHERE id=$1",
    )
    .bind(child)
    .execute(&f.pool)
    .await
    .unwrap();
    expire_pending(grandchild).await;
    let next = retry_manually(grandchild, "after-another-offline-timeout").await;
    assert_eq!(read_pin(next).await.unwrap(), pin);
    let changed = select(second).await;
    jobs.run_due_jobs(None).await.unwrap();
    let next_api = api(next, from_offer(&f, next).await);
    assert_eq!(
        next_api
            .post(
                "claim",
                claim_body(&next_api, changed, second, Some(2)),
                S::CONFLICT
            )
            .await["code"],
        "runtime_account_blocked"
    );
}

#[tokio::test]
async fn channel_responder_revision_fences_offers_and_private_removal() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let a = agent(&f, DeliveryPurpose::Attention).await;
    let b = agent(&f, DeliveryPurpose::Attention).await;
    open_carrier(&f, a.agent_id, &gateway, false).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let channels = Channels::new(&f.auth);
    let human = channels::Caller::Human(account(&f));
    let fields = |agent| ChannelFields {
        name: "Team".into(),
        default_response_agent_id: Some(Some(agent)),
        ..ChannelFields::default()
    };
    let room = channels
        .create(f.scope, human, Kind::Private, fields(a.agent_id))
        .await
        .unwrap()
        .channel
        .unwrap();
    let one = send(&f, &channels, human, &room, "First", None).await;
    send(&f, &channels, human, &room, "Second", None).await;
    assert_eq!(count(&f, room.id).await, 2);
    let id = channel_delivery(&f, one.message_id.unwrap()).await;
    jobs.run_due_jobs(None).await.unwrap();
    let transport = from_offer(&f, id).await;
    let mut revision = room.revision;
    for target in [b.agent_id, a.agent_id] {
        revision = channels
            .apply(
                f.scope,
                human,
                room.id,
                channels::Command::Settings {
                    expected_revision: revision,
                    fields: fields(target),
                },
            )
            .await
            .unwrap()
            .revision;
    }
    assert_eq!(count(&f, room.id).await, 2);
    assert!(matches!(
        jobs.dispatch()
            .claim(&a.credential, transport.attempt, None)
            .await,
        Err(DeliveryError::Stale)
    ));
    let posted = send(&f, &channels, human, &room, "For B", Some(b.agent_id)).await;
    let targets: Vec<Uuid> =
        sqlx::query_scalar("SELECT target_agent_id FROM deliveries WHERE source_id=$1")
            .bind(posted.message_id)
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert_eq!(targets, [b.agent_id]);
    let result = channels
        .apply(
            f.scope,
            human,
            room.id,
            channels::Command::RemoveMember(Participant::Agent(a.agent_id)),
        )
        .await
        .unwrap();
    assert_eq!(result.channel.unwrap().default_response_agent_id, None);
    send(&f, &channels, human, &room, "No responder", None).await;
    assert_eq!(count(&f, room.id).await, 3);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn channel_reply_targets_are_distinct_and_require_a_live_same_epoch_parent() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let a = agent(&f, DeliveryPurpose::Attention).await;
    let b = agent(&f, DeliveryPurpose::Attention).await;
    let channels = Channels::new(&f.auth);
    let human = channels::Caller::Human(account(&f));
    let room = channels
        .create(
            f.scope,
            human,
            Kind::Public,
            ChannelFields {
                name: "Ask".into(),
                default_response_agent_id: Some(Some(b.agent_id)),
                ..ChannelFields::default()
            },
        )
        .await
        .unwrap()
        .channel
        .unwrap();
    let parent = send(
        &f,
        &channels,
        channels::Caller::Agent(&a.credential),
        &room,
        "Here",
        None,
    )
    .await
    .message_id
    .unwrap();
    let reply = |epoch, mentions| channels::Command::Append {
        expected_thread_epoch: epoch,
        content: Content {
            body: "Why?".into(),
            reply_to_message_id: Some(parent),
            mentioned_agent_ids: mentions,
            ..Content::default()
        },
    };
    channels
        .apply(
            f.scope,
            channels::Caller::Agent(&b.credential),
            room.id,
            reply(1, vec![]),
        )
        .await
        .unwrap();
    assert_eq!(count(&f, room.id).await, 0);
    let first = channels
        .apply(f.scope, human, room.id, reply(1, vec![]))
        .await
        .unwrap();
    let id = channel_delivery(&f, first.message_id.unwrap()).await;
    assert_eq!(
        sqlx::query_scalar::<_, Uuid>("SELECT target_agent_id FROM deliveries WHERE id=$1")
            .bind(id)
            .fetch_one(&f.pool)
            .await
            .unwrap(),
        a.agent_id
    );
    channels
        .apply(
            f.scope,
            human,
            room.id,
            reply(1, vec![a.agent_id, b.agent_id]),
        )
        .await
        .unwrap();
    assert_eq!(count(&f, room.id).await, 3);
    channels
        .apply(
            f.scope,
            human,
            room.id,
            channels::Command::Edit {
                message_id: first.message_id.unwrap(),
                expected_revision: 1,
                content: message("also explicit", Some(a.agent_id)),
            },
        )
        .await
        .unwrap();
    assert_eq!(count(&f, room.id).await, 3);
    let other = channel(&f, Kind::Public, "Other").await;
    assert!(
        channels
            .apply(f.scope, human, other.id, reply(1, vec![]))
            .await
            .is_err()
    );
    channels
        .apply(
            f.scope,
            human,
            room.id,
            channels::Command::Reset {
                expected_thread_epoch: 1,
            },
        )
        .await
        .unwrap();
    assert!(
        channels
            .apply(f.scope, human, room.id, reply(2, vec![]))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn channel_responder_readdress_after_switch_or_removal_never_revives_a_prior_offer() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let a = agent(&f, DeliveryPurpose::Attention).await;
    let b = agent(&f, DeliveryPurpose::Attention).await;
    open_carrier(&f, a.agent_id, &gateway, false).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let service = Channels::new(&f.auth);
    let caller = channels::Caller::Human(account(&f));
    let fields = |id| ChannelFields {
        name: "Routing".into(),
        default_response_agent_id: Some(Some(id)),
        ..ChannelFields::default()
    };
    let room = service
        .create(f.scope, caller, Kind::Public, fields(a.agent_id))
        .await
        .unwrap()
        .channel
        .unwrap();
    let source = send(&f, &service, caller, &room, "Question", None)
        .await
        .message_id
        .unwrap();
    let id = channel_delivery(&f, source).await;
    jobs.run_due_jobs(None).await.unwrap();
    let original = from_offer(&f, id).await;
    let edit = |expected_revision, target| channels::Command::Edit {
        message_id: source,
        expected_revision,
        content: message("Adjusted", target),
    };
    service
        .apply(f.scope, caller, room.id, edit(1, None))
        .await
        .unwrap();
    assert_eq!(count(&f, room.id).await, 1);
    service
        .apply(
            f.scope,
            caller,
            room.id,
            channels::Command::Settings {
                expected_revision: room.revision,
                fields: fields(b.agent_id),
            },
        )
        .await
        .unwrap();
    service
        .apply(f.scope, caller, room.id, edit(2, Some(a.agent_id)))
        .await
        .unwrap();
    assert!(matches!(
        jobs.dispatch()
            .claim(&a.credential, original.attempt, None)
            .await,
        Err(DeliveryError::Stale)
    ));
    jobs.run_due_jobs(None).await.unwrap();
    let latest = || async {
        sqlx::query_scalar::<_,Uuid>("SELECT id FROM deliveries WHERE source_id=$1 ORDER BY reserved_at DESC,id DESC LIMIT 1").bind(source).fetch_one(&f.pool).await.unwrap()
    };
    let directed = from_offer(&f, latest().await).await;
    service
        .apply(f.scope, caller, room.id, edit(3, None))
        .await
        .unwrap();
    service
        .apply(f.scope, caller, room.id, edit(4, Some(a.agent_id)))
        .await
        .unwrap();
    service
        .apply(f.scope, caller, room.id, edit(5, Some(a.agent_id)))
        .await
        .unwrap();
    assert_eq!(count(&f, room.id).await, 3);
    assert!(matches!(
        jobs.dispatch()
            .claim(&a.credential, directed.attempt, None)
            .await,
        Err(DeliveryError::Stale)
    ));
    jobs.run_due_jobs(None).await.unwrap();
    let current = from_offer(&f, latest().await).await;
    jobs.dispatch()
        .claim(&a.credential, current.attempt, None)
        .await
        .unwrap();
}

#[tokio::test]
async fn channel_responder_requires_current_write_and_manager_authority() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let a = agent(&f, DeliveryPurpose::Attention).await;
    open_carrier(&f, a.agent_id, &gateway, false).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let service = Channels::new(&f.auth);
    let caller = channels::Caller::Human(account(&f));
    let fields = |id| ChannelFields {
        name: "Policy".into(),
        default_response_agent_id: Some(Some(id)),
        ..ChannelFields::default()
    };
    assert!(matches!(
        service
            .create(f.scope, caller, Kind::Private, fields(Uuid::new_v4()))
            .await,
        Err(channels::ChannelError::Authority(_))
    ));
    let room = service
        .create(f.scope, caller, Kind::Private, fields(a.agent_id))
        .await
        .unwrap()
        .channel
        .unwrap();
    let settings = |fields| channels::Command::Settings {
        expected_revision: room.revision,
        fields,
    };
    assert!(matches!(
        service
            .apply(f.scope, caller, room.id, settings(fields(Uuid::new_v4())))
            .await,
        Err(channels::ChannelError::Authority(_))
    ));
    let role = |role| channels::Command::SetMember {
        participant: Participant::Agent(a.agent_id),
        role,
    };
    service
        .apply(f.scope, caller, room.id, role(Role::Manager))
        .await
        .unwrap();
    let changed = service
        .apply(
            f.scope,
            caller,
            room.id,
            settings(ChannelFields {
                name: "Policy".into(),
                posting_policy: PostingPolicy::ManagersOnly,
                ..ChannelFields::default()
            }),
        )
        .await
        .unwrap();
    let first = send(&f, &service, caller, &room, "Can you reply?", None)
        .await
        .message_id
        .unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, channel_delivery(&f, first).await).await;
    sqlx::query("UPDATE agents SET permissions=array_remove(permissions,'write') WHERE id=$1")
        .bind(a.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    send(&f, &service, caller, &room, "Ordinary post", None).await;
    assert_eq!(count(&f, room.id).await, 1);
    assert!(matches!(
        jobs.dispatch()
            .claim(&a.credential, offer.attempt, None)
            .await,
        Err(DeliveryError::Stale)
    ));
    send(&f, &service, caller, &room, "Explicit", Some(a.agent_id)).await;
    assert_eq!(count(&f, room.id).await, 2);
    sqlx::query("UPDATE agents SET permissions=array_append(permissions,'write') WHERE id=$1")
        .bind(a.agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let demoted = service
        .apply(f.scope, caller, room.id, role(Role::Member))
        .await
        .unwrap()
        .channel
        .unwrap();
    assert_eq!(demoted.default_response_agent_id, None);
    assert_eq!(demoted.revision, changed.revision + 1);
    send(&f, &service, caller, &room, "No default", None).await;
    assert_eq!(count(&f, room.id).await, 2);
}

#[tokio::test]
async fn channel_responder_loses_private_local_offer_on_author_removal() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let (member, principal) = f.person("member", Some("member")).await;
    sqlx::query("INSERT INTO group_principals (organization_id,workspace_id,group_id,principal_id)
        SELECT organization_id,workspace_id,id,$2 FROM groups WHERE workspace_id=$1 AND name='default'")
        .bind(f.scope.workspace_id).bind(principal).execute(&f.pool).await.unwrap();
    let gateway = Gateway::start().await;
    let a = agent(&f, DeliveryPurpose::Attention).await;
    open_carrier(&f, a.agent_id, &gateway, false).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let service = Channels::new(&f.auth);
    let caller = channels::Caller::Human(account(&f));
    let room = service
        .create(
            f.scope,
            caller,
            Kind::Private,
            ChannelFields {
                name: "Private".into(),
                default_response_agent_id: Some(Some(a.agent_id)),
                ..ChannelFields::default()
            },
        )
        .await
        .unwrap()
        .channel
        .unwrap();
    let add = || channels::Command::SetMember {
        participant: Participant::Human(member),
        role: Role::Member,
    };
    service
        .apply(f.scope, caller, room.id, add())
        .await
        .unwrap();
    let first = send(
        &f,
        &service,
        channels::Caller::Human(HumanCaller { account_id: member }),
        &room,
        "Help",
        None,
    )
    .await
    .message_id
    .unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, channel_delivery(&f, first).await).await;
    service
        .apply(
            f.scope,
            caller,
            room.id,
            channels::Command::RemoveMember(Participant::Human(member)),
        )
        .await
        .unwrap();
    service
        .apply(f.scope, caller, room.id, add())
        .await
        .unwrap();
    assert_eq!(row(&f, offer.attempt.delivery_id).await.0, "superseded");
    assert!(matches!(
        jobs.dispatch()
            .claim(&a.credential, offer.attempt, None)
            .await,
        Err(DeliveryError::Stale)
    ));
}

struct TestManagedWorker {
    token: i32,
    reject_after: Option<u8>,
    checks: AtomicU8,
}

impl owlspace_server::dispatch::ManagedWorkerFence for TestManagedWorker {
    fn check<'a>(
        &'a self,
        db: &'a mut sqlx::PgConnection,
        fence: ClaimFence,
    ) -> owlspace_server::authority::AuthorityFuture<'a, ()> {
        Box::pin(async move {
            use owlspace_server::authority::AuthorityError;
            let delivery = fence.attempt.delivery_id;
            let current: bool = sqlx::query_scalar(
                "SELECT live AND token=$2 FROM test_managed_worker WHERE delivery=$1 FOR UPDATE",
            )
            .bind(delivery)
            .bind(self.token)
            .fetch_optional(db)
            .await?
            .unwrap_or(false);
            let check = self.checks.fetch_add(1, Ordering::Relaxed);
            if !current || self.reject_after.is_some_and(|reject| check >= reject) {
                return Err(AuthorityError::Denied);
            }
            Ok(())
        })
    }
}

async fn adopt_managed_input(
    f: &Fixture,
    handle: &ManagedClaim,
    generation: Uuid,
    old_worker: &TestManagedWorker,
    original: &owlspace_server::dispatch::DeliveryInput,
) -> Arc<TestManagedWorker> {
    let id = handle.attempt().delivery_id;
    let observations = || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM delivery_context_observations WHERE delivery_id=$1 AND claim_generation=$2")
            .bind(id).bind(generation).fetch_one(&f.pool)
    };
    let before = observations().await.unwrap();
    sqlx::query("UPDATE test_managed_worker SET token=2 WHERE delivery=$1")
        .bind(id)
        .execute(&f.pool)
        .await
        .unwrap();
    let Reconciliation::HeldByCaller(adopted) = handle.reconcile().await.unwrap() else {
        panic!("replacement worker must recover the original claim");
    };
    assert_eq!(adopted.claim_generation, generation);
    let worker = Arc::new(TestManagedWorker {
        token: 2,
        reject_after: None,
        checks: AtomicU8::new(0),
    });
    let reread = handle
        .read_delivery_input_fenced(generation, worker.as_ref(), None, 24)
        .await
        .unwrap();
    assert_eq!(format!("{reread:?}"), format!("{original:?}"));
    assert_eq!(observations().await.unwrap(), before);
    assert!(
        handle
            .read_delivery_input_fenced(generation, old_worker, None, 24)
            .await
            .is_err()
    );
    worker
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "One claimed delivery exercises the worker fence, replay and settlement together"
)]
async fn shared_attention_fences_mcp_and_settles_business_skip_without_a_gate() {
    use owlspace_server::dispatch::{BusinessSkipReason, ManagedHistory};
    use owlspace_types::fleet::{AgentPermission, AgentRegistrationRequest};
    use rmcp::model::CallToolRequestParams;
    use tower::ServiceExt as _;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let browser = super::http::owner(&f).await;
    let machine = Uuid::new_v4();
    let agent = Uuid::new_v4();
    let scope = f.scope;
    let mut tx = f.auth.begin().await.unwrap();
    let machine_effects = f
        .auth
        .register_workspace_machine(
            &mut tx,
            account(&f),
            scope,
            machine,
            Uuid::new_v4(),
            "Managed test",
        )
        .await
        .unwrap();
    let agent_effects = f
        .auth
        .register_workspace_agent(
            &mut tx,
            account(&f),
            &owlspace_server::auth::ManagedAgentRegistration {
                scope,
                machine_id: machine,
                agent: AgentRegistrationRequest {
                    agent_id: agent,
                    name: "Workspace test peer".into(),
                    permissions: vec![
                        AgentPermission::Read,
                        AgentPermission::Write,
                        AgentPermission::Dispatch,
                        AgentPermission::AutomationWrite,
                    ],
                },
                delivery_purposes: vec![DeliveryPurpose::Attention],
            },
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    machine_effects.publish(&f.auth).await;
    agent_effects.publish(&f.auth).await;
    let (scheduled_machine, scheduled_agent, group) =
        register_managed_automation_peer(&f, &browser, agent).await;
    sqlx::query("CREATE TABLE test_managed_worker (delivery uuid PRIMARY KEY, live bool NOT NULL, token integer NOT NULL DEFAULT 1)")
        .execute(&f.pool)
        .await
        .unwrap();
    let claims = Arc::new(Mutex::new(Vec::new()));
    let storage = tempfile::tempdir().unwrap();
    let availability = Arc::new(AtomicU8::new(1));
    let built = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(secret(url)),
        mode: ServerMode::Core,
        internal_shared_secret: Some(secret("dispatch-integration-private")),
        storage: Some(owlspace_server::config::PayloadStorage::Local(
            storage.path().into(),
        )),
        ..ServerConfig::default()
    })
    .with_managed_agent_executor(Executor {
        pool: f.pool.clone(),
        claims: claims.clone(),
        offline: Arc::default(),
        availability: availability.clone(),
    })
    .build_server()
    .await
    .unwrap();
    let jobs = built.jobs.unwrap();
    let mcp = built.mcp.unwrap();
    let app = built.router;
    let general = channel(&f, Kind::Public, "Test public discussions").await;
    let private = channel(&f, Kind::Private, "Hidden discussion").await;
    let channels = Channels::new(&f.auth);
    let human = channels::Caller::Human(account(&f));
    let first = send(
        &f,
        &channels,
        human,
        &general,
        "First offered input",
        Some(agent),
    )
    .await
    .message_id
    .unwrap();
    let first = channel_delivery(&f, first).await;
    jobs.run_due_jobs(None).await.unwrap();
    let handle = claims
        .lock()
        .unwrap()
        .pop()
        .expect("shared offer bypasses unavailable presence");
    assert_eq!(handle.target().machine_id, machine);
    assert_eq!(handle.attempt().delivery_id, first);
    let operation = Uuid::new_v4();
    for _ in 0..2 {
        let done = handle
            .business_skip(operation, BusinessSkipReason::InsufficientCapacity)
            .await
            .unwrap();
        assert!(matches!(
            done.outcome,
            CompletionOutcome::BusinessSkip(BusinessSkipReason::InsufficientCapacity)
        ));
        assert!(done.gate_id.is_none());
    }
    let second = send(
        &f,
        &channels,
        human,
        &general,
        "Claim-bound input",
        Some(agent),
    )
    .await
    .message_id
    .unwrap();
    let hidden = send(&f, &channels, human, &private, "Hidden file owner", None)
        .await
        .message_id
        .unwrap();
    let public_attachment =
        test_message_attachment(&f, storage.path(), second, "public-file").await;
    let private_attachment =
        test_message_attachment(&f, storage.path(), hidden, "hidden-file").await;
    let (path, version) = test_managed_space_file(&f, storage.path()).await;
    let second = channel_delivery(&f, second).await;
    jobs.run_due_jobs(None).await.unwrap();
    let handle = claims.lock().unwrap().pop().unwrap();
    assert_eq!(
        handle.receipt().await.unwrap(),
        TransportDisposition::Accepted
    );
    assert_eq!(
        handle.not_accepted(Refusal::Capacity).await.unwrap(),
        TransportDisposition::AlreadyAccepted
    );
    assert!(matches!(handle.claim().await, Err(DeliveryError::NotFound)));
    sqlx::query("INSERT INTO test_managed_worker VALUES ($1,true)")
        .bind(second)
        .execute(&f.pool)
        .await
        .unwrap();
    let worker = Arc::new(TestManagedWorker {
        token: 1,
        reject_after: None,
        checks: AtomicU8::new(0),
    });
    let Claim::Held { lease, input } = handle.claim_fenced(worker.as_ref()).await.unwrap() else {
        panic!("managed claim")
    };
    let generation = lease.claim_generation;
    let worker = adopt_managed_input(&f, &handle, generation, &worker, &input).await;
    let envelope = |name, tool, params| {
        CallToolRequestParams::new(name).with_arguments(
            json!({"tool":tool,"workspace_id":scope.workspace_id,"arguments":params})
                .as_object()
                .unwrap()
                .clone(),
        )
    };
    assert!(
        handle
            .read_history(
                generation,
                worker.as_ref(),
                ManagedHistory::Increment,
                None,
                10
            )
            .await
            .is_ok()
    );
    assert!(
        mcp.call_managed_tool(
            &handle,
            generation,
            worker.clone(),
            envelope(
                "call_read_tool",
                "channels.get_channel_messages",
                json!({"channel_id": general.id})
            )
        )
        .await
        .result
        .is_ok()
    );
    assert!(
        mcp.call_managed_tool(
            &handle,
            generation,
            worker.clone(),
            envelope(
                "call_read_tool",
                "channels.get_channel_messages",
                json!({"channel_id": private.id})
            )
        )
        .await
        .result
        .is_err()
    );
    for (tool, params, allowed) in [
        (
            "context.get_instructions",
            json!({"channel_id":general.id}),
            true,
        ),
        (
            "context.get_instructions",
            json!({"channel_id":private.id}),
            false,
        ),
        (
            "context.get_instructions",
            json!({"delivery_id":Uuid::new_v4()}),
            false,
        ),
        (
            "context.memory_file_view",
            json!({"scope":"personal"}),
            false,
        ),
        (
            "context.memory_file_view",
            json!({"scope":"workspace"}),
            true,
        ),
        (
            "context.instruction_list",
            json!({"scope":"workspace"}),
            true,
        ),
        (
            "context.instruction_list",
            json!({"scope":"personal"}),
            false,
        ),
        ("skills.list_skills", json!({"scope":"workspace"}), true),
        ("skills.list_skills", json!({"scope":"personal"}), false),
        ("files.list_space_files", json!({"scope":"workspace"}), true),
        ("files.list_space_files", json!({"scope":"personal"}), false),
        (
            "files.get_space_file_download_url",
            json!({"path_id":path,"version_id":version,"scope":"workspace"}),
            true,
        ),
        (
            "files.get_space_file_download_url",
            json!({"path_id":path,"version_id":version,"scope":"personal"}),
            false,
        ),
    ] {
        let outcome = mcp
            .call_managed_tool(
                &handle,
                generation,
                worker.clone(),
                envelope("call_read_tool", tool, params),
            )
            .await;
        assert_eq!(
            outcome.result.is_ok(),
            allowed,
            "{tool}: {:?}",
            outcome.result
        );
    }
    let list = mcp
        .call_managed_tool(
            &handle,
            generation,
            worker.clone(),
            envelope("call_read_tool", "files.list_attachments", json!({})),
        )
        .await
        .result
        .unwrap()
        .structured_content
        .unwrap();
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], json!(public_attachment));
    assert_eq!(items[0]["can_delete"], false);
    for (id, visible) in [(public_attachment, true), (private_attachment, false)] {
        let result = mcp
            .call_managed_tool(
                &handle,
                generation,
                worker.clone(),
                envelope(
                    "call_read_tool",
                    "files.get_attachment_download_url",
                    json!({"attachment_id":id}),
                ),
            )
            .await
            .result;
        if visible {
            let response = result.unwrap().structured_content.unwrap();
            let path = reqwest::Url::parse(response["url"].as_str().unwrap()).unwrap();
            let response = app
                .clone()
                .oneshot(
                    axum::http::Request::builder()
                        .uri(path.path())
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(
                axum::body::to_bytes(response.into_body(), 64)
                    .await
                    .unwrap(),
                "public-file"
            );
        } else {
            assert!(result.is_err());
        }
    }
    let post = |key: &str, body: &str| {
        envelope(
            "call_write_tool",
            "channels.post_channel_message",
            json!({"channel_id":general.id,"expected_thread_epoch":general.thread_epoch,"body":body,"idempotency_key":key}),
        )
    };
    let board = |name| {
        envelope(
            "call_write_tool",
            "kanban.create_board",
            json!({"name":name}),
        )
    };
    let failed = Arc::new(TestManagedWorker {
        token: worker.token,
        reject_after: Some(1),
        checks: AtomicU8::new(0),
    });
    assert!(
        mcp.call_managed_tool(
            &handle,
            generation,
            failed.clone(),
            board("Managed change must roll back")
        )
        .await
        .result
        .is_err()
    );
    assert_eq!(failed.checks.load(Ordering::Relaxed), 2);
    let present: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM boards WHERE name='Managed change must roll back')",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert!(!present);
    let created = mcp
        .call_managed_tool(&handle, generation, worker.clone(), board("Managed Board"))
        .await
        .result
        .unwrap();
    assert_ne!(created.is_error, Some(true));
    assert!(
        mcp.call_managed_tool(
            &handle,
            generation,
            worker.clone(),
            post("managed-reply", "A claim-scoped reply")
        )
        .await
        .result
        .is_ok()
    );
    let once_at = (time::OffsetDateTime::now_utc() + time::Duration::hours(2))
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap();
    let create_schedule = || {
        envelope(
            "call_write_tool",
            "automation.create_schedule",
            json!({
                "name":"Managed automation", "timing":{"kind":"once","once_at":once_at},
                "timezone":"UTC", "prompt":"Review work", "target_agent_ids":[scheduled_agent],
                "idempotency_key":"managed-schedule"
            }),
        )
    };
    let denied = mcp
        .call_managed_tool(&handle, generation, worker.clone(), create_schedule())
        .await;
    assert!(denied.result.is_err());
    let root_group = create_root_dispatch_group(&f, &browser, scheduled_machine).await;
    set_managed_group_member(&f, &browser, group, agent, false).await;
    let denied = mcp
        .call_managed_tool(&handle, generation, worker.clone(), create_schedule())
        .await;
    assert!(
        denied.result.is_err(),
        "the Agent's custom Group grant is required"
    );
    set_managed_group_member(&f, &browser, group, agent, true).await;
    let scheduled = mcp
        .call_managed_tool(&handle, generation, worker.clone(), create_schedule())
        .await;
    assert_ne!(scheduled.result.unwrap().is_error, Some(true));
    assert!(scheduled.next_wake_at.is_some());
    let authorizer: Uuid = sqlx::query_scalar(
        "SELECT authorizer_account_id FROM schedules WHERE name='Managed automation'",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(authorizer, account(&f).account_id);

    let mention_target = register_managed_mention_peer(&f, scheduled_machine).await;
    let discussion = ManagedDiscussionFixture {
        f: &f,
        browser: &browser,
        jobs: &jobs,
        claims: &claims,
        mcp: &mcp,
        agent,
    };
    discussion
        .verify_managed_mentions(
            (&handle, generation, &worker),
            mention_target,
            (root_group, group),
        )
        .await;

    let work = f.agent(DeliveryPurpose::Work).await;
    let (work_machine,): (Uuid,) = sqlx::query_as("SELECT machine_id FROM agents WHERE id=$1")
        .bind(work.agent_id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM group_machines WHERE workspace_id=$1 AND machine_id=$2")
        .bind(scope.workspace_id)
        .bind(work_machine)
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id)
        SELECT organization_id,workspace_id,id,$2 FROM groups WHERE workspace_id=$1 AND name='Agent only'")
        .bind(scope.workspace_id).bind(work_machine).execute(&f.pool).await.unwrap();
    let board_id = f.board("Managed work selection").await;
    let card = f
        .create(super::human(f.owner), board_id, "Managed work")
        .await;
    let card = f.move_default(&card, Category::Ready).await;
    let dispatch_work = || {
        envelope(
            "call_write_tool",
            "kanban.dispatch_card",
            json!({
                "card_id":card.id,"target_agent_id":work.agent_id,"expected_revision":card.revision,
                "idempotency_key":"claim-work"
            }),
        )
    };
    let denied = mcp
        .call_managed_tool(&handle, generation, worker.clone(), dispatch_work())
        .await;
    assert!(denied.result.is_err(), "triggerer lacks DispatchAction");
    verify_managed_assignments(
        &discussion,
        (&handle, generation, &worker),
        (work_machine, work.agent_id, scheduled_agent, group),
    )
    .await;
    sqlx::query("INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id)
        SELECT organization_id,workspace_id,id,$2 FROM groups WHERE workspace_id=$1 AND name='default'")
        .bind(scope.workspace_id).bind(work_machine).execute(&f.pool).await.unwrap();
    let dispatched = mcp
        .call_managed_tool(&handle, generation, worker.clone(), dispatch_work())
        .await;
    assert_ne!(dispatched.result.unwrap().is_error, Some(true));
    assert!(dispatched.next_wake_at.is_some());
    let authorizer: Uuid =
        sqlx::query_scalar("SELECT execution_authorizer_account_id FROM cards WHERE id=$1")
            .bind(card.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(authorizer, f.owner);

    let waiting = f
        .create(super::human(f.owner), board_id, "Implicit work selection")
        .await;
    let waiting = assign(&f, &waiting, work.agent_id).await;
    let ready = f.location(board_id, Category::Ready).await;
    let backlog = f.location(board_id, Category::Backlog).await;
    let location = |at: owlspace_server::kanban::Location| {
        json!({
            "board_id":at.board.id,"column_id":at.column.id,
            "expected_board_revision":at.board.expected,"expected_column_revision":at.column.expected,
        })
    };
    sqlx::query("DELETE FROM group_machines gm USING groups g WHERE (gm.organization_id,gm.workspace_id,gm.group_id)=(g.organization_id,g.workspace_id,g.id)
        AND gm.workspace_id=$1 AND gm.machine_id=$2 AND g.name='default'")
        .bind(scope.workspace_id).bind(work_machine).execute(&f.pool).await.unwrap();
    let denied_move = mcp.call_managed_tool(&handle, generation, worker.clone(),
        envelope("call_write_tool", "kanban.move_card", json!({
            "card_id":waiting.id,"expected_revision":waiting.revision,"from":location(backlog),"to":location(ready),"position":0,
        }))).await;
    assert!(denied_move.result.is_err());
    assert_eq!(f.state(waiting.id).await.0, Category::Backlog);

    let done = handle
        .complete(
            generation,
            Uuid::new_v4(),
            CompletionOutcome::BusinessSkip(BusinessSkipReason::CapacityContended),
        )
        .await
        .unwrap();
    assert!(matches!(
        done.outcome,
        CompletionOutcome::BusinessSkip(BusinessSkipReason::CapacityContended)
    ));
    assert!(done.gate_id.is_none());
    let outcomes: Vec<String> =
        sqlx::query_scalar("SELECT outcome FROM deliveries WHERE id=ANY($1) ORDER BY id")
            .bind([first, second].as_slice())
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert_eq!(outcomes, ["business_skip", "business_skip"]);
    assert!(
        mcp.call_managed_tool(
            &handle,
            generation,
            worker,
            post("stale", "rejected after completion")
        )
        .await
        .result
        .is_err()
    );
    verify_business_skip_json(&f, &browser, &jobs, &claims, agent).await;
    verify_managed_dm_skips(&f, &jobs, &claims, agent).await;

    discussion.verify_card(&general, &private).await;
    discussion.verify_managers_only(&general, machine).await;
    discussion
        .verify_private(&general, &private, mention_target)
        .await;
    discussion
        .verify_dm(&general, &private, storage.path())
        .await;
    availability.store(0, Ordering::Relaxed);
    discussion
        .verify_directory_presence(&general, &private, mention_target)
        .await;
    verify_managed_automation_skip(&f, &jobs, &claims, &mcp, scheduled_agent).await;
    verify_automation_without_human_root(&discussion, group, scheduled_agent, mention_target).await;
}

async fn verify_automation_without_human_root(
    discussion: &ManagedDiscussionFixture<'_>,
    group: Uuid,
    sender: Uuid,
    target: Uuid,
) {
    use owlspace_server::automation::{
        calendar::Timing,
        schedules::{ScheduleFields, Schedules},
    };
    let f = discussion.f;
    let original = agent(f, DeliveryPurpose::Automation).await;
    sqlx::query(
        "UPDATE agents SET permissions=array_append(permissions,'automation_write') WHERE id=$1",
    )
    .bind(original.agent_id)
    .execute(&f.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE agents SET permissions=ARRAY['read','write','dispatch'] WHERE id=$1")
        .bind(sender)
        .execute(&f.pool)
        .await
        .unwrap();
    for principal in [original.agent_id, sender] {
        set_managed_group_member(f, discussion.browser, group, principal, true).await;
    }
    let schedule = Schedules::new(&f.auth)
        .create(
            f.scope,
            Caller::Agent(&original.credential),
            &ScheduleFields {
                name: "Agent-authored schedule".into(),
                timing: Timing::Once {
                    once_at: OffsetDateTime::now_utc() - time::Duration::seconds(1),
                },
                timezone: "UTC".into(),
                prompt: "Ask the managed attention Agent".into(),
                board_id: None,
                card_id: None,
                target_agent_ids: vec![sender],
                failure_limit: 1,
            },
            "automation-without-human-root",
        )
        .await
        .unwrap();
    let root: (Option<Uuid>, Option<Uuid>) = sqlx::query_as(
        "SELECT authorizer_account_id,authorizer_principal_id FROM schedules WHERE id=$1",
    )
    .bind(schedule.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(root, (None, Some(original.agent_id)));
    discussion.jobs.run_due_jobs(None).await.unwrap();
    let id: Uuid = sqlx::query_scalar("SELECT d.id FROM deliveries d JOIN schedule_runs r ON (r.organization_id,r.workspace_id,r.id)=(d.organization_id,d.workspace_id,d.schedule_run_id) WHERE r.schedule_id=$1")
        .bind(schedule.id).fetch_one(&f.pool).await.unwrap();
    let (claim, generation, worker) = discussion.claim_delivery(id).await;
    let public = channel(f, Kind::Public, "No human attention root").await;
    let source = discussion
        .mention_message(
            (&claim, generation, &worker),
            &public,
            "agent-root-mention",
            &[target],
        )
        .await;
    assert_eq!(
        mention_reservations(f, source).await,
        Vec::<MentionReservation>::new()
    );
    claim
        .complete(generation, Uuid::new_v4(), CompletionOutcome::Succeeded)
        .await
        .unwrap();
}

async fn verify_managed_assignments(
    discussion: &ManagedDiscussionFixture<'_>,
    (claim, generation, worker): (&ManagedClaim, Uuid, &Arc<TestManagedWorker>),
    (machine, target, automation_only, agent_group): (Uuid, Uuid, Uuid, Uuid),
) {
    let f = discussion.f;
    let board = f.board("Claim-bound assignments").await;
    let explicit = f.create(human(f.owner), board, "Backlog assignment").await;
    let implicit = f.create(human(f.owner), board, "Ready assignment").await;
    let implicit = f.move_default(&implicit, Category::Ready).await;
    let assign = |card: &Card, agent: Uuid, explicit: bool| {
        let execution = if explicit {
            json!({"kind":"select","agent_id":agent})
        } else {
            json!({"kind":"keep"})
        };
        discussion.tool("call_write_tool", "kanban.assign_card", json!({
            "card_id":card.id,"expected_revision":card.revision,"principal_ids":[agent],"execution":execution,
        }))
    };
    for (card, selected) in [(&explicit, true), (&implicit, false)] {
        let result = discussion
            .mcp
            .call_managed_tool(
                claim,
                generation,
                worker.clone(),
                assign(card, target, selected),
            )
            .await
            .result;
        assert!(result.is_err(), "root human has no grant");
    }
    let owner: Uuid = sqlx::query_scalar("SELECT p.id FROM members m JOIN principals p ON (p.organization_id,p.workspace_id,p.member_id)=(m.organization_id,m.workspace_id,m.id) WHERE (m.workspace_id,m.account_id)=($1,$2)")
        .bind(f.scope.workspace_id).bind(f.owner).fetch_one(&f.pool).await.unwrap();
    let root_group =
        create_dispatch_group(f, discussion.browser, "Work root only", machine, owner).await;
    set_managed_group_member(f, discussion.browser, agent_group, discussion.agent, false).await;
    for (card, selected) in [(&explicit, true), (&implicit, false)] {
        let result = discussion
            .mcp
            .call_managed_tool(
                claim,
                generation,
                worker.clone(),
                assign(card, target, selected),
            )
            .await
            .result;
        assert!(result.is_err(), "sending Agent has no grant");
    }
    set_managed_group_member(f, discussion.browser, agent_group, discussion.agent, true).await;
    assert!(
        discussion
            .mcp
            .call_managed_tool(
                claim,
                generation,
                worker.clone(),
                assign(&explicit, automation_only, true)
            )
            .await
            .result
            .is_err()
    );
    for (card, selected) in [(&explicit, true), (&implicit, false)] {
        let result = discussion
            .mcp
            .call_managed_tool(
                claim,
                generation,
                worker.clone(),
                assign(card, target, selected),
            )
            .await
            .result
            .unwrap();
        assert_ne!(result.is_error, Some(true));
        let persisted: (Uuid, Uuid, Option<Uuid>) = sqlx::query_as("SELECT execution_agent_id,execution_authorizer_account_id,execution_authorizer_principal_id FROM cards WHERE id=$1")
            .bind(card.id).fetch_one(&f.pool).await.unwrap();
        assert_eq!(persisted, (target, f.owner, None));
    }
    assert_eq!(count(f, explicit.id).await, 0);
    assert_eq!(count(f, implicit.id).await, 1);
    set_managed_group_member(f, discussion.browser, root_group, owner, false).await;
}

struct ManagedDiscussionFixture<'a> {
    f: &'a Fixture,
    browser: &'a Browser,
    jobs: &'a owlspace_server::jobs::JobRunner,
    claims: &'a Mutex<Vec<ManagedClaim>>,
    mcp: &'a owlspace_server::mcp::AgentMcp,
    agent: Uuid,
}

impl ManagedDiscussionFixture<'_> {
    async fn claim(&self, message: Uuid) -> (ManagedClaim, Uuid, Arc<TestManagedWorker>) {
        let id = channel_delivery(self.f, message).await;
        self.claim_delivery(id).await
    }

    async fn claim_delivery(&self, id: Uuid) -> (ManagedClaim, Uuid, Arc<TestManagedWorker>) {
        self.jobs.run_due_jobs(None).await.unwrap();
        let handle = self
            .claims
            .lock()
            .unwrap()
            .iter()
            .find(|item| item.attempt().delivery_id == id)
            .cloned()
            .unwrap();
        sqlx::query("INSERT INTO test_managed_worker VALUES ($1,true)")
            .bind(id)
            .execute(&self.f.pool)
            .await
            .unwrap();
        let worker = Arc::new(TestManagedWorker {
            token: 1,
            reject_after: None,
            checks: AtomicU8::new(0),
        });
        let Claim::Held { lease, input } = handle.claim_fenced(worker.as_ref()).await.unwrap()
        else {
            panic!("managed discussion claim")
        };
        let worker = if matches!(input, owlspace_server::dispatch::DeliveryInput::Card(_)) {
            adopt_managed_input(self.f, &handle, lease.claim_generation, &worker, &input).await
        } else {
            worker
        };
        (handle, lease.claim_generation, worker)
    }

    fn tool(
        &self,
        group: &str,
        tool: &str,
        arguments: Value,
    ) -> rmcp::model::CallToolRequestParams {
        rmcp::model::CallToolRequestParams::new(group.to_owned()).with_arguments(
            [
                ("tool".into(), json!(tool)),
                ("workspace_id".into(), json!(self.f.scope.workspace_id)),
                ("arguments".into(), arguments),
            ]
            .into_iter()
            .collect(),
        )
    }

    async fn verify_reads(
        &self,
        (claim, generation, worker): &(ManagedClaim, Uuid, Arc<TestManagedWorker>),
        channels: &[(Uuid, bool)],
    ) {
        for &(channel, allowed) in channels {
            let result = self
                .mcp
                .call_managed_tool(
                    claim,
                    *generation,
                    worker.clone(),
                    self.tool(
                        "call_read_tool",
                        "channels.get_channel_messages",
                        json!({"channel_id":channel}),
                    ),
                )
                .await
                .result;
            assert_eq!(
                result.is_ok_and(|value| value.is_error != Some(true)),
                allowed,
                "Channel {channel}"
            );
        }
    }

    async fn verify_card(&self, public: &Channel, private: &Channel) {
        let f = self.f;
        let owner = human(f.owner);
        let board = f.board("Managed attention scope").await;
        let card = f.create(owner, board, "Managed Card discussion").await;
        let posted = comment(f, owner, on(&card), "Card input", Some(self.agent)).await;
        let claim = self.claim(posted.id).await;
        self.verify_reads(&claim, &[(public.id, true), (private.id, false)])
            .await;
        claim
            .0
            .complete(claim.1, Uuid::new_v4(), CompletionOutcome::Succeeded)
            .await
            .unwrap();
    }

    async fn mention_message(
        &self,
        (claim, generation, worker): (&ManagedClaim, Uuid, &Arc<TestManagedWorker>),
        channel: &Channel,
        key: &str,
        targets: &[Uuid],
    ) -> Uuid {
        let result = self.mcp.call_managed_tool(claim, generation, worker.clone(), self.tool(
            "call_write_tool", "channels.post_channel_message", json!({
                "channel_id":channel.id,"expected_thread_epoch":channel.thread_epoch,"body":"Review this with me",
                "idempotency_key":key,"mentioned_agent_ids":targets
            }))).await.result.unwrap();
        Uuid::parse_str(result.structured_content.unwrap()["id"].as_str().unwrap()).unwrap()
    }

    #[allow(clippy::too_many_lines)]
    async fn verify_managed_mentions(
        &self,
        caller: (&ManagedClaim, Uuid, &Arc<TestManagedWorker>),
        target: Uuid,
        (root_group, sender_group): (Uuid, Uuid),
    ) {
        let f = self.f;
        let root = managed_root_principal(f).await;
        let public = channel(f, Kind::Public, "Nested attention").await;
        let targets = [target];
        let post = |key| self.mention_message(caller, &public, key, &targets);
        set_managed_group_member(f, self.browser, root_group, root, false).await;
        assert_eq!(
            mention_reservations(f, post("root-denied").await).await,
            Vec::<MentionReservation>::new()
        );
        set_managed_group_member(f, self.browser, root_group, root, true).await;
        set_managed_group_member(f, self.browser, sender_group, self.agent, false).await;
        assert_eq!(
            mention_reservations(f, post("sender-denied").await).await,
            Vec::<MentionReservation>::new()
        );
        set_managed_group_member(f, self.browser, sender_group, self.agent, true).await;
        let posted = self
            .mention_message(caller, &public, "nested-mention", &[self.agent, target])
            .await;
        assert_eq!(
            mention_reservations(f, posted).await,
            [(target, self.agent, Some(f.owner), None)]
        );
        let (next, generation, _) = self.claim(posted).await;
        next.complete(generation, Uuid::new_v4(), CompletionOutcome::Succeeded)
            .await
            .unwrap();

        let card_board = f.board("Managed attention handoff").await;
        let create_comment = async |name: &str, allowed: bool| {
            let card = f.create(human(f.owner), card_board, name).await;
            let (handle, generation, worker) = caller;
            let response = self.mcp.call_managed_tool(handle, generation, worker.clone(), self.tool(
                "call_write_tool", "kanban.add_card_comment", json!({
                    "card_id":card.id,"expected_revision":card.revision,"idempotency_key":name,
                    "body":"Follow up on this Card","mentioned_agent_ids":[target,self.agent],
                }))).await.result.unwrap();
            let source = Uuid::parse_str(
                response.structured_content.unwrap()["comment_id"]
                    .as_str()
                    .unwrap(),
            )
            .unwrap();
            let deliveries = mention_reservations(f, source).await;
            if allowed {
                let mentioned: Vec<Uuid> =
                    sqlx::query_scalar("SELECT mentioned_agent_ids FROM card_comments WHERE id=$1")
                        .bind(source)
                        .fetch_one(&f.pool)
                        .await
                        .unwrap();
                assert!(
                    mentioned.contains(&target),
                    "Card comment must persist the structured target"
                );
                let sources: Vec<(String, Option<Uuid>)> =
                    sqlx::query_as("SELECT input_kind,source_id FROM deliveries WHERE card_id=$1")
                        .bind(card.id)
                        .fetch_all(&f.pool)
                        .await
                        .unwrap();
                assert_eq!(
                    deliveries,
                    [(target, self.agent, Some(f.owner), None)],
                    "Card deliveries: {sources:?}"
                );
                let (next, generation, _) = self.claim(source).await;
                next.complete(generation, Uuid::new_v4(), CompletionOutcome::Succeeded)
                    .await
                    .unwrap();
            } else {
                assert_eq!(deliveries, Vec::<MentionReservation>::new());
            }
        };
        set_managed_group_member(f, self.browser, root_group, root, false).await;
        create_comment("card-root-denied", false).await;
        set_managed_group_member(f, self.browser, root_group, root, true).await;
        set_managed_group_member(f, self.browser, sender_group, self.agent, false).await;
        create_comment("card-sender-denied", false).await;
        set_managed_group_member(f, self.browser, sender_group, self.agent, true).await;
        create_comment("card-two-live-grants", true).await;

        let revoke = post("recheck-authority").await;
        let id = channel_delivery(f, revoke).await;
        self.jobs.run_due_jobs(None).await.unwrap();
        let pending = self
            .claims
            .lock()
            .unwrap()
            .iter()
            .find(|item| item.attempt().delivery_id == id)
            .cloned()
            .unwrap();
        set_managed_group_member(f, self.browser, root_group, root, false).await;
        let worker = TestManagedWorker {
            token: 1,
            reject_after: None,
            checks: AtomicU8::new(0),
        };
        sqlx::query("INSERT INTO test_managed_worker VALUES ($1,true)")
            .bind(id)
            .execute(&f.pool)
            .await
            .unwrap();
        assert!(pending.claim_fenced(&worker).await.is_err());
        set_managed_group_member(f, self.browser, root_group, root, true).await;

        let guard = Channels::new(&f.auth)
            .create(
                f.scope,
                channels::Caller::Human(account(f)),
                Kind::Public,
                ChannelFields {
                    default_response_agent_id: None,
                    name: "Claim-bound Loop Guard".into(),
                    topic: String::new(),
                    instructions: String::new(),
                    project_id: None,
                    posting_policy: PostingPolicy::AllMembers,
                    loop_guard_warning_override: None,
                    loop_guard_hard_stop_override: Some(1),
                },
            )
            .await
            .unwrap()
            .channel
            .unwrap();
        let first = self
            .mention_message(caller, &guard, "first-wake", &[target])
            .await;
        let second = self
            .mention_message(caller, &guard, "paused-wake", &[target])
            .await;
        assert_eq!(mention_reservations(f, first).await.len(), 1);
        assert_eq!(
            mention_reservations(f, second).await,
            Vec::<MentionReservation>::new()
        );
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Exercise the same live claim before and after the human role changes"
    )]
    async fn verify_managers_only(&self, trigger_channel: &Channel, machine: Uuid) {
        let f = self.f;
        let channels = Channels::new(&f.auth);
        let owner = channels::Caller::Human(account(f));
        let (writer, principal) = f.person("member", Some("member")).await;
        create_dispatch_group(
            f,
            self.browser,
            "Interactive writer",
            machine,
            principal.unwrap(),
        )
        .await;
        let target = channel(f, Kind::Public, "Channel posting policy").await;
        channels
            .apply(
                f.scope,
                owner,
                target.id,
                channels::Command::SetMember {
                    participant: Participant::Agent(self.agent),
                    role: Role::Manager,
                },
            )
            .await
            .unwrap();
        let posted = send(
            f,
            &channels,
            channels::Caller::Human(HumanCaller { account_id: writer }),
            trigger_channel,
            "Writer asks the Agent",
            Some(self.agent),
        )
        .await;
        let (claim, generation, worker) = self.claim(posted.message_id.unwrap()).await;
        let post = |key: &str| {
            self.tool("call_write_tool", "channels.post_channel_message", json!({
            "channel_id":target.id,"expected_thread_epoch":target.thread_epoch,"body":"Managed post","idempotency_key":key
        }))
        };
        let existing = self
            .mcp
            .call_managed_tool(&claim, generation, worker.clone(), post("open-posting"))
            .await
            .result
            .unwrap()
            .structured_content
            .unwrap();
        let existing = Uuid::parse_str(existing["id"].as_str().unwrap()).unwrap();
        channels
            .apply(
                f.scope,
                owner,
                target.id,
                channels::Command::Settings {
                    expected_revision: target.revision,
                    fields: ChannelFields {
                        default_response_agent_id: None,
                        name: target.name.unwrap(),
                        topic: String::new(),
                        instructions: String::new(),
                        project_id: None,
                        posting_policy: PostingPolicy::ManagersOnly,
                        loop_guard_warning_override: None,
                        loop_guard_hard_stop_override: None,
                    },
                },
            )
            .await
            .unwrap();
        for action in [
            post("restricted-posting"),
            self.dm_edit(target.id, existing, 1),
        ] {
            let rejected = self
                .mcp
                .call_managed_tool(&claim, generation, worker.clone(), action)
                .await
                .result
                .unwrap_err();
            assert_eq!(rejected.message, "Resource not found");
        }
        channels
            .apply(
                f.scope,
                owner,
                target.id,
                channels::Command::SetMember {
                    participant: Participant::Human(writer),
                    role: Role::Manager,
                },
            )
            .await
            .unwrap();
        for action in [
            post("restricted-posting"),
            self.dm_edit(target.id, existing, 1),
        ] {
            let accepted = self
                .mcp
                .call_managed_tool(&claim, generation, worker.clone(), action)
                .await
                .result
                .unwrap();
            assert_ne!(accepted.is_error, Some(true));
        }
        claim
            .complete(generation, Uuid::new_v4(), CompletionOutcome::Succeeded)
            .await
            .unwrap();
    }

    async fn verify_private(&self, public: &Channel, private: &Channel, mention_target: Uuid) {
        let f = self.f;
        let channels = Channels::new(&f.auth);
        let owner = channels::Caller::Human(account(f));
        let other = channel(f, Kind::Private, "Other private discussion").await;
        for room in [private, &other] {
            channels
                .apply(
                    f.scope,
                    owner,
                    room.id,
                    channels::Command::SetMember {
                        participant: Participant::Agent(self.agent),
                        role: Role::Member,
                    },
                )
                .await
                .unwrap();
        }
        let message = send(
            f,
            &channels,
            owner,
            private,
            "Private input",
            Some(self.agent),
        )
        .await
        .message_id
        .unwrap();
        let claim = self.claim(message).await;
        self.verify_reads(
            &claim,
            &[(public.id, true), (private.id, true), (other.id, false)],
        )
        .await;
        let hidden = self
            .mention_message(
                (&claim.0, claim.1, &claim.2),
                private,
                "hidden-target",
                &[mention_target],
            )
            .await;
        assert_eq!(
            mention_reservations(f, hidden).await,
            Vec::<MentionReservation>::new()
        );
        claim
            .0
            .complete(claim.1, Uuid::new_v4(), CompletionOutcome::Succeeded)
            .await
            .unwrap();
    }

    async fn verify_directory_presence(&self, public: &Channel, private: &Channel, peer: Uuid) {
        let f = self.f;
        let owner = channels::Caller::Human(account(f));
        let channels = Channels::new(&f.auth);
        channels
            .apply(
                f.scope,
                owner,
                private.id,
                channels::Command::SetMember {
                    participant: Participant::Agent(peer),
                    role: Role::Member,
                },
            )
            .await
            .unwrap();
        let private_input = async |agent| {
            send(
                f,
                &channels,
                owner,
                private,
                "Private presence input",
                Some(agent),
            )
            .await
            .message_id
            .unwrap()
        };
        let (held, generation, _) = self.claim(private_input(peer).await).await;
        let public_input = send(
            f,
            &channels,
            owner,
            public,
            "Public presence input",
            Some(self.agent),
        )
        .await
        .message_id
        .unwrap();
        let human = human(f.owner);
        let board = f.board("Presence scope").await;
        let card = f.create(human, board, "Card presence").await;
        let posted = comment(f, human, on(&card), "Card presence input", Some(self.agent)).await;
        for (input, expected) in [
            (posted.id, AgentPresence::Online),
            (public_input, AgentPresence::Online),
            (private_input(self.agent).await, AgentPresence::Busy),
        ] {
            let (claim, generation, worker) = self.claim(input).await;
            let response = self
                .mcp
                .call_managed_tool(
                    &claim,
                    generation,
                    worker,
                    self.tool("call_read_tool", "directory.list_agents", json!({})),
                )
                .await
                .result
                .unwrap()
                .structured_content
                .unwrap();
            let peer_id = json!(peer);
            let row = response["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["agent_id"] == peer_id)
                .unwrap();
            assert_eq!(row["presence"], json!(expected));
            claim
                .complete(generation, Uuid::new_v4(), CompletionOutcome::Succeeded)
                .await
                .unwrap();
        }
        held.complete(generation, Uuid::new_v4(), CompletionOutcome::Succeeded)
            .await
            .unwrap();
    }

    #[expect(
        clippy::too_many_lines,
        reason = "One DM claim exercises room, history, file and reset boundaries"
    )]
    async fn verify_dm(&self, public: &Channel, private: &Channel, storage: &std::path::Path) {
        use owlspace_server::dispatch::ManagedHistory;
        let f = self.f;
        let channels = Channels::new(&f.auth);
        let owner = channels::Caller::Human(account(f));
        let (peer, principal) = f.person("member", Some("member")).await;
        sqlx::query("INSERT INTO group_principals (organization_id,workspace_id,group_id,principal_id)
            SELECT organization_id,workspace_id,id,$2 FROM groups WHERE workspace_id=$1 AND name='default'")
            .bind(f.scope.workspace_id).bind(principal.unwrap()).execute(&f.pool).await.unwrap();
        let other_dm = channels
            .open_dm(
                f.scope,
                channels::Caller::Human(HumanCaller { account_id: peer }),
                self.agent,
            )
            .await
            .unwrap()
            .channel
            .unwrap();
        let human_dm = Uuid::new_v4();
        sqlx::query("INSERT INTO channels (organization_id,workspace_id,id,kind,human_low_account_id,human_high_account_id)
            VALUES ($1,$2,$3,'human_dm',$4,$5)")
            .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(human_dm)
            .bind(f.owner.min(peer)).bind(f.owner.max(peer)).execute(&f.pool).await.unwrap();
        let old = channels
            .send_dm(f.scope, owner, self.agent, 1, message("Old epoch", None))
            .await
            .unwrap();
        let room = old.channel.unwrap().id;
        let old_file =
            test_message_attachment(f, storage, old.message_id.unwrap(), "old-epoch").await;
        let old_agent_reply = self.prepare_dm_edit(room, old.message_id.unwrap()).await;
        channels
            .apply(
                f.scope,
                owner,
                room,
                channels::Command::Reset {
                    expected_thread_epoch: 1,
                },
            )
            .await
            .unwrap();
        let previous = channels
            .send_dm(f.scope, owner, self.agent, 2, message("Already read", None))
            .await
            .unwrap()
            .message_id
            .unwrap();
        let (claim, generation, _) = self.claim(previous).await;
        claim
            .complete(generation, Uuid::new_v4(), CompletionOutcome::Succeeded)
            .await
            .unwrap();
        let current = channels
            .send_dm(f.scope, owner, self.agent, 2, message("New input", None))
            .await
            .unwrap()
            .message_id
            .unwrap();
        let current_file = test_message_attachment(f, storage, current, "current-epoch").await;
        let claim = self.claim(current).await;
        self.verify_reads(
            &claim,
            &[
                (public.id, true),
                (room, true),
                (private.id, false),
                (other_dm.id, false),
                (human_dm, false),
            ],
        )
        .await;
        let (handle, generation, worker) = &claim;
        assert!(self.dm_can_send(&claim, room).await);
        let stale_append = self
            .mcp
            .call_managed_tool(handle, *generation, worker.clone(), self.dm_append(room))
            .await
            .result
            .unwrap_err();
        assert_eq!(
            stale_append.message,
            "Conflict: refresh current state before retrying"
        );
        assert!(stale_append.data.is_none());
        for revision in [1, 2] {
            let error = self
                .mcp
                .call_managed_tool(
                    handle,
                    *generation,
                    worker.clone(),
                    self.dm_edit(room, old_agent_reply, revision),
                )
                .await
                .result
                .unwrap_err();
            assert_eq!(error.message, "Resource not found");
        }
        self.verify_promotions(&claim, current_file, old_file).await;
        self.verify_dm_write_ceiling(&claim, room).await;
        for (segment, include, exclude) in [
            (ManagedHistory::History, previous, current),
            (ManagedHistory::Increment, current, previous),
        ] {
            let page = handle
                .read_history(*generation, worker.as_ref(), segment, None, 50)
                .await
                .unwrap();
            assert_eq!(page.thread_epoch, 2);
            let ids: Vec<_> = page
                .messages
                .iter()
                .map(|entry| entry.reference().id)
                .collect();
            assert!(ids.contains(&include), "expected {include} in {ids:?}");
            assert!(!ids.contains(&exclude));
            assert!(!ids.contains(&old.message_id.unwrap()));
        }
        for (attachment, allowed) in [(current_file, true), (old_file, false)] {
            let result = self
                .mcp
                .call_managed_tool(
                    handle,
                    *generation,
                    worker.clone(),
                    self.tool(
                        "call_read_tool",
                        "files.get_attachment_download_url",
                        json!({"attachment_id":attachment}),
                    ),
                )
                .await
                .result;
            assert_eq!(
                result.is_ok_and(|value| value.is_error != Some(true)),
                allowed
            );
        }
        self.verify_epoch_race(&channels, owner, room, &claim).await;
    }

    fn dm_edit(
        &self,
        room: Uuid,
        message: Uuid,
        revision: i64,
    ) -> rmcp::model::CallToolRequestParams {
        self.tool("call_write_tool", "channels.edit_channel_message", json!({
            "channel_id":room,"message_id":message,"expected_revision":revision,"body":"Edited reply",
            "idempotency_key":format!("edit-{message}-{revision}")
        }))
    }

    fn dm_append(&self, room: Uuid) -> rmcp::model::CallToolRequestParams {
        self.tool("call_write_tool", "channels.post_channel_message", json!({
            "channel_id":room,"expected_thread_epoch":1,"body":"Agent reply","idempotency_key":"original-epoch-reply"
        }))
    }

    async fn prepare_dm_edit(&self, room: Uuid, input: Uuid) -> Uuid {
        let (claim, generation, worker) = self.claim(input).await;
        let post = async || {
            self.mcp
                .call_managed_tool(&claim, generation, worker.clone(), self.dm_append(room))
                .await
                .result
                .unwrap()
                .structured_content
                .unwrap()
        };
        let first = post().await;
        assert_eq!(post().await, first);
        let id = Uuid::parse_str(first["id"].as_str().unwrap()).unwrap();
        for _ in 0..2 {
            let edited = self
                .mcp
                .call_managed_tool(
                    &claim,
                    generation,
                    worker.clone(),
                    self.dm_edit(room, id, 1),
                )
                .await
                .result
                .unwrap();
            assert_eq!(edited.structured_content.unwrap()["revision"], 2);
        }
        claim
            .complete(generation, Uuid::new_v4(), CompletionOutcome::Succeeded)
            .await
            .unwrap();
        id
    }

    async fn dm_can_send(
        &self,
        (claim, generation, worker): &(ManagedClaim, Uuid, Arc<TestManagedWorker>),
        room: Uuid,
    ) -> bool {
        let result = self
            .mcp
            .call_managed_tool(
                claim,
                *generation,
                worker.clone(),
                self.tool("call_read_tool", "channels.list_channels", json!({})),
            )
            .await
            .result
            .unwrap();
        result.structured_content.unwrap()["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == room.to_string())
            .unwrap()["can_send"]
            .as_bool()
            .unwrap()
    }

    async fn verify_dm_write_ceiling(
        &self,
        claim: &(ManagedClaim, Uuid, Arc<TestManagedWorker>),
        room: Uuid,
    ) {
        let original: Vec<String> =
            sqlx::query_scalar("SELECT permissions FROM agents WHERE id=$1")
                .bind(self.agent)
                .fetch_one(&self.f.pool)
                .await
                .unwrap();
        sqlx::query("UPDATE agents SET permissions=array_remove(permissions,'write') WHERE id=$1")
            .bind(self.agent)
            .execute(&self.f.pool)
            .await
            .unwrap();
        assert!(!self.dm_can_send(claim, room).await);
        sqlx::query("UPDATE agents SET permissions=$2 WHERE id=$1")
            .bind(self.agent)
            .bind(original)
            .execute(&self.f.pool)
            .await
            .unwrap();
    }

    async fn verify_promotions(
        &self,
        (claim, generation, worker): &(ManagedClaim, Uuid, Arc<TestManagedWorker>),
        current: Uuid,
        historical: Uuid,
    ) {
        for (attachment, target, path, allowed) in [
            (current, "workspace", "managed/current.txt", true),
            (historical, "workspace", "managed/old.txt", false),
            (current, "personal", "managed/personal.txt", false),
        ] {
            let result = self.mcp.call_managed_tool(claim, *generation, worker.clone(), self.tool(
                "call_write_tool", "files.promote_attachment_to_space_file", json!({
                    "attachment_id":attachment,"target_scope":target,"path":path,"expected_revision":0,"operation_id":Uuid::new_v4()
                }))).await.result;
            if allowed {
                assert_ne!(result.unwrap().is_error, Some(true));
                let published: (Option<Uuid>, Option<Uuid>) = sqlx::query_as("SELECT v.created_by_account_id,v.created_by_principal_id FROM space_file_versions v JOIN space_paths p USING (organization_id,path_id) WHERE v.workspace_id=$1 AND p.canonical_path=$2")
                    .bind(self.f.scope.workspace_id).bind(path).fetch_one(&self.f.pool).await.unwrap();
                assert_eq!(published, (None, Some(self.agent)));
            } else {
                assert_eq!(result.unwrap_err().message, "Resource not found");
            }
        }
    }

    async fn verify_epoch_race(
        &self,
        channels: &Channels<'_>,
        owner: channels::Caller<'_>,
        room: Uuid,
        (claim, generation, worker): &(ManagedClaim, Uuid, Arc<TestManagedWorker>),
    ) {
        let f = self.f;
        // Hold the Channel row so the real reset starts first and waits while owning the Workspace lock.
        let mut blocker = f.pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM channels WHERE id=$1 FOR UPDATE")
            .bind(room)
            .execute(&mut *blocker)
            .await
            .unwrap();
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await
            .unwrap();
        let reset = channels.apply(
            f.scope,
            owner,
            room,
            channels::Command::Reset {
                expected_thread_epoch: 2,
            },
        );
        tokio::pin!(reset);
        let wait_for_reset = async {
            loop {
                let waiting: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid)))")
                    .bind(pid).fetch_one(&f.pool).await.unwrap();
                if waiting {
                    break;
                }
                tokio::task::yield_now().await;
            }
        };
        tokio::select! {
            result = &mut reset => panic!("reset must wait for the Channel row: {result:?}"),
            result = tokio::time::timeout(Duration::from_secs(5), wait_for_reset) => result.unwrap(),
        }
        let write = self.mcp.call_managed_tool(
            claim,
            *generation,
            worker.clone(),
            self.tool(
                "call_write_tool",
                "kanban.create_board",
                json!({"name":"Rejected after a concurrent DM reset"}),
            ),
        );
        let release = async {
            blocker.commit().await.unwrap();
        };
        let (result, reset, ()) = tokio::join!(write, reset, release);
        assert_eq!(reset.unwrap().channel.unwrap().thread_epoch, 3);
        assert!(result.result.is_err(), "old-epoch claim must not write");
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM boards WHERE name='Rejected after a concurrent DM reset')")
            .fetch_one(&f.pool).await.unwrap();
        assert!(!exists);
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "The automation claim supplies representative live and stale run-read coverage"
)]
async fn verify_managed_automation_skip(
    f: &Fixture,
    jobs: &owlspace_server::jobs::JobRunner,
    claims: &Mutex<Vec<ManagedClaim>>,
    mcp: &owlspace_server::mcp::AgentMcp,
    agent: Uuid,
) {
    use owlspace_server::{
        automation::{
            calendar::Timing,
            schedules::{ScheduleFields, Schedules},
            triggers::{EventTriggerFields, EventTriggers},
        },
        dispatch::BusinessSkipReason,
    };
    use rmcp::model::CallToolRequestParams;
    let board = f.board("Managed automation run history").await;
    let trigger = EventTriggers::new(&f.auth)
        .create(
            f.scope,
            human(f.owner),
            &EventTriggerFields {
                name: "Run on created cards".into(),
                board_id: Some(board),
                event_type: "card.created".into(),
                to_column_id: None,
                instructions: "Read new work".into(),
                target_agent_ids: vec![agent],
            },
            "managed-run-history",
        )
        .await
        .unwrap();
    f.create(human(f.owner), board, "Signed-off run history fixture")
        .await;
    // The trigger and schedule queues use the same non-blocking Workspace fence.
    // Populate trigger history before making the schedule runnable.
    jobs.run_due_jobs(None).await.unwrap();
    let schedule = Schedules::new(&f.auth)
        .create(
            f.scope,
            human(f.owner),
            &ScheduleFields {
                name: "Recurring managed test".into(),
                timing: Timing::Interval {
                    interval_seconds: 3600,
                },
                timezone: "UTC".into(),
                prompt: "Check work".into(),
                board_id: None,
                card_id: None,
                target_agent_ids: vec![agent],
                failure_limit: 2,
            },
            "managed-recurring",
        )
        .await
        .unwrap();
    sqlx::query(
        "UPDATE schedules SET interval_origin=clock_timestamp()-interval '3601 seconds',
        consecutive_failures=1,next_run_at=clock_timestamp()-interval '1 second' WHERE id=$1",
    )
    .bind(schedule.id)
    .execute(&f.pool)
    .await
    .unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let (run, id): (Uuid, Uuid) = sqlx::query_as("SELECT r.id,d.id FROM schedule_runs r
        JOIN deliveries d ON (d.organization_id,d.workspace_id,d.schedule_run_id)=(r.organization_id,r.workspace_id,r.id)
        WHERE r.schedule_id=$1").bind(schedule.id).fetch_one(&f.pool).await.unwrap();
    let handle = claims
        .lock()
        .unwrap()
        .iter()
        .find(|claim| claim.attempt().delivery_id == id)
        .cloned()
        .unwrap();
    sqlx::query("INSERT INTO test_managed_worker VALUES ($1,true)")
        .bind(id)
        .execute(&f.pool)
        .await
        .unwrap();
    let worker = Arc::new(TestManagedWorker {
        token: 1,
        reject_after: None,
        checks: AtomicU8::new(0),
    });
    let Claim::Held { lease, input } = handle.claim_fenced(worker.as_ref()).await.unwrap() else {
        panic!("managed schedule claim")
    };
    let worker = adopt_managed_input(f, &handle, lease.claim_generation, &worker, &input).await;
    let trigger_run: Uuid = sqlx::query_scalar("SELECT id FROM trigger_runs WHERE trigger_id=$1")
        .bind(trigger.id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let read_tools = [
        ("automation.list_schedules", json!({}), schedule.id),
        ("automation.list_event_triggers", json!({}), trigger.id),
        (
            "automation.list_schedule_runs",
            json!({"schedule_id":schedule.id}),
            run,
        ),
        ("automation.get_schedule_run", json!({"run_id":run}), run),
        (
            "automation.list_trigger_runs",
            json!({"trigger_id":trigger.id}),
            trigger_run,
        ),
        (
            "automation.get_trigger_run",
            json!({"run_id":trigger_run}),
            trigger_run,
        ),
        ("directory.list_members", json!({}), f.owner),
        (
            "directory.list_agents",
            json!({"query":"Scheduled Agent"}),
            agent,
        ),
    ];
    let read = |tool: &str, arguments: &Value, workspace: Uuid| {
        CallToolRequestParams::new("call_read_tool").with_arguments(
            json!({
                "tool":tool,"workspace_id":workspace,"arguments":arguments,
            })
            .as_object()
            .unwrap()
            .clone(),
        )
    };
    for (tool, arguments, expected) in &read_tools {
        let answer = mcp
            .call_managed_tool(
                &handle,
                lease.claim_generation,
                worker.clone(),
                read(tool, arguments, f.scope.workspace_id),
            )
            .await
            .result
            .unwrap();
        let data = answer.structured_content.unwrap().to_string();
        assert!(data.contains(&expected.to_string()), "{tool}: {data}");
        let denied = mcp
            .call_managed_tool(
                &handle,
                lease.claim_generation,
                worker.clone(),
                read(tool, arguments, Uuid::new_v4()),
            )
            .await
            .result
            .unwrap_err();
        assert_eq!(denied.message, "Resource not found", "{tool}");
    }
    assert!(mcp.call_managed_tool(&handle, lease.claim_generation, worker.clone(),
        CallToolRequestParams::new("call_write_tool").with_arguments(json!({
            "tool":"kanban.create_board","workspace_id":f.scope.workspace_id,"arguments":{"name":"No write grant"},
        }).as_object().unwrap().clone())).await.result.is_err());
    let done = handle
        .complete(
            lease.claim_generation,
            Uuid::new_v4(),
            CompletionOutcome::BusinessSkip(BusinessSkipReason::InsufficientCapacity),
        )
        .await
        .unwrap();
    assert_eq!(
        done.outcome,
        CompletionOutcome::BusinessSkip(BusinessSkipReason::InsufficientCapacity)
    );
    assert!(done.gate_id.is_none());
    for (tool, arguments, _) in &read_tools {
        assert!(
            mcp.call_managed_tool(
                &handle,
                lease.claim_generation,
                worker.clone(),
                read(tool, arguments, f.scope.workspace_id)
            )
            .await
            .result
            .is_err()
        );
    }
    let result: (String, i32, bool, String, String) = sqlx::query_as(
        "SELECT s.state,s.consecutive_failures,s.next_run_at IS NOT NULL,r.state,r.reason
           FROM schedules s JOIN schedule_runs r ON (r.organization_id,r.workspace_id,r.schedule_id)=(s.organization_id,s.workspace_id,s.id)
          WHERE s.id=$1 AND r.id=$2",
    ).bind(schedule.id).bind(run).fetch_one(&f.pool).await.unwrap();
    assert_eq!(
        result,
        (
            "active".into(),
            1,
            true,
            "superseded".into(),
            "business_skip_insufficient_capacity".into()
        )
    );
}

async fn verify_business_skip_json(
    f: &Fixture,
    browser: &Browser,
    jobs: &owlspace_server::jobs::JobRunner,
    claims: &Mutex<Vec<ManagedClaim>>,
    agent: Uuid,
) {
    use crate::common::auth::{BROWSER, call, expect};
    use owlspace_server::dispatch::BusinessSkipReason;
    let channels = Channels::new(&f.auth);
    let public = channel(f, Kind::Public, "Business skip projections").await;
    let path = format!(
        "{BROWSER}/organizations/{}/workspaces/{}/channels/{}",
        f.scope.organization_id, f.scope.workspace_id, public.id
    );
    for (reason, code) in [
        (BusinessSkipReason::Disabled, "business_skip_disabled"),
        (
            BusinessSkipReason::InsufficientCapacity,
            "business_skip_insufficient_capacity",
        ),
        (
            BusinessSkipReason::CapacityContended,
            "business_skip_capacity_contended",
        ),
    ] {
        let message = send(
            f,
            &channels,
            channels::Caller::Human(account(f)),
            &public,
            code,
            Some(agent),
        )
        .await
        .message_id
        .unwrap();
        let id = channel_delivery(f, message).await;
        jobs.run_due_jobs(None).await.unwrap();
        let claim = claims
            .lock()
            .unwrap()
            .iter()
            .find(|item| item.attempt().delivery_id == id)
            .cloned()
            .unwrap();
        claim.business_skip(Uuid::new_v4(), reason).await.unwrap();
        let snapshot = expect(
            call(&f.app, Method::GET, &path, Value::Null, Some(browser)).await,
            StatusCode::OK,
        )
        .await;
        let activity = &snapshot["agent_activities"][0];
        assert_eq!(activity["delivery_id"], id.to_string());
        assert_eq!(activity["reason"], code);
        assert_eq!(activity["retryable"], false);
        let messages = expect(
            call(
                &f.app,
                Method::GET,
                &format!("{path}/messages"),
                Value::Null,
                Some(browser),
            )
            .await,
            StatusCode::OK,
        )
        .await;
        let row = messages["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == message.to_string())
            .unwrap();
        assert_eq!(
            row["mention_deliveries"][0],
            json!({"agent_id":agent,"status":"failed","reason":code})
        );
    }
}

async fn verify_managed_dm_skips(
    f: &Fixture,
    jobs: &owlspace_server::jobs::JobRunner,
    claims: &Mutex<Vec<ManagedClaim>>,
    agent: Uuid,
) {
    use owlspace_server::dispatch::BusinessSkipReason;
    let channels = Channels::new(&f.auth);
    let human = channels::Caller::Human(account(f));
    for stale in [false, true] {
        let sent = channels
            .send_dm(f.scope, human, agent, 1, message("Managed DM", None))
            .await
            .unwrap();
        let id = channel_delivery(f, sent.message_id.unwrap()).await;
        jobs.run_due_jobs(None).await.unwrap();
        let handle = claims
            .lock()
            .unwrap()
            .iter()
            .find(|claim| claim.attempt().delivery_id == id)
            .cloned()
            .unwrap();
        if stale {
            sqlx::query(
                "UPDATE deliveries SET claim_by=clock_timestamp()-interval '1 second' WHERE id=$1",
            )
            .bind(id)
            .execute(&f.pool)
            .await
            .unwrap();
        }
        let operation = Uuid::new_v4();
        for _ in 0..2 {
            let result = handle
                .business_skip(operation, BusinessSkipReason::Disabled)
                .await;
            if stale {
                assert!(matches!(result, Err(DeliveryError::Stale)));
            } else {
                assert_eq!(
                    result.unwrap().outcome,
                    CompletionOutcome::BusinessSkip(BusinessSkipReason::Disabled)
                );
            }
        }
        let notices: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT recipient_account_id, reason FROM notifications WHERE source_id=$1 AND category='system'",
        ).bind(id).fetch_all(&f.pool).await.unwrap();
        let reason = if stale {
            "claim_deadline_expired"
        } else {
            "business_skip_disabled"
        };
        assert_eq!(notices, vec![(f.owner, reason.into())]);
        let terminal: (String, String) =
            sqlx::query_as("SELECT state, reason FROM deliveries WHERE id=$1")
                .bind(id)
                .fetch_one(&f.pool)
                .await
                .unwrap();
        assert_eq!(terminal, ("failed".into(), reason.into()));
    }
}

async fn test_managed_space_file(f: &Fixture, root: &std::path::Path) -> (Uuid, Uuid) {
    use sha2::{Digest, Sha256};
    let (path, version) = (Uuid::new_v4(), Uuid::new_v4());
    let key = version.to_string();
    let content = b"workspace fixture";
    tokio::fs::write(root.join(&key), content).await.unwrap();
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query(
        "INSERT INTO space_paths (organization_id,workspace_id,path_id,canonical_path)
        VALUES ($1,$2,$3,'workspace.txt')",
    )
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .bind(path)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO space_file_versions (organization_id,workspace_id,path_id,version_id,storage_key,size_bytes,sha256,content_type,created_by_account_id)
        VALUES ($1,$2,$3,$4,$5,$6,$7,'text/plain',$8)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(path).bind(version).bind(key)
        .bind(i64::try_from(content.len()).unwrap()).bind(hex::encode(Sha256::digest(content))).bind(f.owner)
        .execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE space_paths SET current_version_id=$2 WHERE path_id=$1")
        .bind(path)
        .bind(version)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    (path, version)
}

async fn test_message_attachment(
    f: &Fixture,
    root: &std::path::Path,
    message: Uuid,
    name: &str,
) -> Uuid {
    use sha2::{Digest, Sha256};
    let id = Uuid::new_v4();
    let key = id.to_string();
    tokio::fs::write(root.join(&key), name.as_bytes())
        .await
        .unwrap();
    sqlx::query("INSERT INTO attachments (organization_id, workspace_id, id, message_id, storage_key, size_bytes,
        sha256, content_type, filename) VALUES ($1,$2,$3,$4,$5,$6,$7,'text/plain',$8)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(id).bind(message)
        .bind(key).bind(i64::try_from(name.len()).unwrap()).bind(hex::encode(Sha256::digest(name.as_bytes()))).bind(name)
        .execute(&f.pool).await.unwrap();
    id
}

async fn register_managed_automation_peer(
    f: &Fixture,
    browser: &Browser,
    initiating_agent: Uuid,
) -> (Uuid, Uuid, Uuid) {
    use owlspace_server::authority::GroupChange;
    use owlspace_types::fleet::{AgentPermission, AgentRegistrationRequest};
    let (machine, agent) = (Uuid::new_v4(), Uuid::new_v4());
    let scope = f.scope;
    let mut tx = f.auth.begin().await.unwrap();
    let machine_effects = f
        .auth
        .register_workspace_machine(
            &mut tx,
            account(f),
            scope,
            machine,
            Uuid::new_v4(),
            "Scheduled machine",
        )
        .await
        .unwrap();
    let agent_effects = f
        .auth
        .register_workspace_agent(
            &mut tx,
            account(f),
            &owlspace_server::auth::ManagedAgentRegistration {
                scope,
                machine_id: machine,
                agent: AgentRegistrationRequest {
                    agent_id: agent,
                    name: "Scheduled Agent".into(),
                    permissions: vec![AgentPermission::Read],
                },
                delivery_purposes: vec![DeliveryPurpose::Automation],
            },
        )
        .await
        .unwrap();
    // The invoking Agent can target this Machine; the human who initiated its claim cannot.
    sqlx::query(
        "DELETE FROM group_machines WHERE (organization_id,workspace_id,machine_id)=($1,$2,$3)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(machine)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    machine_effects.publish(&f.auth).await;
    agent_effects.publish(&f.auth).await;
    let mut tx = f.auth.begin().await.unwrap();
    let group = f
        .auth
        .authority()
        .change_group(
            &mut tx,
            account(f),
            scope,
            GroupChange::Create("Agent only"),
        )
        .await
        .unwrap();
    sqlx::query("INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id) VALUES ($1,$2,$3,$4)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(group).bind(machine).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    set_managed_group_member(f, browser, group, initiating_agent, true).await;
    (machine, agent, group)
}

async fn register_managed_mention_peer(f: &Fixture, machine: Uuid) -> Uuid {
    use owlspace_types::fleet::{AgentPermission, AgentRegistrationRequest};
    let id = Uuid::new_v4();
    let mut tx = f.auth.begin().await.unwrap();
    let effects = f
        .auth
        .register_workspace_agent(
            &mut tx,
            account(f),
            &owlspace_server::auth::ManagedAgentRegistration {
                scope: f.scope,
                machine_id: machine,
                agent: AgentRegistrationRequest {
                    agent_id: id,
                    name: "Mention peer".into(),
                    permissions: vec![AgentPermission::Read, AgentPermission::Write],
                },
                delivery_purposes: vec![DeliveryPurpose::Attention],
            },
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    effects.publish(&f.auth).await;
    id
}

type MentionReservation = (Uuid, Uuid, Option<Uuid>, Option<Uuid>);

async fn mention_reservations(f: &Fixture, source: Uuid) -> Vec<MentionReservation> {
    sqlx::query_as("SELECT target_agent_id,actor_principal_id,authorizer_account_id,authorizer_principal_id FROM deliveries WHERE source_id=$1 AND input_kind='explicit_mention'")
        .bind(source).fetch_all(&f.pool).await.unwrap()
}

async fn set_managed_group_member(
    f: &Fixture,
    browser: &Browser,
    group: Uuid,
    principal: Uuid,
    present: bool,
) {
    use crate::common::auth::{BROWSER, call, expect};
    let path = format!(
        "{BROWSER}/organizations/{}/workspaces/{}/groups/{group}/principals/{principal}",
        f.scope.organization_id, f.scope.workspace_id
    );
    let method = if present { Method::PUT } else { Method::DELETE };
    expect(
        call(&f.app, method, &path, Value::Null, Some(browser)).await,
        StatusCode::NO_CONTENT,
    )
    .await;
}

async fn managed_root_principal(f: &Fixture) -> Uuid {
    let scope = f.scope;
    sqlx::query_scalar(
        "SELECT p.id FROM members m JOIN principals p ON (p.organization_id,p.workspace_id,p.member_id)=(m.organization_id,m.workspace_id,m.id) WHERE (m.organization_id,m.workspace_id,m.account_id)=($1,$2,$3)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(f.owner)
    .fetch_one(&f.pool)
    .await
    .unwrap()
}

async fn create_root_dispatch_group(f: &Fixture, browser: &Browser, machine: Uuid) -> Uuid {
    create_dispatch_group(
        f,
        browser,
        "Human root only",
        machine,
        managed_root_principal(f).await,
    )
    .await
}

async fn create_dispatch_group(
    f: &Fixture,
    browser: &Browser,
    name: &str,
    machine: Uuid,
    principal: Uuid,
) -> Uuid {
    use crate::common::auth::{BROWSER, call, expect};
    use owlspace_server::authority::GroupChange;
    let scope = f.scope;
    let mut tx = f.auth.begin().await.unwrap();
    let group = f
        .auth
        .authority()
        .change_group(&mut tx, account(f), scope, GroupChange::Create(name))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    set_managed_group_member(f, browser, group, principal, true).await;
    let path = format!(
        "{BROWSER}/organizations/{}/workspaces/{}/groups/{group}/machines/{machine}",
        scope.organization_id, scope.workspace_id
    );
    expect(
        call(&f.app, Method::PUT, &path, Value::Null, Some(browser)).await,
        StatusCode::NO_CONTENT,
    )
    .await;
    group
}

#[tokio::test]
async fn restored_card_comment_mention_cannot_claim_the_previous_offer() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let gateway = Gateway::start().await;
    let target = agent(&f, DeliveryPurpose::Attention).await;
    open_carrier(&f, target.agent_id, &gateway, false).await;
    let jobs = core(url, std::convert::identity).await.jobs.unwrap();
    let board = f.board("Comment mention epochs").await;
    let card = f.create(human(f.owner), board, "Source Card").await;
    let caller = human(f.owner);
    let first = comment(
        &f,
        caller,
        on(&card),
        "First mention",
        Some(target.agent_id),
    )
    .await;
    let delivery = |revision| {
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM deliveries WHERE source_kind='card_comment' AND source_id=$1 AND source_revision=$2")
            .bind(first.id).bind(revision).fetch_one(&f.pool)
    };
    let old = delivery(first.revision).await.unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let old_offer = from_offer(&f, old).await;
    let edit = |revision| CommentTarget::Edit {
        card_id: card.id,
        comment: rev(first.id, revision),
    };
    let retained = comment(
        &f,
        caller,
        edit(first.revision),
        "Edit with same mention",
        Some(target.agent_id),
    )
    .await;
    assert!(matches!(
        jobs.dispatch()
            .reconcile(&target.credential, old_offer.attempt)
            .await
            .unwrap(),
        Reconciliation::Claimable
    ));
    let removed = comment(&f, caller, edit(retained.revision), "Remove mention", None).await;
    let restored = comment(
        &f,
        caller,
        edit(removed.revision),
        "Restore mention",
        Some(target.agent_id),
    )
    .await;
    let current = delivery(restored.revision).await.unwrap();
    assert_ne!(old, current);
    assert!(matches!(
        jobs.dispatch()
            .claim(&target.credential, old_offer.attempt, None)
            .await,
        Err(DeliveryError::Stale)
    ));
    assert_eq!(row(&f, old).await.0, "superseded");
    jobs.run_due_jobs(None).await.unwrap();
    let offer = from_offer(&f, current).await;
    assert!(matches!(
        jobs.dispatch()
            .claim(&target.credential, offer.attempt, None)
            .await
            .unwrap(),
        Claim::Held { .. }
    ));
}
