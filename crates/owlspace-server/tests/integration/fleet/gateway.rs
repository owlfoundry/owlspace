use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU16, Ordering},
};

use axum::{Json, extract::State, response::IntoResponse, routing::post};
use futures_util::{SinkExt as _, StreamExt as _};
use owlspace_server::authority::{InviteBounds, InviteMint, InviteScope};
use time::format_description::well_known::Rfc3339;
use tokio::{net::TcpListener, task::JoinHandle};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest as _},
};

use super::*;

#[derive(Clone)]
struct Callback {
    pool: PgPool,
    kick: Arc<AtomicU16>,
    push: Arc<AtomicU16>,
    kicks: Arc<Mutex<Vec<Value>>>,
    pushes: Arc<Mutex<Vec<Value>>>,
    browser_hints: Arc<Mutex<Vec<Value>>>,
}

impl Callback {
    async fn start(pool: &PgPool) -> (Self, String, JoinHandle<()>) {
        let state = Self {
            pool: pool.clone(),
            kick: Arc::new(AtomicU16::new(200)),
            push: Arc::new(AtomicU16::new(200)),
            kicks: Arc::default(),
            pushes: Arc::default(),
            browser_hints: Arc::default(),
        };
        let router = Router::new()
            .route("/internal/ws/kick", post(receive_kick))
            .route("/internal/ws/push", post(receive_push))
            .with_state(state.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async {
            axum::serve(listener, router).await.unwrap();
        });
        (state, url, task)
    }
}

async fn receive_kick(
    State(state): State<Callback>,
    headers: axum::http::HeaderMap,
    Json(input): Json<Value>,
) -> Response {
    callback(state, headers, input, false).await
}

async fn receive_push(
    State(state): State<Callback>,
    headers: axum::http::HeaderMap,
    Json(input): Json<Value>,
) -> Response {
    callback(state, headers, input, true).await
}

async fn callback(
    state: Callback,
    headers: axum::http::HeaderMap,
    input: Value,
    push: bool,
) -> Response {
    assert_eq!(
        headers[header::AUTHORIZATION].to_str().unwrap(),
        format!("Bearer {MAINTENANCE_KEY}")
    );
    if push && input["kind"] == "browser" {
        // Presence hints are best effort and can legitimately overlap later carrier changes.
        state.browser_hints.lock().unwrap().push(input);
        return Json(json!({"delivered": 1})).into_response();
    }
    // Durable Gateway attempts must release their claim transaction before making the callback.
    sqlx::query(
        "SELECT connection_epoch FROM ws_connections WHERE connection_epoch = $1 FOR UPDATE NOWAIT",
    )
    .bind(epoch(&input))
    .execute(&state.pool)
    .await
    .unwrap();
    let (status, requests) = if push {
        (&state.push, &state.pushes)
    } else {
        (&state.kick, &state.kicks)
    };
    requests.lock().unwrap().push(input);
    match status.load(Ordering::SeqCst) {
        200 => Json(json!({"delivered": 1})).into_response(),
        410 => (S::GONE, Json(json!({"reason":"epoch_mismatch"}))).into_response(),
        _ => (
            S::SERVICE_UNAVAILABLE,
            Json(json!({"reason":"pending_open"})),
        )
            .into_response(),
    }
}

fn epoch(carrier: &Value) -> i64 {
    carrier["epoch"].as_i64().unwrap()
}

fn assert_binding_push(callback: &Callback, carrier: &Value, version: i64) {
    let pushes = std::mem::take(&mut *callback.pushes.lock().unwrap());
    let [push] = pushes.as_slice() else {
        panic!("expected one binding push, got {pushes:?}");
    };
    assert_eq!(epoch(push), epoch(carrier));
    assert_eq!(
        push["frame"],
        json!({"type":"bindings_changed","binding_version":version})
    );
}

