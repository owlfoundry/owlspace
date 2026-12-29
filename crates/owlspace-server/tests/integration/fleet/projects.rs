use super::*;

#[tokio::test]
async fn machine_project_create_publishes_the_committed_binding_wake_without_webhooks() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (machine, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let (_, agent_token) = register_agent(&f, f.scope, machine).await;
    let before = snapshot(&f, &token).await["binding_version"]
        .as_i64()
        .unwrap();
    let created = transport(
        &f.app,
        Method::POST,
        &format!(
            "{M}/organizations/{}/workspaces/{}/projects",
            f.scope.organization_id, f.scope.workspace_id
        ),
        json!({"name": "Name only"}),
        Some(&agent_token),
    )
    .await;
    assert!(created.headers().contains_key(NEXT_WAKE_AT_HEADER));
    let project = expect(created, S::CREATED).await;
    let current = snapshot(&f, &token).await;
    assert_eq!(current["binding_version"], before + 1);
    assert_eq!(
        current["bindings"][0]["projects"][0]["project_id"],
        project["project_id"]
    );
}

#[tokio::test]
async fn browser_project_writes_accept_the_full_root_count() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (source, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &binding(f.scope, source),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let long_prefix = "p".repeat(1100);
    let directories: Vec<_> = (0..2048)
        .map(|id| {
            json!({
                "name": format!("folder-{id:04}"),
                "path": format!("/{long_prefix}/folder-{id:04}")
            })
        })
        .collect();
    expect(
        transport(
            &f.app,
            Method::PUT,
            &format!("{M}/project-directories"),
            json!({"directories": directories}),
            Some(&token),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let endpoint = format!("{}/projects", ws(f.scope));
    let call_browser = |method, path: String, body| {
        let app = f.app.clone();
        let owner = &f.owner;
        async move { call(&app, method, &path, body, Some(owner)).await }
    };
    let body = json!({"name": "Full catalog", "machine_id": source, "roots": directories.iter()
        .enumerate().map(|(index, item)| json!({"path": item["path"], "primary": index == 0})).collect::<Vec<_>>()});
    assert!(body.to_string().len() > 64 * 1024);
    let created = call_browser(Method::POST, endpoint.clone(), body).await;
    assert_eq!(created.status(), S::CREATED);
    let bytes = axum::body::to_bytes(created.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    let created: Value = serde_json::from_slice(&bytes).unwrap();
    let project = id(&created, "project_id");
    let roots = created["roots"].as_array().unwrap();
    assert_eq!(roots.len(), directories.len());
    assert_fenced_project_pages(&f, &token, source, project, roots, &directories).await;
    let update = json!({"name": "Renamed catalog", "expected_revision": created["revision"], "roots": roots.iter()
        .enumerate().map(|(index, root)| json!({"root_id": root["root_id"], "primary": index == 0})).collect::<Vec<_>>()});
    let updated = call_browser(Method::PUT, format!("{endpoint}/{project}"), update).await;
    assert_eq!(updated.status(), S::OK);
    let clear = json!({"roots": roots.iter().map(|root| json!({"root_id": root["root_id"], "path": null})).collect::<Vec<_>>()});
    expect(
        call_browser(
            Method::PUT,
            format!("{endpoint}/{project}/machines/{source}"),
            clear,
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one project lifecycle reuses the same Roots, mappings and authority"
)]
async fn multi_root_projects_commit_atomically_and_keep_machine_paths_private() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (source, source_token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let (other, other_token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    for machine in [source, other] {
        expect(
            call(
                &f.app,
                Method::PUT,
                &binding(f.scope, machine),
                Value::Null,
                Some(&f.owner),
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
    }
    let inventory = format!("{M}/project-directories");
    let report = |name: &str, path: &str| json!({"name": name, "path": path});
    let frontend = r"P:\fixture\frontend\src";
    let backend = r"P:\fixture\backend\src";
    let docs = r"P:\fixture\docs";
    let publish = |token: &str, directories| {
        let app = f.app.clone();
        let inventory = inventory.clone();
        let token = token.to_owned();
        async move {
            expect(
                transport(
                    &app,
                    Method::PUT,
                    &inventory,
                    json!({"directories": directories}),
                    Some(&token),
                )
                .await,
                S::NO_CONTENT,
            )
            .await;
        }
    };
    publish(
        &source_token,
        vec![
            report("src", frontend),
            report("src", backend),
            report("docs", docs),
        ],
    )
    .await;
    publish(
        &other_token,
        vec![
            report("src", "/other/src"),
            report("src", "/alternative/src"),
        ],
    )
    .await;
    let endpoint = format!("{}/projects", ws(f.scope));
    let write = |method, path: String, data| {
        let f = &f;
        async move { call(&f.app, method, &path, data, Some(&f.owner)).await }
    };
    let create = |second| {
        json!({"name":"Suite","machine_id":source,"roots":[
            {"primary":true,"path":frontend,"logical_name":"Frontend"},
            {"primary":false,"path":second,"logical_name":"Backend"},
            {"primary":false,"path":docs}
        ]})
    };
    let before = snapshot(&f, &source_token).await["binding_version"].clone();
    expect(
        write(Method::POST, endpoint.clone(), create("/unreported")).await,
        S::BAD_REQUEST,
    )
    .await;
    let no_partial = expect(
        write(Method::GET, endpoint.clone(), Value::Null).await,
        S::OK,
    )
    .await;
    assert_eq!(no_partial["projects"], json!([]));
    assert_eq!(snapshot(&f, &source_token).await["binding_version"], before);
    let created = expect(
        write(Method::POST, endpoint.clone(), create(backend)).await,
        S::CREATED,
    )
    .await;
    let project = id(&created, "project_id");
    let front = id(&created["roots"][0], "root_id");
    let back = id(&created["roots"][1], "root_id");
    let documentation = id(&created["roots"][2], "root_id");
    assert_eq!(created["primary_root_id"], json!(front));
    assert_eq!(created["roots"][0]["match_name"], "src");
    assert_eq!(created["roots"][1]["match_name"], "src");
    for (token, expected) in [
        (&source_token, vec![frontend, backend, docs]),
        (&other_token, Vec::new()),
    ] {
        let bindings = snapshot(&f, token).await;
        let bound = &bindings["bindings"][0]["projects"][0];
        assert_eq!(bound["primary_root_id"], json!(front));
        assert_eq!(bound["project_id"], json!(project));
        assert_eq!(bound["roots"], created["roots"]);
        let paths = bound["mappings"].as_object().unwrap();
        assert_eq!(paths.len(), expected.len());
        for path in expected {
            assert!(paths.values().any(|value| value == path));
        }
    }
    let machine_view = |machine| format!("{}/project-directories", binding(f.scope, machine));
    let state = |view: &Value, index: usize| {
        view["projects"][0]["roots"][index]["resolution"]["status"].clone()
    };
    let mut second = expect(
        write(Method::GET, machine_view(other), Value::Null).await,
        S::OK,
    )
    .await;
    assert_eq!(state(&second, 0), "ambiguous");
    assert_eq!(state(&second, 1), "ambiguous");
    assert_eq!(state(&second, 2), "missing");
    let mapping = format!("{endpoint}/{project}/machines/{other}");
    expect(write(Method::PUT, mapping.clone(), json!({"roots":[{"root_id":front,"path":"/other/src"},{"root_id":back,"path":"/alternative/src"}]})).await, S::NO_CONTENT).await;
    expect(write(Method::PUT, mapping, json!({"roots":[{"root_id":front,"path":"/alternative/src"},{"root_id":back,"path":"/other/src"}]})).await, S::NO_CONTENT).await;
    publish(&other_token, vec![report("src", "/other/src")]).await;
    second = expect(
        write(Method::GET, machine_view(other), Value::Null).await,
        S::OK,
    )
    .await;
    assert_eq!(state(&second, 0), "stale");
    assert_eq!(state(&second, 1), "mapped");
    let project_endpoint = format!("{endpoint}/{project}");
    let put = |name| {
        json!({"name":name,"expected_revision":created["revision"],"roots":[
            {"root_id":front,"primary":false},{"root_id":back,"primary":true}
        ]})
    };
    let edits = tokio::join!(
        write(Method::PUT, project_endpoint.clone(), put("Suite Two")),
        write(Method::PUT, project_endpoint, put("Suite Three")),
    );
    let (success, conflict) = if edits.0.status() == S::OK {
        edits
    } else {
        (edits.1, edits.0)
    };
    let updated = expect(success, S::OK).await;
    expect(conflict, S::CONFLICT).await;
    assert_eq!(updated["primary_root_id"], json!(back));
    assert_eq!(updated["revision"], 2);
    let list = write(Method::GET, endpoint.clone(), Value::Null).await;
    assert!(list.headers().contains_key("x-owlspace-replay-cursor"));
    assert_eq!(expect(list, S::OK).await["projects"], json!([updated]));
    let view = expect(
        write(Method::GET, machine_view(source), Value::Null).await,
        S::OK,
    )
    .await;
    assert!(
        view["mappings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["root_id"] != json!(documentation))
    );
    assert!(
        view["directories"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["path"] == docs)
    );
    for input in [
        json!({"name":"Name only"}),
        json!({"name":"From one folder","machine_id":source,"roots":[{"path":frontend,"primary":true}]}),
    ] {
        let before_source = snapshot(&f, &source_token).await["binding_version"]
            .as_i64()
            .unwrap();
        let before_other = snapshot(&f, &other_token).await["binding_version"]
            .as_i64()
            .unwrap();
        let single = expect(
            write(Method::POST, endpoint.clone(), input).await,
            S::CREATED,
        )
        .await;
        for (token, version) in [(&source_token, before_source), (&other_token, before_other)] {
            let after = snapshot(&f, token).await;
            assert_eq!(after["binding_version"], version + 1);
            let projects = after["bindings"][0]["projects"].as_array().unwrap();
            assert!(
                projects
                    .iter()
                    .any(|bound| bound["project_id"] == json!(project))
            );
            let bound = projects
                .iter()
                .find(|bound| bound["project_id"] == single["project_id"])
                .unwrap();
            assert_eq!(bound["roots"], single["roots"]);
            assert_eq!(bound["primary_root_id"], single["primary_root_id"]);
        }
    }
    let journal: Vec<Value> = sqlx::query_scalar("SELECT payload FROM workspace_events WHERE resource_kind='project' AND resource_id=$1 UNION ALL SELECT details FROM audit_events WHERE target_id=$1 AND details IS NOT NULL")
        .bind(project).fetch_all(&pool).await.unwrap();
    assert_ne!(journal.as_slice(), &[] as &[Value]);
    for entry in journal {
        let payload = entry.to_string();
        for secret in ["fixture", "/other/src", "/alternative/src"] {
            assert!(!payload.contains(secret));
        }
    }
}

async fn assert_fenced_project_pages(
    f: &Fixture,
    token: &str,
    id: Uuid,
    project: Uuid,
    roots: &[Value],
    directories: &[Value],
) {
    use axum::{
        extract::{Request, State},
        middleware::{self, Next},
    };
    use owlspace_client::{MachineCredential, OwlSpaceClient};
    use owlspace_types::fleet::MachineBindingPageQuery;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let reads = Arc::new(AtomicUsize::new(0));
    let mut scope = f.auth.begin_read().await.unwrap();
    let version_before: i64 =
        sqlx::query_scalar("SELECT binding_version FROM machines WHERE id=$1")
            .bind(id)
            .fetch_one(&mut *scope)
            .await
            .unwrap();
    scope.commit().await.unwrap();
    let app = f.app.clone().layer(middleware::from_fn_with_state(
        (f.auth.clone(), reads.clone()),
        move |State((auth, reads)): State<(AuthService, Arc<AtomicUsize>)>,
              request: Request,
              next: Next| async move {
            let page = request.uri().path() == "/api/machine/bindings/pages";
            let response = next.run(request).await;
            if page && reads.fetch_add(1, Ordering::SeqCst) == 0 {
                let mut tx = auth.begin().await.unwrap();
                sqlx::query("UPDATE machines SET binding_version=binding_version+1 WHERE id=$1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .unwrap();
                tx.commit().await.unwrap();
            }
            response
        },
    ));
    let (url, _server) = crate::cli_e2e::serve(app).await;
    let client = OwlSpaceClient::new(&url)
        .unwrap()
        .machine(MachineCredential::new(token).unwrap());
    let result = client.get_bindings().await.unwrap();
    assert_eq!(result.binding_version, version_before + 1);
    assert!(reads.load(Ordering::SeqCst) > 2);
    let binding = result
        .bindings
        .into_iter()
        .find(|row| row.workspace_id == f.scope.workspace_id)
        .unwrap();
    let project = binding
        .projects
        .into_iter()
        .find(|row| row.project_id == project)
        .unwrap();
    assert_eq!(project.roots.len(), roots.len());
    for ((root, expected), directory) in project.roots.iter().zip(roots).zip(directories) {
        assert_eq!(root.root_id.to_string(), expected["root_id"]);
        assert_eq!(project.mappings[&root.root_id], directory["path"]);
    }
    let stale = client
        .get_binding_page(&MachineBindingPageQuery {
            binding_version: version_before,
            cursor: None,
        })
        .await;
    assert!(matches!(
        stale,
        Err(owlspace_client::ClientError::Conflict(_))
    ));
}

#[tokio::test]
async fn directory_v2_keeps_group_order_after_directory_sort_and_v1_replaces_groups() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (machine, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let report = json!({"directories":[{"name":"Zeta","path":"/work/z"},{"name":"Alpha","path":"/work/a"},{"name":"Middle","path":"/work/m"}],
        "suggestions":[{"harness":"a13n-harness-ui","name":"Fixture","roots":[0,2,1]}]});
    let catalog = format!("{}/project-directories", binding(f.scope, machine));
    let get = || async {
        expect(
            call(&f.app, Method::GET, &catalog, Value::Null, Some(&f.owner)).await,
            S::OK,
        )
        .await
    };
    expect(
        transport(
            &f.app,
            Method::PUT,
            &format!("{M}/project-directories/v2"),
            report.clone(),
            Some(&token),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let found = get().await;
    assert_eq!(found["directories"][0]["name"], "Alpha");
    assert_eq!(found["suggestions"][0]["roots"], json!([2, 1, 0]));
    let mut invalid = report.clone();
    invalid["suggestions"][0]["roots"] = json!([0, 0]);
    expect(
        transport(
            &f.app,
            Method::PUT,
            &format!("{M}/project-directories/v2"),
            invalid,
            Some(&token),
        )
        .await,
        S::BAD_REQUEST,
    )
    .await;
    assert_eq!(get().await, found);
    expect(
        transport(
            &f.app,
            Method::PUT,
            &format!("{M}/project-directories"),
            json!({"directories":report["directories"]}),
            Some(&token),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert!(get().await["suggestions"].is_null());
}
