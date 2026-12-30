use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode as S, header},
    response::Response,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use owlspace_server::{
    ServerBuilder, ServerConfig,
    auth::{AuthService, BearerSurface},
    authority::{
        DefaultAccess, HumanCaller, OrgRole, WorkspaceAction, WorkspaceRole, WorkspaceScope,
    },
    automation::schedules::Schedules,
    dispatch::{DispatchPolicies, PolicyError},
    jobs::JobRunner,
    kanban::{Caller, Kanban, KanbanError, links::CardReference},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tower::ServiceExt;
use url::{Url, form_urlencoded};
use uuid::Uuid;

use crate::common::{
    self,
    auth::{
        BROWSER, Browser, ORIGIN, PASSWORD, call, expect, login, registration, request, secret,
        session,
    },
};

#[path = "mcp.rs"]
mod mcp;

const TOKEN: &str = "/api/oauth/token";
const REGISTER: &str = "/api/oauth/register";
const REVOKE: &str = "/api/oauth/revoke";
const CONSENT: &str = "/api/browser/oauth/consent";
const RESOURCE: &str = "http://localhost:8080/api/mcp";
const REDIRECT: &str = "http://127.0.0.1:42531/callback?existing=one";
const REGISTERED_REDIRECT: &str = "http://127.0.0.1:8000/callback?existing=one";
const PKCE: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const OWNER: &str = "owner@example.test";

struct Fixture {
    app: Router,
    auth: AuthService,
    jobs: JobRunner,
    pool: PgPool,
    scope: WorkspaceScope,
    owner: Browser,
    actor: HumanCaller,
}

async fn fixture(url: String, pool: PgPool, base: &str) -> Fixture {
    fixture_with_config(url, pool, base, ServerConfig::default()).await
}

async fn fixture_with_config(
    url: String,
    pool: PgPool,
    base: &str,
    config: ServerConfig,
) -> Fixture {
    fixture_with_builder(url, pool, base, config, std::convert::identity).await
}

async fn fixture_with_builder(
    url: String,
    pool: PgPool,
    base: &str,
    config: ServerConfig,
    builder: impl FnOnce(ServerBuilder) -> ServerBuilder,
) -> Fixture {
    let capture = Arc::new(OnceLock::new());
    let slot = capture.clone();
    let base_builder = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(secret(url)),
        auth_local_signup_enabled: true,
        pwa_base_path: base.into(),
        bootstrap_admin_email: Some(OWNER.into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        ..config
    })
    .with_extension_routes(move |extension| {
        let auth = extension.auth;
        assert!(slot.set(auth).is_ok());
        Router::new()
    });
    let built = builder(base_builder).build_server().await.unwrap();
    let (organization_id, workspace_id) =
        sqlx::query_as("SELECT id, default_workspace_id FROM organizations WHERE kind = 'fixed'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let (owner, info) = login(&built.router, OWNER, PASSWORD).await;
    let actor = HumanCaller {
        account_id: serde_json::from_value(info["account_id"].clone()).unwrap(),
    };
    Fixture {
        app: built.router,
        auth: capture.get().unwrap().clone(),
        jobs: built.jobs.unwrap(),
        pool,
        scope: WorkspaceScope {
            organization_id,
            workspace_id,
        },
        owner,
        actor,
    }
}

fn form(pairs: &[(&str, &str)]) -> String {
    let mut serializer = form_urlencoded::Serializer::new(String::new());
    serializer.extend_pairs(pairs.iter().copied());
    serializer.finish()
}

async fn post_form(app: &Router, path: &str, pairs: &[(&str, &str)]) -> Response {
    app.clone()
        .oneshot(
            Request::post(path)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(form(pairs)))
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn register(app: &Router) -> String {
    let response = call(app, Method::POST, REGISTER, json!({"client_name":"Local client", "redirect_uris":[REGISTERED_REDIRECT], "token_endpoint_auth_method":"none", "grant_types":["authorization_code", "refresh_token"]}), None).await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    expect(response, S::CREATED).await["client_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn query(client: &str, redirect: &str, scope: &str) -> String {
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(PKCE.as_bytes()));
    form(&[
        ("client_id", client),
        ("redirect_uri", redirect),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("resource", RESOURCE),
        ("response_type", "code"),
        ("scope", scope),
        ("state", "opaque + state"),
    ])
}

fn redirect_params(url: &str) -> HashMap<String, String> {
    Url::parse(url)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

async fn prepare(f: &Fixture, browser: &Browser, client: &str) -> Value {
    expect(
        call(
            &f.app,
            Method::GET,
            &format!("{CONSENT}?{}", query(client, REDIRECT, "mcp")),
            Value::Null,
            Some(browser),
        )
        .await,
        S::OK,
    )
    .await
}

fn approve_body(f: &Fixture, token: &Value, workspaces: &[(Uuid, &str)]) -> Value {
    let bindings: Vec<_> = workspaces
        .iter()
        .map(|(workspace_id, scope)| json!({"workspace_id":workspace_id, "scope":scope}))
        .collect();
    json!({"decision":"approve", "request_token":token, "organization_id":f.scope.organization_id, "workspaces":bindings})
}

async fn issue_code(
    f: &Fixture,
    browser: &Browser,
    client: &str,
    workspaces: &[(Uuid, &str)],
) -> String {
    let prepared = prepare(f, browser, client).await;
    let body = approve_body(f, &prepared["request_token"], workspaces);
    let response = call(&f.app, Method::POST, CONSENT, body, Some(browser)).await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let result = expect(response, S::OK).await;
    let url = result["redirect_url"].as_str().unwrap();
    assert!(url.starts_with(REDIRECT));
    let params = redirect_params(url);
    assert_eq!(params["iss"], ORIGIN);
    assert_eq!(params["state"], "opaque + state");
    params["code"].clone()
}

async fn exchange(
    app: &Router,
    client: &str,
    code: &str,
    redirect: &str,
    verifier: &str,
    resource: &str,
) -> Response {
    post_form(
        app,
        TOKEN,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", client),
            ("code", code),
            ("redirect_uri", redirect),
            ("code_verifier", verifier),
            ("resource", resource),
        ],
    )
    .await
}

async fn refresh(app: &Router, client: &str, refresh: &str, scope: Option<&str>) -> Response {
    let mut pairs = vec![
        ("grant_type", "refresh_token"),
        ("client_id", client),
        ("refresh_token", refresh),
        ("resource", RESOURCE),
    ];
    if let Some(scope) = scope {
        pairs.push(("scope", scope));
    }
    post_form(app, TOKEN, &pairs).await
}

async fn pair(f: &Fixture, browser: &Browser, client: &str, workspaces: &[(Uuid, &str)]) -> Value {
    let code = issue_code(f, browser, client, workspaces).await;
    expect(
        exchange(&f.app, client, &code, REDIRECT, PKCE, RESOURCE).await,
        S::OK,
    )
    .await
}

async fn admits(f: &Fixture, token: &str, surface: BearerSurface, action: WorkspaceAction) -> bool {
    let mut tx = f.auth.begin().await.unwrap();
    let result = f
        .auth
        .authorize_bearer(&mut tx, token, surface, f.scope, action)
        .await;
    tx.rollback().await.unwrap();
    result.is_ok()
}

fn as_token<'a>(pair: &'a Value, field: &str) -> &'a str {
    pair[field].as_str().unwrap()
}

