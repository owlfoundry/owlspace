use axum::extract::Path;
use owlspace_server::{
    auth::{AuthError, AuthService, BrowserMutation, OwnerSelector},
    authority::{Authority, OrgAction, OrgRole},
};
use owlspace_types::TenancyMode;

use super::*;
use crate::authority::{OwnerJournal, install_owner_journal};

async fn extension_write(
    State(auth): State<AuthService>,
    Path(org): Path<Uuid>,
    BrowserMutation(session): BrowserMutation,
) -> Result<S, AuthError> {
    let session = auth.verify_provider_session(session).await?;
    let mut tx = auth.begin().await?;
    auth.authority()
        .fence_organization_write(&mut tx, org, &[session.account_id()])
        .await?;
    let caller = auth.fence_session(&mut tx, &session).await?;
    auth.authority()
        .authorizer()
        .organization(&mut tx, caller, org, OrgAction::UsePersonalFiles)
        .await?;
    sqlx::query("INSERT INTO extension_writes VALUES ($1)")
        .bind(session.account_id())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(S::NO_CONTENT)
}

#[tokio::test]
async fn extension_write_checks_browser_proof_live_provider_and_transactional_revocation() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    sqlx::query("CREATE TABLE extension_writes (account_id uuid NOT NULL)")
        .execute(&pool)
        .await
        .unwrap();
    let (provider, server) = mock().await;
    let hybrid = ServerConfig {
        auth_local_password_enabled: true,
        auth_local_signup_enabled: true,
        ..config(&provider, secret(url))
    };
    let app = ServerBuilder::single_organization(hybrid.clone())
        .with_extension_routes(|ctx| {
            Router::new()
                .route("/ext/write/{org}", post(extension_write))
                .with_state(ctx.auth)
        })
        .build()
        .await
        .unwrap();
    let (hosted, account) = hosted_session(&app, &provider).await;
    ServerBuilder::single_organization(hybrid)
        .grant_owner(OwnerSelector::AccountId(account))
        .await
        .unwrap();
    let org: Uuid = sqlx::query_scalar("SELECT id FROM organizations WHERE kind = 'fixed'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let (local, local_info) = browser::session(
        call(
            &app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            browser::registration("extension-local@example.test"),
            None,
        )
        .await,
    )
    .await;
    let local_account = serde_json::from_value(local_info["account_id"].clone()).unwrap();

    let path = format!("/ext/write/{org}");
    let write = |browser| call(&app, Method::POST, &path, Value::Null, Some(browser));
    let bad_csrf = Browser {
        cookie: hosted.cookie.clone(),
        csrf: "invalid".into(),
    };
    expect(write(&bad_csrf).await, S::FORBIDDEN).await;
    expect(
        browser::request(
            &app,
            Method::POST,
            &path,
            Value::Null,
            Some(&hosted),
            "https://other.example.test",
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    assert_eq!(provider.introspections.load(SeqCst), 0);

    provider.active.store(false, SeqCst);
    expect(write(&hosted).await, S::UNAUTHORIZED).await;
    assert_eq!(provider.introspections.load(SeqCst), 1);
    expect(write(&local).await, S::NO_CONTENT).await;
    assert_eq!(provider.introspections.load(SeqCst), 1);
    provider.active.store(true, SeqCst);
    provider.wrong_introspection.store(true, SeqCst);
    expect(write(&hosted).await, S::UNAUTHORIZED).await;
    provider.wrong_introspection.store(false, SeqCst);
    expect(write(&hosted).await, S::NO_CONTENT).await;
    assert_eq!(provider.introspections.load(SeqCst), 3);
    expect(
        common::revoke_while_locked(&pool, account, true, write(&hosted)).await,
        S::UNAUTHORIZED,
    )
    .await;
    assert_eq!(provider.introspections.load(SeqCst), 4);
    let mut written: Vec<Uuid> = sqlx::query_scalar("SELECT account_id FROM extension_writes")
        .fetch_all(&pool)
        .await
        .unwrap();
    written.sort_unstable();
    let mut expected = [account, local_account];
    expected.sort_unstable();
    assert_eq!(written, expected);
    server.abort();
}

#[tokio::test]
async fn operator_owner_grant_commits_or_rolls_back_extension_accounting_with_the_role() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    install_owner_journal(&pool).await;
    let authority = Authority::new(TenancyMode::SingleOrganization);
    let mut tx = pool.begin().await.unwrap();
    let founder = Authority::register_account(&mut tx, Some("founder@example.test"), "Founder")
        .await
        .unwrap();
    let org = authority
        .bootstrap_single(&mut tx, founder, "Fixed")
        .await
        .unwrap()
        .organization_id;
    tx.commit().await.unwrap();

    let (provider, server) = mock().await;
    let config = config(&provider, secret(url));
    let (app, _) = build(config.clone()).await;
    let (_, account) = hosted_session(&app, &provider).await;
    let grant = |reject| {
        ServerBuilder::single_organization(config.clone())
            .with_quota_policy(OwnerJournal { reject })
            .grant_owner(OwnerSelector::AccountId(account))
    };
    let role = || {
        sqlx::query_scalar::<_, OrgRole>("SELECT role FROM organization_members WHERE (organization_id, account_id) = ($1, $2) AND active")
            .bind(org).bind(account).fetch_optional(&pool)
    };
    assert!(grant(true).await.is_err());
    assert_eq!(role().await.unwrap(), None);
    let recorded = || {
        sqlx::query_as::<_, (Uuid, Uuid)>(
            "SELECT organization_id, account_id FROM extension_owner_grants",
        )
        .fetch_all(&pool)
    };
    assert_eq!(recorded().await.unwrap(), [] as [(Uuid, Uuid); 0]);
    assert_eq!(grant(false).await.unwrap(), account);
    assert_eq!(role().await.unwrap(), Some(OrgRole::Owner));
    assert_eq!(recorded().await.unwrap(), [(org, account)]);
    assert_eq!(
        grant(true).await.unwrap(),
        account,
        "an existing Owner skips the policy"
    );
    server.abort();
}

