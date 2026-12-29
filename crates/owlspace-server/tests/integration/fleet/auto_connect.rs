use super::*;

fn assert_machine_binding_compatible(agent: &Value) {
    // The v0.14 agent accepts additive sibling fields, but its runtime config is strict.
    #[derive(Debug, PartialEq, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LegacyConfig {
        harness: Option<String>,
        channel: Option<String>,
        model: Option<String>,
        reasoning_effort: Option<String>,
        max_concurrent_turns: Option<u32>,
    }
    #[derive(serde::Deserialize)]
    struct LegacyAgent {
        desired_runtime_config: LegacyConfig,
    }
    let decoded: LegacyAgent = serde_json::from_value(agent.clone()).unwrap();
    assert_eq!(
        decoded.desired_runtime_config,
        LegacyConfig {
            harness: Some("a13n-harness-ui".into()),
            channel: None,
            model: Some("first-model".into()),
            reasoning_effort: Some("high".into()),
            max_concurrent_turns: None,
        }
    );
    let current: owlspace_types::fleet::MachineBindingAgent =
        serde_json::from_value(agent.clone()).unwrap();
    let config = current.runtime_config().unwrap();
    assert_eq!(
        config.workspace_directory_mode,
        Some(owlspace_types::fleet::WorkspaceDirectoryMode::Isolated)
    );
    assert_eq!(config.acp_config_options["fast"], "on");
}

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

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one initial receipt is exercised across commit, claim, edit and cleanup"
)]
async fn initial_runtime_and_project_commit_once_and_replay_after_claim_and_cleanup() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (machine, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let path = binding(f.scope, machine);
    let agent = Uuid::new_v4();
    let create = format!("{}/projects", ws(f.scope));
    let project = expect(
        call(
            &f.app,
            Method::POST,
            &create,
            json!({"name":"Initial project"}),
            Some(&f.owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    let project_id = id(&project, "project_id");
    let body = json!({"agent":{"agent_id":agent,"name":"Initial ACP","permissions":["read","write"]},
        "harness":"a13n-harness-ui", "intent_id":Uuid::new_v4(), "default_project_id":project_id,
        "runtime_config":{"model":"first-model","reasoning_effort":"high","workspace_directory_mode":"isolated","acp_config_options":{"fast":"on"}}});
    let mut invalid = body.clone();
    invalid["default_project_id"] = json!(Uuid::new_v4());
    let approve = |body| {
        let endpoint = format!("{path}/agents/auto-connect");
        let f = &f;
        async move { call(&f.app, Method::POST, &endpoint, body, Some(&f.owner)).await }
    };
    expect(approve(invalid).await, S::NOT_FOUND).await;
    assert_eq!(
        snapshot(&f, &token).await["bindings"][0]["agents"],
        json!([])
    );
    let intent = expect(approve(body.clone()).await, S::CREATED).await;
    let endpoint = format!("{path}/agents/{agent}");
    let get = || async {
        expect(
            call(&f.app, Method::GET, &endpoint, Value::Null, Some(&f.owner)).await,
            S::OK,
        )
        .await
    };
    let registered = get().await;
    assert_eq!(registered["default_project_id"], json!(project_id));
    assert_eq!(
        registered["desired_runtime_config"]["acp_config_options"]["fast"],
        "on"
    );
    assert_eq!(
        registered["desired_runtime_config"]["workspace_directory_mode"],
        "isolated"
    );
    assert_machine_binding_compatible(&snapshot(&f, &token).await["bindings"][0]["agents"][0]);
    expect(claim(&f, &token, &intent).await, S::OK).await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{endpoint}/runtime-config"),
            json!({"harness":"a13n-harness-ui","model":"edited-model"}),
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let update = |expected, target| {
        let endpoint = format!("{endpoint}/default-project");
        let f = &f;
        async move {
            call(
                &f.app,
                Method::PUT,
                &endpoint,
                json!({"expected_default_project_id":expected,"default_project_id":target}),
                Some(&f.owner),
            )
            .await
        }
    };
    expect(update(None::<Uuid>, None::<Uuid>).await, S::CONFLICT).await;
    expect(update(Some(project_id), None).await, S::NO_CONTENT).await;
    expect(update(Some(project_id), None).await, S::NO_CONTENT).await;
    sqlx::query("DELETE FROM agent_connect_codes WHERE agent_id=$1")
        .bind(agent)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(expect(approve(body).await, S::CREATED).await, intent);
    let updated = get().await;
    assert!(updated["default_project_id"].is_null());
    assert_eq!(updated["desired_runtime_config"]["model"], "edited-model");
    expect(update(None, Some(project_id)).await, S::NO_CONTENT).await;
    sqlx::query(
        "DELETE FROM workspace_projects WHERE organization_id=$1 AND workspace_id=$2 AND id=$3",
    )
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .bind(project_id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(get().await["default_project_id"].is_null());
}

#[tokio::test]
async fn renewal_compares_the_expired_receipt_and_preserves_edited_config() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (machine, _) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let path = binding(f.scope, machine);
    let approve = |body| {
        let endpoint = format!("{path}/agents/auto-connect");
        let f = &f;
        async move { call(&f.app, Method::POST, &endpoint, body, Some(&f.owner)).await }
    };
    let pending = Uuid::new_v4();
    let mut draft = json!({"agent":{"agent_id":pending,"name":"Pending ACP","permissions":["read","write"]},
        "harness":"a13n-harness-ui", "intent_id":Uuid::new_v4(), "runtime_config":{"channel":"acp"}});
    let original = expect(approve(draft.clone()).await, S::CREATED).await;
    let expire = |field: &'static str| {
        let pool = &pool;
        async move {
            sqlx::query("UPDATE agents SET initial_auto_connect_receipt = jsonb_set(initial_auto_connect_receipt,
                            ARRAY[$1,'expires_at'], to_jsonb('2000-01-01T00:00:00Z'::text)) WHERE id=$2")
                .bind(field).bind(pending).execute(pool).await.unwrap();
            sqlx::query("DELETE FROM agent_connect_codes WHERE agent_id=$1")
                .bind(pending)
                .execute(pool)
                .await
                .unwrap();
        }
    };
    let edit = |channel: Value| {
        let f = &f;
        let endpoint = format!("{path}/agents/{pending}/runtime-config");
        async move {
            expect(
                call(
                    &f.app,
                    Method::PUT,
                    &endpoint,
                    json!({"harness":"a13n-harness-ui","channel":channel,"model":"owner-edit"}),
                    Some(&f.owner),
                )
                .await,
                S::NO_CONTENT,
            )
            .await;
        }
    };
    edit(Value::Null).await;
    let mut renew = draft.clone();
    renew["intent_id"] = json!(Uuid::new_v4());
    renew["renewal_of"] = original["request_id"].clone();
    expect(approve(renew.clone()).await, S::CONFLICT).await;
    expire("receipt").await;
    expect(approve(renew.clone()).await, S::CONFLICT).await;
    edit(json!("acp")).await;
    draft["intent_id"] = json!(Uuid::new_v4());
    expect(approve(draft).await, S::CONFLICT).await;
    let renewed = expect(approve(renew.clone()).await, S::CREATED).await;
    assert_eq!(
        expect(approve(renew.clone()).await, S::CREATED).await,
        renewed
    );
    expire("latest_renewal").await;
    assert_eq!(
        expect(approve(renew.clone()).await, S::CREATED).await["request_id"],
        renewed["request_id"]
    );
    let mut next = renew.clone();
    next["intent_id"] = json!(Uuid::new_v4());
    next["renewal_of"] = renewed["request_id"].clone();
    expect(approve(next).await, S::CREATED).await;
    expect(approve(renew).await, S::CONFLICT).await;
    let pending_detail = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{path}/agents/{pending}"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(
        pending_detail["desired_runtime_config"]["model"],
        "owner-edit"
    );
}

#[tokio::test]
async fn preview_is_owner_requested_machine_scoped_and_cached() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (machine, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let path = binding(f.scope, machine);
    let (_, other_token) = super::machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let options = |method, harness: &str| {
        let path = format!("{path}/runtime-options/{harness}");
        let f = &f;
        async move {
            expect(
                call(&f.app, method, &path, Value::Null, Some(&f.owner)).await,
                S::OK,
            )
            .await
        }
    };
    assert_eq!(
        options(Method::GET, "codex").await["state"],
        "not_requested"
    );
    assert!(snapshot(&f, &token).await["runtime_option_catalog_request"].is_null());
    assert_eq!(options(Method::POST, "codex").await["state"], "pending");
    assert_eq!(
        options(Method::POST, "a13n-harness-ui").await["state"],
        "busy"
    );
    let manifest = expect(
        transport(
            &f.app,
            Method::GET,
            &format!("{M}/bindings"),
            Value::Null,
            Some(&token),
        )
        .await,
        S::OK,
    )
    .await;
    let request = &manifest["runtime_option_catalog_request"];
    let body = json!({"request_id":request["request_id"],"options":[{"id":"model","category":"model","name":"Model","current_value":"fixture","options":[{"value":"fixture","name":"Fixture model"}]}]});
    let post = |token: &str| {
        let token = token.to_owned();
        let body = body.clone();
        let f = &f;
        async move {
            transport(
                &f.app,
                Method::PUT,
                &format!("{M}/runtime-option-catalog"),
                body,
                Some(&token),
            )
            .await
        }
    };
    expect(post(&other_token).await, S::CONFLICT).await;
    expect(post(&token).await, S::NO_CONTENT).await;
    expect(post(&token).await, S::CONFLICT).await;
    assert_eq!(
        options(Method::POST, "codex").await["options"],
        body["options"]
    );
    assert_eq!(
        options(Method::POST, "a13n-harness-ui").await["state"],
        "pending"
    );
}
