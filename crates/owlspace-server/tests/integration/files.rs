#![allow(clippy::missing_panics_doc)]

mod extension_lifecycle;
mod files_http;
pub(super) mod versity;
mod workspace_source;

use crate::common::{self, auth as browser};
use axum::http::{Method, StatusCode};
use owlspace_server::{
    ServerBuilder, ServerConfig,
    authority::{
        Authority, AuthorityError, AuthorityFuture, AuthorityLimits, DefaultAccess, HumanCaller,
        QuotaPolicy, WorkspaceLifecycle, WorkspaceScope,
    },
    config::{PayloadStorage, S3Storage},
    files::{
        FileActor, FileCaller, FileError, FileFuture, FileLimits, FileReferences, SpaceFiles,
        SpaceUpload, SpaceVersion, Upload, UploadIntent, VersionRef, canonical_path,
        chat::{ChatFile, ChatOwner, ChatSource, Promotion},
        store::{DownloadOptions, DownloadTarget, ObjectStore, StoreError, UploadTarget},
    },
    jobs::{DueJobHook, DueJobOutcome, JobFuture},
};
use owlspace_types::TenancyMode;
use rusty_s3::S3Action as _;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

#[derive(Clone, Copy)]
pub(super) struct TestLimits(pub(super) FileLimits);

impl QuotaPolicy for TestLimits {
    fn limits<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _org: Uuid,
    ) -> AuthorityFuture<'a, AuthorityLimits> {
        Box::pin(std::future::ready(Ok(AuthorityLimits::default())))
    }
    fn file_limits<'a>(
        &'a self,
        _db: &'a mut PgConnection,
        _org: Uuid,
    ) -> AuthorityFuture<'a, FileLimits> {
        Box::pin(std::future::ready(Ok(self.0)))
    }
    fn check_write_access<'a>(
        &'a self,
        db: &'a mut PgConnection,
        org: Uuid,
    ) -> AuthorityFuture<'a, ()> {
        Box::pin(async move {
            if self.organization_suspended(db, org).await? {
                Err(AuthorityError::OrganizationSuspended)
            } else {
                Ok(())
            }
        })
    }

    fn organization_suspended<'a>(
        &'a self,
        db: &'a mut PgConnection,
        org: Uuid,
    ) -> AuthorityFuture<'a, bool> {
        Box::pin(async move {
            Ok(
                sqlx::query_scalar("SELECT name = 'Suspended' FROM organizations WHERE id = $1")
                    .bind(org)
                    .fetch_one(db)
                    .await?,
            )
        })
    }
}

fn human(account_id: Uuid) -> HumanCaller {
    HumanCaller { account_id }
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

struct Fixture {
    scope: WorkspaceScope,
    account: Uuid,
    authority: Authority,
}

impl Fixture {
    const fn caller(&self) -> FileCaller<'static> {
        FileCaller::Human(HumanCaller {
            account_id: self.account,
        })
    }
    async fn workspace(&self, pool: &PgPool) -> WorkspaceScope {
        let mut tx = pool.begin().await.unwrap();
        let scope = self
            .authority
            .create_workspace(
                &mut tx,
                human(self.account),
                self.scope.organization_id,
                "Other",
                DefaultAccess::Write,
            )
            .await
            .unwrap();
        tx.commit().await.unwrap();
        scope
    }
}

async fn fixture(pool: &PgPool, limits: FileLimits) -> Fixture {
    let authority =
        Authority::new(TenancyMode::SingleOrganization).with_quota_policy(TestLimits(limits));
    let mut tx = pool.begin().await.unwrap();
    let account = Authority::register_account(&mut tx, None, "Owner")
        .await
        .unwrap();
    let org = authority
        .bootstrap_single(&mut tx, account, "Team")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    Fixture {
        scope: WorkspaceScope {
            organization_id: org.organization_id,
            workspace_id: org.default_workspace_id,
        },
        account,
        authority,
    }
}

fn upload<'a>(operation: &'a str, size: i64, sha256: &'a str) -> Upload<'a> {
    Upload {
        operation_id: operation,
        content_type: "application/octet-stream",
        size_bytes: size,
        sha256,
    }
}

fn uri(scope: WorkspaceScope, path: &str) -> String {
    format!("space://{}/{path}", scope.workspace_id)
}

async fn reserve(
    files: &SpaceFiles,
    caller: FileCaller<'_>,
    scope: WorkspaceScope,
    path: &str,
    revision: i64,
    operation: &str,
    payload: &[u8],
) -> UploadIntent {
    files
        .create_upload_intent(
            caller,
            scope,
            SpaceUpload {
                uri: &uri(scope, path),
                expected_revision: revision,
                upload: upload(
                    operation,
                    i64::try_from(payload.len()).unwrap(),
                    &digest(payload),
                ),
            },
        )
        .await
        .unwrap()
}

async fn local_write(root: &std::path::Path, intent: &UploadIntent, bytes: &[u8]) {
    assert!(matches!(intent.target, UploadTarget::Local));
    tokio::fs::write(root.join(&intent.stage_key), bytes)
        .await
        .unwrap();
}

fn reference(version: &SpaceVersion) -> VersionRef {
    VersionRef {
        path_id: version.path_id,
        version_id: version.version_id,
    }
}

#[test]
fn path_groups_unicode_and_rejects_platform_aliases() {
    let scope = WorkspaceScope {
        organization_id: Uuid::new_v4(),
        workspace_id: Uuid::new_v4(),
    };
    assert_eq!(
        canonical_path(scope, &uri(scope, "folder/cafe%CC%81.txt")).unwrap(),
        "folder/café.txt"
    );
    for invalid in [
        "",
        "/a",
        "a//b",
        "a/",
        ".",
        "%2e%2e",
        "a%2fB",
        "a%5CB",
        "a%00B",
        "a%0AB",
        "a%ZZ",
        "%FF",
        "NUL.txt",
        "COM¹",
        "a.",
        "file%20",
        "C:%5Cfile",
    ] {
        assert!(
            canonical_path(scope, &uri(scope, invalid)).is_err(),
            "accepted {invalid:?}"
        );
    }
    assert!(canonical_path(scope, &format!("space://{}/other", Uuid::new_v4())).is_err());
}

use versity::{S3_KEY, S3_SECRET, Versity};

async fn stage_s3(
    client: &reqwest::Client,
    intent: &UploadIntent,
    bytes: &'static [u8],
) -> reqwest::Response {
    let UploadTarget::S3 {
        url,
        content_length,
        checksum_sha256,
    } = &intent.target
    else {
        panic!("expected S3 stage URL");
    };
    client
        .put(url.clone())
        .header("content-length", content_length.to_string())
        .header("x-amz-checksum-sha256", checksum_sha256)
        .header("content-encoding", "gzip")
        .header("cache-control", "public, max-age=600")
        .body(bytes)
        .send()
        .await
        .unwrap()
}