async fn revoke(app: &Router, client: &str, token: &str) {
    expect(
        post_form(app, REVOKE, &[("client_id", client), ("token", token)]).await,
        S::OK,
    )
    .await;
}

async fn assert_authorize_handoff(f: &Fixture, base: &str, client: &str) {
    let authorize = |q| format!("{base}oauth/authorize?{q}");
    for (id, redir) in [
        ("not-a-client", REDIRECT),
        (client, "https://wrong.example/callback"),
    ] {
        let resp = call(
            &f.app,
            Method::GET,
            &authorize(query(id, redir, "not-supported")),
            Value::Null,
            None,
        )
        .await;
        assert_eq!(resp.status(), S::BAD_REQUEST);
        assert!(!resp.headers().contains_key(header::LOCATION));
    }
    let valid = query(client, REDIRECT, "mcp");
    let bad_resource = valid.replace(
        &form(&[("resource", RESOURCE)]),
        &form(&[("resource", &format!("{ORIGIN}/wrong"))]),
    );
    let missing_response_type = valid
        .replace("response_type=code&", "")
        .replace("&response_type=code", "");
    for (input, error) in [
        (query(client, REDIRECT, "mcp write"), "invalid_scope"),
        (bad_resource, "invalid_target"),
        (missing_response_type, "invalid_request"),
        (format!("{valid}&response_type=token"), "invalid_request"),
    ] {
        let response = call(&f.app, Method::GET, &authorize(input), Value::Null, None).await;
        assert_eq!(response.status(), S::SEE_OTHER);
        let location = response.headers()[header::LOCATION].to_str().unwrap();
        assert!(location.starts_with(REDIRECT));
        let params = redirect_params(location);
        assert_eq!(params["error"], error);
        assert_eq!(params["state"], "opaque + state");
        assert_eq!(params["iss"], ORIGIN);
        assert_eq!(params["existing"], "one");
    }
    let mut locations = Vec::new();
    for session in [None, Some(&f.owner)] {
        let response = call(
            &f.app,
            Method::GET,
            &authorize(format!("{valid}&ignored=value")),
            Value::Null,
            session,
        )
        .await;
        assert_eq!(response.status(), S::SEE_OTHER);
        let location = response.headers()[header::LOCATION].to_str().unwrap();
        let (path, query) = location.split_once('?').unwrap();
        assert_eq!(path, format!("{base}oauth/consent"));
        assert!(!query.contains("ignored"));
        let params = redirect_params(&format!("{ORIGIN}{location}"));
        assert_eq!(params["client_id"], client);
        assert_eq!(params["redirect_uri"], REDIRECT);
        assert_eq!(params["state"], "opaque + state");
        locations.push(location.to_owned());
    }
    assert_eq!(locations[0], locations[1]);
}

