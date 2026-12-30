use super::*;
use axum::{body::Body, http::Request, response::Response};
use owlspace_server::auth::BrowserSessionCookie;
use tower::ServiceExt;

const SESSION: &str = "/api/browser/auth/session";
const RENEW: &str = "/api/browser/auth/session/renew";
const EMAIL: &str = "admin@example.test";

async fn local(url: String, renew: bool) -> (Router, Browser) {
    let (app, _) = build(ServerConfig {
        database_url: Some(secret(url)),
        bootstrap_admin_email: Some(EMAIL.into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        auth_local_session_renewal_enabled: renew,
        ..ServerConfig::default()
    })
    .await;
    let (browser, _) = login(&app, EMAIL, PASSWORD).await;
    let context = expect(
        call(&app, Method::GET, SESSION, Value::Null, Some(&browser)).await,
        S::OK,
    )
    .await;
    assert_eq!(context["idle_renewal_available"], renew);
    (app, browser)
}

async fn expiry(pool: &PgPool) -> OffsetDateTime {
    sqlx::query_scalar("SELECT expires_at FROM bff_sessions")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn set_remaining(pool: &PgPool, remaining: Duration) -> OffsetDateTime {
    sqlx::query_scalar(
        "UPDATE bff_sessions SET expires_at = clock_timestamp() + $1 * interval '1 second'
         RETURNING expires_at",
    )
    .bind(remaining.whole_seconds())
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn renew(app: &Router, browser: &Browser) -> Response {
    call(app, Method::POST, RENEW, Value::Null, Some(browser)).await
}

#[tokio::test]
async fn fixed_local_session_reports_no_capability_and_keeps_its_deadline() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, browser) = local(url, false).await;
    let old = expiry(&pool).await;
    let response = renew(&app, &browser).await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert!(!response.headers().contains_key(header::SET_COOKIE));
    assert!(
        response
            .extensions()
            .get::<BrowserSessionCookie>()
            .is_none()
    );
    expect(response, S::NO_CONTENT).await;
    assert_eq!(expiry(&pool).await, old);

    let (replacement, _) = login(&app, EMAIL, PASSWORD).await;
    let (old_proof, _) = browser.cookie.split_once("; ").unwrap();
    let (_, new_binding) = replacement.cookie.split_once("; ").unwrap();
    let mismatched = Browser {
        cookie: format!("{old_proof}; {new_binding}"),
        csrf: browser.csrf.clone(),
    };
    for (session, status) in [
        (&mismatched, S::UNAUTHORIZED),
        (&replacement, S::OK),
        (&browser, S::OK),
    ] {
        expect(
            call(&app, Method::GET, SESSION, Value::Null, Some(session)).await,
            status,
        )
        .await;
    }
}

#[tokio::test]
async fn real_activity_slides_past_the_original_deadline_and_returns_the_same_proof() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, browser) = local(url, true).await;

    // Read-only traffic on Day 3 leaves the original Day 7 deadline alone.
    let original = set_remaining(&pool, Duration::days(4)).await;
    let response = call(&app, Method::GET, SESSION, Value::Null, Some(&browser)).await;
    assert!(!response.headers().contains_key(header::SET_COOKIE));
    let context = expect(response, S::OK).await;
    assert_eq!(context["idle_renewal_available"], true);
    let org = scope(&pool).await.organization_id;
    let response = call(
        &app,
        Method::GET,
        &format!("{BROWSER}/organizations/{org}/members"),
        Value::Null,
        Some(&browser),
    )
    .await;
    expect(response, S::OK).await;
    assert_eq!(expiry(&pool).await, original);

    let before = OffsetDateTime::now_utc();
    let response = renew(&app, &browser).await;
    let after = OffsetDateTime::now_utc();
    assert_eq!(
        browser::cookie(&response, browser::SESSION_COOKIE),
        browser.cookie.split_once("; ").unwrap().0
    );
    assert_eq!(
        response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .count(),
        1
    );
    let age: i64 = response.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split("; ")
        .find_map(|part| part.strip_prefix("Max-Age="))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        response.extensions().get::<BrowserSessionCookie>(),
        Some(&BrowserSessionCookie::Renewed {
            account_id: serde_json::from_value(context["account_id"].clone()).unwrap(),
            max_age_secs: u32::try_from(age).unwrap(),
        })
    );
    expect(response, S::NO_CONTENT).await;
    let committed = expiry(&pool).await;
    assert!((before + Duration::hours(168)..=after + Duration::hours(168)).contains(&committed));
    assert!(
        ((committed - after).whole_seconds()..=(committed - before).whole_seconds()).contains(&age)
    );
    assert!(committed > original + Duration::days(1));

    // Day 8: the original cookie deadline has passed; only five days elapsed since activity.
    set_remaining(&pool, committed - after - Duration::days(5)).await;
    let context = expect(
        call(&app, Method::GET, SESSION, Value::Null, Some(&browser)).await,
        S::OK,
    )
    .await;
    assert_eq!(context["csrf_token"], browser.csrf);
    expect(renew(&app, &browser).await, S::NO_CONTENT).await;
    assert!(expiry(&pool).await > OffsetDateTime::now_utc() + Duration::days(6));
}

