use axum::{
    Json,
    extract::{FromRequestParts as _, State},
    http::Request,
};
use owlspace_types::{PushSubscriptionRequest, TenancyMode};

use crate::{
    auth::{AuthError, AuthService, BrowserMutation, put_push_subscription},
    authority::{
        Authority, HumanCaller, InviteBounds, InviteMint, InviteScope, StepUp, WorkspaceRole,
    },
    notifications::push::{self, Anchor},
};

use super::*;

fn session_id(browser: &Browser) -> Uuid {
    let (_, cookie) = browser.cookie.split_once('=').unwrap();
    cookie.split_once('.').unwrap().0.parse().unwrap()
}

pub(super) async fn generation(f: &Fixture, browser: &Browser) -> i64 {
    sqlx::query_scalar(
        "SELECT push_enrollment_generation FROM bff_sessions WHERE id = $1 AND revoked_at IS NULL",
    )
    .bind(session_id(browser))
    .fetch_one(&f.pool)
    .await
    .unwrap()
}

pub(super) async fn disabled_higher_category(
    f: &Fixture,
    v: &Verifier,
    owner: &Browser,
    user: &Browser,
) {
    expect(
        f.call(
            Method::PATCH,
            &format!("{BROWSER}/notification-preferences"),
            json!({"push_mention": true, "push_needs_action": false}),
            Some(user),
        )
        .await,
        S::OK,
    )
    .await;
    let id = f.register(user, v, "/unexpected").await;
    let channel = f.channel(owner).await;
    let mention = f.notice(user, channel, NotificationCategory::Mention).await;
    assert!(mention.next_wake_at.is_some());
    let higher = f
        .notice(user, channel, NotificationCategory::NeedsAction)
        .await;
    assert!(higher.next_wake_at.is_none());
    expect(
        f.call(
            Method::POST,
            &format!("{}/inbox/read", f.workspace()),
            json!({"notification_ids": mention.ids}),
            Some(user),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let higher_is_unread: bool =
        sqlx::query_scalar("SELECT read_at IS NULL FROM notifications WHERE id = $1")
            .bind(higher.ids[0])
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert!(higher_is_unread);
    f.tick().await;
    assert_eq!(
        f.delivery(id).await,
        ("skipped".into(), 0, Some("skipped_ineligible".into()), None)
    );
    // The verifier's final request counters also assert that /unexpected received zero requests.
    f.unsubscribe(user, id).await;
}

pub(super) async fn switch_and_invite(f: &Fixture, v: &Verifier, owner: &Browser) {
    let prior = f.signup("prior@example.test", None).await;
    let endpoint = "/unexpected";
    f.register(&prior, v, endpoint).await;
    let tenancy = TenancyMode::SingleOrganization;
    let mut auth = AuthService::new(
        f.pool.clone(),
        Authority::new(tenancy),
        tenancy,
        &ServerConfig {
            public_origin: ORIGIN.into(),
            ..ServerConfig::default()
        },
    )
    .unwrap();
    auth.web_push_enabled = true;
    // Run the production extractor before the switch, then resume the production PUT handler.
    let (mut parts, ()) = Request::builder()
        .header("origin", ORIGIN)
        .header("cookie", &prior.cookie)
        .header("x-owlspace-csrf", &prior.csrf)
        .body(())
        .unwrap()
        .into_parts();
    let stale = BrowserMutation::from_request_parts(&mut parts, &auth)
        .await
        .unwrap();
    let next = Browser::from_response(f.login(OWNER, PASSWORD, Some(&prior)).await).await;
    assert_eq!(generation(f, &prior).await, 1);
    assert_eq!(f.subscriptions(&prior).await, json!({"subscriptions": []}));
    let current = f.register(&next, v, endpoint).await;
    let input: PushSubscriptionRequest = serde_json::from_value(json!({
        "endpoint": v.endpoint(endpoint), "keys": {"p256dh": v.setup["p256dh"], "auth": v.setup["auth"]}
    })).unwrap();
    assert!(matches!(
        put_push_subscription(State(auth.clone()), stale, Json(input)).await,
        Err(AuthError::Conflict)
    ));
    assert_eq!(
        f.subscriptions(&next).await,
        json!({"subscriptions": [{"id": current}]})
    );
    assert_eq!(f.subscriptions(&prior).await, json!({"subscriptions": []}));

    let mut tx = auth.begin().await.unwrap();
    let invite = auth
        .authority()
        .mint_invite(
            &mut tx,
            HumanCaller {
                account_id: owner.account,
                step_up: StepUp::Fresh,
            },
            InviteMint {
                scope: InviteScope::Workspace(f.scope),
                role: WorkspaceRole::Member,
                bounds: InviteBounds {
                    max_uses: Some(1),
                    expires_at: Some(time::OffsetDateTime::now_utc() + time::Duration::HOUR),
                },
                idempotency_key: "push-switch-invite",
            },
        )
        .await
        .unwrap()
        .token
        .unwrap();
    tx.commit().await.unwrap();
    invite_after_cleanup_failure(f, &next, current, &invite).await;
}

async fn invite_after_cleanup_failure(f: &Fixture, prior: &Browser, binding: Uuid, invite: &str) {
    let registration = json!({"email": "invite-switch@example.test", "password": PASSWORD, "display_name": "Invite Member"});
    let path = format!("{BROWSER}/auth/invite-registration");
    let body = json!({"token": invite, "registration": registration});
    let sign_in = || f.call(Method::POST, &path, body.clone(), Some(prior));
    sqlx::query("ALTER TABLE bff_sessions ADD CONSTRAINT fixture_fail_cleanup CHECK (push_enrollment_generation = 0) NOT VALID")
        .execute(&f.pool).await.unwrap();
    expect(
        f.call(
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration,
            Some(prior),
        )
        .await,
        S::INTERNAL_SERVER_ERROR,
    )
    .await;
    expect(sign_in().await, S::INTERNAL_SERVER_ERROR).await;
    assert_eq!(generation(f, prior).await, 0);
    assert_eq!(
        f.subscriptions(prior).await,
        json!({"subscriptions": [{"id":binding}]})
    );
    sqlx::query("ALTER TABLE bff_sessions DROP CONSTRAINT fixture_fail_cleanup")
        .execute(&f.pool)
        .await
        .unwrap();
    // The same email and one-use invite remain available after the cleanup failure.
    let invited = Browser::from_response(sign_in().await).await;
    assert_ne!(invited.account, prior.account);
    assert_eq!(generation(f, prior).await, 1);
    assert_eq!(f.subscriptions(prior).await, json!({"subscriptions": []}));
}

pub(super) async fn ordered_cleanup(f: &Fixture, v: &Verifier, owner: &Browser) {
    let user = f.signup("ordered-cleanup@example.test", None).await;
    let channel = f.channel(owner).await;
    // Put high before low in the heap and session index, opposite the required lock order.
    let high = Uuid::from_u128(2);
    let low = Uuid::from_u128(1);
    for (id, route) in [(high, "/cleanup-high"), (low, "/cleanup-low")] {
        let binding = f.register(&user, v, route).await;
        sqlx::query("UPDATE push_subscriptions SET id = $1 WHERE id = $2")
            .bind(id)
            .bind(binding)
            .execute(&f.pool)
            .await
            .unwrap();
    }
    let mut enqueue = f.pool.begin().await.unwrap();
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *enqueue)
        .await
        .unwrap();
    sqlx::query("SELECT id FROM push_subscriptions WHERE id = $1 FOR KEY SHARE")
        .bind(low)
        .fetch_one(&mut *enqueue)
        .await
        .unwrap();
    let session = format!("{BROWSER}/auth/session");
    let mut logout = std::pin::pin!(f.call(Method::DELETE, &session, Value::Null, Some(&user)));
    let blocked = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                WHERE $1 = ANY(pg_blocking_pids(pid)) AND query LIKE 'SELECT id FROM push_subscriptions%')")
                .bind(pid).fetch_one(&f.pool).await.unwrap();
            if waiting {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    tokio::select! {
        result = blocked => result.expect("logout must wait on the low binding"),
        response = &mut logout => panic!("logout completed before enqueue released its lock: {}", response.status()),
    }
    sqlx::query("SELECT id FROM push_subscriptions WHERE id = $1 FOR KEY SHARE NOWAIT")
        .bind(high)
        .fetch_one(&mut *enqueue)
        .await
        .expect("logout cannot lock the high binding before the low one");
    assert!(
        push::enqueue(
            &mut enqueue,
            f.scope,
            &Anchor {
                account: user.account,
                kind: "channel",
                id: channel
            },
            NotificationCategory::Mention
        )
        .await
        .unwrap()
        .is_some()
    );
    enqueue.commit().await.unwrap();
    expect(
        tokio::time::timeout(Duration::from_secs(5), logout)
            .await
            .unwrap(),
        S::NO_CONTENT,
    )
    .await;
    let remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM push_subscriptions WHERE account_id = $1")
            .bind(user.account)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(remaining, 0);
}
