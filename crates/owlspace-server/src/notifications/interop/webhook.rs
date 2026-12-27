use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicI64, Ordering::Relaxed},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sqlx::PgConnection;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{
    authority::{AuthorityError, AuthorityFuture, AuthorityLimits, QuotaPolicy},
    events::{self, WorkspaceEventInput},
    notifications::webhooks::EVENT_TYPES,
};

use super::*;

#[derive(Clone, Default)]
struct Suspend(Arc<AtomicBool>);

impl QuotaPolicy for Suspend {
    fn limits<'a>(
        &'a self,
        _: &'a mut PgConnection,
        _: Uuid,
    ) -> AuthorityFuture<'a, AuthorityLimits> {
        Box::pin(std::future::ready(Ok(AuthorityLimits {
            billable_seats: None,
            workspaces: None,
            ..AuthorityLimits::default()
        })))
    }

    fn check_write_access<'a>(
        &'a self,
        _: &'a mut PgConnection,
        _: Uuid,
    ) -> AuthorityFuture<'a, ()> {
        let result = if self.0.load(Relaxed) {
            Err(AuthorityError::OrganizationSuspended)
        } else {
            Ok(())
        };
        Box::pin(std::future::ready(result))
    }
}

fn signing_key(id: u8) -> String {
    URL_SAFE_NO_PAD.encode([id; 32])
}

fn hook_body(url: &str, key: u8) -> Value {
    json!({"url": url, "signing_secret": signing_key(key), "enabled": true, "event_types": EVENT_TYPES.iter().rev().collect::<Vec<_>>()})
}

struct Scenario<'a> {
    fixture: &'a Fixture,
    owner: &'a Browser,
    node: &'a mut Verifier,
    org: String,
    ws: String,
}

impl Scenario<'_> {
    async fn call(&self, method: Method, path: &str, request: Value, status: S) -> Value {
        expect(
            self.fixture
                .call(method, path, request, Some(self.owner))
                .await,
            status,
        )
        .await
    }

    async fn create(&self, parent: &str, route: &str, key: u8) -> String {
        let url = self.node.endpoint(route);
        let result = self
            .call(Method::POST, parent, hook_body(&url, key), S::CREATED)
            .await;
        assert_eq!(
            result,
            json!({"id": result["id"], "organization_id": self.fixture.scope.organization_id,
            "workspace_id": (parent.starts_with(&self.fixture.workspace())).then_some(self.fixture.scope.workspace_id),
            "url": url, "enabled": true, "event_types": EVENT_TYPES, "revision": 1, "target_workspace_ids": null,
            "created_at": result["created_at"], "updated_at": result["updated_at"] })
        );
        format!("{parent}/{}", uuid(&result["id"]))
    }

    async fn inherit(&self, expected: bool, enabled: bool, status: S) -> Value {
        self.call(
            Method::PUT,
            &format!("{}/webhook-inheritance", self.fixture.workspace()),
            json!({"expected": expected, "inherit_org_webhooks": enabled}),
            status,
        )
        .await
    }

    async fn patch(&self, path: &str, body: Value, status: S) -> Value {
        self.call(Method::PATCH, path, body, status).await
    }

    async fn history(&self, hook: &str) -> Vec<Value> {
        self.call(
            Method::GET,
            &format!("{hook}/deliveries"),
            Value::Null,
            S::OK,
        )
        .await["deliveries"]
            .as_array()
            .unwrap()
            .clone()
    }

    async fn plan(&mut self, route: &str, statuses: &[u16]) {
        self.node
            .send(&json!({"route": route, "statuses": statuses}));
        assert_eq!(self.node.next().await, json!({"configured": true}));
    }

    async fn count(&mut self) -> u64 {
        self.node.send(&json!({"count": true}));
        let result = self.node.next().await;
        assert_eq!(result["redirects"], 0);
        result["deliveries"].as_u64().unwrap()
    }

    async fn finish_due(&self) {
        self.fixture.jobs.run_due_jobs(None).await.unwrap();
        for _ in 0..50 {
            let sending: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM notification_deliveries WHERE kind = 'webhook' AND state = 'sending')")
                .fetch_one(&self.fixture.pool).await.unwrap();
            if !sending {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("in-flight fixture delivery did not settle");
    }

    async fn event(&self, kind: &str, commit: bool) -> (Uuid, Option<OffsetDateTime>) {
        let event_id = Uuid::new_v4();
        let mut tx = self.fixture.pool.begin().await.unwrap();
        let ttl = self
            .fixture
            .jobs
            .auth()
            .authority()
            .workspace_replay_ttl(&mut tx, self.fixture.scope)
            .await
            .unwrap();
        let now = OffsetDateTime::now_utc();
        let (_, wake) = events::append_with_wake(&mut tx, self.fixture.scope, WorkspaceEventInput {
            event_id, event_type: kind.into(), resource_kind: "card".into(),
            resource_id: Uuid::new_v4(), resource_revision: Some(12), actor_kind: "member".into(),
            actor_id: Some(self.owner.account), audit_event_id: None, correlation_id: None, causation_id: None,
            payload: json!({"board_id": Uuid::new_v4(), "body": "not projected", "secret": "not projected"}),
            occurred_at: now,
        }, now + ttl).await.unwrap();
        if commit {
            tx.commit().await.unwrap();
        } else {
            tx.rollback().await.unwrap();
        }
        (event_id, wake)
    }

    async fn make_due(&self, id: Uuid) {
        sqlx::query("UPDATE notification_deliveries SET retry_at = clock_timestamp() WHERE event_id = $1 AND state = 'pending'")
            .bind(id).execute(&self.fixture.pool).await.unwrap();
    }

    async fn column(&self, board: Uuid, category: &str) -> Value {
        let (id, board_rev, col_rev): (Uuid, i64, i64) = sqlx::query_as(
            "SELECT c.id, b.revision, c.revision FROM columns c JOIN boards b ON b.id = c.board_id
            WHERE b.id = $1 AND c.category = $2 AND c.is_default_for_category",
        )
        .bind(board)
        .bind(category)
        .fetch_one(&self.fixture.pool)
        .await
        .unwrap();
        json!({"column_id": id, "board_id": board, "expected_board_revision": board_rev, "expected_column_revision": col_rev})
    }
}

