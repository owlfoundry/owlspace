use super::*;

pub(super) async fn register(f: &Fixture, machine: Uuid, agent: Uuid) -> Value {
    let response = call(
        &f.app,
        Method::POST,
        &format!("{}/agents/connect-code", binding(f.scope, machine)),
        json!({"agent_id":agent,"name":"One-line local Agent","permissions":["read","write"]}),
        Some(&f.owner),
    )
    .await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert!(response.headers().contains_key(NEXT_WAKE_AT_HEADER));
    expect(response, S::CREATED).await
}

pub(super) async fn exchange(f: &Fixture, token: &str, code: &Value, expected: S) -> Value {
    let route = format!(
        "{M}/organizations/{}/workspaces/{}/agents/{}/connect-exchange",
        f.scope.organization_id,
        f.scope.workspace_id,
        id(code, "agent_id")
    );
    let response = transport(
        &f.app,
        Method::POST,
        &route,
        json!({"code":code["code"]}),
        Some(token),
    )
    .await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    expect(response, expected).await
}

#[tokio::test]
async fn agent_connect_code_is_machine_bound_and_redeemed_once() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (machine_id, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let (_, wrong_machine) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let agent = Uuid::new_v4();
    let code = register(&f, machine_id, agent).await;
    assert_eq!(id(&code, "agent_id"), agent);
    assert!(text(&code, "code").starts_with("owls_aconn_"));
    let expiry = OffsetDateTime::parse(text(&code, "expires_at"), &Rfc3339).unwrap();
    assert!((590..=600).contains(&(expiry - OffsetDateTime::now_utc()).whole_seconds()));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM agent_credentials WHERE agent_id=$1")
            .bind(agent)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    exchange(&f, &wrong_machine, &code, S::UNAUTHORIZED).await;
    let route = format!(
        "{M}/organizations/{}/workspaces/{}/agents/{agent}/connect-exchange",
        f.scope.organization_id, f.scope.workspace_id
    );
    let request = || {
        transport(
            &f.app,
            Method::POST,
            &route,
            json!({"code":code["code"]}),
            Some(&token),
        )
    };
    let (one, two) = tokio::join!(request(), request());
    let (win, lose) = if one.status() == S::OK {
        (one, two)
    } else {
        (two, one)
    };
    expect(lose, S::UNAUTHORIZED).await;
    let issued = expect(win, S::OK).await;
    let credential = text(&issued, "credential");
    assert!(credential.starts_with("owls_agent_"));
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authorize_agent(&mut tx, credential, f.scope, WorkspaceAction::Write)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    let root = format!("{}/agents/{agent}", binding(f.scope, machine_id));
    let replacement = format!("{root}/connect-code");
    expect(
        call(
            &f.app,
            Method::POST,
            &replacement,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::DELETE,
            &format!("{root}/credential"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let reissue = || {
        call(
            &f.app,
            Method::POST,
            &replacement,
            Value::Null,
            Some(&f.owner),
        )
    };
    let stale = expect(reissue().await, S::CREATED).await;
    let current = expect(reissue().await, S::CREATED).await;
    exchange(&f, &token, &code, S::UNAUTHORIZED).await;
    exchange(&f, &token, &stale, S::UNAUTHORIZED).await;
    exchange(&f, &token, &current, S::OK).await;
}

#[tokio::test]
async fn expired_detached_and_downgraded_agent_connect_codes_are_rejected() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (id, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let agent = Uuid::new_v4();
    let expired = register(&f, id, agent).await;
    sqlx::query("UPDATE agent_connect_codes SET expires_at=clock_timestamp() WHERE agent_id=$1")
        .bind(agent)
        .execute(&pool)
        .await
        .unwrap();
    exchange(&f, &token, &expired, S::UNAUTHORIZED).await;
    let detached = register(&f, id, Uuid::new_v4()).await;
    expect(
        call(
            &f.app,
            Method::DELETE,
            &binding(f.scope, id),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    exchange(&f, &token, &detached, S::UNAUTHORIZED).await;

    let member = signup_without_workspace_membership(&f, "agent-connect-member@example.test").await;
    let (member_machine, member_token) =
        machine(&member, "local_daemon", &[f.scope.workspace_id]).await;
    let code = register(&member, member_machine, Uuid::new_v4()).await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &format!(
                "{BROWSER}/organizations/{}/members/{}",
                f.scope.organization_id, member.caller.account_id
            ),
            json!({"role":"viewer"}),
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    exchange(&f, &member_token, &code, S::UNAUTHORIZED).await;
}

#[tokio::test]
async fn suspended_organization_and_revoked_machine_cannot_provision_agent_credentials() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let suspension = RuntimeReportPolicy(std::sync::Arc::default());
    let f = fixture_from_builder(
        planned_server(url).with_quota_policy(suspension.clone()),
        &pool,
    )
    .await;
    let (machine_id, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let agent = Uuid::new_v4();
    let code = register(&f, machine_id, agent).await;
    let order = std::sync::atomic::Ordering::SeqCst;
    suspension.0.store(true, order);
    let suspended = exchange(&f, &token, &code, S::FORBIDDEN).await;
    assert_eq!(suspended["code"], "organization_suspended");
    suspension.0.store(false, order);
    exchange(&f, &token, &code, S::OK).await;

    let pending = Uuid::new_v4();
    let pending_code = register(&f, machine_id, pending).await;
    let route = format!(
        "{BROWSER}/organizations/{}/machines/{machine_id}/credential",
        f.scope.organization_id
    );
    expect(
        call(&f.app, Method::DELETE, &route, Value::Null, Some(&f.owner)).await,
        S::NO_CONTENT,
    )
    .await;
    exchange(&f, &token, &pending_code, S::UNAUTHORIZED).await;
    let agents = format!("{}/agents", binding(f.scope, machine_id));
    expect(
        call(
            &f.app,
            Method::POST,
            &format!("{agents}/{pending}/connect-code"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let unregistered = Uuid::new_v4();
    expect(
        call(
            &f.app,
            Method::POST,
            &format!("{agents}/connect-code"),
            json!({"agent_id":unregistered,"name":"No transport","permissions":["read"]}),
            Some(&f.owner),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    assert!(
        !sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM agents WHERE id=$1)")
            .bind(unregistered)
            .fetch_one(&pool)
            .await
            .unwrap()
    );
}
