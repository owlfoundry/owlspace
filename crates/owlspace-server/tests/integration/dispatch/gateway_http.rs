use axum::{
    Router,
    http::{Method, StatusCode as S, header},
};
use futures_util::SinkExt as _;
use owlspace_server::{SchedulerMode, ServerBuilder, ServerConfig, ServerMode};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::watch, task::JoinHandle};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest as _},
};

use super::{
    http::{DeliveryHttp, enroll, owner, root},
    lifecycle::reserved,
    *,
};
use crate::{
    channels::http::{Credential, json_request, uid},
    common::auth::{BROWSER, Browser, call, expect, registration, secret, session},
    fleet::gateway::{
        ClientSocket, assert_local_pong, connect_browser, hide_human_presence, next_frame,
    },
};

const SECRET: &str = "dispatch-real-gateway-fixture";

pub(crate) struct GatewayPair {
    edge: String,
    pub(crate) app: Router,
    pub(crate) jobs: owlspace_server::jobs::JobRunner,
    worker: Option<owlspace_server::dispatch::DrainWorker>,
    stop: watch::Sender<()>,
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for GatewayPair {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl GatewayPair {
    pub(crate) async fn start(database: String) -> Self {
        Self::with_config(database, SchedulerMode::External, None).await
    }

    async fn with_config(
        database: String,
        scheduler: SchedulerMode,
        storage: Option<owlspace_server::config::PayloadStorage>,
    ) -> Self {
        let (core, edge, internal) = tokio::try_join!(
            TcpListener::bind("127.0.0.1:0"),
            TcpListener::bind("127.0.0.1:0"),
            TcpListener::bind("127.0.0.1:0")
        )
        .unwrap();
        let gateway = ServerBuilder::single_organization(ServerConfig {
            mode: ServerMode::Gateway,
            core_url: Some(format!("http://{}", core.local_addr().unwrap())),
            internal_shared_secret: Some(secret(SECRET)),
            ..ServerConfig::default()
        })
        .build_server()
        .await
        .unwrap();
        let server = ServerBuilder::single_organization(ServerConfig {
            mode: ServerMode::Core,
            scheduler,
            storage,
            database_url: Some(secret(database)),
            gateway_url: Some(format!("http://{}", internal.local_addr().unwrap())),
            internal_shared_secret: Some(secret(SECRET)),
            ..ServerConfig::default()
        })
        .build_server()
        .await
        .unwrap();
        let origin = format!("ws://{}", edge.local_addr().unwrap());
        let (stop, _) = watch::channel(());
        let core_app = server.router.clone();
        let private_app = gateway.private_router.unwrap();
        Self {
            edge: origin,
            app: server.router,
            jobs: server.jobs.unwrap(),
            worker: server.drain_worker,
            stop,
            tasks: vec![
                tokio::spawn(async move {
                    axum::serve(core, core_app).await.unwrap();
                }),
                tokio::spawn(async move {
                    axum::serve(edge, gateway.router).await.unwrap();
                }),
                tokio::spawn(async move {
                    axum::serve(internal, private_app).await.unwrap();
                }),
            ],
        }
    }

    fn start_drain(&mut self) {
        let worker = self.worker.take().unwrap();
        worker
            .wake_coordinator()
            .arm_earlier(time::OffsetDateTime::now_utc());
        self.tasks.push(worker.spawn(self.stop.subscribe()));
    }

    pub(crate) async fn machine(&self, f: &Fixture, token: &str) -> (ClientSocket, i64) {
        let mut request = format!(
            "{}/api/machine/ws?workspace_id={}&generation={}",
            self.edge,
            f.scope.workspace_id,
            Uuid::new_v4()
        )
        .into_client_request()
        .unwrap();
        request.headers_mut().insert(
            header::AUTHORIZATION,
            format!("Bearer {token}").parse().unwrap(),
        );
        let (socket, response) = connect_async(request).await.unwrap();
        assert_eq!(response.status(), S::SWITCHING_PROTOCOLS);
        let epoch = response.headers()["x-owlspace-carrier-epoch"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        ready(f,"SELECT EXISTS(SELECT 1 FROM ws_connections WHERE connection_epoch=$1 AND state='open' AND kick_requested_at IS NULL)",epoch).await;
        (socket, epoch)
    }

    async fn browser(&self, f: &Fixture, browser: &Browser) -> ClientSocket {
        connect_browser(
            &format!(
                "{}/api/browser/ws?workspace_id={}",
                self.edge, f.scope.workspace_id
            ),
            browser,
        )
        .await
    }
}

pub(crate) async fn ready<T>(f: &Fixture, sql: &'static str, value: T)
where
    T: for<'a> sqlx::Encode<'a, sqlx::Postgres> + sqlx::Type<sqlx::Postgres> + Copy,
{
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if sqlx::query_scalar::<_, bool>(sql)
                .bind(value)
                .fetch_one(&f.pool)
                .await
                .unwrap()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("database state did not settle: {sql}"));
}

pub(crate) async fn register(f: &Fixture, owner: &Browser, machine: Uuid) -> (Uuid, String, i64) {
    let agent = expect(call(&f.app,Method::POST,&format!("{}/machines/{machine}/agents",root(f,BROWSER)),json!({"agent_id":Uuid::new_v4(),"name":"Dispatch Agent","permissions":["read","write","dispatch"]}),Some(owner)).await,S::CREATED).await;
    sqlx::query("INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id) SELECT organization_id,workspace_id,id,$2 FROM groups WHERE workspace_id=$1 AND name='default' ON CONFLICT DO NOTHING")
        .bind(f.scope.workspace_id).bind(machine).execute(&f.pool).await.unwrap();
    let version = sqlx::query_scalar("SELECT binding_version FROM machines WHERE id=$1")
        .bind(machine)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    (
        uid(&agent["agent_id"]),
        agent["credential"].as_str().unwrap().into(),
        version,
    )
}

pub(crate) async fn frame(socket: &mut ClientSocket) -> Value {
    serde_json::from_str(next_frame(socket).await.to_text().unwrap()).unwrap()
}

async fn assert_replay_hint(
    f: &Fixture,
    socket: &mut ClientSocket,
    scope: &str,
    event: &str,
) -> i64 {
    let hint = frame(socket).await;
    let (seq, ttl_seconds): (i64, i64) = sqlx::query_as(
        "SELECT seq, extract(epoch FROM (expires_at - occurred_at))::bigint FROM workspace_events
         WHERE workspace_id=$1 AND event_type=$2 ORDER BY seq DESC LIMIT 1",
    )
    .bind(f.scope.workspace_id)
    .bind(event)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(hint, json!({"scope":scope,"seq":seq}), "{event}");
    assert_eq!(ttl_seconds, 30 * 24 * 60 * 60, "{event}");
    seq
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise public replay resources and four-batch pruning through production boundaries"
)]
async fn rust_gateway_delivers_committed_public_replay_and_maintenance_sweeps_the_backlog() {
    use axum::body::Body;
    use owlspace_server::config::PayloadStorage;
    use sha2::{Digest as _, Sha256};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url.clone(), pool).await;
    let storage = tempfile::tempdir().unwrap();
    let cluster = GatewayPair::with_config(
        url,
        SchedulerMode::External,
        Some(PayloadStorage::Local(storage.path().into())),
    )
    .await;
    let browser = owner(&f).await;
    let target = agent(&f, DeliveryPurpose::Automation).await;
    hide_human_presence(&f.pool).await;
    let mut socket = cluster.browser(&f, &browser).await;
    ready(&f,"SELECT EXISTS(SELECT 1 FROM ws_connections WHERE workspace_id=$1 AND kind='browser' AND state='open')",f.scope.workspace_id).await;

    let base = root(&f, BROWSER);
    let credential = Credential::Browser(&browser);
    let post = async |path: &str, body: Value, key, status| {
        expect(
            json_request(
                &cluster.app,
                credential,
                Method::POST,
                &format!("{base}/{path}"),
                body,
                key,
            )
            .await,
            status,
        )
        .await
    };
    let board = uid(&post("boards", json!({"name":"Replay"}), None, S::CREATED).await["id"]);
    let board_scope = format!("board:{board}");
    assert_replay_hint(&f, &mut socket, &board_scope, "board.created").await;
    let location = f.location(board, Category::Backlog).await;
    let parent = post(&format!("boards/{board}/cards"), json!({"title":"Replay Card","column_id":location.column.id,
        "expected_column_revision":location.column.expected,"expected_board_revision":location.board.expected,"position":10}), None, S::CREATED).await;
    assert_replay_hint(&f, &mut socket, &board_scope, "card.created").await;
    for (path, payload, event) in [
        (
            "labels",
            json!({"name":"Replay Label","color":"#000000"}),
            "label.created",
        ),
        (
            "milestones",
            json!({"name":"Replay Milestone"}),
            "milestone.created",
        ),
    ] {
        post(path, payload, None, S::CREATED).await;
        assert_replay_hint(&f, &mut socket, "workspace", event).await;
    }
    post(
        "saved-views",
        json!({"name":"Replay View","visibility":"shared","board_id":board,
        "definition":{"filters":{},"display":{}}}),
        None,
        S::CREATED,
    )
    .await;
    assert_replay_hint(&f, &mut socket, &board_scope, "saved_view.created").await;

    let data = b"replay file";
    let intent = post("space-files/upload-intents", json!({"path":"replay.txt","expected_revision":0,"operation_id":"replay-file",
        "declared_size_bytes":data.len(),"sha256":hex::encode(Sha256::digest(data)),"content_type":"text/plain"}), None, S::CREATED).await;
    expect(
        crate::channels::http::raw_request(
            &cluster.app,
            credential,
            Method::PUT,
            intent["upload"]["url"].as_str().unwrap(),
            Body::from(&data[..]),
            None,
            None,
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    post(
        &format!(
            "space-files/upload-intents/{}/publish",
            uid(&intent["intent_id"])
        ),
        Value::Null,
        None,
        S::OK,
    )
    .await;
    assert_replay_hint(&f, &mut socket, "workspace", "space_file.published").await;

    post("schedules", json!({"name":"Replay schedule","timing":{"kind":"interval","interval_seconds":120},"timezone":"UTC",
        "prompt":"Replay", "target_agent_ids":[target.agent_id]}), Some("replay-schedule"), S::CREATED).await;
    assert_replay_hint(&f, &mut socket, "workspace", "schedule.create").await;

    let other = uid(&post("boards", json!({"name":"Child Board"}), None, S::CREATED).await["id"]);
    assert_replay_hint(&f, &mut socket, &format!("board:{other}"), "board.created").await;
    let location = f.location(other, Category::Backlog).await;
    post(&format!("boards/{other}/cards"), json!({"title":"Cross-Board Child","column_id":location.column.id,
        "expected_column_revision":location.column.expected,"expected_board_revision":location.board.expected,
        "position":10,"parent_card_id":parent["id"]}), None, S::CREATED).await;
    let last = assert_replay_hint(&f, &mut socket, "workspace", "card.created").await;
    let expired = sqlx::query("UPDATE workspace_events SET expires_at=occurred_at + interval '1 microsecond' WHERE workspace_id=$1")
        .bind(f.scope.workspace_id).execute(&f.pool).await.unwrap().rows_affected();
    assert_eq!(expired, 9);
    let backlog = || {
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT pruned_before_seq,
        (SELECT count(*) FROM workspace_events e WHERE e.workspace_id=h.workspace_id)
        FROM workspace_event_heads h WHERE h.workspace_id=$1",
        )
        .bind(f.scope.workspace_id)
        .fetch_one(&f.pool)
    };
    cluster.jobs.run_maintenance(Some(2)).await.unwrap();
    // Maintenance returns only after its bounded slice, not after one replay batch.
    assert_eq!(backlog().await.unwrap(), (last, 0));
}

async fn wakeup(
    socket: &mut ClientSocket,
    machine: Uuid,
    target: Uuid,
    purpose: &str,
    anchor: Uuid,
) -> Value {
    let mut offer = frame(socket).await;
    while offer["type"] == "bindings_changed" {
        offer = frame(socket).await;
    }
    assert_eq!(offer["type"], "wakeup");
    assert_eq!(offer["machine_id"], json!(machine));
    assert_eq!(offer["target_agent_id"], json!(target));
    assert_eq!(offer["purpose"], purpose);
    let fields = if purpose == "work" {
        assert_eq!(offer["card_id"], json!(anchor));
        ["board_id", "card_id"]
    } else {
        assert_eq!(offer["channel_id"], json!(anchor));
        ["channel_id", "thread_epoch"]
    };
    let expected = [
        "type",
        "wire_version",
        "delivery_id",
        "attempt_generation",
        "workspace_id",
        "machine_id",
        "target_agent_id",
        "purpose",
        "claim_by",
        "folders_revision",
        "folder_keys",
        "route",
    ]
    .into_iter()
    .chain(fields)
    .collect::<std::collections::BTreeSet<_>>();
    // Compare wire keys before typed deserialization could discard unknown fields.
    assert_eq!(
        offer
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>(),
        expected
    );
    assert_eq!(offer["route"], json!({"mode":"local"}));
    offer
}

pub(crate) async fn send_frame(socket: &mut ClientSocket, message: Value) {
    socket
        .send(Message::Text(message.to_string().into()))
        .await
        .unwrap();
}

fn delivery<'a>(
    f: &Fixture,
    app: &'a Router,
    token: &'a str,
    frame: &Value,
    epoch: i64,
) -> DeliveryHttp<'a> {
    DeliveryHttp::new(
        f,
        app,
        token,
        uid(&frame["delivery_id"]),
        frame["attempt_generation"].as_i64().unwrap(),
        epoch,
    )
}