#[tokio::test]
async fn postgres_17_and_node_24_signed_webhook_interop() {
    let Some(url) = Database::configured_url() else {
        return;
    };
    let mut node = Verifier::start_for("hook-fixture.example.test", "webhook_verifier.mjs").await;
    let (_database, options) = Database::create(&url).await;
    let bare = Fixture::config(&options);
    let disabled = Fixture::serve(
        options.clone(),
        ServerBuilder::single_organization(bare.clone()),
    )
    .await;
    let owner = Browser::from_response(disabled.login(OWNER, PASSWORD, None).await).await;
    let no_key = expect(
        disabled
            .call(
                Method::POST,
                &format!("{}/webhooks", disabled.workspace()),
                hook_body(&node.endpoint("/same"), 1),
                Some(&owner),
            )
            .await,
        S::SERVICE_UNAVAILABLE,
    )
    .await;
    assert_eq!(no_key["code"], "webhooks_unconfigured");

    let suspension = Suspend::default();
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let clock = Arc::new(AtomicI64::new(now));
    node.send(&json!({"now": now, "keys": [signing_key(1), signing_key(2), signing_key(3)]}));
    assert_eq!(node.next().await, json!({"configured": true}));
    let cfg = ServerConfig {
        webhook_encryption_key: Some(secret(signing_key(99))),
        ..bare.clone()
    };
    let mut builder = ServerBuilder::single_organization(cfg).with_quota_policy(suspension.clone());
    builder.test_outbound_client = Some(node.client("ca.pem"));
    builder.test_webhook_clock = Some(clock.clone());
    let f = Fixture::serve(options.clone(), builder).await;
    let mut s = Scenario {
        fixture: &f,
        owner: &owner,
        node: &mut node,
        ws: format!("{}/webhooks", f.workspace()),
        org: format!(
            "{BROWSER}/organizations/{}/webhooks",
            f.scope.organization_id
        ),
    };
    let org_hook = s.create(&s.org, "/same", 1).await;
    let ws_hook = s.create(&s.ws, "/same", 2).await;
    assert_eq!(
        disabled
            .http
            .get(format!("{}/readyz", disabled.base))
            .send()
            .await
            .unwrap()
            .status(),
        S::SERVICE_UNAVAILABLE
    );
    let result = ServerBuilder::single_organization(bare)
        .build_server()
        .await;
    assert!(
        result
            .err()
            .unwrap()
            .to_string()
            .contains("stored outbound webhooks require OWLSPACE_WEBHOOK_ENCRYPTION_KEY")
    );
    drop(disabled);
    let wrapped: Vec<Vec<u8>> =
        sqlx::query_scalar("SELECT signing_secret_envelope FROM outbound_webhooks")
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert!(
        wrapped
            .iter()
            .all(|bytes| bytes.len() == 61 && bytes[0] == 1)
    );

    check_card_producers(&mut s, &org_hook, &ws_hook).await;
    check_fanout_boundaries(&mut s).await;
    check_rotation_and_rejections(&mut s, &ws_hook, &clock).await;
    check_retry_cancellation(&mut s, &org_hook, &ws_hook).await;
    check_scheduler_and_retention(&mut s, &ws_hook).await;
    let sibling_path = check_scope_and_validation(&s, &org_hook, &ws_hook).await;
    let outsider = check_history_access(&s, &org_hook, &ws_hook).await;
    check_suspension(
        &s,
        &org_hook,
        &ws_hook,
        &sibling_path,
        &outsider,
        &suspension,
    )
    .await;
    suspension.0.store(false, Relaxed);
    check_selected_workspace_targets(&s).await;
}

