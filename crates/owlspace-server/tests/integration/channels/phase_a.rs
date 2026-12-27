use axum::http::StatusCode as S;
use owlspace_server::authority::WorkspaceRole;
use owlspace_types::files::SpaceFileUploadTarget;

use super::{
    attachments_http::intent,
    http::{Credential, MACHINE, json_request, raw_request, uid},
    *,
};

impl Fixture {
    pub(super) async fn local_role(&self, account: Uuid, role: Option<WorkspaceRole>) {
        let mut tx = self.auth.begin().await.unwrap();
        let changes = self
            .auth
            .authority()
            .set_workspace_member_with_presence(
                &mut tx,
                human(self.owner),
                self.scope,
                account,
                role,
            )
            .await
            .unwrap();
        tx.commit().await.unwrap();
        changes.publish(&self.jobs).await;
    }

    pub(super) async fn human_dm(&self, browser: &Browser, peer: Uuid) -> Value {
        self.send(
            Credential::Browser(browser),
            Method::PUT,
            &format!("{}/human-dms/{peer}", self.root(BROWSER)),
            Value::Null,
            S::OK,
        )
        .await
    }
}

fn text(body: &str) -> Value {
    json!({"expected_thread_epoch":1,"body":body})
}

#[tokio::test]
async fn suspension_keeps_existing_human_dm_and_personal_read_state_available() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let who = Credential::Browser(&owner);
    let (peer, peer_browser) = f.person("peer@example.test", "member").await;
    let (new_peer, _) = f.person("new-peer@example.test", "member").await;
    for account in [peer, new_peer] {
        f.local_role(account, Some(WorkspaceRole::Member)).await;
    }
    let read = Credential::Browser(&peer_browser);
    let dm = f.human_dm(&owner, peer).await;
    assert_eq!(dm["can_send"], true);
    let public = f.post_channel(who, "public", "Personal state").await;
    let root = f.root(BROWSER);
    let channel = format!("{root}/channels/{public}");
    f.send(
        who,
        Method::POST,
        &format!("{channel}/messages"),
        json!({"body":"Mention","expected_thread_epoch":1,"mentioned_account_ids":[peer]}),
        S::CREATED,
    )
    .await;
    let board = f.board().await;
    let card = f
        .card(f.owner, board, "Follow me", (None, None))
        .await
        .unwrap();

    f.suspend().await;
    let suspended = f.human_dm(&owner, peer).await;
    assert_eq!(suspended["id"], dm["id"]);
    assert_eq!(suspended["can_send"], false);
    assert_eq!(f.human_dm(&peer_browser, f.owner).await["id"], dm["id"]);
    assert_eq!(
        f.send(
            who,
            Method::PUT,
            &format!("{root}/human-dms/{new_peer}"),
            Value::Null,
            S::FORBIDDEN
        )
        .await["code"],
        "organization_suspended"
    );
    let cursor = f
        .send(
            read,
            Method::PUT,
            &format!("{channel}/read-cursor"),
            json!({"last_read_message_seq":1}),
            S::OK,
        )
        .await;
    assert_eq!(cursor["last_read_message_seq"], 1);
    let followed = f
        .send(
            read,
            Method::PUT,
            &format!("{root}/cards/{}/follow", card.card_number),
            json!({"state":"following"}),
            S::OK,
        )
        .await;
    assert_eq!(followed["state"], "following");
    let notices = f
        .send(
            read,
            Method::GET,
            &format!("{root}/inbox/notices?anchor_kind=channel&anchor_id={public}"),
            Value::Null,
            S::OK,
        )
        .await;
    let notice = uid(&notices["notices"][0]["id"]);
    for action in ["read", "done", "reopen"] {
        f.send(
            read,
            Method::POST,
            &format!("{root}/inbox/{action}"),
            json!({"notification_ids":[notice]}),
            S::NO_CONTENT,
        )
        .await;
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn human_dm_converges_and_retains_history_without_admin_or_agent_access() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let f = server_fixture(
        url,
        pool,
        None,
        Some(PayloadStorage::Local(directory.path().into())),
        FileLimits::default(),
        "/",
    )
    .await;
    let owner = f.owner_browser().await;
    let (viewer_id, viewer) = f.person("peer@example.test", "viewer").await;
    let (baseline_id, _) = f.person("baseline@example.test", "member").await;
    let (workspace_admin_id, workspace_admin) =
        f.person("workspace-admin@example.test", "member").await;
    let (_, org_admin) = f.person("organization-admin@example.test", "admin").await;
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    f.local_role(viewer_id, Some(WorkspaceRole::Viewer)).await;
    f.local_role(workspace_admin_id, Some(WorkspaceRole::Admin))
        .await;
    let owner_auth = Credential::Browser(&owner);
    let viewer_auth = Credential::Browser(&viewer);
    let root = f.root(BROWSER);
    let route = |peer| format!("{root}/human-dms/{peer}");
    for (peer, status) in [
        (f.owner, S::BAD_REQUEST),
        (Uuid::new_v4(), S::NOT_FOUND),
        (baseline_id, S::NOT_FOUND),
    ] {
        f.send(owner_auth, Method::PUT, &route(peer), Value::Null, status)
            .await;
    }
    let (a, b) = tokio::join!(f.human_dm(&owner, viewer_id), f.human_dm(&viewer, f.owner));
    assert_eq!(a, b);
    assert_eq!(a["kind"], "human_dm");
    assert_eq!(a["can_send"], true);
    assert_eq!(a["members"], json!([]));
    assert_eq!(a["thread_epoch"], 1);
    assert_eq!(a["human_low_account_id"], json!(f.owner.min(viewer_id)));
    assert_eq!(a["human_high_account_id"], json!(f.owner.max(viewer_id)));
    let channel = uid(&a["id"]);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM channels WHERE kind = 'human_dm'")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let detail = format!("{root}/channels/{channel}");
    let messages = format!("{detail}/messages");

    let first = expect(
        json_request(
            &f.app,
            viewer_auth,
            Method::POST,
            &messages,
            text("Hello peer"),
            Some("first-dm"),
        )
        .await,
        S::CREATED,
    )
    .await;
    let replay = expect(
        json_request(
            &f.app,
            viewer_auth,
            Method::POST,
            &messages,
            text("Hello peer"),
            Some("first-dm"),
        )
        .await,
        S::CREATED,
    )
    .await;
    assert_eq!(first, replay);
    let first_path = format!("{messages}/{}", uid(&first["id"]));
    f.send(
        viewer_auth,
        Method::PATCH,
        &first_path,
        json!({"expected_revision":1,"body":"Updated","mentioned_account_ids":[f.owner]}),
        S::OK,
    )
    .await;
    f.send(
        viewer_auth,
        Method::DELETE,
        &format!("{first_path}?expected_revision=2"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let inbox = format!("{root}/inbox/notices?anchor_kind=channel&anchor_id={channel}");
    let notice = f
        .send(owner_auth, Method::GET, &inbox, Value::Null, S::OK)
        .await;
    let notices = notice["notices"].as_array().unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0]["category"], "mention");
    assert_eq!(notices[0]["reason"], "human_dm_message");

    let bytes = b"participants only";
    let uploaded = intent(
        &f,
        owner_auth,
        &messages,
        "human-dm-file",
        ("text/plain", bytes),
    )
    .await;
    let SpaceFileUploadTarget::Local { url } = uploaded.upload else {
        panic!("expected local upload")
    };
    expect(
        raw_request(
            &f.app,
            owner_auth,
            Method::PUT,
            &url,
            Body::from(bytes.as_slice()),
            Some("application/octet-stream"),
            None,
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let body = json!({"expected_thread_epoch":1,"body":"Peer document","upload_intent_ids":[uploaded.intent_id]});
    let posted = expect(
        json_request(
            &f.app,
            owner_auth,
            Method::POST,
            &messages,
            body,
            Some("human-dm-file"),
        )
        .await,
        S::CREATED,
    )
    .await;
    let message = uid(&posted["id"]);
    let attachments = format!("{messages}/{message}/attachments");
    let listed = f
        .send(viewer_auth, Method::GET, &attachments, Value::Null, S::OK)
        .await;
    let attachment = uid(&listed[0]["id"]);
    let board = f.board().await;
    let card = f
        .card(
            f.owner,
            board,
            "From private chat",
            (Some(channel), Some(message)),
        )
        .await
        .unwrap();
    assert!(
        f.card(
            viewer_id,
            board,
            "Illegal promotion",
            (Some(channel), Some(message))
        )
        .await
        .is_err()
    );
    let visible = f
        .send(
            owner_auth,
            Method::GET,
            &format!("{root}/cards/{}", card.id),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(
        visible["source_channel_message"]["channel_id"],
        json!(channel)
    );
    assert_ne!(visible["linked_discussions"], json!([]));
    for (scope, actor) in [
        (root.clone(), Credential::Browser(&org_admin)),
        (root.clone(), Credential::Browser(&workspace_admin)),
        (f.root(MACHINE), Credential::Bearer(&agent.credential)),
    ] {
        let listing = f
            .send(
                actor,
                Method::GET,
                &format!("{scope}/channels"),
                Value::Null,
                S::OK,
            )
            .await;
        assert!(
            !listing
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["id"] == json!(channel))
        );
        for path in [
            format!("{scope}/channels/{channel}"),
            format!("{scope}/channels/{channel}/messages"),
            format!("{scope}/channels/{channel}/messages/{message}/attachments"),
            format!("{scope}/attachments/{attachment}"),
        ] {
            f.send(actor, Method::GET, &path, Value::Null, S::NOT_FOUND)
                .await;
        }
        let usage = f
            .send(
                actor,
                Method::GET,
                &format!("{scope}/usage"),
                Value::Null,
                S::OK,
            )
            .await;
        assert_eq!(usage["chat_files"]["used"], 0);
        let hidden = f
            .send(
                actor,
                Method::GET,
                &format!("{scope}/cards/{}", card.id),
                Value::Null,
                S::OK,
            )
            .await;
        assert_eq!(hidden["linked_discussions"], json!([]));
        assert!(hidden.get("source_channel_message").is_none());
        if scope == root {
            assert_eq!(
                f.send(actor, Method::GET, &inbox, Value::Null, S::OK).await["notices"],
                json!([])
            );
        }
    }
    for (method, path, body) in [
        (
            Method::PATCH,
            detail.clone(),
            json!({"action":"update","name":"Forbidden","expected_revision":1}),
        ),
        (
            Method::PUT,
            format!("{detail}/members/human/{workspace_admin_id}"),
            json!({"role":"member"}),
        ),
        (
            Method::POST,
            format!("{detail}/reset-thread"),
            json!({"expected_thread_epoch":1}),
        ),
        (
            Method::POST,
            messages.clone(),
            json!({"expected_thread_epoch":1,"body":"No Agents","mentioned_agent_ids":[agent.agent_id]}),
        ),
    ] {
        f.send(owner_auth, method, &path, body, S::FORBIDDEN).await;
    }
    expect(
        json_request(
            &f.app,
            owner_auth,
            Method::POST,
            &format!("{detail}/loop-guard/resume"),
            Value::Null,
            Some("no-guard"),
        )
        .await,
        S::NOT_FOUND,
    )
    .await;
    assert!(a.get("effective_loop_guard").is_none());
    let deliveries: i64 =
        sqlx::query_scalar("SELECT count(*) FROM deliveries WHERE channel_id = $1")
            .bind(channel)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(deliveries, 0);

    // Admission must hide suspension from a writer whose attachment publication is no longer
    // authorized.
    f.local_role(viewer_id, None).await;
    let retained = f
        .send(owner_auth, Method::GET, &detail, Value::Null, S::OK)
        .await;
    assert_eq!(retained["can_send"], false);
    f.suspend().await;
    let attachment_write = json!({
        "expected_thread_epoch":1,"body":"No payload access","upload_intent_ids":[Uuid::new_v4()]
    });
    for (who, status) in [
        (owner_auth, S::FORBIDDEN),
        (Credential::Browser(&org_admin), S::NOT_FOUND),
    ] {
        let error = expect(
            json_request(
                &f.app,
                who,
                Method::POST,
                &messages,
                attachment_write.clone(),
                Some("blocked-file-publish"),
            )
            .await,
            status,
        )
        .await;
        assert_ne!(error["code"], "organization_suspended");
    }
    f.send(
        owner_auth,
        Method::PUT,
        &route(viewer_id),
        Value::Null,
        S::FORBIDDEN,
    )
    .await;
    for who in [owner_auth, viewer_auth] {
        f.send(who, Method::GET, &messages, Value::Null, S::OK)
            .await;
        f.send(
            who,
            Method::POST,
            &messages,
            text("Exchange disabled"),
            S::FORBIDDEN,
        )
        .await;
    }
    f.send(
        owner_auth,
        Method::PATCH,
        &format!("{messages}/{message}"),
        json!({"expected_revision":1,"body":"No edit"}),
        S::FORBIDDEN,
    )
    .await;
    f.send(
        owner_auth,
        Method::DELETE,
        &format!("{messages}/{message}?expected_revision=1"),
        Value::Null,
        S::FORBIDDEN,
    )
    .await;
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn viewer_discussion_is_text_only_and_reauthorizes_under_live_policy() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let f = server_fixture(
        url,
        pool,
        None,
        Some(PayloadStorage::Local(directory.path().into())),
        FileLimits::default(),
        "/",
    )
    .await;
    let owner = f.owner_browser().await;
    let (writer_id, writer) = f.person("writer@example.test", "member").await;
    let (member_id, member) = f.person("member@example.test", "member").await;
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    f.local_role(writer_id, Some(WorkspaceRole::Member)).await;
    let owner = Credential::Browser(&owner);
    let writer = Credential::Browser(&writer);
    let member = Credential::Browser(&member);
    let root = f.root(BROWSER);
    let public = f.post_channel(owner, "public", "Discussion").await;
    let private = f.post_channel(owner, "private", "Invited discussion").await;
    let route = |channel| format!("{root}/channels/{channel}");
    for channel in [public, private] {
        f.send(
            owner,
            Method::PUT,
            &format!("{}/members/human/{writer_id}", route(channel)),
            json!({"role":"manager"}),
            S::NO_CONTENT,
        )
        .await;
    }
    let path = route(public);
    let messages = format!("{path}/messages");
    let staged = intent(
        &f,
        writer,
        &messages,
        "before-demotion",
        ("text/plain", b"keep me"),
    )
    .await;
    let SpaceFileUploadTarget::Local { url } = staged.upload else {
        panic!("expected local upload")
    };
    expect(
        raw_request(
            &f.app,
            writer,
            Method::PUT,
            &url,
            Body::from("keep me"),
            Some("application/octet-stream"),
            None,
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let prior = expect(json_request(&f.app, writer, Method::POST, &messages,
        json!({"expected_thread_epoch":1,"body":"Uploaded as a writer","upload_intent_ids":[staged.intent_id]}), Some("before-demotion")).await, S::CREATED).await;
    let prior = format!("{messages}/{}", uid(&prior["id"]));
    let attachment = uid(&f
        .send(
            writer,
            Method::GET,
            &format!("{prior}/attachments"),
            Value::Null,
            S::OK,
        )
        .await[0]["id"]);
    // Set the guard after the authorized writer's append so a reset would be observable.
    sqlx::query("INSERT INTO guard_counters (organization_id,workspace_id,id,channel_id,consecutive,paused,warning_emitted)
        VALUES ($1,$2,gen_random_uuid(),$3,8,true,true)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(public).execute(&f.pool).await.unwrap();
    f.local_role(writer_id, Some(WorkspaceRole::Viewer)).await;

    let board = f.board().await;
    let card = f
        .card(f.owner, board, "Linkable", (None, None))
        .await
        .unwrap();
    let body = json!({"expected_thread_epoch":1,"body":format!("**Discuss** #{}", card.card_number),"mentioned_account_ids":[member_id]});
    let post = || {
        json_request(
            &f.app,
            writer,
            Method::POST,
            &messages,
            body.clone(),
            Some("viewer-post"),
        )
    };
    let first = expect(post().await, S::CREATED).await;
    assert_eq!(
        first["message"]["linked_cards"][0]["card_id"],
        json!(card.id)
    );
    assert_eq!(expect(post().await, S::CREATED).await, first);
    let msg_path = format!("{messages}/{}", uid(&first["id"]));
    let suspended_delete = f
        .send(
            writer,
            Method::POST,
            &format!("{}/messages", route(private)),
            text("Keep for suspension"),
            S::CREATED,
        )
        .await;
    let private_post = f
        .send(
            writer,
            Method::POST,
            &format!("{}/messages", route(private)),
            text("Private discussion"),
            S::CREATED,
        )
        .await;
    f.send(
        writer,
        Method::DELETE,
        &format!(
            "{}/messages/{}?expected_revision=1",
            route(private),
            uid(&private_post["id"])
        ),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    for denied in [
        json!({"expected_thread_epoch":1,"body":"Agent mention","mentioned_agent_ids":[agent.agent_id]}),
        json!({"expected_thread_epoch":1,"body":"Attachment","upload_intent_ids":[Uuid::new_v4()]}),
    ] {
        expect(
            json_request(
                &f.app,
                writer,
                Method::POST,
                &messages,
                denied,
                Some("denied-payload"),
            )
            .await,
            S::FORBIDDEN,
        )
        .await;
    }
    let denied = f
        .send(
            writer,
            Method::PUT,
            &format!("{root}/agent-dms/{}", agent.agent_id),
            Value::Null,
            S::FORBIDDEN,
        )
        .await;
    assert_eq!(denied["code"], "forbidden");
    expect(json_request(&f.app, writer, Method::POST, &format!("{messages}/upload-intents"), json!({"target":"append","expected_thread_epoch":1,"operation_id":"forbidden","content_type":"text/plain","declared_size_bytes":7,"sha256":"a".repeat(64)}), Some("forbidden")).await, S::FORBIDDEN).await;
    f.send(
        writer,
        Method::DELETE,
        &format!("{root}/attachments/{attachment}?expected_revision=1"),
        Value::Null,
        S::FORBIDDEN,
    )
    .await;
    let edit_body = json!({"expected_revision":1,"body":"Changed, keep the file","mentioned_account_ids":[member_id]});
    let edit = || {
        json_request(
            &f.app,
            writer,
            Method::PATCH,
            &prior,
            edit_body.clone(),
            Some("demoted-edit"),
        )
    };
    assert_eq!(expect(edit().await, S::OK).await["revision"], 2);
    assert_eq!(expect(edit().await, S::OK).await["revision"], 2);
    let files = f
        .send(
            writer,
            Method::GET,
            &format!("{prior}/attachments"),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(files[0]["id"], json!(attachment));
    assert_eq!(files[0]["available"], true);
    f.send(
        writer,
        Method::DELETE,
        &format!("{prior}?expected_revision=2"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let files = f
        .send(
            writer,
            Method::GET,
            &format!("{prior}/attachments"),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(files[0]["available"], false);
    let guard: (i64, bool, bool) = sqlx::query_as(
        "SELECT consecutive,paused,warning_emitted FROM guard_counters WHERE channel_id = $1",
    )
    .bind(public)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(guard, (8, true, true));

    f.send(owner, Method::PATCH, &path, json!({"action":"update","expected_revision":1,"name":"Writers","posting_policy":"writers_only"}), S::OK).await;
    expect(post().await, S::FORBIDDEN).await;
    expect(edit().await, S::FORBIDDEN).await;
    f.send(
        member,
        Method::POST,
        &messages,
        text("Writer accepted"),
        S::CREATED,
    )
    .await;
    f.send(owner, Method::PATCH, &path, json!({"action":"update","expected_revision":2,"name":"Managers","posting_policy":"managers_only"}), S::OK).await;
    for (method, route, body) in [
        (
            Method::POST,
            messages.clone(),
            text("Stale Channel manager"),
        ),
        (
            Method::PATCH,
            path.clone(),
            json!({"action":"archive","expected_revision":3}),
        ),
        (
            Method::POST,
            format!("{path}/reset-thread"),
            json!({"expected_thread_epoch":1}),
        ),
    ] {
        f.send(writer, method, &route, body, S::FORBIDDEN).await;
    }
    expect(
        json_request(
            &f.app,
            writer,
            Method::POST,
            &format!("{path}/loop-guard/resume"),
            Value::Null,
            Some("denied-resume"),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    expect(
        json_request(
            &f.app,
            writer,
            Method::POST,
            &format!("{root}/cards/{}/comments", card.id),
            json!({"expected_revision":card.revision,"body":"Not a Channel"}),
            Some("forbidden-comment"),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;

    let Credential::Browser(owner_browser) = owner else {
        unreachable!()
    };
    let pat = expect(call(&f.app, Method::POST, &format!("{BROWSER}/pats"), json!({
        "organization_id": f.scope.organization_id, "workspaces":[{"workspace_id":f.scope.workspace_id,"scope":"read"}],
        "label":"Read-only", "surface":"all",
    }), Some(owner_browser)).await, S::CREATED).await;
    let pat = Credential::Bearer(pat["token"].as_str().unwrap());
    let machine_private = format!("{}/channels/{private}/messages", f.root(MACHINE));
    f.send(
        pat,
        Method::POST,
        &machine_private,
        text("PAT cannot chat"),
        S::FORBIDDEN,
    )
    .await;

    f.suspend().await;
    let forbidden = expect(post().await, S::FORBIDDEN).await;
    assert_eq!(forbidden["code"], "forbidden");
    let private_messages = format!("{}/messages", route(private));
    let suspended = f
        .send(
            writer,
            Method::POST,
            &private_messages,
            text("Authorized but suspended"),
            S::FORBIDDEN,
        )
        .await;
    assert_eq!(suspended["code"], "organization_suspended");
    let denied_delete = f
        .send(
            writer,
            Method::DELETE,
            &format!(
                "{private_messages}/{}?expected_revision=1",
                uid(&suspended_delete["id"])
            ),
            Value::Null,
            S::FORBIDDEN,
        )
        .await;
    assert_eq!(denied_delete["code"], "organization_suspended");
    let deleted = f
        .send(
            writer,
            Method::DELETE,
            &format!("{msg_path}?expected_revision=1"),
            Value::Null,
            S::FORBIDDEN,
        )
        .await;
    assert_eq!(deleted["code"], "forbidden");
}

#[tokio::test]
async fn viewer_attachment_request_is_forbidden_without_a_payload_store() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let (viewer_id, viewer) = f.person("viewer-no-files@example.test", "viewer").await;
    f.local_role(viewer_id, Some(WorkspaceRole::Viewer)).await;
    let owner = f.owner_browser().await;
    let channel = f
        .post_channel(Credential::Browser(&owner), "public", "Discussion")
        .await;
    let messages = format!("{}/channels/{channel}/messages", f.root(BROWSER));
    let response = expect(
        json_request(
            &f.app,
            Credential::Browser(&viewer),
            Method::POST,
            &messages,
            json!({"expected_thread_epoch":1,"body":"Denied","upload_intent_ids":[Uuid::new_v4()]}),
            Some("forbidden-without-store"),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    assert_eq!(response["code"], "forbidden");
}

const TRANSPORT: Credential<'static> = Credential::Bearer("test-channel-hints");

async fn reserve(f: &Fixture, browser: &Browser, workspace: Uuid) -> Value {
    let req = Request::post("/internal/ws/auth")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, "Bearer test-channel-hints")
        .header(header::ORIGIN, crate::common::auth::ORIGIN)
        .header(header::COOKIE, &browser.cookie)
        .body(Body::from(
            json!({"kind":"browser","workspace_id":workspace}).to_string(),
        ))
        .unwrap();
    expect(f.app.clone().oneshot(req).await.unwrap(), S::OK).await
}

async fn lifecycle(f: &Fixture, carrier: &Value, event: &str) {
    f.send(
        TRANSPORT,
        Method::POST,
        "/internal/ws/event",
        json!({"carrier":carrier,"event":{"type":event}}),
        S::NO_CONTENT,
    )
    .await;
}

fn drain(pushes: &mut tokio::sync::mpsc::UnboundedReceiver<Value>) -> Vec<Value> {
    std::iter::from_fn(|| pushes.try_recv().ok()).collect()
}

async fn expect_presence(
    pushes: &mut tokio::sync::mpsc::UnboundedReceiver<Value>,
    workspaces: &[Uuid],
) {
    let mut payloads = Vec::new();
    for _ in workspaces {
        payloads.push(
            tokio::time::timeout(std::time::Duration::from_secs(5), pushes.recv())
                .await
                .expect("committed presence hint must arrive")
                .unwrap(),
        );
    }
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), pushes.recv())
            .await
            .is_err(),
        "unexpected extra presence hint"
    );
    for workspace in workspaces {
        assert_eq!(
            payloads
                .iter()
                .filter(|body| body["workspace_id"] == json!(workspace)
                    && body["hint"] == json!({"scope":"workspace"}))
                .count(),
            1,
            "{payloads:?}"
        );
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn roster_presence_and_private_hints_follow_committed_carrier_edges() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gateway = format!("http://{}", listener.local_addr().unwrap());
    let (send, mut pushes) = tokio::sync::mpsc::unbounded_channel();
    let first_push_gate = std::sync::Arc::new(tokio::sync::Notify::new());
    let gate = first_push_gate.clone();
    let first = std::sync::atomic::AtomicBool::new(true);
    let first = std::sync::Arc::new(first);
    let callbacks = Router::new()
        .route(
            "/internal/ws/push",
            post(move |Json(body): Json<Value>| {
                let send = send.clone();
                let gate = gate.clone();
                let wait = first.swap(false, std::sync::atomic::Ordering::Relaxed);
                async move {
                    if wait {
                        gate.notified().await;
                    }
                    send.send(body).unwrap();
                    S::OK
                }
            }),
        )
        .route("/internal/ws/kick", post(|| async { S::OK }));
    let server = tokio::spawn(async move {
        axum::serve(listener, callbacks).await.unwrap();
    });
    let f = fixture(url, pool, Some(gateway)).await;
    let owner = f.owner_browser().await;
    let (viewer_id, viewer) = f.person("online-viewer@example.test", "viewer").await;
    let (admin_id, admin) = f.person("online-admin@example.test", "admin").await;
    let (inactive_id, _) = f.person("inactive-roster@example.test", "member").await;
    f.local_role(viewer_id, Some(WorkspaceRole::Viewer)).await;
    f.local_role(inactive_id, Some(WorkspaceRole::Member)).await;
    sqlx::query("UPDATE accounts SET status = 'disabled' WHERE id = $1")
        .bind(inactive_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let (baseline_id, _) = f.person("not-rostered@example.test", "member").await;
    let first_ws = f.scope.workspace_id;
    let second_ws = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO workspaces (organization_id, id, name) VALUES ($1, $2, 'Another Workspace')",
    )
    .bind(f.scope.organization_id)
    .bind(second_ws)
    .execute(&f.pool)
    .await
    .unwrap();
    let root = f.root(BROWSER);
    let roster = format!("{root}/members");
    let who = Credential::Browser(&owner);
    let viewer_auth = Credential::Browser(&viewer);
    let prefs = format!("{BROWSER}/notification-preferences");
    let get_roster = || f.send(who, Method::GET, &roster, Value::Null, S::OK);
    let initial = get_roster().await;
    let members = initial["members"].as_array().unwrap();
    assert_eq!(members.len(), 3);
    for row in members {
        assert!(row.as_object().unwrap().keys().all(|key| matches!(
            key.as_str(),
            "account_id" | "display_name" | "presence" | "principal_id" | "avatar_url"
        )));
        assert!(row["display_name"].is_string());
        assert_eq!(row["presence"], "offline");
        assert_ne!(row["account_id"], json!(baseline_id));
        assert_ne!(row["account_id"], json!(inactive_id));
    }
    let non_admin = f
        .send(viewer_auth, Method::GET, &roster, Value::Null, S::OK)
        .await;
    let principal: Uuid = sqlx::query_scalar("SELECT p.id FROM principals p JOIN members m ON (m.organization_id,m.workspace_id,m.id) = (p.organization_id,p.workspace_id,p.member_id) WHERE (m.organization_id,m.workspace_id,m.account_id)=($1,$2,$3)")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(viewer_id)
        .fetch_one(&f.pool).await.unwrap();
    let projection = non_admin["members"].as_array().unwrap();
    let viewer_row = projection
        .iter()
        .find(|row| row["account_id"] == json!(viewer_id))
        .unwrap();
    assert_eq!(viewer_row["principal_id"], json!(principal));
    let admin_row = projection
        .iter()
        .find(|row| row["account_id"] == json!(admin_id))
        .unwrap();
    assert!(admin_row.get("principal_id").is_none());
    let page = f
        .send(
            viewer_auth,
            Method::GET,
            &format!("{roster}?limit=1"),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(page["members"][0], members[0]);
    assert_eq!(page["next_cursor"], members[0]["account_id"]);
    let rest = f
        .send(
            viewer_auth,
            Method::GET,
            &format!("{roster}?limit=2&cursor={}", uid(&page["next_cursor"])),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(rest["members"], json!(&members[1..]));
    assert_eq!(rest["next_cursor"], Value::Null);
    f.send(
        viewer_auth,
        Method::GET,
        &format!("{roster}?limit=101"),
        Value::Null,
        S::BAD_REQUEST,
    )
    .await;
    assert_eq!(
        f.send(viewer_auth, Method::GET, &prefs, Value::Null, S::OK)
            .await["appear_offline"],
        false
    );

    let owner_carrier = reserve(&f, &owner, first_ws).await;
    let admin_carrier = reserve(&f, &admin, first_ws).await;
    let tab1 = reserve(&f, &viewer, first_ws).await;
    let tab2 = reserve(&f, &viewer, first_ws).await;
    expect_presence(&mut pushes, &[]).await;
    tokio::time::timeout(
        std::time::Duration::from_secs(3),
        lifecycle(&f, &owner_carrier, "ws_open"),
    )
    .await
    .expect("WsOpen must not wait for presence callbacks");
    first_push_gate.notify_one();
    expect_presence(&mut pushes, &[first_ws]).await;
    lifecycle(&f, &admin_carrier, "ws_open").await;
    expect_presence(&mut pushes, &[first_ws]).await;
    lifecycle(&f, &tab1, "ws_open").await;
    expect_presence(&mut pushes, &[first_ws]).await;
    lifecycle(&f, &tab2, "ws_open").await;
    lifecycle(&f, &tab2, "ws_open").await;
    lifecycle(&f, &tab1, "ws_closed").await;
    lifecycle(&f, &tab1, "ws_closed").await;
    expect_presence(&mut pushes, &[]).await;
    let row_presence = |body: Value, account: Uuid| {
        body["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["account_id"] == json!(account))
            .unwrap()["presence"]
            .clone()
    };
    assert_eq!(row_presence(get_roster().await, viewer_id), "online");
    assert_eq!(row_presence(get_roster().await, admin_id), "online");

    let dm = f.human_dm(&viewer, f.owner).await;
    let mut dm_hints = drain(&mut pushes);
    assert_eq!(dm_hints.len(), 1);
    assert_eq!(dm_hints.pop().unwrap()["hint"], json!({"scope":"channels"}));
    let message_path = format!("{root}/channels/{}/messages", uid(&dm["id"]));
    f.send(
        viewer_auth,
        Method::POST,
        &message_path,
        text("Only these two participants"),
        S::CREATED,
    )
    .await;
    let dm_hints = drain(&mut pushes);
    assert_eq!(dm_hints.len(), 2);
    assert_eq!(dm_hints[0]["hint"], json!({"scope":"channels"}));
    assert_eq!(dm_hints[1]["hint"], json!({"scope":"inbox"}));
    for (index, mut expected) in [
        vec![
            owner_carrier["epoch"].as_i64().unwrap(),
            tab2["epoch"].as_i64().unwrap(),
        ],
        vec![owner_carrier["epoch"].as_i64().unwrap()],
    ]
    .into_iter()
    .enumerate()
    {
        let mut actual: Vec<i64> =
            serde_json::from_value(dm_hints[index]["epochs"].clone()).unwrap();
        actual.sort_unstable();
        expected.sort_unstable();
        assert_eq!(actual, expected);
    }

    let second_owner = reserve(&f, &owner, second_ws).await;
    let second_tab = reserve(&f, &viewer, second_ws).await;
    for carrier in [&second_owner, &second_tab] {
        lifecycle(&f, carrier, "ws_open").await;
        expect_presence(&mut pushes, &[second_ws]).await;
    }
    let patch = |body| f.send(viewer_auth, Method::PATCH, &prefs, body, S::OK);
    assert_eq!(
        patch(json!({"appear_offline":true})).await["appear_offline"],
        true
    );
    expect_presence(&mut pushes, &[first_ws, second_ws]).await;
    assert_eq!(row_presence(get_roster().await, viewer_id), "offline");
    assert_eq!(
        patch(json!({"push_update":true})).await["appear_offline"],
        true
    );
    patch(json!({"appear_offline":true})).await;
    expect_presence(&mut pushes, &[]).await;
    lifecycle(&f, &tab2, "ws_closed").await;
    let invisible_tab = reserve(&f, &viewer, first_ws).await;
    lifecycle(&f, &invisible_tab, "ws_open").await;
    expect_presence(&mut pushes, &[]).await;
    patch(json!({"appear_offline":false})).await;
    expect_presence(&mut pushes, &[first_ws, second_ws]).await;
    assert_eq!(row_presence(get_roster().await, viewer_id), "online");

    // Due-job expiry and reaping share the same edge as a close. The expired socket itself cannot receive it.
    sqlx::query("UPDATE ws_connections SET authority_expires_at = statement_timestamp() - interval '1 minute' WHERE connection_epoch = $1")
        .bind(invisible_tab["epoch"].as_i64().unwrap()).execute(&f.pool).await.unwrap();
    f.jobs.run_due_jobs(None).await.unwrap();
    expect_presence(&mut pushes, &[first_ws]).await;
    lifecycle(&f, &invisible_tab, "ws_closed").await;
    expect_presence(&mut pushes, &[]).await;
    assert_eq!(row_presence(get_roster().await, viewer_id), "offline");

    // Concurrent tab transitions serialize on the account: only the first open and last close
    // emit an invalidation. Removing that member then kicks only the first Workspace's carrier.
    let a = reserve(&f, &viewer, first_ws).await;
    let b = reserve(&f, &viewer, first_ws).await;
    tokio::join!(lifecycle(&f, &a, "ws_open"), lifecycle(&f, &b, "ws_open"));
    expect_presence(&mut pushes, &[first_ws]).await;
    tokio::join!(
        lifecycle(&f, &a, "ws_closed"),
        lifecycle(&f, &b, "ws_closed")
    );
    expect_presence(&mut pushes, &[first_ws]).await;
    assert_eq!(row_presence(get_roster().await, viewer_id), "offline");
    let removed = reserve(&f, &viewer, first_ws).await;
    lifecycle(&f, &removed, "ws_open").await;
    expect_presence(&mut pushes, &[first_ws]).await;
    f.local_role(viewer_id, None).await;
    expect_presence(&mut pushes, &[first_ws]).await;
    lifecycle(&f, &removed, "ws_closed").await;
    expect_presence(&mut pushes, &[]).await;
    assert!(
        !get_roster().await["members"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["account_id"] == json!(viewer_id))
    );

    // Logout of one session closes its last visible carrier in the other Workspace only.
    f.send(
        viewer_auth,
        Method::DELETE,
        &format!("{BROWSER}/auth/session"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    expect_presence(&mut pushes, &[second_ws]).await;
    lifecycle(&f, &second_tab, "ws_closed").await;
    expect_presence(&mut pushes, &[]).await;

    // Maintenance prunes the session and emits the edge once, even when its carrier has no
    // authority deadline to promote beforehand.
    sqlx::query(
        "UPDATE bff_sessions SET expires_at = statement_timestamp() - interval '1 minute'
        WHERE id = (SELECT bff_session_id FROM ws_connections WHERE connection_epoch = $1)",
    )
    .bind(admin_carrier["epoch"].as_i64().unwrap())
    .execute(&f.pool)
    .await
    .unwrap();
    f.jobs.run_maintenance(None).await.unwrap();
    expect_presence(&mut pushes, &[first_ws]).await;
    assert_eq!(row_presence(get_roster().await, admin_id), "offline");
    lifecycle(&f, &admin_carrier, "ws_closed").await;
    expect_presence(&mut pushes, &[]).await;
    server.abort();
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one timeline verifies both history directions and detail recovery"
)]
async fn summary_relationship_overflow_preserves_the_row_and_advances_history() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let browser = f.owner_browser().await;
    let own = Credential::Browser(&browser);
    let channel = f.post_channel(own, "private", "Metadata overflow").await;
    let board = f.board().await;
    let title = "界".repeat(512);
    assert!(matches!(
        f.card(f.owner, board, &format!("{title}界"), (None, None))
            .await,
        Err(KanbanError::Invalid(_))
    ));
    let template = f.card(f.owner, board, &title, (None, None)).await.unwrap();
    let cards = escaped_title_cards(&f, template.id).await;
    let root = format!("{}/channels/{channel}/messages", f.root(BROWSER));
    let body = format!("{}界 continues", "x".repeat(8191));
    let first = write_linked_message(&f, own, &root, &body, &cards).await;
    let second = f
        .send(own, Method::POST, &root, text("second"), S::CREATED)
        .await;
    assert!(matches!(
        f.card(
            f.owner,
            board,
            "Over the link cap",
            (Some(channel), Some(first))
        )
        .await,
        Err(KanbanError::Invalid("too many linked Cards"))
    ));
    let latest = f
        .send(
            own,
            Method::GET,
            &format!("{root}?limit=1"),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(latest["messages"][0]["id"], second["id"]);
    assert_eq!(latest["has_earlier"], true);
    assert_eq!(latest["has_more"], false);
    let seq = latest["messages"][0]["seq"].as_i64().unwrap();
    let page = f
        .send(
            own,
            Method::GET,
            &format!("{root}?limit=1&before_seq={seq}"),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(page["has_earlier"], false);
    assert_eq!(page["has_more"], false);
    assert_eq!(page["messages"][0]["id"], json!(first));
    assert_eq!(page["messages"][0]["metadata_truncated"], true);
    assert_eq!(page["messages"][0]["body"], &body[..8191]);
    assert_eq!(page["messages"][0]["body_bytes"], body.len());
    assert_eq!(page["messages"][0]["body_truncated"], true);
    assert_eq!(page["messages"][0]["linked_cards"], json!([]));
    let after = page["messages"][0]["seq"].as_i64().unwrap();
    let next = f
        .send(
            own,
            Method::GET,
            &format!("{root}?after_seq={after}"),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(next["messages"][0]["id"], second["id"]);
    assert!(next["messages"][0].get("metadata_truncated").is_none());
    assert!(next["next_after_seq"].is_null());
    let detail = format!("{root}/{first}");
    let response = json_request(
        &f.app,
        own,
        Method::GET,
        &format!("{detail}?expected_revision=1"),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(response.status(), S::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["body"], body);
    assert_eq!(value["linked_cards"].as_array().unwrap().len(), cards.len());
    assert_eq!(value["linked_cards"][0]["title"], "\u{1}".repeat(512));
    let stale = f
        .send(
            own,
            Method::GET,
            &format!("{detail}?expected_revision=2"),
            Value::Null,
            S::CONFLICT,
        )
        .await;
    assert_eq!(stale["code"], "revision_conflict");
    let (account, outsider) = f.person("hidden-detail@example.test", "member").await;
    f.local_role(account, Some(WorkspaceRole::Member)).await;
    f.send(
        Credential::Browser(&outsider),
        Method::GET,
        &format!("{detail}?expected_revision=2"),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
}

async fn escaped_title_cards(f: &Fixture, template: Uuid) -> Vec<Uuid> {
    let cards = sqlx::query_scalar("INSERT INTO cards (organization_id,workspace_id,id,board_id,column_id,card_number,title,position)
        SELECT organization_id,workspace_id,gen_random_uuid(),board_id,column_id,n,repeat(chr(1),512),n
        FROM cards CROSS JOIN generate_series(2,769) AS n WHERE id=$1 RETURNING id")
        .bind(template).fetch_all(&f.pool).await.unwrap();
    sqlx::query("UPDATE workspaces SET last_card_number=769 WHERE id=$1")
        .bind(f.scope.workspace_id)
        .execute(&f.pool)
        .await
        .unwrap();
    cards
}

async fn write_linked_message(
    f: &Fixture,
    caller: Credential<'_>,
    path: &str,
    body: &str,
    cards: &[Uuid],
) -> Uuid {
    let response = json_request(
        &f.app,
        caller,
        Method::POST,
        path,
        json!({"body":body,"expected_thread_epoch":1,"card_ids":cards}),
        None,
    )
    .await;
    assert_eq!(response.status(), S::CREATED);
    let bytes = axum::body::to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    let created: Value = serde_json::from_slice(&bytes).unwrap();
    uid(&created["id"])
}

#[tokio::test]
async fn channel_history_bounds_settings_and_defers_wide_mentions() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, pool, None).await;
    let owner = f.owner_browser().await;
    let own = Credential::Browser(&owner);
    let channels = format!("{}/channels", f.root(BROWSER));
    let name = "界".repeat(128);
    let topic = "\u{1}".repeat(4096);
    let created = f
        .send(
            own,
            Method::POST,
            &channels,
            json!({"kind":"public","name":name,"topic":topic}),
            S::CREATED,
        )
        .await;
    let channel = uid(&created["id"]);
    let path = format!("{channels}/{channel}");
    let messages = format!("{path}/messages");
    let empty = f
        .send(own, Method::GET, &messages, Value::Null, S::OK)
        .await;
    assert_eq!(empty["channel"]["name"], name);
    assert_eq!(empty["channel"]["topic"], topic);
    assert_eq!(empty["messages"], json!([]));
    for (name, topic) in [
        ("界".repeat(129), String::new()),
        (name.clone(), "界".repeat(4097)),
    ] {
        f.send(
            own,
            Method::POST,
            &channels,
            json!({"kind":"public","name":name,"topic":topic}),
            S::BAD_REQUEST,
        )
        .await;
        f.send(
            own,
            Method::PATCH,
            &path,
            json!({"action":"update","name":name,"topic":topic,"expected_revision":1}),
            S::BAD_REQUEST,
        )
        .await;
    }
    for body in ["First", "Second"] {
        f.send(own, Method::POST, &messages, text(body), S::CREATED)
            .await;
    }
    sqlx::query("UPDATE channel_messages SET mentioned_agent_ids=ARRAY(SELECT gen_random_uuid() FROM generate_series(1,30000)) WHERE channel_id=$1")
        .bind(channel).execute(&f.pool).await.unwrap();
    let mut after = 0;
    for (seq, body) in [(1, "First"), (2, "Second")] {
        let response = json_request(
            &f.app,
            own,
            Method::GET,
            &format!("{messages}?limit=100&after_seq={after}"),
            Value::Null,
            None,
        )
        .await;
        assert_eq!(response.status(), S::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 2 * 1024 * 1024)
            .await
            .unwrap();
        let page: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(page["channel"]["topic"], topic);
        assert_eq!(page["messages"].as_array().unwrap().len(), 1);
        let row = &page["messages"][0];
        assert_eq!(row["seq"], seq);
        assert_eq!(row["body"], body);
        assert_eq!(row["mentioned_agent_ids"].as_array().unwrap().len(), 30_000);
        assert!(row.get("metadata_truncated").is_none());
        assert_eq!(page["next_after_seq"].as_i64(), (seq == 1).then_some(seq));
        after = seq;
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise both windows and unmetered operations in one fixture"
)]
async fn viewer_posting_limit_counts_committed_text_writes_across_conversations() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let disabled = fixture(url.clone(), pool.clone(), None).await;
    let (id, viewer) = disabled
        .person("limited-viewer@example.test", "viewer")
        .await;
    disabled.local_role(id, Some(WorkspaceRole::Viewer)).await;
    let owner = disabled.owner_browser().await;
    let default = disabled
        .post_channel(Credential::Browser(&owner), "public", "Rate test")
        .await;
    let dm = uid(&disabled.human_dm(&viewer, disabled.owner).await["id"]);
    let public = format!("{}/channels/{default}/messages", disabled.root(BROWSER));
    let private = format!("{}/channels/{dm}/messages", disabled.root(BROWSER));
    let post = |app, path, body, key| {
        json_request(
            app,
            Credential::Browser(&viewer),
            Method::POST,
            path,
            body,
            key,
        )
    };
    expect(
        post(&disabled.app, &public, text("Unmetered"), None).await,
        S::CREATED,
    )
    .await;
    let counts = || {
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT minute_count,hour_count FROM viewer_posting_rate_limits WHERE account_id=$1",
        )
        .bind(id)
        .fetch_optional(&pool)
    };
    assert_eq!(counts().await.unwrap(), None);
    let with_limit = |per_minute, per_hour| {
        server_fixture_with(
            url.clone(),
            pool.clone(),
            None,
            None,
            FileLimits::default(),
            "/",
            move |builder| {
                builder.with_viewer_posting_rate_limit(Some(
                    owlspace_server::ViewerPostingRateLimit {
                        per_minute,
                        per_hour,
                    },
                ))
            },
        )
    };
    let zero = with_limit(5, 0).await;
    assert_eq!(
        expect(
            post(&zero.app, &public, text("Blocked"), None).await,
            S::TOO_MANY_REQUESTS
        )
        .await["code"],
        "rate_limited"
    );
    assert_eq!(counts().await.unwrap(), None);
    let f = with_limit(2, 3).await;
    let send = || post(&f.app, &public, text("Metered"), Some("metered"));
    let created = expect(send().await, S::CREATED).await;
    assert_eq!(expect(send().await, S::CREATED).await["id"], created["id"]);
    expect(
        post(
            &f.app,
            &public,
            text("Conflicting content"),
            Some("metered"),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    assert_eq!(counts().await.unwrap(), Some((1, 1)));
    // Keep the active windows fixed until each explicit rollover, even if the
    // wall clock crosses a minute or hour while the requests are running.
    sqlx::query("UPDATE viewer_posting_rate_limits SET minute_start=minute_start+interval '1 day',hour_start=hour_start+interval '1 day' WHERE account_id=$1").bind(id).execute(&pool).await.unwrap();
    let edit = format!("{public}/{}", uid(&created["id"]));
    let who = Credential::Browser(&viewer);
    f.send(
        who,
        Method::PATCH,
        &edit,
        json!({"expected_revision":99,"body":"Stale edit rolls back the counter write"}),
        S::CONFLICT,
    )
    .await;
    assert_eq!(counts().await.unwrap(), Some((1, 1)));
    f.send(
        who,
        Method::PATCH,
        &edit,
        json!({"expected_revision":1,"body":"Updated"}),
        S::OK,
    )
    .await;
    let rejected = expect(
        post(&f.app, &private, text("Other conversation"), None).await,
        S::TOO_MANY_REQUESTS,
    )
    .await;
    assert_eq!(rejected["code"], "rate_limited");
    f.send(
        who,
        Method::DELETE,
        &format!("{edit}?expected_revision=2"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    f.send(
        who,
        Method::PUT,
        &format!("{}/channels/{default}/read-cursor", f.root(BROWSER)),
        json!({"last_read_message_seq":1}),
        S::OK,
    )
    .await;
    assert_eq!(counts().await.unwrap(), Some((2, 2)));
    sqlx::query("UPDATE viewer_posting_rate_limits SET minute_start=date_trunc('minute',clock_timestamp(),'UTC')-interval '1 minute' WHERE account_id=$1").bind(id).execute(&pool).await.unwrap();
    expect(
        post(&f.app, &private, text("Next minute"), None).await,
        S::CREATED,
    )
    .await;
    expect(
        post(&f.app, &public, text("Hour saturated"), None).await,
        S::TOO_MANY_REQUESTS,
    )
    .await;
    assert_eq!(counts().await.unwrap(), Some((1, 3)));
    let old_windows = || {
        sqlx::query("UPDATE viewer_posting_rate_limits SET hour_start=date_trunc('hour',clock_timestamp(),'UTC')-interval '2 hours',minute_start=date_trunc('minute',clock_timestamp(),'UTC')-interval '2 hours' WHERE account_id=$1").bind(id).execute(&pool)
    };
    old_windows().await.unwrap();
    expect(
        post(&f.app, &public, text("New hour"), None).await,
        S::CREATED,
    )
    .await;
    assert_eq!(counts().await.unwrap(), Some((1, 1)));
    old_windows().await.unwrap();
    f.jobs.run_maintenance(None).await.unwrap();
    assert_eq!(counts().await.unwrap(), None);
}
