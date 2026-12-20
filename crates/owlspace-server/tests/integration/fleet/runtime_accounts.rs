use super::*;

fn operation_id() -> Uuid {
    let millis =
        u128::try_from(OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000).unwrap();
    let random = Uuid::new_v4().as_u128();
    Uuid::from_u128((millis << 80) | (7 << 76) | (random & ((1 << 76) - 1)))
}

fn account(slot: Uuid) -> Value {
    let now = OffsetDateTime::now_utc().unix_timestamp();
    json!({"slot_id":slot,"provider":"codex","selectable":true,"observed_at":now,"usage":{
        "status":"available","windows":[
            {"bucket":"codex","used_percent":89,"duration_minutes":300,"resets_at":now - 60},
            {"bucket":"codex_spark","used_percent":42.5,"duration_minutes":10080,"resets_at":now + 3600}
        ],
        "balance":{"amount":"18.25","currency":"USD"},"credits":"2.6"
    }})
}

async fn report(f: &Fixture, token: &str, body: Value, status: S) -> Value {
    expect(
        transport(
            &f.app,
            Method::PUT,
            &format!("{M}/runtime-accounts"),
            body,
            Some(token),
        )
        .await,
        status,
    )
    .await
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn runtime_account_usage_is_scoped_and_selection_fences_late_reports() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let scope = f.scope;
    let (machine, token) = machine(&f, "local_daemon", &[scope.workspace_id]).await;
    let (agent, agent_token) = register_agent(&f, scope, machine).await;
    let (other_agent, _) = register_agent(&f, scope, machine).await;
    let carrier = open_machine(&f.app, scope.workspace_id, &token).await;
    let admin = signup_without_workspace_membership(&f, "usage-admin@example.test").await;
    let viewer = signup_without_workspace_membership(&f, "usage-viewer@example.test").await;
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_organization_member(
            &mut tx,
            f.caller,
            scope.organization_id,
            admin.caller.account_id,
            Some(OrgRole::Admin),
        )
        .await
        .unwrap();
    f.auth
        .authority()
        .set_organization_member(
            &mut tx,
            f.caller,
            scope.organization_id,
            viewer.caller.account_id,
            Some(OrgRole::Viewer),
        )
        .await
        .unwrap();
    f.auth
        .authority()
        .set_workspace_member(
            &mut tx,
            f.caller,
            scope,
            viewer.caller.account_id,
            Some(WorkspaceRole::Viewer),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    sqlx::query("INSERT INTO machine_runtime_slots (organization_id, machine_id, slot_id, provider) SELECT $1, $2, unnest($3::uuid[]), 'codex'")
        .bind(scope.organization_id)
        .bind(machine)
        .bind(&[first, second][..])
        .execute(&pool)
        .await
        .unwrap();
    let version = snapshot(&f, &token).await["binding_version"]
        .as_i64()
        .unwrap();
    let path = binding(scope, machine);
    let usage = format!("{path}/agents/{agent}/runtime-usage");
    let machine_accounts = format!(
        "{BROWSER}/organizations/{}/machines/{machine}/runtime-accounts",
        scope.organization_id
    );
    let link = |agent_id, slot_id| json!({"workspace_id":scope.workspace_id,"agent_id":agent_id,"slot_id":slot_id});
    let native = Uuid::new_v4();
    let mut native_observation = account(native);
    native_observation["selectable"] = json!(false);
    native_observation["native_login"] = json!("signed_in");
    let body = |sequence, version, slot| {
        json!({"sequence":sequence,"binding_version":version,"device_login_providers":["codex"],"enabled":true,
        "accounts":[account(first),account(second),native_observation],"links":[link(agent,slot),link(other_agent,native)]})
    };
    expect(transport(&f.app, Method::PUT, &format!("{M}/runtime-state"), json!({"harnesses":[],"agents":[{"workspace_id":scope.workspace_id,"agent_id":agent,"effective":{"harness":"codex"},"config_source":"auto_detected"}]}), Some(&token)).await, S::NO_CONTENT).await;
    let mut invalid = body(1, version, native);
    invalid["accounts"][0]["email"] = json!("never@example.test");
    report(&f, &token, invalid, S::BAD_REQUEST).await;
    let mut invalid = body(1, version, native);
    invalid["accounts"][0]["native_login"] = json!("signed_in");
    report(&f, &token, invalid, S::BAD_REQUEST).await;
    report(&f, &agent_token, body(1, version, native), S::UNAUTHORIZED).await;
    report(&f, &token, body(1, version, native), S::OK).await;
    let read = async |route: &str, user: &Browser| {
        expect(
            call(&f.app, Method::GET, route, Value::Null, Some(user)).await,
            S::OK,
        )
        .await
    };
    let observed = read(&usage, &viewer.owner).await;
    assert_eq!(read(&usage, &admin.owner).await, observed);
    assert_eq!(observed["account"]["usage"]["balance"]["amount"], "18.25");
    assert_eq!(observed["account"]["usage"]["status"], "available");
    let windows = observed["account"]["usage"]["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0]["bucket"], "codex_spark");
    assert_eq!(windows[0]["duration_minutes"], 10080);
    let owner_accounts = read(&machine_accounts, &f.owner).await;
    let owner_native = owner_accounts["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["slot_id"] == json!(native))
        .unwrap();
    assert_eq!(owner_native["usage"]["windows"], json!(windows));
    assert_eq!(owner_native["selectable"], false);
    assert_eq!(owner_native["native_login"], "signed_in");
    assert!(observed["account"].get("native_login").is_none());
    assert_eq!(observed["share_runtime_usage"], Value::Null);
    assert!(!observed.to_string().contains(&first.to_string()));
    expect(
        call(
            &f.app,
            Method::GET,
            &machine_accounts,
            Value::Null,
            Some(&admin.owner),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &usage,
            json!({"share_runtime_usage":false}),
            Some(&admin.owner),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &usage,
            json!({"share_runtime_usage":false}),
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(read(&usage, &viewer.owner).await["account"], Value::Null);
    assert_eq!(read(&usage, &admin.owner).await["account"], Value::Null);
    assert_eq!(read(&usage, &f.owner).await["share_runtime_usage"], false);
    let other = format!("{path}/agents/{other_agent}/runtime-usage");
    assert_eq!(
        read(&other, &admin.owner).await["account"]["usage"]["windows"][0]["used_percent"],
        42.5
    );
    let shallow = read(&path, &admin.owner).await;
    assert!(!shallow.to_string().contains("runtime_usage"));
    let selection = format!("{path}/agents/{agent}/runtime-account");
    expect(
        call(
            &f.app,
            Method::PUT,
            &selection,
            json!({"expected_revision":0,"choice":{"mode":"managed","provider":"codex","ordered_slot_ids":[first,second],"selected_slot_id":second}}),
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(read(&usage, &f.owner).await["account"], Value::Null);
    report(&f, &token, body(2, version, native), S::CONFLICT).await;
    let binding = snapshot(&f, &token).await;
    let new_version = binding["binding_version"].as_i64().unwrap();
    let mut invalid = body(2, new_version, second);
    invalid["links"][1]["agent_id"] = json!(Uuid::new_v4());
    report(&f, &token, invalid, S::CONFLICT).await;
    report(&f, &token, body(2, new_version, second), S::OK).await;
    report(&f, &token, body(1, new_version, second), S::CONFLICT).await;
    assert_eq!(
        read(&usage, &f.owner).await["desired_slot_id"],
        json!(second)
    );
    sqlx::query("UPDATE machine_runtime_observations SET reported_at = statement_timestamp() - interval '6 minutes' WHERE machine_id = $1").bind(machine).execute(&pool).await.unwrap();
    let stale = read(&usage, &f.owner).await;
    assert_eq!(stale["account"]["usage"]["status"], "expired");
    assert_eq!(stale["account"]["usage"]["windows"], json!([]));
    assert_eq!(stale["account"]["usage"]["balance"], Value::Null);
    // A policy change clears the execution observation immediately; a native
    // policy cannot reuse a managed observation, even from a current daemon.
    let observed = read(&usage, &f.owner).await;
    assert_eq!(observed["applied_slot_id"], json!(second));
    let save = async |expected_revision, choice: Value| {
        expect(
            call(
                &f.app,
                Method::PUT,
                &selection,
                json!({"expected_revision":expected_revision,"choice":choice}),
                Some(&f.owner),
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
    };
    save(1, json!({"mode":"native_default"})).await;
    assert!(read(&usage, &f.owner).await["applied_slot_id"].is_null());
    assert!(read(&usage, &viewer.owner).await["account"].is_null());
    let version = snapshot(&f, &token).await["binding_version"]
        .as_i64()
        .unwrap();
    report(&f, &token, body(3, version, second), S::CONFLICT).await;
    save(2, json!({"mode":"managed","provider":"codex","ordered_slot_ids":[second],"selected_slot_id":second})).await;
    assert!(read(&usage, &f.owner).await["applied_slot_id"].is_null());
    save(
        3,
        json!({"mode":"managed","provider":"codex","ordered_slot_ids":[],"selected_slot_id":null}),
    )
    .await;
    let projection = snapshot(&f, &token).await;
    let blocked = projection["bindings"][0]["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["agent_id"] == json!(agent))
        .unwrap();
    assert_eq!(blocked["runtime_account_eligible"], true);
    assert!(blocked["desired_runtime_account"].is_null());
    let mut mixed = body(3, projection["binding_version"].as_i64().unwrap(), native);
    report(&f, &token, mixed.clone(), S::CONFLICT).await;
    mixed["links"] = json!([link(other_agent, native)]);
    let local = uuid::Builder::from_custom_bytes(*Uuid::new_v4().as_bytes()).into_uuid();
    mixed["local_registrations"] = json!([{"slot_id":local,"provider":"codex"}]);
    mixed["unconfirmed_slots"] = json!([local]);
    let receipt = report(&f, &token, mixed, S::OK).await;
    assert_eq!(receipt["confirmed_slots"], json!([local]));
    assert!(read(&usage, &f.owner).await["account"].is_null());
    assert_eq!(
        read(&other, &f.owner).await["account"]["usage"]["status"],
        "available"
    );
    let mut signed_out = body(4, projection["binding_version"].as_i64().unwrap(), native);
    signed_out["links"] = json!([]);
    signed_out["accounts"][2]["native_login"] = json!("signed_out");
    signed_out["accounts"][2]["usage"] = json!({"status":"signed_out","windows":[]});
    report(&f, &token, signed_out, S::OK).await;
    let online = read(&machine_accounts, &f.owner).await;
    let native_row = |directory: Value| {
        directory["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["slot_id"] == json!(native))
            .cloned()
            .unwrap()
    };
    assert_eq!(native_row(online)["native_login"], "signed_out");
    expect(
        carrier_event(&f.app, &carrier, json!({"type":"ws_closed"})).await,
        S::NO_CONTENT,
    )
    .await;
    let offline = read(&machine_accounts, &f.owner).await;
    assert_eq!(offline["reporting"], "offline");
    assert!(
        offline["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row.get("native_login").is_none())
    );
    assert_eq!(offline["device_login_providers"], json!([]));
    assert_eq!(native_row(offline)["usage"]["status"], "unavailable");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn local_runtime_registration_and_agent_policy_outlive_usage_reports() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let scope = f.scope;
    let (machine, token) = machine(&f, "local_daemon", &[scope.workspace_id]).await;
    let (agent, _) = register_agent(&f, scope, machine).await;
    let (other, _) = register_agent(&f, scope, machine).await;
    let base = format!("{}/agents/{agent}", binding(scope, machine));
    let directory = format!(
        "{BROWSER}/organizations/{}/machines/{machine}/runtime-accounts",
        scope.organization_id
    );
    let read = async |route: &str| {
        expect(
            call(&f.app, Method::GET, route, Value::Null, Some(&f.owner)).await,
            S::OK,
        )
        .await
    };
    let save = async |revision, choice: Value, status| {
        expect(
            call(
                &f.app,
                Method::PUT,
                &format!("{base}/runtime-account"),
                json!({"expected_revision":revision,"choice":choice}),
                Some(&f.owner),
            )
            .await,
            status,
        )
        .await;
    };
    let snapshot_agent = async |id| {
        snapshot(&f, &token).await["bindings"][0]["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["agent_id"] == json!(id))
            .unwrap()
            .clone()
    };
    let first = Uuid::parse_str("ffffffff-ffff-8fff-bfff-ffffffffffff").unwrap();
    let second = Uuid::parse_str("00000000-0000-8000-8000-000000000001").unwrap();
    let added = Uuid::parse_str("00000000-0000-8000-8000-000000000002").unwrap();
    let local = |slot_id| json!({"slot_id":slot_id,"provider":"claude"});
    let registered = |sequence, version: Value, ids: Vec<Uuid>, retired: Vec<Uuid>| {
        json!({"sequence":sequence,"binding_version":version,"enabled":true,"device_login_providers":[],"accounts":[],"links":[],
            "local_registrations":ids.iter().copied().map(local).collect::<Vec<_>>(),"unconfirmed_slots":ids,"unregistered_slots":retired})
    };
    let managed = |ids: Vec<Uuid>, selected: Option<Uuid>| json!({"mode":"managed","provider":"claude","ordered_slot_ids":ids,"selected_slot_id":selected});
    let current_version = async || snapshot(&f, &token).await["binding_version"].clone();
    let receipt = report(
        &f,
        &token,
        registered(1, current_version().await, vec![first, second], vec![]),
        S::OK,
    )
    .await;
    assert_eq!(receipt["confirmed_slots"], json!([first, second]));
    let found = read(&directory).await;
    assert_eq!(found["accounts"], json!([]));
    assert_eq!(
        found["registered_slots"],
        json!([local(first), local(second)])
    );
    let usage = format!("{base}/runtime-usage");
    assert_eq!(
        read(&usage).await["policy"]["choice"]["mode"],
        "native_default"
    );
    save(0, managed(vec![first], Some(second)), S::CONFLICT).await;
    save(0, managed(vec![first, second], Some(first)), S::NO_CONTENT).await;
    save(0, managed(vec![], None), S::CONFLICT).await;
    let generation = snapshot_agent(agent).await["runtime_account_generation"].clone();
    assert_eq!(generation, 1);
    save(1, managed(vec![second, first], Some(first)), S::NO_CONTENT).await;
    assert_eq!(
        snapshot_agent(agent).await["runtime_account_generation"],
        generation
    );
    assert_eq!(snapshot_agent(other).await["runtime_account_generation"], 0);
    assert!(snapshot_agent(other).await["runtime_account_policy_revision"].is_null());
    report(
        &f,
        &token,
        registered(2, current_version().await, vec![added], vec![first]),
        S::OK,
    )
    .await;
    let found = read(&directory).await;
    assert_eq!(
        found["registered_slots"],
        json!([local(second), local(added)])
    );
    assert_eq!(
        read(&usage).await["policy"]["choice"],
        managed(vec![second, first], Some(first))
    );
    save(2, managed(vec![second, first], Some(first)), S::CONFLICT).await;
    let receipt = report(
        &f,
        &token,
        registered(3, current_version().await, vec![first], vec![]),
        S::OK,
    )
    .await;
    assert_eq!(receipt["rejected_slots"], json!([first]));
    save(2, managed(vec![], None), S::NO_CONTENT).await;
    let blocked = snapshot_agent(agent).await;
    assert_eq!(blocked["runtime_account_generation"], 2);
    assert_eq!(blocked["runtime_account_policy_revision"], 3);
    assert!(blocked["desired_runtime_account"].is_null());
    assert_eq!(
        read(&usage).await["policy"]["choice"],
        managed(vec![], None)
    );
}

#[tokio::test]
async fn runtime_quota_exhaustion_remains_distinct_from_a_percentage() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let scope = f.scope;
    let (machine, token) = machine(&f, "local_daemon", &[scope.workspace_id]).await;
    let (agent, _) = register_agent(&f, scope, machine).await;
    let version = snapshot(&f, &token).await["binding_version"].clone();
    let effective = async |harness| {
        expect(transport(&f.app, Method::PUT, &format!("{M}/runtime-state"), json!({"harnesses":[],"agents":[{"workspace_id":scope.workspace_id,"agent_id":agent,"effective":{"harness":harness},"config_source":"auto_detected"}]}), Some(&token)).await, S::NO_CONTENT).await;
    };
    effective("qwen-code").await;
    let slot = Uuid::new_v4();
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let mut body = json!({"sequence":1,"binding_version":version,"device_login_providers":[],"enabled":true,
        "accounts":[{"slot_id":slot,"provider":"qwen_code","selectable":false,"observed_at":now,"usage":{
            "status":"available","windows":[{"bucket":"qwen_plan","used_percent":null,
                "duration_minutes":10080,"resets_at":now+3600}]
        }}],"links":[{"workspace_id":scope.workspace_id,"agent_id":agent,"slot_id":slot}]});
    let mut invalid = body.clone();
    invalid["accounts"][0]["provider"] = json!("codex");
    report(&f, &token, invalid, S::BAD_REQUEST).await;
    report(&f, &token, body.clone(), S::OK).await;
    let route = format!("{}/agents/{agent}/runtime-usage", binding(scope, machine));
    let read = async || {
        expect(
            call(&f.app, Method::GET, &route, Value::Null, Some(&f.owner)).await,
            S::OK,
        )
        .await
    };
    let usage = &read().await["account"]["usage"];
    assert_eq!(usage["status"], "available");
    assert_eq!(usage["windows"][0]["bucket"], "qwen_plan");
    assert_eq!(usage["windows"][0]["used_percent"], Value::Null);
    effective("codex").await;
    assert_eq!(read().await["account"], Value::Null);
    body["sequence"] = json!(2);
    report(&f, &token, body.clone(), S::OK).await;
    assert_eq!(read().await["account"], Value::Null);
    effective("qwen-code").await;
    assert_eq!(read().await["account"], Value::Null);
    body["sequence"] = json!(3);
    body["accounts"][0]["usage"]["windows"][0]["resets_at"] = json!(now - 1);
    report(&f, &token, body, S::OK).await;
    let usage = &read().await["account"]["usage"];
    assert_eq!(usage["status"], "expired");
    assert_eq!(usage["windows"], json!([]));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn runtime_device_challenge_requires_initiating_session_and_single_live_lease() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (machine, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let version = snapshot(&f, &token).await["binding_version"]
        .as_i64()
        .unwrap();
    report(&f, &token, json!({"sequence":1,"binding_version":version,"device_login_providers":["codex"],"enabled":true,"accounts":[],"links":[]}), S::OK).await;
    let id = operation_id();
    let route = format!("{}/runtime-logins/{id}", binding(f.scope, machine));
    let start = || {
        call(
            &f.app,
            Method::POST,
            &route,
            json!({"provider":"codex"}),
            Some(&f.owner),
        )
    };
    let response = start().await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(expect(response, S::OK).await["status"], "pending");
    assert_eq!(expect(start().await, S::OK).await["status"], "pending");
    let competing = format!(
        "{}/runtime-logins/{}",
        binding(f.scope, machine),
        operation_id()
    );
    expect(
        call(
            &f.app,
            Method::POST,
            &competing,
            json!({"provider":"codex"}),
            Some(&f.owner),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    let claim_route = format!("{M}/runtime-logins/claim");
    let claim = || {
        transport(
            &f.app,
            Method::POST,
            &claim_route,
            Value::Null,
            Some(&token),
        )
    };
    let (a, b) = tokio::join!(claim(), claim());
    let values = [expect(a, S::OK).await, expect(b, S::OK).await];
    assert_eq!(values.iter().filter(|v| !v.is_null()).count(), 1);
    let lease = values.iter().find(|v| !v.is_null()).unwrap();
    assert_eq!(lease["operation_id"], json!(id));
    let update_route = format!("{M}/runtime-logins/{id}");
    let update = |request| transport(&f.app, Method::PUT, &update_route, request, Some(&token));
    expect(update(json!({"action":"challenge","claim_id":lease["claim_id"],"challenge":{"page":"codex","user_code":"EXAMP-LE07","private_code":"must reject"}})).await, S::BAD_REQUEST).await;
    expect(update(json!({"action":"challenge","claim_id":lease["claim_id"],"challenge":{"page":"codex","user_code":"EXAMP-LE07"}})).await, S::NO_CONTENT).await;
    let (other_session, _) = login(&f.app, "owner@example.test", PASSWORD).await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &route,
            Value::Null,
            Some(&other_session),
        )
        .await,
        S::NOT_FOUND,
    )
    .await;
    assert_eq!(
        expect(
            call(&f.app, Method::PUT, &route, Value::Null, Some(&f.owner)).await,
            S::OK
        )
        .await["challenge"]["user_code"],
        "EXAMP-LE07"
    );
    sqlx::query("UPDATE runtime_device_logins SET claim_until = statement_timestamp() - interval '1 second' WHERE id = $1").bind(id).execute(&pool).await.unwrap();
    expect(
        update(json!({"action":"prepared","claim_id":lease["claim_id"]})).await,
        S::CONFLICT,
    )
    .await;
    let expired = expect(start().await, S::OK).await;
    assert_eq!(expired["status"], "expired");
    assert_eq!(expired["challenge"], Value::Null);
    assert_eq!(expect(claim().await, S::OK).await, Value::Null);
    expect(
        call(
            &f.app,
            Method::POST,
            &competing,
            json!({"provider":"codex"}),
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    let cancelled = expect(
        call(
            &f.app,
            Method::DELETE,
            &competing,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(cancelled["status"], "cancelled");
    assert_eq!(expect(claim().await, S::OK).await, Value::Null);

    let id = operation_id();
    let route = format!("{}/runtime-logins/{id}", binding(f.scope, machine));
    let start = || {
        call(
            &f.app,
            Method::POST,
            &route,
            json!({"provider":"codex"}),
            Some(&f.owner),
        )
    };
    assert_eq!(expect(start().await, S::OK).await["status"], "pending");
    let claim_id = expect(claim().await, S::OK).await["claim_id"].clone();
    let update_route = format!("{M}/runtime-logins/{id}");
    let update = |request| transport(&f.app, Method::PUT, &update_route, request, Some(&token));
    expect(
        update(
            json!({"action":"challenge","claim_id":claim_id,"challenge":{"page":"codex","user_code":"LATEST-8"}}),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    for _ in 0..2 {
        expect(
            update(json!({"action":"prepared","claim_id":claim_id})).await,
            S::NO_CONTENT,
        )
        .await;
    }
    expect(
        update(json!({"action":"prepared","claim_id":Uuid::new_v4()})).await,
        S::CONFLICT,
    )
    .await;
    let prepared = expect(start().await, S::OK).await;
    assert_eq!(prepared["status"], "publishing");
    assert_eq!(prepared["challenge"], Value::Null);
    let version = snapshot(&f, &token).await["binding_version"]
        .as_i64()
        .unwrap();
    report(&f, &token, json!({"sequence":2,"binding_version":version,"device_login_providers":["codex"],"enabled":true,"accounts":[account(id)],"links":[]}), S::OK).await;
    let terminal = expect(start().await, S::OK).await;
    assert_eq!(terminal["status"], "succeeded");
    assert_eq!(terminal["challenge"], Value::Null);
    assert_eq!(expect(claim().await, S::OK).await, Value::Null);

    let id = operation_id();
    let route = format!("{}/runtime-logins/{id}", binding(f.scope, machine));
    assert_eq!(
        expect(
            call(
                &f.app,
                Method::POST,
                &route,
                json!({"provider":"codex"}),
                Some(&f.owner)
            )
            .await,
            S::OK
        )
        .await["status"],
        "pending"
    );
    let claim_id = expect(claim().await, S::OK).await["claim_id"].clone();
    let update_route = format!("{M}/runtime-logins/{id}");
    let update = |request| transport(&f.app, Method::PUT, &update_route, request, Some(&token));
    expect(
        update(
            json!({"action":"challenge","claim_id":claim_id,"challenge":{"page":"codex","user_code":"OPTOUT-9"}}),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let version = snapshot(&f, &token).await["binding_version"]
        .as_i64()
        .unwrap();
    report(&f, &token, json!({"sequence":3,"binding_version":version,"device_login_providers":[],"enabled":false,"accounts":[],"links":[]}), S::OK).await;
    expect(
        update(json!({"action":"prepared","claim_id":claim_id})).await,
        S::CONFLICT,
    )
    .await;
    let revoked = expect(
        call(&f.app, Method::PUT, &route, Value::Null, Some(&f.owner)).await,
        S::OK,
    )
    .await;
    assert_eq!(revoked["status"], "cancelled");
    assert_eq!(revoked["challenge"], Value::Null);
    let stored: Option<String> =
        sqlx::query_scalar("SELECT user_code FROM runtime_device_logins WHERE id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(stored.is_none());
}

#[tokio::test]
async fn detaching_or_revoking_a_machine_scrubs_its_active_device_challenge() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let scope = f.scope;
    for detach in [true, false] {
        let (machine_id, token) = machine(&f, "local_daemon", &[scope.workspace_id]).await;
        let binding_version = snapshot(&f, &token).await["binding_version"].clone();
        report(&f, &token, json!({"sequence":1,"binding_version":binding_version,"device_login_providers":["codex"],"enabled":true,"accounts":[],"links":[]}), S::OK).await;
        let id = operation_id();
        let binding_route = binding(scope, machine_id);
        let login_route = format!("{binding_route}/runtime-logins/{id}");
        expect(
            call(
                &f.app,
                Method::POST,
                &login_route,
                json!({"provider":"codex"}),
                Some(&f.owner),
            )
            .await,
            S::OK,
        )
        .await;
        let claim_id = expect(
            transport(
                &f.app,
                Method::POST,
                &format!("{M}/runtime-logins/claim"),
                Value::Null,
                Some(&token),
            )
            .await,
            S::OK,
        )
        .await["claim_id"]
            .clone();
        let update_route = format!("{M}/runtime-logins/{id}");
        expect(transport(&f.app, Method::PUT, &update_route, json!({"action":"challenge","claim_id":claim_id,"challenge":{"page":"codex","user_code":"REVOKE-5"}}), Some(&token)).await, S::NO_CONTENT).await;
        let revoked = if detach {
            binding_route
        } else {
            format!(
                "{BROWSER}/organizations/{}/machines/{machine_id}/credential",
                scope.organization_id
            )
        };
        expect(
            call(
                &f.app,
                Method::DELETE,
                &revoked,
                Value::Null,
                Some(&f.owner),
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
        let (status, code): (String, Option<String>) =
            sqlx::query_as("SELECT status, user_code FROM runtime_device_logins WHERE id = $1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(status, "cancelled");
        assert!(code.is_none());
        expect(
            transport(
                &f.app,
                Method::PUT,
                &update_route,
                json!({"action":"prepared","claim_id":claim_id}),
                Some(&token),
            )
            .await,
            if detach { S::CONFLICT } else { S::UNAUTHORIZED },
        )
        .await;
    }
}

#[tokio::test]
async fn revoking_and_reissuing_an_agent_does_not_relink_its_previous_account_sample() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let scope = f.scope;
    let (machine, token) = machine(&f, "local_daemon", &[scope.workspace_id]).await;
    let (revoked, _) = register_agent(&f, scope, machine).await;
    let (healthy, _) = register_agent(&f, scope, machine).await;
    let slot = Uuid::new_v4();
    let path = binding(scope, machine);
    let credential = format!("{path}/agents/{revoked}/credential");
    let current_binding = async || snapshot(&f, &token).await["binding_version"].clone();
    let usage = async |agent| {
        expect(
            call(
                &f.app,
                Method::GET,
                &format!("{path}/agents/{agent}/runtime-usage"),
                Value::Null,
                Some(&f.owner),
            )
            .await,
            S::OK,
        )
        .await
    };
    let body = |sequence, version, used| {
        json!({
            "sequence":sequence,"binding_version":version,"device_login_providers":[],"enabled":true,
            "accounts":[{"slot_id":slot,"provider":"antigravity","selectable":false,"observed_at":OffsetDateTime::now_utc().unix_timestamp(),
                        "usage":{"status":"available","windows":[{"bucket":"gemini","duration_minutes":300,"used_percent":used}]}}],
            "links":[{"workspace_id":scope.workspace_id,"agent_id":revoked,"slot_id":slot}, {"workspace_id":scope.workspace_id,"agent_id":healthy,"slot_id":slot}]
        })
    };
    let original = current_binding().await;
    report(&f, &token, body(1, original.clone(), 10), S::OK).await;
    assert_eq!(
        usage(revoked).await["account"]["usage"]["windows"][0]["used_percent"],
        10.0
    );
    expect(
        call(
            &f.app,
            Method::DELETE,
            &credential,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(usage(revoked).await["account"], Value::Null);
    report(&f, &token, body(2, original, 20), S::CONFLICT).await;
    let while_revoked = current_binding().await;
    // A current-version retry containing the retired Agent is harmless to the
    // verified healthy link; a link to an unrelated Agent is still invalid.
    let mut wrong = body(2, while_revoked.clone(), 20);
    wrong["links"][0]["agent_id"] = json!(Uuid::new_v4());
    report(&f, &token, wrong, S::CONFLICT).await;
    report(&f, &token, body(2, while_revoked.clone(), 28), S::OK).await;
    assert_eq!(
        usage(healthy).await["account"]["usage"]["windows"][0]["used_percent"],
        28.0
    );
    assert_eq!(usage(revoked).await["account"], Value::Null);
    expect(
        call(
            &f.app,
            Method::POST,
            &credential,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    report(&f, &token, body(3, while_revoked, 33), S::CONFLICT).await;
    assert_eq!(usage(revoked).await["account"], Value::Null);
    assert_eq!(
        usage(healthy).await["account"]["usage"]["windows"][0]["used_percent"],
        28.0
    );
    report(&f, &token, body(3, current_binding().await, 44), S::OK).await;
    assert_eq!(
        usage(revoked).await["account"]["usage"]["windows"][0]["used_percent"],
        44.0
    );
}

#[tokio::test]
async fn pending_native_finish_cannot_resurrect_a_login_across_the_deadline() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, jobs) = fleet_fixture_with_jobs(url, &pool, common::refused_http_url()).await;
    let (machine, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let version = snapshot(&f, &token).await["binding_version"].clone();
    report(&f, &token, json!({"sequence":1,"binding_version":version,"device_login_providers":["codex"],"enabled":true,"accounts":[],"links":[]}), S::OK).await;
    let id = operation_id();
    let route = format!("{}/runtime-logins/{id}", binding(f.scope, machine));
    expect(
        call(
            &f.app,
            Method::POST,
            &route,
            json!({"provider":"codex"}),
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    let claim = expect(
        transport(
            &f.app,
            Method::POST,
            &format!("{M}/runtime-logins/claim"),
            Value::Null,
            Some(&token),
        )
        .await,
        S::OK,
    )
    .await["claim_id"]
        .clone();
    let update_route = format!("{M}/runtime-logins/{id}");
    let update = |body| transport(&f.app, Method::PUT, &update_route, body, Some(&token));
    expect(
        update(
            json!({"action":"challenge","claim_id":claim,"challenge":{"page":"codex","user_code":"EXAMP-LE07"}}),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;

    let mut lock = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM runtime_device_logins WHERE id = $1 FOR UPDATE")
        .bind(id)
        .execute(&mut *lock)
        .await
        .unwrap();
    let finishing = update(json!({"action":"prepared","claim_id":claim}));
    let expire_while_waiting = async {
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let blocked: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock' AND query LIKE '%FROM runtime_device_logins%' AND query LIKE '%FOR UPDATE%')")
                    .fetch_one(&pool).await.unwrap();
                if blocked { break; }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }).await.expect("daemon finish waits for the operation lock");
        sqlx::query("UPDATE runtime_device_logins SET claim_until = clock_timestamp() - interval '1 second' WHERE id = $1")
            .bind(id).execute(&mut *lock).await.unwrap();
        lock.commit().await.unwrap();
        jobs.run_due_jobs(None).await.unwrap();
    };
    let (result, ()) = tokio::join!(finishing, expire_while_waiting);
    expect(result, S::CONFLICT).await;
    let current = expect(
        call(&f.app, Method::PUT, &route, Value::Null, Some(&f.owner)).await,
        S::OK,
    )
    .await;
    assert_eq!(current["status"], "expired");
    assert_eq!(current["challenge"], Value::Null);
    let version = snapshot(&f, &token).await["binding_version"].clone();
    let receipt = report(&f, &token, json!({"sequence":2,"binding_version":version,"device_login_providers":["codex"],"enabled":true,"accounts":[account(id)],"links":[],"unconfirmed_slots":[id]}), S::OK).await;
    assert_eq!(receipt, json!({"confirmed_slots":[],"rejected_slots":[id]}));
    let activated: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM machine_runtime_slots WHERE slot_id = $1)",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!activated);
}

#[tokio::test]
async fn web_confirmation_does_not_overbook_machine_registry_with_local_registration() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (machine, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let version = snapshot(&f, &token).await["binding_version"].clone();
    let body = |sequence| json!({"sequence":sequence,"binding_version":version,"device_login_providers":["codex"],"enabled":true,"accounts":[],"links":[]});
    report(&f, &token, body(1), S::OK).await;
    let existing: Vec<_> = (0..31).map(|_| Uuid::new_v4()).collect();
    sqlx::query("INSERT INTO machine_runtime_slots (organization_id,machine_id,slot_id,provider) SELECT $1,$2,unnest($3::uuid[]),'codex'")
        .bind(f.scope.organization_id).bind(machine).bind(&existing).execute(&pool).await.unwrap();
    let web = operation_id();
    let path = format!("{}/runtime-logins/{web}", binding(f.scope, machine));
    let status = async |method, body| {
        expect(
            call(&f.app, method, &path, body, Some(&f.owner)).await,
            S::OK,
        )
        .await["status"]
            .clone()
    };
    assert_eq!(
        status(Method::POST, json!({"provider":"codex"})).await,
        "pending"
    );
    let claim = expect(
        transport(
            &f.app,
            Method::POST,
            &format!("{M}/runtime-logins/claim"),
            Value::Null,
            Some(&token),
        )
        .await,
        S::OK,
    )
    .await;
    let update_route = format!("{M}/runtime-logins/{web}");
    let update = |body| transport(&f.app, Method::PUT, &update_route, body, Some(&token));
    expect(update(json!({"action":"challenge","claim_id":claim["claim_id"],"challenge":{"page":"codex","user_code":"LIMIT-32"}})).await, S::NO_CONTENT).await;
    expect(
        transport(
            &f.app,
            Method::PUT,
            &format!("{M}/runtime-logins/{web}"),
            json!({"action":"prepared","claim_id":claim["claim_id"]}),
            Some(&token),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let local = uuid::Builder::from_custom_bytes(*Uuid::new_v4().as_bytes()).into_uuid();
    let mut mixed = body(2);
    mixed["binding_version"] = snapshot(&f, &token).await["binding_version"].clone();
    mixed["accounts"] = json!([account(web)]);
    mixed["unconfirmed_slots"] = json!([local, web]);
    mixed["local_registrations"] = json!([{"slot_id":local,"provider":"codex"}]);
    let receipt = report(&f, &token, mixed, S::OK).await;
    assert_eq!(receipt["confirmed_slots"], json!([local]));
    assert_eq!(receipt["rejected_slots"], json!([web]));
    assert_eq!(status(Method::PUT, Value::Null).await, "failed");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM machine_runtime_slots WHERE machine_id = $1 AND unregistered_at IS NULL")
        .bind(machine).fetch_one(&pool).await.unwrap();
    assert_eq!(count, 32);
}