#[tokio::test]
async fn postgres_17_webhook_key_guard_and_shared_claim_budget() {
    let Some(url) = Database::configured_url() else {
        return;
    };
    let mut node = Verifier::start_for("hook-fixture.example.test", "webhook_verifier.mjs").await;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    node.send(&json!({"now": now, "keys": [signing_key(1)]}));
    assert_eq!(node.next().await, json!({"configured": true}));
    let (_database, options) = Database::create(&url).await;
    let bare = Fixture::config(&options);
    let bad_key = ServerConfig {
        webhook_encryption_key: Some(secret(signing_key(98))),
        ..bare.clone()
    };
    // A replica can start with any valid key while no registrations exist.
    let wrong = Fixture::serve(
        options.clone(),
        ServerBuilder::single_organization(bad_key.clone()),
    )
    .await;
    let missing = Fixture::serve(
        options.clone(),
        ServerBuilder::single_organization(bare.clone()),
    )
    .await;
    let ready = || wrong.http.get(format!("{}/readyz", wrong.base)).send();
    assert_eq!(ready().await.unwrap().status(), S::OK);
    let config = ServerConfig {
        webhook_encryption_key: Some(secret(signing_key(99))),
        ..bare
    };
    let mut builder = ServerBuilder::single_organization(config.clone());
    builder.test_outbound_client = Some(node.client("ca.pem"));
    let f = Fixture::serve(options, builder).await;
    let owner = Browser::from_response(f.login(OWNER, PASSWORD, None).await).await;
    let runner =
        crate::notifications::Runners::configure(&config, Some(node.client("ca.pem")), None)
            .unwrap()
            .webhook
            .unwrap();
    let mut s = Scenario {
        fixture: &f,
        owner: &owner,
        node: &mut node,
        org: format!(
            "{BROWSER}/organizations/{}/webhooks",
            f.scope.organization_id
        ),
        ws: format!("{}/webhooks", f.workspace()),
    };
    s.create(&s.ws, "/budget", 1).await;
    for _ in 0..10 {
        s.event("card.created", true).await;
    }
    assert_eq!(ready().await.unwrap().status(), S::SERVICE_UNAVAILABLE);
    let startup = ServerBuilder::single_organization(bad_key)
        .build_server()
        .await;
    assert!(
        startup
            .err()
            .unwrap()
            .to_string()
            .contains("cannot decrypt stored outbound webhooks")
    );
    for replica in [&wrong, &missing] {
        use crate::jobs::JobError;

        let Err(error) = replica.jobs.run_due_jobs(None).await else {
            panic!("a replica without a usable webhook key must fail the sweep");
        };
        // A failed sweep can also carry a healthy queue's wake deadline.
        let cause = match &error {
            JobError::MaintenanceSlice { source, .. } => source.as_ref(),
            _ => &error,
        };
        assert!(matches!(cause, JobError::WebhookEncryption), "{error:?}");
    }
    assert_eq!(untouched(&f.pool).await, 10);
    assert_eq!(s.count().await, 0);
    check_claim_budget(&mut s, &config, &runner).await;
}

async fn untouched(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM notification_deliveries
        WHERE state = 'pending' AND attempt_count = 0 AND attempt_token IS NULL AND outcome_code IS NULL")
        .fetch_one(pool).await.unwrap()
}