async fn extension_workspace_write(
    State(auth): State<AuthService>,
    Path((org, workspace, verify)): Path<(Uuid, Uuid, bool)>,
    BrowserMutation(session): BrowserMutation,
) -> Result<S, AuthError> {
    let session = if verify {
        auth.verify_provider_session(session).await?
    } else {
        session
    };
    let mut tx = auth.begin().await?;
    auth.fence_workspace_write(
        &mut tx,
        &session,
        WorkspaceScope {
            organization_id: org,
            workspace_id: workspace,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(S::NO_CONTENT)
}

#[tokio::test]
async fn workspace_extension_write_requires_current_owlauth_proof() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (provider, server) = mock().await;
    let cfg = config(&provider, secret(url));
    let app = ServerBuilder::single_organization(cfg.clone())
        .with_extension_routes(|ctx| {
            Router::new()
                .route(
                    "/ext/write/{org}/{workspace}/{verify}",
                    post(extension_workspace_write),
                )
                .with_state(ctx.auth)
        })
        .build()
        .await
        .unwrap();
    let (browser, account) = hosted_session(&app, &provider).await;
    ServerBuilder::single_organization(cfg)
        .grant_owner(OwnerSelector::AccountId(account))
        .await
        .unwrap();
    let (org, workspace): (Uuid, Uuid) =
        sqlx::query_as("SELECT id, default_workspace_id FROM organizations WHERE kind = 'fixed'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let write = |verify| {
        let path = format!("/ext/write/{org}/{workspace}/{verify}");
        let app = &app;
        let browser = &browser;
        async move { call(app, Method::POST, &path, Value::Null, Some(browser)).await }
    };
    let denied = expect(write(false).await, S::SERVICE_UNAVAILABLE).await;
    assert_eq!(denied["code"], "identity_provider_unavailable");
    assert_eq!(provider.introspections.load(SeqCst), 0);
    expect(write(true).await, S::NO_CONTENT).await;
    assert_eq!(provider.introspections.load(SeqCst), 1);
    server.abort();
}
