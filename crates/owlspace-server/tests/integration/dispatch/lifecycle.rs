use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU8, AtomicU16, Ordering},
};

use axum::{Json, Router, http::StatusCode, routing::post};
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
use crate::common::auth::secret;

pub(super) async fn core(
    url: String,
    builder: impl FnOnce(ServerBuilder) -> ServerBuilder,
) -> BuiltServer {
    builder(ServerBuilder::single_organization(ServerConfig {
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
        let url = format!("http://{}", listener.local_addr().unwrap());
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
    sqlx::query("INSERT INTO workspace_projects (organization_id,workspace_id,id,name) VALUES ($1,$2,$3,'Destination project')").bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(other_project).execute(&f.pool).await.unwrap();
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
    sqlx::query("SELECT id FROM workspaces WHERE (organization_id,id)=($1,$2) FOR UPDATE NOWAIT")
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
        "INSERT INTO workspace_projects(organization_id,workspace_id,id,name) VALUES($1,$2,$3,'new-project')",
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