async fn check_claim_budget(
    s: &mut Scenario<'_>,
    config: &ServerConfig,
    runner: &crate::notifications::runner::WebhookRunner,
) {
    let f = s.fixture;
    let tenancy = owlspace_types::TenancyMode::SingleOrganization;
    let auth = crate::auth::AuthService::new(
        f.pool.clone(),
        crate::authority::Authority::new(tenancy),
        tenancy,
        config,
    )
    .unwrap();
    // An item admitted to the buffer can still reach its write fence after the budget expires.
    let may_enter_buffer = AtomicBool::new(true);
    let late = crate::notifications::runner::run_due(&f.pool, &auth, None, Some(runner), 1, || {
        may_enter_buffer.swap(false, Relaxed)
    })
    .await
    .unwrap();
    assert_eq!(late.processed, 0);
    assert_eq!(untouched(&f.pool).await, 10);

    let can_launch = AtomicBool::new(true);
    s.node.send(&json!({"hold": true}));
    assert_eq!(s.node.next().await, json!({"configured": true}));
    let mut tick = std::pin::pin!(crate::notifications::runner::run_due(
        &f.pool,
        &auth,
        None,
        Some(runner),
        100,
        || can_launch.load(Relaxed),
    ));
    for _ in 0..8 {
        tokio::select! {
            receipt = s.node.next() => assert_eq!(receipt["route"], "/budget"),
            _ = &mut tick => panic!("tick ended before its admitted requests settled"),
        }
    }
    can_launch.store(false, Relaxed);
    assert_eq!(untouched(&f.pool).await, 2);
    s.node.send(&json!({"hold": false}));
    assert_eq!(s.node.next().await, json!({"configured": true}));
    let outcome = tick.await.unwrap();
    assert_eq!(outcome.processed, 8);
    assert!(outcome.next_wake_at.unwrap() <= OffsetDateTime::now_utc());
    let settled: i64 = sqlx::query_scalar("SELECT count(*) FROM notification_deliveries
        WHERE state = 'succeeded' AND attempt_count = 1 AND outcome_code = 'delivered' AND attempt_token IS NULL")
        .fetch_one(&f.pool).await.unwrap();
    assert_eq!(settled, 8);
    assert_eq!(untouched(&f.pool).await, 2);
    assert_eq!(s.count().await, 8);
}

async fn check_card_producers(s: &mut Scenario<'_>, org_hook: &str, ws_hook: &str) {
    let f = s.fixture;
    let board = s
        .call(
            Method::POST,
            &format!("{}/boards", f.workspace()),
            json!({"name": "Interop"}),
            S::CREATED,
        )
        .await;
    let board = uuid(&board["id"]);
    let mut card_body = s.column(board, "backlog").await;
    card_body["position"] = json!(0);
    card_body["title"] = json!("Never send card title");
    let cards = format!("{}/boards/{board}/cards", f.workspace());
    let create = f.call(Method::POST, &cards, card_body, Some(s.owner));
    let (response, _) = tokio::join!(create, f.jobs.run_due_jobs(None));
    assert!(response.headers().contains_key(NEXT_WAKE_AT_HEADER));
    let card = expect(response, S::CREATED).await;
    let id = uuid(&card["id"]);
    s.finish_due().await;
    let one = s.node.next().await;
    let two = s.node.next().await;
    assert_eq!(one["route"], "/same");
    assert_eq!(two["route"], "/same");
    assert_eq!(one["type"], "card.created");
    assert_eq!(
        one["data"],
        json!({"card_id": id, "board_id": board, "revision": card["revision"]})
    );
    assert_eq!(one["raw"], two["raw"]);
    let mut keys = [one["key"].as_u64().unwrap(), two["key"].as_u64().unwrap()];
    keys.sort_unstable();
    assert_eq!(keys, [0, 1]);
    let org_history = s.history(org_hook).await;
    let ws_history = s.history(ws_hook).await;
    assert_ne!(org_history[0]["id"], ws_history[0]["id"]);
    assert_eq!(org_history[0]["event_id"], ws_history[0]["event_id"]);
    assert_eq!(
        s.inherit(true, false, S::OK).await,
        json!({"inherit_org_webhooks": false})
    );
    assert_eq!(
        s.inherit(true, false, S::CONFLICT).await["code"],
        "conflict"
    );
    let card_url = format!("{}/cards/{id}", f.workspace());
    let moved = s.call(Method::POST, &format!("{card_url}/moves"), json!({
        "expected_revision":card["revision"], "position": 0, "from":s.column(board,"backlog").await, "to":s.column(board,"ready").await
    }), S::OK).await;
    s.finish_due().await;
    let receipt = s.node.next().await;
    assert_eq!(receipt["type"], "card.moved");
    assert_eq!(receipt["key"], 1);
    assert_eq!(receipt["data"]["from_category"], "backlog");
    assert_eq!(receipt["data"]["to_category"], "ready");

    let comment = s
        .call(
            Method::POST,
            &format!("{card_url}/comments"),
            json!({"expected_revision":moved["revision"], "body":"Private comment text"}),
            S::CREATED,
        )
        .await;
    s.finish_due().await;
    let receipt = s.node.next().await;
    let comment_url = format!("{card_url}/comments/{}", uuid(&comment["id"]));
    assert_eq!(receipt["type"], "card.commented");
    assert_eq!(receipt["data"]["comment_id"], comment["id"]);
    let changed = s
        .call(
            Method::PATCH,
            &comment_url,
            json!({"expected_revision":comment["revision"], "body":"New private text"}),
            S::OK,
        )
        .await;
    s.finish_due().await;
    assert_eq!(s.node.next().await["type"], "card.comment_updated");
    s.call(
        Method::DELETE,
        &format!("{comment_url}?expected_revision={}", changed["revision"]),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    s.finish_due().await;
    assert_eq!(s.node.next().await["type"], "card.comment_deleted");
    assert_eq!(s.count().await, 6);
    assert_eq!(s.history(org_hook).await.len(), 1);
    assert_eq!(s.history(ws_hook).await.len(), 5);
}

async fn check_fanout_boundaries(s: &mut Scenario<'_>) {
    let (rolled_back, wake) = s.event("card.created", false).await;
    assert!(wake.is_some());
    let present: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM notification_deliveries WHERE event_id = $1)",
    )
    .bind(rolled_back)
    .fetch_one(&s.fixture.pool)
    .await
    .unwrap();
    assert!(!present);
    assert!(s.event("card.assignment_changed", true).await.1.is_none());
    s.finish_due().await;
    assert_eq!(s.count().await, 6);
}

