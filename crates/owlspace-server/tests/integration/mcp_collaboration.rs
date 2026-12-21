use axum::{body::Body, http::Request, response::Response};
use owlspace_server::authority::WorkspaceLifecycle;
use tower::ServiceExt as _;

use super::*;

async fn machine(f: &Fixture, method: Method, path: &str, token: &str, body: Value) -> Response {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    let body = if body.is_null() {
        Body::empty()
    } else {
        request = request.header(header::CONTENT_TYPE, "application/json");
        Body::from(body.to_string())
    };
    f.app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap()
}

async fn get(f: &Fixture, path: &str, token: &str, status: StatusCode) -> Value {
    expect(
        machine(f, Method::GET, path, token, Value::Null).await,
        status,
    )
    .await
}

async fn remote(
    client: &Client,
    replica: &Replica,
    token: &str,
    target: (&str, &str),
    args: Value,
) -> Value {
    rpc(post(client, replica, LEGACY)
        .bearer_auth(token)
        .json(&legacy("tools/call", &call_params(target, args))))
    .await
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn identity_and_directory_use_live_authority_across_transports() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = super::super::fixture_with_builder(url.clone(), pool, "/", config(&url), |builder| {
        builder.with_quota_policy(crate::automation::Limits)
    })
    .await;
    let org = f.scope.organization_id;
    let workspace = f.scope.workspace_id;
    let (machine_token, agent_token, machine_id, agent_id) = credentials(&f).await;
    let all = pat_for(&f, &f.owner, "all", &[(workspace, "write")]).await;
    let mcp_only = scoped_pat(&f, "mcp_only").await;
    let client_id = register(&f.app).await;
    let mut tx = f.auth.begin().await.unwrap();
    let archive = f
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            f.actor,
            org,
            "Archive candidate",
            DefaultAccess::Read,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let oauth = pair(
        &f,
        &f.owner,
        &client_id,
        &[(workspace, "read"), (archive.workspace_id, "read")],
    )
    .await;
    let oauth = as_token(&oauth, "access_token");
    let http = Client::new();
    let replica = serve(f.app.clone()).await;
    let path = "/api/machine/whoami";
    let target = ("call_read_tool", "identity.whoami");
    for denied in [&*machine_token, &*mcp_only, oauth] {
        get(&f, path, denied, StatusCode::UNAUTHORIZED).await;
    }
    let human = get(&f, path, &all, StatusCode::OK).await;
    assert_eq!(human["credential_kind"], "pat");
    assert_eq!(human["human"]["account_id"], json!(f.actor.account_id));
    assert_eq!(
        human["workspaces"][0]["effective_capabilities"]["write"],
        true
    );
    let agent = get(&f, path, &agent_token, StatusCode::OK).await;
    assert_eq!(agent["actor_kind"], "agent");
    assert_eq!(agent["agent"]["agent_id"], json!(agent_id));
    assert_eq!(agent["owner"]["account_id"], human["human"]["account_id"]);
    assert_eq!(agent["machine"]["machine_id"], json!(machine_id));
    assert_eq!(
        *structured(&remote(&http, &replica, &agent_token, target, json!({})).await),
        agent
    );
    for (token, kind) in [(&*mcp_only, "pat"), (oauth, "oauth")] {
        let who = remote(&http, &replica, token, target, json!({})).await;
        assert_eq!(structured(&who)["credential_kind"], kind);
        if kind == "oauth" {
            let workspaces = structured(&who)["workspaces"].as_array().unwrap();
            let names = |id| {
                workspaces
                    .iter()
                    .find(|row| row["workspace_id"] == json!(id))
                    .unwrap()["name"]
                    .as_str()
                    .unwrap()
            };
            assert_eq!(names(workspace), agent["workspace"]["name"]);
            assert_eq!(names(archive.workspace_id), "Archive candidate");
        }
        assert_eq!(
            structured(&who)["workspaces"][0]["effective_capabilities"]["write"],
            false
        );
    }
    let root = format!("/api/machine/organizations/{org}/workspaces/{workspace}/directory");
    let owner_name = human["human"]["display_name"].as_str().unwrap();
    let owners = get(
        &f,
        &format!(
            "{root}/members?query={}",
            percent_encoding::utf8_percent_encode(
                &owner_name.to_uppercase(),
                percent_encoding::NON_ALPHANUMERIC
            )
        ),
        &agent_token,
        StatusCode::OK,
    )
    .await;
    assert_eq!(owners["items"][0]["is_my_owner"], true);
    assert!(owners["items"][0].get("email").is_none());
    let agents = format!("{root}/agents?query=mcp%20test");
    let row = get(&f, &agents, &agent_token, StatusCode::OK).await;
    assert_eq!(row["items"][0]["is_self"], true);
    assert_eq!(row["items"][0]["presence"], "offline");
    assert_eq!(row["items"][0]["credential_active"], true);
    assert_eq!(
        row["items"][0]["principal_id"],
        agent["agent"]["principal_id"]
    );
    let only = format!("{agents}&dispatchable_only=true");
    sqlx::query("DELETE FROM group_machines WHERE workspace_id=$1 AND machine_id=$2")
        .bind(workspace)
        .bind(machine_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        get(&f, &only, &all, StatusCode::OK).await["items"],
        json!([])
    );
    sqlx::query("INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id)
        SELECT organization_id,workspace_id,id,$1 FROM groups WHERE workspace_id=$2 AND name='default' ON CONFLICT DO NOTHING")
        .bind(machine_id).bind(workspace).execute(&f.pool).await.unwrap();
    assert_eq!(
        get(&f, &only, &all, StatusCode::OK).await["items"][0]["can_dispatch"],
        true
    );
    sqlx::query("UPDATE organizations SET name='Suspended' WHERE id=$1")
        .bind(org)
        .execute(&f.pool)
        .await
        .unwrap();
    let suspended = get(&f, path, &all, StatusCode::OK).await;
    assert_eq!(
        suspended["workspaces"][0]["effective_capabilities"],
        json!({"read":true,"write":false,"automation_write":false})
    );
    sqlx::query("UPDATE organizations SET name='Restored' WHERE id=$1")
        .bind(org)
        .execute(&f.pool)
        .await
        .unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_lifecycle(&mut tx, f.actor, archive, WorkspaceLifecycle::Archive)
        .await
        .unwrap()
        .commit(tx, f.auth.authority())
        .await
        .unwrap();
    let archived = remote(&http, &replica, oauth, target, json!({})).await;
    let inactive = structured(&archived)["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["workspace_id"] == json!(archive.workspace_id))
        .unwrap();
    assert_eq!(inactive["status"], "archived");
    assert_eq!(inactive["effective_capabilities"]["write"], false);
    sqlx::query("UPDATE agent_credentials SET revoked_at=now() WHERE agent_id=$1")
        .bind(agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    get(&f, path, &agent_token, StatusCode::UNAUTHORIZED).await;
}

#[tokio::test]
async fn grouped_discovery_and_channel_card_creation_share_the_live_machine_contract() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/", config(&url)).await;
    let token = pat_for(&f, &f.owner, "mcp_only", &[(f.scope.workspace_id, "write")]).await;
    let replica = serve(f.app.clone()).await;
    let http = Client::new();
    let workspace = f.scope.workspace_id;
    let catalog = rpc(post(&http, &replica, LEGACY)
        .bearer_auth(&token)
        .json(&legacy(
            "tools/call",
            &json!({"name":"discover_tools","arguments":{"workspace_id":workspace}}),
        )))
    .await;
    let groups = structured(&catalog)["groups"].as_array().unwrap();
    let names: Vec<_> = groups
        .iter()
        .map(|g| g["group"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "automation",
            "channels",
            "connectors",
            "context",
            "directory",
            "files",
            "identity",
            "inbox",
            "kanban",
            "skills"
        ]
    );
    assert!(groups.iter().all(|g| g["tool_count"].as_u64()
        == Some(g["tools"].as_array().unwrap().len().try_into().unwrap())));
    let invoke = |target, args| remote(&http, &replica, &token, target, args);
    let created = invoke(
        ("call_write_tool", "kanban.create_board"),
        json!({"workspace_id":workspace,"name":"Source links"}),
    )
    .await;
    let board = &structured(&created)["id"];
    let columns = invoke(
        ("call_read_tool", "kanban.list_columns"),
        json!({"workspace_id":workspace,"board_id":board}),
    )
    .await;
    let column = &structured(&columns)["items"][0];
    let channels = invoke(
        ("call_read_tool", "channels.list_channels"),
        json!({"workspace_id":workspace}),
    )
    .await;
    let general = &structured(&channels)["items"][0];
    let message = invoke(("call_write_tool", "channels.post_channel_message"), json!({"workspace_id":workspace,"channel_id":general["id"],
        "expected_thread_epoch":general["thread_epoch"],"body":"Task from a message","idempotency_key":"source-message"})).await;
    let message = &structured(&message)["message"]["id"];
    assert!(message.is_string());
    let create = invoke(("call_write_tool", "channels.create_card_from_message"), json!({"workspace_id":workspace,"board_id":board,
        "source_channel_id":general["id"],"source_message_id":message,"column_id":column["id"],
        "expected_board_revision":structured(&columns)["board_revision"],"expected_column_revision":column["revision"],
        "position":0,"title":"Linked Card"})).await;
    let card = structured(&create);
    assert_eq!(card["title"], "Linked Card");
    let filtered = invoke(("call_read_tool", "kanban.list_cards"), json!({"workspace_id":workspace,"board_id":board,"categories":[column["category"]],"sort_by":"position"})).await;
    assert_eq!(structured(&filtered)["items"][0]["id"], card["id"]);
    let provenance: String = sqlx::query_scalar("SELECT source FROM channel_message_card_links WHERE (workspace_id,channel_id,message_id,card_id)=($1,$2,$3,$4)")
        .bind(workspace).bind(serde_json::from_value::<Uuid>(general["id"].clone()).unwrap())
        .bind(serde_json::from_value::<Uuid>(message.clone()).unwrap())
        .bind(serde_json::from_value::<Uuid>(card["id"].clone()).unwrap())
        .fetch_one(&f.pool).await.unwrap();
    assert_eq!(provenance, "created_from_message");
}

async fn collaborator(f: &Fixture, email: &str, admin: bool) -> (Browser, Uuid) {
    let (browser, profile) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration(email),
            None,
        )
        .await,
    )
    .await;
    let id: Uuid = serde_json::from_value(profile["account_id"].clone()).unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_member(&mut tx, f.actor, f.scope, id, Some(WorkspaceRole::Member))
        .await
        .unwrap();
    if admin {
        f.auth
            .authority()
            .set_organization_member(
                &mut tx,
                f.actor,
                f.scope.organization_id,
                id,
                Some(OrgRole::Admin),
            )
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    (browser, id)
}

async fn discover_targets(
    http: &Client,
    replica: &Replica,
    token: &str,
    workspace: Uuid,
    names: &[&str],
) -> Value {
    let reply = rpc(post(http, replica, LEGACY).bearer_auth(token).json(&legacy(
        "tools/call",
        &json!({
            "name":"discover_tools","arguments":{"tools":names,"workspace_id":workspace,"detail":"full"},
        }),
    )))
    .await;
    structured(&reply)["items"].clone()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn delegated_human_dm_attachment_and_card_source_reads_follow_participation() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/", config(&url)).await;
    let workspace = f.scope.workspace_id;
    let org = f.scope.organization_id;
    let (peer, peer_id) = collaborator(&f, "dm-peer@example.test", false).await;
    let (admin, admin_id) = collaborator(&f, "dm-admin@example.test", true).await;
    let (_, agent, _, _) = credentials(&f).await;
    let pat = pat_for(&f, &f.owner, "all", &[(workspace, "read")]).await;
    let write = pat_for(&f, &f.owner, "all", &[(workspace, "write")]).await;
    let admin_pat = pat_for(&f, &admin, "all", &[(workspace, "read")]).await;
    let oauth_app = register(&f.app).await;
    let oauth_pair = pair(&f, &f.owner, &oauth_app, &[(workspace, "read")]).await;
    let oauth = as_token(&oauth_pair, "access_token");
    let replica = serve(f.app.clone()).await;
    let http = Client::new();
    let open_args = json!({"workspace_id":workspace,"account_id":peer_id});
    let open = ("call_write_tool", "channels.open_human_dm");
    let opened = remote(&http, &replica, &pat, open, open_args.clone()).await;
    let channel = &structured(&opened)["id"];
    for token in [&*pat, oauth] {
        let tools = discover_targets(
            &http,
            &replica,
            token,
            workspace,
            &[open.1, "channels.post_channel_message"],
        )
        .await;
        assert_eq!(tools.as_array().unwrap().len(), 1);
        assert_eq!(tools[0]["name"], open.1);
        assert_eq!(tools[0]["effect"], "write");
        assert_eq!(
            structured(&remote(&http, &replica, token, open, open_args.clone()).await)["id"],
            *channel
        );
        let denied = remote(&http, &replica, token, ("call_write_tool","channels.post_channel_message"), json!({
            "workspace_id":workspace,"channel_id":channel,"expected_thread_epoch":1,"body":"not authorized","idempotency_key":"read-only",
        })).await;
        assert!(denied["error"].is_object());
    }
    let body = json!({"body":"Card from a private discussion","expected_thread_epoch":1});
    let browser = format!("{BROWSER}/organizations/{org}/workspaces/{workspace}");
    let message = expect(
        call(
            &f.app,
            Method::POST,
            &format!(
                "{browser}/channels/{channel}/messages",
                channel = channel.as_str().unwrap()
            ),
            body.clone(),
            Some(&f.owner),
        )
        .await,
        StatusCode::CREATED,
    )
    .await["message"]["id"]
        .clone();
    let other_dm = expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{browser}/human-dms/{admin_id}"),
            Value::Null,
            Some(&peer),
        )
        .await,
        StatusCode::OK,
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let other_message = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{browser}/channels/{other_dm}/messages"),
            body,
            Some(&peer),
        )
        .await,
        StatusCode::CREATED,
    )
    .await["message"]["id"]
        .clone();
    let mut ids = Vec::new();
    for (key, message) in [
        ("visible-a", &message),
        ("visible-b", &message),
        ("hidden", &other_message),
    ] {
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO attachments (organization_id,workspace_id,id,message_id,storage_key,size_bytes,sha256,content_type,filename)
             VALUES ($1,$2,$3,$4,$5,0,repeat('a',64),'text/plain','fixture.txt')")
            .bind(org).bind(workspace).bind(id).bind(serde_json::from_value::<Uuid>(message.clone()).unwrap()).bind(key).execute(&f.pool).await.unwrap();
        ids.push(id);
    }
    let path = format!("/api/machine/organizations/{org}/workspaces/{workspace}/attachments");
    let page = get(&f, &format!("{path}?limit=1"), &pat, StatusCode::OK).await;
    let cursor = page["next_cursor"].as_str().unwrap();
    let loaded = get(&f, &format!("{path}?cursor={cursor}"), &pat, StatusCode::OK).await;
    let mut visible: Vec<Uuid> = [&page["items"][0]["id"], &loaded["items"][0]["id"]]
        .into_iter()
        .map(|id| serde_json::from_value(id.clone()).unwrap())
        .collect();
    visible.sort_unstable();
    let mut own = ids[..2].to_vec();
    own.sort_unstable();
    assert_eq!(visible, own);
    assert_eq!(
        get(&f, &path, &agent, StatusCode::OK).await["items"],
        json!([])
    );
    let admin_items = get(&f, &path, &admin_pat, StatusCode::OK).await;
    assert_eq!(admin_items["items"].as_array().unwrap().len(), 1);
    assert_eq!(admin_items["items"][0]["id"], json!(ids[2]));
    for token in [&agent, &admin_pat] {
        get(
            &f,
            &format!("{path}?cursor={cursor}"),
            token,
            StatusCode::BAD_REQUEST,
        )
        .await;
    }
    get(
        &f,
        &format!("{path}?cursor={cursor}&owner_kind=card_comment"),
        &pat,
        StatusCode::BAD_REQUEST,
    )
    .await;
    let list = ("call_read_tool", "files.list_attachments");
    let through_mcp = remote(
        &http,
        &replica,
        oauth,
        list,
        json!({"workspace_id":workspace}),
    )
    .await;
    let mut visible: Vec<Uuid> = structured(&through_mcp)["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| serde_json::from_value(row["id"].clone()).unwrap())
        .collect();
    visible.sort_unstable();
    assert_eq!(visible, own);
    let crossed = remote(
        &http,
        &replica,
        &pat,
        list,
        json!({"workspace_id":workspace,"cursor":cursor}),
    )
    .await;
    assert_eq!(crossed["error"]["code"], -32602);
    assert_eq!(
        structured(
            &remote(
                &http,
                &replica,
                &agent,
                list,
                json!({"workspace_id":workspace})
            )
            .await
        )["items"],
        json!([])
    );

    let card = card_from_dm(&http, &replica, &write, workspace, channel, &message).await;
    let card_id = card["id"].as_str().unwrap();
    let uri = format!("owlspace://workspace/{workspace}/cards/{card_id}");
    for (token, visible) in [(oauth, true), (&*admin_pat, false), (&*agent, false)] {
        let card = remote(
            &http,
            &replica,
            token,
            ("call_read_tool", "kanban.get_card"),
            json!({"workspace_id":workspace,"card_id":card_id}),
        )
        .await;
        let card = structured(&card);
        let resource = rpc(post(&http, &replica, LEGACY)
            .bearer_auth(token)
            .json(&legacy("resources/read", &json!({"uri":uri}))))
        .await;
        let from_resource: Value = serde_json::from_str(
            resource["result"]["contents"][0]["text"]
                .as_str()
                .expect("readable Card resource"),
        )
        .unwrap();
        for projection in [card, &from_resource] {
            assert_eq!(
                projection["source_channel_message"]["message_id"] == message,
                visible,
                "{projection}"
            );
            assert_eq!(
                projection["linked_discussions"].as_array().unwrap().len(),
                usize::from(visible)
            );
        }
    }
}

