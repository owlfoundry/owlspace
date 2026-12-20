use super::*;
use axum::response::Response;
use sqlx::PgPool;

const SESSION: &str = "/api/browser/auth/session";
const RENEW: &str = "/api/browser/auth/session/renew";
const RENEW_AFTER: &str = "x-owlspace-renew-after-ms";

async fn renew(app: &Router, browser: &Browser) -> Response {
    call(app, Method::POST, RENEW, Value::Null, Some(browser)).await
}

async fn read(app: &Router, browser: &Browser, status: S) -> Value {
    expect(
        call(app, Method::GET, SESSION, Value::Null, Some(browser)).await,
        status,
    )
    .await
}

async fn allow_activity(pool: &PgPool, remaining: Duration) -> OffsetDateTime {
    sqlx::query_scalar(
        "UPDATE bff_sessions SET expires_at = clock_timestamp() + $1 * interval '1 second',
        provider_renew_after = clock_timestamp() - interval '1 second' RETURNING expires_at",
    )
    .bind(remaining.whole_seconds())
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn expiry(pool: &PgPool) -> OffsetDateTime {
    sqlx::query_scalar("SELECT expires_at FROM bff_sessions")
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn start_renewal(
    app: &Router,
    browser: &Browser,
    provider: &Provider,
) -> (tokio::task::JoinHandle<Response>, oneshot::Sender<()>) {
    let (started, wait) = oneshot::channel();
    let (finish, release) = oneshot::channel();
    *provider.renewal_gate.lock().unwrap() = Some((started, release));
    let app = app.clone();
    let browser = browser.clone();
    let request = tokio::spawn(async move { renew(&app, &browser).await });
    tokio::time::timeout(std::time::Duration::from_secs(10), wait)
        .await
        .unwrap()
        .unwrap();
    (request, finish)
}

fn delay(response: &Response) -> u32 {
    response.headers()[RENEW_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap()
}

fn expect_same_cookie(response: &Response, browser: &Browser) {
    assert_eq!(
        response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .count(),
        1
    );
    assert_eq!(
        cookie(response, browser::SESSION_COOKIE),
        browser.cookie.split_once("; ").unwrap().0
    );
}

#[tokio::test]
async fn provider_activity_rotates_once_per_generation_on_day_three_and_day_eight() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock_with_session_lifetime(Duration::days(7)).await;
    provider.renewable.store(true, SeqCst);
    let cfg = config(&provider, secret(url));
    let (app, _) = build(cfg.clone()).await;
    let (replica, _) = build(cfg).await;
    let (browser, _) = hosted_session(&app, &provider).await;
    assert_eq!(
        read(&app, &browser, S::OK).await["idle_renewal_available"],
        true
    );
    let initial = renew(&app, &browser).await;
    assert!((1..=120_000).contains(&delay(&initial)));
    assert!(!initial.headers().contains_key(header::SET_COOKIE));
    expect(initial, S::NO_CONTENT).await;
    assert_eq!(provider.renewals.load(SeqCst), 0);

    let original = allow_activity(&pool, Duration::days(4)).await;
    let (first, release) = start_renewal(&app, &browser, &provider).await;
    let overlap = renew(&replica, &browser).await;
    assert!(delay(&overlap) < 5000);
    assert!(!overlap.headers().contains_key(header::SET_COOKIE));
    expect(overlap, S::NO_CONTENT).await;
    assert_eq!(provider.renewals.load(SeqCst), 1);
    assert_eq!(expiry(&pool).await, original);
    release.send(()).unwrap();
    let first = first.await.unwrap();
    expect_same_cookie(&first, &browser);
    expect(first, S::NO_CONTENT).await;
    let committed = expiry(&pool).await;
    assert!(committed > original + Duration::days(2));
    let duplicate = renew(&replica, &browser).await;
    assert!((1..=120_000).contains(&delay(&duplicate)));
    expect(duplicate, S::NO_CONTENT).await;
    assert_eq!(provider.renewals.load(SeqCst), 1);

    // Day 8 is within five days of Day 3, though the original Day 7 deadline passed.
    allow_activity(&pool, Duration::days(2)).await;
    let later = renew(&replica, &browser).await;
    expect_same_cookie(&later, &browser);
    expect(later, S::NO_CONTENT).await;
    assert_eq!(provider.renewals.load(SeqCst), 2);
    assert_eq!(provider.refreshes.load(SeqCst), 0);
    assert!(expiry(&pool).await > OffsetDateTime::now_utc() + Duration::days(6));
    server.abort();
}

#[tokio::test]
async fn short_provider_session_has_short_pacing_and_cannot_advance_past_the_provider() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock_with_session_lifetime(Duration::seconds(20)).await;
    provider.renewable.store(true, SeqCst);
    let (app, _) = build(config(&provider, secret(url))).await;
    let (browser, _) = hosted_session(&app, &provider).await;
    let initial = renew(&app, &browser).await;
    assert!((1..=5000).contains(&delay(&initial)));
    expect(initial, S::NO_CONTENT).await;
    let old = allow_activity(&pool, Duration::seconds(15)).await;
    let now = OffsetDateTime::now_utc();
    let response = renew(&app, &browser).await;
    assert!((1..=5000).contains(&delay(&response)));
    expect_same_cookie(&response, &browser);
    expect(response, S::NO_CONTENT).await;
    let renewed = expiry(&pool).await;
    assert!(renewed > old && renewed <= OffsetDateTime::now_utc() + Duration::seconds(20));
    assert!(renewed > now);
    server.abort();
}

#[tokio::test]
async fn provider_rate_limit_preserves_only_a_confirmed_unforwarded_rotation() {
    let cases = [
        (S::TOO_MANY_REQUESTS, "request_not_forwarded", true),
        (S::TOO_MANY_REQUESTS, "rate_limited", false),
        (S::SERVICE_UNAVAILABLE, "request_not_forwarded", false),
    ];
    for (status, code, preserved) in cases {
        let Some((_db, url, pool)) = common::postgres_migrated().await else {
            return;
        };
        let (provider, server) = mock().await;
        provider.renewable.store(true, SeqCst);
        let (app, _) = build(config(&provider, secret(url))).await;
        let (browser, _) = hosted_session(&app, &provider).await;
        let deadline = allow_activity(&pool, Duration::hours(6)).await;
        *provider.rotation_error.lock().unwrap() = Some((status, code));
        let response = renew(&app, &browser).await;
        assert!(!response.headers().contains_key(header::SET_COOKIE));
        let expected = if preserved {
            S::NO_CONTENT
        } else {
            S::UNAUTHORIZED
        };
        if preserved {
            assert_eq!(delay(&response), 60_000);
        }
        expect(response, expected).await;
        assert_eq!(expiry(&pool).await, deadline);
        expect(renew(&app, &browser).await, expected).await;
        assert_eq!(provider.renewals.load(SeqCst), 1);
        if preserved {
            read(&app, &browser, S::OK).await;
            expire_backoff(&pool).await;
            expect(renew(&app, &browser).await, S::NO_CONTENT).await;
            assert_eq!(provider.renewals.load(SeqCst), 2);
        } else {
            read(&app, &browser, S::UNAUTHORIZED).await;
        }
        server.abort();
    }
}

#[tokio::test]
async fn delayed_provider_rotation_cannot_restore_revoked_or_expired_bff_authority() {
    for (revoked, expires_claim) in [(true, false), (false, false), (false, true)] {
        let Some((_db, url, pool)) = common::postgres_migrated().await else {
            return;
        };
        let (provider, server) = mock().await;
        provider.renewable.store(true, SeqCst);
        let (app, _) = build(config(&provider, secret(url))).await;
        let (browser, _) = hosted_session(&app, &provider).await;
        allow_activity(&pool, Duration::hours(6)).await;
        let (task, release) = start_renewal(&app, &browser, &provider).await;
        if revoked {
            expect(
                call(&app, Method::DELETE, SESSION, Value::Null, Some(&browser)).await,
                S::NO_CONTENT,
            )
            .await;
        } else if expires_claim {
            sqlx::query("UPDATE bff_sessions SET refresh_deadline = clock_timestamp() - interval '1 second'")
                .execute(&pool).await.unwrap();
        } else {
            allow_activity(&pool, Duration::seconds(-1)).await;
        }
        let old = expiry(&pool).await;
        release.send(()).unwrap();
        let response = task.await.unwrap();
        assert!(!response.headers().contains_key(header::SET_COOKIE));
        expect(response, S::UNAUTHORIZED).await;
        assert_eq!(expiry(&pool).await, old);
        expect(renew(&app, &browser).await, S::UNAUTHORIZED).await;
        assert_eq!(provider.renewals.load(SeqCst), 1);
        server.abort();
    }
}

#[tokio::test]
async fn admitted_renewal_settles_after_disconnect_and_serializes_with_sensitive_refresh() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    provider.renewable.store(true, SeqCst);
    let app = ServerBuilder::multi_organization(config(&provider, secret(url)))
        .build()
        .await
        .unwrap();
    let (browser, _) = hosted_session(&app, &provider).await;
    let previous = allow_activity(&pool, Duration::hours(6)).await;
    let (organization_id, workspace_id) =
        sqlx::query_as("SELECT id, default_workspace_id FROM organizations")
            .fetch_one(&pool)
            .await
            .unwrap();
    let payload = grant(
        WorkspaceScope {
            organization_id,
            workspace_id,
        },
        "write",
    );
    sqlx::query("UPDATE bff_sessions SET provider_access_expires_at = clock_timestamp()")
        .execute(&pool)
        .await
        .unwrap();

    let (request, release) = start_renewal(&app, &browser, &provider).await;
    let sensitive = || {
        call(
            &app,
            Method::POST,
            "/api/browser/pats",
            payload.clone(),
            Some(&browser),
        )
    };
    expect(sensitive().await, S::SERVICE_UNAVAILABLE).await;
    assert_eq!(provider.refreshes.load(SeqCst), 0);
    assert_eq!(provider.renewals.load(SeqCst), 1);
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    release.send(()).unwrap();

    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let claim: Option<Uuid> = sqlx::query_scalar("SELECT refresh_claim FROM bff_sessions")
                .fetch_one(&pool)
                .await
                .unwrap();
            if claim.is_none() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(expiry(&pool).await > previous);
    assert_eq!(
        read(&app, &browser, S::OK).await["idle_renewal_available"],
        true
    );
    expect(sensitive().await, S::CREATED).await;
    assert_eq!(provider.refreshes.load(SeqCst), 0);
    assert_eq!(provider.renewals.load(SeqCst), 1);
    server.abort();
}

