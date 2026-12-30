use super::*;
use axum::{body::Body, http::Request};
use owlspace_server::{ServerBuilder, auth::AccountChange};
use tower::ServiceExt;

fn config(url: String) -> ServerConfig {
    ServerConfig {
        database_url: Some(secret(url)),
        auth_local_signup_enabled: true,
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        ..ServerConfig::default()
    }
}

async fn signup(app: &Router, email: &str) -> (Browser, Uuid) {
    let (session, info) = session(
        call(
            app,
            Method::POST,
            "/api/browser/auth/signup",
            registration(email),
            None,
        )
        .await,
    )
    .await;
    (
        session,
        Uuid::parse_str(info["account_id"].as_str().unwrap()).unwrap(),
    )
}

async fn state(pool: &PgPool, account: Uuid) -> (String, i64, i64) {
    sqlx::query_as("SELECT a.status,a.access_revision,(SELECT count(*) FROM bff_sessions s WHERE s.account_id=a.id AND s.revoked_at IS NULL)
        FROM accounts a WHERE a.id=$1").bind(account).fetch_one(pool).await.unwrap()
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise the full transactional guard lifecycle"
)]
async fn account_change_guard_rolls_back_and_serializes_stale_suspend_restore_and_revocation() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, auth) = build(config(url)).await;
    let (owner, _) = login(&app, "owner@example.test", PASSWORD).await;
    let actor = browser::verified(&auth, &owner).await;
    let (_, target) = signup(&app, "member@example.test").await;
    let guard = auth
        .fence_account_change(
            auth.begin().await.unwrap(),
            &actor,
            target,
            AccountChange::Suspend,
        )
        .await
        .unwrap();
    assert!(matches!(guard.commit().await, Err(AuthError::Invalid)));
    let mut guard = auth
        .fence_account_change(
            auth.begin().await.unwrap(),
            &actor,
            target,
            AccountChange::Suspend,
        )
        .await
        .unwrap();
    assert_eq!(guard.revision(), 1);
    assert!(guard.apply(1).await.unwrap().disabled);
    assert!(matches!(guard.apply(1).await, Err(AuthError::Invalid)));
    assert!(matches!(guard.commit().await, Err(AuthError::Invalid)));
    assert_eq!(state(&pool, target).await, ("active".into(), 1, 1));
    let suspend = async {
        let mut guard = auth
            .fence_account_change(
                auth.begin().await.unwrap(),
                &actor,
                target,
                AccountChange::Suspend,
            )
            .await
            .unwrap();
        guard.apply(1).await?;
        guard.commit().await
    };
    let (first, second) = tokio::join!(suspend, async {
        let mut guard = auth
            .fence_account_change(
                auth.begin().await.unwrap(),
                &actor,
                target,
                AccountChange::Suspend,
            )
            .await
            .unwrap();
        guard.apply(1).await?;
        guard.commit().await
    });
    let changed = match (first, second) {
        (Ok(changed), Err(AuthError::Conflict)) | (Err(AuthError::Conflict), Ok(changed)) => {
            changed
        }
        results => panic!("one account revision should win: {results:?}"),
    };
    assert_eq!(
        (
            changed.revision,
            changed.sessions_revoked,
            changed.kicks_queued
        ),
        (2, 1, 0)
    );
    assert_eq!(state(&pool, target).await, ("disabled".into(), 2, 0));
    let proof = auth.prepare_reactivation(target).await.unwrap();
    let mut guard = auth
        .fence_account_change(
            auth.begin().await.unwrap(),
            &actor,
            target,
            AccountChange::Restore(proof),
        )
        .await
        .unwrap();
    assert!(!guard.apply(2).await.unwrap().disabled);
    drop(guard);
    assert_eq!(state(&pool, target).await, ("disabled".into(), 2, 0));
    let proof = auth.prepare_reactivation(target).await.unwrap();
    let mut revoke = auth
        .fence_account_change(
            auth.begin().await.unwrap(),
            &actor,
            target,
            AccountChange::RevokeSessions,
        )
        .await
        .unwrap();
    revoke.apply(2).await.unwrap();
    revoke.commit().await.unwrap();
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
    assert_eq!(state(&pool, target).await, ("disabled".into(), 3, 0));
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise HTTP policy and state changes on the same account"
)]
async fn fixed_owner_accounts_are_paginated_and_require_revisioned_disable() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let cfg = config(url);
    let (app, auth) = build(cfg.clone()).await;
    let (owner, info) = login(&app, "owner@example.test", PASSWORD).await;
    let owner_id = Uuid::parse_str(info["account_id"].as_str().unwrap()).unwrap();
    let (member, target) = signup(&app, "member@example.test").await;
    let list = async |uri: String| {
        expect(
            call(&app, Method::GET, &uri, Value::Null, Some(&owner)).await,
            S::OK,
        )
        .await
    };
    let active = list(format!("{BROWSER}/accounts?status=active&limit=1")).await;
    assert_eq!(active["items"].as_array().unwrap().len(), 1);
    assert_eq!(active["items"][0]["revision"], 1);
    let cursor = active["next_cursor"].as_str().unwrap();
    let next = list(format!(
        "{BROWSER}/accounts?status=active&limit=1&cursor={cursor}"
    ))
    .await;
    assert_ne!(
        active["items"][0]["account_id"],
        next["items"][0]["account_id"]
    );
    assert!(next["next_cursor"].is_null());
    expect(
        call(
            &app,
            Method::GET,
            "/api/browser/accounts?status=disabled",
            Value::Null,
            Some(&member),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let final_owner = post(
        &app,
        &format!("/accounts/{owner_id}/disable"),
        json!({"expected_revision":1}),
        &owner,
        S::CONFLICT,
    )
    .await;
    assert_eq!(final_owner["code"], "last_org_owner");
    assert!(matches!(
        ServerBuilder::single_organization(cfg)
            .suspend_account(owner_id)
            .await,
        Err(owlspace_server::migrations::MigrationError::Auth(
            AuthError::Authority(AuthorityError::LastOrgOwner)
        ))
    ));
    for invalid in ["", "null", "{}"] {
        expect(
            app.clone()
                .oneshot(
                    Request::post(format!("{BROWSER}/accounts/{target}/disable"))
                        .header(header::ORIGIN, browser::ORIGIN)
                        .header(header::COOKIE, &owner.cookie)
                        .header("x-owlspace-csrf", &owner.csrf)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(invalid))
                        .unwrap(),
                )
                .await
                .unwrap(),
            if invalid.is_empty() {
                S::BAD_REQUEST
            } else {
                S::UNPROCESSABLE_ENTITY
            },
        )
        .await;
    }
    assert_eq!(state(&pool, target).await, ("active".into(), 1, 1));
    post(
        &app,
        &format!("/accounts/{target}/disable"),
        json!({"expected_revision":1}),
        &owner,
        S::NO_CONTENT,
    )
    .await;
    let repeated = call(
        &app,
        Method::POST,
        &format!("{BROWSER}/accounts/{target}/disable"),
        json!({"expected_revision":2}),
        Some(&owner),
    )
    .await;
    assert!(
        !repeated
            .headers()
            .contains_key(owlspace_server::NEXT_WAKE_AT_HEADER)
    );
    expect(repeated, S::NO_CONTENT).await;
    assert_eq!(
        list(format!("{BROWSER}/accounts?status=disabled")).await["items"][0]["account_id"],
        json!(target)
    );
    for operation in ["restore", "revoke-sessions"] {
        post(
            &app,
            &format!("/accounts/{target}/{operation}"),
            json!({"expected_revision":1}),
            &owner,
            S::CONFLICT,
        )
        .await;
    }
    post(
        &app,
        &format!("/accounts/{target}/restore"),
        json!({"expected_revision":2}),
        &owner,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(state(&pool, target).await, ("active".into(), 3, 0));
    expect(
        call(
            &app,
            Method::GET,
            "/api/browser/auth/session",
            Value::Null,
            Some(&member),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let _fresh = login(&app, "member@example.test", PASSWORD).await;
    post(
        &app,
        &format!("/accounts/{target}/revoke-sessions"),
        json!({"expected_revision":3}),
        &owner,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(state(&pool, target).await, ("active".into(), 4, 0));
    let (fresh, _) = login(&app, "member@example.test", PASSWORD).await;
    expect(
        call(
            &app,
            Method::DELETE,
            "/api/browser/auth/session",
            Value::Null,
            Some(&fresh),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(state(&pool, target).await, ("active".into(), 4, 0));
    // The trusted adapter owns the policy: the library primitive does not impose last-owner protection.
    let actor = browser::verified(&auth, &owner).await;
    let mut guard = auth
        .fence_account_change(
            auth.begin().await.unwrap(),
            &actor,
            owner_id,
            AccountChange::Suspend,
        )
        .await
        .unwrap();
    guard.apply(1).await.unwrap();
    assert!(guard.commit().await.unwrap().disabled);
}

async fn admin_cli(
    url: &str,
    operation: &str,
    target: Uuid,
    flags: &[&str],
) -> std::process::Output {
    tokio::process::Command::new(env!("CARGO_BIN_EXE_owlspace-server"))
        .env_clear()
        .env("OWLSPACE_DATABASE_URL", url)
        .env("OWLSPACE_MIGRATION_DATABASE_URL", url)
        .args(flags)
        .args(["admin", operation, "--account-id", &target.to_string()])
        .output()
        .await
        .unwrap()
}

#[tokio::test]
async fn account_admin_cli_checks_mode_migrations_and_exact_target() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, _) = build(config(url.clone())).await;
    let (_, target) = signup(&app, "cli-member@example.test").await;
    for (operation, wanted) in [
        ("revoke-sessions", ("active", 2)),
        ("suspend-account", ("disabled", 3)),
        ("restore-account", ("active", 4)),
    ] {
        let run = admin_cli(&url, operation, target, &[]).await;
        assert!(
            run.status.success(),
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        assert_eq!(state(&pool, target).await, (wanted.0.into(), wanted.1, 0));
    }
    assert!(
        !admin_cli(&url, "suspend-account", Uuid::new_v4(), &[])
            .await
            .status
            .success()
    );
    assert!(
        !admin_cli(&url, "suspend-account", target, &["--mode", "gateway"])
            .await
            .status
            .success()
    );
    let Some((_empty, empty_url, empty)) = common::postgres_empty().await else {
        return;
    };
    assert!(
        !admin_cli(
            &empty_url,
            "suspend-account",
            target,
            &["--migration-mode", "apply"]
        )
        .await
        .status
        .success()
    );
    assert_eq!(
        sqlx::query_scalar::<_, Option<String>>("SELECT to_regclass('public.accounts')::text")
            .fetch_one(&empty)
            .await
            .unwrap(),
        None
    );
}