async fn read_s3(client: &reqwest::Client, store: &ObjectStore, key: &str) -> reqwest::Response {
    let DownloadTarget::S3(url) = store
        .issue_download(
            key,
            DownloadOptions {
                ttl: std::time::Duration::from_secs(60),
                content_disposition: "attachment",
                preview: None,
            },
        )
        .unwrap()
    else {
        panic!("expected S3 download URL");
    };
    client.get(url).send().await.unwrap()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn s3_space_files_and_verification_scenarios() {
    let Some((_pg, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fixture = fixture(&pool, FileLimits::default()).await;
    let Versity {
        server,
        endpoint,
        bucket,
        client,
        access_key,
        secret_key,
    } = Versity::start().await;
    let region = "us-east-1";
    let bucket_api = rusty_s3::Bucket::new(
        endpoint.clone(),
        rusty_s3::UrlStyle::Path,
        bucket.clone(),
        region,
    )
    .unwrap();
    let creds = rusty_s3::Credentials::new(&access_key, &secret_key);
    let sign_for = std::time::Duration::from_secs(30);
    let store = ObjectStore::s3(
        endpoint.clone(),
        bucket.clone(),
        region.to_owned(),
        access_key,
        secret_key,
    )
    .unwrap();
    let files = SpaceFiles::new(pool.clone(), fixture.authority.clone(), store.clone());
    let caller = fixture.caller();
    let scope = fixture.scope;
    let stage = reserve(&files, caller, scope, "s3.bin", 0, "s3", b"abcd").await;
    assert!(
        !stage_s3(&client, &stage, b"abce")
            .await
            .status()
            .is_success()
    );
    let staged = stage_s3(&client, &stage, b"abcd").await;
    assert!(
        staged.status().is_success(),
        "stage write failed: {}",
        staged.text().await.unwrap()
    );
    let staged_headers = read_s3(&client, &store, &stage.stage_key).await;
    assert_eq!(staged_headers.headers()["content-encoding"], "gzip");
    // Presigned GETs enforce response-cache-control=no-store over any staged object header (spec/06).
    assert_eq!(staged_headers.headers()["cache-control"], "no-store");
    let published = files
        .publish_upload_intent(caller, scope, stage.intent_id)
        .await
        .unwrap();
    assert_ne!(stage.stage_key, published.storage_key);
    assert!(
        stage_s3(&client, &stage, b"abcd")
            .await
            .status()
            .is_success()
    );
    let sealed = read_s3(&client, &store, &published.storage_key).await;
    assert_eq!(sealed.status(), StatusCode::OK);
    assert!(!sealed.headers().contains_key("content-encoding"));
    assert_eq!(sealed.headers()["cache-control"], "no-store");
    assert_eq!(&sealed.bytes().await.unwrap()[..], b"abcd");

    // Bypass the staging signature using the fixture's privileged credentials to verify the
    // independent post-copy length and SHA-256 check, including when the byte counts match.
    for (operation, payload) in [
        ("wrong-hash", &b"abce"[..]),
        ("wrong-size", &b"abcde"[..]),
        ("missing-checksum", &b"abcd"[..]),
    ] {
        let stage = reserve(&files, caller, scope, operation, 0, operation, b"abcd").await;
        let put = bucket_api.put_object(Some(&creds), &stage.stage_key);
        let response = client
            .put(put.sign(sign_for))
            .body(payload.to_vec())
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success());
        assert!(matches!(
            files
                .publish_upload_intent(caller, scope, stage.intent_id)
                .await,
            Err(FileError::Store(StoreError::Verification))
        ));
    }
    let abandoned = reserve(&files, caller, scope, "abandoned", 0, "abandoned", b"abcd").await;
    assert!(
        stage_s3(&client, &abandoned, b"abcd")
            .await
            .status()
            .is_success()
    );
    sqlx::query("UPDATE upload_intents SET expires_at = clock_timestamp() - interval '1 second' WHERE intent_id = $1")
        .bind(abandoned.intent_id).execute(&pool).await.unwrap();
    force_jobs_due(&pool).await;
    assert!(files.run_file_jobs(100).await.unwrap().processed >= 5);
    assert_eq!(
        read_s3(&client, &store, &abandoned.stage_key)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        files
            .usage(caller, scope)
            .await
            .unwrap()
            .space_files_reserved_bytes,
        0
    );
    let failed_candidate: String = sqlx::query_scalar(
        "SELECT candidate_key FROM upload_intents WHERE operation_id = 'wrong-hash'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        read_s3(&client, &store, &failed_candidate).await.status(),
        StatusCode::NOT_FOUND
    );
    // Model a CopyObject that completes after the first GC deletion.
    let late = bucket_api.put_object(Some(&creds), &failed_candidate);
    assert!(
        client
            .put(late.sign(sign_for))
            .body("late")
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    force_jobs_due(&pool).await;
    assert!(files.run_file_jobs(100).await.unwrap().processed >= 1);
    assert_eq!(
        read_s3(&client, &store, &failed_candidate).await.status(),
        StatusCode::NOT_FOUND
    );
    files_http::s3_round_trip(endpoint, bucket, &client).await;
    if let Some(server) = server {
        server.rm().await.unwrap();
    }
}

async fn force_jobs_due(pool: &PgPool) {
    sqlx::query("UPDATE blob_gc_jobs SET not_before = clock_timestamp() - interval '1 second'")
        .execute(pool)
        .await
        .unwrap();
}

async fn publish_local(
    files: &SpaceFiles,
    fixture: &Fixture,
    root: &std::path::Path,
    path: &str,
    payload: &[u8],
) -> SpaceVersion {
    let intent = reserve(
        files,
        fixture.caller(),
        fixture.scope,
        path,
        0,
        path,
        payload,
    )
    .await;
    local_write(root, &intent, payload).await;
    files
        .publish_upload_intent(fixture.caller(), fixture.scope, intent.intent_id)
        .await
        .unwrap()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn permanent_versions_are_immutable_billed_and_replayable_until_tombstoned() {
    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let policy = TestLimits(FileLimits {
        space_files_organization_bytes: Some(13),
        ..FileLimits::default()
    });
    let built = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(browser::secret(url)),
        storage: Some(PayloadStorage::Local(root.path().to_path_buf())),
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(browser::secret(browser::PASSWORD)),
        ..ServerConfig::default()
    })
    .with_quota_policy(policy)
    .build_server()
    .await
    .unwrap();
    let (browser, _) = browser::login(&built.router, "owner@example.test", browser::PASSWORD).await;
    let (org, workspace, account): (Uuid, Uuid, Uuid) = sqlx::query_as(
        "SELECT o.id, o.default_workspace_id, m.account_id FROM organizations o
        JOIN organization_members m ON m.organization_id = o.id WHERE m.role = 'owner'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let scope = WorkspaceScope {
        organization_id: org,
        workspace_id: workspace,
    };
    let fixture = Fixture {
        scope,
        account,
        authority: Authority::new(TenancyMode::SingleOrganization).with_quota_policy(policy),
    };
    let files = built.files.as_ref().unwrap();
    let caller = fixture.caller();
    let path = "report.txt";
    let initial = publish_local(files, &fixture, root.path(), path, b"1111").await;
    let revision = files
        .get_path(caller, scope, &uri(scope, path))
        .await
        .unwrap()
        .revision;
    assert_eq!(revision, 1);
    let a = reserve(
        files,
        caller,
        scope,
        path,
        revision,
        "replacement-a",
        b"2222",
    )
    .await;
    let b = reserve(
        files,
        caller,
        scope,
        path,
        revision,
        "replacement-b",
        b"3333",
    )
    .await;
    local_write(root.path(), &a, b"2222").await;
    local_write(root.path(), &b, b"3333").await;
    let (a, b) = tokio::join!(
        files.publish_upload_intent(caller, scope, a.intent_id),
        files.publish_upload_intent(caller, scope, b.intent_id)
    );
    let winning = match (a, b) {
        (Ok(version), Err(FileError::Revision { current: 2 }))
        | (Err(FileError::Revision { current: 2 }), Ok(version)) => version,
        other => panic!("expected one revision conflict: {other:?}"),
    };
    assert_eq!(winning.path_id, initial.path_id);
    assert_eq!(
        files.usage(caller, scope).await.unwrap().space_files_bytes,
        8
    );
    assert_eq!(
        files
            .usage(caller, scope)
            .await
            .unwrap()
            .space_files_reserved_bytes,
        0
    );
    assert_eq!(
        tokio::fs::read(root.path().join(&initial.storage_key))
            .await
            .unwrap(),
        b"1111"
    );
    let other = fixture.workspace(&pool).await;
    let too_large = files
        .create_upload_intent(
            caller,
            other,
            SpaceUpload {
                uri: &uri(other, "quota"),
                expected_revision: 0,
                upload: upload("quota", 6, &digest(b"123456")),
            },
        )
        .await;
    assert!(matches!(
        too_large,
        Err(FileError::Quota {
            limit: "space_files_organization_bytes",
            max: 13,
            current: None,
            ..
        })
    ));
    let cancellable = reserve(files, caller, other, "cancel", 0, "cancel", b"1111").await;
    sqlx::query("UPDATE organizations SET name = 'Suspended' WHERE id = $1")
        .bind(org)
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        files
            .publish_upload_intent(caller, other, cancellable.intent_id)
            .await,
        Err(FileError::Authority(AuthorityError::OrganizationSuspended))
    ));
    files
        .cancel_upload_intent(caller, other, cancellable.intent_id)
        .await
        .unwrap();
    let tombstone = files
        .delete_path(caller, scope, &uri(scope, path), 2)
        .await
        .unwrap();
    assert_eq!(
        (
            tombstone.path_id,
            tombstone.revision,
            tombstone.current_version_id
        ),
        (initial.path_id, 3, None)
    );
    assert!(
        files
            .list_paths(caller, scope, None, 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        files
            .get_path(caller, scope, &uri(scope, path))
            .await
            .unwrap()
            .revision,
        3
    );
    let replay = browser::expect(browser::call(&built.router, Method::GET,
        &format!("{}/organizations/{org}/workspaces/{workspace}/events?since_seq=0&resource_kind=space_file", browser::BROWSER),
        serde_json::Value::Null, Some(&browser)).await, StatusCode::OK).await;
    let kinds: Vec<_> = replay["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event_type"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "space_file.published",
            "space_file.replaced",
            "space_file.deleted"
        ]
    );
    assert_eq!(
        files.usage(caller, scope).await.unwrap().space_files_bytes,
        0
    );
    assert_eq!(
        files
            .usage(caller, other)
            .await
            .unwrap()
            .space_files_reserved_bytes,
        0
    );
    let jobs = built.jobs.as_ref().unwrap();
    assert!(jobs.run_due_jobs(None).await.unwrap().processed >= 2);
    assert!(!root.path().join(initial.storage_key).exists());
    sqlx::query("UPDATE organizations SET name = 'Team' WHERE id = $1")
        .bind(org)
        .execute(&pool)
        .await
        .unwrap();
    let stale = files
        .create_upload_intent(
            caller,
            scope,
            SpaceUpload {
                uri: &uri(scope, path),
                expected_revision: 0,
                upload: upload("stale", 4, &digest(b"4444")),
            },
        )
        .await;
    assert!(matches!(stale, Err(FileError::Revision { current: 3 })));
    let replacement = reserve(files, caller, scope, path, 3, "resurrection", b"4444").await;
    local_write(root.path(), &replacement, b"4444").await;
    let replacement = files
        .publish_upload_intent(caller, scope, replacement.intent_id)
        .await
        .unwrap();
    assert_eq!(replacement.path_id, initial.path_id);
    assert_eq!(
        files
            .get_path(caller, scope, &uri(scope, path))
            .await
            .unwrap()
            .revision,
        4
    );
}

struct CardPins;

impl FileReferences for CardPins {
    fn card_pinned<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
        reference: VersionRef,
    ) -> FileFuture<'a, bool> {
        Box::pin(async move {
            Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM fixture_card_pins WHERE (organization_id, workspace_id, path_id, version_id) = ($1,$2,$3,$4))")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(reference.path_id).bind(reference.version_id).fetch_one(db).await?)
        })
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn snapshot_pin_is_atomic_and_gc_respects_snapshot_and_card_lifetimes() {
    let Some((_pg, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fixture = fixture(&pool, FileLimits::default()).await;
    let scope = fixture.scope;
    let caller = fixture.caller();
    sqlx::query("CREATE TABLE fixture_card_pins (organization_id uuid, workspace_id uuid, path_id uuid, version_id uuid)")
        .execute(&pool).await.unwrap();
    let root = tempfile::tempdir().unwrap();
    let files = SpaceFiles::new(
        pool.clone(),
        fixture.authority.clone(),
        ObjectStore::Local(root.path().to_owned()),
    )
    .with_references(CardPins);
    let snapshot = publish_local(&files, &fixture, root.path(), "snapshot", b"snap").await;
    let card = publish_local(&files, &fixture, root.path(), "card", b"card").await;
    let missing = VersionRef {
        path_id: snapshot.path_id,
        version_id: Uuid::new_v4(),
    };
    assert!(matches!(
        files
            .begin_read_snapshot(
                caller,
                scope,
                &[reference(&snapshot), missing],
                Duration::minutes(5)
            )
            .await,
        Err(FileError::NotFound)
    ));
    assert!(
        files
            .get_version(caller, scope, reference(&snapshot))
            .await
            .unwrap()
            .read_pinned_until
            .is_none()
    );
    let lease = files
        .begin_read_snapshot(
            caller,
            scope,
            &[reference(&snapshot), reference(&card), reference(&card)],
            Duration::minutes(5),
        )
        .await
        .unwrap();
    assert_eq!(lease.versions.len(), 2);
    assert!(
        lease
            .versions
            .iter()
            .all(|version| version.read_pinned_until.is_some())
    );
    let reader = {
        let mut tx = pool.begin().await.unwrap();
        let reader = Authority::register_account(&mut tx, None, "Reader")
            .await
            .unwrap();
        sqlx::query("INSERT INTO organization_members (organization_id, account_id, role) VALUES ($1,$2,'viewer')")
            .bind(scope.organization_id).bind(reader).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        reader
    };
    let reader_access = FileCaller::Human(human(reader));
    assert!(
        files
            .get_version(reader_access, scope, reference(&snapshot))
            .await
            .is_ok()
    );
    sqlx::query("UPDATE organization_members SET active = false WHERE (organization_id, account_id) = ($1,$2)")
        .bind(scope.organization_id).bind(reader).execute(&pool).await.unwrap();
    assert!(matches!(
        files
            .get_version(reader_access, scope, reference(&snapshot))
            .await,
        Err(FileError::Authority(AuthorityError::Denied))
    ));
    assert!(matches!(
        files
            .begin_read_snapshot(
                reader_access,
                scope,
                &[reference(&snapshot)],
                Duration::minutes(1)
            )
            .await,
        Err(FileError::Authority(AuthorityError::Denied))
    ));

    sqlx::query("INSERT INTO fixture_card_pins VALUES ($1,$2,$3,$4)")
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(card.path_id)
        .bind(card.version_id)
        .execute(&pool)
        .await
        .unwrap();
    files
        .delete_path(caller, scope, &uri(scope, "snapshot"), 1)
        .await
        .unwrap();
    files
        .delete_path(caller, scope, &uri(scope, "card"), 1)
        .await
        .unwrap();
    assert_eq!(
        files.usage(caller, scope).await.unwrap().space_files_bytes,
        card.size_bytes
    );
    assert!(
        files
            .get_version(caller, scope, reference(&card))
            .await
            .is_ok()
    );
    force_jobs_due(&pool).await;
    files.run_file_jobs(100).await.unwrap();
    assert!(root.path().join(&snapshot.storage_key).exists());
    assert!(root.path().join(&card.storage_key).exists());
    sqlx::query("UPDATE space_file_versions SET read_pinned_until = clock_timestamp() - interval '1 second'").execute(&pool).await.unwrap();
    force_jobs_due(&pool).await;
    files.run_file_jobs(100).await.unwrap();
    assert!(!root.path().join(snapshot.storage_key).exists());
    assert!(root.path().join(&card.storage_key).exists());
    // Recreate the path before the Card releases it; the original version must still retire.
    let stage = reserve(&files, caller, scope, "card", 2, "new-card", b"new").await;
    local_write(root.path(), &stage, b"new").await;
    let newest = files
        .publish_upload_intent(caller, scope, stage.intent_id)
        .await
        .unwrap();
    sqlx::query("DELETE FROM fixture_card_pins")
        .execute(&pool)
        .await
        .unwrap();
    files.reconcile_usage(scope).await.unwrap();
    files.run_file_jobs(100).await.unwrap();
    assert!(!root.path().join(card.storage_key).exists());
    assert!(root.path().join(newest.storage_key).exists());
    assert_eq!(
        files.usage(caller, scope).await.unwrap().space_files_bytes,
        3
    );
}

#[tokio::test]
async fn local_copy_checks_length_hash_and_never_clobbers_a_final_key() {
    let root = tempfile::tempdir().unwrap();
    let store = ObjectStore::Local(root.path().to_owned());
    let stage = Uuid::new_v4().to_string();
    let final_key = Uuid::new_v4().to_string();
    tokio::fs::write(root.path().join(&stage), b"good")
        .await
        .unwrap();
    for (len, sha) in [
        (3, digest(b"good")),
        (4, digest(b"evil")),
        (5, digest(b"good")),
    ] {
        assert!(matches!(
            store.seal_copy(&stage, &final_key, len, &sha).await,
            Err(StoreError::Verification)
        ));
        assert!(!root.path().join(&final_key).exists());
    }
    store
        .seal_copy(&stage, &final_key, 4, &digest(b"good"))
        .await
        .unwrap();
    tokio::fs::write(root.path().join(&stage), b"evil")
        .await
        .unwrap();
    assert!(
        matches!(store.seal_copy(&stage, &final_key, 4, &digest(b"evil")).await, Err(StoreError::Io(error)) if error.kind() == std::io::ErrorKind::AlreadyExists)
    );
    assert_eq!(
        tokio::fs::read(root.path().join(final_key)).await.unwrap(),
        b"good"
    );
}

#[derive(sqlx::FromRow)]
struct AttachmentRow {
    attachment_id: Uuid,
    storage_key: String,
    size_bytes: i64,
    sha256: String,
    content_type: String,
    created_at: OffsetDateTime,
    visible: bool,
}

impl From<AttachmentRow> for ChatFile {
    fn from(row: AttachmentRow) -> Self {
        Self {
            attachment_id: row.attachment_id,
            storage_key: row.storage_key,
            size_bytes: row.size_bytes,
            sha256: row.sha256,
            content_type: row.content_type,
            created_at: row.created_at,
            visible: row.visible,
        }
    }
}

#[derive(Clone, Copy)]
struct Discussion;

impl ChatOwner for Discussion {
    fn check_attach<'a>(
        &'a self,
        db: &'a mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: WorkspaceScope,
        _actor: FileActor,
        operation: &'a str,
    ) -> FileFuture<'a, usize> {
        Box::pin(async move {
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM fixture_attachments
                WHERE (organization_id, workspace_id, owner_operation) = ($1,$2,$3)",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(operation)
            .fetch_one(&mut **db)
            .await?;
            Ok(usize::try_from(count).unwrap())
        })
    }
    fn fifo_page<'a>(
        &'a self,
        db: &'a mut PgConnection,
        org: Uuid,
        after: Option<(OffsetDateTime, Uuid, Uuid)>,
        limit: i64,
    ) -> FileFuture<'a, Vec<owlspace_server::files::chat::ChatVictim>> {
        Box::pin(async move {
            let (at, id, workspace) = after.map_or((None, None, None), |(at, id, workspace)| {
                (Some(at), Some(id), Some(workspace))
            });
            Ok(sqlx::query_as("SELECT workspace_id, attachment_id AS id, created_at, size_bytes
                FROM fixture_attachments WHERE organization_id = $1 AND removed_at IS NULL
                AND ($2::timestamptz IS NULL OR (created_at, attachment_id, workspace_id) > ($2, $3, $4))
                ORDER BY created_at, attachment_id, workspace_id LIMIT $5")
                .bind(org).bind(at).bind(id).bind(workspace).bind(limit).fetch_all(db).await?)
        })
    }
    fn tombstone<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
        ids: &'a [Uuid],
        at: OffsetDateTime,
    ) -> FileFuture<'a, Vec<owlspace_server::files::chat::ChatTombstone>> {
        Box::pin(async move {
            Ok(sqlx::query_as("UPDATE fixture_attachments SET removed_at = $4
                WHERE (organization_id, workspace_id) = ($1,$2) AND attachment_id = ANY($3) AND removed_at IS NULL
                RETURNING storage_key, size_bytes")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(ids).bind(at).fetch_all(db).await?)
        })
    }
    fn attach<'a>(
        &'a self,
        db: &'a mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: WorkspaceScope,
        _actor: FileActor,
        operation: &'a str,
        files: &'a [ChatFile],
    ) -> FileFuture<'a, ()> {
        Box::pin(async move {
            for file in files {
                sqlx::query("INSERT INTO fixture_attachments (organization_id, workspace_id, owner_operation, attachment_id,
                    storage_key, size_bytes, sha256, content_type, created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(operation).bind(file.attachment_id).bind(&file.storage_key)
                    .bind(file.size_bytes).bind(&file.sha256).bind(&file.content_type).bind(file.created_at).execute(&mut **db).await?;
            }
            Ok(())
        })
    }
    fn readable<'a>(
        &'a self,
        db: &'a mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: WorkspaceScope,
        _actor: FileActor,
        id: Uuid,
    ) -> FileFuture<'a, Option<ChatFile>> {
        Box::pin(async move {
            Ok(sqlx::query_as::<_, AttachmentRow>("SELECT * FROM fixture_attachments WHERE (organization_id, workspace_id, attachment_id) = ($1,$2,$3)
                AND removed_at IS NULL AND visible")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_optional(&mut **db).await?.map(ChatFile::from))
        })
    }
}