fn history_outcome(items: &[Value], event: Uuid, expected: (&str, i64, &str, Option<u16>)) {
    let entry = items
        .iter()
        .find(|entry| uuid(&entry["event_id"]) == event)
        .unwrap();
    let (state, count, code, status) = expected;
    assert_eq!(
        (
            &entry["state"],
            &entry["attempt_count"],
            &entry["outcome_code"],
            &entry["last_http_status"]
        ),
        (&json!(state), &json!(count), &json!(code), &json!(status))
    );
    assert_eq!(
        entry
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>(),
        [
            "id",
            "event_id",
            "event_type",
            "state",
            "attempt_count",
            "last_http_status",
            "outcome_code",
            "created_at",
            "finished_at"
        ]
        .into()
    );
}

async fn check_rotation_and_rejections(s: &mut Scenario<'_>, ws_hook: &str, clock: &AtomicI64) {
    let f = s.fixture;
    s.plan("/same", &[503, 204]).await;
    let (event, wake) = s.event("card.created", true).await;
    assert!(wake.unwrap() <= OffsetDateTime::now_utc());
    let tick = f.tick().await;
    let first = s.node.next().await;
    assert_eq!(first["key"], 1);
    let retry_at: OffsetDateTime =
        sqlx::query_scalar("SELECT retry_at FROM notification_deliveries WHERE event_id = $1")
            .bind(event)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(tick["next_wake_at"], retry_at.format(&Rfc3339).unwrap());
    let rotated = s
        .patch(
            ws_hook,
            json!({"expected_revision":1,"signing_secret":signing_key(3)}),
            S::OK,
        )
        .await;
    assert_eq!(rotated["revision"], 2);
    assert!(rotated.get("signing_secret").is_none());
    let now = clock.fetch_add(1, Relaxed) + 1;
    s.node.send(&json!({"now":now}));
    assert_eq!(s.node.next().await, json!({"configured": true}));
    s.make_due(event).await;
    s.finish_due().await;
    let second = s.node.next().await;
    assert_eq!(second["key"], 2);
    assert_eq!(first["raw"], second["raw"]);
    assert_eq!(first["eventId"], second["eventId"]);
    assert_eq!(second["timestamp"], now);
    assert_ne!(first["timestamp"], second["timestamp"]);
    assert_ne!(first["signature"], second["signature"]);
    history_outcome(
        &s.history(ws_hook).await,
        event,
        ("succeeded", 2, "delivered", Some(204)),
    );

    for rejection in [302, 400] {
        s.plan("/same", &[rejection]).await;
        let (id, _) = s.event("card.created", true).await;
        s.finish_due().await;
        assert_eq!(s.node.next().await["status"], rejection);
        history_outcome(
            &s.history(ws_hook).await,
            id,
            ("failed", 1, "http_rejected", Some(rejection)),
        );
    }
}

