use tokio::net::TcpListener;

use super::{
    http::{Credential, MACHINE, uid},
    *,
};
use crate::fleet::gateway::{ClientSocket, assert_local_pong, connect_browser, next_frame};

async fn hint(socket: &mut ClientSocket, scope: &str) {
    let frame = next_frame(socket).await;
    assert_eq!(
        serde_json::from_str::<Value>(frame.to_text().unwrap()).unwrap(),
        json!({"scope":scope})
    );
}

#[tokio::test]
async fn http_private_and_dm_mutations_target_only_current_rust_gateway_carriers() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let who = Credential::Browser(&owner);
    let (admin_id, admin) = f.person("org-admin@example.test", "admin").await;
    let (_, outsider) = f.person("reader@example.test", "member").await;
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let private = f.post_channel(who, "private", "Private").await;
    let dm = uid(&f.dm(&owner, agent.agent_id).await["id"]);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "ws://{}/api/browser/v1/ws?workspace_id={}",
        listener.local_addr().unwrap(),
        f.scope.workspace_id
    );
    let app = f.app.clone();
    let server = tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
    let mut owner_ws = connect_browser(&url, &owner).await;
    let mut admin_ws = connect_browser(&url, &admin).await;
    let mut outsider_ws = connect_browser(&url, &outsider).await;
    for socket in [&mut owner_ws, &mut admin_ws, &mut outsider_ws] {
        assert_local_pong(socket).await;
    }
    let admin_carrier: String = sqlx::query_scalar("SELECT principal_id FROM ws_connections WHERE workspace_id = $1 AND account_id=$2 AND kind='browser'")
        .bind(f.scope.workspace_id).bind(admin_id).fetch_one(&f.pool).await.unwrap();
    assert_eq!(admin_carrier, format!("account:{admin_id}"));
    let body = |text| json!({"expected_thread_epoch":1,"body":text});
    f.send(
        who,
        Method::POST,
        &format!("{}/channels/{private}/messages", f.root(BROWSER)),
        body("Private body"),
        StatusCode::CREATED,
    )
    .await;
    for socket in [&mut owner_ws, &mut admin_ws] {
        hint(socket, "channels").await;
    }
    assert_local_pong(&mut outsider_ws).await;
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
    for socket in [&mut admin_ws, &mut outsider_ws] {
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
        "ws://{}/api/browser/v1/ws?workspace_id={}",
        listener.local_addr().unwrap(),
        f.scope.workspace_id
    );
    let app = f.app.clone();
    let server = tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
    let mut other_ws = connect_browser(&url, &other_session).await;
    let mut member_ws = connect_browser(&url, &member).await;
    for socket in [&mut other_ws, &mut member_ws] {
        assert_local_pong(socket).await;
    }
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