async fn card_from_dm(
    http: &Client,
    replica: &Replica,
    token: &str,
    workspace: Uuid,
    channel: &Value,
    message: &Value,
) -> Value {
    let created = remote(
        http,
        replica,
        token,
        ("call_write_tool", "kanban.create_board"),
        json!({"workspace_id":workspace,"name":"DM Card"}),
    )
    .await;
    let board = &structured(&created)["id"];
    let listed = remote(
        http,
        replica,
        token,
        ("call_read_tool", "kanban.list_columns"),
        json!({"workspace_id":workspace,"board_id":board}),
    )
    .await;
    let columns = structured(&listed);
    let column = &columns["items"][0];
    let created = remote(http, replica, token, ("call_write_tool", "channels.create_card_from_message"), json!({
        "workspace_id":workspace,"board_id":board,"source_channel_id":channel,"source_message_id":message,
        "column_id":column["id"],"expected_board_revision":columns["board_revision"],"expected_column_revision":column["revision"],
        "position":0,"title":"DM source",
    })).await;
    structured(&created).clone()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn directory_dispatchability_checks_both_sides_and_pages_sparse_candidates_in_batches() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    common::trace_core_queries(&pool).await;
    let f = fixture_with_config(url.clone(), pool, "/", config(&url)).await;
    let org = f.scope.organization_id;
    let workspace = f.scope.workspace_id;
    let (_, agent_token, machine_id, agent_id) = credentials(&f).await;
    let pat = pat_for(&f, &f.owner, "all", &[(workspace, "write")]).await;
    let owner = f.actor.account_id;
    let mut tx = f.auth.begin().await.unwrap();
    sqlx::query("INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id)
        SELECT organization_id,workspace_id,id,$1 FROM groups WHERE workspace_id=$2 AND name='default' ON CONFLICT DO NOTHING")
        .bind(machine_id).bind(workspace).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO group_principals (organization_id,workspace_id,group_id,principal_id)
        SELECT organization_id,workspace_id,id,$1 FROM groups WHERE workspace_id=$2 AND name='default' ON CONFLICT DO NOTHING")
        .bind(agent_id).bind(workspace).execute(&mut *tx).await.unwrap();
    let ids: Vec<_> = (1..=112).map(Uuid::from_u128).collect();
    sqlx::query("INSERT INTO agents (organization_id,workspace_id,id,machine_id,owner_account_id,name,delivery_purposes,permissions)
        SELECT $1,$2,id,$4,$5,'Sparse '||n, CASE WHEN n <= 55 THEN ARRAY[]::text[] ELSE ARRAY['work'] END,
        CASE WHEN n BETWEEN 56 AND 110 THEN ARRAY['write'] ELSE ARRAY['read'] END
        FROM unnest($3::uuid[]) WITH ORDINALITY AS batch(id,n)")
        .bind(org).bind(workspace).bind(&ids).bind(machine_id).bind(owner).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO principals (organization_id,workspace_id,id,kind,agent_id)
        SELECT $1,$2,id,'agent',id FROM unnest($3::uuid[]) AS batch(id)",
    )
    .bind(org)
    .bind(workspace)
    .bind(&ids)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO agent_credentials (id,organization_id,workspace_id,agent_id,verifier,credential_version)
        SELECT gen_random_uuid(),$1,$2,id,decode(repeat('0',64),'hex'),1 FROM unnest($3::uuid[]) AS batch(id)")
        .bind(org).bind(workspace).bind(&ids).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let path = format!("/api/machine/organizations/{org}/workspaces/{workspace}/directory/agents");
    for name in ["Sparse%201", "Sparse%2056"] {
        let row = get(
            &f,
            &format!("{path}?query={name}&limit=1"),
            &pat,
            StatusCode::OK,
        )
        .await;
        assert_eq!(row["items"][0]["credential_active"], true);
        assert_eq!(row["items"][0]["can_dispatch"], false);
    }
    let path = format!("{path}?query=Sparse&limit=1&dispatchable_only=true");
    let (first, statements) = common::query_count(get(&f, &path, &pat, StatusCode::OK)).await;
    assert_eq!(first["items"][0]["agent_id"], json!(ids[110]));
    assert!(
        (1..30).contains(&statements),
        "sparse page ran {statements} statements"
    );
    let next = first["next_cursor"].as_str().unwrap();
    let second = get(&f, &format!("{path}&cursor={next}"), &pat, StatusCode::OK).await;
    assert_eq!(second["items"][0]["agent_id"], json!(ids[111]));
    assert!(second["next_cursor"].is_null());
    sqlx::query("UPDATE agents SET permissions=ARRAY['read','dispatch'] WHERE id=$1")
        .bind(agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        get(&f, &path, &agent_token, StatusCode::OK).await["items"],
        json!([])
    );
    sqlx::query("UPDATE agents SET permissions=ARRAY['read','write','dispatch'] WHERE id=$1")
        .bind(agent_id)
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(
        get(&f, &path, &agent_token, StatusCode::OK).await["items"][0]["agent_id"],
        json!(ids[110])
    );
}

#[tokio::test]
async fn automation_run_history_uses_discovered_routes_and_workspace_scope() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/", config(&url)).await;
    let workspace = f.scope.workspace_id;
    let org = f.scope.organization_id;
    let token = pat_for(&f, &f.owner, "mcp_only", &[(workspace, "read")]).await;
    let mut tx = f.auth.begin().await.unwrap();
    let hidden = f
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            f.actor,
            org,
            "Other Workspace",
            DefaultAccess::Read,
        )
        .await
        .unwrap()
        .workspace_id;
    let visible_runs = seed_run_history(&mut tx, org, workspace, f.actor.account_id).await;
    let hidden_runs = seed_run_history(&mut tx, org, hidden, f.actor.account_id).await;
    tx.commit().await.unwrap();
    let replica = serve(f.app.clone()).await;
    let http = Client::new();
    for (kind, param, (anchor, run), (hidden_anchor, hidden_run)) in [
        ("schedule", "schedule_id", visible_runs[0], hidden_runs[0]),
        ("trigger", "trigger_id", visible_runs[1], hidden_runs[1]),
    ] {
        let list = format!("automation.list_{kind}_runs");
        let get_run = format!("automation.get_{kind}_run");
        let targets =
            discover_targets(&http, &replica, &token, workspace, &[&list, &get_run]).await;
        for (name, field) in [(&list, param), (&get_run, "run_id")] {
            let target = targets
                .as_array()
                .unwrap()
                .iter()
                .find(|target| target["name"] == *name)
                .unwrap();
            assert_eq!(target["effect"], "read");
            assert!(
                target["inputSchema"]["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(field))
            );
        }
        let invoke = |name, args| remote(&http, &replica, &token, ("call_read_tool", name), args);
        let output = invoke(
            &list,
            json!({"workspace_id":workspace,(param):anchor,"limit":1}),
        )
        .await;
        assert_eq!(structured(&output)["runs"][0]["id"], json!(run));
        let output = invoke(&get_run, json!({"workspace_id":workspace,"run_id":run})).await;
        assert_eq!(structured(&output)["id"], json!(run));
        for (name, field, id) in [
            (&list, param, hidden_anchor),
            (&get_run, "run_id", hidden_run),
        ] {
            let cross = invoke(name, json!({"workspace_id":workspace,(field):id})).await;
            let missing = invoke(
                name,
                json!({"workspace_id":workspace,(field):Uuid::new_v4()}),
            )
            .await;
            assert!(missing["error"].is_object(), "{missing}");
            assert_eq!(cross["error"], missing["error"]);
        }
    }
}