async fn check_retry_cancellation(s: &mut Scenario<'_>, org_hook: &str, ws_hook: &str) {
    let f = s.fixture;
    let mut requests = s.count().await;
    s.plan("/same", &[503]).await;
    let (disabled, _) = s.event("card.created", true).await;
    s.finish_due().await;
    assert_eq!(s.node.next().await["status"], 503);
    s.patch(
        ws_hook,
        json!({"expected_revision":2,"enabled":false}),
        S::OK,
    )
    .await;
    s.make_due(disabled).await;
    s.finish_due().await;
    history_outcome(
        &s.history(ws_hook).await,
        disabled,
        ("skipped", 1, "skipped_ineligible", Some(503)),
    );
    requests += 1;
    assert_eq!(s.count().await, requests);

    s.inherit(false, true, S::OK).await;
    s.plan("/same", &[503]).await;
    let (inherited, _) = s.event("card.created", true).await;
    s.finish_due().await;
    assert_eq!(s.node.next().await["key"], 0);
    s.inherit(true, false, S::OK).await;
    s.make_due(inherited).await;
    s.finish_due().await;
    history_outcome(
        &s.history(org_hook).await,
        inherited,
        ("skipped", 1, "skipped_ineligible", Some(503)),
    );
    requests += 1;
    assert_eq!(s.count().await, requests);

    s.patch(
        ws_hook,
        json!({"expected_revision":3,"enabled":true}),
        S::OK,
    )
    .await;
    s.plan("/same", &[503, 503, 503, 503, 503]).await;
    let (exhausted, _) = s.event("card.created", true).await;
    for _ in 0..5 {
        s.make_due(exhausted).await;
        s.finish_due().await;
        assert_eq!(s.node.next().await["status"], 503);
    }
    history_outcome(
        &s.history(ws_hook).await,
        exhausted,
        ("failed", 5, "retries_exhausted", Some(503)),
    );
    let (lease, _) = s.event("card.created", true).await;
    sqlx::query("UPDATE notification_deliveries SET state='sending', attempt_count=5, attempt_token=gen_random_uuid(),
        lease_until=clock_timestamp() - interval '1 second', retry_at=NULL WHERE event_id = $1")
        .bind(lease).execute(&f.pool).await.unwrap();
    s.finish_due().await;
    history_outcome(
        &s.history(ws_hook).await,
        lease,
        ("failed", 5, "attempt_outcome_unknown", None),
    );
    requests += 5;
    assert_eq!(s.count().await, requests);
}

async fn check_scheduler_and_retention(s: &mut Scenario<'_>, ws_hook: &str) {
    let f = s.fixture;
    let requests = s.count().await;
    // Simulate replay-prefix deletion before retry: retain the historical event ID.
    let (expired, _) = s.event("card.created", true).await;
    sqlx::query("DELETE FROM workspace_events WHERE event_id = $1")
        .bind(expired)
        .execute(&f.pool)
        .await
        .unwrap();
    s.finish_due().await;
    history_outcome(
        &s.history(ws_hook).await,
        expired,
        ("skipped", 0, "skipped_ineligible", None),
    );
    assert_eq!(s.count().await, requests);

    // Keep hot drain inside real HTTPS while a competing external sweep sees only the lease.
    s.node.send(&json!({"hold":true}));
    assert_eq!(s.node.next().await, json!({"configured": true}));
    let (race, _) = s.event("card.created", true).await;
    let jobs = f.jobs.clone();
    let hot = tokio::spawn(async move { jobs.fire_and_drain(100).await.unwrap() });
    assert_eq!(s.node.next().await["eventId"], json!(race));
    let lease_at: OffsetDateTime =
        sqlx::query_scalar("SELECT lease_until FROM notification_deliveries WHERE event_id = $1")
            .bind(race)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    let tick = f.tick().await;
    assert_eq!(tick["processed"], 0);
    assert_eq!(tick["next_wake_at"], lease_at.format(&Rfc3339).unwrap());
    s.node.send(&json!({"hold":false}));
    assert_eq!(s.node.next().await, json!({"configured": true}));
    assert_eq!(hot.await.unwrap().processed, 1);
    assert_eq!(s.count().await, requests + 1);
    history_outcome(
        &s.history(ws_hook).await,
        race,
        ("succeeded", 1, "delivered", Some(204)),
    );

    sqlx::query("UPDATE notification_deliveries SET finished_at = clock_timestamp() - interval '31 days' WHERE event_id = $1")
        .bind(race).execute(&f.pool).await.unwrap();
    f.jobs.run_maintenance(None).await.unwrap();
    let retained: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM notification_deliveries WHERE event_id = $1)",
    )
    .bind(race)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert!(!retained);
    assert!(
        s.history(ws_hook)
            .await
            .iter()
            .any(|item| uuid(&item["event_id"]) == expired)
    );
}