impl FileReferences for Discussion {
    fn chat_bytes<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
    ) -> FileFuture<'a, i64> {
        Box::pin(async move {
            Ok(sqlx::query_scalar(
                "SELECT COALESCE(sum(size_bytes), 0)::bigint FROM fixture_attachments
                WHERE (organization_id, workspace_id) = ($1,$2) AND removed_at IS NULL",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .fetch_one(db)
            .await?)
        })
    }
    fn chat_live<'a>(
        &'a self,
        db: &'a mut PgConnection,
        scope: WorkspaceScope,
        key: &'a str,
    ) -> FileFuture<'a, bool> {
        Box::pin(async move {
            Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM fixture_attachments WHERE (organization_id, workspace_id, storage_key) = ($1,$2,$3)
                AND removed_at IS NULL)")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(key).fetch_one(db).await?)
        })
    }
}

async fn reserve_chat(
    files: &SpaceFiles,
    fixture: &Fixture,
    root: &std::path::Path,
    owner: &str,
    operation: &str,
    payload: &[u8],
) -> UploadIntent {
    let stage = files
        .create_chat_upload_intent(
            fixture.caller(),
            fixture.scope,
            &Discussion,
            owner,
            upload(
                operation,
                i64::try_from(payload.len()).unwrap(),
                &digest(payload),
            ),
        )
        .await
        .unwrap();
    local_write(root, &stage, payload).await;
    stage
}

