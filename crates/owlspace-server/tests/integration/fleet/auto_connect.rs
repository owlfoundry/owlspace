use super::*;

fn request(agent: Uuid) -> Value {
    json!({"agent":{"agent_id":agent,"name":"Auto-connected Agent","permissions":["read","write"]},"harness":"codex"})
}

async fn approve(f: &Fixture, machine: Uuid, agent: Uuid, session: &Browser) -> Response {
    call(
        &f.app,
        Method::POST,
        &format!("{}/agents/auto-connect", binding(f.scope, machine)),
        request(agent),
        Some(session),
    )
    .await
}

async fn claim(f: &Fixture, token: &str, intent: &Value) -> Response {
    transport(
        &f.app,
        Method::POST,
        &format!(
            "{M}/organizations/{}/workspaces/{}/agents/{}/connect-claim",
            f.scope.organization_id,
            f.scope.workspace_id,
            id(intent, "agent_id")
        ),
        json!({"request_id":intent["request_id"]}),
        Some(token),
    )
    .await
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "Keep the complete renewal, exchange, concurrent claim, and revoke lifecycle on one Agent"
)]
async fn owner_authorizes_offline_and_only_one_current_machine_claims() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (machine_id, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let (_, other_token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let agent = Uuid::new_v4();
    let baseline = snapshot(&f, &token).await["binding_version"]
        .as_i64()
        .unwrap();
    let approval = approve(&f, machine_id, agent, &f.owner).await;
    assert!(approval.headers().contains_key(NEXT_WAKE_AT_HEADER));
    let intent = expect(approval, S::CREATED).await;
    assert_eq!(intent.as_object().unwrap().len(), 3);
    let expiry = OffsetDateTime::parse(text(&intent, "expires_at"), &Rfc3339).unwrap();
    assert!((590..=600).contains(&(expiry - OffsetDateTime::now_utc()).whole_seconds()));
    assert_eq!(
        expect(approve(&f, machine_id, agent, &f.owner).await, S::CREATED).await,
        intent
    );
    let view = snapshot(&f, &token).await;
    let projected = &view["bindings"][0]["agents"][0];
    assert_eq!(view["binding_version"], baseline + 1);
    assert_eq!(projected["auto_connect_request_id"], intent["request_id"]);
    assert_eq!(projected["auto_connect_harness"], "codex");
    assert_eq!(projected["desired_runtime_config"]["harness"], "codex");
    assert!(!projected["runtime_account_eligible"].as_bool().unwrap());
    assert!(!projected.as_object().unwrap().contains_key("credential"));
    expect(claim(&f, &other_token, &intent).await, S::UNAUTHORIZED).await;

    sqlx::query("UPDATE agent_connect_codes SET expires_at=clock_timestamp() WHERE agent_id=$1")
        .bind(agent)
        .execute(&pool)
        .await
        .unwrap();
    expect(claim(&f, &token, &intent).await, S::UNAUTHORIZED).await;
    let new_intent = expect(approve(&f, machine_id, agent, &f.owner).await, S::CREATED).await;
    assert_ne!(new_intent["request_id"], intent["request_id"]);
    assert_eq!(new_intent["agent_id"], intent["agent_id"]);
    let path = format!("{}/agents/{agent}", binding(f.scope, machine_id));
    let manual = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{path}/connect-code"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    expect(claim(&f, &token, &new_intent).await, S::UNAUTHORIZED).await;
    let current = expect(approve(&f, machine_id, agent, &f.owner).await, S::CREATED).await;
    super::connect_codes::exchange(&f, &token, &manual, S::UNAUTHORIZED).await;
    let (one, two) = tokio::join!(claim(&f, &token, &current), claim(&f, &token, &current));
    let (win, lose) = if one.status() == S::OK {
        (one, two)
    } else {
        (two, one)
    };
    assert_eq!(win.headers()[header::CACHE_CONTROL], "no-store");
    let issued = expect(win, S::OK).await;
    expect(lose, S::UNAUTHORIZED).await;
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authorize_agent(
            &mut tx,
            text(&issued, "credential"),
            f.scope,
            WorkspaceAction::Write,
        )
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    let fetched = snapshot(&f, &token).await;
    assert_eq!(
        fetched["bindings"][0]["agents"][0]["runtime_account_eligible"],
        true
    );
    assert!(
        fetched["bindings"][0]["agents"][0]
            .get("auto_connect_request_id")
            .is_none()
    );
    expect(approve(&f, machine_id, agent, &f.owner).await, S::CONFLICT).await;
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
    let reauthorized = expect(approve(&f, machine_id, agent, &f.owner).await, S::CREATED).await;
    expect(claim(&f, &token, &current).await, S::UNAUTHORIZED).await;
    let version = snapshot(&f, &token).await["binding_version"]
        .as_i64()
        .unwrap();
    let revoke = call(
        &f.app,
        Method::DELETE,
        &format!("{path}/credential"),
        Value::Null,
        Some(&f.owner),
    )
    .await;
    assert!(revoke.headers().contains_key(NEXT_WAKE_AT_HEADER));
    expect(revoke, S::NO_CONTENT).await;
    let revoked = snapshot(&f, &token).await;
    assert_eq!(revoked["binding_version"], version + 1);
    assert!(
        revoked["bindings"][0]["agents"][0]
            .get("auto_connect_request_id")
            .is_none()
    );
    expect(claim(&f, &token, &reauthorized).await, S::UNAUTHORIZED).await;
    let renewed = expect(approve(&f, machine_id, agent, &f.owner).await, S::CREATED).await;
    expect(claim(&f, &token, &renewed).await, S::OK).await;
}

#[tokio::test]
async fn owner_approval_does_not_allow_admin_provider_changes_or_stale_runtime_reports() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let owner = signup_without_workspace_membership(&f, "auto-connect-owner@example.test").await;
    let (machine_id, token) = machine(&owner, "local_daemon", &[f.scope.workspace_id]).await;
    let agent = Uuid::new_v4();
    expect(approve(&f, machine_id, agent, &f.owner).await, S::FORBIDDEN).await;
    let intent = expect(
        approve(&f, machine_id, agent, &owner.owner).await,
        S::CREATED,
    )
    .await;
    let version = snapshot(&f, &token).await["binding_version"]
        .as_i64()
        .unwrap();
    let config = format!(
        "{}/agents/{agent}/runtime-config",
        binding(f.scope, machine_id)
    );
    let change = json!({"harness":"claude"});
    expect(
        call(&f.app, Method::PUT, &config, change.clone(), Some(&f.owner)).await,
        S::FORBIDDEN,
    )
    .await;
    expect(
        call(&f.app, Method::PUT, &config, change, Some(&owner.owner)).await,
        S::NO_CONTENT,
    )
    .await;
    expect(claim(&f, &token, &intent).await, S::UNAUTHORIZED).await;
    for (version, status) in [(version, S::CONFLICT), (version + 1, S::NO_CONTENT)] {
        let req = Request::put(format!("{M}/runtime-state"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header("X-OwlSpace-Binding-Version", version.to_string())
            .body(Body::from(r#"{"harnesses":[],"agents":[]}"#))
            .unwrap();
        expect(f.app.clone().oneshot(req).await.unwrap(), status).await;
    }
}
