mod extension_authority;
mod provider_renewal;

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering::SeqCst},
    },
};

use axum::{
    Json, Router,
    body::Body,
    extract::{Query, State},
    http::{HeaderMap, Method, Request, StatusCode as S, header},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use futures_util::future::join_all;
use owlspace_server::{
    NEXT_WAKE_AT_HEADER, ServerBuilder, ServerConfig, ServerMode, authority::WorkspaceScope,
    config::OwlAuthConfig,
};
use ring::{
    hmac,
    signature::{Ed25519KeyPair, KeyPair as _},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::sync::oneshot;
use tower::ServiceExt;
use uuid::Uuid;

use super::{
    browser::{self, BROWSER, Browser, ORIGIN, build, call, cookie, expect, secret},
    grant, scope,
};
use crate::common;

const PROJECT: &str = "proj_test";
const APP: &str = "app_test";
const CALLBACK: &str = "/api/browser/auth/owlauth/callback";
const PENDING_COOKIE: &str = "__Host-owlspace-owlauth-pending=";
const SERVER_KEY: &str = "test-only-server-key";
const REFRESH: &str = "test-only-provider-refresh-token";
const CURRENT: [u8; 32] = [37; 32];
const PREVIOUS: [u8; 32] = [63; 32];

const GATEWAY_SECRET: &str = "fixture-carrier-control";
type RequestGate = (oneshot::Sender<()>, oneshot::Receiver<()>);

struct Provider {
    origin: String,
    project_id: Uuid,
    app_id: Uuid,
    subject: Uuid,
    sid: Uuid,
    session_lifetime: Duration,
    key: Ed25519KeyPair,
    pending: Mutex<Option<(String, String)>>,
    active: AtomicBool,
    wrong_jwt: AtomicBool,
    wrong_introspection: AtomicBool,
    revision: AtomicI64,
    recovery_mismatch: AtomicUsize,
    user_reads: AtomicUsize,
    exchanges: AtomicUsize,
    exchange_gate: Mutex<Option<RequestGate>>,
    exchange_unavailable: AtomicBool,
    refreshes: AtomicUsize,
    refresh_gate: Mutex<Option<RequestGate>>,
    renewals: AtomicUsize,
    renewal_gate: Mutex<Option<RequestGate>>,
    rotation_error: Mutex<Option<(S, &'static str)>>,
    renewal_proof: Mutex<String>,
    renewable: AtomicBool,
    kicked_epochs: Mutex<Vec<i64>>,
    introspections: AtomicUsize,
    config_reads: AtomicUsize,
    config_gate: Mutex<Option<RequestGate>>,
    config_unavailable: AtomicBool,
    login_options: Mutex<Option<(String, String)>>,
    login_starts: AtomicUsize,
    login_lifetime_secs: AtomicI64,
    login_error: Mutex<Option<(S, &'static str)>>,
    logouts: AtomicUsize,
}

impl Provider {
    fn response(&self, refresh: &str) -> Value {
        let now = OffsetDateTime::now_utc();
        let expiry = now + self.session_lifetime;
        let access_expiry = expiry.min(now + Duration::MINUTE);
        let jwt_header = B64.encode(br#"{"alg":"EdDSA","typ":"JWT","kid":"live"}"#);
        let claims = B64.encode(
            json!({
                "iss":format!("{}/projects/{PROJECT}", self.origin), "aud":PROJECT,
                "app_id":if self.wrong_jwt.load(SeqCst) { "other" } else { APP },
                "sub":self.subject,"sid":self.sid,"exp":access_expiry.unix_timestamp(),
                "iat":now.unix_timestamp(),"nbf":now.unix_timestamp(),"typ":"access",
            })
            .to_string(),
        );
        let signed = format!("{jwt_header}.{claims}");
        let mut reply = json!({"access_token":format!("{signed}.{}", B64.encode(self.key.sign(signed.as_bytes()))),
            "refresh_token":refresh, "token_type":"Bearer", "expires_in":(access_expiry-now).whole_seconds(), "session_expires_at":expiry.format(&Rfc3339).unwrap()});
        if self.renewable.load(SeqCst) {
            reply["idle_renewal_available"] = json!(true);
        }
        reply
    }

    fn server_key(headers: &HeaderMap) {
        assert_eq!(
            headers[header::AUTHORIZATION],
            format!("Bearer {SERVER_KEY}")
        );
    }
}

async fn runtime_config(
    State(p): State<Arc<Provider>>,
    Query(query): Query<HashMap<String, String>>,
) -> (S, Json<Value>) {
    assert_eq!(
        query,
        HashMap::from([("application_id".to_owned(), APP.to_owned())])
    );
    p.config_reads.fetch_add(1, SeqCst);
    let gate = p.config_gate.lock().unwrap().take();
    if let Some((started, release)) = gate {
        started.send(()).unwrap();
        release.await.unwrap();
    }
    if p.config_unavailable.load(SeqCst) {
        return (
            S::SERVICE_UNAVAILABLE,
            Json(
                json!({"code":"unavailable", "message":"Service temporarily unavailable", "request_id":"fixture"}),
            ),
        );
    }
    let mut config = public_login_config();
    config["project_id"] = json!(PROJECT);
    config["application_id"] = json!(APP);
    config["application_name"] = json!("OwlSpace test");
    (S::OK, Json(config))
}

async fn runtime_login_start(
    State(p): State<Arc<Provider>>,
    Json(input): Json<Value>,
) -> (S, Json<Value>) {
    assert_eq!(input["redirect_uri"], format!("{ORIGIN}{CALLBACK}"));
    assert_eq!(input["application_id"], APP);
    assert_eq!(input["publishable_key"], "test-only-publishable-key");
    p.login_starts.fetch_add(1, SeqCst);
    let error = p.login_error.lock().unwrap().take().or_else(|| {
        (input["provider_key"] == "missing").then_some((S::BAD_REQUEST, "invalid_request"))
    });
    if let Some((status, code)) = error {
        return (
            status,
            Json(json!({"code": code, "message":"Request failed", "request_id":"fixture"})),
        );
    }
    if let Some((provider_key, locale)) = p.login_options.lock().unwrap().take() {
        assert_eq!(input["provider_key"], provider_key);
        assert_eq!(input["ui_locale"], locale);
    } else {
        assert!(input.get("provider_key").is_none());
        assert!(input.get("ui_locale").is_none());
    }
    let state = input["state"].as_str().unwrap().to_owned();
    let challenge = input["pkce_challenge"].as_str().unwrap().to_owned();
    assert_eq!(B64.decode(&challenge).unwrap().len(), 32);
    *p.pending.lock().unwrap() = Some((state, challenge));
    (
        S::CREATED,
        Json(
            json!({"hosted_url":format!("{}/auth/interactions/test",p.origin),
        "expires_at":(OffsetDateTime::now_utc() + Duration::seconds(p.login_lifetime_secs.load(SeqCst))).format(&Rfc3339).unwrap()}),
        ),
    )
}

async fn runtime_exchange(
    State(p): State<Arc<Provider>>,
    Json(input): Json<Value>,
) -> (S, Json<Value>) {
    p.exchanges.fetch_add(1, SeqCst);
    assert_eq!(input["application_id"], APP);
    assert_eq!(input["handoff_code"], "opaque-handoff");
    let (_, challenge) = p.pending.lock().unwrap().take().unwrap();
    let verifier = input["pkce_verifier"].as_str().unwrap();
    assert_eq!(B64.encode(Sha256::digest(verifier.as_bytes())), challenge);
    let gate = p.exchange_gate.lock().unwrap().take();
    if let Some((started, release)) = gate {
        started.send(()).unwrap();
        release.await.unwrap();
    }
    if p.exchange_unavailable.load(SeqCst) {
        return (
            S::SERVICE_UNAVAILABLE,
            Json(
                json!({"code":"unavailable", "message":"Fixture provider outage", "request_id":"fixture"}),
            ),
        );
    }
    (S::OK, Json(p.response(REFRESH)))
}

async fn runtime_refresh(
    State(p): State<Arc<Provider>>,
    Json(input): Json<Value>,
) -> (S, Json<Value>) {
    p.refreshes.fetch_add(1, SeqCst);
    assert_eq!(input["application_id"], APP);
    assert_eq!(input["refresh_token"], REFRESH);
    let gate = p.refresh_gate.lock().unwrap().take();
    if let Some((started, release)) = gate {
        started.send(()).unwrap();
        let _ = release.await;
    }
    if let Some(error) = rotation_error(&p) {
        return error;
    }
    (S::OK, Json(p.response("test-only-provider-rotated-token")))
}

fn rotation_error(provider: &Provider) -> Option<(S, Json<Value>)> {
    provider.rotation_error.lock().unwrap().take().map(|(status, code)| {
        (status, Json(json!({"code": code, "message": "Fixture provider error", "request_id": "fixture"})))
    })
}

async fn runtime_renew(
    State(p): State<Arc<Provider>>,
    Json(input): Json<Value>,
) -> (S, Json<Value>) {
    let call = p.renewals.fetch_add(1, SeqCst) + 1;
    assert_eq!(input["application_id"], APP);
    assert_eq!(input["refresh_token"], *p.renewal_proof.lock().unwrap());
    let gate = p.renewal_gate.lock().unwrap().take();
    if let Some((started, release)) = gate {
        started.send(()).unwrap();
        release.await.unwrap();
    }
    if let Some(error) = rotation_error(&p) {
        return error;
    }
    let next = format!("test-only-renewal-{call}");
    p.renewal_proof.lock().unwrap().clone_from(&next);
    (S::OK, Json(p.response(&next)))
}

async fn runtime_logout(State(provider): State<Arc<Provider>>, headers: HeaderMap) -> S {
    let token = headers[header::AUTHORIZATION]
        .to_str()
        .unwrap()
        .strip_prefix("Bearer ")
        .unwrap();
    assert!(token.starts_with("ey"));
    provider.logouts.fetch_add(1, SeqCst);
    S::NO_CONTENT
}

async fn mock() -> (Arc<Provider>, tokio::task::JoinHandle<()>) {
    mock_with_session_lifetime(Duration::DAY).await
}

async fn mock_with_session_lifetime(
    session_lifetime: Duration,
) -> (Arc<Provider>, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let state = Arc::new(Provider {
        origin: format!("http://{}", listener.local_addr().unwrap()),
        project_id: Uuid::new_v4(),
        app_id: Uuid::new_v4(),
        subject: Uuid::new_v4(),
        sid: Uuid::new_v4(),
        session_lifetime,
        key: Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap(),
        pending: Mutex::new(None),
        active: AtomicBool::new(true),
        wrong_jwt: AtomicBool::new(false),
        wrong_introspection: AtomicBool::new(false),
        revision: AtomicI64::new(1),
        recovery_mismatch: AtomicUsize::new(0),
        user_reads: AtomicUsize::new(0),
        exchanges: AtomicUsize::new(0),
        exchange_gate: Mutex::new(None),
        exchange_unavailable: AtomicBool::new(false),
        refreshes: AtomicUsize::new(0),
        refresh_gate: Mutex::new(None),
        renewals: AtomicUsize::new(0),
        renewal_gate: Mutex::new(None),
        rotation_error: Mutex::new(None),
        renewal_proof: Mutex::new(REFRESH.into()),
        renewable: AtomicBool::new(false),
        kicked_epochs: Mutex::new(Vec::new()),
        introspections: AtomicUsize::new(0),
        config_reads: AtomicUsize::new(0),
        config_gate: Mutex::new(None),
        config_unavailable: AtomicBool::new(false),
        login_options: Mutex::new(None),
        login_starts: AtomicUsize::new(0),
        login_lifetime_secs: AtomicI64::new(600),
        login_error: Mutex::new(None),
        logouts: AtomicUsize::new(0),
    });
    let runtime = |path| format!("/v1/projects/{PROJECT}/auth/{path}");
    let app = Router::new()
        .route(&runtime("config"), get(runtime_config))
        .route(&runtime("login/start"), post(runtime_login_start))
        .route(&runtime("handoff/exchange"), post(runtime_exchange))
        .route(&runtime("sessions/refresh"), post(runtime_refresh))
        .route(&runtime("sessions/renew"), post(runtime_renew))
        .route(&runtime("sessions/logout"), post(runtime_logout))
        .route("/internal/ws/kick", post(|State(p):State<Arc<Provider>>, headers: HeaderMap, Json(carrier):Json<Value>| async move {
            assert_eq!(headers[header::AUTHORIZATION], format!("Bearer {GATEWAY_SECRET}"));
            p.kicked_epochs.lock().unwrap().push(carrier["epoch"].as_i64().unwrap());
            Json(json!({"delivered": 1}))
        }))
        .route(&runtime("users/me"), get(|State(p):State<Arc<Provider>>, headers:HeaderMap| async move {
            assert!(headers[header::AUTHORIZATION].to_str().unwrap().starts_with("Bearer ey"));
            Json(json!({"project_id":PROJECT,"application_id":APP,"user_id":p.subject,
                "authenticated_at":OffsetDateTime::now_utc().format(&Rfc3339).unwrap(),
                "session_expires_at":(OffsetDateTime::now_utc() + p.session_lifetime).format(&Rfc3339).unwrap(),
                "projection":{"user_id":p.subject,"revision":p.revision.load(SeqCst),"display_name":"Initial","picture_url":null,"locale":null,"verified_email":"login@example.test"}}))
        }))
        .route(&format!("/projects/{PROJECT}/.well-known/jwks.json"),get(|State(p):State<Arc<Provider>>| async move {
            Json(json!({"keys":[{"alg":"EdDSA","kid":"live","kty":"OKP","use":"sig","crv":"Ed25519","x":B64.encode(p.key.public_key())}]}))
        }))
        .route(&format!("/v1/projects/{}/tokens/introspect", state.project_id),post(|State(p):State<Arc<Provider>>, headers:HeaderMap, Json(input):Json<Value>| async move {
            Provider::server_key(&headers);
            p.introspections.fetch_add(1,SeqCst);
            assert_eq!(input["expected_application_id"],APP);
            assert!(input["token"].as_str().unwrap().starts_with("ey"));
            if !p.active.load(SeqCst) {
                return Json(json!({"active":false}));
            }
            Json(json!({"active":true,"project_id":p.project_id,"application_id":if p.wrong_introspection.load(SeqCst) { Uuid::nil() } else {p.app_id},"user_id":p.subject,"session_id":p.sid}))
        }))
        .route(&format!("/v1/projects/{}/users/{}",state.project_id,state.subject),get(|State(p):State<Arc<Provider>>, headers:HeaderMap| async move {
            Provider::server_key(&headers);
            let second = p.user_reads.fetch_add(1, SeqCst) % 2 == 1;
            let mismatch = p.recovery_mismatch.load(SeqCst);
            let active = p.active.load(SeqCst) && !(second && mismatch == 1);
            let security_revision = if second && mismatch == 2 { 82 } else { 81 };
            Json(json!({"project_id":p.project_id,"user_id":p.subject,"status":if active {"active"} else {"disabled"},"revision":security_revision}))
        }))
        .route(&format!("/v1/projects/{}/applications/{}/users/{}",state.project_id,state.app_id,state.subject),get(|State(p):State<Arc<Provider>>, headers:HeaderMap| async move {
            Provider::server_key(&headers);
            Json(json!({"project_id":p.project_id,"application_id":p.app_id,"user_id":p.subject,"revision":p.revision.load(SeqCst),"display_name":"Recovered","verified_email":"login@example.test"}))
        }))
        .with_state(state.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (state, server)
}

async fn hosted(app: &Router, p: &Provider, wrong_state: bool) -> axum::response::Response {
    hosted_replacing(app, p, wrong_state, None).await
}

async fn hosted_replacing(
    app: &Router,
    p: &Provider,
    wrong_state: bool,
    prior: Option<&Browser>,
) -> axum::response::Response {
    hosted_with_input(app, p, wrong_state, prior, Value::Null).await
}

async fn hosted_with_input(
    app: &Router,
    p: &Provider,
    wrong_state: bool,
    prior: Option<&Browser>,
    input: Value,
) -> axum::response::Response {
    let (pending, state) = start_hosted(app, p, input).await;
    let cookies = prior.map_or_else(
        || pending.clone(),
        |prior| format!("{pending}; {}", prior.cookie),
    );
    let state = if wrong_state { "wrong" } else { &state };
    call(
        app,
        Method::GET,
        &format!("{CALLBACK}?handoff_code=opaque-handoff&state={state}"),
        Value::Null,
        Some(&Browser {
            cookie: cookies,
            csrf: String::new(),
        }),
    )
    .await
}

async fn start_hosted(app: &Router, p: &Provider, input: Value) -> (String, String) {
    let handoff = call(
        app,
        Method::POST,
        &format!("{BROWSER}/auth/owlauth/login"),
        input,
        None,
    )
    .await;
    let pending = cookie(&handoff, PENDING_COOKIE);
    assert!(
        handoff.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("; Max-Age=1800;")
    );
    let hosted = expect(handoff, S::OK).await;
    assert_eq!(
        hosted["hosted_url"],
        format!("{}/auth/interactions/test", p.origin)
    );
    let state = p.pending.lock().unwrap().as_ref().unwrap().0.clone();
    (pending, state)
}

async fn callback_with_cookie(
    app: &Router,
    query: &str,
    pending: &str,
) -> axum::response::Response {
    call(
        app,
        Method::GET,
        &format!("{CALLBACK}?{query}"),
        Value::Null,
        Some(&Browser {
            cookie: pending.into(),
            csrf: String::new(),
        }),
    )
    .await
}

fn assert_callback_failure(
    response: &axum::response::Response,
    location: &str,
    clear_pending: bool,
) {
    assert_eq!(response.status(), S::SEE_OTHER);
    assert_eq!(response.headers()[header::LOCATION], location);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    if clear_pending {
        let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(cookie.starts_with(PENDING_COOKIE));
        assert!(cookie.contains("; Max-Age=0;"));
        assert_eq!(
            response
                .headers()
                .get_all(header::SET_COOKIE)
                .iter()
                .count(),
            1
        );
    } else {
        assert!(!response.headers().contains_key(header::SET_COOKIE));
    }
}

async fn hosted_session(app: &Router, p: &Provider) -> (Browser, Uuid) {
    let callback = hosted(app, p, false).await;
    assert_eq!(callback.headers()[header::LOCATION], "/");
    let cookie = browser::session_cookies(&callback);
    expect(callback, S::SEE_OTHER).await;
    let mut browser = Browser {
        cookie,
        csrf: String::new(),
    };
    let info = expect(
        call(
            app,
            Method::GET,
            &format!("{BROWSER}/auth/session"),
            Value::Null,
            Some(&browser),
        )
        .await,
        S::OK,
    )
    .await;
    browser.csrf = info["csrf_token"].as_str().unwrap().into();
    (
        browser,
        serde_json::from_value(info["account_id"].clone()).unwrap(),
    )
}

async fn grant_owner(p: &Provider, db: &str, selector: &[&str]) -> std::process::Output {
    let env = [
        ("OWLSPACE_DATABASE_URL", db.into()),
        ("OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED", "false".into()),
        ("OWLSPACE_AUTH_OWLAUTH_ENABLED", "true".into()),
        ("OWLSPACE_OWLAUTH_ORIGIN", p.origin.clone()),
        ("OWLSPACE_OWLAUTH_PROJECT_PUBLIC_ID", PROJECT.into()),
        ("OWLSPACE_OWLAUTH_PROJECT_ID", p.project_id.to_string()),
        ("OWLSPACE_OWLAUTH_APP_ID", APP.into()),
        ("OWLSPACE_OWLAUTH_APPLICATION_ID", p.app_id.to_string()),
        (
            "OWLSPACE_OWLAUTH_PUBLISHABLE_KEY",
            "test-only-publishable-key".into(),
        ),
        ("OWLSPACE_OWLAUTH_SERVER_KEY", SERVER_KEY.into()),
        ("OWLSPACE_OWLAUTH_ENCRYPTION_KEY", B64.encode([73; 32])),
        ("OWLSPACE_OWLAUTH_WEBHOOK_SECRET", B64.encode(CURRENT)),
    ];
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_owlspace-server"));
    command
        .env_clear()
        .envs(env)
        .args(["admin", "grant-owner"])
        .args(selector);
    crate::process::collect(command, std::time::Duration::from_secs(15), None)
        .await
        .expect("run grant-owner command")
}

fn event(p: &Provider, kind: &str, app: &str, revision: i64, name: &str) -> Value {
    json!({"event_id":Uuid::new_v4(),"event_type":kind,"project_id":PROJECT,"application_id":app,"user_id":p.subject,"user_revision":revision,
        "projection_revision":revision,"projection_schema":1,"occurred_at":OffsetDateTime::now_utc().format(&Rfc3339).unwrap(),
        "projection":{"display_name":name,"verified_email":"login@example.test"}})
}

async fn webhook(
    app: &Router,
    message: &Value,
    key: &[u8],
    seconds_ago: i64,
) -> axum::response::Response {
    let body = message.to_string();
    let id = message["event_id"].as_str().unwrap();
    let timestamp = OffsetDateTime::now_utc().unix_timestamp() - seconds_ago;
    let mac = hmac::sign(
        &hmac::Key::new(hmac::HMAC_SHA256, key),
        format!("{timestamp}.{id}.{body}").as_bytes(),
    );
    app.clone()
        .oneshot(
            Request::post("/api/webhooks/owlauth")
                .header("owlauth-webhook-id", id)
                .header("owlauth-webhook-timestamp", timestamp.to_string())
                .header(
                    "owlauth-webhook-signature",
                    format!("v1=bogus, v1={}", B64.encode(mac)),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap()
}

fn config(provider: &Provider, db: owlspace_server::config::SecretSource) -> ServerConfig {
    ServerConfig {
        database_url: Some(db),
        auth_local_password_enabled: false,
        auth_owlauth_enabled: true,
        owlauth: OwlAuthConfig {
            origin: Some(provider.origin.clone()),
            project_id: Some(provider.project_id.to_string()),
            project_public_id: Some(PROJECT.into()),
            application_id: Some(provider.app_id.to_string()),
            app_id: Some(APP.into()),
            publishable_key: Some(secret("test-only-publishable-key")),
            server_key: Some(secret(SERVER_KEY)),
            encryption_key: Some(secret(B64.encode([73; 32]))),
            webhook_secret: Some(secret(B64.encode(CURRENT))),
            previous_webhook_secret: Some(secret(B64.encode(PREVIOUS))),
            avatar_allowed_hosts: Some(String::new()),
        },
        ..ServerConfig::default()
    }
}

fn public_login_config() -> Value {
    json!({
        "providers":[
            {"key":"github", "display_name":"GitHub", "kind":"github"},
            {"key":"work", "display_name":"Feishu", "kind":"feishu", "brand":"feishu"},
            {"key":"lark", "display_name":"Lark", "kind":"feishu", "brand":"lark"},
            {"key":"google", "display_name":"Google", "kind":"oidc", "brand":"google"},
            {"key":"company", "display_name":"Company SSO", "kind":"oidc"},
        ],
        "email_proof_modes":["otp", "magic_link"],
    })
}

#[tokio::test]
async fn public_config_is_cached_and_capabilities_do_not_depend_on_owlauth() {
    let Some((_db, url, _pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let path = format!("{BROWSER}/auth/owlauth/config");
    let config = config(&provider, secret(url));
    let (app, _) = build(config.clone()).await;
    let (started, wait_started) = oneshot::channel();
    let (release, wait_release) = oneshot::channel();
    *provider.config_gate.lock().unwrap() = Some((started, wait_release));
    let request = || {
        app.clone()
            .oneshot(Request::get(&path).body(Body::empty()).unwrap())
    };
    let (responses, ()) = tokio::join!(join_all((0..8).map(|_| request())), async {
        tokio::time::timeout(std::time::Duration::from_secs(10), wait_started)
            .await
            .unwrap()
            .unwrap();
        release.send(()).unwrap();
    });
    for response in responses {
        assert_eq!(
            expect(response.unwrap(), S::OK).await,
            public_login_config()
        );
    }
    for _ in 8..60 {
        assert_eq!(request().await.unwrap().status(), S::OK);
    }
    assert_eq!(request().await.unwrap().status(), S::TOO_MANY_REQUESTS);
    assert_eq!(provider.config_reads.load(SeqCst), 1);
    let (disabled, _) = build(ServerConfig {
        auth_local_password_enabled: true,
        auth_owlauth_enabled: false,
        ..config.clone()
    })
    .await;
    expect(
        call(&disabled, Method::GET, &path, Value::Null, None).await,
        S::NOT_FOUND,
    )
    .await;
    assert_eq!(provider.config_reads.load(SeqCst), 1);
    let (cold, _) = build(config).await;
    provider.config_unavailable.store(true, SeqCst);
    expect(
        call(&cold, Method::GET, &path, Value::Null, None).await,
        S::SERVICE_UNAVAILABLE,
    )
    .await;
    provider.config_unavailable.store(false, SeqCst);
    expect(
        call(&cold, Method::GET, &path, Value::Null, None).await,
        S::SERVICE_UNAVAILABLE,
    )
    .await;
    expect(
        call(
            &cold,
            Method::GET,
            &format!("{BROWSER}/capabilities"),
            Value::Null,
            None,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(provider.config_reads.load(SeqCst), 2);
    server.abort();
}

#[tokio::test]
async fn invalid_login_options_do_not_reach_owlauth_and_upstream_errors_are_classified() {
    let Some((_db, url, _pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let (app, _) = build(config(&provider, secret(url))).await;
    let path = format!("{BROWSER}/auth/owlauth/login");
    for input in [
        json!({"provider_key":""}),
        json!({"provider_key":"a".repeat(65)}),
        json!({"provider_key":"../github"}),
        json!({"provider_key":"gíthub"}),
        json!({"ui_locale":""}),
        json!({"ui_locale":"z"}),
        json!({"ui_locale":"a".repeat(36)}),
        json!({"ui_locale":"en_US"}),
    ] {
        let rejected = call(&app, Method::POST, &path, input, None).await;
        assert_eq!(
            expect(rejected, S::BAD_REQUEST).await["code"],
            "invalid_input"
        );
    }
    assert_eq!(provider.login_starts.load(SeqCst), 0);

    let missing = call(
        &app,
        Method::POST,
        &path,
        json!({"provider_key":"missing"}),
        None,
    )
    .await;
    assert_eq!(
        expect(missing, S::BAD_REQUEST).await["code"],
        "invalid_input"
    );
    for (upstream, code, input, expected, expected_code) in [
        (
            S::UNPROCESSABLE_ENTITY,
            "invalid_request",
            json!({"ui_locale":"xx-XX"}),
            S::BAD_REQUEST,
            "invalid_input",
        ),
        (
            S::BAD_REQUEST,
            "invalid_request",
            Value::Null,
            S::SERVICE_UNAVAILABLE,
            "identity_provider_unavailable",
        ),
        (
            S::BAD_REQUEST,
            "invalid_configuration",
            json!({"ui_locale":"en-US"}),
            S::SERVICE_UNAVAILABLE,
            "identity_provider_unavailable",
        ),
        (
            S::UNAUTHORIZED,
            "unauthorized",
            json!({"ui_locale":"en-US"}),
            S::SERVICE_UNAVAILABLE,
            "identity_provider_unavailable",
        ),
        (
            S::FORBIDDEN,
            "forbidden",
            json!({"ui_locale":"en-US"}),
            S::SERVICE_UNAVAILABLE,
            "identity_provider_unavailable",
        ),
        (
            S::INTERNAL_SERVER_ERROR,
            "internal",
            json!({"ui_locale":"en-US"}),
            S::SERVICE_UNAVAILABLE,
            "identity_provider_unavailable",
        ),
    ] {
        *provider.login_error.lock().unwrap() = Some((upstream, code));
        let rejected = call(&app, Method::POST, &path, input, None).await;
        assert_eq!(expect(rejected, expected).await["code"], expected_code);
    }
    assert_eq!(provider.login_starts.load(SeqCst), 7);
    server.abort();
}

#[tokio::test]
async fn pinned_login_uses_the_hosted_locale_and_logout_revokes_the_application_session() {
    let Some((_db, url, _pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let (app, _) = build(config(&provider, secret(url))).await;
    *provider.login_options.lock().unwrap() = Some(("github".into(), "pt-PT".into()));
    let callback = hosted_with_input(
        &app,
        &provider,
        false,
        None,
        json!({"provider_key":"github", "ui_locale":"pt-PT"}),
    )
    .await;
    let mut browser = Browser {
        cookie: cookie(&callback, "__Host-owlspace-session="),
        csrf: String::new(),
    };
    expect(callback, S::SEE_OTHER).await;
    assert!(provider.login_options.lock().unwrap().is_none());
    let session = format!("{BROWSER}/auth/session");
    let info = expect(
        call(&app, Method::GET, &session, Value::Null, Some(&browser)).await,
        S::OK,
    )
    .await;
    browser.csrf = info["csrf_token"].as_str().unwrap().into();
    expect(
        call(&app, Method::DELETE, &session, Value::Null, Some(&browser)).await,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(provider.logouts.load(SeqCst), 1);
    expect(
        call(&app, Method::GET, &session, Value::Null, Some(&browser)).await,
        S::UNAUTHORIZED,
    )
    .await;
    server.abort();
}

#[tokio::test]
async fn owlauth_cookie_age_follows_persisted_expiry_and_seven_day_cap() {
    use owlspace_server::auth::{BrowserSessionCookie, SessionAuthMethod};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    for upstream in [Duration::DAY, Duration::days(10)] {
        let (provider, server) = mock_with_session_lifetime(upstream).await;
        let (app, _) = build(config(&provider, secret(&url))).await;
        let before_callback = OffsetDateTime::now_utc();
        let callback = hosted(&app, &provider, false).await;
        let after_callback = OffsetDateTime::now_utc();
        let age: i64 = callback
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|header| header.to_str().ok())
            .find(|header| header.starts_with("__Host-owlspace-session="))
            .and_then(|header| {
                header
                    .split("; ")
                    .find_map(|part| part.strip_prefix("Max-Age="))
            })
            .expect("session Max-Age")
            .parse()
            .unwrap();
        let change = callback.extensions().get::<BrowserSessionCookie>().copied();
        expect(callback, S::SEE_OTHER).await;
        let (account_id, session_expiry, access_expiry): (Uuid, OffsetDateTime, OffsetDateTime) = sqlx::query_as(
            "SELECT account_id, expires_at, provider_access_expires_at FROM bff_sessions WHERE provider_session_id=$1",
        ).bind(provider.sid).fetch_one(&pool).await.unwrap();
        assert_eq!(
            change,
            Some(BrowserSessionCookie::Issued {
                account_id,
                max_age_secs: u32::try_from(age).unwrap(),
                method: SessionAuthMethod::OwlAuth,
            })
        );
        let cap = upstream.min(Duration::days(7));
        assert!((before_callback + cap..=after_callback + cap).contains(&session_expiry));
        assert!(
            ((session_expiry - after_callback).whole_seconds()
                ..=(session_expiry - before_callback).whole_seconds())
                .contains(&age)
        );
        assert!(age <= cap.whole_seconds());
        assert!(age > (access_expiry - before_callback).whole_seconds());
        server.abort();
    }
}

#[tokio::test]
async fn stable_owlauth_does_not_offer_idle_renewal_even_in_hybrid_mode() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock_with_session_lifetime(Duration::DAY).await;
    let (app, _) = build(ServerConfig {
        auth_local_password_enabled: true,
        auth_local_session_renewal_enabled: true,
        ..config(&provider, secret(url))
    })
    .await;
    let (browser, _) = hosted_session(&app, &provider).await;
    let context = expect(
        call(
            &app,
            Method::GET,
            &format!("{BROWSER}/auth/session"),
            Value::Null,
            Some(&browser),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(context["idle_renewal_available"], false);
    let expiry = || async {
        sqlx::query_scalar::<_, OffsetDateTime>(
            "SELECT expires_at FROM bff_sessions WHERE provider_session_id=$1",
        )
        .bind(provider.sid)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let before = expiry().await;
    let response = call(
        &app,
        Method::POST,
        &format!("{BROWSER}/auth/session/renew"),
        Value::Null,
        Some(&browser),
    )
    .await;
    assert!(!response.headers().contains_key(header::SET_COOKIE));
    expect(response, S::NO_CONTENT).await;
    assert_eq!(expiry().await, before);
    assert_eq!(provider.refreshes.load(SeqCst), 0);
    assert_eq!(provider.introspections.load(SeqCst), 0);
    server.abort();
}

#[tokio::test]
async fn late_local_renewal_cannot_replace_a_hosted_login_sent_without_prior_cookies() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock_with_session_lifetime(Duration::MINUTE).await;
    let email = "local@example.test";
    let (app, _) = build(ServerConfig {
        auth_local_password_enabled: true,
        auth_local_session_renewal_enabled: true,
        bootstrap_admin_email: Some(email.into()),
        bootstrap_admin_password: Some(secret(browser::PASSWORD)),
        mode: ServerMode::Core,
        gateway_url: Some(provider.origin.clone()),
        internal_shared_secret: Some(secret(GATEWAY_SECRET)),
        ..config(&provider, secret(url))
    })
    .await;
    let (local, local_info) = browser::login(&app, email, browser::PASSWORD).await;
    let (_, binding_a) = local.cookie.split_once("; ").unwrap();
    let (started, entered_exchange) = oneshot::channel();
    let (finish, release) = oneshot::channel();
    *provider.exchange_gate.lock().unwrap() = Some((started, release));
    let callback = tokio::spawn({
        let (app, provider) = (app.clone(), provider.clone());
        async move { hosted(&app, &provider, false).await }
    });
    tokio::time::timeout(std::time::Duration::from_secs(10), entered_exchange)
        .await
        .unwrap()
        .unwrap();
    let session_path = format!("{BROWSER}/auth/session");
    let renewal = call(
        &app,
        Method::POST,
        &format!("{session_path}/renew"),
        Value::Null,
        Some(&local),
    )
    .await;
    let proof_a = cookie(&renewal, browser::SESSION_COOKIE);
    assert_eq!(
        renewal.headers().get_all(header::SET_COOKIE).iter().count(),
        1
    );
    expect(renewal, S::NO_CONTENT).await;
    finish.send(()).unwrap();
    let callback = callback.await.unwrap();
    let login_cookies = browser::session_cookies(&callback);
    let (_, binding_b) = login_cookies.split_once("; ").unwrap();
    let age = |name: &str| {
        callback
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .find(|value| value.starts_with(name))
            .unwrap()
            .split("; ")
            .find_map(|part| part.strip_prefix("Max-Age="))
            .unwrap()
            .parse::<i64>()
            .unwrap()
    };
    assert!((1..=60).contains(&age(browser::SESSION_COOKIE)));
    assert!(age(browser::SESSION_BINDING_COOKIE) >= Duration::hours(168).whole_seconds());
    assert_ne!(binding_a, binding_b);

    // Apply the completed B login first, then deliver the old renewal response.
    let delayed = Browser {
        cookie: format!("{proof_a}; {binding_b}"),
        csrf: local.csrf.clone(),
    };
    let hosted = Browser {
        cookie: login_cookies,
        csrf: String::new(),
    };
    expect(callback, S::SEE_OTHER).await;
    let get = |browser| call(&app, Method::GET, &session_path, Value::Null, Some(browser));
    let hosted_info = expect(get(&hosted).await, S::OK).await;
    assert_ne!(hosted_info["account_id"], local_info["account_id"]);
    expect(get(&delayed).await, S::UNAUTHORIZED).await;
    let workspace = scope(&pool).await.workspace_id;
    expect(
        browser_carrier_response(&app, workspace, &delayed).await,
        S::UNAUTHORIZED,
    )
    .await;
    // Another browser with its own matching cookies keeps A's session.
    assert_eq!(
        expect(get(&local).await, S::OK).await["account_id"],
        local_info["account_id"]
    );
    reserve_browser_carrier(&app, workspace, &local).await;
    server.abort();
}

#[tokio::test]
async fn owlauth_callback_replaces_the_verified_cookie_subscription() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let mut configuration = config(&provider, secret(url));
    // RFC 8291 appendix A public test key pair. No outbound request is made by this test.
    let point =
        "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8";
    configuration.web_push_vapid_public_key = Some(point.into());
    configuration.web_push_vapid_private_key =
        Some(secret("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw"));
    configuration.web_push_vapid_subject = Some("mailto:push@example.test".into());
    let app = ServerBuilder::multi_organization(configuration)
        .build()
        .await
        .unwrap();
    let (prior, _) = hosted_session(&app, &provider).await;
    let session: Uuid = prior
        .cookie
        .split_once('=')
        .unwrap()
        .1
        .split_once('.')
        .unwrap()
        .0
        .parse()
        .unwrap();
    let generation = || {
        sqlx::query_scalar::<_, i64>(
        "SELECT push_enrollment_generation FROM bff_sessions WHERE id = $1 AND revoked_at IS NULL",
    ).bind(session).fetch_one(&pool)
    };
    let path = format!("{BROWSER}/push-subscriptions");
    let receipt = expect(call(&app, Method::PUT, &path,
        json!({"endpoint": "https://push.example.test/fixture", "keys": {"p256dh": point, "auth": B64.encode([7;16])}}),
        Some(&prior)).await, S::OK).await;
    assert_callback_failure(
        &hosted_replacing(&app, &provider, true, Some(&prior)).await,
        "/login?auth_error=failed",
        false,
    );
    let get = || call(&app, Method::GET, &path, Value::Null, Some(&prior));
    assert_eq!(
        expect(get().await, S::OK).await,
        json!({"subscriptions": [receipt]})
    );
    assert_eq!(generation().await.unwrap(), 0);
    let count =
        || sqlx::query_scalar::<_, i64>("SELECT count(*) FROM bff_sessions").fetch_one(&pool);
    let before = count().await.unwrap();
    sqlx::query("ALTER TABLE bff_sessions ADD CONSTRAINT fixture_fail_cleanup CHECK (push_enrollment_generation = 0) NOT VALID")
        .execute(&pool).await.unwrap();
    assert_callback_failure(
        &hosted_replacing(&app, &provider, false, Some(&prior)).await,
        "/login?auth_error=failed",
        true,
    );
    assert_eq!(count().await.unwrap(), before);
    assert_eq!(generation().await.unwrap(), 0);
    assert_eq!(
        expect(get().await, S::OK).await,
        json!({"subscriptions": [receipt]})
    );
    sqlx::query("ALTER TABLE bff_sessions DROP CONSTRAINT fixture_fail_cleanup")
        .execute(&pool)
        .await
        .unwrap();
    expect(
        hosted_replacing(&app, &provider, false, Some(&prior)).await,
        S::SEE_OTHER,
    )
    .await;
    assert_eq!(
        expect(get().await, S::OK).await,
        json!({"subscriptions": []})
    );
    assert_eq!(count().await.unwrap(), before + 1);
    assert_eq!(generation().await.unwrap(), 1);
    server.abort();
}

#[tokio::test]
async fn owlauth_callback_returns_to_the_mounted_login_page_on_failure() {
    let Some((_db, url, _pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    for (base, login) in [("/", "/login"), ("/app", "/app/login")] {
        let (app, _) = build(ServerConfig {
            pwa_base_path: base.into(),
            ..config(&provider, secret(&url))
        })
        .await;
        let (pending, state) = start_hosted(&app, &provider, Value::Null).await;
        let browser = Browser {
            cookie: pending,
            csrf: String::new(),
        };
        for (query, cookie, code, clear_pending) in [
            (
                format!("error=access_denied&state={state}&error_description=private"),
                Some(&browser),
                "cancelled",
                true,
            ),
            (
                format!("error=provider_unavailable&state={state}"),
                Some(&browser),
                "unavailable",
                true,
            ),
            (
                format!("error=provider_error&state={state}"),
                Some(&browser),
                "failed",
                true,
            ),
            (
                "error=access_denied&state=wrong".into(),
                Some(&browser),
                "failed",
                false,
            ),
            (
                format!("error=access_denied&state={state}"),
                None,
                "failed",
                false,
            ),
            (
                format!("error=access_denied&state={state}&state={state}"),
                Some(&browser),
                "failed",
                false,
            ),
            (
                format!("error=access_denied&state={state}&handoff_code=opaque-handoff"),
                Some(&browser),
                "failed",
                false,
            ),
        ] {
            let path = format!("{CALLBACK}?{query}");
            let response = call(&app, Method::GET, &path, Value::Null, cookie).await;
            assert_callback_failure(
                &response,
                &format!("{login}?auth_error={code}"),
                clear_pending,
            );
        }
        assert_eq!(provider.exchanges.load(SeqCst), 0);
    }
    server.abort();
}

#[tokio::test]
async fn owlauth_callback_preserves_the_pending_login_from_a_newer_tab() {
    let Some((_db, url, _pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let (app, _) = build(config(&provider, secret(url))).await;
    let (_, older_state) = start_hosted(&app, &provider, Value::Null).await;
    let (pending, current_state) = start_hosted(&app, &provider, Value::Null).await;
    assert_ne!(older_state, current_state);
    for result in [
        "error=expired",
        "error=access_denied",
        "handoff_code=opaque-handoff",
    ] {
        let response =
            callback_with_cookie(&app, &format!("{result}&state={older_state}"), &pending).await;
        assert_callback_failure(&response, "/login?auth_error=failed", false);
    }
    assert_eq!(provider.exchanges.load(SeqCst), 0);

    let response = callback_with_cookie(
        &app,
        &format!("handoff_code=opaque-handoff&state={current_state}"),
        &pending,
    )
    .await;
    assert_eq!(response.headers()[header::LOCATION], "/");
    assert!(
        response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .any(|cookie| {
                cookie
                    .to_str()
                    .unwrap()
                    .starts_with(&format!("{PENDING_COOKIE}; Max-Age=0;"))
            })
    );
    expect(response, S::SEE_OTHER).await;
    assert_eq!(provider.exchanges.load(SeqCst), 1);
    server.abort();
}

#[tokio::test]
async fn owlauth_callback_recognizes_timeout_without_extending_the_handoff_deadline() {
    let Some((_db, url, _pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let (app, _) = build(config(&provider, secret(url))).await;
    // The fixture gives the sealed deadline directly, without waiting for real time to pass.
    for (lifetime, result, error, clear_pending) in [
        (600, "error=expired", "expired", true),
        (-1, "error=expired", "expired", true),
        (-1150, "handoff_code=opaque-handoff", "expired", true),
        (-1, "error=access_denied", "expired", true),
        (
            -1,
            "error=expired&handoff_code=opaque-handoff",
            "failed",
            false,
        ),
        (-1, "error=expired&error=expired", "failed", false),
        (-1201, "error=expired", "failed", true),
        (-1201, "handoff_code=opaque-handoff", "failed", true),
    ] {
        provider.login_lifetime_secs.store(lifetime, SeqCst);
        let (pending, state) = start_hosted(&app, &provider, Value::Null).await;
        let response =
            callback_with_cookie(&app, &format!("{result}&state={state}"), &pending).await;
        assert_callback_failure(
            &response,
            &format!("/login?auth_error={error}"),
            clear_pending,
        );
    }
    let damaged = callback_with_cookie(
        &app,
        "error=expired&state=arbitrary",
        &format!("{PENDING_COOKIE}invalid"),
    )
    .await;
    assert_callback_failure(&damaged, "/login?auth_error=failed", true);
    assert_eq!(provider.exchanges.load(SeqCst), 0);
    server.abort();
}

#[tokio::test]
async fn owlauth_callback_handles_provider_outages_and_preserves_rate_limiting() {
    let Some((_db, url, _pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let (app, _) = build(config(&provider, secret(url))).await;
    provider.exchange_unavailable.store(true, SeqCst);
    let callback = hosted(&app, &provider, false).await;
    assert_callback_failure(&callback, "/login?auth_error=unavailable", true);
    assert_eq!(provider.exchanges.load(SeqCst), 1);
    for _ in 1..60 {
        let response = call(&app, Method::GET, CALLBACK, Value::Null, None).await;
        assert_callback_failure(&response, "/login?auth_error=failed", false);
    }
    let (pending, state) = start_hosted(&app, &provider, Value::Null).await;
    let limited = callback_with_cookie(
        &app,
        &format!("handoff_code=opaque-handoff&state={state}"),
        &pending,
    )
    .await;
    assert!(!limited.headers().contains_key(header::SET_COOKIE));
    assert_eq!(provider.exchanges.load(SeqCst), 1);
    assert_eq!(
        expect(limited, S::TOO_MANY_REQUESTS).await["code"],
        "rate_limited"
    );
    server.abort();
}

#[tokio::test]
async fn owlauth_callback_resumes_only_allowed_spa_paths() {
    let Some((_db, url, _pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let app = ServerBuilder::multi_organization(ServerConfig {
        pwa_base_path: "/app".into(),
        ..config(&provider, secret(url))
    })
    .build()
    .await
    .unwrap();
    let invite = format!("/app/invite/{}", "a".repeat(64));
    let registration = expect(call(&app, Method::POST, "/api/oauth/register", json!({
        "client_name":"Test client", "redirect_uris":["http://127.0.0.1:8000/callback"], "token_endpoint_auth_method":"none"
    }), None).await, S::CREATED).await;
    let query = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("client_id", registration["client_id"].as_str().unwrap()),
            ("redirect_uri", "http://127.0.0.1:8000/callback"),
            ("response_type", "code"),
            (
                "code_challenge",
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
            ),
            ("code_challenge_method", "S256"),
            ("resource", "http://localhost:8080/api/mcp"),
            ("state", r"opaque + state\tail"),
        ])
        .finish();
    let authorize = call(
        &app,
        Method::GET,
        &format!("/app/oauth/authorize?{query}"),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(authorize.status(), S::SEE_OTHER);
    let consent = authorize.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(consent.starts_with("/app/oauth/consent?"));
    assert!(consent.ends_with("state=opaque+%2B+state%5Ctail"));
    let open = "/app/open/profile-tools-2".to_owned();
    for path in [&invite, &consent, &open] {
        let callback =
            hosted_with_input(&app, &provider, false, None, json!({"return_to":path})).await;
        assert_eq!(callback.headers()[header::LOCATION], path.as_str());
        expect(callback, S::SEE_OTHER).await;
    }
    let long = format!("{consent}{}", "a".repeat(2048));
    let extra = format!("{consent}&return_to=other");
    let malformed = format!("{consent}%0A");
    for path in [
        "https://other.example/app/oauth/consent",
        "//other.example/app/oauth/consent",
        "/app//other.example",
        "/app/\\other.example",
        "/app/%2e%2e/oauth/consent",
        "/app/%2foauth/consent",
        "/app/oauth/consent?state=incomplete",
        "/application/invite/token",
        "/oauth/consent?state=outside",
        "/open/profile-tools",
        "/app/open/profile-tools/extra",
        "/app/open/profile%2Dtools",
        "/app/open/profile-tools?",
        "/app/open/profile-tools#",
        r"/app/open/profile\tools",
        &long,
        &extra,
        &malformed,
    ] {
        let callback =
            hosted_with_input(&app, &provider, false, None, json!({"return_to":path})).await;
        assert_eq!(callback.headers()[header::LOCATION], "/app/");
        expect(callback, S::SEE_OTHER).await;
    }
    let callback = hosted(&app, &provider, false).await;
    assert_eq!(callback.headers()[header::LOCATION], "/app/");
    server.abort();
}

#[tokio::test]
async fn explicit_organization_creation_names_its_initial_workspace() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let app = ServerBuilder::multi_organization(config(&provider, secret(url)))
        .build()
        .await
        .unwrap();
    let (browser, _) = hosted_session(&app, &provider).await;

    for (input, expected) in [
        (json!({"name":"  Acme  "}), ("Acme", "Acme")),
        (
            json!({"name":"Studio", "workspace_name":" \t "}),
            ("Studio", "Studio"),
        ),
        (
            json!({"name":"Lab", "workspace_name":"  Research  "}),
            ("Lab", "Research"),
        ),
    ] {
        let created = super::post(&app, "/organizations", input, &browser, S::CREATED).await;
        let default_id: Uuid =
            serde_json::from_value(created["default_workspace_id"].clone()).unwrap();
        let names: (String, String) = sqlx::query_as(
            "SELECT o.name, w.name FROM organizations o
             JOIN workspaces w ON (w.organization_id, w.id) = (o.id, o.default_workspace_id)
             WHERE w.id = $1",
        )
        .bind(default_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(names, (expected.0.into(), expected.1.into()));
    }
    let counts = || {
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT (SELECT count(*) FROM organizations), (SELECT count(*) FROM workspaces)",
        )
        .fetch_one(&pool)
    };
    let before = counts().await.unwrap();
    super::post(
        &app,
        "/organizations",
        json!({"name":"Invalid\0team", "workspace_name":"Valid workspace"}),
        &browser,
        S::BAD_REQUEST,
    )
    .await;
    for invalid in ["界".repeat(129), "invalid\0name".into()] {
        super::post(
            &app,
            "/organizations",
            json!({"name":"Rejected", "workspace_name":invalid}),
            &browser,
            S::BAD_REQUEST,
        )
        .await;
    }
    assert_eq!(counts().await.unwrap(), before);
    server.abort();
}

#[tokio::test]
async fn first_multi_organization_login_creates_one_invitable_team() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let db = secret(&url);
    let (provider, server) = mock().await;
    let app = ServerBuilder::multi_organization(config(&provider, db))
        .build()
        .await
        .unwrap();
    let (browser, account) = hosted_session(&app, &provider).await;
    assert_eq!(hosted_session(&app, &provider).await.1, account);
    let rows: Vec<(String, String, bool, String)> = sqlx::query_as(
        "SELECT o.kind, om.role, w.name = o.name, m.role FROM organizations o
         JOIN organization_members om ON om.organization_id = o.id AND om.account_id = $1
         JOIN workspaces w ON (w.organization_id, w.id) = (o.id, o.default_workspace_id)
         JOIN members m ON (m.organization_id, m.workspace_id, m.account_id) = (om.organization_id, w.id, om.account_id)",
    )
    .bind(account)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [("team".into(), "owner".into(), true, "admin".into())]
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM organizations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let created = expect(
        call(
            &app,
            Method::POST,
            "/api/browser/organizations",
            json!({"name":"Second team"}),
            Some(&browser),
        )
        .await,
        S::CREATED,
    )
    .await;
    let org_id: Uuid = serde_json::from_value(created["organization_id"].clone()).unwrap();
    let route = format!("{BROWSER}/organizations/{org_id}");
    expect(
        call(
            &app,
            Method::PATCH,
            &route,
            json!({"name":"Other team"}),
            Some(&browser),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let fixed =
        owlspace_server::authority::Authority::new(owlspace_types::TenancyMode::SingleOrganization);
    let mut tx = pool.begin().await.unwrap();
    fixed
        .bootstrap_single(&mut tx, account, "Hidden fixed tenant")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let discovery = expect(
        call(
            &app,
            Method::GET,
            "/api/browser/auth/session",
            Value::Null,
            Some(&browser),
        )
        .await,
        S::OK,
    )
    .await;
    let organizations = discovery["organizations"].as_array().unwrap();
    assert_eq!(organizations.len(), 2);
    assert!(organizations.iter().all(|org| org["kind"] == "team"));
    let new_team = organizations
        .iter()
        .find(|org| org["organization_id"] == json!(org_id))
        .unwrap();
    assert_eq!(new_team["name"], "Other team");
    assert_eq!(
        new_team["workspaces"][0]["workspace_id"],
        created["default_workspace_id"]
    );
    assert_eq!(new_team["workspaces"][0]["is_default"], true);
    assert_eq!(provider.introspections.load(SeqCst), 0);
    server.abort();
}

async fn browser_carrier_response(
    app: &Router,
    workspace_id: Uuid,
    browser: &Browser,
) -> axum::response::Response {
    app.clone()
        .oneshot(
            Request::post("/internal/ws/auth")
                .header(header::AUTHORIZATION, format!("Bearer {GATEWAY_SECRET}"))
                .header(header::ORIGIN, ORIGIN)
                .header(header::COOKIE, &browser.cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"kind": "browser", "workspace_id": workspace_id}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn reserve_browser_carrier(app: &Router, workspace_id: Uuid, browser: &Browser) -> Value {
    expect(
        browser_carrier_response(app, workspace_id, browser).await,
        S::OK,
    )
    .await
}

async fn open_browser_carrier(app: &Router, carrier: &Value) -> i64 {
    expect(
        app.clone()
            .oneshot(
                Request::post("/internal/ws/event")
                    .header(header::AUTHORIZATION, format!("Bearer {GATEWAY_SECRET}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({"carrier": carrier, "event": {"type": "ws_open"}}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap(),
        S::NO_CONTENT,
    )
    .await;
    carrier["epoch"].as_i64().unwrap()
}

async fn refresh_carrier_deadlines(
    pool: &sqlx::PgPool,
    epoch: i64,
) -> (OffsetDateTime, OffsetDateTime, Option<OffsetDateTime>) {
    sqlx::query_as(
        "SELECT c.authority_expires_at, s.expires_at, s.refresh_deadline FROM ws_connections c
        JOIN bff_sessions s ON s.id = c.bff_session_id WHERE c.connection_epoch = $1",
    )
    .bind(epoch)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "follow one carrier through refresh success and another through a lost refresh"
)]
async fn browser_carriers_follow_owlauth_refresh_deadlines() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let db = secret(&url);
    let (provider, server) = mock().await;
    let cfg = ServerConfig {
        mode: ServerMode::Core,
        gateway_url: Some(provider.origin.clone()),
        internal_shared_secret: Some(secret(GATEWAY_SECRET)),
        ..config(&provider, db)
    };
    let built = ServerBuilder::multi_organization(cfg)
        .build_server()
        .await
        .unwrap();
    let (app, jobs) = (built.router, built.jobs.unwrap());
    let (successful, _) = hosted_session(&app, &provider).await;
    let (abandoned, _) = hosted_session(&app, &provider).await;
    let (organization_id, workspace_id) =
        sqlx::query_as("SELECT id, default_workspace_id FROM organizations")
            .fetch_one(&pool)
            .await
            .unwrap();
    let input = grant(
        WorkspaceScope {
            organization_id,
            workspace_id,
        },
        "write",
    );
    let limit = std::time::Duration::from_secs(3);
    let mut successful_epochs = None;
    for (browser, should_complete) in [(successful, true), (abandoned, false)] {
        let carrier = reserve_browser_carrier(&app, workspace_id, &browser).await;
        let epoch = open_browser_carrier(&app, &carrier).await;
        let (original, session_expiry, no_refresh) = refresh_carrier_deadlines(&pool, epoch).await;
        assert_eq!((original, no_refresh), (session_expiry, None));
        sqlx::query(
            "UPDATE bff_sessions s SET provider_access_expires_at = clock_timestamp()
            FROM ws_connections c WHERE c.connection_epoch = $1 AND s.id = c.bff_session_id",
        )
        .bind(epoch)
        .execute(&pool)
        .await
        .unwrap();
        let (started_tx, started) = oneshot::channel();
        let (release, release_rx) = oneshot::channel();
        *provider.refresh_gate.lock().unwrap() = Some((started_tx, release_rx));
        let (request_app, request_browser, payload) = (app.clone(), browser.clone(), input.clone());
        let refresh = tokio::spawn(async move {
            call(
                &request_app,
                Method::POST,
                &format!("{BROWSER}/pats"),
                payload,
                Some(&request_browser),
            )
            .await
        });
        tokio::time::timeout(limit, started).await.unwrap().unwrap();
        let (capped, long_expiry, deadline) = refresh_carrier_deadlines(&pool, epoch).await;
        assert_eq!(Some(capped), deadline);
        assert!(capped < long_expiry);

        let mid_refresh = reserve_browser_carrier(&app, workspace_id, &browser).await;
        let mid_epoch = open_browser_carrier(&app, &mid_refresh).await;
        assert_eq!(refresh_carrier_deadlines(&pool, mid_epoch).await.0, capped);
        if should_complete {
            release.send(()).unwrap();
            let reply = refresh.await.unwrap();
            assert_eq!(
                reply.headers()[NEXT_WAKE_AT_HEADER].to_str().unwrap(),
                capped.format(&Rfc3339).unwrap()
            );
            expect(reply, S::CREATED).await;
            for live in [epoch, mid_epoch] {
                assert_eq!(
                    refresh_carrier_deadlines(&pool, live).await,
                    (original, original, None)
                );
            }
            successful_epochs = Some([epoch, mid_epoch]);
            continue;
        }
        // Simulate cancellation after Core committed the refresh claim, then advance
        // the persisted deadlines together by 30 seconds without a wall-clock sleep.
        refresh.abort();
        assert!(refresh.await.unwrap_err().is_cancelled());
        let _ = release.send(());
        sqlx::query(
            "WITH elapsed AS (
            UPDATE bff_sessions s SET refresh_deadline = statement_timestamp() - interval '1 second'
            FROM ws_connections c WHERE c.connection_epoch = $1 AND s.id = c.bff_session_id
            RETURNING s.id, s.refresh_deadline
        ) UPDATE ws_connections c SET authority_expires_at = elapsed.refresh_deadline
            FROM elapsed WHERE c.bff_session_id = elapsed.id",
        )
        .bind(epoch)
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(jobs.run_due_jobs(None).await.unwrap().processed, 4); // Two expirations and two kicks.
        let mut kicks = provider.kicked_epochs.lock().unwrap().clone();
        kicks.sort_unstable();
        assert_eq!(kicks, [epoch, mid_epoch]);
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM ws_connections WHERE connection_epoch = ANY($1) AND kick_requested_at IS NULL")
            .bind(successful_epochs.unwrap().as_slice()).fetch_one(&pool).await.unwrap(), 2);
    }
    server.abort();
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "follow one bound identity through login, refresh, webhook revocation and recovery"
)]
async fn jwks_handoff_live_introspection_fenced_refresh_webhooks_and_operator_recovery() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let db = secret(&url);
    let (provider, server) = mock().await;
    let (app, _) = build(config(&provider, db)).await;
    let denied = browser::request(
        &app,
        Method::POST,
        &format!("{BROWSER}/auth/owlauth/login"),
        Value::Null,
        None,
        "null",
    )
    .await;
    expect(denied, S::FORBIDDEN).await;
    assert!(provider.pending.lock().unwrap().is_none());
    assert_callback_failure(
        &hosted(&app, &provider, true).await,
        "/login?auth_error=failed",
        false,
    );
    assert_eq!(provider.exchanges.load(SeqCst), 0);
    provider.wrong_jwt.store(true, SeqCst);
    assert_callback_failure(
        &hosted(&app, &provider, false).await,
        "/login?auth_error=failed",
        true,
    );
    provider.wrong_jwt.store(false, SeqCst);
    let (browser, account) = hosted_session(&app, &provider).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM organization_members")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    let (envelope, verifier): (Vec<u8>, Vec<u8>) =
        sqlx::query_as("SELECT provider_tokens,verifier FROM bff_sessions WHERE account_id=$1")
            .bind(account)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(verifier.len(), 32);
    assert!(envelope.len() > REFRESH.len());
    assert!(
        !envelope
            .windows(REFRESH.len())
            .any(|part| part == REFRESH.as_bytes())
    );
    assert!(!browser.cookie.contains(REFRESH));

    let ambiguity = Uuid::new_v4();
    sqlx::query("INSERT INTO accounts (id,email,display_name) VALUES ($1,'login@example.test','Different Account')").bind(ambiguity).execute(&pool).await.unwrap();
    let failed = grant_owner(&provider, &url, &["--email", "login@example.test"]).await;
    assert!(!failed.status.success());
    assert!(
        String::from_utf8_lossy(&failed.stdout).contains("use --account-id or --sub")
            || String::from_utf8_lossy(&failed.stderr).contains("use --account-id or --sub")
    );
    let grant_owner_result =
        grant_owner(&provider, &url, &["--sub", &provider.subject.to_string()]).await;
    assert!(
        grant_owner_result.status.success(),
        "{} {}",
        String::from_utf8_lossy(&grant_owner_result.stdout),
        String::from_utf8_lossy(&grant_owner_result.stderr)
    );
    let role:(String,String) = sqlx::query_as("SELECT o.role,w.role FROM organization_members o JOIN members w USING (account_id,organization_id) WHERE o.account_id=$1").bind(account).fetch_one(&pool).await.unwrap();
    assert_eq!(role, ("owner".into(), "admin".into()));
    let input = grant(scope(&pool).await, "write");
    let pat_path = format!("{BROWSER}/pats");
    provider.active.store(false, SeqCst);
    expect(
        call(&app, Method::POST, &pat_path, input.clone(), Some(&browser)).await,
        S::UNAUTHORIZED,
    )
    .await;
    provider.active.store(true, SeqCst);
    provider.wrong_introspection.store(true, SeqCst);
    expect(
        call(&app, Method::POST, &pat_path, input.clone(), Some(&browser)).await,
        S::UNAUTHORIZED,
    )
    .await;
    provider.wrong_introspection.store(false, SeqCst);

    sqlx::query(
        "UPDATE bff_sessions SET provider_access_expires_at=clock_timestamp() WHERE account_id=$1",
    )
    .bind(account)
    .execute(&pool)
    .await
    .unwrap();
    let introspections = provider.introspections.load(SeqCst);
    let (started_tx, started_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    *provider.refresh_gate.lock().unwrap() = Some((started_tx, release_rx));
    let request = || call(&app, Method::POST, &pat_path, input.clone(), Some(&browser));
    let (winner, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(request(), async {
            started_rx
                .await
                .expect("first refresh reached the provider");
            assert_eq!(request().await.status(), S::SERVICE_UNAVAILABLE);
            assert_eq!(provider.refreshes.load(SeqCst), 1);
            release_tx.send(()).expect("release the first refresh");
        })
    })
    .await
    .expect("both requests settle while forcing refresh overlap");
    assert_eq!(winner.status(), S::CREATED);
    assert_eq!(provider.refreshes.load(SeqCst), 1);
    assert_eq!(provider.introspections.load(SeqCst), introspections + 1);
    expect(
        call(
            &app,
            Method::POST,
            &format!("{BROWSER}/pat-exchange-codes"),
            input.clone(),
            Some(&browser),
        )
        .await,
        S::CREATED,
    )
    .await;

    sqlx::query("UPDATE accounts SET avatar_bytes=$2, avatar_mime='image/png', avatar_sha256=$3 WHERE id=$1")
        .bind(account).bind(b"\x89PNG\r\n\x1a\n".as_slice()).bind([8_u8; 32].as_slice()).execute(&pool).await.unwrap();
    let mut updated = event(&provider, "user.projection.updated", APP, 4, "Newest");
    updated["projection"]["picture_url"] = Value::Null;
    expect(
        webhook(&app, &updated, &CURRENT, 301).await,
        S::UNAUTHORIZED,
    )
    .await;
    expect(webhook(&app, &updated, &[11; 32], 0).await, S::UNAUTHORIZED).await;
    expect(
        webhook(
            &app,
            &event(
                &provider,
                "user.projection.updated",
                "wrong-app",
                4,
                "Wrong",
            ),
            &CURRENT,
            0,
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    expect(webhook(&app,&json!({"event_type":"webhook.test","application_id":provider.app_id,"event_id":Uuid::new_v4()}),&PREVIOUS,0).await,S::NO_CONTENT).await;
    for delivery in [
        &updated,
        &updated,
        &event(&provider, "user.projection.created", APP, 2, "Stale"),
    ] {
        expect(webhook(&app, delivery, &CURRENT, 0).await, S::NO_CONTENT).await;
    }
    assert!(sqlx::query_scalar::<_, bool>("SELECT avatar_bytes IS NULL AND avatar_sha256 IS NULL AND avatar_mime IS NULL FROM accounts WHERE id=$1")
        .bind(account).fetch_one(&pool).await.unwrap());
    let late = event(
        &provider,
        "user.projection.disabled",
        APP,
        3,
        "Disable before update",
    );
    expect(webhook(&app, &late, &CURRENT, 0).await, S::NO_CONTENT).await;
    let profile:(String,String,i64,i64) = sqlx::query_as("SELECT a.display_name,a.status,r.revision,r.disabled_revision FROM accounts a JOIN identity_bindings b ON b.account_id=a.id JOIN projection_revisions r USING (project_id,subject) WHERE a.id=$1").bind(account).fetch_one(&pool).await.unwrap();
    assert_eq!(profile, ("Newest".into(), "disabled".into(), 4, 3));
    let inactive:(i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM bff_sessions WHERE account_id=$1 AND revoked_at IS NULL), (SELECT count(*) FROM personal_access_tokens WHERE account_id=$1 AND revoked_at IS NULL), (SELECT count(*) FROM pat_exchange_codes WHERE account_id=$1 AND revoked_at IS NULL)").bind(account).fetch_one(&pool).await.unwrap();
    assert_eq!(inactive, (0, 0, 0));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM webhook_receipts")
            .fetch_one(&pool)
            .await
            .unwrap(),
        4
    );

    provider.revision.store(4, SeqCst);
    assert_callback_failure(
        &hosted(&app, &provider, false).await,
        "/login?auth_error=failed",
        true,
    );
    assert!(
        grant_owner(&provider, &url, &["--account-id", &account.to_string()])
            .await
            .status
            .success()
    );
    let (fresh, id) = hosted_session(&app, &provider).await;
    assert_eq!(id, account);
    sqlx::query("UPDATE bff_sessions SET refresh_claim=$2,refresh_deadline=clock_timestamp() WHERE account_id=$1 AND revoked_at IS NULL").bind(account).bind(Uuid::new_v4()).execute(&pool).await.unwrap();
    expect(
        call(
            &app,
            Method::GET,
            &format!("{BROWSER}/auth/session"),
            Value::Null,
            Some(&fresh),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    assert_eq!(provider.refreshes.load(SeqCst), 1);

    provider.active.store(false, SeqCst);
    let disabled = event(&provider, "user.projection.disabled", APP, 5, "Disabled");
    expect(webhook(&app, &disabled, &CURRENT, 0).await, S::NO_CONTENT).await;
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT status FROM accounts WHERE id=$1")
            .bind(account)
            .fetch_one(&pool)
            .await
            .unwrap(),
        "disabled"
    );
    assert!(
        !grant_owner(&provider, &url, &["--account-id", &account.to_string()])
            .await
            .status
            .success()
    );
    provider.active.store(true, SeqCst);

    provider.revision.store(8, SeqCst);
    for mismatch in [1, 2] {
        provider.user_reads.store(0, SeqCst);
        provider.recovery_mismatch.store(mismatch, SeqCst);
        assert!(
            !grant_owner(&provider, &url, &["--account-id", &account.to_string()])
                .await
                .status
                .success()
        );
        assert_eq!(provider.user_reads.load(SeqCst), 2);
    }
    provider.recovery_mismatch.store(0, SeqCst);
    assert!(
        grant_owner(&provider, &url, &["--account-id", &account.to_string()])
            .await
            .status
            .success()
    );
    expect(webhook(&app, &disabled, &CURRENT, 0).await, S::NO_CONTENT).await;
    let (recovered, id) = hosted_session(&app, &provider).await;
    assert_eq!(id, account);
    expect(
        call(&app, Method::POST, &pat_path, input, Some(&recovered)).await,
        S::CREATED,
    )
    .await;
    let late_disable = event(
        &provider,
        "user.projection.disabled",
        APP,
        7,
        "Delayed disable",
    );
    expect(
        webhook(&app, &late_disable, &CURRENT, 0).await,
        S::NO_CONTENT,
    )
    .await;
    expect(
        call(
            &app,
            Method::GET,
            &format!("{BROWSER}/auth/session"),
            Value::Null,
            Some(&recovered),
        )
        .await,
        S::OK,
    )
    .await;
    let live: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM personal_access_tokens WHERE account_id=$1 AND revoked_at IS NULL",
    )
    .bind(account)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(live, 1);
    server.abort();
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one owner lifecycle tests both disable origins"
)]
async fn hybrid_owner_recovery_preserves_a_local_administration_disable() {
    use owlspace_server::auth::OwnerSelector;
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let hybrid = ServerConfig {
        auth_local_password_enabled: true,
        auth_local_signup_enabled: true,
        ..config(&provider, secret(url))
    };
    let (app, _) = build(hybrid.clone()).await;
    let (_, account) = hosted_session(&app, &provider).await;
    let grant = || {
        ServerBuilder::single_organization(hybrid.clone())
            .grant_owner(OwnerSelector::AccountId(account))
    };
    assert_eq!(grant().await.unwrap(), account);
    let disabled_by_owlauth = || {
        sqlx::query_as::<_, (String, bool)>(
            "SELECT status,disabled_by_owlauth FROM accounts WHERE id=$1",
        )
        .bind(account)
        .fetch_one(&pool)
    };

    provider.active.store(false, SeqCst);
    let upstream_disable = event(
        &provider,
        "user.projection.disabled",
        APP,
        2,
        "Upstream disable",
    );
    expect(
        webhook(&app, &upstream_disable, &CURRENT, 0).await,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(
        disabled_by_owlauth().await.unwrap(),
        ("disabled".into(), true)
    );
    assert!(grant().await.is_err());
    provider.active.store(true, SeqCst);
    provider.revision.store(3, SeqCst);
    assert_eq!(grant().await.unwrap(), account);
    assert_eq!(
        disabled_by_owlauth().await.unwrap(),
        ("active".into(), false)
    );
    let (restored, id) = hosted_session(&app, &provider).await;
    assert_eq!(id, account);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM organization_members WHERE role='owner' AND active"
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        1
    );

    let (local, local_info) = crate::common::auth::session(
        call(
            &app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            crate::common::auth::registration("second-owner@example.test"),
            None,
        )
        .await,
    )
    .await;
    let (local_id, organization): (Uuid, Uuid) = sqlx::query_as(
        "SELECT account_id,organization_id FROM organization_members WHERE role='member'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(local_info["account_id"], json!(local_id));
    expect(
        call(
            &app,
            Method::PUT,
            &format!("{BROWSER}/organizations/{organization}/members/{local_id}"),
            json!({"role":"owner"}),
            Some(&restored),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let revision: i64 = sqlx::query_scalar("SELECT access_revision FROM accounts WHERE id=$1")
        .bind(account)
        .fetch_one(&pool)
        .await
        .unwrap();
    expect(
        call(
            &app,
            Method::POST,
            &format!("{BROWSER}/accounts/{account}/disable"),
            json!({"expected_revision":revision}),
            Some(&local),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let later_disable = event(
        &provider,
        "user.projection.disabled",
        APP,
        4,
        "Later upstream disable",
    );
    expect(
        webhook(&app, &later_disable, &CURRENT, 0).await,
        S::NO_CONTENT,
    )
    .await;
    provider.revision.store(5, SeqCst);
    assert!(grant().await.is_err());
    assert_eq!(
        disabled_by_owlauth().await.unwrap(),
        ("disabled".into(), false)
    );
    server.abort();
}

#[tokio::test]
async fn account_quota_rejection_is_an_uncached_browser_conflict() {
    use owlspace_server::authority::{Authority, HumanCaller, OrgRole};
    use owlspace_types::TenancyMode;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let app = ServerBuilder::multi_organization(config(&provider, secret(url)))
        .with_quota_policy(crate::authority::OwnerAllowance)
        .build()
        .await
        .unwrap();
    let (browser, owner) = hosted_session(&app, &provider).await;
    let request = || {
        call(
            &app,
            Method::POST,
            "/api/browser/organizations",
            json!({"name":"Second team"}),
            Some(&browser),
        )
    };
    let (left, right) = tokio::join!(request(), request());
    for response in [left, right] {
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let body = expect(response, S::CONFLICT).await;
        assert_eq!(body["scope"], "account");
        assert_eq!(body["code"], "quota_exceeded");
        assert!(body.get("organization_id").is_none());
        assert_eq!(body["current"], 1);
        assert_eq!(body["manage_url"], "/account/organization-ownership");
    }
    let org: Uuid = sqlx::query_scalar("SELECT id FROM organizations")
        .fetch_one(&pool)
        .await
        .unwrap();
    let authority = Authority::new(TenancyMode::MultiOrganization);
    let mut tx = pool.begin().await.unwrap();
    let candidate =
        Authority::register_account(&mut tx, Some("candidate@example.test"), "Candidate")
            .await
            .unwrap();
    let private_org = authority
        .create_organization(
            &mut tx,
            HumanCaller {
                account_id: candidate,
            },
            "Private team",
        )
        .await
        .unwrap()
        .organization_id;
    tx.commit().await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    authority
        .set_organization_member(
            &mut tx,
            HumanCaller { account_id: owner },
            org,
            candidate,
            Some(OrgRole::Member),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let response = call(
        &app,
        Method::PUT,
        &format!("{BROWSER}/organizations/{org}/members/{candidate}"),
        json!({"role":"owner"}),
        Some(&browser),
    )
    .await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let body = expect(response, S::CONFLICT).await;
    assert_eq!(body["scope"], "account");
    assert_eq!(body["code"], "quota_exceeded");
    assert!(body.get("current").is_none());
    assert!(body.get("manage_url").is_none());
    assert!(!body.to_string().contains(&private_org.to_string()));
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            "SELECT role FROM organization_members WHERE organization_id=$1 AND account_id=$2"
        )
        .bind(org)
        .bind(candidate)
        .fetch_one(&pool)
        .await
        .unwrap(),
        "member"
    );
    server.abort();
}

#[tokio::test]
async fn account_change_owlauth_only_requires_live_actor_evidence() {
    use owlspace_server::auth::{AccountChange, AuthError, OwnerSelector};

    let Some((_db, url, _pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let cfg = config(&provider, secret(url));
    let (app, auth) = build(cfg.clone()).await;
    let (session, account) = hosted_session(&app, &provider).await;
    ServerBuilder::single_organization(cfg)
        .grant_owner(OwnerSelector::AccountId(account))
        .await
        .unwrap();
    let actor = browser::verified(&auth, &session).await;
    assert!(matches!(
        auth.fence_account_change(
            auth.begin().await.unwrap(),
            &actor,
            account,
            AccountChange::RevokeSessions
        )
        .await,
        Err(AuthError::ProviderUnavailable)
    ));
    let listing = expect(
        call(
            &app,
            Method::GET,
            &format!("{BROWSER}/accounts?status=active"),
            Value::Null,
            Some(&session),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(listing["items"][0]["account_id"], json!(account));
    let introspections = provider.introspections.load(SeqCst);
    expect(
        call(
            &app,
            Method::POST,
            &format!("{BROWSER}/accounts/{account}/revoke-sessions"),
            json!({"expected_revision":1}),
            Some(&session),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert!(provider.introspections.load(SeqCst) > introspections);
    assert_eq!(provider.logouts.load(SeqCst), 0);
    server.abort();
}

#[tokio::test]
async fn account_change_rejects_an_actor_proof_that_expires_after_fencing() {
    use owlspace_server::auth::{AccountChange, AuthError};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let (app, auth) = build(config(&provider, secret(url))).await;
    let (session, account) = hosted_session(&app, &provider).await;
    let actor = auth
        .verify_provider_session(browser::verified(&auth, &session).await)
        .await
        .unwrap();
    let mut guard = auth
        .fence_account_change(
            auth.begin().await.unwrap(),
            &actor,
            account,
            AccountChange::RevokeSessions,
        )
        .await
        .unwrap();
    sqlx::query("UPDATE accounts SET display_name = 'Must roll back' WHERE id = $1")
        .bind(account)
        .execute(&mut **guard.transaction())
        .await
        .unwrap();

    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(31)).await;
    tokio::time::resume();
    let introspections = provider.introspections.load(SeqCst);
    assert!(matches!(
        guard.apply(1).await,
        Err(AuthError::ProviderUnavailable)
    ));
    assert!(matches!(guard.commit().await, Err(AuthError::Invalid)));
    assert_eq!(provider.introspections.load(SeqCst), introspections);
    let (revision, name, active_session): (i64, String, bool) = sqlx::query_as(
        "SELECT a.access_revision, a.display_name, EXISTS (SELECT 1 FROM bff_sessions s
         WHERE s.account_id = a.id AND s.revoked_at IS NULL) FROM accounts a WHERE a.id=$1",
    )
    .bind(account)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(revision, 1);
    assert_ne!(name, "Must roll back");
    assert!(active_session);
    server.abort();
}

#[tokio::test]
async fn account_restore_rejects_a_proof_that_expires_waiting_for_a_workspace_lock() {
    use owlspace_server::auth::{AccountChange, AuthError, OwnerSelector};
    use sqlx::Connection as _;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let cfg = ServerConfig {
        auth_local_password_enabled: true,
        bootstrap_admin_email: Some("local-owner@example.test".into()),
        bootstrap_admin_password: Some(secret(browser::PASSWORD)),
        ..config(&provider, secret(&url))
    };
    let (app, auth) = build(cfg.clone()).await;
    let (local, _) = browser::login(&app, "local-owner@example.test", browser::PASSWORD).await;
    let actor = browser::verified(&auth, &local).await;
    let (_, target) = hosted_session(&app, &provider).await;
    ServerBuilder::single_organization(cfg)
        .grant_owner(OwnerSelector::AccountId(target))
        .await
        .unwrap();
    let WorkspaceScope {
        organization_id: organization,
        workspace_id: workspace,
    } = scope(&pool).await;
    // A pre-upgrade suspension could leave a Machine carrier for restore to clean up.
    let epoch = seed_legacy_machine_carrier(&pool, organization, workspace, target).await;
    sqlx::query("UPDATE accounts SET status = 'disabled', access_revision = 2 WHERE id = $1")
        .bind(target)
        .execute(&pool)
        .await
        .unwrap();
    let proof = auth.prepare_reactivation(target).await.unwrap();
    let mut guard = auth
        .fence_account_change(
            pool.begin().await.unwrap(),
            &actor,
            target,
            AccountChange::Restore(proof),
        )
        .await
        .unwrap();
    let backend: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut **guard.transaction())
        .await
        .unwrap();
    // The fixture pool holds only two connections: the guard and the lock observer.
    let mut blocker_connection = sqlx::PgConnection::connect(&url).await.unwrap();
    let mut blocker = blocker_connection.begin().await.unwrap();
    let blocker_pid: i32 =
        sqlx::query_scalar("SELECT pg_backend_pid() FROM workspaces WHERE id=$1 FOR UPDATE")
            .bind(workspace)
            .fetch_one(&mut *blocker)
            .await
            .unwrap();
    let restore = tokio::spawn(async move {
        assert!(matches!(guard.apply(2).await, Err(AuthError::Conflict)));
        assert!(matches!(guard.commit().await, Err(AuthError::Invalid)));
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar("SELECT $2 = ANY(pg_blocking_pids($1))")
                .bind(backend)
                .bind(blocker_pid)
                .fetch_one(&pool)
                .await
                .unwrap();
            if waiting {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("restore must be waiting for the Workspace lock");
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(31)).await;
    tokio::time::resume();
    blocker.commit().await.unwrap();
    restore.await.unwrap();

    let state: (String, i64, bool) = sqlx::query_as(
        "SELECT a.status, a.access_revision, c.kick_requested_at IS NULL
        FROM accounts a CROSS JOIN ws_connections c WHERE a.id = $1 AND c.connection_epoch = $2",
    )
    .bind(target)
    .bind(epoch)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state, ("disabled".into(), 2, true));
    server.abort();
}

async fn seed_legacy_machine_carrier(
    pool: &sqlx::PgPool,
    organization: Uuid,
    workspace: Uuid,
    owner: Uuid,
) -> i64 {
    let machine = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO machines (organization_id,id,owner_account_id,installation_id,kind,name)
        VALUES ($1,$2,$3,gen_random_uuid(),'local_daemon','Legacy Machine')",
    )
    .bind(organization)
    .bind(machine)
    .bind(owner)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query_scalar(
        "INSERT INTO ws_connections (organization_id,workspace_id,kind,principal_id,machine_id,
        credential_version,daemon_generation,gateway_url,state)
        VALUES ($1,$2,'machine',$3::text,$3::uuid,1,gen_random_uuid(),'http://localhost:8080','open')
        RETURNING connection_epoch",
    )
    .bind(organization)
    .bind(workspace)
    .bind(machine.to_string())
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn account_reactivation_proof_expires_and_rejects_provider_drift() {
    use owlspace_server::auth::{AccountChange, AuthError};

    let Some((_db, url, _pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let (app, auth) = build(ServerConfig {
        auth_local_password_enabled: true,
        bootstrap_admin_email: Some("local-owner@example.test".into()),
        bootstrap_admin_password: Some(secret(browser::PASSWORD)),
        ..config(&provider, secret(url))
    })
    .await;
    let (session, user) = browser::login(&app, "local-owner@example.test", browser::PASSWORD).await;
    let owner = serde_json::from_value(user["account_id"].clone()).unwrap();
    let actor = browser::verified(&auth, &session).await;
    let (_, target) = hosted_session(&app, &provider).await;
    let reads = provider.user_reads.load(SeqCst);
    auth.prepare_reactivation(owner).await.unwrap();
    assert_eq!(provider.user_reads.load(SeqCst), reads);

    let disable = event(&provider, "user.projection.disabled", APP, 2, "Disabled");
    expect(webhook(&app, &disable, &CURRENT, 0).await, S::NO_CONTENT).await;
    provider.revision.store(3, SeqCst);
    for mismatch in [1, 2] {
        provider.recovery_mismatch.store(mismatch, SeqCst);
        assert!(auth.prepare_reactivation(target).await.is_err());
    }
    provider.recovery_mismatch.store(0, SeqCst);
    let proof = auth.prepare_reactivation(target).await.unwrap();
    let mut rollback = auth
        .fence_account_change(
            auth.begin().await.unwrap(),
            &actor,
            target,
            AccountChange::Restore(proof),
        )
        .await
        .unwrap();
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(31)).await;
    tokio::time::resume();
    assert!(matches!(rollback.apply(2).await, Err(AuthError::Conflict)));
    assert!(matches!(rollback.commit().await, Err(AuthError::Invalid)));

    let proof = auth.prepare_reactivation(target).await.unwrap();
    let profile = event(
        &provider,
        "user.projection.updated",
        APP,
        4,
        "Fresh profile",
    );
    expect(webhook(&app, &profile, &CURRENT, 0).await, S::NO_CONTENT).await;
    assert!(matches!(
        auth.fence_account_change(
            auth.begin().await.unwrap(),
            &actor,
            target,
            AccountChange::Restore(proof)
        )
        .await,
        Err(AuthError::Conflict)
    ));
    provider.revision.store(5, SeqCst);
    let proof = auth.prepare_reactivation(target).await.unwrap();
    let mut change = auth
        .fence_account_change(
            auth.begin().await.unwrap(),
            &actor,
            target,
            AccountChange::Restore(proof),
        )
        .await
        .unwrap();
    assert_eq!(
        change.revision(),
        2,
        "ordinary projection updates never restore access"
    );
    assert!(!change.apply(2).await.unwrap().disabled);
    assert_eq!(change.commit().await.unwrap().revision, 3);
    server.abort();
}

#[tokio::test]
async fn account_change_multi_organization_keeps_owner_policy_in_the_adapter() {
    use axum::extract::FromRequestParts as _;
    use owlspace_server::auth::{AccountChange, BrowserMutation};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let capture = Arc::new(std::sync::OnceLock::new());
    let slot = capture.clone();
    let cfg = config(&provider, secret(url));
    let app = ServerBuilder::multi_organization(cfg.clone())
        .with_extension_routes(move |context| {
            assert!(slot.set(context.auth).is_ok());
            Router::new()
        })
        .build()
        .await
        .unwrap();
    let auth = capture.get().unwrap();
    let (session, owner) = hosted_session(&app, &provider).await;
    assert!(
        ServerBuilder::multi_organization(cfg)
            .suspend_account(owner)
            .await
            .is_err()
    );
    for (method, path) in [
        (Method::GET, "accounts?status=active".to_owned()),
        (Method::POST, format!("accounts/{owner}/disable")),
    ] {
        expect(
            call(
                &app,
                method,
                &format!("{BROWSER}/{path}"),
                Value::Null,
                Some(&session),
            )
            .await,
            S::NOT_FOUND,
        )
        .await;
    }
    let (mut parts, ()) = Request::post("/review-adapter")
        .header(header::COOKIE, &session.cookie)
        .header(header::ORIGIN, ORIGIN)
        .header("x-owlspace-csrf", &session.csrf)
        .body(())
        .unwrap()
        .into_parts();
    let BrowserMutation(session) = BrowserMutation::from_request_parts(&mut parts, auth)
        .await
        .unwrap();
    let actor = auth.verify_provider_session(session).await.unwrap();
    let mut guard = auth
        .fence_account_change(
            auth.begin().await.unwrap(),
            &actor,
            owner,
            AccountChange::Suspend,
        )
        .await
        .unwrap();
    let active_owners: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM organization_members WHERE role='owner' AND active",
    )
    .fetch_one(&mut **guard.transaction())
    .await
    .unwrap();
    assert_eq!(active_owners, 1);
    guard.apply(1).await.unwrap();
    assert!(guard.commit().await.unwrap().disabled);
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT status FROM accounts WHERE id=$1")
            .bind(owner)
            .fetch_one(&pool)
            .await
            .unwrap(),
        "disabled"
    );
    server.abort();
}