async fn expire_backoff(pool: &PgPool) {
    sqlx::query("UPDATE bff_sessions SET provider_rotation_backoff_until = clock_timestamp() - interval '1 second'")
        .execute(pool).await.unwrap();
}

async fn set_access_remaining(pool: &PgPool, seconds: i32) {
    sqlx::query("UPDATE bff_sessions SET provider_access_expires_at = clock_timestamp() + $1 * interval '1 second'")
        .bind(seconds).execute(pool).await.unwrap();
}

#[tokio::test]
async fn confirmed_provider_backoff_fences_both_rotation_modes_across_replicas() {
    for (renewable, first_is_renew) in [(false, false), (true, false), (true, true)] {
        let Some((_db, url, pool)) = common::postgres_migrated().await else {
            return;
        };
        let (provider, server) = mock().await;
        provider.renewable.store(renewable, SeqCst);
        let cfg = config(&provider, secret(url));
        let app = ServerBuilder::multi_organization(cfg.clone())
            .build()
            .await
            .unwrap();
        let replica = ServerBuilder::multi_organization(cfg)
            .build()
            .await
            .unwrap();
        let (browser, _) = hosted_session(&app, &provider).await;
        let (organization_id, workspace_id) =
            sqlx::query_as("SELECT id, default_workspace_id FROM organizations")
                .fetch_one(&pool)
                .await
                .unwrap();
        let payload = grant(
            WorkspaceScope {
                organization_id,
                workspace_id,
            },
            "write",
        );
        let sensitive = |router| {
            call(
                router,
                Method::POST,
                "/api/browser/pats",
                payload.clone(),
                Some(&browser),
            )
        };
        let allow_renew = || {
            sqlx::query("UPDATE bff_sessions SET provider_renew_after = clock_timestamp() - interval '1 second'")
            .execute(&pool)
        };
        let counts = || {
            (
                provider.refreshes.load(SeqCst),
                provider.renewals.load(SeqCst),
            )
        };
        set_access_remaining(&pool, 0).await;
        let original = expiry(&pool).await;
        *provider.rotation_error.lock().unwrap() =
            Some((S::TOO_MANY_REQUESTS, "request_not_forwarded"));
        if first_is_renew {
            allow_renew().await.unwrap();
            expect(renew(&app, &browser).await, S::NO_CONTENT).await;
        } else {
            // Even during a normal activity gate, a sensitive action can refresh.
            expect(sensitive(&app).await, S::SERVICE_UNAVAILABLE).await;
            if renewable {
                allow_renew().await.unwrap();
            }
        }
        let first_counts = if first_is_renew { (0, 1) } else { (1, 0) };
        assert_eq!(counts(), first_counts);
        expect(sensitive(&replica).await, S::SERVICE_UNAVAILABLE).await;
        expect(sensitive(&app).await, S::SERVICE_UNAVAILABLE).await;
        let deferred = renew(&replica, &browser).await;
        if renewable {
            assert!((1..=60_000).contains(&delay(&deferred)));
        } else {
            assert!(!deferred.headers().contains_key(RENEW_AFTER));
        }
        expect(deferred, S::NO_CONTENT).await;
        assert_eq!(counts(), first_counts);
        assert_eq!(
            read(&replica, &browser, S::OK).await["idle_renewal_available"],
            renewable
        );

        set_access_remaining(&pool, 20).await;
        expect(sensitive(&replica).await, S::CREATED).await;
        assert_eq!(
            counts(),
            first_counts,
            "live access can be introspected without rotation"
        );
        set_access_remaining(&pool, 0).await;
        expire_backoff(&pool).await;
        expect(sensitive(&replica).await, S::CREATED).await;
        assert_eq!(counts(), (first_counts.0 + 1, first_counts.1));
        assert_eq!(
            expiry(&pool).await,
            original,
            "ordinary refresh is non-sliding"
        );
        server.abort();
    }
}
