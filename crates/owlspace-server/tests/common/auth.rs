use std::sync::{Arc, OnceLock};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
    response::Response,
};
use owlspace_server::{
    ServerBuilder, ServerConfig,
    auth::AuthService,
    config::{SecretSource, SecretValue},
};
use serde_json::{Value, json};
use tower::ServiceExt;

pub const ORIGIN: &str = "http://localhost:8080";
pub const BROWSER: &str = "/api/browser/v1";
pub const PASSWORD: &str = "correct horse battery staple";

pub fn secret(value: impl Into<String>) -> SecretSource {
    SecretSource::Inline(SecretValue::new(value.into()))
}

pub async fn build(cfg: ServerConfig) -> (Router, AuthService) {
    let slot = Arc::new(OnceLock::new());
    let capture = slot.clone();
    let app = ServerBuilder::single_organization(cfg)
        .with_extension_routes(move |auth| {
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

pub async fn challenge(app: &Router, path: &str) -> Browser {
    let response = call(app, Method::GET, path, Value::Null, None).await;
    let cookie = cookie(&response, "__Host-owlspace-preauth=");
    let body = expect(response, StatusCode::OK).await;
    Browser {
        cookie,
        csrf: body["csrf_token"].as_str().unwrap().into(),
    }
}

pub async fn session(response: Response) -> (Browser, Value) {
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = cookie(&response, "__Host-owlspace-session=");
    let body = expect(response, StatusCode::OK).await;
    (
        Browser {
            cookie,
            csrf: body["csrf_token"].as_str().unwrap().into(),
        },
        body,
    )
}

pub async fn login(app: &Router, email: &str, password: &str) -> (Browser, Value) {
    let no_session = challenge(app, &format!("{BROWSER}/auth/csrf")).await;
    session(
        call(
            app,
            Method::POST,
            &format!("{BROWSER}/auth/login"),
            json!({"email":email,"password":password}),
            Some(&no_session),
        )
        .await,
    )
    .await
}

pub fn registration(email: &str) -> Value {
    json!({"email":email,"password":PASSWORD,"display_name":"Test Account"})
}
