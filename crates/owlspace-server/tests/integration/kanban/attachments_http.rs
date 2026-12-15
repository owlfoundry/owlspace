use axum::{
    body::{Body, to_bytes},
    http::{Method, StatusCode as S, header},
};
use owlspace_server::{
    config::{PayloadStorage, S3Storage},
    files::FileLimits,
};
use owlspace_types::files::{SpaceFileUploadIntent, SpaceFileUploadTarget};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use url::Url;
use uuid::Uuid;

use super::{
    Fixture,
    http::{Credential, MACHINE, add_board, add_card, json_request, request, send, uid},
    server_fixture, server_fixture_with_limits,
};
use crate::{
    common::{
        self,
        auth::{BROWSER, expect, secret},
    },
    files::versity::Versity,
};

async fn upload(
    f: &Fixture,
    auth: Credential<'_>,
    card: &str,
    binding: &Value,
    key: &str,
    operation: &str,
    media: (&str, &[u8]),
) -> SpaceFileUploadIntent {
    let (content_type, bytes) = media;
    let response = json_request(&f.app, auth, Method::POST, &format!("{card}/comments/upload-intents"), json!({
        "expected_revision":binding["revision"], "comment_id":binding["comment_id"], "operation_id":operation,
        "content_type":content_type, "declared_size_bytes":bytes.len(), "sha256":hex::encode(Sha256::digest(bytes)),
    }), Some(key)).await;
    serde_json::from_value(expect(response, S::CREATED).await).unwrap()
}

async fn comment(
    f: &Fixture,
    auth: Credential<'_>,
    card: &str,
    revision: &Value,
    key: &str,
    intent: Uuid,
    filename: &str,
) -> Value {
    expect(json_request(&f.app, auth, Method::POST, &format!("{card}/comments"), json!({
        "expected_revision":revision,"body":"Attachment", "upload_intent_ids":[intent], "filenames":{intent.to_string():filename},
    }), Some(key)).await, S::CREATED).await
}

async fn list(f: &Fixture, auth: Credential<'_>, card: &str, comment: &Value) -> Value {
    send(
        &f.app,
        auth,
        Method::GET,
        &format!("{card}/comments/{}/attachments", uid(comment)),
        Value::Null,
        S::OK,
    )
    .await
}

