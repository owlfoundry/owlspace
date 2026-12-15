use tokio::net::TcpListener;

use super::{
    http::{Credential, MACHINE, uid},
    *,
};
use crate::fleet::gateway::{
    ClientSocket, assert_local_pong, connect_browser, hide_human_presence, next_frame,
};

async fn hint(socket: &mut ClientSocket, scope: &str) {
    let frame = next_frame(socket).await;
    assert_eq!(
        serde_json::from_str::<Value>(frame.to_text().unwrap()).unwrap(),
        json!({"scope":scope})
    );
}

#[tokio::test]
async fn appear_offline_toggles_publish_hints_to_an_archived_workspace() {
    use owlspace_server::authority::WorkspaceLifecycle;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let caller = human(f.owner);
    let mut tx = f.auth.begin().await.unwrap();
    let scope = f
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            caller,
            f.scope.organization_id,
            "Archived roster",
            DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "ws://{}/api/browser/ws?workspace_id={}",
        listener.local_addr().unwrap(),
        scope.workspace_id
    );
    let app = f.app.clone();
    let server = tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
    hide_human_presence(&f.pool).await;
    let mut socket = connect_browser(&url, &owner).await;
    assert_local_pong(&mut socket).await;

    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_lifecycle(&mut tx, caller, scope, WorkspaceLifecycle::Archive)
        .await
        .unwrap()
        .commit(tx, f.auth.authority())
        .await
        .unwrap();

    let who = Credential::Browser(&owner);
    let preferences = format!("{BROWSER}/notification-preferences");
    let roster = format!(
        "{BROWSER}/organizations/{}/workspaces/{}/members",
        scope.organization_id, scope.workspace_id
    );
    for (hidden, status) in [(false, "online"), (true, "offline")] {
        f.send(
            who,
            Method::PATCH,
            &preferences,
            json!({"appear_offline":hidden}),
            StatusCode::OK,
        )
        .await;
        hint(&mut socket, "workspace").await;
        let members = f
            .send(who, Method::GET, &roster, Value::Null, StatusCode::OK)
            .await;
        assert!(
            members["members"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| { row["account_id"] == json!(f.owner) && row["presence"] == status })
        );
    }
    server.abort();
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one transport scenario with live ACL changes and tab fan-out"
)]
async fn http_private_and_dm_mutations_target_only_current_rust_gateway_carriers() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    common::trace_core_queries(&pool).await;
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let who = Credential::Browser(&owner);
    let (admin_id, admin) = f.person("org-admin@example.test", "admin").await;
    let (_, outsider) = f.person("reader@example.test", "member").await;
    let (removed_id, removed) = f.person("removed@example.test", "member").await;
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let private = f.post_channel(who, "private", "Private").await;
    let dm = uid(&f.dm(&owner, agent.agent_id).await["id"]);
    let private_path = format!("{}/channels/{private}", f.root(BROWSER));
    let grant = format!("{private_path}/members/human/{removed_id}");
    f.send(
        who,
        Method::PUT,
        &grant,
        json!({"role":"member"}),
        StatusCode::NO_CONTENT,
    )
    .await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "ws://{}/api/browser/ws?workspace_id={}",
        listener.local_addr().unwrap(),
        f.scope.workspace_id
    );
    let app = f.app.clone();
    let server = tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
    hide_human_presence(&f.pool).await;
    let mut owner_ws = connect_browser(&url, &owner).await;
    assert_local_pong(&mut owner_ws).await;
    let mut admin_ws = connect_browser(&url, &admin).await;
    assert_local_pong(&mut admin_ws).await;
    let mut outsider_ws = connect_browser(&url, &outsider).await;
    assert_local_pong(&mut outsider_ws).await;
    let mut removed_ws = connect_browser(&url, &removed).await;
    assert_local_pong(&mut removed_ws).await;
    let admin_carrier: String = sqlx::query_scalar("SELECT principal_id FROM ws_connections WHERE workspace_id = $1 AND account_id=$2 AND kind='browser'")
        .bind(f.scope.workspace_id).bind(admin_id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(admin_carrier, format!("account:{admin_id}"));
    let body = |text| json!({"expected_thread_epoch":1,"body":text});
    let private_message = format!("{}/channels/{private}/messages", f.root(BROWSER));
    let send = |text| {
        f.send(
            who,
            Method::POST,
            &private_message,
            body(text),
            StatusCode::CREATED,
        )
    };
    let (_, small_queries) = common::query_count(send("Private body")).await;
    for socket in [&mut owner_ws, &mut admin_ws, &mut removed_ws] {
        hint(socket, "channels").await;
    }
    assert_local_pong(&mut outsider_ws).await;
    let mut tabs = Vec::new();
    for _ in 0..4 {
        let mut tab = connect_browser(&url, &removed).await;
        assert_local_pong(&mut tab).await;
        tabs.push(tab);
    }
    let (_, many_queries) = common::query_count(send("Private body with extra tabs")).await;
    assert!(small_queries > 0);
    assert_eq!(
        many_queries, small_queries,
        "fan-out must not query each carrier"
    );
    for socket in [&mut owner_ws, &mut admin_ws, &mut removed_ws]
        .into_iter()
        .chain(tabs.iter_mut())
    {
        hint(socket, "channels").await;
    }
    assert_local_pong(&mut outsider_ws).await;
    drop(tabs);
    f.send(
        who,
        Method::DELETE,
        &grant,
        Value::Null,
        StatusCode::NO_CONTENT,
    )
    .await;
    for socket in [&mut owner_ws, &mut admin_ws, &mut removed_ws] {
        hint(socket, "channels").await;
        assert_local_pong(socket).await;
    }
    assert_local_pong(&mut outsider_ws).await;
    f.send(
        Credential::Browser(&removed),
        Method::GET,
        &private_path,
        Value::Null,
        StatusCode::NOT_FOUND,
    )
    .await;
    f.send(
        Credential::Bearer(&agent.credential),
        Method::POST,
        &format!("{}/channels/{dm}/messages", f.root(MACHINE)),
        body("DM reply"),
        StatusCode::CREATED,
    )
    .await;
    hint(&mut owner_ws, "channels").await;
    hint(&mut owner_ws, "inbox").await;
    for socket in [&mut admin_ws, &mut outsider_ws, &mut removed_ws] {
        assert_local_pong(socket).await;
    }
    server.abort();
}