async fn check_scope_and_validation(s: &Scenario<'_>, org_hook: &str, ws_hook: &str) -> String {
    let f = s.fixture;
    let ws_id = ws_hook.rsplit('/').next().unwrap();
    let org_id = org_hook.rsplit('/').next().unwrap();
    for (list, own, foreign) in [(&s.org, org_id, ws_id), (&s.ws, ws_id, org_id)] {
        let response = s.call(Method::GET, list, Value::Null, S::OK).await;
        assert_eq!(response["webhooks"].as_array().unwrap().len(), 1);
        assert_eq!(response["webhooks"][0]["id"], own);
        assert_eq!(response["event_types"], json!(EVENT_TYPES));
        s.call(
            Method::GET,
            &format!("{list}/{foreign}/deliveries"),
            Value::Null,
            S::NOT_FOUND,
        )
        .await;
    }
    s.patch(
        ws_hook,
        json!({"expected_revision":4,"url":s.node.endpoint("/different")}),
        S::BAD_REQUEST,
    )
    .await;
    for event_types in [
        json!([]),
        json!(["card.created", "card.created"]),
        json!(["channel.message"]),
    ] {
        let mut body = hook_body(&s.node.endpoint("/same"), 1);
        body["event_types"] = event_types;
        s.call(Method::POST, &s.ws, body, S::BAD_REQUEST).await;
    }
    let mut body = hook_body(&s.node.endpoint("/same"), 1);
    body["signing_secret"] = json!(format!("{}=", signing_key(1)));
    s.call(Method::POST, &s.ws, body, S::BAD_REQUEST).await;
    let missing_proof = f
        .http
        .post(format!("{}{}", f.base, s.ws))
        .header("cookie", &s.owner.cookie)
        .json(&hook_body(&s.node.endpoint("/same"), 1))
        .send()
        .await
        .unwrap();
    assert_eq!(
        expect(missing_proof, S::FORBIDDEN).await["code"],
        "invalid_browser_proof"
    );

    let sibling = Uuid::new_v4();
    sqlx::query("INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'Sibling')")
        .bind(f.scope.organization_id)
        .bind(sibling)
        .execute(&f.pool)
        .await
        .unwrap();
    let sibling_path = format!(
        "{}/workspaces/{sibling}/webhooks/{ws_id}",
        s.org.strip_suffix("/webhooks").unwrap()
    );
    s.call(Method::GET, &sibling_path, Value::Null, S::NOT_FOUND)
        .await;
    let (foreign_org, foreign_ws, foreign_hook) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("INSERT INTO organizations (id,kind,name,default_workspace_id) VALUES ($1,'team','Foreign',$2)")
        .bind(foreign_org).bind(foreign_ws).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO workspaces (organization_id,id,name) VALUES ($1,$2,'Foreign')")
        .bind(foreign_org)
        .bind(foreign_ws)
        .execute(&mut *tx)
        .await
        .unwrap();
    let foreign_envelope = crate::notifications::webhooks::EncryptionKey::new([99; 32])
        .unwrap()
        .seal(foreign_hook, foreign_org, None, [2; 32])
        .unwrap();
    sqlx::query(
        "INSERT INTO outbound_webhooks (id,organization_id,url,signing_secret_envelope,event_types)
        VALUES ($1,$2,$3,$4,ARRAY['card.created']::text[])",
    )
    .bind(foreign_hook)
    .bind(foreign_org)
    .bind(s.node.endpoint("/same"))
    .bind(foreign_envelope.as_slice())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    s.call(
        Method::GET,
        &format!("{}/{foreign_hook}", s.org),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;

    sibling_path
}

async fn check_history_access(s: &Scenario<'_>, org_hook: &str, ws_hook: &str) -> Browser {
    let f = s.fixture;
    let first = s
        .call(
            Method::GET,
            &format!("{ws_hook}/deliveries?limit=1"),
            Value::Null,
            S::OK,
        )
        .await;
    let cursor = first["next_cursor"].as_str().unwrap();
    let other = s
        .call(
            Method::GET,
            &format!("{ws_hook}/deliveries?limit=1&cursor={cursor}"),
            Value::Null,
            S::OK,
        )
        .await;
    assert_ne!(first["deliveries"][0]["id"], other["deliveries"][0]["id"]);
    let bad = if cursor.starts_with('A') { 'B' } else { 'A' };
    for path in [
        format!("{ws_hook}/deliveries?cursor={bad}{}", &cursor[1..]),
        format!("{org_hook}/deliveries?cursor={cursor}"),
    ] {
        assert_eq!(
            s.call(Method::GET, &path, Value::Null, S::BAD_REQUEST)
                .await["code"],
            "invalid_cursor"
        );
    }
    let outsider = f.signup("other@example.test", None).await;
    sqlx::query(
        "INSERT INTO organization_members (organization_id,account_id,role) VALUES ($1,$2,'admin')
        ON CONFLICT (organization_id,account_id) DO UPDATE SET role='admin'",
    )
    .bind(f.scope.organization_id)
    .bind(outsider.account)
    .execute(&f.pool)
    .await
    .unwrap();
    let path = format!("{ws_hook}/deliveries?cursor={cursor}");
    let cross_account = f
        .call(Method::GET, &path, Value::Null, Some(&outsider))
        .await;
    assert_eq!(
        expect(cross_account, S::BAD_REQUEST).await["code"],
        "invalid_cursor"
    );
    let outsider_page = expect(
        f.call(
            Method::GET,
            &format!("{ws_hook}/deliveries?limit=1"),
            Value::Null,
            Some(&outsider),
        )
        .await,
        S::OK,
    )
    .await;
    let theirs = outsider_page["next_cursor"].as_str().unwrap();
    sqlx::query("UPDATE organization_members SET active = false WHERE (organization_id,account_id) = ($1,$2)")
        .bind(f.scope.organization_id).bind(outsider.account).execute(&f.pool).await.unwrap();
    let revoked = f
        .call(
            Method::GET,
            &format!("{ws_hook}/deliveries?cursor={theirs}"),
            Value::Null,
            Some(&outsider),
        )
        .await;
    assert_eq!(expect(revoked, S::FORBIDDEN).await["code"], "forbidden");

    outsider
}

async fn check_suspension(
    s: &Scenario<'_>,
    org_hook: &str,
    ws_hook: &str,
    sibling_path: &str,
    outsider: &Browser,
    suspension: &Suspend,
) {
    let f = s.fixture;
    let ws_id = ws_hook.rsplit('/').next().unwrap();
    suspension.0.store(true, Relaxed);
    let unauthorized = f
        .call(
            Method::POST,
            &s.ws,
            hook_body(&s.node.endpoint("/same"), 1),
            Some(outsider),
        )
        .await;
    assert_eq!(
        expect(unauthorized, S::FORBIDDEN).await["code"],
        "forbidden"
    );
    assert_eq!(
        s.call(
            Method::POST,
            &s.org,
            hook_body(&s.node.endpoint("/same"), 1),
            S::FORBIDDEN
        )
        .await["code"],
        "organization_suspended"
    );
    assert_eq!(
        s.patch(
            ws_hook,
            json!({"expected_revision":4,"enabled":false}),
            S::FORBIDDEN
        )
        .await["code"],
        "organization_suspended"
    );
    assert_eq!(
        s.inherit(false, true, S::FORBIDDEN).await["code"],
        "organization_suspended"
    );
    s.patch(
        sibling_path,
        json!({"expected_revision":4,"enabled":false}),
        S::NOT_FOUND,
    )
    .await;
    s.call(Method::GET, ws_hook, Value::Null, S::OK).await;
    s.call(
        Method::DELETE,
        &format!("{ws_hook}?expected_revision=1"),
        Value::Null,
        S::CONFLICT,
    )
    .await;
    s.call(
        Method::DELETE,
        &format!("{ws_hook}?expected_revision=4"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    s.call(
        Method::GET,
        &format!("{ws_hook}/deliveries"),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM notification_deliveries WHERE webhook_id = $1")
            .bind(Uuid::parse_str(ws_id).unwrap())
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(count, 0);
    assert_eq!(s.history(org_hook).await.len(), 2);
}

async fn check_selected_workspace_targets(s: &Scenario<'_>) {
    let ws = s.fixture.scope.workspace_id;
    let pool = &s.fixture.pool;
    let sibling: Uuid =
        sqlx::query_scalar("SELECT id FROM workspaces WHERE organization_id=$1 AND name='Sibling'")
            .bind(s.fixture.scope.organization_id)
            .fetch_one(pool)
            .await
            .unwrap();
    let foreign: Uuid = sqlx::query_scalar("SELECT id FROM workspaces WHERE name='Foreign'")
        .fetch_one(pool)
        .await
        .unwrap();
    sqlx::query("UPDATE workspaces SET inherit_org_webhooks=true WHERE id=$1")
        .bind(ws)
        .execute(pool)
        .await
        .unwrap();
    let mut create = hook_body(&s.node.endpoint("/selected-workspaces"), 1);
    for invalid in [
        json!([]),
        json!([ws, ws]),
        json!([foreign]),
        json!([Uuid::new_v4()]),
    ] {
        create["target_workspace_ids"] = invalid;
        s.call(Method::POST, &s.org, create.clone(), S::BAD_REQUEST)
            .await;
    }
    create["target_workspace_ids"] = json!([ws]);
    s.call(Method::POST, &s.ws, create.clone(), S::BAD_REQUEST)
        .await;
    let registered = s.call(Method::POST, &s.org, create, S::CREATED).await;
    assert_eq!(registered["target_workspace_ids"], json!([ws]));
    let id = uuid(&registered["id"]);
    let path = format!("{}/{id}", s.org);
    let unchanged = s
        .patch(&path, json!({"expected_revision":1,"enabled":true}), S::OK)
        .await;
    assert_eq!(unchanged["target_workspace_ids"], json!([ws]));

    let (queued, _) = s.event("card.created", true).await;
    let narrowed = s
        .patch(
            &path,
            json!({"expected_revision":unchanged["revision"],"target_workspace_ids":[sibling]}),
            S::OK,
        )
        .await;
    assert_eq!(narrowed["target_workspace_ids"], json!([sibling]));
    let (excluded, _) = s.event("card.created", true).await;
    s.finish_due().await;
    let states: Vec<(Uuid, String, Option<String>, i16)> = sqlx::query_as(
        "SELECT event_id,state,outcome_code,attempt_count
        FROM notification_deliveries WHERE webhook_id=$1 AND event_id=ANY($2)",
    )
    .bind(id)
    .bind([queued, excluded])
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(
        states,
        vec![(
            queued,
            "skipped".into(),
            Some("skipped_ineligible".into()),
            0
        )]
    );

    let all = s
        .patch(
            &path,
            json!({"expected_revision":narrowed["revision"],"target_workspace_ids":null}),
            S::OK,
        )
        .await;
    assert_eq!(all["target_workspace_ids"], Value::Null);
    let (included, _) = s.event("card.created", true).await;
    assert!(sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM notification_deliveries WHERE webhook_id=$1 AND event_id=$2)")
        .bind(id).bind(included).fetch_one(pool).await.unwrap());
}