async fn stage_local(
    f: &Fixture,
    auth: Credential<'_>,
    path: &str,
    bytes: &'static [u8],
    status: S,
) {
    expect(
        request(
            &f.app,
            auth,
            Method::PUT,
            path,
            Body::from(bytes),
            Some("application/octet-stream"),
            None,
        )
        .await,
        status,
    )
    .await;
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn http_local_comment_upload_edit_download_promote_delete_and_usage() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let local = tempfile::tempdir().unwrap();
    let (f, _) = server_fixture_with_limits(
        url,
        pool,
        Some(PayloadStorage::Local(local.path().into())),
        FileLimits {
            chat_retention: Some(time::Duration::days(1)),
            ..FileLimits::default()
        },
    )
    .await;
    let browser = f.owner_browser().await;
    let browser_auth = Credential::Browser(&browser);
    let pat = f.write_pat(&browser).await;
    let pat = Credential::Bearer(&pat);
    let m = f.root(MACHINE);
    let b = f.root(BROWSER);
    let board = uid(&add_board(&f, browser_auth, &b, "Documents").await["id"]);
    let card = add_card(&f, pat, &m, board, "Document").await;
    let other = add_card(&f, pat, &m, board, "Other card").await;
    let card_m = format!("{m}/cards/{}", card["card_number"]);
    let card_b = format!("{b}/cards/{}", uid(&card["id"]));
    let other_m = format!("{m}/cards/{}", uid(&other["id"]));
    let bytes = b"<html>download as a file only</html>";
    let intent = upload(
        &f,
        pat,
        &card_m,
        &card,
        "file-comment",
        "local-file",
        ("text/html", bytes),
    )
    .await;
    let SpaceFileUploadTarget::Local { url } = intent.upload else {
        panic!("expected local PUT")
    };
    stage_local(
        &f,
        pat,
        &format!(
            "{other_m}/comments/upload-intents/{}/content",
            intent.intent_id
        ),
        bytes,
        S::NOT_FOUND,
    )
    .await;
    send(
        &f.app,
        pat,
        Method::DELETE,
        &format!("{other_m}/comments/upload-intents/{}", intent.intent_id),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    stage_local(
        &f,
        pat,
        &format!(
            "{m}/space-files/upload-intents/{}/content",
            intent.intent_id
        ),
        bytes,
        S::NOT_FOUND,
    )
    .await;
    stage_local(&f, pat, &url, bytes, S::NO_CONTENT).await;
    let wrong = json_request(&f.app, pat, Method::POST, &format!("{card_m}/comments"), json!({"expected_revision":card["revision"],"body":"Must not persist","upload_intent_ids":[intent.intent_id]}), Some("wrong-operation")).await;
    assert_eq!(wrong.status(), S::CONFLICT);
    let comments = send(
        &f.app,
        pat,
        Method::GET,
        &format!("{card_m}/comments"),
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(comments, json!({"items":[],"next_cursor":null}));
    let comment = comment(
        &f,
        pat,
        &card_m,
        &card["revision"],
        "file-comment",
        intent.intent_id,
        "test.html",
    )
    .await;
    let listing = list(&f, browser_auth, &card_b, &comment["id"]).await;
    assert_eq!(listing.as_array().unwrap().len(), 1);
    let id = uid(&listing[0]["id"]);
    let details_path = format!("{b}/attachments/{id}");
    let meta = send(
        &f.app,
        browser_auth,
        Method::GET,
        &details_path,
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(meta["filename"], "test.html");
    let issued = send(
        &f.app,
        browser_auth,
        Method::POST,
        &format!("{details_path}/download"),
        Value::Null,
        S::OK,
    )
    .await;
    // Token is a cookieless capability. The payload content type never reaches the app origin.
    let response = json_request(
        &f.app,
        Credential::Anonymous,
        Method::GET,
        issued["url"].as_str().unwrap(),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(response.status(), S::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "application/octet-stream"
    );
    assert_eq!(
        response.headers()[header::X_CONTENT_TYPE_OPTIONS],
        "nosniff"
    );
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert!(
        response.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("attachment;")
    );
    assert_eq!(
        to_bytes(response.into_body(), 1024).await.unwrap(),
        bytes.as_slice()
    );
    send(
        &f.app,
        browser_auth,
        Method::POST,
        &format!("{details_path}/preview"),
        Value::Null,
        S::BAD_REQUEST,
    )
    .await;
    let promoted = send(
        &f.app,
        pat,
        Method::POST,
        &format!("{m}/attachments/{id}/promote"),
        json!({"path":"results/file.html","expected_revision":0,"operation_id":"promote-local"}),
        S::OK,
    )
    .await;
    assert_eq!(promoted["sha256"], hex::encode(Sha256::digest(bytes)));
    let usage = send(
        &f.app,
        browser_auth,
        Method::GET,
        &format!("{b}/usage"),
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(usage["space_files"]["used"], bytes.len());
    assert_eq!(usage["chat_files"]["used"], bytes.len());
    assert_eq!(usage["chat_files"]["reserved"], 0);
    let second = b"new version of discussion";
    let binding = json!({"comment_id":comment["id"],"revision":comment["revision"]});
    let intent = upload(
        &f,
        pat,
        &card_m,
        &binding,
        "edit-comment",
        "local-edit",
        ("text/plain", second),
    )
    .await;
    let SpaceFileUploadTarget::Local { url } = intent.upload else {
        panic!("expected local PUT")
    };
    stage_local(&f, pat, &url, second, S::NO_CONTENT).await;
    let comment_path = format!("{card_m}/comments/{}", uid(&comment["id"]));
    let edited = expect(json_request(&f.app, pat, Method::PATCH, &comment_path, json!({"expected_revision":comment["revision"],"body":"Edited","upload_intent_ids":[intent.intent_id]}), Some("edit-comment")).await, S::OK).await;
    assert_eq!(
        list(&f, pat, &card_m, &edited["id"])
            .await
            .as_array()
            .unwrap()
            .len(),
        2
    );
    f.suspend().await;
    send(
        &f.app,
        browser_auth,
        Method::DELETE,
        &format!("{details_path}?expected_revision={}", edited["revision"]),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let tombstone = send(
        &f.app,
        browser_auth,
        Method::GET,
        &details_path,
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(tombstone["available"], false);
    assert_eq!(tombstone["can_delete"], false);
    let rows = list(&f, browser_auth, &card_b, &edited["id"]).await;
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert!(rows.as_array().unwrap().contains(&tombstone));
    let available = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["available"] == true)
        .unwrap();
    assert_eq!(available["can_delete"], true);
    let expired_id = uid(&available["id"]);
    let expired_revision = available["comment_revision"].as_i64().unwrap();
    sqlx::query(
        "UPDATE attachments SET created_at=clock_timestamp()-interval '2 days' WHERE id=$1",
    )
    .bind(expired_id)
    .execute(&f.pool)
    .await
    .unwrap();
    let rows = list(&f, browser_auth, &card_b, &edited["id"]).await;
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert!(
        rows.as_array()
            .unwrap()
            .iter()
            .all(|file| file["available"] == false && file["can_delete"] == false)
    );
    send(
        &f.app,
        browser_auth,
        Method::DELETE,
        &format!("{b}/attachments/{expired_id}?expected_revision={expired_revision}"),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    send(
        &f.app,
        browser_auth,
        Method::POST,
        &format!("{b}/attachments/{expired_id}/download"),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    send(
        &f.app,
        browser_auth,
        Method::POST,
        &format!("{details_path}/download"),
        Value::Null,
        S::NOT_FOUND,
    )
    .await;
    let usage = send(
        &f.app,
        pat,
        Method::GET,
        &format!("{m}/usage"),
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(usage["chat_files"]["used"], 0);
    send(
        &f.app,
        pat,
        Method::DELETE,
        &format!(
            "{comment_path}?expected_revision={}",
            tombstone["comment_revision"]
        ),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    sqlx::query("UPDATE organizations SET name='Resumed' WHERE id=$1")
        .bind(f.scope.organization_id)
        .execute(&f.pool)
        .await
        .unwrap();
    let reserved = upload(
        &f,
        browser_auth,
        &card_b,
        &card,
        "cancelled",
        "local-cancel",
        ("text/plain", second),
    )
    .await;
    send(
        &f.app,
        browser_auth,
        Method::DELETE,
        &format!("{card_b}/comments/upload-intents/{}", reserved.intent_id),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let usage = send(
        &f.app,
        browser_auth,
        Method::GET,
        &format!("{b}/usage"),
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(usage["chat_files"]["used"], 0);
    assert_eq!(usage["chat_files"]["reserved"], 0);
    assert_eq!(usage["space_files"]["used"], bytes.len());
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn http_s3_comment_upload_download_preview_and_promotion() {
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
    // The Browser test origin uses localhost. A different port alone is not cookieless.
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
    let (f, _) = server_fixture(url, pool, Some(storage)).await;
    let browser = f.owner_browser().await;
    let auth = Credential::Browser(&browser);
    let root = f.root(BROWSER);
    let board = uid(&add_board(&f, auth, &root, "S3").await["id"]);
    let card = add_card(&f, auth, &root, board, "Media").await;
    let card_path = format!("{root}/cards/{}", card["card_number"]);
    for (i, (ty, bytes)) in [
        ("image/png", b"\x89PNG\r\n\x1a\nfile".as_slice()),
        ("image/svg+xml", b"<svg/>".as_slice()),
    ]
    .into_iter()
    .enumerate()
    {
        let key = format!("s3-{i}");
        let intent = upload(&f, auth, &card_path, &card, &key, &key, (ty, bytes)).await;
        let SpaceFileUploadTarget::S3 {
            url,
            content_length,
            checksum_sha256,
        } = intent.upload
        else {
            panic!("expected S3 PUT")
        };
        let response = client
            .put(url)
            .header("content-length", content_length)
            .header("x-amz-checksum-sha256", checksum_sha256)
            .body(bytes)
            .send()
            .await
            .unwrap();
        assert!(
            response.status().is_success(),
            "S3 PUT failed: {}",
            response.text().await.unwrap()
        );
        let comment = comment(
            &f,
            auth,
            &card_path,
            &card["revision"],
            &key,
            intent.intent_id,
            "media",
        )
        .await;
        let file = list(&f, auth, &card_path, &comment["id"]).await;
        let path = format!("{root}/attachments/{}", uid(&file[0]["id"]));
        let download = send(
            &f.app,
            auth,
            Method::POST,
            &format!("{path}/download"),
            Value::Null,
            S::OK,
        )
        .await;
        let url = Url::parse(download["url"].as_str().unwrap()).unwrap();
        assert_eq!(url.origin(), endpoint.origin());
        assert!(
            url.query_pairs()
                .any(|(k, v)| k == "response-content-disposition" && v.starts_with("attachment;"))
        );
        assert!(
            url.query_pairs()
                .any(|(k, v)| k == "response-content-type" && v == "application/octet-stream")
        );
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
                .unwrap(),
            bytes
        );
        if ty == "image/png" {
            sqlx::query("UPDATE attachments SET created_at=clock_timestamp()-interval '30 days' + interval '40 seconds' WHERE id=$1")
                .bind(uid(&file[0]["id"])).execute(&f.pool).await.unwrap();
            let preview = send(
                &f.app,
                auth,
                Method::POST,
                &format!("{path}/preview"),
                Value::Null,
                S::OK,
            )
            .await;
            let url = Url::parse(preview["url"].as_str().unwrap()).unwrap();
            assert_eq!(url.origin(), endpoint.origin());
            assert!(
                url.query_pairs()
                    .any(|(k, v)| k == "response-content-disposition" && v == "inline")
            );
            assert!(
                url.query_pairs()
                    .any(|(k, v)| k == "response-content-type" && v == ty)
            );
            assert!(url.query_pairs().any(
                |(k, v)| k == "X-Amz-Expires" && (1..=40).contains(&v.parse::<u64>().unwrap())
            ));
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
                    .unwrap(),
                bytes
            );
            let promoted = send(
                &f.app,
                auth,
                Method::POST,
                &format!("{path}/promote"),
                json!({"path":"media/image.png","expected_revision":0,"operation_id":"s3-promote"}),
                S::OK,
            )
            .await;
            assert_eq!(promoted["sha256"], hex::encode(Sha256::digest(bytes)));
        } else {
            send(
                &f.app,
                auth,
                Method::POST,
                &format!("{path}/preview"),
                Value::Null,
                S::BAD_REQUEST,
            )
            .await;
        }
    }
    if let Some(server) = server {
        server.rm().await.unwrap();
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn chat_usage_aggregates_visible_workspaces_without_leaking_actor_quota_current() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let local = tempfile::tempdir().unwrap();
    let (mut f, _) = server_fixture_with_limits(
        url,
        pool,
        Some(PayloadStorage::Local(local.path().into())),
        FileLimits {
            chat_pending_per_actor: 2,
            ..FileLimits::default()
        },
    )
    .await;
    let browser = f.owner_browser().await;
    let owner = Credential::Browser(&browser);
    let a = f.root(BROWSER);
    let mut tx = f.auth.begin().await.unwrap();
    let other_scope = f
        .auth
        .authority()
        .create_workspace(
            &mut tx,
            super::human_caller(f.owner),
            f.scope.organization_id,
            "Other Workspace",
            super::DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let board = uid(&add_board(&f, owner, &a, "Workspace A").await["id"]);
    let card_a = add_card(&f, owner, &a, board, "A").await;
    let path_a = format!("{a}/cards/{}", card_a["card_number"]);
    let a_file = upload(
        &f,
        owner,
        &path_a,
        &card_a,
        "a-attachment",
        "a-file",
        ("text/plain", b"AAAA"),
    )
    .await;
    let SpaceFileUploadTarget::Local { url } = a_file.upload else {
        panic!("expected local PUT")
    };
    stage_local(&f, owner, &url, b"AAAA", S::NO_CONTENT).await;
    comment(
        &f,
        owner,
        &path_a,
        &card_a["revision"],
        "a-attachment",
        a_file.intent_id,
        "a.txt",
    )
    .await;
    upload(
        &f,
        owner,
        &path_a,
        &card_a,
        "a-reservation",
        "a-pending",
        ("text/plain", b"aaa"),
    )
    .await;

    f.scope = other_scope;
    let pat = f.write_pat(&browser).await;
    let pat = Credential::Bearer(&pat);
    let b = f.root(MACHINE);
    let board = uid(&add_board(&f, pat, &b, "Workspace B").await["id"]);
    let card_b = add_card(&f, pat, &b, board, "B").await;
    let path_b = format!("{b}/cards/{}", card_b["card_number"]);
    let b_file = upload(
        &f,
        pat,
        &path_b,
        &card_b,
        "b-attachment",
        "b-file",
        ("text/plain", b"BBBBB"),
    )
    .await;
    let SpaceFileUploadTarget::Local { url } = b_file.upload else {
        panic!("expected local PUT")
    };
    stage_local(&f, pat, &url, b"BBBBB", S::NO_CONTENT).await;
    comment(
        &f,
        pat,
        &path_b,
        &card_b["revision"],
        "b-attachment",
        b_file.intent_id,
        "b.txt",
    )
    .await;
    upload(
        &f,
        pat,
        &path_b,
        &card_b,
        "b-reservation",
        "b-pending",
        ("text/plain", b"bb"),
    )
    .await;
    let error = expect(json_request(&f.app, pat, Method::POST, &format!("{path_b}/comments/upload-intents"), json!({
        "expected_revision":card_b["revision"], "operation_id":"over-limit", "content_type":"text/plain",
        "declared_size_bytes":1,"sha256":hex::encode(Sha256::digest(b"x")),
    }), Some("b-conflict")).await, S::CONFLICT).await;
    assert_eq!(
        error,
        json!({"code":"quota_exceeded","scope":"organization","metric":"chat_pending_per_actor","limit":2})
    );
    let workspace = send(
        &f.app,
        pat,
        Method::GET,
        &format!("{b}/usage"),
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(workspace["chat_files"]["used"], 5);
    assert_eq!(workspace["chat_files"]["reserved"], 2);
    let org = send(
        &f.app,
        owner,
        Method::GET,
        &format!("{BROWSER}/organizations/{}/usage", f.scope.organization_id),
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(org["chat_files"]["used"], 9);
    assert_eq!(org["chat_files"]["reserved"], 5);
}