async fn chat_fixture(pool: &PgPool) {
    sqlx::query(
        "CREATE TABLE fixture_attachments (
        organization_id uuid NOT NULL, workspace_id uuid NOT NULL, owner_operation text NOT NULL,
        attachment_id uuid PRIMARY KEY, storage_key text NOT NULL, size_bytes bigint NOT NULL,
        sha256 text NOT NULL, content_type text NOT NULL, created_at timestamptz NOT NULL,
        visible boolean NOT NULL DEFAULT true, removed_at timestamptz)",
    )
    .execute(pool)
    .await
    .unwrap();
}

fn chat_policy() -> FileLimits {
    FileLimits {
        chat_files_pool_bytes: 12,
        max_chat_file_size_bytes: 8,
        chat_pending_per_actor: 3,
        chat_retention: Some(Duration::days(2)),
        ..FileLimits::default()
    }
}

fn local_service(pool: &PgPool, root: &std::path::Path, limits: FileLimits) -> SpaceFiles {
    let authority =
        Authority::new(TenancyMode::SingleOrganization).with_quota_policy(TestLimits(limits));
    SpaceFiles::new(pool.clone(), authority, ObjectStore::Local(root.to_owned()))
        .with_references(Discussion)
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn chat_admission_expiry_fifo_and_cross_workspace_copy_share_transactional_fences() {
    let Some((_pg, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let limits = chat_policy();
    let fixture = fixture(&pool, limits).await;
    chat_fixture(&pool).await;
    let root = tempfile::tempdir().unwrap();
    let files = local_service(&pool, root.path(), limits);
    let caller = fixture.caller();
    let scope = fixture.scope;
    let permanent = publish_local(&files, &fixture, root.path(), "permanent", b"perm").await;
    let mut originals = Vec::new();
    for operation in ["expired", "fifo-a", "fifo-b"] {
        let stage =
            reserve_chat(&files, &fixture, root.path(), operation, operation, b"1234").await;
        originals.push(
            files
                .publish_chat_uploads(caller, scope, &Discussion, operation, &[stage.intent_id])
                .await
                .unwrap()
                .remove(0),
        );
    }
    sqlx::query(
        "UPDATE fixture_attachments SET created_at = CASE WHEN owner_operation = 'expired'
        THEN clock_timestamp() - interval '3 days' ELSE date_trunc('hour', clock_timestamp()) END",
    )
    .execute(&pool)
    .await
    .unwrap();
    let high_id = originals[1].attachment_id.max(originals[2].attachment_id);
    let low_id = originals[1].attachment_id.min(originals[2].attachment_id);
    let accepted = reserve_chat(
        &files,
        &fixture,
        root.path(),
        "batch",
        "accepted",
        b"12345678",
    )
    .await;
    let abandoned = reserve_chat(
        &files,
        &fixture,
        root.path(),
        "abandoned",
        "abandoned",
        b"A",
    )
    .await;
    let cancelled = reserve_chat(
        &files,
        &fixture,
        root.path(),
        "cancelled",
        "cancelled",
        b"A",
    )
    .await;
    let pending = files
        .create_chat_upload_intent(
            caller,
            scope,
            &Discussion,
            "over",
            upload("over", 0, &digest(b"")),
        )
        .await;
    assert!(matches!(
        pending,
        Err(FileError::Quota {
            limit: "chat_pending_per_actor",
            ..
        })
    ));
    assert_eq!(
        files.usage(caller, scope).await.unwrap().chat_files_bytes,
        12
    );
    assert_eq!(
        files.usage(caller, scope).await.unwrap().space_files_bytes,
        4
    );
    files
        .cancel_chat_upload_intent(caller, scope, cancelled.intent_id)
        .await
        .unwrap();
    sqlx::query("UPDATE upload_intents SET expires_at = clock_timestamp() - interval '1 second' WHERE intent_id = $1")
        .bind(abandoned.intent_id).execute(&pool).await.unwrap();
    files.run_file_jobs(100).await.unwrap();
    let live_before: i64 =
        sqlx::query_scalar("SELECT count(*) FROM fixture_attachments WHERE removed_at IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(live_before, 3);
    let admitted = files
        .publish_chat_uploads(caller, scope, &Discussion, "batch", &[accepted.intent_id])
        .await
        .unwrap()
        .remove(0);
    let survivors: Vec<Uuid> = sqlx::query_scalar(
        "SELECT attachment_id FROM fixture_attachments WHERE removed_at IS NULL",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(!survivors.contains(&originals[0].attachment_id));
    assert!(!survivors.contains(&low_id));
    assert!(survivors.contains(&high_id));
    assert!(survivors.contains(&admitted.attachment_id));
    assert!(root.path().join(permanent.storage_key).exists());
    let target = fixture.workspace(&pool).await;
    let source = ChatSource {
        scope,
        attachment_id: admitted.attachment_id,
    };
    let cross_org = WorkspaceScope {
        organization_id: Uuid::new_v4(),
        ..target
    };
    assert!(matches!(
        files
            .promote_chat_file(
                caller,
                &Discussion,
                source,
                cross_org,
                Promotion {
                    uri: &uri(cross_org, "copy"),
                    expected_revision: 0,
                    operation_id: "bad-copy"
                }
            )
            .await,
        Err(FileError::Authority(AuthorityError::Denied))
    ));
    let copy_uri = uri(target, "copy");
    let other_uri = uri(target, "another-copy");
    let (copied, other) = tokio::join!(
        files.promote_chat_file(
            caller,
            &Discussion,
            source,
            target,
            Promotion {
                uri: &copy_uri,
                expected_revision: 0,
                operation_id: "good-copy",
            }
        ),
        files.promote_chat_file(
            caller,
            &Discussion,
            source,
            target,
            Promotion {
                uri: &other_uri,
                expected_revision: 0,
                operation_id: "another-good-copy",
            }
        )
    );
    let (copied, other) = (copied.unwrap(), other.unwrap());
    assert_ne!(copied.storage_key, other.storage_key);
    assert_ne!(copied.storage_key, admitted.storage_key);
    assert_ne!(other.storage_key, admitted.storage_key);
    for key in [
        &copied.storage_key,
        &other.storage_key,
        &admitted.storage_key,
    ] {
        assert_eq!(
            tokio::fs::read(root.path().join(key)).await.unwrap(),
            b"12345678"
        );
    }
    assert_eq!(
        files.usage(caller, target).await.unwrap().space_files_bytes,
        16
    );
    assert_eq!(
        files.usage(caller, scope).await.unwrap().chat_files_bytes,
        12
    );
    sqlx::query("UPDATE fixture_attachments SET visible=false WHERE attachment_id=$1")
        .bind(admitted.attachment_id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        files
            .promote_chat_file(
                caller,
                &Discussion,
                source,
                target,
                Promotion {
                    uri: &copy_uri,
                    expected_revision: 0,
                    operation_id: "good-copy"
                }
            )
            .await,
        Err(FileError::NotFound)
    ));
    assert_eq!(
        files
            .get_version(caller, target, reference(&copied))
            .await
            .unwrap()
            .storage_key,
        copied.storage_key
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn in_flight_s3_copy_rechecks_source_access_and_refunds_candidate() {
    use axum::{
        Router,
        body::{Body, to_bytes},
        extract::Request,
        response::Response,
    };
    use std::sync::Arc;
    use tokio::{net::TcpListener, sync::Notify};

    let Some((_pg, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let limits = chat_policy();
    let fixture = fixture(&pool, limits).await;
    chat_fixture(&pool).await;
    let s3 = Versity::start().await;
    let store_at = |endpoint| {
        ObjectStore::s3(
            endpoint,
            s3.bucket.clone(),
            "us-east-1".into(),
            s3.access_key.clone(),
            s3.secret_key.clone(),
        )
        .unwrap()
    };
    let store = store_at(s3.endpoint.clone());
    let source_files = SpaceFiles::new(pool.clone(), fixture.authority.clone(), store.clone())
        .with_references(Discussion);
    let caller = fixture.caller();
    let scope = fixture.scope;
    let bytes = b"copy";
    let intent = source_files
        .create_chat_upload_intent(
            caller,
            scope,
            &Discussion,
            "source",
            upload("source-stage", 4, &digest(bytes)),
        )
        .await
        .unwrap();
    let staged = stage_s3(&s3.client, &intent, bytes).await;
    assert!(
        staged.status().is_success(),
        "{}",
        staged.text().await.unwrap()
    );
    let attachment = source_files
        .publish_chat_uploads(caller, scope, &Discussion, "source", &[intent.intent_id])
        .await
        .unwrap()
        .remove(0);

    let copying = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxied = store_at(
        format!("http://{}", listener.local_addr().unwrap())
            .parse()
            .unwrap(),
    );
    let proxy = Router::new().fallback({
        let (copying, release) = (copying.clone(), release.clone());
        let (upstream, client) = (s3.endpoint.clone(), s3.client.clone());
        move |request: Request| {
            let (copying, release) = (copying.clone(), release.clone());
            let (upstream, client) = (upstream.clone(), client.clone());
            async move {
                let (parts, body) = request.into_parts();
                if parts.headers.contains_key("x-amz-copy-source") {
                    copying.notify_one();
                    release.notified().await;
                }
                let url = upstream
                    .join(parts.uri.path_and_query().unwrap().as_str())
                    .unwrap();
                let bytes = to_bytes(body, 64 * 1024).await.unwrap();
                // Retain the signed Host and query; only the connection destination changes.
                let upstream = client
                    .request(parts.method, url)
                    .headers(parts.headers)
                    .body(bytes)
                    .send()
                    .await
                    .unwrap();
                let mut response = Response::builder().status(upstream.status());
                *response.headers_mut().unwrap() = upstream.headers().clone();
                response
                    .body(Body::from(upstream.bytes().await.unwrap()))
                    .unwrap()
            }
        }
    });
    let proxy = tokio::spawn(async move { axum::serve(listener, proxy).await.unwrap() });
    let files = SpaceFiles::new(pool.clone(), fixture.authority.clone(), proxied)
        .with_references(Discussion);
    let target = fixture.workspace(&pool).await;
    let copy_uri = uri(target, "revoked.txt");
    let promotion = files.promote_chat_file(
        caller,
        &Discussion,
        ChatSource {
            scope,
            attachment_id: attachment.attachment_id,
        },
        target,
        Promotion {
            uri: &copy_uri,
            expected_revision: 0,
            operation_id: "revoke-copy",
        },
    );
    tokio::pin!(promotion);
    tokio::select! {
        () = copying.notified() => {},
        returned = &mut promotion => panic!("promotion finished before CopyObject: {returned:?}"),
        () = tokio::time::sleep(std::time::Duration::from_secs(10)) => panic!("CopyObject never started"),
    }
    let (candidate, stage, reserved): (String,String,i64) = sqlx::query_as("SELECT
        i.candidate_key,i.stage_key,w.space_files_reserved_bytes FROM upload_intents i JOIN workspace_usage w USING (organization_id,workspace_id)
        WHERE i.operation_id='revoke-copy' AND i.status='publishing'")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(reserved, 4);
    sqlx::query("UPDATE fixture_attachments SET visible=false WHERE attachment_id=$1")
        .bind(attachment.attachment_id)
        .execute(&pool)
        .await
        .unwrap();
    release.notify_one();
    assert!(matches!(promotion.await, Err(FileError::NotFound)));
    proxy.abort();
    assert_eq!(
        read_s3(&s3.client, &store, &candidate)
            .await
            .bytes()
            .await
            .unwrap(),
        &bytes[..]
    );
    let cleaned: (String,i64,i64,i64,bool,bool) = sqlx::query_as("SELECT
        i.status,w.space_files_reserved_bytes,w.space_files_bytes,o.space_files_reserved_bytes,
        EXISTS(SELECT 1 FROM blob_gc_jobs j WHERE j.storage_key=i.candidate_key AND j.workspace_id=i.workspace_id
            AND j.not_before>i.expires_at AND j.recheck_at>j.not_before),
        EXISTS(SELECT 1 FROM blob_gc_jobs WHERE storage_key=$2)
        FROM upload_intents i JOIN workspace_usage w USING (organization_id,workspace_id)
        JOIN organization_file_usage o USING (organization_id) WHERE i.candidate_key=$1")
        .bind(candidate).bind(stage).fetch_one(&pool).await.unwrap();
    assert_eq!(cleaned, ("failed".into(), 0, 0, 0, true, false));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn chat_rejects_batch_and_churn_limits_before_eviction_without_leaking_hidden_usage() {
    let Some((_pg, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let limits = chat_policy();
    let fixture = fixture(&pool, limits).await;
    chat_fixture(&pool).await;
    let root = tempfile::tempdir().unwrap();
    let files = local_service(&pool, root.path(), limits);
    let caller = fixture.caller();
    let scope = fixture.scope;
    let hidden = reserve_chat(&files, &fixture, root.path(), "private", "private", b"1234").await;
    files
        .publish_chat_uploads(caller, scope, &Discussion, "private", &[hidden.intent_id])
        .await
        .unwrap();
    sqlx::query("UPDATE fixture_attachments SET visible = false")
        .execute(&pool)
        .await
        .unwrap();
    let fake_ids: Vec<_> = (0..33).map(|_| Uuid::new_v4()).collect();
    assert!(matches!(
        files
            .publish_chat_uploads(caller, scope, &Discussion, "too-many", &fake_ids)
            .await,
        Err(FileError::Quota {
            limit: "chat_attachment_cap",
            max: 32,
            ..
        })
    ));
    let a = reserve_chat(
        &files,
        &fixture,
        root.path(),
        "big-batch",
        "big-a",
        b"123456",
    )
    .await;
    let b = reserve_chat(
        &files,
        &fixture,
        root.path(),
        "big-batch",
        "big-b",
        b"123456",
    )
    .await;
    let smaller_pool = local_service(
        &pool,
        root.path(),
        FileLimits {
            chat_files_pool_bytes: 11,
            ..limits
        },
    );
    assert!(matches!(
        smaller_pool
            .publish_chat_uploads(
                caller,
                scope,
                &Discussion,
                "big-batch",
                &[a.intent_id, b.intent_id]
            )
            .await,
        Err(FileError::Quota {
            limit: "chat_files_pool_bytes",
            max: 11,
            current: None,
            ..
        })
    ));
    let churn = local_service(
        &pool,
        root.path(),
        FileLimits {
            chat_admitted_bytes_per_window: 6,
            chat_issuance_per_window: 4,
            ..limits
        },
    );
    let over_admission =
        reserve_chat(&churn, &fixture, root.path(), "churn", "churn", b"123").await;
    assert!(matches!(
        churn
            .publish_chat_uploads(
                caller,
                scope,
                &Discussion,
                "churn",
                &[over_admission.intent_id]
            )
            .await,
        Err(FileError::Quota {
            limit: "chat_admitted_bytes_per_window",
            current: None,
            ..
        })
    ));
    assert!(matches!(
        churn
            .create_chat_upload_intent(
                caller,
                scope,
                &Discussion,
                "issue",
                upload("issue", 0, &digest(b""))
            )
            .await,
        Err(FileError::Quota {
            limit: "chat_issuance_per_window",
            current: None,
            ..
        })
    ));
    let live: i64 =
        sqlx::query_scalar("SELECT count(*) FROM fixture_attachments WHERE removed_at IS NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(live, 1);
    assert_eq!(
        files
            .usage(caller, scope)
            .await
            .unwrap()
            .chat_files_reserved_bytes,
        0
    );
    assert_eq!(
        files.usage(caller, scope).await.unwrap().chat_files_bytes,
        4
    );
}

#[tokio::test]
async fn legacy_workspace_initializes_usage_on_first_write_and_cannot_reclaim_when_archived() {
    let Some((_pg, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fixture = fixture(&pool, FileLimits::default()).await;
    let scope = WorkspaceScope {
        workspace_id: Uuid::new_v4(),
        ..fixture.scope
    };
    sqlx::query("INSERT INTO workspaces (organization_id, id, name) VALUES ($1,$2,'Legacy Core')")
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .execute(&pool)
        .await
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    let files = SpaceFiles::new(
        pool.clone(),
        fixture.authority.clone(),
        ObjectStore::Local(root.path().to_owned()),
    );
    let caller = fixture.caller();
    assert_eq!(
        files
            .usage(caller, scope)
            .await
            .unwrap()
            .space_files_reserved_bytes,
        0
    );
    let intent = reserve(&files, caller, scope, "one", 0, "one", b"first").await;
    assert_eq!(
        files
            .usage(caller, scope)
            .await
            .unwrap()
            .space_files_reserved_bytes,
        5
    );
    sqlx::query("UPDATE workspaces SET status = 'archived' WHERE (organization_id, id) = ($1,$2)")
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        files
            .cancel_upload_intent(caller, scope, intent.intent_id)
            .await,
        Err(FileError::Authority(AuthorityError::Denied))
    ));
    assert!(matches!(
        files
            .delete_path(caller, scope, &uri(scope, "one"), 1)
            .await,
        Err(FileError::Authority(AuthorityError::Denied))
    ));
    assert_eq!(
        files
            .usage(caller, scope)
            .await
            .unwrap()
            .space_files_reserved_bytes,
        5
    );
}

#[tokio::test]
async fn slow_payload_gc_does_not_starve_due_job_hooks() {
    struct CountedHook;

    impl DueJobHook for CountedHook {
        fn run<'a>(&'a self, _pool: &'a PgPool, _batch: u32) -> JobFuture<'a, DueJobOutcome> {
            Box::pin(std::future::ready(Ok(DueJobOutcome {
                processed: 1,
                next_wake_at: None,
            })))
        }
    }

    let Some((_pg, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let fixture = fixture(&pool, FileLimits::default()).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let sink = tokio::spawn(async move {
        // Accept a connection but never finish the HTTP response.
        let _connection = listener.accept().await.unwrap();
        std::future::pending::<()>().await;
    });
    let built = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(browser::secret(url)),
        storage: Some(PayloadStorage::S3(S3Storage {
            endpoint: endpoint.parse().unwrap(),
            bucket: "files".into(),
            region: "us-east-1".into(),
            access_key: browser::secret(S3_KEY),
            secret_key: browser::secret(S3_SECRET),
        })),
        ..ServerConfig::default()
    })
    .with_due_job_hook(CountedHook)
    .build_server()
    .await
    .unwrap();
    let first = "stage-00000000-0000-0000-0000-000000000001";
    let next = "stage-00000000-0000-0000-0000-000000000002";
    sqlx::query(
        "INSERT INTO blob_gc_jobs (storage_key, organization_id, workspace_id, not_before)
        VALUES ($3, $1, $2, clock_timestamp() - interval '2 seconds'),
               ($4, $1, $2, clock_timestamp() - interval '1 second')",
    )
    .bind(fixture.scope.organization_id)
    .bind(fixture.scope.workspace_id)
    .bind(first)
    .bind(next)
    .execute(&pool)
    .await
    .unwrap();

    let jobs = built.jobs.unwrap();
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        jobs.run_due_jobs(Some(100)),
    )
    .await;
    sink.abort();
    let result = result.expect("slow S3 DELETE starved due hooks").unwrap();
    assert_eq!(result.processed, 1, "only the due hook completed work");
    let due: bool = sqlx::query_scalar("SELECT $1 <= statement_timestamp()")
        .bind(result.next_wake_at.unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(due, "the next wake is due on the database clock");
    let rows: Vec<(String, i32, bool)> = sqlx::query_as(
        "SELECT storage_key, attempts, not_before <= clock_timestamp()
         FROM blob_gc_jobs ORDER BY storage_key",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows, [(first.into(), 1, false), (next.into(), 0, true)]);
}

#[tokio::test]
async fn soft_deleted_workspace_reclaims_org_quota_and_collects_all_payloads() {
    let Some((_db, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let limits = FileLimits {
        space_files_organization_bytes: Some(12),
        ..FileLimits::default()
    };
    let f = fixture(&pool, limits).await;
    let other = f.workspace(&pool).await;
    let root = tempfile::tempdir().unwrap();
    let files = SpaceFiles::new(
        pool.clone(),
        f.authority.clone(),
        ObjectStore::Local(root.path().into()),
    );
    let caller = f.caller();
    let live = reserve(&files, caller, other, "live", 0, "live", b"published").await;
    local_write(root.path(), &live, b"published").await;
    let version = files
        .publish_upload_intent(caller, other, live.intent_id)
        .await
        .unwrap();
    let uploading = reserve(
        &files,
        caller,
        other,
        "in-progress",
        0,
        "in-progress",
        b"abc",
    )
    .await;
    local_write(root.path(), &uploading, b"abc").await;
    let candidate = Uuid::new_v4().to_string();
    sqlx::query("UPDATE upload_intents SET status = 'publishing', candidate_key = $2, claim_generation = 1 WHERE intent_id = $1")
        .bind(uploading.intent_id).bind(&candidate).execute(&pool).await.unwrap();
    tokio::fs::write(root.path().join(&candidate), b"abc")
        .await
        .unwrap();
    let rejected = files
        .create_upload_intent(
            caller,
            f.scope,
            SpaceUpload {
                uri: &uri(f.scope, "still-full"),
                expected_revision: 0,
                upload: upload("full", 1, &digest(b"x")),
            },
        )
        .await;
    assert!(matches!(
        rejected,
        Err(FileError::Quota {
            limit: "space_files_organization_bytes",
            ..
        })
    ));

    let mut tx = pool.begin().await.unwrap();
    let stepped_up = HumanCaller {
        account_id: f.account,
    };
    f.authority
        .set_workspace_lifecycle(&mut tx, stepped_up, other, WorkspaceLifecycle::Delete)
        .await
        .unwrap()
        .commit(tx, &f.authority)
        .await
        .unwrap();
    let (used, reserved): (i64, i64) = sqlx::query_as("SELECT space_files_bytes, space_files_reserved_bytes FROM workspace_usage WHERE (organization_id, workspace_id) = ($1,$2)")
        .bind(other.organization_id).bind(other.workspace_id).fetch_one(&pool).await.unwrap();
    assert_eq!((used, reserved), (0, 0));
    let status: String =
        sqlx::query_scalar("SELECT status FROM upload_intents WHERE intent_id = $1")
            .bind(uploading.intent_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, "publishing", "payload retirement is a due job");
    let reused = publish_local(&files, &f, root.path(), "reused", b"twelvebytes!").await;
    assert_eq!(reused.size_bytes, 12);

    assert_eq!(files.run_file_jobs(100).await.unwrap().processed, 2);
    let status: String = sqlx::query_scalar("SELECT status FROM upload_intents WHERE intent_id=$1")
        .bind(uploading.intent_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "cancelled");
    assert!(!root.path().join(&version.storage_key).exists());
    assert!(!root.path().join(&candidate).exists());
    assert!(root.path().join(&uploading.stage_key).exists());
    force_jobs_due(&pool).await;
    files.run_file_jobs(100).await.unwrap();
    for key in [&live.stage_key, &uploading.stage_key, &candidate] {
        assert!(
            !root.path().join(key).exists(),
            "deleted Workspace key remains"
        );
    }
    assert!(root.path().join(&reused.storage_key).exists());
}

struct NoFifoScan;

impl ChatOwner for NoFifoScan {
    fn check_attach<'a>(
        &'a self,
        tx: &'a mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
        operation: &'a str,
    ) -> FileFuture<'a, usize> {
        Discussion.check_attach(tx, scope, actor, operation)
    }

    fn attach<'a>(
        &'a self,
        tx: &'a mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
        operation: &'a str,
        files: &'a [ChatFile],
    ) -> FileFuture<'a, ()> {
        Discussion.attach(tx, scope, actor, operation, files)
    }

    fn readable<'a>(
        &'a self,
        tx: &'a mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: WorkspaceScope,
        actor: FileActor,
        id: Uuid,
    ) -> FileFuture<'a, Option<ChatFile>> {
        Discussion.readable(tx, scope, actor, id)
    }

    fn fifo_page<'a>(
        &'a self,
        _: &'a mut PgConnection,
        _: Uuid,
        _: Option<(OffsetDateTime, Uuid, Uuid)>,
        _: i64,
    ) -> FileFuture<'a, Vec<owlspace_server::files::chat::ChatVictim>> {
        panic!("an upload with capacity must not consult the eviction index")
    }
}

#[tokio::test]
async fn chat_publication_with_available_capacity_skips_every_eviction_page() {
    let Some((_db, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let limits = chat_policy();
    let fixture = fixture(&pool, limits).await;
    chat_fixture(&pool).await;
    let root = tempfile::tempdir().unwrap();
    let files = local_service(&pool, root.path(), limits);
    for operation in ["first", "second"] {
        let stage = reserve_chat(
            &files,
            &fixture,
            root.path(),
            operation,
            operation,
            b"123456",
        )
        .await;
        files
            .publish_chat_uploads(
                fixture.caller(),
                fixture.scope,
                &NoFifoScan,
                operation,
                &[stage.intent_id],
            )
            .await
            .unwrap();
    }
    assert_eq!(
        files
            .usage(fixture.caller(), fixture.scope)
            .await
            .unwrap()
            .chat_files_bytes,
        12
    );
}

#[tokio::test]
async fn local_stage_has_one_writer_and_cancel_removes_payload_after_refunding_quota() {
    let Some((_db, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(&pool, FileLimits::default()).await;
    let root = tempfile::tempdir().unwrap();
    let files = SpaceFiles::new(
        pool.clone(),
        f.authority.clone(),
        ObjectStore::Local(root.path().into()),
    );
    let bytes = b"the only upload";
    let intent = reserve(&files, f.caller(), f.scope, "file", 0, "single", bytes).await;
    let (reading, started) = tokio::sync::oneshot::channel();
    let (proceed, resume) = tokio::sync::oneshot::channel();
    let stream = Box::pin(futures_util::stream::once(async move {
        reading.send(()).unwrap();
        resume.await.unwrap();
        Ok::<_, std::io::Error>(bytes.as_slice())
    }));
    let stage = files.stage_local_upload(f.caller(), f.scope, intent.intent_id, stream);
    let contenders = async {
        started.await.unwrap();
        let other = reserve(&files, f.caller(), f.scope, "other", 0, "independent", b"x").await;
        files
            .stage_local_upload(
                f.caller(),
                f.scope,
                other.intent_id,
                futures_util::stream::iter([Ok(b"x")]),
            )
            .await
            .unwrap();
        assert!(matches!(
            files
                .stage_local_upload(
                    f.caller(),
                    f.scope,
                    intent.intent_id,
                    futures_util::stream::iter([Ok(bytes)])
                )
                .await,
            Err(FileError::IntentUnavailable)
        ));
        proceed.send(()).unwrap();
    };
    let (result, ()) = tokio::join!(stage, contenders);
    result.unwrap();
    assert_eq!(
        tokio::fs::read(root.path().join(&intent.stage_key))
            .await
            .unwrap(),
        bytes
    );
    files
        .cancel_upload_intent(f.caller(), f.scope, intent.intent_id)
        .await
        .unwrap();
    let read_state = || {
        sqlx::query_as::<_, (i64, bool, bool)>(
            "SELECT u.space_files_reserved_bytes, i.local_stage_reserved,
                EXISTS (SELECT 1 FROM blob_gc_jobs b WHERE b.storage_key = i.stage_key)
             FROM upload_intents i JOIN workspace_usage u USING (organization_id, workspace_id)
             WHERE i.intent_id = $1",
        )
        .bind(intent.intent_id)
        .fetch_one(&pool)
    };
    let after_cancel = read_state().await.unwrap();
    assert_eq!(
        after_cancel.0, 1,
        "cancel must refund quota before returning"
    );

    // The request can return before the cleanup transaction releases the staging reservation.
    let settled = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let mut snapshot = after_cancel;
        while snapshot.1 {
            snapshot = read_state().await.unwrap();
        }
        snapshot
    })
    .await
    .expect("cancelled local stage cleanup did not release its reservation");
    assert_eq!(settled, (1, false, false));
    assert!(!root.path().join(&intent.stage_key).exists());
}

async fn cancel_with_obstructed_local_stage(
    files: &SpaceFiles,
    fixture: &Fixture,
    root: &std::path::Path,
    intent: &UploadIntent,
) -> std::path::PathBuf {
    // A directory at this key prevents deletion without writing the declared payload.
    let obstruction = root.join(&intent.stage_key);
    tokio::fs::create_dir(&obstruction).await.unwrap();
    files
        .cancel_upload_intent(fixture.caller(), fixture.scope, intent.intent_id)
        .await
        .unwrap();
    obstruction
}

#[tokio::test]
async fn local_chat_upload_reserves_both_stage_and_candidate() {
    const MIB: i64 = 1024 * 1024;
    const CAP: i64 = 1024 * MIB;
    let Some((_db, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let limits = FileLimits {
        space_files_organization_bytes: Some(384 * MIB),
        chat_files_pool_bytes: 128 * MIB,
        max_chat_file_size_bytes: 64 * MIB,
        ..FileLimits::default()
    };
    let f = fixture(&pool, limits).await;
    chat_fixture(&pool).await;
    let root = tempfile::tempdir().unwrap();
    let files = local_service(&pool, root.path(), limits);
    let sha256 = digest(b"admission checks only the declared size");
    let path = uri(f.scope, "space.txt");
    let reserve_space = |operation, size| {
        files.create_upload_intent(
            f.caller(),
            f.scope,
            SpaceUpload {
                uri: &path,
                expected_revision: 0,
                upload: upload(operation, size, &sha256),
            },
        )
    };
    let cancelled = reserve_space("cancelled", 384 * MIB).await.unwrap();
    cancel_with_obstructed_local_stage(&files, &f, root.path(), &cancelled).await;
    reserve_space("pending", 300 * MIB).await.unwrap();
    let reserve_chat = |operation, size| {
        files.create_chat_upload_intent(
            f.caller(),
            f.scope,
            &Discussion,
            "message",
            upload(operation, size, &sha256),
        )
    };
    // 40 MiB remain: one 32 MiB copy fits, but its stage and candidate cannot both fit.
    assert!(matches!(
        reserve_chat("over-cap", 32 * MIB).await,
        Err(FileError::Quota {
            limit: "local_staging_bytes",
            max: CAP,
            ..
        })
    ));
    reserve_chat("exact-cap", 20 * MIB).await.unwrap();
}

#[tokio::test]
async fn local_staging_cap_counts_cancelled_payloads_until_delete_succeeds() {
    const SIZE: i64 = 768 * 1024 * 1024;
    let Some((_db, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(
        &pool,
        FileLimits {
            space_files_organization_bytes: Some(SIZE),
            chat_files_pool_bytes: 128 * 1024 * 1024,
            ..FileLimits::default()
        },
    )
    .await;
    let root = tempfile::tempdir().unwrap();
    let files = SpaceFiles::new(
        pool.clone(),
        f.authority.clone(),
        ObjectStore::Local(root.path().into()),
    );
    let digest = digest(b"declared bytes do not need to be written to test admission");
    let path = uri(f.scope, "staging");
    let create = |operation| {
        files.create_upload_intent(
            f.caller(),
            f.scope,
            SpaceUpload {
                uri: &path,
                expected_revision: 0,
                upload: upload(operation, SIZE, &digest),
            },
        )
    };
    let intent = create("first").await.unwrap();
    let obstruction = cancel_with_obstructed_local_stage(&files, &f, root.path(), &intent).await;
    let held: (i64,bool,bool) = sqlx::query_as("SELECT u.space_files_reserved_bytes,i.local_stage_reserved,i.local_copy_reserved
        FROM upload_intents i JOIN workspace_usage u USING (organization_id,workspace_id) WHERE i.intent_id=$1")
        .bind(intent.intent_id).fetch_one(&pool).await.unwrap();
    assert_eq!(held, (0, true, false));
    assert!(matches!(
        create("second").await,
        Err(FileError::Quota {
            limit: "local_staging_bytes",
            ..
        })
    ));
    tokio::fs::remove_dir(obstruction).await.unwrap();
    files
        .cancel_upload_intent(f.caller(), f.scope, intent.intent_id)
        .await
        .unwrap();
    // Request-side cleanup can outlive cancellation. Do not run a GC sweep here.
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while sqlx::query_scalar::<_, bool>(
            "SELECT local_stage_reserved FROM upload_intents WHERE intent_id = $1",
        )
        .bind(intent.intent_id)
        .fetch_one(&pool)
        .await
        .unwrap()
        {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("cancellation cleanup did not release the local staging reservation");
    assert!(create("second").await.is_ok());
}

#[tokio::test]
async fn local_candidate_releases_physical_staging_capacity_on_first_sweep() {
    let Some((_db, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(&pool, FileLimits::default()).await;
    let root = tempfile::tempdir().unwrap();
    let files = SpaceFiles::new(
        pool.clone(),
        f.authority.clone(),
        ObjectStore::Local(root.path().into()),
    );
    let intent = reserve(
        &files,
        f.caller(),
        f.scope,
        "cancel-copy",
        0,
        "cancel-copy",
        b"file",
    )
    .await;
    let key = Uuid::new_v4().to_string();
    sqlx::query("UPDATE upload_intents SET status='publishing',candidate_key=$2,claim_generation=1 WHERE intent_id=$1")
        .bind(intent.intent_id).bind(&key).execute(&pool).await.unwrap();
    tokio::fs::write(root.path().join(&key), b"file")
        .await
        .unwrap();
    files
        .cancel_upload_intent(f.caller(), f.scope, intent.intent_id)
        .await
        .unwrap();
    let due: bool = sqlx::query_scalar(
        "SELECT recheck_at IS NULL AND not_before <= now() FROM blob_gc_jobs WHERE storage_key=$1",
    )
    .bind(&key)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(due);
    files.run_file_jobs(10).await.unwrap();
    let released: bool = sqlx::query_scalar("SELECT NOT local_copy_reserved AND NOT EXISTS
        (SELECT 1 FROM blob_gc_jobs WHERE storage_key=i.candidate_key) FROM upload_intents i WHERE i.intent_id=$1")
        .bind(intent.intent_id).fetch_one(&pool).await.unwrap();
    assert!(released);
    assert!(!root.path().join(key).exists());
}

#[tokio::test]
async fn file_gc_prefix_progress_survives_replacement_core_and_wraps() {
    let Some((_db, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(&pool, FileLimits::default()).await;
    let healthy = f.workspace(&pool).await;
    let root = tempfile::tempdir().unwrap();
    let core = || {
        SpaceFiles::new(
            pool.clone(),
            f.authority.clone(),
            ObjectStore::Local(root.path().into()),
        )
    };
    let files = core();
    for n in 0..36 {
        let name = format!("busy-{n}");
        reserve(&files, f.caller(), f.scope, &name, 0, &name, b"a").await;
    }
    let ready = reserve(&files, f.caller(), healthy, "ready", 0, "ready", b"b").await;
    sqlx::query("UPDATE upload_intents SET expires_at=now()-CASE WHEN workspace_id=$1 THEN interval '3 hours' ELSE interval '1 hour' END")
        .bind(f.scope.workspace_id).execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO blob_gc_jobs (storage_key,organization_id,workspace_id,not_before)
        SELECT gen_random_uuid()::text,$1,$2,now()-interval '3 hours' FROM generate_series(1,36)",
    )
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .execute(&pool)
    .await
    .unwrap();
    let ready_blob = Uuid::new_v4().to_string();
    tokio::fs::write(root.path().join(&ready_blob), b"retired")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO blob_gc_jobs (storage_key,organization_id,workspace_id,not_before)
        VALUES ($1,$2,$3,now()-interval '2 hours')",
    )
    .bind(&ready_blob)
    .bind(healthy.organization_id)
    .bind(healthy.workspace_id)
    .execute(&pool)
    .await
    .unwrap();
    let mut guard = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
        .bind(f.scope.workspace_id)
        .execute(&mut *guard)
        .await
        .unwrap();
    assert_eq!(files.run_file_jobs(1).await.unwrap().processed, 0);
    assert!(root.path().join(&ready_blob).exists());

    let replacement = core();
    assert_eq!(replacement.run_file_jobs(1).await.unwrap().processed, 2);
    assert!(!root.path().join(&ready_blob).exists());
    let status: String = sqlx::query_scalar("SELECT status FROM upload_intents WHERE intent_id=$1")
        .bind(ready.intent_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "expired");
    guard.rollback().await.unwrap();
    for _ in 0..3 {
        replacement.run_file_jobs(100).await.unwrap();
    }
    let left: (i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM upload_intents WHERE status='pending'),(SELECT count(*) FROM blob_gc_jobs)")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(left, (0, 0));
}

#[tokio::test]
async fn file_gc_checkpoints_busy_expiry_before_collecting_blobs() {
    let Some((_db, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(&pool, FileLimits::default()).await;
    let root = tempfile::tempdir().unwrap();
    let files = SpaceFiles::new(
        pool.clone(),
        f.authority.clone(),
        ObjectStore::Local(root.path().into()),
    );
    // Each distinct scope takes a lock timeout. Their prefix would use the full pass.
    let busy = sqlx::query("WITH busy AS (
        INSERT INTO workspaces (organization_id,id,name)
        SELECT $1,gen_random_uuid(),'Busy' FROM generate_series(1,180) RETURNING id
    ) INSERT INTO upload_intents (intent_id,organization_id,workspace_id,pool,actor_account_id,
        operation_id,canonical_path,expected_revision,content_type,declared_size_bytes,declared_sha256,stage_key,expires_at)
    SELECT gen_random_uuid(),$1,id,'space_files',$2,'expired','expired',0,'application/octet-stream',
        1,repeat('0',64),'stage-'||gen_random_uuid()::text,now()-interval '1 hour' FROM busy")
        .bind(f.scope.organization_id).bind(f.account).execute(&pool).await.unwrap();
    assert_eq!(busy.rows_affected(), 180);
    let key = Uuid::new_v4().to_string();
    tokio::fs::write(root.path().join(&key), b"retired")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO blob_gc_jobs (storage_key,organization_id,workspace_id,not_before)
        VALUES ($1,$2,$3,now()-interval '1 hour')",
    )
    .bind(&key)
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .execute(&pool)
    .await
    .unwrap();
    let mut locked = pool.begin().await.unwrap();
    let rows =
        sqlx::query("SELECT id FROM workspaces WHERE organization_id=$1 AND id<>$2 FOR UPDATE")
            .bind(f.scope.organization_id)
            .bind(f.scope.workspace_id)
            .fetch_all(&mut *locked)
            .await
            .unwrap();
    assert_eq!(rows.len(), 180);

    assert_eq!(files.run_file_jobs(180).await.unwrap().processed, 1);
    let checkpointed: bool = sqlx::query_scalar(
        "SELECT EXISTS (
        SELECT 1 FROM due_scan_cursors c JOIN upload_intents i ON i.intent_id=c.id
        WHERE c.queue='file-intent' AND c.generation>0 AND i.status='pending')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(checkpointed, "expiry saved its busy prefix before yielding");
    assert!(
        !root.path().join(key).exists(),
        "blob GC ran in the same pass"
    );
    locked.rollback().await.unwrap();
}

#[tokio::test]
async fn file_gc_skips_busy_workspaces_and_visits_healthy_payloads() {
    let Some((_db, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(&pool, FileLimits::default()).await;
    let healthy = f.workspace(&pool).await;
    let root = tempfile::tempdir().unwrap();
    let files = SpaceFiles::new(
        pool.clone(),
        f.authority.clone(),
        ObjectStore::Local(root.path().into()),
    );
    let busy_key = Uuid::new_v4().to_string();
    let ready_key = Uuid::new_v4().to_string();
    for (scope, key, hours) in [(f.scope, &busy_key, 2_i32), (healthy, &ready_key, 1)] {
        tokio::fs::write(root.path().join(key), b"retired")
            .await
            .unwrap();
        sqlx::query("INSERT INTO blob_gc_jobs(storage_key,organization_id,workspace_id,not_before) VALUES ($1,$2,$3,now()-make_interval(hours=>$4))")
            .bind(key).bind(scope.organization_id).bind(scope.workspace_id).bind(hours).execute(&pool).await.unwrap();
    }
    let mut lock = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
        .bind(f.scope.workspace_id)
        .execute(&mut *lock)
        .await
        .unwrap();
    let batch = tokio::time::timeout(std::time::Duration::from_secs(2), files.run_file_jobs(1))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(batch.processed, 1);
    assert!(!root.path().join(ready_key).exists());
    assert!(root.path().join(busy_key).exists());

    // The first tick made real progress and can continue immediately. Only busy
    // work remains on the next tick, so the overdue row must not cause a loop.
    let stalled = files.run_file_jobs(1).await.unwrap();
    assert_eq!(stalled.processed, 0);
    assert!(stalled.next_wake_at.unwrap() > OffsetDateTime::now_utc() + Duration::seconds(25));
    let future_expiry: OffsetDateTime = sqlx::query_scalar(
        "INSERT INTO upload_intents (intent_id,organization_id,workspace_id,pool,actor_account_id,
          operation_id,canonical_path,expected_revision,content_type,declared_size_bytes,declared_sha256,stage_key,expires_at)
         VALUES (gen_random_uuid(),$1,$2,'space_files',$3,'upcoming','upcoming',0,
          'application/octet-stream',1,repeat('0',64),'stage-'||gen_random_uuid()::text,
          clock_timestamp()+interval '20 seconds') RETURNING expires_at",
    )
    .bind(healthy.organization_id)
    .bind(healthy.workspace_id)
    .bind(f.account)
    .fetch_one(&pool)
    .await
    .unwrap();
    let stalled = files.run_file_jobs(1).await.unwrap();
    assert_eq!(stalled.processed, 0);
    assert_eq!(stalled.next_wake_at, Some(future_expiry));

    lock.rollback().await.unwrap();
    assert_eq!(files.run_file_jobs(10).await.unwrap().processed, 1);
}

#[tokio::test]
async fn file_retirement_defers_a_locked_workspace_and_preserves_earlier_file_wake() {
    let Some((_db, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(&pool, FileLimits::default()).await;
    let root = tempfile::tempdir().unwrap();
    let files = SpaceFiles::new(
        pool.clone(),
        f.authority.clone(),
        ObjectStore::Local(root.path().into()),
    );
    let busy = f.workspace(&pool).await;
    sqlx::query(
        "UPDATE workspaces SET status='deleted',deleted_at=now()-interval '1 hour' WHERE id=$1",
    )
    .bind(busy.workspace_id)
    .execute(&pool)
    .await
    .unwrap();
    let mut held = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
        .bind(busy.workspace_id)
        .execute(&mut *held)
        .await
        .unwrap();

    let before = OffsetDateTime::now_utc();
    let retry = files.run_file_jobs(32).await.unwrap().next_wake_at.unwrap();
    assert!(
        (before + Duration::seconds(30)..=OffsetDateTime::now_utc() + Duration::seconds(30))
            .contains(&retry)
    );
    let future: OffsetDateTime = sqlx::query_scalar(
        "INSERT INTO blob_gc_jobs (storage_key,organization_id,workspace_id,not_before)
         VALUES (gen_random_uuid()::text,$1,$2,clock_timestamp()+interval '20 seconds') RETURNING not_before",
    ).bind(f.scope.organization_id).bind(f.scope.workspace_id).fetch_one(&pool).await.unwrap();
    assert_eq!(
        files.run_file_jobs(32).await.unwrap().next_wake_at,
        Some(future)
    );
    held.rollback().await.unwrap();
    assert_eq!(
        files.run_file_jobs(32).await.unwrap().next_wake_at,
        Some(future)
    );
    let retired: bool =
        sqlx::query_scalar("SELECT files_retired_at IS NOT NULL FROM workspaces WHERE id=$1")
            .bind(busy.workspace_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(retired);
}

#[tokio::test]
async fn file_retirement_crosses_a_locked_prefix_of_thirty_two_workspaces() {
    let Some((_db, _, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(&pool, FileLimits::default()).await;
    let root = tempfile::tempdir().unwrap();
    let files = SpaceFiles::new(
        pool.clone(),
        f.authority.clone(),
        ObjectStore::Local(root.path().into()),
    );
    let ready = f.workspace(&pool).await;
    sqlx::query(
        "UPDATE workspaces SET status='deleted',deleted_at=now()-interval '1 hour' WHERE id=$1",
    )
    .bind(ready.workspace_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO workspaces (organization_id,id,name,status,deleted_at)
        SELECT $1,gen_random_uuid(),'Busy','deleted',now()-interval '2 hours' FROM generate_series(1,32)")
        .bind(f.scope.organization_id).execute(&pool).await.unwrap();
    let mut held = pool.begin().await.unwrap();
    let locked = sqlx::query("SELECT id FROM workspaces WHERE organization_id=$1 AND status='deleted' AND id<>$2 FOR UPDATE")
        .bind(f.scope.organization_id).bind(ready.workspace_id).fetch_all(&mut *held).await.unwrap();
    assert_eq!(locked.len(), 32);

    // The committed cursor lets the tail run even if a slow database needs a second pass.
    for _ in 0..4 {
        files.run_file_jobs(1).await.unwrap();
        let retired: bool =
            sqlx::query_scalar("SELECT files_retired_at IS NOT NULL FROM workspaces WHERE id=$1")
                .bind(ready.workspace_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        if retired {
            held.rollback().await.unwrap();
            return;
        }
    }
    panic!("a busy prefix starved the next eligible Workspace");
}