#[tokio::test]
async fn renewal_requires_browser_proof_and_cannot_restore_a_seven_day_idle_session() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, browser) = local(url, true).await;
    let old = set_remaining(&pool, Duration::DAY).await;
    let cross_origin = request(
        &app,
        Method::POST,
        RENEW,
        Value::Null,
        Some(&browser),
        "https://other.example",
    )
    .await;
    expect(cross_origin, S::FORBIDDEN).await;
    let missing_csrf = app
        .clone()
        .oneshot(
            Request::post(RENEW)
                .header(header::ORIGIN, browser::ORIGIN)
                .header(header::COOKIE, &browser.cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    expect(missing_csrf, S::FORBIDDEN).await;
    expect(
        renew(
            &app,
            &Browser {
                csrf: "stale".into(),
                ..browser.clone()
            },
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    assert_eq!(expiry(&pool).await, old);

    let expired = set_remaining(&pool, Duration::seconds(-1)).await;
    let response = renew(&app, &browser).await;
    assert!(!response.headers().contains_key(header::SET_COOKIE));
    expect(response, S::UNAUTHORIZED).await;
    expect(
        call(&app, Method::GET, SESSION, Value::Null, Some(&browser)).await,
        S::UNAUTHORIZED,
    )
    .await;
    assert_eq!(expiry(&pool).await, expired);
}

#[tokio::test]
async fn concurrent_logout_invalidates_even_the_cookie_from_a_committed_renewal() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, browser) = local(url, true).await;
    let prior = set_remaining(&pool, Duration::DAY).await;
    let (renewal, logout) = tokio::join!(
        renew(&app, &browser),
        call(&app, Method::DELETE, SESSION, Value::Null, Some(&browser)),
    );
    let cleared = logout
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|value| value.to_str().unwrap())
        .collect::<Vec<_>>();
    assert!(
        cleared
            .iter()
            .any(|value| value.starts_with("__Host-owlspace-session=; Max-Age=0;"))
    );
    assert!(
        !cleared
            .iter()
            .any(|value| value.starts_with(browser::SESSION_BINDING_COOKIE))
    );
    assert_eq!(
        logout.extensions().get::<BrowserSessionCookie>(),
        Some(&BrowserSessionCookie::Cleared)
    );
    expect(logout, S::NO_CONTENT).await;
    // Either lock order is valid. A renewal response applied after logout still
    // contains the revoked proof, even if it was successful on the server.
    let delayed_cookie = match renewal.status() {
        S::NO_CONTENT => {
            let proof = browser::cookie(&renewal, browser::SESSION_COOKIE);
            let binding = browser.cookie.split_once("; ").unwrap().1;
            let cookie = format!("{proof}; {binding}");
            assert!(expiry(&pool).await > prior);
            Browser { cookie, ..browser }
        }
        S::UNAUTHORIZED => {
            assert!(!renewal.headers().contains_key(header::SET_COOKIE));
            assert_eq!(expiry(&pool).await, prior);
            browser
        }
        status => panic!("unexpected renewal status {status}"),
    };
    expect(
        call(
            &app,
            Method::GET,
            SESSION,
            Value::Null,
            Some(&delayed_cookie),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    expect(renew(&app, &delayed_cookie).await, S::UNAUTHORIZED).await;
}

#[tokio::test]
async fn live_session_outlasts_binding_cookie_and_rejects_invalid_bindings() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, browser) = local(url, true).await;
    let (proof, binding) = browser.cookie.split_once("; ").unwrap();
    let get = |pairs: Vec<String>| async {
        let mut request = Request::get(SESSION);
        for pair in pairs {
            request = request.header(header::COOKIE, pair);
        }
        app.clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap()
    };
    expect(get(vec![proof.into(), binding.into()]).await, S::OK).await;
    // A browser stops sending the binding once its 14-day age elapses.
    let unbound = Browser {
        cookie: proof.into(),
        csrf: browser.csrf.clone(),
    };
    expect(get(vec![proof.into()]).await, S::OK).await;
    let deadline = set_remaining(&pool, Duration::DAY).await;
    let renewed = renew(&app, &unbound).await;
    assert_eq!(browser::cookie(&renewed, browser::SESSION_COOKIE), proof);
    assert_eq!(
        renewed.headers().get_all(header::SET_COOKIE).iter().count(),
        1
    );
    expect(renewed, S::NO_CONTENT).await;
    assert!(expiry(&pool).await > deadline);
    for invalid in [
        browser::SESSION_BINDING_COOKIE.to_owned(),
        browser::SESSION_BINDING_COOKIE.trim_end_matches('=').into(),
        format!("{}not-a-uuid", browser::SESSION_BINDING_COOKIE),
        format!("{}{}", browser::SESSION_BINDING_COOKIE, Uuid::new_v4()),
        format!("{binding}; {binding}"),
    ] {
        expect(get(vec![proof.into(), invalid]).await, S::UNAUTHORIZED).await;
    }
    expect(
        get(vec![proof.into(), binding.into(), binding.into()]).await,
        S::UNAUTHORIZED,
    )
    .await;
    expect(get(vec![binding.into()]).await, S::UNAUTHORIZED).await;
    expect(
        call(&app, Method::DELETE, SESSION, Value::Null, Some(&unbound)).await,
        S::NO_CONTENT,
    )
    .await;
    expect(get(vec![proof.into()]).await, S::UNAUTHORIZED).await;
}