#[tokio::test]
async fn read_cursor_hints_only_the_callers_sessions_and_upload_staging_is_silent() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let f = server_fixture(
        url,
        pool,
        None,
        Some(PayloadStorage::Local(dir.path().into())),
        FileLimits::default(),
        "/",
    )
    .await;
    let owner = f.owner_browser().await;
    let other_session = f.owner_browser().await;
    let (_, member) = f.person("general-reader@example.test", "member").await;
    let who = Credential::Browser(&owner);
    let root = f.root(BROWSER);
    let channels = f.get(&owner, "/channels").await;
    assert_eq!(channels[0]["name"], "general");
    let channel = uid(&channels[0]["id"]);
    let path = format!("{root}/channels/{channel}");
    let messages = format!("{path}/messages");
    let posted = f
        .send(
            Credential::Browser(&member),
            Method::POST,
            &messages,
            json!({"expected_thread_epoch":1,"body":"Read this"}),
            StatusCode::CREATED,
        )
        .await;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "ws://{}/api/browser/ws?workspace_id={}",
        listener.local_addr().unwrap(),
        f.scope.workspace_id
    );
    let app = f.app.clone();
    let server = tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
    hide_human_presence(&f.pool).await;
    let mut other_ws = connect_browser(&url, &other_session).await;
    assert_local_pong(&mut other_ws).await;
    let mut member_ws = connect_browser(&url, &member).await;
    assert_local_pong(&mut member_ws).await;
    let cursor = format!("{path}/read-cursor");
    let body = json!({"last_read_message_seq":posted["message"]["seq"]});
    let mark_read = || f.send(who, Method::PUT, &cursor, body.clone(), StatusCode::OK);
    assert_eq!(mark_read().await, body);
    hint(&mut other_ws, "channels").await;
    assert_local_pong(&mut member_ws).await;
    assert_eq!(mark_read().await, body);
    for socket in [&mut other_ws, &mut member_ws] {
        assert_local_pong(socket).await;
    }

    let upload = super::attachments_http::intent(
        &f,
        who,
        &messages,
        "silent-staging",
        ("text/plain", b"staged"),
    )
    .await;
    assert_local_pong(&mut member_ws).await;
    let intent = format!("{messages}/upload-intents/{}", upload.intent_id);
    expect(
        super::http::raw_request(
            &f.app,
            who,
            Method::PUT,
            &format!("{intent}/content"),
            Body::from("staged"),
            Some("application/octet-stream"),
            None,
        )
        .await,
        StatusCode::NO_CONTENT,
    )
    .await;
    assert_local_pong(&mut member_ws).await;
    f.send(
        who,
        Method::DELETE,
        &intent,
        Value::Null,
        StatusCode::NO_CONTENT,
    )
    .await;
    for socket in [&mut other_ws, &mut member_ws] {
        assert_local_pong(socket).await;
    }
    server.abort();
}
