use super::*;

#[tokio::test]
async fn managed_service_enrollment_does_not_expose_a_local_setup_receipt() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let issued = issue(&f, "managed_service", &[f.scope.workspace_id], None).await;
    let receipt = format!("{}/{}", enroll_path(f.scope), id(&issued, "setup_id"));
    let read = || call(&f.app, Method::GET, &receipt, Value::Null, Some(&f.owner));
    expect(read().await, S::NOT_FOUND).await;
    let input = redemption(
        f.scope,
        text(&issued, "code"),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    expect(redeem(&f.app, input).await, S::CREATED).await;
    expect(read().await, S::NOT_FOUND).await;
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn local_retirement_revokes_authority_but_preserves_history() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let alternate = additional_workspace(&f, "Archive", DefaultAccess::Write).await;
    let member = signup_without_workspace_membership(&f, "other@example.test").await;
    let org = f.scope.organization_id;
    let issue_body = issue(
        &f,
        "local_daemon",
        &[f.scope.workspace_id, alternate.workspace_id],
        None,
    )
    .await;
    let setup = id(&issue_body, "setup_id");
    let receipt = format!("{}/{setup}", enroll_path(f.scope));
    let read = |browser: &Browser| {
        let browser = browser.clone();
        let receipt = receipt.clone();
        let app = f.app.clone();
        async move { call(&app, Method::GET, &receipt, Value::Null, Some(&browser)).await }
    };
    let pending = read(&f.owner).await;
    assert_eq!(pending.headers()[header::CACHE_CONTROL], "no-store");
    let pending = expect(pending, S::OK).await;
    assert_eq!(
        pending,
        json!({"setup_id":setup,"expires_at":issue_body["expires_at"],"redeemed_machine_id":null})
    );
    expect(read(&member.owner).await, S::NOT_FOUND).await;
    sqlx::query(
        "UPDATE organization_members SET role='admin' WHERE (organization_id,account_id)=($1,$2)",
    )
    .bind(org)
    .bind(member.caller.account_id)
    .execute(&pool)
    .await
    .unwrap();
    expect(read(&member.owner).await, S::NOT_FOUND).await;
    sqlx::query(
        "UPDATE organization_members SET role='member' WHERE (organization_id,account_id)=($1,$2)",
    )
    .bind(org)
    .bind(member.caller.account_id)
    .execute(&pool)
    .await
    .unwrap();

    let machine = Uuid::new_v4();
    let input = redemption(f.scope, text(&issue_body, "code"), machine, Uuid::new_v4());
    let response = expect(redeem(&f.app, input.clone()).await, S::CREATED).await;
    let token = text(&response, "credential");
    let settled = expect(read(&f.owner).await, S::OK).await;
    assert_eq!(settled["redeemed_machine_id"], json!(machine));
    assert!(settled.get("credential").is_none());
    expect(redeem(&f.app, input).await, S::UNAUTHORIZED).await;

    let (agent, _) = register_agent(&f, f.scope, machine).await;
    register_agent(&f, alternate, machine).await;
    sqlx::query("UPDATE workspaces SET status='archived' WHERE id=$1")
        .bind(alternate.workspace_id)
        .execute(&pool)
        .await
        .unwrap();
    let carrier = open_machine(&f.app, f.scope.workspace_id, token).await;
    let (binding_before, ack_before): (i64, i64) = sqlx::query_as(
        "SELECT binding_version, acked_binding_version FROM machines WHERE (organization_id,id)=($1,$2)")
        .bind(org).bind(machine).fetch_one(&pool).await.unwrap();
    let path = format!("{BROWSER}/organizations/{org}/machines/{machine}");
    expect(
        call(
            &f.app,
            Method::DELETE,
            &path,
            Value::Null,
            Some(&member.owner),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let retired = call(&f.app, Method::DELETE, &path, Value::Null, Some(&f.owner)).await;
    assert!(retired.headers().contains_key(NEXT_WAKE_AT_HEADER));
    expect(retired, S::NO_CONTENT).await;
    let replay = call(&f.app, Method::DELETE, &path, Value::Null, Some(&f.owner)).await;
    assert!(!replay.headers().contains_key(NEXT_WAKE_AT_HEADER));
    expect(replay, S::NO_CONTENT).await;
    expect(read(&f.owner).await, S::NOT_FOUND).await;
    expect(
        call(&f.app, Method::GET, &path, Value::Null, Some(&f.owner)).await,
        S::NOT_FOUND,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &binding(f.scope, machine),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NOT_FOUND,
    )
    .await;
    expect(
        transport(
            &f.app,
            Method::GET,
            &format!("{M}/bindings"),
            Value::Null,
            Some(token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let re_admit = transport(&f.app, Method::POST, "/internal/ws/auth", json!({
        "kind":"machine", "workspace_id": f.scope.workspace_id, "generation": Uuid::new_v4(), "token": token
    }), Some(MAINTENANCE_KEY)).await;
    expect(re_admit, S::UNAUTHORIZED).await;
    acknowledge(&f.app, &carrier, json!(binding_before + 1)).await;

    let state: (bool, i64, i64, bool) = sqlx::query_as(
        "SELECT retired_at IS NOT NULL, binding_version,
        acked_binding_version, binding_retry_at IS NULL AND binding_lease_until IS NULL
        FROM machines WHERE (organization_id,id)=($1,$2)",
    )
    .bind(org)
    .bind(machine)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(state, (true, binding_before + 1, ack_before, true));
    let (detached, removed, kicks, audit): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT
        (SELECT count(*) FROM workspace_machines WHERE machine_id=$1 AND detached_at IS NOT NULL),
        (SELECT count(*) FROM agents WHERE machine_id=$1 AND removed_at IS NOT NULL),
        (SELECT count(*) FROM ws_connections WHERE machine_id=$1 AND kick_requested_at IS NOT NULL),
        (SELECT count(*) FROM audit_events WHERE target_id=$1 AND operation='machine.retire')",
    )
    .bind(machine)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((detached, removed, kicks, audit), (2, 2, 1, 1));
    assert!(!sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM agent_credentials WHERE agent_id=$1 AND revoked_at IS NULL)")
        .bind(agent).fetch_one(&pool).await.unwrap());
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn retirement_serializes_against_recovery_and_attachment() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let extra = additional_workspace(&f, "New binding", DefaultAccess::Write).await;
    let issued = issue(&f, "local_daemon", &[f.scope.workspace_id], None).await;
    let initial_setup = id(&issued, "setup_id");
    let machine = Uuid::new_v4();
    let installation = Uuid::new_v4();
    expect(
        redeem(
            &f.app,
            redemption(f.scope, text(&issued, "code"), machine, installation),
        )
        .await,
        S::CREATED,
    )
    .await;
    sqlx::query(
        "UPDATE enrollments SET expires_at = clock_timestamp() - interval '1 second' WHERE id=$1",
    )
    .bind(initial_setup)
    .execute(&pool)
    .await
    .unwrap();
    expect(
        call(
            &f.app,
            Method::GET,
            &format!("{}/{initial_setup}", enroll_path(f.scope)),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NOT_FOUND,
    )
    .await;
    let path = format!(
        "{BROWSER}/organizations/{}/machines/{machine}",
        f.scope.organization_id
    );
    expect(
        call(
            &f.app,
            Method::DELETE,
            &format!("{path}/credential"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let recovery = issue(&f, "local_daemon", &[extra.workspace_id], Some(machine)).await;
    let pending = issue(&f, "local_daemon", &[f.scope.workspace_id], Some(machine)).await;
    let recover = redemption(f.scope, text(&recovery, "code"), machine, installation);
    let attach = binding(extra, machine);
    let (retired, redeemed, attached) = tokio::join!(
        call(&f.app, Method::DELETE, &path, Value::Null, Some(&f.owner)),
        redeem(&f.app, recover.clone()),
        call(&f.app, Method::PUT, &attach, Value::Null, Some(&f.owner)),
    );
    expect(retired, S::NO_CONTENT).await;
    assert!(matches!(redeemed.status(), S::CREATED | S::UNAUTHORIZED));
    assert!(matches!(attached.status(), S::NO_CONTENT | S::NOT_FOUND));
    expect(redeem(&f.app, recover).await, S::UNAUTHORIZED).await;
    expect(
        redeem(
            &f.app,
            redemption(f.scope, text(&pending, "code"), machine, installation),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let retained: (bool, bool, bool) = sqlx::query_as(
        "SELECT
        EXISTS (SELECT 1 FROM machines WHERE id=$1 AND retired_at IS NOT NULL),
        EXISTS (SELECT 1 FROM workspace_machines WHERE machine_id=$1 AND detached_at IS NULL),
        EXISTS (SELECT 1 FROM enrollments WHERE recovery_machine_id=$1 AND consumed_at IS NULL)",
    )
    .bind(machine)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(retained, (true, false, false));
    let issue_after = call(
        &f.app,
        Method::POST,
        &enroll_path(f.scope),
        json!({
            "kind":"local_daemon", "workspace_ids":[], "recovery_machine_id":machine
        }),
        Some(&f.owner),
    )
    .await;
    expect(issue_after, S::NOT_FOUND).await;
}