#[tokio::test]
async fn renewal_only_moves_ws_deadlines_still_governed_by_that_session() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, browser) = local(url, true).await;
    let original = set_remaining(&pool, Duration::DAY).await;
    let scope = scope(&pool).await;
    let (account, session): (Uuid, Uuid) =
        sqlx::query_as("SELECT account_id, id FROM bff_sessions")
            .fetch_one(&pool)
            .await
            .unwrap();
    let capped = original - Duration::hours(12);
    let expired = OffsetDateTime::now_utc() - Duration::minutes(1);
    let pending = OffsetDateTime::now_utc() + Duration::minutes(1);
    for (label, state, authority, admission, kicked, bff_session) in [
        ("open", "open", original, pending, false, session),
        ("pending", "pending", original, pending, false, session),
        ("capped", "open", capped, pending, false, session),
        ("kicked", "open", original, pending, true, session),
        ("stale", "pending", original, expired, false, session),
        ("expired", "open", expired, pending, false, session),
        ("other", "open", original, pending, false, Uuid::new_v4()),
    ] {
        sqlx::query(
            "INSERT INTO ws_connections (organization_id, workspace_id, kind, principal_id,
                account_id, bff_session_id, gateway_url, state, authority_expires_at,
                pending_expires_at, kick_requested_at, kick_retry_at)
             VALUES ($1, $2, 'browser', $3, $4, $5, 'http://gateway.test', $6, $7, $8,
                CASE WHEN $9 THEN clock_timestamp() END, CASE WHEN $9 THEN clock_timestamp() END)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(label)
        .bind(account)
        .bind(bff_session)
        .bind(state)
        .bind(authority)
        .bind(admission)
        .bind(kicked)
        .execute(&pool)
        .await
        .unwrap();
    }
    expect(renew(&app, &browser).await, S::NO_CONTENT).await;
    let renewed = expiry(&pool).await;
    let rows: Vec<(String, OffsetDateTime)> = sqlx::query_as(
        "SELECT principal_id, authority_expires_at FROM ws_connections ORDER BY principal_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let timestamps: Vec<_> = rows
        .iter()
        .map(|(label, time)| (label.as_str(), time.unix_timestamp()))
        .collect();
    assert_eq!(
        timestamps,
        [
            ("capped", capped.unix_timestamp()),
            ("expired", expired.unix_timestamp()),
            ("kicked", original.unix_timestamp()),
            ("open", renewed.unix_timestamp()),
            ("other", original.unix_timestamp()),
            ("pending", renewed.unix_timestamp()),
            ("stale", original.unix_timestamp()),
        ]
    );
    let pending_after: OffsetDateTime = sqlx::query_scalar(
        "SELECT pending_expires_at FROM ws_connections WHERE principal_id = 'pending'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending_after.unix_timestamp(), pending.unix_timestamp());
}