async fn browser_reservation(
    f: &Fixture,
    browser: &Browser,
    workspace_id: Uuid,
    origin: &str,
    key: Option<&str>,
) -> Response {
    let mut request = Request::post("/internal/ws/auth")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ORIGIN, origin)
        .header(header::COOKIE, &browser.cookie);
    if let Some(key) = key {
        request = request.header(header::AUTHORIZATION, format!("Bearer {key}"));
    }
    f.app
        .clone()
        .oneshot(
            request
                .body(Body::from(
                    json!({"kind":"browser","workspace_id":workspace_id,
        "gateway_url":"http://untrusted.example.invalid"})
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn reserve_browser(f: &Fixture, browser: &Browser, scope: WorkspaceScope) -> Value {
    let response = browser_reservation(
        f,
        browser,
        scope.workspace_id,
        browser::ORIGIN,
        Some(MAINTENANCE_KEY),
    )
    .await;
    assert!(response.headers().contains_key(NEXT_WAKE_AT_HEADER));
    expect(response, S::OK).await
}

async fn event(app: &Router, carrier: &Value, value: &'static str, status: S) {
    expect(
        carrier_event(app, carrier, json!({"type": value})).await,
        status,
    )
    .await;
}

async fn tick(f: &Fixture) -> Value {
    expect(
        transport(
            &f.app,
            Method::POST,
            "/internal/jobs/tick",
            json!({}),
            Some(MAINTENANCE_KEY),
        )
        .await,
        S::OK,
    )
    .await
}

async fn kicked(pool: &PgPool, carrier: &Value) -> bool {
    sqlx::query_scalar(
        "SELECT kick_requested_at IS NOT NULL FROM ws_connections WHERE connection_epoch = $1",
    )
    .bind(epoch(carrier))
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn set_role(f: &Fixture, account: Uuid, role: OrgRole) {
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_organization_member(
            &mut tx,
            f.caller,
            f.scope.organization_id,
            account,
            Some(role),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn browser_sessions_reserve_local_or_tagged_recipients_and_kick_inline() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (callback, trusted_url, server) = Callback::start(&pool).await;
    let f = fleet_fixture(url, &pool, trusted_url.clone()).await;
    let scope = additional_workspace(&f, "ws-private", DefaultAccess::None).await;
    let admin = signup_without_workspace_membership(&f, "socket-admin@example.test").await;
    let account = admin.caller.account_id;
    let reserve =
        |browser, origin, key| browser_reservation(&f, browser, scope.workspace_id, origin, key);
    expect(
        reserve(&f.owner, browser::ORIGIN, None).await,
        S::UNAUTHORIZED,
    )
    .await;
    expect(
        reserve(
            &f.owner,
            "https://wrong.example.test",
            Some(MAINTENANCE_KEY),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    expect(
        reserve(&admin.owner, browser::ORIGIN, Some(MAINTENANCE_KEY)).await,
        S::FORBIDDEN,
    )
    .await;

    let local = reserve_browser(&f, &f.owner, scope).await;
    let pending_tab = reserve_browser(&f, &f.owner, scope).await;
    assert!(epoch(&pending_tab) > epoch(&local));
    let row: (Uuid, Uuid, String, String, Uuid) = sqlx::query_as(
        "SELECT organization_id, workspace_id, principal_id, gateway_url, bff_session_id
        FROM ws_connections WHERE connection_epoch = $1",
    )
    .bind(epoch(&local))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((row.0, row.1), (scope.organization_id, scope.workspace_id));
    assert_eq!(row.3, format!("{trusted_url}/"));
    let member: Uuid = sqlx::query_scalar(
        "SELECT id FROM members WHERE (organization_id, workspace_id, account_id) = ($1, $2, $3)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(f.caller.account_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(row.2, member.to_string());
    event(&f.app, &local, "ws_open", S::NO_CONTENT).await;
    event(&f.app, &local, "ws_open", S::NO_CONTENT).await;

    set_role(&f, account, OrgRole::Admin).await;
    let tagged = reserve_browser(&f, &admin.owner, scope).await;
    assert_eq!(tagged["principal_id"], format!("account:{account}"));
    assert_no_local_member(&pool, scope, account).await;
    event(&f.app, &tagged, "ws_open", S::NO_CONTENT).await;
    set_role(&f, account, OrgRole::Member).await;
    assert!(kicked(&pool, &tagged).await);
    assert!(!kicked(&pool, &local).await);
    event(&f.app, &tagged, "ws_open", S::GONE).await;

    set_role(&f, account, OrgRole::Admin).await;
    let before_invite = reserve_browser(&f, &admin.owner, scope).await;
    assert_eq!(before_invite["principal_id"], format!("account:{account}"));
    event(&f.app, &before_invite, "ws_open", S::NO_CONTENT).await;
    let mut tx = f.auth.begin().await.unwrap();
    let invite = f
        .auth
        .authority()
        .mint_invite(
            &mut tx,
            f.caller,
            InviteMint {
                scope: InviteScope::Workspace(scope),
                role: WorkspaceRole::Viewer,
                bounds: InviteBounds {
                    max_uses: Some(1),
                    expires_at: None,
                },
                idempotency_key: "retag-browser",
            },
        )
        .await
        .unwrap()
        .token
        .unwrap();
    tx.commit().await.unwrap();
    let accepted = call(
        &f.app,
        Method::POST,
        &format!("{BROWSER}/auth/invite"),
        json!({"token": invite}),
        Some(&admin.owner),
    )
    .await;
    assert!(accepted.headers().contains_key(NEXT_WAKE_AT_HEADER));
    expect(accepted, S::NO_CONTENT).await;
    assert!(kicked(&pool, &before_invite).await);
    let former_member = reserve_browser(&f, &admin.owner, scope).await;
    assert!(
        former_member["principal_id"]
            .as_str()
            .unwrap()
            .parse::<Uuid>()
            .is_ok()
    );
    event(&f.app, &former_member, "ws_open", S::NO_CONTENT).await;
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_member(&mut tx, f.caller, scope, account, None)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(kicked(&pool, &former_member).await);

    set_role(&f, account, OrgRole::Admin).await;
    let about_to_disable = reserve_browser(&f, &admin.owner, scope).await;
    let disabled = call(
        &f.app,
        Method::POST,
        &format!("{BROWSER}/accounts/{account}/disable"),
        json!({"expected_revision":1}),
        Some(&f.owner),
    )
    .await;
    assert!(disabled.headers().contains_key(NEXT_WAKE_AT_HEADER));
    expect(disabled, S::NO_CONTENT).await;
    assert!(kicked(&pool, &about_to_disable).await);
    event(&f.app, &about_to_disable, "ws_open", S::GONE).await;

    let logged_out = call(
        &f.app,
        Method::DELETE,
        &format!("{BROWSER}/auth/session"),
        Value::Null,
        Some(&f.owner),
    )
    .await;
    assert!(logged_out.headers().contains_key(NEXT_WAKE_AT_HEADER));
    expect(logged_out, S::NO_CONTENT).await;
    assert!(kicked(&pool, &pending_tab).await);
    assert!(kicked(&pool, &local).await);
    event(&f.app, &pending_tab, "ws_open", S::GONE).await;

    callback.kick.store(503, Ordering::SeqCst);
    let retry = tick(&f).await;
    assert_eq!(retry["processed"], 6);
    assert!(retry["next_wake_at"].as_str().is_some());
    let failed: i64 = sqlx::query_scalar("SELECT count(*) FROM ws_connections WHERE kick_lease_until IS NULL AND kick_retry_at > statement_timestamp()")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(failed, 6);
    sqlx::query("UPDATE ws_connections SET kick_retry_at = statement_timestamp() WHERE kick_requested_at IS NOT NULL")
        .execute(&pool).await.unwrap();
    callback.kick.store(200, Ordering::SeqCst);
    assert_eq!(
        tick(&f).await,
        json!({"processed": 6, "next_wake_at": null})
    );
    assert_eq!(callback.kicks.lock().unwrap().len(), 12);
    assert!(callback.pushes.lock().unwrap().is_empty());
    event(&f.app, &local, "ws_closed", S::NO_CONTENT).await;
    event(&f.app, &local, "ws_closed", S::NO_CONTENT).await;
    server.abort();
}

#[tokio::test]
async fn expiry_batch_skips_a_locked_oldest_carrier() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (callback, trusted_url, server) = Callback::start(&pool).await;
    callback.kick.store(503, Ordering::SeqCst);
    let f = fleet_fixture(url, &pool, trusted_url).await;
    let oldest = reserve_browser(&f, &f.owner, f.scope).await;
    let ready = reserve_browser(&f, &f.owner, f.scope).await;
    assert!(epoch(&oldest) < epoch(&ready));
    // Equal deadlines put the lower epoch first.
    sqlx::query("UPDATE ws_connections SET pending_expires_at = statement_timestamp() - interval '1 minute' WHERE connection_epoch IN ($1, $2)")
        .bind(epoch(&oldest)).bind(epoch(&ready)).execute(&pool).await.unwrap();
    let mut lock = pool.begin().await.unwrap();
    sqlx::query(
        "SELECT connection_epoch FROM ws_connections WHERE connection_epoch = $1 FOR UPDATE",
    )
    .bind(epoch(&oldest))
    .execute(&mut *lock)
    .await
    .unwrap();
    let run = || async {
        let response = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            transport(
                &f.app,
                Method::POST,
                "/internal/jobs/tick",
                json!({"max_batch_size":1}),
                Some(MAINTENANCE_KEY),
            ),
        )
        .await
        .expect("carrier expiry must not wait for a contended row");
        expect(response, S::OK).await
    };
    assert_eq!(run().await["processed"], 2);
    assert!(!kicked(&pool, &oldest).await);
    assert!(kicked(&pool, &ready).await);
    lock.rollback().await.unwrap();
    assert_eq!(run().await["processed"], 2);
    assert!(kicked(&pool, &oldest).await);
    server.abort();
}

// Tests about other Workspace hints hide presence so asynchronous carrier hints cannot be
// mistaken for the resource invalidations they assert. Phase A tests exercise presence directly.
pub(crate) async fn hide_human_presence(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO notification_preferences (account_id, appear_offline)
        SELECT id, true FROM accounts ON CONFLICT (account_id) DO UPDATE SET appear_offline = true",
    )
    .execute(pool)
    .await
    .unwrap();
}

pub(crate) type ClientSocket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

pub(crate) async fn connect_browser(url: &str, browser: &Browser) -> ClientSocket {
    let mut request = url.into_client_request().unwrap();
    request
        .headers_mut()
        .insert(header::COOKIE, browser.cookie.parse().unwrap());
    request
        .headers_mut()
        .insert(header::ORIGIN, browser::ORIGIN.parse().unwrap());
    connect_async(request).await.unwrap().0
}

pub(crate) async fn next_frame(socket: &mut ClientSocket) -> Message {
    tokio::time::timeout(std::time::Duration::from_secs(3), socket.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}

pub(crate) async fn assert_local_pong(socket: &mut ClientSocket) {
    socket.send(Message::Text("ping".into())).await.unwrap();
    assert_eq!(next_frame(socket).await, Message::Text("pong".into()));
}

#[tokio::test]
async fn browser_fanout_filters_logged_out_epochs_before_the_kick_runs() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let all = owlspace_server::ServerBuilder::single_organization(ServerConfig {
        mode: ServerMode::All,
        database_url: Some(secret(url)),
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        ..ServerConfig::default()
    })
    .build_server()
    .await
    .unwrap();
    let (app, jobs) = (all.router, all.jobs.unwrap());
    let (organization_id, workspace_id) =
        sqlx::query_as("SELECT id, default_workspace_id FROM organizations WHERE kind = 'fixed'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let scope = WorkspaceScope {
        organization_id,
        workspace_id,
    };
    let recipient: Uuid = sqlx::query_scalar(
        "SELECT id FROM members WHERE (organization_id, workspace_id) = ($1, $2)",
    )
    .bind(organization_id)
    .bind(workspace_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let (old, _) = login(&app, "owner@example.test", PASSWORD).await;
    let (active, _) = login(&app, "owner@example.test", PASSWORD).await;
    hide_human_presence(&pool).await;
    let listen = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socket_url = format!(
        "ws://{}/api/browser/ws?workspace_id={workspace_id}",
        listen.local_addr().unwrap()
    );
    let service = app.clone();
    let server = tokio::spawn(async { axum::serve(listen, service).await.unwrap() });
    let mut old_socket = connect_browser(&socket_url, &old).await;
    let mut active_socket = connect_browser(&socket_url, &active).await;
    // Pong proves both upgrades finished. Leave the scheduler stopped to delay the kick.
    for socket in [&mut old_socket, &mut active_socket] {
        assert_local_pong(socket).await;
    }
    expect(
        call(
            &app,
            Method::DELETE,
            &format!("{BROWSER}/auth/session"),
            Value::Null,
            Some(&old),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM ws_connections WHERE kick_requested_at IS NOT NULL"
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        1
    );
    let hint = owlspace_types::BrowserWsHint {
        scope: "workspace:members".into(),
        seq: Some(42),
    };
    assert_eq!(
        jobs.push_browser_hint(scope, vec![recipient.to_string()], hint.clone())
            .await
            .unwrap(),
        1
    );
    let frame = next_frame(&mut active_socket).await;
    assert_eq!(
        serde_json::from_str::<Value>(frame.to_text().unwrap()).unwrap(),
        serde_json::to_value(hint).unwrap()
    );
    let account: Uuid = sqlx::query_scalar("SELECT account_id FROM members WHERE id = $1")
        .bind(recipient)
        .fetch_one(&pool)
        .await
        .unwrap();
    owlspace_server::inbox::hint(&jobs, scope, account).await;
    let frame = next_frame(&mut active_socket).await;
    assert_eq!(
        serde_json::from_str::<Value>(frame.to_text().unwrap()).unwrap(),
        json!({"scope":"inbox"})
    );
    assert_local_pong(&mut old_socket).await;
    server.abort();
}

#[tokio::test]
async fn inbox_hint_reaches_an_org_admin_without_a_local_member_and_no_other_account() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let built = owlspace_server::ServerBuilder::single_organization(ServerConfig {
        mode: ServerMode::All,
        database_url: Some(secret(url)),
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        auth_local_signup_enabled: true,
        ..ServerConfig::default()
    })
    .build_server()
    .await
    .unwrap();
    let (app, jobs) = (built.router, built.jobs.unwrap());
    let (owner, view) = login(&app, "owner@example.test", PASSWORD).await;
    let account = id(&view, "account_id");
    let (other, _) = session(
        call(
            &app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("other@example.test"),
            None,
        )
        .await,
    )
    .await;
    let organization_id = sqlx::query_scalar("SELECT id FROM organizations")
        .fetch_one(&pool)
        .await
        .unwrap();
    let workspace_id = Uuid::new_v4();
    sqlx::query("INSERT INTO workspaces (organization_id, id, name, default_access) VALUES ($1, $2, 'Read-only', 'read')")
        .bind(organization_id).bind(workspace_id).execute(&pool).await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let socket_url = format!(
        "ws://{}/api/browser/ws?workspace_id={workspace_id}",
        listener.local_addr().unwrap()
    );
    let server = tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
    hide_human_presence(&pool).await;
    let mut owner_socket = connect_browser(&socket_url, &owner).await;
    assert_local_pong(&mut owner_socket).await;
    let mut other_socket = connect_browser(&socket_url, &other).await;
    assert_local_pong(&mut other_socket).await;
    let principal: String = sqlx::query_scalar(
        "SELECT principal_id FROM ws_connections WHERE workspace_id = $1 AND account_id = $2",
    )
    .bind(workspace_id)
    .bind(account)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(principal, format!("account:{account}"));
    owlspace_server::inbox::hint(
        &jobs,
        WorkspaceScope {
            organization_id,
            workspace_id,
        },
        account,
    )
    .await;
    let hint = next_frame(&mut owner_socket).await;
    assert_eq!(
        serde_json::from_str::<Value>(hint.to_text().unwrap()).unwrap(),
        json!({"scope":"inbox"})
    );
    assert_local_pong(&mut other_socket).await;
    server.abort();
}

#[tokio::test]
async fn binding_push_backoff_is_versioned_and_only_current_ack_resets_it() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (callback, trusted_url, _server) = Callback::start(&pool).await;
    let f = fleet_fixture(url, &pool, trusted_url).await;
    let (id, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let carrier = open_machine(&f.app, f.scope.workspace_id, &token).await;
    let version = machine_state(&pool, id).await.0;
    callback.push.store(503, Ordering::SeqCst);
    let state = || {
        sqlx::query_as::<_, (i16, Option<OffsetDateTime>)>(
            "SELECT binding_retry_count,binding_retry_at FROM machines WHERE id=$1",
        )
        .bind(id)
        .fetch_one(&pool)
    };
    for (index, seconds) in [30, 60, 180, 300, 900, 900].into_iter().enumerate() {
        if index != 0 {
            due_now(&pool, id).await;
        }
        let before = OffsetDateTime::now_utc();
        tick(&f).await;
        let after = OffsetDateTime::now_utc();
        let (count, Some(deadline)) = state().await.unwrap() else {
            panic!("expected a retry deadline");
        };
        let delay = time::Duration::seconds(seconds);
        assert!((before + delay..=after + delay).contains(&deadline));
        assert_eq!(count, i16::try_from((index + 1).min(5)).unwrap());
        expect(
            acknowledge(&f.app, &carrier, json!(version - 1)).await,
            S::NO_CONTENT,
        )
        .await;
        assert_eq!(state().await.unwrap(), (count, Some(deadline)));
    }
    expect(
        acknowledge(&f.app, &carrier, json!(version)).await,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(state().await.unwrap(), (0, None));
}

async fn due_now(pool: &PgPool, machine: Uuid) {
    sqlx::query("UPDATE machines SET binding_retry_at = statement_timestamp() WHERE id = $1")
        .bind(machine)
        .execute(pool)
        .await
        .unwrap();
}

async fn machine_state(pool: &PgPool, machine: Uuid) -> (i64, i64, Option<OffsetDateTime>) {
    sqlx::query_as("SELECT binding_version, acked_binding_version, binding_retry_at FROM machines WHERE id = $1")
        .bind(machine).fetch_one(pool).await.unwrap()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn machine_ack_retry_and_revocation_are_epoch_fenced() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (callback, trusted_url, server) = Callback::start(&pool).await;
    let f = fleet_fixture(url, &pool, trusted_url).await;
    let extra = additional_workspace(&f, "another-carrier", DefaultAccess::Write).await;
    let (id, token) = machine(
        &f,
        "local_daemon",
        &[f.scope.workspace_id, extra.workspace_id],
    )
    .await;
    let old = open_machine(&f.app, f.scope.workspace_id, &token).await;
    let late = reserve_machine(&f.app, f.scope.workspace_id, &token).await;
    // Simulate an in-flight binding attempt and the dead All process that owned the old carrier.
    sqlx::query("UPDATE machines SET binding_lease_until = statement_timestamp() + interval '5 minutes' WHERE id = $1")
        .bind(id).execute(&pool).await.unwrap();
    sqlx::query("UPDATE ws_connections SET gateway_url = 'in-process' WHERE connection_epoch = $1")
        .bind(epoch(&old))
        .execute(&pool)
        .await
        .unwrap();
    let replacement = open_machine(&f.app, f.scope.workspace_id, &token).await;
    assert!(epoch(&old) < epoch(&late) && epoch(&late) < epoch(&replacement));
    assert!(kicked(&pool, &old).await && kicked(&pool, &late).await);
    event(&f.app, &replacement, "ws_open", S::NO_CONTENT).await;
    event(&f.app, &late, "ws_open", S::GONE).await;
    let version = machine_state(&pool, id).await.0;
    expect(acknowledge(&f.app, &old, json!(version)).await, S::GONE).await;
    let mut wrong = replacement.clone();
    wrong["machine_id"] = json!(Uuid::new_v4());
    expect(acknowledge(&f.app, &wrong, json!(version)).await, S::GONE).await;

    callback.push.store(503, Ordering::SeqCst);
    let outcome = tick(&f).await;
    assert_eq!(outcome["processed"], 3);
    // Three jobs include a local-only kick for `old`. The two HTTP requests can arrive
    // in either order; the exact counts and epochs also exclude `old` from both.
    let kicks = std::mem::take(&mut *callback.kicks.lock().unwrap());
    let [kick] = kicks.as_slice() else {
        panic!("expected one remote kick, got {kicks:?}");
    };
    assert_eq!(epoch(kick), epoch(&late));
    assert_binding_push(&callback, &replacement, version);
    assert!(outcome["next_wake_at"].as_str().is_some());
    assert!(!kicked(&pool, &replacement).await);
    assert_eq!(machine_state(&pool, id).await.1, 0);
    callback.push.store(200, Ordering::SeqCst);
    due_now(&pool, id).await;
    assert_eq!(tick(&f).await["processed"], 1);
    assert_binding_push(&callback, &replacement, version);
    assert!(machine_state(&pool, id).await.2.is_some()); // A socket write is not an ACK.
    expect(
        acknowledge(&f.app, &replacement, json!(version)).await,
        S::NO_CONTENT,
    )
    .await;
    expect(
        acknowledge(&f.app, &replacement, json!(version - 1)).await,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(machine_state(&pool, id).await, (version, version, None));

    let rename = call(
        &f.app,
        Method::PATCH,
        &ws(f.scope),
        json!({"name":"Renamed carrier workspace"}),
        Some(&f.owner),
    )
    .await;
    assert!(rename.headers().contains_key(NEXT_WAKE_AT_HEADER));
    expect(rename, S::NO_CONTENT).await;
    let updated = snapshot(&f, &token).await;
    assert_eq!(updated["binding_version"], version + 1);
    let renamed = updated["bindings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|binding| binding["workspace_id"] == json!(f.scope.workspace_id))
        .unwrap();
    assert_eq!(renamed["workspace_name"], "Renamed carrier workspace");
    tick(&f).await;
    assert_binding_push(&callback, &replacement, version + 1);
    assert!(callback.kicks.lock().unwrap().is_empty());
    expect(
        acknowledge(&f.app, &replacement, json!(version + 1)).await,
        S::NO_CONTENT,
    )
    .await;
    let version = version + 1;

    let pending = reserve_machine(&f.app, f.scope.workspace_id, &token).await;
    let survivor = open_machine(&f.app, extra.workspace_id, &token).await;
    // Back off a pending binding before detach. The immediate kick must win the wake hint.
    let backoff: OffsetDateTime = sqlx::query_scalar("UPDATE machines SET binding_version = binding_version + 1,
        binding_retry_at = statement_timestamp() + interval '30 seconds' WHERE id = $1 RETURNING binding_retry_at")
        .bind(id).fetch_one(&pool).await.unwrap();
    let detached = call(
        &f.app,
        Method::DELETE,
        &binding(f.scope, id),
        Value::Null,
        Some(&f.owner),
    )
    .await;
    let wake = OffsetDateTime::parse(
        detached.headers()[NEXT_WAKE_AT_HEADER].to_str().unwrap(),
        &Rfc3339,
    )
    .unwrap();
    assert!(wake < backoff);
    expect(detached, S::NO_CONTENT).await;
    assert!(kicked(&pool, &replacement).await && kicked(&pool, &pending).await);
    assert!(!kicked(&pool, &survivor).await);
    event(&f.app, &pending, "ws_open", S::GONE).await;
    callback.push.store(410, Ordering::SeqCst);
    due_now(&pool, id).await;
    tick(&f).await;
    event(&f.app, &survivor, "ws_open", S::GONE).await; // only the epoch in the 410 was retired
    let live = open_machine(&f.app, extra.workspace_id, &token).await;
    let revoking = call(
        &f.app,
        Method::DELETE,
        &format!(
            "{BROWSER}/organizations/{}/machines/{id}/credential",
            extra.organization_id
        ),
        Value::Null,
        Some(&f.owner),
    )
    .await;
    assert!(revoking.headers().contains_key(NEXT_WAKE_AT_HEADER));
    expect(revoking, S::NO_CONTENT).await;
    assert!(kicked(&pool, &live).await);
    expect(
        acknowledge(&f.app, &live, json!(version + 1)).await,
        S::GONE,
    )
    .await;
    tick(&f).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM ws_connections")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    server.abort();
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise both invalidations over real sockets and assert Workspace isolation"
)]
async fn runtime_config_invalidates_machine_bindings_and_runtime_state_hints_the_workspace() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, jobs) = fixture_with_jobs(
        owlspace_server::ServerBuilder::single_organization(ServerConfig {
            mode: ServerMode::All,
            database_url: Some(secret(url)),
            bootstrap_admin_email: Some("owner@example.test".into()),
            bootstrap_admin_password: Some(secret(PASSWORD)),
            internal_shared_secret: Some(secret(MAINTENANCE_KEY)),
            ..ServerConfig::default()
        }),
        &pool,
    )
    .await;
    let scope = f.scope;
    let unrelated = additional_workspace(&f, "Unattached", DefaultAccess::Read).await;
    let (machine, token) = machine(&f, "local_daemon", &[scope.workspace_id]).await;
    let (agent, _) = register_agent(&f, scope, machine).await;
    let before = snapshot(&f, &token).await["binding_version"]
        .as_i64()
        .unwrap();
    hide_human_presence(&pool).await;
    let listen = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let edge = format!("ws://{}", listen.local_addr().unwrap());
    let app = f.app.clone();
    let server = tokio::spawn(async move { axum::serve(listen, app).await.unwrap() });
    let mut request = format!(
        "{edge}/api/machine/ws?workspace_id={}&generation={}",
        scope.workspace_id,
        Uuid::new_v4()
    )
    .into_client_request()
    .unwrap();
    request.headers_mut().insert(
        header::AUTHORIZATION,
        format!("Bearer {token}").parse().unwrap(),
    );
    let (mut machine_socket, response) = connect_async(request).await.unwrap();
    let epoch = response.headers()["x-owlspace-carrier-epoch"]
        .to_str()
        .unwrap()
        .parse::<i64>()
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let is_open: bool = sqlx::query_scalar(
                "SELECT state = 'open' FROM ws_connections WHERE connection_epoch = $1",
            )
            .bind(epoch)
            .fetch_one(&pool)
            .await
            .unwrap();
            if is_open {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    jobs.run_due_jobs(None).await.unwrap();
    let frame = next_frame(&mut machine_socket).await;
    assert_eq!(
        serde_json::from_str::<Value>(frame.to_text().unwrap()).unwrap(),
        json!({"type":"bindings_changed","binding_version":before})
    );

    machine_socket
        .send(Message::Text(
            json!({"type":"binding_ack","binding_version":before})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            if machine_state(&pool, machine).await.1 == before {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    let browser_path = |workspace_id| format!("{edge}/api/browser/ws?workspace_id={workspace_id}");
    let mut visible = connect_browser(&browser_path(scope.workspace_id), &f.owner).await;
    let mut invisible = connect_browser(&browser_path(unrelated.workspace_id), &f.owner).await;
    assert_local_pong(&mut visible).await;
    assert_local_pong(&mut invisible).await;
    let set_path = format!("{}/agents/{agent}/runtime-config", binding(scope, machine));
    let response = call(
        &f.app,
        Method::PUT,
        &set_path,
        json!({"harness":"codex"}),
        Some(&f.owner),
    )
    .await;
    expect(response, S::NO_CONTENT).await;
    let hint = next_frame(&mut visible).await;
    assert_eq!(
        serde_json::from_str::<Value>(hint.to_text().unwrap()).unwrap(),
        json!({"scope":"workspace"})
    );
    jobs.run_due_jobs(None).await.unwrap();
    let frame = next_frame(&mut machine_socket).await;
    assert_eq!(
        serde_json::from_str::<Value>(frame.to_text().unwrap()).unwrap(),
        json!({"type":"bindings_changed","binding_version":before+1})
    );

    expect(transport(&f.app, Method::PUT, &format!("{M}/runtime-state"), json!({"harnesses":[], "agents":[{
        "workspace_id":scope.workspace_id,"agent_id":agent,"effective":{"harness":"codex"},"config_source":"remote_desired"
    }]}), Some(&token)).await, S::NO_CONTENT).await;
    let hint = next_frame(&mut visible).await;
    assert_eq!(
        serde_json::from_str::<Value>(hint.to_text().unwrap()).unwrap(),
        json!({"scope":"workspace"})
    );
    assert_local_pong(&mut invisible).await;
    assert_eq!(snapshot(&f, &token).await["binding_version"], before + 1);
    server.abort();
}

#[tokio::test]
async fn registering_or_removing_an_agent_invalidates_acknowledged_bindings_once() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (callback, trusted_url, server) = Callback::start(&pool).await;
    let f = fleet_fixture(url, &pool, trusted_url).await;
    let scope = f.scope;
    let (machine, token) = machine(&f, "local_daemon", &[scope.workspace_id]).await;
    let path = binding(scope, machine);
    let (default, _) = register_agent(&f, scope, machine).await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{path}/default-agent"),
            json!({"default_agent_id":default}),
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let carrier = open_machine(&f.app, scope.workspace_id, &token).await;
    let version = machine_state(&pool, machine).await.0;
    expect(
        acknowledge(&f.app, &carrier, json!(version)).await,
        S::NO_CONTENT,
    )
    .await;

    let agent = Uuid::new_v4();
    let added = call(
        &f.app,
        Method::POST,
        &format!("{path}/agents"),
        json!({"agent_id":agent,"name":"Additional Agent","permissions":["read"]}),
        Some(&f.owner),
    )
    .await;
    assert!(added.headers().contains_key(NEXT_WAKE_AT_HEADER));
    expect(added, S::CREATED).await;

    for (advance, removed) in [(1, None), (2, Some(agent)), (3, Some(default))] {
        if let Some(removed) = removed {
            let response = call(
                &f.app,
                Method::DELETE,
                &format!("{path}/agents/{removed}"),
                Value::Null,
                Some(&f.owner),
            )
            .await;
            assert!(response.headers().contains_key(NEXT_WAKE_AT_HEADER));
            expect(response, S::NO_CONTENT).await;
        }
        let expected = version + advance;
        let (current, acked, retry) = machine_state(&pool, machine).await;
        assert_eq!((current, acked), (expected, expected - 1));
        assert!(retry.is_some());
        let view = snapshot(&f, &token).await;
        assert_eq!(view["binding_version"], expected);
        let binding = &view["bindings"][0];
        let agents = binding["agents"].as_array().unwrap();
        assert_eq!(agents.len(), usize::try_from(3 - advance).unwrap());
        assert_eq!(
            agents.iter().any(|row| row["agent_id"] == json!(agent)),
            advance == 1
        );
        assert_eq!(
            binding["default_agent_id"],
            if advance == 3 {
                Value::Null
            } else {
                json!(default)
            }
        );

        callback.kicks.lock().unwrap().clear();
        callback.pushes.lock().unwrap().clear();
        tick(&f).await;
        assert_binding_push(&callback, &carrier, expected);
        assert!(callback.kicks.lock().unwrap().is_empty());
        expect(
            acknowledge(&f.app, &carrier, json!(expected)).await,
            S::NO_CONTENT,
        )
        .await;
        assert_eq!(
            machine_state(&pool, machine).await,
            (expected, expected, None)
        );
    }
    server.abort();
}

async fn account_mcp_admission(app: &Router, token: &str, expected: S) {
    for (method, params) in [
        (
            "initialize",
            json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}),
        ),
        ("tools/list", json!({})),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/mcp")
                    .header(header::HOST, "localhost:8080")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::ACCEPT, "application/json, text/event-stream")
                    .header("mcp-protocol-version", "2025-11-25")
                    .body(Body::from(
                        json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), expected, "{method}");
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise browser, machine, agent and one-time credentials in one lifecycle"
)]
async fn account_suspension_kicks_exact_epochs_and_burns_unused_credential_material() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (callback, gateway, server) = Callback::start(&pool).await;
    let f = fleet_fixture(url, &pool, gateway).await;
    let target = signup_without_workspace_membership(&f, "fleet-target@example.test").await;
    let account = target.caller.account_id;
    set_role(&f, account, OrgRole::Admin).await;
    let change = async |op: &str, revision: i64| {
        expect(
            call(
                &f.app,
                Method::POST,
                &format!("{BROWSER}/accounts/{account}/{op}"),
                json!({"expected_revision":revision}),
                Some(&f.owner),
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
    };
    let ws = f.scope.workspace_id;
    let (machine_id, token) = machine(&target, "local_daemon", &[ws]).await;
    let (_, pending_token) = machine(&target, "local_daemon", &[ws]).await;
    let (_, agent_token) = register_agent(&target, f.scope, machine_id).await;
    let connect = connect_codes::register(&target, machine_id, Uuid::new_v4()).await;
    let approval = issue(&target, "local_daemon", &[ws], None).await;
    let code = text(&approval, "code");
    let inspect = || {
        transport(
            &f.app,
            Method::POST,
            "/api/machine/enrollments/inspect",
            json!({"code":code}),
            None,
        )
    };
    expect(inspect().await, S::OK).await;
    let reset = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/accounts/{account}/password-reset"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    let reset_token = text(&reset, "reset_path").rsplit('/').next().unwrap();
    let open = open_machine(&f.app, ws, &token).await;
    let pending = reserve_machine(&f.app, ws, &pending_token).await;
    let removed_browser = reserve_browser(&f, &target.owner, f.scope).await;
    event(&f.app, &removed_browser, "ws_open", S::NO_CONTENT).await;
    let bystander = reserve_browser(&f, &f.owner, f.scope).await;
    account_mcp_admission(&f.app, &agent_token, S::OK).await;

    change("revoke-sessions", 1).await;
    assert!(kicked(&pool, &removed_browser).await);
    assert!(!kicked(&pool, &open).await);
    assert!(!kicked(&pool, &pending).await);
    assert!(!kicked(&pool, &bystander).await);
    snapshot(&f, &token).await;
    account_mcp_admission(&f.app, &agent_token, S::OK).await;
    let (fresh, _) = login(&f.app, "fleet-target@example.test", PASSWORD).await;
    let pending_browser = reserve_browser(&f, &fresh, f.scope).await;
    let open_browser = reserve_browser(&f, &fresh, f.scope).await;
    event(&f.app, &open_browser, "ws_open", S::NO_CONTENT).await;
    change("disable", 2).await;
    for carrier in [&pending_browser, &open_browser, &pending, &open] {
        assert!(kicked(&pool, carrier).await, "epoch {}", epoch(carrier));
    }
    assert!(!kicked(&pool, &bystander).await);
    event(&f.app, &pending_browser, "ws_open", S::GONE).await;
    event(&f.app, &pending, "ws_open", S::GONE).await;
    expect(
        transport(
            &f.app,
            Method::GET,
            "/api/machine/bindings",
            Value::Null,
            Some(&token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    account_mcp_admission(&f.app, &agent_token, S::UNAUTHORIZED).await;
    expect(inspect().await, S::UNAUTHORIZED).await;
    expect(
        redeem(
            &f.app,
            redemption(f.scope, code, Uuid::new_v4(), Uuid::new_v4()),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let counts: (i64, i64, i64) = sqlx::query_as("SELECT
        (SELECT count(*) FROM password_reset_tokens WHERE account_id=$1 AND consumed_at IS NULL),
        (SELECT count(*) FROM enrollments WHERE account_id=$1 AND consumed_at IS NULL),
        (SELECT count(*) FROM agent_connect_codes WHERE issued_by_account_id=$1 AND consumed_at IS NULL)")
        .bind(account).fetch_one(&pool).await.unwrap();
    assert_eq!(counts, (0, 0, 0));
    tick(&f).await;
    let epochs = callback
        .kicks
        .lock()
        .unwrap()
        .iter()
        .map(epoch)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        epochs,
        [
            &removed_browser,
            &pending_browser,
            &open_browser,
            &pending,
            &open
        ]
        .into_iter()
        .map(epoch)
        .collect()
    );

    change("restore", 3).await;
    snapshot(&f, &token).await;
    account_mcp_admission(&f.app, &agent_token, S::OK).await;
    let new_epoch = open_machine(&f.app, ws, &token).await;
    assert_ne!(epoch(&new_epoch), epoch(&open));
    assert!(!kicked(&pool, &new_epoch).await);
    connect_codes::exchange(&f, &token, &connect, S::UNAUTHORIZED).await;
    expect(inspect().await, S::UNAUTHORIZED).await;
    expect(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/reset-password"),
            json!({"token":reset_token,"new_password":"Replacement test passphrase 123!"}),
            None,
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    server.abort();
}

#[tokio::test]
async fn account_admin_cli_attempts_only_target_epochs_and_keeps_failed_kicks_due() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (callback, gateway, server) = Callback::start(&pool).await;
    let f = fleet_fixture(url.clone(), &pool, gateway.clone()).await;
    let a = signup_without_workspace_membership(&f, "cli-target@example.test").await;
    let b = signup_without_workspace_membership(&f, "cli-unrelated@example.test").await;
    for subject in [&a, &b] {
        set_role(&f, subject.caller.account_id, OrgRole::Admin).await;
    }
    let target = reserve_browser(&f, &a.owner, f.scope).await;
    let bystander = reserve_browser(&f, &b.owner, f.scope).await;
    let survivor = reserve_browser(&f, &f.owner, f.scope).await;
    for carrier in [&target, &bystander, &survivor] {
        event(&f.app, carrier, "ws_open", S::NO_CONTENT).await;
    }
    expect(
        call(
            &f.app,
            Method::DELETE,
            &format!("{BROWSER}/auth/session"),
            Value::Null,
            Some(&b.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    callback.kick.store(503, Ordering::SeqCst);
    let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_owlspace-server"))
        .env_clear()
        .env("OWLSPACE_DATABASE_URL", &url)
        .env("OWLSPACE_GATEWAY_URL", &gateway)
        .env("OWLSPACE_INTERNAL_SHARED_SECRET", MAINTENANCE_KEY)
        .env("RUST_LOG", "error")
        .args([
            "--mode",
            "core",
            "admin",
            "revoke-sessions",
            "--account-id",
            &a.caller.account_id.to_string(),
        ])
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("kicks_pending=1"));
    assert_eq!(
        callback
            .kicks
            .lock()
            .unwrap()
            .iter()
            .map(epoch)
            .collect::<Vec<_>>(),
        [epoch(&target)]
    );
    let failed: bool = sqlx::query_scalar("SELECT kick_retry_at > statement_timestamp() AND kick_lease_until IS NULL FROM ws_connections WHERE connection_epoch=$1").bind(epoch(&target)).fetch_one(&pool).await.unwrap();
    assert!(failed);
    assert!(kicked(&pool, &bystander).await);
    assert!(!kicked(&pool, &survivor).await);
    assert!(
        callback
            .browser_hints
            .lock()
            .unwrap()
            .iter()
            .any(|push| push["epochs"] == json!([epoch(&survivor)])
                && push["hint"]["scope"] == "workspace")
    );
    server.abort();
}