fn completion(api: &DeliveryHttp<'_>, claim: &Value) -> Value {
    let mut operation = api.fence(claim);
    operation["terminal_operation_id"] = json!(Uuid::new_v4());
    operation["outcome"] = json!("succeeded");
    operation
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn rust_gateway_reconnect_rotates_machine_epoch_and_forwards_content_free_status() {
    let Some((_db, database, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(database.clone(), pool).await;
    let owner = owner(&f).await;
    let (machine, transport) = enroll(&f, &owner).await;
    let (agent, credential, version) = register(&f, &owner, machine).await;
    let mut gateway = GatewayPair::with_config(database, SchedulerMode::Internal, None).await;
    let (mut socket, epoch) = gateway.machine(&f, &transport).await;
    let (card, id) = reserved(&f, agent).await;
    gateway.start_drain();
    let offered = wakeup(&mut socket, machine, agent, "work", card.id).await;
    assert_eq!(offered["delivery_id"], json!(id));
    send_frame(&mut socket,json!({"type":"receipt","delivery_id":id,"attempt_generation":offered["attempt_generation"]})).await;
    ready(&f,"SELECT EXISTS(SELECT 1 FROM deliveries WHERE id=$1 AND state='receipted' AND receipted_at IS NOT NULL)",id).await;
    let old = delivery(&f, &gateway.app, &credential, &offered, epoch);
    let claim = old.claim(version, S::OK).await;
    let (mut new_socket, fresh_epoch) = gateway.machine(&f, &transport).await;
    assert_eq!(fresh_epoch, epoch + 1);
    assert_eq!(
        old.claim(version, S::CONFLICT).await["code"],
        "stale_delivery"
    );
    for (operation, body) in [
        ("renew", old.fence(&claim)),
        ("report", old.fence(&claim)),
        ("complete", completion(&old, &claim)),
    ] {
        assert_eq!(
            old.post(operation, body, S::CONFLICT).await["code"],
            "stale_delivery"
        );
    }
    let active = delivery(&f, &gateway.app, &credential, &offered, fresh_epoch);
    let recovered = active
        .post(
            "reconcile",
            json!({"attempt_generation":active.attempt}),
            S::OK,
        )
        .await;
    assert_eq!(recovered["status"], "held_by_caller");
    for field in ["claim_generation", "run_fence", "lease_until"] {
        assert_eq!(recovered[field], claim[field]);
    }
    assert_eq!(active.input(&recovered, None, S::OK).await, claim["input"]);
    assert_eq!(
        active.post("renew", active.fence(&recovered), S::OK).await["run_fence"],
        claim["run_fence"]
    );
    assert_local_pong(&mut new_socket).await;

    let clean = "SELECT EXISTS(SELECT 1 FROM deliveries WHERE id=$1 AND status_dirty_generation=status_notified_generation)";
    ready(&f, clean, id).await;
    hide_human_presence(&f.pool).await;
    let mut browser = gateway.browser(&f, &owner).await;
    ready(&f,"SELECT EXISTS(SELECT 1 FROM ws_connections WHERE account_id=$1 AND kind='browser' AND state='open')",f.owner).await;
    active
        .post("report", active.fence(&recovered), S::NO_CONTENT)
        .await;
    active
        .post("report", active.fence(&recovered), S::NO_CONTENT)
        .await;
    assert_eq!(frame(&mut browser).await, json!({"scope":"workspace"}));
    ready(&f, clean, id).await;
    browser.send(Message::Text("ping".into())).await.unwrap();
    let frame = next_frame(&mut browser).await;
    let pong = Message::Text("pong".into());
    if frame != pong {
        // A concurrent sweep can publish the two report generations separately.
        assert_eq!(
            serde_json::from_str::<Value>(frame.to_text().unwrap()).unwrap(),
            json!({"scope":"workspace"})
        );
        assert_eq!(next_frame(&mut browser).await, pong);
    }
    let done = active
        .post("complete", completion(&active, &recovered), S::OK)
        .await;
    assert_eq!(done, json!({"outcome":"succeeded"}));
}

pub(super) async fn assert_presence(
    app: &Router,
    binding: &str,
    agent: Uuid,
    readers: &[(&Browser, &str)],
) {
    let list = format!("{binding}/agents");
    let detail = format!("{list}/{agent}");
    for &(reader, status) in readers {
        for (endpoint, pointer) in [
            (binding, "/agents/0/presence"),
            (&list, "/0/presence"),
            (&detail, "/presence"),
        ] {
            let response = expect(
                call(app, Method::GET, endpoint, Value::Null, Some(reader)).await,
                S::OK,
            )
            .await;
            assert_eq!(
                response.pointer(pointer).and_then(Value::as_str),
                Some(status),
                "{endpoint}"
            );
        }
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn rust_gateway_deferred_attention_parks_and_reoffers_after_completion() {
    let Some((_db, database, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(database.clone(), pool).await;
    let owner = owner(&f).await;
    let (machine, transport) = enroll(&f, &owner).await;
    let (agent, credential, binding) = register(&f, &owner, machine).await;
    let binding_path = format!("{}/machines/{machine}", root(&f, BROWSER));
    let mut gateway = GatewayPair::with_config(database, SchedulerMode::Internal, None).await;
    assert_presence(&gateway.app, &binding_path, agent, &[(&owner, "offline")]).await;
    let (mut socket, epoch) = gateway.machine(&f, &transport).await;
    gateway.start_drain();
    let browser = root(&f, BROWSER);
    let channel = channel(&f, Kind::Private, "Private Channel Title").await;
    let path = format!("{browser}/channels/{}", channel.id);
    let call = |method, path, body| {
        json_request(
            &gateway.app,
            Credential::Browser(&owner),
            method,
            path,
            body,
            None,
        )
    };
    let membership = format!("{path}/members/agent/{agent}");
    expect(
        call(Method::PUT, &membership, json!({"role":"member"})).await,
        S::NO_CONTENT,
    )
    .await;
    let messages = format!("{path}/messages");
    let post = |text| {
        call(
            Method::POST,
            &messages,
            json!({"expected_thread_epoch":1,"body":text,"mentioned_agent_ids":[agent]}),
        )
    };
    let first = expect(post("Private blocker contents").await, S::CREATED).await;
    let blocker = wakeup(&mut socket, machine, agent, "attention", channel.id).await;
    let active = delivery(&f, &gateway.app, &credential, &blocker, epoch);
    let held = active.claim(binding, S::OK).await;
    assert_eq!(held["input"]["trigger_ref"]["id"], first["message"]["id"]);

    let (viewer, viewer_info) = session(
        crate::common::auth::call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("dispatch-presence-viewer@example.test"),
            None,
        )
        .await,
    )
    .await;
    let private_presence = [(&owner, "busy"), (&viewer, "online")];
    assert_presence(&gateway.app, &binding_path, agent, &private_presence).await;
    let board = f.board("Related cards").await;
    let linked = f.create(human(f.owner), board, "Related Card").await;
    expect(call(Method::POST, &messages, json!({"expected_thread_epoch":1,"body":"Private deferred contents","mentioned_agent_ids":[agent],"card_ids":[linked.id]})).await, S::CREATED).await;
    let pending = wakeup(&mut socket, machine, agent, "attention", channel.id).await;
    let id = uid(&pending["delivery_id"]);
    send_frame(&mut socket,json!({"type":"not_accepted","folders_revision":0,"reason":"deferred","delivery_id":id,"attempt_generation":pending["attempt_generation"],"blocker_delivery_id":blocker["delivery_id"],"blocker_claim_generation":held["claim_generation"]})).await;
    ready(&f,"SELECT EXISTS(SELECT 1 FROM deliveries WHERE id=$1 AND state='parked' AND retry_at IS NULL AND claim_by IS NULL)",id).await;
    let blocker_key: (Uuid,Uuid) = sqlx::query_as("SELECT parked_blocker_delivery_id,parked_blocker_claim_generation FROM deliveries WHERE id=$1").bind(id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(
        blocker_key,
        (uid(&blocker["delivery_id"]), uid(&held["claim_generation"]))
    );
    active
        .post("complete", completion(&active, &held), S::OK)
        .await;
    let fresh = wakeup(&mut socket, machine, agent, "attention", channel.id).await;
    assert_eq!(fresh["delivery_id"], json!(id));
    assert_eq!(
        fresh["attempt_generation"],
        pending["attempt_generation"].as_i64().unwrap() + 1
    );
    let previous = uid(&blocker["delivery_id"]);
    let clean = "SELECT EXISTS(SELECT 1 FROM deliveries WHERE id=$1 AND status_dirty_generation=status_notified_generation)";
    ready(&f, clean, previous).await;
    hide_human_presence(&f.pool).await;
    let mut authorized = gateway.browser(&f, &owner).await;
    let mut unauthorized = gateway.browser(&f, &viewer).await;
    let open = "SELECT EXISTS(SELECT 1 FROM ws_connections WHERE account_id=$1 AND kind='browser' AND state='open')";
    ready(&f, open, f.owner).await;
    ready(&f, open, uid(&viewer_info["account_id"])).await;
    let api = delivery(&f, &gateway.app, &credential, &fresh, epoch);
    let turn = api.claim(binding, S::OK).await;
    assert_eq!(frame(&mut authorized).await, json!({"scope":"workspace"}));
    ready(&f, clean, id).await;
    assert_local_pong(&mut unauthorized).await;
    assert_eq!(
        turn["input"]["messages"][0]["body"],
        "Private deferred contents"
    );
    let trigger = &turn["input"]["trigger_ref"];
    assert_eq!(trigger["id"], turn["input"]["messages"][0]["id"]);
    let message = &turn["input"]["messages"][0];
    assert_eq!(trigger["revision"], message["revision"]);
    assert!(trigger.get("body").is_none());
    assert_eq!(message["linked_cards"][0]["card_id"], json!(linked.id));
    assert_eq!(message["link_locations"][0]["card_id"], json!(linked.id));
    api.post("complete", completion(&api, &turn), S::OK).await;
    assert_eq!(frame(&mut authorized).await, json!({"scope":"workspace"}));
    ready(&f, clean, id).await;
    assert_local_pong(&mut unauthorized).await;

    let dm_path = format!("{browser}/agent-dms/{agent}");
    let dm = expect(call(Method::PUT, &dm_path, Value::Null).await, S::OK).await;
    let dm = uid(&dm["id"]);
    let dm_messages = format!("{browser}/channels/{dm}/messages");
    expect(
        call(
            Method::POST,
            &dm_messages,
            json!({"expected_thread_epoch":1,"body":"Private DM contents"}),
        )
        .await,
        S::CREATED,
    )
    .await;
    let offered = wakeup(&mut socket, machine, agent, "attention", dm).await;
    let api = delivery(&f, &gateway.app, &credential, &offered, epoch);
    let claim = api.claim(binding, S::OK).await;
    assert_eq!(claim["input"]["messages"][0]["body"], "Private DM contents");
    assert_presence(&gateway.app, &binding_path, agent, &private_presence).await;
    api.post("complete", completion(&api, &claim), S::OK).await;
    expect(
        call(
            Method::POST,
            &dm_messages,
            json!({"expected_thread_epoch":1,"body":"Private DM retry"}),
        )
        .await,
        S::CREATED,
    )
    .await;
    let offered = wakeup(&mut socket, machine, agent, "attention", dm).await;
    let id = uid(&offered["delivery_id"]);
    send_frame(&mut socket,json!({"type":"not_accepted","folders_revision":0,"reason":"capacity","delivery_id":id,"attempt_generation":offered["attempt_generation"]})).await;
    ready(
        &f,
        "SELECT EXISTS(SELECT 1 FROM deliveries WHERE id=$1 AND reason='capacity')",
        id,
    )
    .await;
    let credential_path = format!("{binding_path}/agents/{agent}/credential");
    expect(
        crate::common::auth::call(
            &gateway.app,
            Method::DELETE,
            &credential_path,
            Value::Null,
            Some(&owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert_presence(
        &gateway.app,
        &binding_path,
        agent,
        &[(&owner, "online"), (&viewer, "online")],
    )
    .await;
    let eligibility = expect(
        call(
            Method::GET,
            &format!("{binding_path}/agents/{agent}"),
            Value::Null,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(eligibility["credential_active"], false);
    assert_eq!(eligibility["owner_can_write"], true);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn rust_gateway_dm_retry_paginates_fixed_input_and_hints_only_authorized_readers() {
    use super::retry::{activities, retry};
    let Some((_db, database, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(database.clone(), pool).await;
    let owner = owner(&f).await;
    let owner_auth = Credential::Browser(&owner);
    let (other, other_info) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("dm-retry-other@example.test"),
            None,
        )
        .await,
    )
    .await;
    let (machine, transport) = enroll(&f, &owner).await;
    let (agent, agent_bearer, binding) = register(&f, &owner, machine).await;
    let mut gateway = GatewayPair::with_config(database, SchedulerMode::Internal, None).await;
    let (mut socket, epoch) = gateway.machine(&f, &transport).await;
    let browser_root = root(&f, BROWSER);
    let opened = expect(
        json_request(
            &gateway.app,
            owner_auth,
            Method::PUT,
            &format!("{browser_root}/agent-dms/{agent}"),
            Value::Null,
            None,
        )
        .await,
        S::OK,
    )
    .await;
    let dm = uid(&opened["id"]);
    let path = format!("{browser_root}/channels/{dm}");
    let messages = format!("{path}/messages");
    let post = |body: String| {
        json_request(
            &gateway.app,
            owner_auth,
            Method::POST,
            &messages,
            json!({"expected_thread_epoch":1,"body":body}),
            None,
        )
    };
    for index in 1..=26 {
        expect(post(format!("Original message {index}")).await, S::CREATED).await;
    }
    let pending = activities(&gateway.app, owner_auth, &path).await;
    assert_eq!(pending[0]["status"], "thinking");
    let parent = uid(&pending[0]["delivery_id"]);
    let wake = gateway.worker.as_ref().unwrap().wake_coordinator();
    gateway.start_drain();
    let offer = wakeup(&mut socket, machine, agent, "attention", dm).await;
    assert_eq!(offer["delivery_id"], json!(parent));
    assert_eq!(
        activities(&gateway.app, owner_auth, &path).await[0]["status"],
        "thinking"
    );
    send_frame(&mut socket, json!({"type":"receipt","delivery_id":parent,"attempt_generation":offer["attempt_generation"]})).await;
    ready(&f,"SELECT EXISTS(SELECT 1 FROM deliveries WHERE id=$1 AND state='receipted' AND status_dirty_generation=status_notified_generation)",parent).await;
    assert_eq!(
        activities(&gateway.app, owner_auth, &path).await[0]["status"],
        "thinking"
    );
    hide_human_presence(&f.pool).await;
    let mut authorized = gateway.browser(&f, &owner).await;
    let mut unauthorized = gateway.browser(&f, &other).await;
    let open = "SELECT EXISTS(SELECT 1 FROM ws_connections WHERE account_id=$1 AND kind='browser' AND state='open')";
    ready(&f, open, f.owner).await;
    ready(&f, open, uid(&other_info["account_id"])).await;
    let api = delivery(&f, &gateway.app, &agent_bearer, &offer, epoch);
    let claim = api.claim(binding, S::OK).await;
    assert_eq!(claim["input"]["from_seq"], 0);
    assert_eq!(claim["input"]["to_seq"], 26);
    await_workspace_hint(&mut authorized).await;
    let clean = "SELECT EXISTS(SELECT 1 FROM deliveries WHERE id=$1 AND status_dirty_generation=status_notified_generation)";
    ready(&f, clean, parent).await;
    assert_local_pong(&mut unauthorized).await;
    assert_eq!(
        activities(&gateway.app, owner_auth, &path).await[0]["status"],
        "thinking"
    );

    sqlx::query(
        "UPDATE deliveries SET lease_until=clock_timestamp()-interval '1 second' WHERE id=$1",
    )
    .bind(parent)
    .execute(&f.pool)
    .await
    .unwrap();
    wake.arm_earlier(time::OffsetDateTime::now_utc());
    await_workspace_hint(&mut authorized).await;
    ready(&f, "SELECT EXISTS(SELECT 1 FROM deliveries WHERE id=$1 AND state='failed' AND status_dirty_generation=status_notified_generation)",parent).await;
    assert_local_pong(&mut unauthorized).await;
    let failed = activities(&gateway.app, owner_auth, &path).await;
    assert_eq!(failed[0]["status"], "failed");
    assert_eq!(failed[0]["reason"], "execution_lease_expired");
    socket.close(None).await.unwrap();
    ready(
        &f,
        "SELECT NOT EXISTS(SELECT 1 FROM ws_connections WHERE connection_epoch=$1 AND state='open')",
        epoch,
    )
    .await;

    let accepted = retry(
        &gateway.app,
        owner_auth,
        &path,
        parent,
        Some("fixed-dm-retry"),
    )
    .await;
    assert!(accepted.headers().contains_key("x-owlspace-next-wake-at"));
    let child = uid(&expect(accepted, S::ACCEPTED).await["delivery_id"]);
    await_workspace_hint(&mut authorized).await;
    ready(&f, clean, child).await;
    assert_local_pong(&mut unauthorized).await;
    assert_eq!(
        activities(&gateway.app, owner_auth, &path).await[0]["delivery_id"],
        json!(child)
    );
    let final_message = expect(
        json_request(
            &gateway.app,
            owner_auth,
            Method::POST,
            &messages,
            json!({"expected_thread_epoch":1,"body":"Separate new input"}),
            None,
        )
        .await,
        S::CREATED,
    )
    .await;
    let final_seq = final_message["message"]["seq"].as_i64().unwrap();
    assert_eq!(count(&f, dm).await, 3);
    let independent: Uuid = sqlx::query_scalar("SELECT id FROM deliveries WHERE channel_id=$1 AND state='pending' AND retry_of_delivery_id IS NULL").bind(dm).fetch_one(&f.pool).await.unwrap();
    let (mut socket, epoch) = gateway.machine(&f, &transport).await;
    let first = wakeup(&mut socket, machine, agent, "attention", dm).await;
    let second = wakeup(&mut socket, machine, agent, "attention", dm).await;
    let (fixed, fresh) = if first["delivery_id"] == json!(child) {
        (first, second)
    } else {
        (second, first)
    };
    assert_eq!(fresh["delivery_id"], json!(independent));
    assert_eq!(fixed["delivery_id"], json!(child));
    let fresh = delivery(&f, &gateway.app, &agent_bearer, &fresh, epoch);
    let turn = fresh.claim(binding, S::OK).await;
    assert_eq!(turn["input"]["from_seq"], 26);
    assert_eq!(turn["input"]["messages"][0]["body"], "Separate new input");
    fresh
        .post("complete", completion(&fresh, &turn), S::OK)
        .await;
    let fixed = delivery(&f, &gateway.app, &agent_bearer, &fixed, epoch);
    let turn = fixed.claim(binding, S::OK).await;
    assert_eq!(turn["input"]["from_seq"], 0);
    assert_eq!(turn["input"]["to_seq"], 26);
    assert_eq!(turn["input"]["messages"].as_array().unwrap().len(), 24);
    let after = turn["input"]["omitted_after_seq"].as_i64().unwrap();
    let remaining = fixed.input(&turn, Some(after), S::OK).await;
    assert_eq!(remaining["messages"].as_array().unwrap().len(), 2);
    let cursor: i64 = sqlx::query_scalar(
        "SELECT position_seq FROM channel_read_cursors WHERE channel_id=$1 AND agent_id=$2",
    )
    .bind(dm)
    .bind(agent)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(cursor, final_seq);
    fixed
        .post("complete", completion(&fixed, &turn), S::OK)
        .await;
    await_workspace_hint(&mut authorized).await;
    ready(&f, clean, child).await;
    assert_local_pong(&mut unauthorized).await;
    assert_eq!(activities(&gateway.app, owner_auth, &path).await, json!([]));
    let replay = retry(
        &gateway.app,
        owner_auth,
        &path,
        parent,
        Some("fixed-dm-retry"),
    )
    .await;
    assert!(replay.headers().contains_key("x-owlspace-next-wake-at"));
    assert_eq!(
        expect(replay, S::ACCEPTED).await["delivery_id"],
        json!(child)
    );
}

async fn await_workspace_hint(socket: &mut ClientSocket) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if frame(socket).await == json!({"scope":"workspace"}) {
                break;
            }
        }
    })
    .await
    .expect("expected content-free workspace hint");
}