#[tokio::test]
async fn authorization_handoff_at_root() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, "/").await;
    let client = register(&f.app).await;
    assert_authorize_handoff(&f, "/", &client).await;
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "follow discovery and one authorization through Browser and OAuth boundaries"
)]
async fn oauth_discovery_consent_and_exact_exchange_binding() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, "/app/").await;
    for (path, resource) in [
        ("/.well-known/oauth-protected-resource", ORIGIN),
        ("/.well-known/oauth-protected-resource/api/mcp", RESOURCE),
    ] {
        let doc = expect(
            call(&f.app, Method::GET, path, Value::Null, None).await,
            S::OK,
        )
        .await;
        assert_eq!(doc["resource"], resource);
        assert_eq!(doc["authorization_servers"], json!([ORIGIN]));
        assert_eq!(doc["scopes_supported"], json!(["mcp"]));
    }
    let discovery = expect(
        call(
            &f.app,
            Method::GET,
            "/.well-known/oauth-authorization-server",
            Value::Null,
            None,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(discovery["issuer"], ORIGIN);
    assert_eq!(
        discovery["authorization_endpoint"],
        format!("{ORIGIN}/app/oauth/authorize")
    );
    assert_eq!(
        discovery["token_endpoint_auth_methods_supported"],
        json!(["none"])
    );
    assert_eq!(discovery["scopes_supported"], json!(["mcp"]));
    let mut registration = json!({"client_name":"Rejected", "redirect_uris":[REGISTERED_REDIRECT]});
    for auth in [Value::Null, json!("client_secret_basic"), json!("none")] {
        if !auth.is_null() {
            registration["token_endpoint_auth_method"] = auth.clone();
        }
        if auth == "none" {
            registration["redirect_uris"] = json!(["http://localhost:8000/callback"]);
        }
        let error = expect(
            call(&f.app, Method::POST, REGISTER, registration.clone(), None).await,
            S::BAD_REQUEST,
        )
        .await;
        assert_eq!(error["error"], "invalid_client_metadata");
    }
    let client = register(&f.app).await;
    assert_authorize_handoff(&f, "/app/", &client).await;
    let prepared = prepare(&f, &f.owner, &client).await;
    assert_eq!(prepared["client"]["identity_host"], "127.0.0.1");
    assert_eq!(prepared["client"]["registration_method"], "dcr");
    assert_eq!(
        prepared["organizations"][0]["workspaces"][0]["scopes"],
        json!(["read", "write"])
    );
    let body = approve_body(
        &f,
        &prepared["request_token"],
        &[(f.scope.workspace_id, "write")],
    );
    let bad_origin = request(
        &f.app,
        Method::POST,
        CONSENT,
        body.clone(),
        Some(&f.owner),
        "https://wrong.example",
    )
    .await;
    assert_eq!(
        expect(bad_origin, S::FORBIDDEN).await["code"],
        "invalid_browser_proof"
    );
    let mut bad_csrf = f.owner.clone();
    bad_csrf.csrf.push('x');
    assert_eq!(
        expect(
            call(&f.app, Method::POST, CONSENT, body.clone(), Some(&bad_csrf)).await,
            S::FORBIDDEN
        )
        .await["code"],
        "invalid_browser_proof"
    );
    let (different_session, _) = login(&f.app, OWNER, PASSWORD).await;
    assert_eq!(
        expect(
            call(
                &f.app,
                Method::POST,
                CONSENT,
                body,
                Some(&different_session)
            )
            .await,
            S::BAD_REQUEST
        )
        .await["code"],
        "invalid_request"
    );
    let denied = expect(
        call(
            &f.app,
            Method::POST,
            CONSENT,
            json!({"request_token": prepared["request_token"], "decision":"deny"}),
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(
        redirect_params(denied["redirect_url"].as_str().unwrap())["error"],
        "access_denied"
    );
    let code = issue_code(&f, &f.owner, &client, &[(f.scope.workspace_id, "write")]).await;
    for (redirect, verifier, resource, error) in [
        (REGISTERED_REDIRECT, PKCE, RESOURCE, "invalid_grant"),
        (REDIRECT, "wrong", RESOURCE, "invalid_grant"),
        (REDIRECT, PKCE, ORIGIN, "invalid_target"),
    ] {
        assert_eq!(
            expect(
                exchange(&f.app, &client, &code, redirect, verifier, resource).await,
                S::BAD_REQUEST
            )
            .await["error"],
            error
        );
    }
    let response = exchange(&f.app, &client, &code, REDIRECT, PKCE, RESOURCE).await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(response.headers()[header::PRAGMA], "no-cache");
    let tokens = expect(response, S::OK).await;
    assert_eq!(tokens["scope"], "mcp");
    assert_eq!(tokens["expires_in"], 900);
    assert!(
        admits(
            &f,
            as_token(&tokens, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Write
        )
        .await
    );
    assert!(
        !admits(
            &f,
            as_token(&tokens, "access_token"),
            BearerSurface::Machine,
            WorkspaceAction::Read
        )
        .await
    );
    assert!(
        !admits(
            &f,
            as_token(&tokens, "refresh_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Read
        )
        .await
    );
    assert_eq!(
        expect(
            exchange(&f.app, &client, &code, REDIRECT, PKCE, RESOURCE).await,
            S::BAD_REQUEST
        )
        .await["error"],
        "invalid_grant"
    );
    assert!(
        !admits(
            &f,
            as_token(&tokens, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Read
        )
        .await
    );
}

#[tokio::test]
async fn dcr_exchanges_only_the_registered_grant_types() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, "/").await;
    let bindings = [(f.scope.workspace_id, "read")];
    for (metadata, expected, allows_refresh) in [
        (None, json!(["authorization_code"]), false),
        (
            Some(json!(["authorization_code"])),
            json!(["authorization_code"]),
            false,
        ),
        (
            Some(json!(["refresh_token", "authorization_code"])),
            json!(["refresh_token", "authorization_code"]),
            true,
        ),
    ] {
        let mut input = json!({"client_name":"Grant Types Test", "redirect_uris":[REGISTERED_REDIRECT], "token_endpoint_auth_method":"none"});
        if let Some(metadata) = metadata {
            input["grant_types"] = metadata;
        }
        let registered = expect(
            call(&f.app, Method::POST, REGISTER, input, None).await,
            S::CREATED,
        )
        .await;
        assert_eq!(registered["grant_types"], expected);
        let client = as_token(&registered, "client_id");
        let stored: Value = sqlx::query_scalar(
            "SELECT to_jsonb(grant_types) FROM oauth_clients WHERE client_id = $1",
        )
        .bind(client)
        .fetch_one(&f.pool)
        .await
        .unwrap();
        assert_eq!(stored, expected);
        let tokens = pair(&f, &f.owner, client, &bindings).await;
        assert!(
            admits(
                &f,
                as_token(&tokens, "access_token"),
                BearerSurface::Mcp,
                WorkspaceAction::Read
            )
            .await
        );
        if allows_refresh {
            let old = as_token(&tokens, "refresh_token");
            let rotated = expect(refresh(&f.app, client, old, None).await, S::OK).await;
            assert_ne!(as_token(&rotated, "refresh_token"), old);
        } else {
            assert!(tokens.get("refresh_token").is_none());
            assert_eq!(
                expect(
                    refresh(&f.app, client, "not-a-refresh-token", None).await,
                    S::BAD_REQUEST
                )
                .await["error"],
                "unauthorized_client"
            );
        }
    }
}

#[tokio::test]
async fn a_proved_refresh_replay_revokes_the_family_after_a_client_drops_refresh() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, "/").await;
    let client = register(&f.app).await;
    let tokens = pair(&f, &f.owner, &client, &[(f.scope.workspace_id, "read")]).await;
    let spent = as_token(&tokens, "refresh_token");
    let rotated = expect(refresh(&f.app, &client, spent, None).await, S::OK).await;
    let access = as_token(&rotated, "access_token");
    // Exercise the stored downgrade that mutable CIMD metadata makes possible.
    sqlx::query(
        "UPDATE oauth_clients SET grant_types = ARRAY['authorization_code'] WHERE client_id = $1",
    )
    .bind(&client)
    .execute(&f.pool)
    .await
    .unwrap();
    for token in [as_token(&rotated, "refresh_token"), spent] {
        assert!(admits(&f, access, BearerSurface::Mcp, WorkspaceAction::Read).await);
        assert_eq!(
            expect(refresh(&f.app, &client, token, None).await, S::BAD_REQUEST).await["error"],
            "unauthorized_client"
        );
    }
    assert!(!admits(&f, access, BearerSurface::Mcp, WorkspaceAction::Read).await);
}

#[tokio::test]
async fn refresh_concurrency_wrong_client_revocation_and_retention() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, "/").await;
    let client = register(&f.app).await;
    let other = register(&f.app).await;
    let stale = register(&f.app).await;
    let read = [(f.scope.workspace_id, "read")];
    let first = pair(&f, &f.owner, &client, &read).await;
    let access = as_token(&first, "access_token");
    let old = as_token(&first, "refresh_token");
    revoke(&f.app, &other, old).await;
    assert!(admits(&f, access, BearerSurface::Mcp, WorkspaceAction::Read).await);
    revoke(&f.app, &client, access).await;
    assert!(!admits(&f, access, BearerSurface::Mcp, WorkspaceAction::Read).await);
    let (a, b) = tokio::join!(
        refresh(&f.app, &client, old, Some("mcp")),
        refresh(&f.app, &client, old, None)
    );
    let (good, reuse) = if a.status() == S::OK { (a, b) } else { (b, a) };
    let good = expect(good, S::OK).await;
    assert_eq!(
        expect(reuse, S::BAD_REQUEST).await["error"],
        "invalid_grant"
    );
    assert!(
        !admits(
            &f,
            as_token(&good, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Read
        )
        .await
    );
    assert_eq!(
        expect(
            refresh(&f.app, &client, as_token(&good, "refresh_token"), None).await,
            S::BAD_REQUEST
        )
        .await["error"],
        "invalid_grant"
    );
    f.jobs.run_maintenance(None).await.unwrap();

    let second = pair(&f, &f.owner, &client, &read).await;
    let old = as_token(&second, "refresh_token");
    let refreshed = expect(refresh(&f.app, &client, old, None).await, S::OK).await;
    let access = as_token(&refreshed, "access_token");
    assert_eq!(
        expect(
            refresh(&f.app, &client, old, Some("mcp write")).await,
            S::BAD_REQUEST
        )
        .await["error"],
        "invalid_scope"
    );
    assert!(admits(&f, access, BearerSurface::Mcp, WorkspaceAction::Read).await);
    sqlx::query("UPDATE oauth_tokens SET expires_at = clock_timestamp() - interval '1 day' WHERE spent_at IS NOT NULL").execute(&f.pool).await.unwrap();
    sqlx::query("UPDATE oauth_clients SET created_at = clock_timestamp() - interval '31 days' WHERE client_id IN ($1,$2)").bind(&stale).bind(&client).execute(&f.pool).await.unwrap();
    crate::scheduler::next_maintenance_window(&f.pool).await;
    f.jobs.run_maintenance(None).await.unwrap();
    let clients: Vec<String> =
        sqlx::query_scalar("SELECT client_id FROM oauth_clients ORDER BY client_id")
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert!(!clients.contains(&stale));
    assert!(clients.contains(&client));
    let spent_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM oauth_tokens WHERE spent_at IS NOT NULL")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(spent_count, 1);
    assert_eq!(
        expect(refresh(&f.app, &client, old, None).await, S::BAD_REQUEST).await["error"],
        "invalid_grant"
    );
    assert!(!admits(&f, access, BearerSurface::Mcp, WorkspaceAction::Read).await);
    crate::scheduler::next_maintenance_window(&f.pool).await;
    f.jobs.run_maintenance(None).await.unwrap();
    let remaining_refresh: i64 =
        sqlx::query_scalar("SELECT count(*) FROM oauth_tokens WHERE kind = 'refresh'")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(remaining_refresh, 0);
}

async fn bearer_get(app: &Router, path: &str, token: &str) -> S {
    app.clone()
        .oneshot(
            Request::get(path)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
}

#[tokio::test]
async fn write_pat_and_oauth_cannot_mutate_bff_only_resources() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, "/").await;
    let org = format!("{BROWSER}/organizations/{}", f.scope.organization_id);
    let client = register(&f.app).await;
    let oauth = pair(&f, &f.owner, &client, &[(f.scope.workspace_id, "write")]).await;
    let grant = json!({"organization_id":f.scope.organization_id, "surface":"all",
        "workspaces":[{"workspace_id":f.scope.workspace_id,"scope":"write"}], "label":"owner write"});
    let pat_path = format!("{BROWSER}/pats");
    let pat = expect(
        call(
            &f.app,
            Method::POST,
            &pat_path,
            grant.clone(),
            Some(&f.owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    let machine = Uuid::new_v4();
    let agent = Uuid::new_v4();
    let agents = format!(
        "{org}/workspaces/{}/machines/{machine}/agents",
        f.scope.workspace_id
    );
    for token in [as_token(&oauth, "access_token"), as_token(&pat, "token")] {
        for (method, path, input) in [
            (Method::POST, pat_path.clone(), grant.clone()),
            (
                Method::POST,
                format!("{org}/machine-enrollments"),
                json!({"kind":"local_daemon"}),
            ),
            (
                Method::PUT,
                format!("{org}/members/{}", f.actor.account_id),
                json!({"role":"owner"}),
            ),
            (
                Method::POST,
                format!("{agents}/connect-code"),
                json!({"agent_id":agent,"name":"Forbidden","permissions":["read"]}),
            ),
            (
                Method::POST,
                format!("{agents}/{agent}/connect-code"),
                Value::Null,
            ),
            (Method::POST, CONSENT.into(), json!({})),
        ] {
            let response = f
                .app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(path)
                        .header(header::AUTHORIZATION, format!("Bearer {token}"))
                        .header(header::ORIGIN, ORIGIN)
                        .header(header::CONTENT_TYPE, "application/json")
                        .header("x-owlspace-csrf", &f.owner.csrf)
                        .body(Body::from(input.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                expect(response, S::UNAUTHORIZED).await["code"],
                "unauthorized"
            );
        }
    }
}

#[tokio::test]
async fn delegated_surface_reaches_core_services_but_not_other_http_routes() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, "/").await;
    let client = register(&f.app).await;
    let oauth = pair(&f, &f.owner, &client, &[(f.scope.workspace_id, "write")]).await;
    let pat = expect(call(&f.app,Method::POST,&format!("{BROWSER}/pats"),json!({"organization_id":f.scope.organization_id,
        "workspaces":[{"workspace_id":f.scope.workspace_id,"scope":"write"}],"label":"MCP only PAT"}),Some(&f.owner)).await,S::CREATED).await;
    let path = format!(
        "/organizations/{}/workspaces/{}/boards",
        f.scope.organization_id, f.scope.workspace_id
    );
    for token in [as_token(&oauth, "access_token"), as_token(&pat, "token")] {
        assert_eq!(
            bearer_get(&f.app, &format!("{BROWSER}{path}"), token).await,
            S::UNAUTHORIZED
        );
        assert_eq!(
            bearer_get(&f.app, &format!("/api/machine{path}"), token).await,
            S::UNAUTHORIZED
        );
        let caller = Caller::Delegated(token, BearerSurface::Mcp);
        let missing = Uuid::new_v4();
        assert!(matches!(
            Kanban::new(&f.auth)
                .get_card(f.scope, caller, CardReference::Id(missing))
                .await,
            Err(KanbanError::NotFound)
        ));
        assert!(Schedules::new(&f.auth).list(f.scope, caller).await.is_ok());
        assert!(matches!(
            DispatchPolicies::new(&f.auth)
                .resume_card_guard(caller, f.scope, missing, "test")
                .await,
            Err(PolicyError::NotFound)
        ));
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "trace live authority changes across multiple grant families in one fixture"
)]
async fn browser_grants_and_membership_changes_are_account_workspace_and_role_scoped() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, "/").await;
    let client = register(&f.app).await;
    let (member, info) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("member@example.test"),
            None,
        )
        .await,
    )
    .await;
    let member_id: Uuid = serde_json::from_value(info["account_id"].clone()).unwrap();
    let grant_list = format!(
        "{BROWSER}/organizations/{}/oauth-grants",
        f.scope.organization_id
    );
    let mut tx = f.auth.begin().await.unwrap();
    let second = f
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            f.actor,
            f.scope.organization_id,
            "Second",
            DefaultAccess::Read,
        )
        .await
        .unwrap();
    f.auth
        .authority()
        .set_workspace_member(
            &mut tx,
            f.actor,
            second,
            member_id,
            Some(WorkspaceRole::Member),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let read = [(f.scope.workspace_id, "read")];
    let write = [(f.scope.workspace_id, "write")];
    let read_pair = pair(&f, &member, &client, &read).await;
    let write_pair = pair(&f, &member, &client, &write).await;
    let both_pair = pair(
        &f,
        &member,
        &client,
        &[write[0], (second.workspace_id, "write")],
    )
    .await;
    let other_pair = pair(
        &f,
        &member,
        &client,
        &[read[0], (second.workspace_id, "read")],
    )
    .await;
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_member(
            &mut tx,
            f.actor,
            second,
            member_id,
            Some(WorkspaceRole::Viewer),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(
        !admits(
            &f,
            as_token(&both_pair, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Read
        )
        .await
    );
    assert!(
        admits(
            &f,
            as_token(&other_pair, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Read
        )
        .await
    );
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_member(&mut tx, f.actor, second, member_id, None)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(
        !admits(
            &f,
            as_token(&other_pair, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Read
        )
        .await
    );
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_organization_member(
            &mut tx,
            f.actor,
            f.scope.organization_id,
            member_id,
            Some(OrgRole::Viewer),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(
        !admits(
            &f,
            as_token(&write_pair, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Read
        )
        .await
    );
    assert!(
        admits(
            &f,
            as_token(&read_pair, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Read
        )
        .await
    );
    let prepared = prepare(&f, &member, &client).await;
    assert_eq!(
        prepared["organizations"][0]["workspaces"][0]["scopes"],
        json!(["read"])
    );
    expect(
        call(
            &f.app,
            Method::POST,
            CONSENT,
            approve_body(&f, &prepared["request_token"], &write),
            Some(&member),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let list = expect(
        call(&f.app, Method::GET, &grant_list, Value::Null, Some(&member)).await,
        S::OK,
    )
    .await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let grant = list[0]["id"].as_str().unwrap();
    let response = list.to_string();
    for forbidden in [
        as_token(&read_pair, "access_token"),
        as_token(&read_pair, "refresh_token"),
        "workspace_name",
    ] {
        assert!(!response.contains(forbidden));
    }
    assert_eq!(
        expect(
            call(
                &f.app,
                Method::GET,
                &grant_list,
                Value::Null,
                Some(&f.owner)
            )
            .await,
            S::OK
        )
        .await,
        json!([])
    );
    let grant_route = format!("{grant_list}/{grant}");
    expect(
        call(
            &f.app,
            Method::DELETE,
            &grant_route,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NOT_FOUND,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::DELETE,
            &format!(
                "{BROWSER}/organizations/{}/oauth-grants/{grant}",
                Uuid::new_v4()
            ),
            Value::Null,
            Some(&member),
        )
        .await,
        S::NOT_FOUND,
    )
    .await;
    let surviving = pair(&f, &member, &client, &read).await;
    expect(
        call(
            &f.app,
            Method::DELETE,
            &grant_route,
            Value::Null,
            Some(&member),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert!(
        !admits(
            &f,
            as_token(&read_pair, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Read
        )
        .await
    );
    expect(
        call(
            &f.app,
            Method::DELETE,
            &format!("{BROWSER}/auth/session"),
            Value::Null,
            Some(&member),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert!(
        admits(
            &f,
            as_token(&surviving, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Read
        )
        .await
    );
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_organization_member(&mut tx, f.actor, f.scope.organization_id, member_id, None)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(
        !admits(
            &f,
            as_token(&surviving, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Read
        )
        .await
    );
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_organization_member(
            &mut tx,
            f.actor,
            f.scope.organization_id,
            member_id,
            Some(OrgRole::Member),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let (member, _) = login(&f.app, "member@example.test", PASSWORD).await;
    let disabling = pair(&f, &member, &client, &read).await;
    expect(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/accounts/{member_id}/disable"),
            json!({"expected_revision":1}),
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let active: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM oauth_grants WHERE account_id=$1 AND revoked_at IS NULL",
    )
    .bind(member_id)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(active, 0);
    assert!(
        !admits(
            &f,
            as_token(&disabling, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Read
        )
        .await
    );
}

#[tokio::test]
async fn code_replay_evidence_and_tokens_stop_at_their_original_expiries() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, "/").await;
    let client = register(&f.app).await;
    let selection = [(f.scope.workspace_id, "read")];
    let code = issue_code(&f, &f.owner, &client, &selection).await;
    let initial = expect(
        exchange(&f.app, &client, &code, REDIRECT, PKCE, RESOURCE).await,
        S::OK,
    )
    .await;
    f.jobs.run_maintenance(None).await.unwrap();
    assert_eq!(
        expect(
            exchange(&f.app, &client, &code, REDIRECT, PKCE, RESOURCE).await,
            S::BAD_REQUEST
        )
        .await["error"],
        "invalid_grant"
    );
    assert!(
        !admits(
            &f,
            as_token(&initial, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Read
        )
        .await
    );
    let code = issue_code(&f, &f.owner, &client, &selection).await;
    sqlx::query("UPDATE oauth_grants SET expires_at = clock_timestamp() + interval '90 seconds' WHERE revoked_at IS NULL").execute(&f.pool).await.unwrap();
    let initial = expect(
        exchange(&f.app, &client, &code, REDIRECT, PKCE, RESOURCE).await,
        S::OK,
    )
    .await;
    assert!((1..90).contains(&initial["expires_in"].as_i64().unwrap()));
    sqlx::query("UPDATE oauth_auth_codes SET expires_at = clock_timestamp() - interval '1 second'")
        .execute(&f.pool)
        .await
        .unwrap();
    for _ in 0..2 {
        assert_eq!(
            expect(
                exchange(&f.app, &client, &code, REDIRECT, PKCE, RESOURCE).await,
                S::BAD_REQUEST
            )
            .await["error"],
            "invalid_grant"
        );
        assert!(
            admits(
                &f,
                as_token(&initial, "access_token"),
                BearerSurface::Mcp,
                WorkspaceAction::Read
            )
            .await
        );
        f.jobs.run_maintenance(None).await.unwrap();
    }
    let new = expect(
        refresh(&f.app, &client, as_token(&initial, "refresh_token"), None).await,
        S::OK,
    )
    .await;
    assert!((1..90).contains(&new["expires_in"].as_i64().unwrap()));
    let within_grant: bool = sqlx::query_scalar(
        "SELECT bool_and(t.expires_at <= g.expires_at) FROM oauth_tokens t JOIN oauth_grants g ON
        (g.organization_id,g.id) = (t.organization_id,t.grant_id) WHERE g.revoked_at IS NULL",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert!(within_grant);
}

#[tokio::test]
async fn account_browser_session_revocation_does_not_revoke_pat_or_oauth() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, "/").await;
    let client = register(&f.app).await;
    let oauth = pair(&f, &f.owner, &client, &[(f.scope.workspace_id, "write")]).await;
    let pat = expect(call(&f.app, Method::POST, &format!("{BROWSER}/pats"), json!({"organization_id":f.scope.organization_id,"surface":"all","workspaces":[{"workspace_id":f.scope.workspace_id,"scope":"write"}],"label":"independent credential"}), Some(&f.owner)).await, S::CREATED).await;
    let target = f.actor.account_id;
    let subscription: Uuid = sqlx::query_scalar("INSERT INTO push_subscriptions (id,account_id,session_id,endpoint,p256dh,auth_secret)
        SELECT gen_random_uuid(),account_id,id,'https://push.test/'||id::text,decode('04'||repeat('00',64),'hex'),decode(repeat('00',16),'hex')
        FROM bff_sessions WHERE account_id=$1 RETURNING id")
        .bind(target).fetch_one(&f.pool).await.unwrap();
    let revoke_url = format!("{BROWSER}/accounts/{target}/revoke-sessions");
    expect(
        call(
            &f.app,
            Method::POST,
            &revoke_url,
            json!({"expected_revision":1}),
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::GET,
            &format!("{BROWSER}/auth/session"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT NOT EXISTS (SELECT 1 FROM push_subscriptions WHERE id=$1)"
        )
        .bind(subscription)
        .fetch_one(&f.pool)
        .await
        .unwrap()
    );
    assert!(
        admits(
            &f,
            as_token(&oauth, "access_token"),
            BearerSurface::Mcp,
            WorkspaceAction::Write
        )
        .await
    );
    assert!(
        admits(
            &f,
            as_token(&pat, "token"),
            BearerSurface::Mcp,
            WorkspaceAction::Write
        )
        .await
    );
    expect(
        refresh(&f.app, &client, as_token(&oauth, "refresh_token"), None).await,
        S::OK,
    )
    .await;
}
