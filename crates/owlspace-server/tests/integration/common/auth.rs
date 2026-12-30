use std::sync::{Arc, OnceLock};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
    response::Response,
};
use owlspace_server::{
    ServerBuilder, ServerConfig,
    auth::{AuthService, BrowserSessionCookie, SessionAuthMethod},
    config::{SecretSource, SecretValue},
};
use serde_json::{Value, json};
use tower::ServiceExt;

pub const ORIGIN: &str = "http://localhost:8080";
pub const BROWSER: &str = "/api/browser";
pub const PASSWORD: &str = "correct horse battery staple";
pub const SESSION_COOKIE: &str = "__Host-owlspace-session=";
pub const SESSION_BINDING_COOKIE: &str = "__Host-owlspace-session-binding=";

pub fn secret(value: impl Into<String>) -> SecretSource {
    SecretSource::Inline(SecretValue::new(value.into()))
}

pub async fn build(cfg: ServerConfig) -> (Router, AuthService) {
    let slot = Arc::new(OnceLock::new());
    let capture = slot.clone();
    let app = ServerBuilder::single_organization(cfg)
        .with_extension_routes(move |extension| {
            let auth = extension.auth;
            assert!(capture.set(auth).is_ok());
            Router::new()
        })
        .build()
        .await
        .unwrap();
    (app, slot.get().unwrap().clone())
}

#[derive(Clone)]
pub struct Browser {
    pub cookie: String,
    pub csrf: String,
}

pub async fn call(
    app: &Router,
    method: Method,
    uri: &str,
    body: Value,
    browser: Option<&Browser>,
) -> Response {
    request(app, method, uri, body, browser, ORIGIN).await
}

pub async fn request(
    app: &Router,
    method: Method,
    uri: &str,
    body: Value,
    browser: Option<&Browser>,
    origin: &str,
) -> Response {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::ORIGIN, origin);
    if let Some(browser) = browser {
        req = req
            .header(header::COOKIE, &browser.cookie)
            .header("x-owlspace-csrf", &browser.csrf);
    }
    let body = if body.is_null() {
        Body::empty()
    } else {
        req = req.header(header::CONTENT_TYPE, "application/json");
        Body::from(body.to_string())
    };
    app.clone().oneshot(req.body(body).unwrap()).await.unwrap()
}

pub async fn expect(response: Response, status: StatusCode) -> Value {
    let actual = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(actual, status, "auth response code: {}", body["code"]);
    body
}

pub fn cookie(response: &Response, name: &str) -> String {
    let raw = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .find_map(|value| {
            let value = value.to_str().unwrap();
            value.starts_with(name).then_some(value)
        })
        .expect("response cookie");
    for attr in ["Path=/", "HttpOnly", "Secure", "SameSite=Lax"] {
        assert!(raw.split("; ").any(|part| part == attr));
    }
    assert!(!raw.contains("Domain="));
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    split_cookie(raw)
}

fn split_cookie(raw: &str) -> String {
    raw.split(';').next().unwrap().to_owned()
}

pub fn session_cookies(response: &Response) -> String {
    let proof = cookie(response, SESSION_COOKIE);
    assert_eq!(
        split_cookie(response.headers()[header::SET_COOKIE].to_str().unwrap()),
        proof
    );
    let binding = cookie(response, SESSION_BINDING_COOKIE);
    let (id, _) = proof
        .strip_prefix(SESSION_COOKIE)
        .unwrap()
        .split_once('.')
        .unwrap();
    assert_eq!(binding.strip_prefix(SESSION_BINDING_COOKIE).unwrap(), id);
    format!("{proof}; {binding}")
}

pub async fn session(response: Response) -> (Browser, Value) {
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = session_cookies(&response);
    let change = response.extensions().get::<BrowserSessionCookie>().copied();
    let body = expect(response, StatusCode::OK).await;
    assert_eq!(
        change,
        Some(BrowserSessionCookie::Issued {
            account_id: serde_json::from_value(body["account_id"].clone()).unwrap(),
            max_age_secs: 7 * 24 * 60 * 60,
            method: SessionAuthMethod::Password,
        })
    );
    (
        Browser {
            cookie,
            csrf: body["csrf_token"].as_str().unwrap().into(),
        },
        body,
    )
}

pub async fn login(app: &Router, email: &str, password: &str) -> (Browser, Value) {
    session(
        call(
            app,
            Method::POST,
            &format!("{BROWSER}/auth/login"),
            json!({"email":email,"password":password}),
            None,
        )
        .await,
    )
    .await
}

pub fn registration(email: &str) -> Value {
    json!({"email":email,"password":PASSWORD,"display_name":"Test Account"})
}

pub async fn verified(
    auth: &AuthService,
    browser: &Browser,
) -> owlspace_server::auth::VerifiedSession {
    use axum::extract::FromRequestParts as _;
    let (mut parts, ()) = Request::builder()
        .header(header::COOKIE, &browser.cookie)
        .body(())
        .unwrap()
        .into_parts();
    owlspace_server::auth::VerifiedSession::from_request_parts(&mut parts, auth)
        .await
        .unwrap()
}