async fn seed_run_history(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    org: Uuid,
    workspace: Uuid,
    owner: Uuid,
) -> [(Uuid, Uuid); 2] {
    let (schedule, scheduled, trigger, triggered) = (
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    );
    sqlx::query("INSERT INTO schedules (organization_id,workspace_id,id,name,state,kind,once_at,timezone,prompt,authorizer_account_id)
        VALUES ($1,$2,$3,'Completed','completed','once',statement_timestamp(),'UTC','Prompt',$4)")
        .bind(org).bind(workspace).bind(schedule).bind(owner).execute(&mut **tx).await.unwrap();
    sqlx::query("INSERT INTO event_triggers (organization_id,workspace_id,id,name,state,event_type,instructions,authorizer_account_id)
        VALUES ($1,$2,$3,'Paused','paused','card.created','Prompt',$4)")
        .bind(org).bind(workspace).bind(trigger).bind(owner).execute(&mut **tx).await.unwrap();
    sqlx::query("INSERT INTO schedule_runs (organization_id,workspace_id,id,schedule_id,schedule_revision,scheduled_for,state,prompt,authorizer_account_id,correlation_id,terminal_at)
        VALUES ($1,$2,$3,$4,1,statement_timestamp(),'succeeded','Prompt',$5,$3,statement_timestamp())")
        .bind(org).bind(workspace).bind(scheduled).bind(schedule).bind(owner).execute(&mut **tx).await.unwrap();
    sqlx::query("INSERT INTO trigger_runs (organization_id,workspace_id,id,trigger_id,trigger_revision,source_event_id,source_event_type,source_event_payload,
        source_actor_kind,state,instructions,authorizer_account_id,correlation_id,terminal_at)
        VALUES ($1,$2,$3,$4,1,gen_random_uuid(),'card.created','{}','system','succeeded','Prompt',$5,$3,statement_timestamp())")
        .bind(org).bind(workspace).bind(triggered).bind(trigger).bind(owner).execute(&mut **tx).await.unwrap();
    [(schedule, scheduled), (trigger, triggered)]
}

#[tokio::test]
async fn mcp_resume_and_edit_targets_require_retry_keys_before_invocation() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/", config(&url)).await;
    let workspace = f.scope.workspace_id;
    let pat = pat_for(&f, &f.owner, "all", &[(workspace, "write")]).await;
    let replica = serve(f.app.clone()).await;
    let http = Client::new();
    let probes = [
        (
            "kanban.resume_card_guard",
            json!({"workspace_id":workspace,"card_id":Uuid::new_v4()}),
        ),
        (
            "channels.resume_channel_guard",
            json!({"workspace_id":workspace,"channel_id":Uuid::new_v4()}),
        ),
        (
            "kanban.edit_card_comment",
            json!({"workspace_id":workspace,"card_id":Uuid::new_v4(),"comment_id":Uuid::new_v4(),"body":"Updated"}),
        ),
    ];
    let names = probes.each_ref().map(|(name, _)| *name);
    let targets = discover_targets(&http, &replica, &pat, workspace, &names).await;
    for (name, args) in probes {
        let target = targets
            .as_array()
            .unwrap()
            .iter()
            .find(|target| target["name"] == name)
            .unwrap();
        assert_eq!(target["requires_idempotency_key"], true);
        let result = remote(&http, &replica, &pat, ("call_write_tool", name), args).await;
        assert_eq!(
            result["error"]["code"], -32602,
            "unexpected result from {name}: {result}"
        );
        assert!(
            result["error"]["message"]
                .as_str()
                .unwrap()
                .contains("idempotency_key"),
            "{result}"
        );
    }
}

#[tokio::test]
async fn agent_first_contact_full_catalog_accepts_the_published_write_arguments() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_with_config(url.clone(), pool, "/", config(&url)).await;
    let workspace = f.scope.workspace_id;
    let (_, token, machine, _) = credentials(&f).await;
    sqlx::query("INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id)
        SELECT organization_id,workspace_id,id,$1 FROM groups WHERE workspace_id=$2 AND name='default' ON CONFLICT DO NOTHING")
        .bind(machine).bind(workspace).execute(&f.pool).await.unwrap();
    let replica = serve(f.app.clone()).await;
    let http = Client::new();
    let name = "channels.send_dm_to_member";
    let items = discover_targets(&http, &replica, &token, workspace, &[name]).await;
    let schema = &items[0]["inputSchema"];
    let mut args = json!({"account_id":f.actor.account_id,"body":"A private update", "idempotency_key":"first-contact"});
    assert_eq!(schema["additionalProperties"], false, "{items}");
    assert!(schema.get("allOf").is_none());
    for field in args.as_object().unwrap().keys() {
        assert_eq!(schema["properties"][field]["type"], "string", "{schema}");
    }
    assert!(
        schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .all(|key| args.get(key.as_str().unwrap()).is_some())
    );
    args["workspace_id"] = json!(workspace);
    let posted = remote(&http, &replica, &token, ("call_write_tool", name), args).await;
    assert_eq!(structured(&posted)["message"]["body"], "A private update");
}
