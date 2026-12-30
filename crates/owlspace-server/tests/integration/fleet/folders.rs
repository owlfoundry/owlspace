use super::*;

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one fixture exercises every batch outcome and privacy boundary"
)]
async fn offline_folder_settings_are_owner_private_and_atomic() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (device, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let path = binding(f.scope, device);
    let create = async |name| {
        id(
            &expect(
                call(
                    &f.app,
                    Method::POST,
                    &format!("{path}/agents"),
                    json!({"agent_id":Uuid::new_v4(),"name":name,"permissions":[]}),
                    Some(&f.owner),
                )
                .await,
                S::CREATED,
            )
            .await,
            "agent_id",
        )
    };
    let (first, second, single) = (
        create("Codex one").await,
        create("Codex two").await,
        create("PTY").await,
    );
    for (agent, harness, channel) in [
        (first, "codex", "app-server"),
        (second, "codex", "app-server"),
        (single, "claude-code", "interactive-pty"),
    ] {
        sqlx::query("UPDATE agents SET desired_runtime_config=$2 WHERE id=$1")
            .bind(agent)
            .bind(json!({"harness":harness,"channel":channel}))
            .execute(&pool)
            .await
            .unwrap();
    }
    let endpoint = format!("{path}/agent-folders");
    let report_endpoint = format!("{M}/folders/v2");
    let get = || async {
        expect(
            call(&f.app, Method::GET, &endpoint, Value::Null, Some(&f.owner)).await,
            S::OK,
        )
        .await
    };
    let report = async |directories: Value, suggestions: Value| {
        expect(
            transport(
                &f.app,
                Method::PUT,
                &report_endpoint,
                json!({"directories":directories,"suggestions":suggestions}),
                Some(&token),
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
    };
    let (win, unix) = (r"C:\Secret\é", "/private/秘密/repo");
    let directories = json!([{"name":"repo","path":win},{"name":"repo","path":unix}]);
    let suggestions = json!([{"harness":"codex","roots":[1,0]}]);
    report(directories.clone(), suggestions.clone()).await;
    assert_eq!(
        get().await["inventory"],
        json!({"directories":directories,"suggestions":suggestions})
    );
    let before = snapshot(&f, &token).await;
    let put = async |folders: Value, targets: Value, status| {
        expect(
            call(
                &f.app,
                Method::PUT,
                &endpoint,
                json!({"folders":folders,"targets":targets}),
                Some(&f.owner),
            )
            .await,
            status,
        )
        .await
    };
    let target = |agent, revision| json!({"agent_id":agent,"expected_folders_revision":revision});
    let row = |value: Value, agent: Uuid| {
        value["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["agent_id"] == json!(agent))
            .unwrap()
            .clone()
    };
    let status = |value: &Value, agent: Uuid| {
        value["targets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["agent_id"] == json!(agent))
            .unwrap()["status"]
            .clone()
    };
    let full = json!([win, unix]);
    let batch = |revision| json!([target(first, revision), target(second, revision)]);
    for (folders, targets, failed, reason) in [
        (
            full.clone(),
            json!([target(first, 0), target(second, 17)]),
            second,
            "conflict",
        ),
        (
            full.clone(),
            json!([target(first, 0), target(single, 0)]),
            single,
            "incompatible",
        ),
        (json!([r"c:\Secret\é"]), batch(0), second, "stale"),
    ] {
        let result = put(folders, targets, S::CONFLICT).await;
        assert_eq!(result["applied"], false);
        assert_eq!(status(&result, failed), reason);
        let view = get().await;
        assert_eq!(row(view.clone(), first)["folders_revision"], 0);
        assert_eq!(row(view, second)["workspace_folders"], json!([]));
    }
    let committed = put(full.clone(), batch(0), S::OK).await;
    assert_eq!(committed["applied"], true);
    for agent in [first, second] {
        assert_eq!(status(&committed, agent), "changed");
    }
    let unchanged = put(full.clone(), batch(1), S::OK).await;
    for agent in [first, second] {
        assert_eq!(status(&unchanged, agent), "unchanged");
    }
    assert_eq!(snapshot(&f, &token).await, before);
    let view = get().await;
    assert_eq!(row(view, first)["workspace_folders"], full);
    report(json!([directories[0]]), json!([])).await;
    let view = get().await;
    assert_eq!(row(view, first)["stale_folders"], json!([unix]));
    let stale_batch = put(full.clone(), batch(1), S::CONFLICT).await;
    assert_eq!(status(&stale_batch, first), "stale");
    assert_eq!(
        status(&put(full, json!([target(first, 1)]), S::OK).await, first),
        "unchanged"
    );
    assert_eq!(
        status(&put(json!([]), batch(1), S::OK).await, second),
        "changed"
    );
    let mut unauthorized = Request::builder().method(Method::PUT).uri(&endpoint);
    unauthorized = unauthorized.header(header::CONTENT_TYPE, "application/json");
    assert!(
        !f.app
            .clone()
            .oneshot(
                unauthorized
                    .body(Body::from(r#"{"folders":[],"targets":[]}"#))
                    .unwrap()
            )
            .await
            .unwrap()
            .status()
            .is_success()
    );
    for route in [path.clone(), format!("{path}/agents/{first}")] {
        let body = expect(
            call(&f.app, Method::GET, &route, Value::Null, Some(&f.owner)).await,
            S::OK,
        )
        .await
        .to_string();
        assert!(
            !body.contains("workspace_folders")
                && !body.contains("folders_revision")
                && !body.contains(unix)
        );
    }
}
