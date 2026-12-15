use axum::{body::to_bytes, http::StatusCode as S};
use owlspace_server::config::S3Storage;
use owlspace_types::files::{SpaceFileUploadIntent, SpaceFileUploadTarget};
use sha2::{Digest as _, Sha256};

use super::{
    http::{Credential, MACHINE, json_request, raw_request, uid},
    *,
};
use crate::files::versity::Versity;

pub(super) async fn intent(
    f: &Fixture,
    auth: Credential<'_>,
    messages: &str,
    key: &str,
    media: (&str, &[u8]),
) -> SpaceFileUploadIntent {
    let (content_type, bytes) = media;
    let result = expect(json_request(&f.app, auth, Method::POST, &format!("{messages}/upload-intents"), json!({
        "target":"append","expected_thread_epoch":1,"operation_id":key,"content_type":content_type,
        "declared_size_bytes":bytes.len(),"sha256":hex::encode(Sha256::digest(bytes)),
    }), Some(key)).await, S::CREATED).await;
    serde_json::from_value(result).unwrap()
}

async fn publish(
    f: &Fixture,
    auth: Credential<'_>,
    messages: &str,
    key: &str,
    intent: Uuid,
) -> Value {
    let body = json!({"expected_thread_epoch":1,"body":"With a file","upload_intent_ids":[intent],"filenames":{intent.to_string():"evidence.png"}});
    expect(
        json_request(&f.app, auth, Method::POST, messages, body, Some(key)).await,
        S::CREATED,
    )
    .await
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn local_message_attachment_download_promotion_and_suspension_preserve_dm_privacy() {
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
    let own = Credential::Browser(&owner);
    let (_, admin) = f.person("admin@example.test", "admin").await;
    let admin = Credential::Browser(&admin);
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let dm = uid(&f.dm(&owner, agent.agent_id).await["id"]);
    let b = f.root(BROWSER);
    let messages = format!("{b}/channels/{dm}/messages");
    let bytes = b"Private attachment bytes";
    let uploaded = intent(&f, own, &messages, "first", ("text/plain", bytes)).await;
    let SpaceFileUploadTarget::Local { url } = uploaded.upload else {
        panic!("expected local upload");
    };
    let bad_channel = url.replace(&dm.to_string(), &Uuid::new_v4().to_string());
    for (path, status) in [
        (bad_channel.as_str(), S::NOT_FOUND),
        (url.as_str(), S::NO_CONTENT),
    ] {
        expect(
            raw_request(
                &f.app,
                own,
                Method::PUT,
                path,
                Body::from(bytes.as_slice()),
                Some("application/octet-stream"),
                None,
            )
            .await,
            status,
        )
        .await;
    }
    let written = publish(&f, own, &messages, "first", uploaded.intent_id).await;
    let retried = publish(&f, own, &messages, "first", uploaded.intent_id).await;
    assert_eq!(written["id"], retried["id"]);
    let message = uid(&written["id"]);
    let listing = format!("{messages}/{message}/attachments");
    let response = json_request(&f.app, own, Method::GET, &listing, Value::Null, None).await;
    assert!(response.headers().contains_key("x-owlspace-replay-cursor"));
    let attached = expect(response, S::OK).await;
    let id = uid(&attached[0]["id"]);
    let attachment = format!("{b}/attachments/{id}");
    assert_eq!(attached[0]["owner_kind"], "channel_message");
    assert_eq!(attached[0]["channel_id"], json!(dm));
    assert_eq!(attached[0]["message_id"], json!(message));
    assert_eq!(attached[0]["message_revision"], 1);
    assert_eq!(attached[0]["can_delete"], true);
    assert!(attached[0].get("comment_id").is_none());
    assert_eq!(
        f.send(own, Method::GET, &attachment, Value::Null, S::OK)
            .await,
        attached[0]
    );
    for path in [&attachment, &listing] {
        f.send(admin, Method::GET, path, Value::Null, S::NOT_FOUND)
            .await;
    }
    for action in ["download", "preview", "promote"] {
        let body = if action == "promote" {
            json!({"path":"leak","expected_revision":0,"operation_id":"denied"})
        } else {
            Value::Null
        };
        f.send(
            admin,
            Method::POST,
            &format!("{attachment}/{action}"),
            body,
            S::NOT_FOUND,
        )
        .await;
    }
    let org = format!("{BROWSER}/organizations/{}/usage", f.scope.organization_id);
    for usage in [format!("{b}/usage"), org] {
        assert_eq!(
            f.send(admin, Method::GET, &usage, Value::Null, S::OK).await["chat_files"]["used"],
            0
        );
        assert_eq!(
            f.send(own, Method::GET, &usage, Value::Null, S::OK).await["chat_files"]["used"],
            bytes.len()
        );
    }
    let signed = f
        .send(
            own,
            Method::POST,
            &format!("{attachment}/download"),
            Value::Null,
            S::OK,
        )
        .await;
    let response = json_request(
        &f.app,
        Credential::None,
        Method::GET,
        signed["url"].as_str().unwrap(),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(response.status(), S::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "application/octet-stream"
    );
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        response.headers()[header::X_CONTENT_TYPE_OPTIONS],
        "nosniff"
    );
    assert_eq!(
        to_bytes(response.into_body(), 1024).await.unwrap().as_ref(),
        bytes
    );
    f.send(
        own,
        Method::POST,
        &format!("{attachment}/preview"),
        Value::Null,
        S::BAD_REQUEST,
    )
    .await;
    f.send(
        own,
        Method::POST,
        &format!("{attachment}/promote"),
        json!({"path":"evidence/local.txt","expected_revision":0,"operation_id":"promote"}),
        S::OK,
    )
    .await;
    let reservation = intent(&f, own, &messages, "cancel", ("text/plain", bytes)).await;
    f.suspend().await;
    f.send(
        own,
        Method::DELETE,
        &format!("{messages}/upload-intents/{}", reservation.intent_id),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    f.send(
        admin,
        Method::DELETE,
        &format!("{attachment}?expected_revision=1"),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    let stale = f
        .send(
            own,
            Method::DELETE,
            &format!("{attachment}?expected_revision=2"),
            Value::Null,
            S::CONFLICT,
        )
        .await;
    assert_eq!(stale["current_revision"], 1);
    f.send(
        own,
        Method::DELETE,
        &format!("{attachment}?expected_revision=1"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let tombstones = f.send(own, Method::GET, &listing, Value::Null, S::OK).await;
    assert_eq!(tombstones[0]["id"], json!(id));
    assert_eq!(tombstones[0]["available"], false);
    assert_eq!(tombstones[0]["message_revision"], 2);
    f.send(
        own,
        Method::POST,
        &format!("{attachment}/download"),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    let usage = f
        .send(own, Method::GET, &format!("{b}/usage"), Value::Null, S::OK)
        .await;
    assert_eq!(usage["chat_files"]["used"], 0);
    assert_eq!(usage["chat_files"]["reserved"], 0);
    assert_eq!(usage["space_files"]["used"], bytes.len());
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn versity_s3_message_attachment_wiring() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let Versity {
        server,
        mut endpoint,
        bucket,
        client,
        access_key,
        secret_key,
    } = Versity::start().await;
    if endpoint.host_str() == Some("localhost") {
        endpoint.set_host(Some("127.0.0.1")).unwrap();
    }
    let storage = PayloadStorage::S3(S3Storage {
        endpoint: endpoint.clone(),
        bucket,
        region: "us-east-1".into(),
        access_key: secret(access_key),
        secret_key: secret(secret_key),
    });
    let f = server_fixture(url, pool, None, Some(storage), FileLimits::default(), "/").await;
    let owner = f.owner_browser().await;
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let dm = uid(&f.dm(&owner, agent.agent_id).await["id"]);
    let agent = Credential::Bearer(&agent.credential);
    let m = f.root(MACHINE);
    let messages = format!("{m}/channels/{dm}/messages");
    let media = "image/png";
    let bytes = b"\x89PNG\r\n\x1a\nchannel";
    let intent = intent(&f, agent, &messages, "s3-file", (media, bytes)).await;
    let SpaceFileUploadTarget::S3 {
        url,
        content_length,
        checksum_sha256,
    } = intent.upload
    else {
        panic!("expected signed S3 PUT");
    };
    client
        .put(url)
        .header("content-length", content_length)
        .header("x-amz-checksum-sha256", checksum_sha256)
        .body(bytes.as_slice())
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let message = uid(&publish(&f, agent, &messages, "s3-file", intent.intent_id).await["id"]);
    let attached = f
        .send(
            agent,
            Method::GET,
            &format!("{messages}/{message}/attachments"),
            Value::Null,
            S::OK,
        )
        .await;
    let attachment = format!("{m}/attachments/{}", uid(&attached[0]["id"]));
    // The Card-comment and Space File cases cover signed GET headers and response
    // payloads. Here verify that the channel's preview route reaches the S3 store.
    let result = f
        .send(
            agent,
            Method::POST,
            &format!("{attachment}/preview"),
            Value::Null,
            S::OK,
        )
        .await;
    let url = url::Url::parse(result["url"].as_str().unwrap()).unwrap();
    assert_eq!(url.origin(), endpoint.origin());
    assert_eq!(
        client
            .get(url)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .bytes()
            .await
            .unwrap()
            .as_ref(),
        bytes
    );
    f.send(
        agent,
        Method::POST,
        &format!("{attachment}/promote"),
        json!({"path":"evidence/s3.png","expected_revision":0,"operation_id":"s3-promote"}),
        S::OK,
    )
    .await;
    assert_eq!(
        f.send(
            agent,
            Method::GET,
            &format!("{m}/usage"),
            Value::Null,
            S::OK
        )
        .await["space_files"]["used"],
        bytes.len()
    );
    if let Some(server) = server {
        server.rm().await.unwrap();
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn workspace_attachment_pages_filter_discussion_acl_before_the_page_boundary() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let f = server_fixture(
        url.clone(),
        pool,
        None,
        Some(PayloadStorage::Local(dir.path().into())),
        FileLimits::default(),
        "/",
    )
    .await;
    let owner = f.owner_browser().await;
    let own = Credential::Browser(&owner);
    let (_, reader) = f.person("reader@example.test", "member").await;
    let read = Credential::Browser(&reader);
    let (peer, _) = f.person("peer@example.test", "member").await;
    f.local_role(
        peer,
        Some(owlspace_server::authority::WorkspaceRole::Member),
    )
    .await;
    let (_, agent) = f
        .agent(vec![AgentPermission::Read, AgentPermission::Write])
        .await;
    let public = f.post_channel(own, "public", "Visible").await;
    let private = f.post_channel(own, "private", "Private").await;
    let agent_dm = uid(&f.dm(&owner, agent.agent_id).await["id"]);
    let human_dm = uid(&f.human_dm(&owner, peer).await["id"]);
    let root = f.root(BROWSER);
    let board = f.board().await;
    let card = f
        .card(f.owner, board, "Card with attachment", (None, None))
        .await
        .unwrap();
    let comment = Uuid::new_v4();
    sqlx::query("INSERT INTO card_comments (organization_id, workspace_id, card_id, id, author_account_id, body)
        VALUES ($1, $2, $3, $4, $5, 'Comment with attachment')")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(card.id).bind(comment).bind(f.owner)
        .execute(&f.pool).await.unwrap();
    let at = time::OffsetDateTime::now_utc();
    // Use one timestamp to exercise the UUID tie-breaker. Hidden rows cover newest,
    // interleaved and last positions; the final visible page must not have a cursor.
    for (index, channel) in [
        (1, Some(human_dm)),
        (2, Some(public)),
        (3, Some(agent_dm)),
        (4, None),
        (5, Some(private)),
        (6, Some(public)),
    ] {
        let id = Uuid::from_u128(index);
        let message = if let Some(channel) = channel {
            let value = f
                .send(
                    own,
                    Method::POST,
                    &format!("{root}/channels/{channel}/messages"),
                    json!({"body":"Attachment owner","expected_thread_epoch":1}),
                    S::CREATED,
                )
                .await;
            Some(uid(&value["id"]))
        } else {
            None
        };
        sqlx::query("INSERT INTO attachments (organization_id, workspace_id, id, comment_id, message_id, storage_key,
            size_bytes, sha256, content_type, filename, created_at, deleted_at)
            VALUES ($1,$2,$3,$4,$5,$6,5,repeat('a',64),'text/plain','example.txt',$7,$8)")
            .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(id)
            .bind(channel.is_none().then_some(comment)).bind(message).bind(id.to_string())
            .bind(at).bind((index == 2).then_some(at)).execute(&f.pool).await.unwrap();
    }
    let path = format!("{root}/attachments");
    let mut next = None::<String>;
    for index in [6, 4, 2] {
        let path = next.as_ref().map_or_else(
            || format!("{path}?limit=1"),
            |cursor| format!("{path}?limit=1&cursor={cursor}"),
        );
        let page = f.send(read, Method::GET, &path, Value::Null, S::OK).await;
        let items = page["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["id"], json!(Uuid::from_u128(index)));
        assert_eq!(items[0]["available"], index != 2);
        next = page["next_cursor"].as_str().map(str::to_owned);
        assert_eq!(next.is_some(), index != 2);
    }
    let filtered = f
        .send(
            read,
            Method::GET,
            &format!("{path}?owner_kind=card_comment&limit=1"),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(filtered["items"][0]["comment_id"], json!(comment));
    assert!(filtered.get("next_cursor").is_none());
    let filtered = f
        .send(
            read,
            Method::GET,
            &format!("{path}?owner_kind=channel_message"),
            Value::Null,
            S::OK,
        )
        .await;
    assert_eq!(filtered["items"].as_array().unwrap().len(), 2);
    assert!(filtered.get("next_cursor").is_none());
    let all = f.send(own, Method::GET, &path, Value::Null, S::OK).await;
    let items = all["items"].as_array().unwrap();
    assert_eq!(items.len(), 6);
    let live = items
        .iter()
        .find(|item| item["id"] == json!(Uuid::from_u128(6)))
        .unwrap();
    assert_eq!(live["can_delete"], true);

    let disabled = fixture(url, f.pool.clone(), None).await;
    assert!(disabled.files.is_none());
    let owner = disabled.owner_browser().await;
    let caller = Credential::Browser(&owner);
    let saved = disabled
        .send(caller, Method::GET, &path, Value::Null, S::OK)
        .await;
    let items = saved["items"].as_array().unwrap();
    assert_eq!(items.len(), 6);
    assert!(items.iter().all(|item| item["can_delete"] == false));
    let live = items
        .iter()
        .find(|item| item["id"] == json!(Uuid::from_u128(6)))
        .unwrap();
    assert_eq!(live["available"], true);
    let response = json_request(
        &disabled.app,
        caller,
        Method::DELETE,
        &format!("{path}/{}?expected_revision=1", Uuid::from_u128(6)),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(response.status(), S::NOT_FOUND);
}
