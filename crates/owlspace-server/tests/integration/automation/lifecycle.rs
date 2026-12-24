use std::sync::{Arc, Mutex};

use axum::http::StatusCode as S;
use owlspace_server::{
    ServerBuilder, ServerConfig,
    authority::WorkspaceScope,
    dispatch::{
        Availability, Claim, CompletionOutcome, DeliveryInput, DeliveryTransport, ExecutionTarget,
        ExecutorFuture, ManagedAgentExecutor, ManagedClaim, Offer,
    },
};
use owlspace_types::dispatch::AutomationInput;

use super::{
    firing::{comment, due, match_trigger},
    *,
};
use crate::{
    channels::http::{Credential, MACHINE, json_request, uid},
    common::auth::secret,
    dispatch::{
        gateway_http::{GatewayPair, frame, ready, register, send_frame},
        http::{DeliveryHttp, enroll, owner, root},
    },
    fleet::gateway::ClientSocket,
    kanban::rev,
};

async fn offer(socket: &mut ClientSocket) -> Value {
    let mut value = frame(socket).await;
    while value["type"] == "bindings_changed" {
        value = frame(socket).await;
    }
    assert_eq!(value["type"], "wakeup");
    assert_eq!(value["purpose"], "automation");
    value
}

#[tokio::test]
async fn unanchored_schedule_wakeup_carries_its_run_id() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let browser = owner(&f).await;
    let (machine, token) = enroll(&f, &browser).await;
    let (agent, _, _) = register(&f, &browser, machine).await;
    let gateway = GatewayPair::start(url).await;
    let (mut socket, _) = gateway.machine(&f, &token).await;
    Schedules::new(&f.auth)
        .create(
            f.scope,
            human(f.owner),
            &ScheduleFields {
                timing: Timing::Once {
                    once_at: OffsetDateTime::now_utc() - Duration::seconds(1),
                },
                ..definition([agent])
            },
            "unanchored once",
        )
        .await
        .unwrap();
    gateway.jobs.run_due_jobs(None).await.unwrap();
    let wake = offer(&mut socket).await;
    let run: Uuid = sqlx::query_scalar("SELECT schedule_run_id FROM deliveries WHERE id=$1")
        .bind(uid(&wake["delivery_id"]))
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(wake["automation_run_id"], json!(run));
    assert!(wake.get("card_id").is_none());
    assert!(wake.get("board_id").is_none());
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "verify one pinned run from Gateway offer through HTTP and Inbox"
)]
async fn gateway_automation_once_survives_refusal_and_supports_http_recovery_and_notify() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let browser = owner(&f).await;
    let (machine, token) = enroll(&f, &browser).await;
    let (agent, credential, binding) = register(&f, &browser, machine).await;
    let (fallback, fallback_token) = enroll(&f, &browser).await;
    let (fallback_agent, _, _) = register(&f, &browser, fallback).await;
    let gateway = GatewayPair::start(url).await;
    let (mut socket, epoch) = gateway.machine(&f, &token).await;
    let (_unused, _) = gateway.machine(&f, &fallback_token).await;
    let board = f.board("Automation execution").await;
    let card = f
        .create(human(f.owner), board, "Context for automation")
        .await;
    let schedules = Schedules::new(&f.auth);
    let schedule = schedules
        .create(
            f.scope,
            human(f.owner),
            &ScheduleFields {
                card_id: Some(card.id),
                timing: Timing::Once {
                    once_at: OffsetDateTime::now_utc() - Duration::seconds(1),
                },
                ..definition([agent, fallback_agent])
            },
            "once gateway",
        )
        .await
        .unwrap();
    gateway.jobs.run_due_jobs(None).await.unwrap();
    let first = offer(&mut socket).await;
    let delivery = uid(&first["delivery_id"]);
    assert_eq!(first["target_agent_id"], json!(agent));
    assert_eq!(first["card_id"], json!(card.id));
    send_frame(
        &mut socket,
        json!({"type":"not_accepted","reason":"capacity","delivery_id":delivery,
        "attempt_generation":first["attempt_generation"]}),
    )
    .await;
    ready(&f,"SELECT EXISTS(SELECT 1 FROM deliveries WHERE id=$1 AND state='pending' AND reason='capacity')",delivery).await;
    sqlx::query("UPDATE deliveries SET retry_at=clock_timestamp() WHERE id=$1")
        .bind(delivery)
        .execute(&f.pool)
        .await
        .unwrap();
    gateway.jobs.run_due_jobs(None).await.unwrap();
    let again = offer(&mut socket).await;
    assert_eq!(again["delivery_id"], json!(delivery));
    assert_eq!(again["target_agent_id"], json!(agent));
    assert_ne!(again["attempt_generation"], first["attempt_generation"]);
    assert_eq!(
        schedules
            .get(f.scope, human(f.owner), schedule.id)
            .await
            .unwrap()
            .state,
        State::Completed
    );
    let api = DeliveryHttp::new(
        &f,
        &gateway.app,
        &credential,
        delivery,
        again["attempt_generation"].as_i64().unwrap(),
        epoch,
    );
    let destination = f.board("Current schedule Board").await;
    f.move_to(&card, f.location(destination, Category::Backlog).await)
        .await;
    sqlx::query("UPDATE boards SET archived_at=clock_timestamp() WHERE id=$1")
        .bind(board)
        .execute(&f.pool)
        .await
        .unwrap();
    let claim = api.claim(binding, S::OK).await;
    assert!(claim["run_fence"].is_null());
    assert_eq!(claim["input"]["kind"], "automation");
    assert_eq!(claim["input"]["prompt"], "private schedule prompt");
    assert_eq!(claim["input"]["schedule_id"], json!(schedule.id));
    assert_eq!(claim["input"]["anchor"]["card_id"], json!(card.id));
    let run = uid(&claim["input"]["schedule_run_id"]);
    assert_eq!(first["automation_run_id"], json!(run));
    assert_eq!(again["automation_run_id"], json!(run));
    assert_eq!(claim["input"]["anchor"]["board_id"], json!(destination));
    let base = root(&f, BROWSER);
    let read = Credential::Browser(&browser);
    let details = expect(
        json_request(
            &gateway.app,
            read,
            Method::GET,
            &format!("{base}/schedule-runs/{run}"),
            Value::Null,
            None,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(details["board_id"], json!(board));
    let history = expect(
        json_request(
            &gateway.app,
            read,
            Method::GET,
            &format!("{base}/schedules/{}/runs?limit=1", schedule.id),
            Value::Null,
            None,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(history["runs"][0]["id"], json!(run));
    assert_eq!(api.input(&claim, None, S::OK).await, claim["input"]);
    api.post("renew", api.fence(&claim), S::OK).await;
    api.post("report", api.fence(&claim), S::NO_CONTENT).await;
    let person = Credential::Bearer(&credential);
    let notify = format!("{}/notify", root(&f, MACHINE));
    let run_request = json!({"schedule_run_id":run,"summary":"Triage needs a human","needs_attention":true,"fence":api.fence(&claim)});
    let mut wrong = run_request.clone();
    wrong["fence"]["claim_generation"] = json!(Uuid::new_v4());
    expect(
        json_request(
            &gateway.app,
            person,
            Method::POST,
            &notify,
            wrong,
            Some("wrong"),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    for bad in [
        json!({"summary":"anchor missing"}),
        json!({"card_id":card.id,"summary":"legacy disallows flag","needs_attention":false}),
        json!({"schedule_run_id":run,"trigger_run_id":run,"summary":"two anchors","fence":api.fence(&claim)}),
    ] {
        expect(
            json_request(
                &gateway.app,
                person,
                Method::POST,
                &notify,
                bad,
                Some("invalid"),
            )
            .await,
            S::BAD_REQUEST,
        )
        .await;
    }
    let sent = expect(
        json_request(
            &gateway.app,
            person,
            Method::POST,
            &notify,
            run_request.clone(),
            Some("notify run"),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(
        expect(
            json_request(
                &gateway.app,
                person,
                Method::POST,
                &notify,
                run_request.clone(),
                Some("notify run")
            )
            .await,
            S::OK
        )
        .await,
        sent
    );
    for index in 0..19 {
        let key = format!("legacy-{index}");
        expect(
            json_request(
                &gateway.app,
                person,
                Method::POST,
                &notify,
                json!({"card_id":card.id,"summary":"Card message"}),
                Some(&key),
            )
            .await,
            S::OK,
        )
        .await;
    }
    expect(
        json_request(
            &gateway.app,
            person,
            Method::POST,
            &notify,
            run_request,
            Some("over budget"),
        )
        .await,
        S::TOO_MANY_REQUESTS,
    )
    .await;
    let inbox = format!("{}/inbox", root(&f, BROWSER));
    let reader = Credential::Browser(&browser);
    let group = expect(
        json_request(&gateway.app, reader, Method::GET, &inbox, Value::Null, None).await,
        S::OK,
    )
    .await;
    assert!(group["unread_group_count"].as_u64().unwrap() >= 1);
    assert!(
        group["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["anchor_kind"] == "schedule_run" && g["anchor_id"] == json!(run))
    );
    let path = format!("{inbox}/notices?anchor_kind=schedule_run&anchor_id={run}");
    let notice = expect(
        json_request(&gateway.app, reader, Method::GET, &path, Value::Null, None).await,
        S::OK,
    )
    .await;
    let item = &notice["notices"][0];
    assert_eq!(item["category"], "needs_action");
    let notice_id = uid(&item["id"]);
    for action in ["read", "done", "reopen"] {
        expect(
            json_request(
                &gateway.app,
                reader,
                Method::POST,
                &format!("{inbox}/{action}"),
                json!({"notification_ids":[notice_id]}),
                None,
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
        let archived: bool =
            sqlx::query_scalar("SELECT archived_at IS NOT NULL FROM notifications WHERE id=$1")
                .bind(notice_id)
                .fetch_one(&f.pool)
                .await
                .unwrap();
        assert_eq!(archived, action == "done");
    }
    let mut completion = api.fence(&claim);
    completion["terminal_operation_id"] = json!(Uuid::new_v4());
    completion["outcome"] = json!("succeeded");
    api.post("complete", completion, S::OK).await;
    assert_eq!(
        schedules
            .get_run(f.scope, human(f.owner), schedule.id, run)
            .await
            .unwrap()
            .state,
        "succeeded"
    );
}

#[derive(Clone, Default)]
struct Managed(Arc<Mutex<Vec<(Offer, ManagedClaim)>>>);

impl ManagedAgentExecutor for Managed {
    fn handles_machine(&self, _: WorkspaceScope, _: Uuid) -> bool {
        true
    }
    fn check_availability(&self, _: ExecutionTarget) -> ExecutorFuture<'_, Availability> {
        Box::pin(async { Availability::Available })
    }
    fn deliver(&self, offer: Offer, claim: ManagedClaim) -> ExecutorFuture<'_, DeliveryTransport> {
        self.0.lock().unwrap().push((offer, claim));
        Box::pin(async { DeliveryTransport::Delivered })
    }
}

async fn managed_jobs(url: String, executor: &Managed) -> owlspace_server::jobs::JobRunner {
    ServerBuilder::single_organization(ServerConfig {
        database_url: Some(secret(url)),
        ..ServerConfig::default()
    })
    .with_managed_agent_executor(executor.clone())
    .build_server()
    .await
    .unwrap()
    .jobs
    .unwrap()
}

fn managed_offer(executor: &Managed) -> (Offer, ManagedClaim) {
    executor.0.lock().unwrap().pop().expect("managed offer")
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "follow a pinned event through managed recovery and retention"
)]
async fn trigger_claim_redacts_deleted_comment_and_pins_contiguous_replay_until_settlement() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let flow = target(&f).await;
    let executor = Managed::default();
    let jobs = managed_jobs(url, &executor).await;
    let actor = human(f.owner);
    let board = f.board("Source board").await;
    let next_board = f.board("Destination board").await;
    let card = f.create(actor, board, "Card context").await;
    let trigger = match_trigger(&f, "card.commented", [flow.agent_id]).await;
    let posted = comment(&f, actor, &card, None, "private deleted comment body").await;
    let (run, pin): (Uuid,i64) = sqlx::query_as("SELECT r.id,e.seq FROM trigger_runs r JOIN workspace_events e
        ON (r.organization_id,r.workspace_id,r.live_event_id)=(e.organization_id,e.workspace_id,e.event_id) WHERE r.trigger_id=$1")
        .bind(trigger.id).fetch_one(&f.pool).await.unwrap();
    f.kanban()
        .soft_delete_comment(f.scope, actor, card.id, rev(posted.id, posted.revision))
        .await
        .unwrap();
    let moved = f
        .move_to(&card, f.location(next_board, Category::Backlog).await)
        .await;
    assert_eq!(moved.board_id, next_board);
    sqlx::query("UPDATE boards SET archived_at=clock_timestamp() WHERE id=$1")
        .bind(board)
        .execute(&f.pool)
        .await
        .unwrap();
    let history = EventTriggers::new(&f.auth)
        .list_runs(f.scope, actor, trigger.id, &RunHistoryQuery::default())
        .await
        .unwrap();
    assert_eq!(history.runs[0].id, run);
    assert_eq!(history.runs[0].board_id, Some(board));
    jobs.run_due_jobs(None).await.unwrap();
    let (offer, capability) = managed_offer(&executor);
    assert_eq!(offer.card_id, Some(card.id));
    let viewer = owner(&f).await;
    let read = Credential::Browser(&viewer);
    let base = root(&f, BROWSER);
    let details = expect(
        json_request(
            &f.app,
            read,
            Method::GET,
            &format!("{base}/trigger-runs/{run}"),
            Value::Null,
            None,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(details["id"], json!(run));
    let hidden = Uuid::new_v4();
    sqlx::query("UPDATE trigger_runs SET source_event_payload=source_event_payload || jsonb_build_object('prerequisite_id',$2::uuid,'body','hidden') WHERE id=$1")
        .bind(run).bind(hidden).execute(&f.pool).await.unwrap();
    sqlx::query("UPDATE workspace_events SET expires_at=occurred_at+interval '1 microsecond' WHERE workspace_id=$1")
        .bind(f.scope.workspace_id).execute(&f.pool).await.unwrap();
    jobs.run_maintenance(None).await.unwrap();
    let (watermark, last): (i64, i64) = sqlx::query_as(
        "SELECT pruned_before_seq,last_seq FROM workspace_event_heads WHERE workspace_id=$1",
    )
    .bind(f.scope.workspace_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(watermark, pin - 1);
    assert!(last > pin);
    let seqs: Vec<i64> =
        sqlx::query_scalar("SELECT seq FROM workspace_events WHERE workspace_id=$1 ORDER BY seq")
            .bind(f.scope.workspace_id)
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert_eq!(seqs, (pin..=last).collect::<Vec<_>>());

    let Claim::Held {
        lease,
        input: DeliveryInput::Automation(initial),
    } = capability.claim().await.unwrap()
    else {
        panic!("automation claim expected")
    };
    assert!(lease.run_fence.is_none());
    let DeliveryInput::Automation(recovered) = capability
        .read_delivery_input(lease.claim_generation, None, 24)
        .await
        .unwrap()
    else {
        panic!("automation recovery expected")
    };
    assert_eq!(
        serde_json::to_value(&initial).unwrap(),
        serde_json::to_value(recovered).unwrap()
    );
    let AutomationInput::Trigger(input) = *initial else {
        panic!("trigger input expected")
    };
    let payload = input.source_event.payload;
    for redacted in ["body", "comment_body", "prerequisite_id"] {
        assert!(payload.get(redacted).is_none());
    }
    assert_eq!(input.source_event.anchor.unwrap().board_id, next_board);
    let notified = capability
        .notify(
            lease.claim_generation,
            "Managed update",
            Some("Triage"),
            true,
            "notify",
        )
        .await
        .unwrap();
    assert_eq!(
        capability
            .notify(
                lease.claim_generation,
                "Managed update",
                Some("Triage"),
                true,
                "notify"
            )
            .await
            .unwrap(),
        notified
    );
    let category: String = sqlx::query_scalar("SELECT category FROM notifications WHERE (source_id,anchor_kind,anchor_id)=($1,'trigger_run',$2)")
        .bind(notified).bind(run).fetch_one(&f.pool).await.unwrap();
    assert_eq!(category, "needs_action");
    let inbox = expect(
        json_request(
            &f.app,
            read,
            Method::GET,
            &format!("{base}/inbox"),
            Value::Null,
            None,
        )
        .await,
        S::OK,
    )
    .await;
    assert!(
        inbox["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["anchor_kind"] == "trigger_run" && g["anchor_id"] == json!(run))
    );
    capability
        .complete(
            lease.claim_generation,
            Uuid::new_v4(),
            CompletionOutcome::Succeeded,
        )
        .await
        .unwrap();
    sqlx::query(
        "UPDATE trigger_runs SET terminal_at=clock_timestamp()-interval '31 days' WHERE id=$1",
    )
    .bind(run)
    .execute(&f.pool)
    .await
    .unwrap();
    crate::scheduler::next_maintenance_window(&f.pool).await;
    jobs.run_maintenance(None).await.unwrap();
    let watermark: i64 = sqlx::query_scalar(
        "SELECT pruned_before_seq FROM workspace_event_heads WHERE workspace_id=$1",
    )
    .bind(f.scope.workspace_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(watermark, last);
    assert!(sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM trigger_runs WHERE id=$1 AND state='succeeded' AND live_event_id IS NULL)")
        .bind(run).fetch_one(&f.pool).await.unwrap());
    sqlx::query("UPDATE notifications SET archived_at=clock_timestamp() WHERE source_id=$1")
        .bind(notified)
        .execute(&f.pool)
        .await
        .unwrap();
    crate::scheduler::next_maintenance_window(&f.pool).await;
    jobs.run_maintenance(None).await.unwrap();
    assert!(!sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM trigger_runs WHERE id=$1) OR EXISTS(SELECT 1 FROM deliveries WHERE id=$2)")
        .bind(run).bind(offer.delivery_id).fetch_one(&f.pool).await.unwrap());
}

async fn counters(f: &Fixture, id: Uuid) -> (String, i32) {
    sqlx::query_as("SELECT state,consecutive_failures FROM schedules WHERE id=$1")
        .bind(id)
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

async fn force_claim(
    f: &Fixture,
    jobs: &owlspace_server::jobs::JobRunner,
    executor: &Managed,
    schedule: Uuid,
) -> (Offer, ManagedClaim, Uuid) {
    due(f, schedule).await;
    jobs.run_due_jobs(None).await.unwrap();
    let (offer, capability) = managed_offer(executor);
    let Claim::Held {
        lease,
        input: DeliveryInput::Automation(_),
    } = capability.claim().await.unwrap()
    else {
        panic!("automation claim expected")
    };
    (offer, capability, lease.claim_generation)
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "check successive outcomes against one circuit counter"
)]
async fn same_revision_failure_and_expiry_trip_circuit_without_gating_card() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let flow = target(&f).await;
    let executor = Managed::default();
    let jobs = managed_jobs(url, &executor).await;
    let board = f.board("Circuit test").await;
    let human = human(f.owner);
    let card = f.create(human, board, "Keep workflow unchanged").await;
    let schedules = Schedules::new(&f.auth);
    let fields = ScheduleFields {
        failure_limit: 2,
        card_id: Some(card.id),
        ..definition([flow.agent_id])
    };
    let schedule = schedules
        .create(f.scope, human, &fields, "circuit")
        .await
        .unwrap();
    let (_, held, generation) = force_claim(&f, &jobs, &executor, schedule.id).await;
    let failed = held
        .complete(generation, Uuid::new_v4(), CompletionOutcome::Failed)
        .await
        .unwrap();
    assert!(failed.gate_id.is_none());
    assert_eq!(counters(&f, schedule.id).await, ("active".into(), 1));
    let (_, held, generation) = force_claim(&f, &jobs, &executor, schedule.id).await;
    held.complete(generation, Uuid::new_v4(), CompletionOutcome::Succeeded)
        .await
        .unwrap();
    assert_eq!(counters(&f, schedule.id).await, ("active".into(), 0));
    let (_, held, generation) = force_claim(&f, &jobs, &executor, schedule.id).await;
    let changed = schedules
        .update(
            f.scope,
            human,
            schedule,
            &ScheduleFields {
                prompt: "new revision".into(),
                ..fields
            },
            "edit held",
        )
        .await
        .unwrap();
    assert_eq!(changed.revision, schedule.revision + 1);
    sqlx::query("UPDATE schedules SET consecutive_failures=1 WHERE id=$1")
        .bind(schedule.id)
        .execute(&f.pool)
        .await
        .unwrap();
    let DeliveryInput::Automation(input) = held
        .read_delivery_input(generation, None, 24)
        .await
        .unwrap()
    else {
        panic!("automation input expected")
    };
    let AutomationInput::Schedule(input) = *input else {
        panic!("schedule snapshot expected")
    };
    assert_eq!(input.prompt, "private schedule prompt");
    held.complete(generation, Uuid::new_v4(), CompletionOutcome::Succeeded)
        .await
        .unwrap();
    assert_eq!(counters(&f, schedule.id).await, ("active".into(), 1));
    let (offer, _, _) = force_claim(&f, &jobs, &executor, schedule.id).await;
    sqlx::query(
        "UPDATE deliveries SET lease_until=clock_timestamp()-interval '1 second' WHERE id=$1",
    )
    .bind(offer.delivery_id)
    .execute(&f.pool)
    .await
    .unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    assert_eq!(counters(&f, schedule.id).await, ("paused".into(), 2));
    let summary: (Uuid,String,Option<OffsetDateTime>) = sqlx::query_as("SELECT r.id,r.state,r.terminal_at FROM schedule_runs r JOIN deliveries d
        ON (r.organization_id,r.workspace_id,r.id)=(d.organization_id,d.workspace_id,d.schedule_run_id) WHERE d.id=$1")
        .bind(offer.delivery_id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(summary.1, "failed");
    assert!(summary.2.is_some());
    let audit: (Option<Uuid>, Option<Uuid>, Value) = sqlx::query_as(
        "SELECT actor_account_id,actor_principal_id,details FROM audit_events
        WHERE target_id=$1 AND operation='schedule.circuit_pause'",
    )
    .bind(schedule.id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!((audit.0, audit.1), (None, None));
    assert_eq!(audit.2["cause_run_id"], json!(summary.0));
    for (anchor, reason) in [
        (summary.0, "execution_lease_expired"),
        (schedule.id, "schedule_paused"),
    ] {
        assert!(sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM notifications WHERE (anchor_id,reason)=($1,$2) AND category='system')")
            .bind(anchor).bind(reason).fetch_one(&f.pool).await.unwrap());
    }
    let unchanged: (String,i64,i64) = sqlx::query_as("SELECT k.category,c.revision,(SELECT count(*) FROM blocking_gates WHERE card_id=c.id)
        FROM cards c JOIN columns k ON (k.organization_id,k.workspace_id,k.board_id,k.id)=(c.organization_id,c.workspace_id,c.board_id,c.column_id) WHERE c.id=$1")
        .bind(card.id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(unchanged, ("backlog".into(), card.revision, 0));
}

async fn superseded_trigger(f: &Fixture, delivery: Uuid, reason: &str) {
    let result: (String, Option<String>, String, bool, bool) = sqlx::query_as(
        "SELECT d.state,d.reason,r.state,r.live_event_id IS NULL,r.terminal_at IS NOT NULL
        FROM deliveries d JOIN trigger_runs r
        ON (r.organization_id,r.workspace_id,r.id)=(d.organization_id,d.workspace_id,d.trigger_run_id)
        WHERE d.id=$1",
    )
    .bind(delivery)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        result,
        (
            "superseded".into(),
            Some(reason.into()),
            "superseded".into(),
            true,
            true
        )
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one gateway fixture covers notification and both revocation paths"
)]
async fn trigger_http_notify_and_route_and_grant_supersession() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let browser = owner(&f).await;
    let (machine, token) = enroll(&f, &browser).await;
    let (agent, credential, binding) = register(&f, &browser, machine).await;
    let gateway = GatewayPair::start(url).await;
    let (mut socket, epoch) = gateway.machine(&f, &token).await;
    match_trigger(&f, "card.created", [agent]).await;
    let actor = human(f.owner);
    let board = f.board("Trigger route and authority").await;
    f.create(actor, board, "Notify from trigger").await;
    gateway.jobs.run_due_jobs(None).await.unwrap();
    let wake = offer(&mut socket).await;
    let api = DeliveryHttp::new(
        &f,
        &gateway.app,
        &credential,
        uid(&wake["delivery_id"]),
        wake["attempt_generation"].as_i64().unwrap(),
        epoch,
    );
    let claim = api.claim(binding, S::OK).await;
    let run = uid(&claim["input"]["trigger_run_id"]);
    assert_eq!(wake["automation_run_id"], json!(run));
    assert_eq!(claim["input"]["kind"], "automation");
    let notified = expect(json_request(&gateway.app, Credential::Bearer(&credential), Method::POST,
        &format!("{}/notify", root(&f, MACHINE)),
        json!({"trigger_run_id":run,"summary":"Trigger completed its analysis","fence":api.fence(&claim)}),
        Some("trigger note")).await,S::OK).await;
    assert!(sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM notifications WHERE anchor_kind='trigger_run' AND anchor_id=$1 AND source_id=$2 AND category='update')")
        .bind(run).bind(uid(&notified["id"])).fetch_one(&f.pool).await.unwrap());

    let destination = f.board("Same logical project").await;
    let (original, project) = (Uuid::new_v4(), Uuid::new_v4());
    for (id, name, path, slot) in [
        (original, "Alpha", "/alpha", 1_i32),
        (project, "Beta", "/beta", 2),
    ] {
        sqlx::query("WITH p AS (INSERT INTO workspace_projects (organization_id,workspace_id,id,name,primary_root_id) VALUES ($1,$2,$3,$4, $3) RETURNING organization_id,workspace_id,id,name) INSERT INTO workspace_project_roots (organization_id,workspace_id,project_id,id,logical_name,match_name,position) SELECT organization_id,workspace_id,id,id,name,name,0 FROM p")
            .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(id).bind(name).execute(&f.pool).await.unwrap();
        sqlx::query("INSERT INTO machine_project_directories (organization_id,machine_id,name,path,slot) VALUES ($1,$2,$3,$4,$5)")
            .bind(f.scope.organization_id).bind(machine).bind(name).bind(path).bind(slot).execute(&f.pool).await.unwrap();
    }
    sqlx::query("UPDATE boards SET project_id=$2 WHERE id IN ($1,$3)")
        .bind(board)
        .bind(original)
        .bind(destination)
        .execute(&f.pool)
        .await
        .unwrap();
    let card = f.create(actor, board, "Change the route").await;
    gateway.jobs.run_due_jobs(None).await.unwrap();
    let routed = uid(&offer(&mut socket).await["delivery_id"]);
    let card = f
        .move_to(&card, f.location(destination, Category::Backlog).await)
        .await;
    let frozen: (String, Uuid) =
        sqlx::query_as("SELECT state,project_id FROM deliveries WHERE id=$1")
            .bind(routed)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(frozen, ("offered".into(), original));
    f.action(
        actor,
        &card,
        owlspace_server::kanban::CardAction::Update(owlspace_server::kanban::CardUpdate {
            project_id: Some(Some(project)),
            ..Default::default()
        }),
    )
    .await
    .unwrap();
    superseded_trigger(&f, routed, "project_route_changed").await;

    f.create(actor, board, "Revoke dispatch permission").await;
    gateway.jobs.run_due_jobs(None).await.unwrap();
    let revoked = uid(&offer(&mut socket).await["delivery_id"]);
    let (group,principal): (Uuid,Uuid) = sqlx::query_as("SELECT gp.group_id,p.id FROM group_principals gp JOIN principals p
        ON (p.organization_id,p.workspace_id,p.id)=(gp.organization_id,gp.workspace_id,gp.principal_id)
        JOIN members m ON (m.organization_id,m.workspace_id,m.id)=(p.organization_id,p.workspace_id,p.member_id)
        WHERE m.account_id=$1 AND m.workspace_id=$2")
        .bind(f.owner).bind(f.scope.workspace_id).fetch_one(&f.pool).await.unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    let owlspace_server::kanban::Caller::Human(account) = actor else {
        unreachable!()
    };
    f.auth
        .authority()
        .change_group(
            &mut tx,
            account,
            f.scope,
            owlspace_server::authority::GroupChange::Membership {
                group,
                principal,
                present: false,
            },
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    superseded_trigger(&f, revoked, "dispatch_revoked").await;
}

#[tokio::test]
async fn prerequisite_payload_follows_current_visibility() {
    use owlspace_server::kanban::CardAction;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let flow = target(&f).await;
    let worker = f.agent(DeliveryPurpose::Work).await;
    let executor = Managed::default();
    let jobs = managed_jobs(url, &executor).await;
    let actor = human(f.owner);
    let board = f.board("Dependent and readable prerequisite").await;
    let hidden_board = f.board("Hidden prerequisite").await;
    let readable = f.create(actor, board, "Readable").await;
    let hidden = f.create(actor, hidden_board, "Hidden").await;
    let downstream = f.create(actor, board, "Dependent").await;
    let readable = f.move_default(&readable, Category::Cancelled).await;
    let hidden = f.move_default(&hidden, Category::Cancelled).await;
    let mut downstream = downstream;
    for card in [&readable, &hidden] {
        downstream = f
            .action(actor, &downstream, CardAction::AddPrerequisite(card.id))
            .await
            .unwrap()
            .card
            .unwrap();
    }
    let downstream = f.move_default(&downstream, Category::Ready).await;
    let (downstream, _) = f.claim(&downstream, &worker).await;
    match_trigger(&f, "card.prerequisite_reopened", [flow.agent_id]).await;
    for (prerequisite, archive) in [(&readable, false), (&hidden, true)] {
        f.action(actor, prerequisite, CardAction::Reopen)
            .await
            .unwrap();
        if archive {
            // Simulate a prerequisite hidden after the event was captured but before claim.
            sqlx::query("UPDATE cards SET archived_at=clock_timestamp() WHERE id=$1")
                .bind(prerequisite.id)
                .execute(&f.pool)
                .await
                .unwrap();
        }
        jobs.run_due_jobs(None).await.unwrap();
        let (offer, held) = managed_offer(&executor);
        assert_eq!(offer.card_id, Some(downstream.id));
        let Claim::Held {
            lease,
            input: DeliveryInput::Automation(input),
        } = held.claim().await.unwrap()
        else {
            panic!("automation claim expected");
        };
        let AutomationInput::Trigger(input) = *input else {
            panic!("trigger input expected");
        };
        let expected = (!archive).then(|| json!(prerequisite.id));
        assert_eq!(
            input.source_event.payload.get("prerequisite_id"),
            expected.as_ref()
        );
        held.complete(
            lease.claim_generation,
            Uuid::new_v4(),
            CompletionOutcome::Succeeded,
        )
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn archived_held_run_settles_without_invisible_notices_and_is_prunable() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let flow = target(&f).await;
    let executor = Managed::default();
    let jobs = managed_jobs(url, &executor).await;
    let actor = human(f.owner);
    let board = f.board("Archive with held lease").await;
    let card = f
        .create(actor, board, "Card disappears before outcome")
        .await;
    let schedule = Schedules::new(&f.auth)
        .create(
            f.scope,
            actor,
            &ScheduleFields {
                card_id: Some(card.id),
                failure_limit: 1,
                ..definition([flow.agent_id])
            },
            "archived held run",
        )
        .await
        .unwrap();
    let (_, held, generation) = force_claim(&f, &jobs, &executor, schedule.id).await;
    let run: Uuid = sqlx::query_scalar("SELECT id FROM schedule_runs WHERE schedule_id=$1")
        .bind(schedule.id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    f.action(actor, &card, owlspace_server::kanban::CardAction::Archive)
        .await
        .unwrap();
    let notice = held
        .notify(generation, "Hidden result", None, false, "notify archived")
        .await
        .unwrap();
    held.complete(generation, Uuid::new_v4(), CompletionOutcome::Failed)
        .await
        .unwrap();
    let invisible: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notifications WHERE anchor_id=$1 OR source_id IN ($1,$2)",
    )
    .bind(run)
    .bind(notice)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(invisible, 0);
    let state: String = sqlx::query_scalar("UPDATE schedule_runs SET terminal_at=clock_timestamp()-interval '31 days' WHERE id=$1 RETURNING state")
        .bind(run).fetch_one(&f.pool).await.unwrap();
    assert_eq!(state, "failed");
    let (_, other) = seed_expired_history(&f, f.scope, 29, 30).await;
    sqlx::query("UPDATE trigger_runs SET terminal_at=clock_timestamp()-interval '30 days 1 hour' WHERE id=$1")
        .bind(other).execute(&f.pool).await.unwrap();
    sqlx::query("UPDATE deliveries SET status_notified_generation=status_dirty_generation WHERE schedule_run_id=$1")
        .bind(run).execute(&f.pool).await.unwrap();
    let mut lock = f.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM deliveries WHERE schedule_run_id=$1 FOR UPDATE")
        .bind(run)
        .fetch_one(&mut *lock)
        .await
        .unwrap();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        jobs.run_maintenance(Some(1)),
    )
    .await
    .expect("maintenance must skip a locked child delivery")
    .unwrap();
    let remaining: (bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM schedule_runs WHERE id=$1),
        EXISTS(SELECT 1 FROM trigger_runs WHERE id=$2)",
    )
    .bind(run)
    .bind(other)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(remaining, (true, false));
    lock.rollback().await.unwrap();
    crate::scheduler::ready_maintenance_retry(&f.pool).await;
    jobs.run_due_jobs(None).await.unwrap();
    assert!(
        !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM schedule_runs WHERE id=$1)")
            .bind(run)
            .fetch_one(&f.pool)
            .await
            .unwrap()
    );
}
