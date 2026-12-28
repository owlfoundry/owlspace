use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    http::{Method, Request, StatusCode as S, header},
    response::Response,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use owlspace_server::config::S3Storage;
use owlspace_types::files::{
    OrganizationUsageResponse, SpaceFileDetails, SpaceFileDownload, SpaceFileDownloadBatch,
    SpaceFileManifest, SpaceFileUploadIntent, SpaceFileUploadTarget, SpaceFileVersion,
    SpaceFilesResponse, WorkspaceUsageResponse,
};
use ring::hmac;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tower::ServiceExt as _;

use super::{
    FileLimits, PayloadStorage, ServerBuilder, ServerConfig, TestLimits, Uuid,
    browser::{self, BROWSER, Browser, ORIGIN, PASSWORD, expect, secret},
    common, digest,
};

const MACHINE: &str = "/api/machine";
const SHARED_SECRET: &str = "test-shared-file-download-signing-key";
const REPLAY: &str = "x-owlspace-replay-cursor";

#[derive(Clone, Copy)]
enum Who<'a> {
    Browser(&'a Browser),
    Bearer(&'a str),
    Anonymous,
}

impl Who<'_> {
    fn request(self, method: Method, path: &str) -> http_builder::Builder {
        let request = Request::builder().method(method).uri(path);
        match self {
            Self::Browser(session) => request
                .header(header::COOKIE, &session.cookie)
                .header(header::ORIGIN, ORIGIN)
                .header("x-owlspace-csrf", &session.csrf),
            Self::Bearer(token) => request.header(header::AUTHORIZATION, format!("Bearer {token}")),
            Self::Anonymous => request,
        }
    }
}

use axum::http::request as http_builder;

async fn send(app: &Router, request: http_builder::Builder, body: Body) -> Response {
    app.clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap()
}

async fn call(app: &Router, who: Who<'_>, method: Method, path: &str, json: Value) -> Response {
    let request = who.request(method, path);
    if json.is_null() {
        send(app, request, Body::empty()).await
    } else {
        send(
            app,
            request.header(header::CONTENT_TYPE, "application/json"),
            Body::from(json.to_string()),
        )
        .await
    }
}

async fn read<T: DeserializeOwned>(response: Response, status: S) -> T {
    serde_json::from_value(expect(response, status).await).unwrap()
}

struct HttpFixture {
    app: Router,
    owner: Browser,
    org: Uuid,
    workspace: Uuid,
}

impl HttpFixture {
    async fn new(url: String, pool: &sqlx::PgPool, storage: PayloadStorage) -> Self {
        Self::with_external_bytes(url, pool, storage, 0).await
    }

    async fn with_external_bytes(
        url: String,
        pool: &sqlx::PgPool,
        storage: PayloadStorage,
        external: i64,
    ) -> Self {
        let app = ServerBuilder::single_organization(ServerConfig {
            database_url: Some(secret(url)),
            storage: Some(storage),
            auth_local_signup_enabled: true,
            bootstrap_admin_email: Some("owner@example.test".into()),
            bootstrap_admin_password: Some(secret(PASSWORD)),
            internal_shared_secret: Some(secret(SHARED_SECRET)),
            ..ServerConfig::default()
        })
        .with_quota_policy(TestLimits(FileLimits {
            max_file_size_bytes: 128 * 1024,
            space_files_organization_bytes: Some(128 * 1024 + external),
            external_organization_bytes: external,
            ..FileLimits::default()
        }))
        .build()
        .await
        .unwrap();
        let (owner, _) = browser::login(&app, "owner@example.test", PASSWORD).await;
        let (org, workspace) = sqlx::query_as("SELECT id, default_workspace_id FROM organizations")
            .fetch_one(pool)
            .await
            .unwrap();
        Self {
            app,
            owner,
            org,
            workspace,
        }
    }

    async fn status(&self, who: Who<'_>, method: Method, path: &str, status: S) -> Value {
        expect(
            call(&self.app, who, method, path, Value::Null).await,
            status,
        )
        .await
    }

    fn browser(&self) -> Who<'_> {
        Who::Browser(&self.owner)
    }

    fn ws(&self, surface: &str) -> String {
        format!(
            "{surface}/organizations/{}/workspaces/{}",
            self.org, self.workspace
        )
    }

    fn org_usage(&self, surface: &str) -> String {
        format!("{surface}/organizations/{}/usage", self.org)
    }

    async fn pat(&self, scope: &str, surface: &str) -> String {
        let issued = expect(
            call(
                &self.app,
                self.browser(),
                Method::POST,
                &format!("{BROWSER}/pats"),
                json!({
                    "organization_id": self.org,
                    "workspaces": [{"workspace_id": self.workspace, "scope": scope}],
                    "label": "File transport", "surface": surface,
                }),
            )
            .await,
            S::CREATED,
        )
        .await;
        issued["token"].as_str().unwrap().to_owned()
    }

    async fn agent(&self) -> (String, String) {
        let approval = expect(
            call(
                &self.app,
                self.browser(),
                Method::POST,
                &format!("{BROWSER}/organizations/{}/machine-enrollments", self.org),
                json!({"kind":"local_daemon", "workspace_ids":[self.workspace]}),
            )
            .await,
            S::CREATED,
        )
        .await;
        let machine = Uuid::new_v4();
        let issued = expect(
            call(
                &self.app,
                Who::Anonymous,
                Method::POST,
                &format!("{MACHINE}/enrollments/redeem"),
                json!({"code": approval["code"], "machine_id":machine, "organization_id":self.org,
                   "installation_id":Uuid::new_v4(), "name":"File test Machine"}),
            )
            .await,
            S::CREATED,
        )
        .await;
        let agent = expect(call(&self.app, self.browser(), Method::POST,
            &format!("{}/machines/{machine}/agents", self.ws(BROWSER)),
            json!({"agent_id":Uuid::new_v4(), "name":"File test Agent", "permissions":["read","write"]})).await, S::CREATED).await;
        (
            issued["credential"].as_str().unwrap().into(),
            agent["credential"].as_str().unwrap().into(),
        )
    }

    async fn create(&self, who: Who<'_>, root: &str, input: Value) -> SpaceFileUploadIntent {
        read(
            call(
                &self.app,
                who,
                Method::POST,
                &format!("{root}/space-files/upload-intents"),
                input,
            )
            .await,
            S::CREATED,
        )
        .await
    }

    async fn publish(&self, who: Who<'_>, root: &str, id: Uuid) -> SpaceFileVersion {
        read(
            call(
                &self.app,
                who,
                Method::POST,
                &format!("{root}/space-files/upload-intents/{id}/publish"),
                Value::Null,
            )
            .await,
            S::OK,
        )
        .await
    }
}

fn upload(path: &str, revision: i64, operation_id: &str, bytes: &[u8]) -> Value {
    json!({"path": path, "expected_revision": revision, "operation_id": operation_id,
        "declared_size_bytes": bytes.len(), "sha256": digest(bytes), "content_type": "text/html"})
}

fn local_url(intent: &SpaceFileUploadIntent) -> &str {
    let SpaceFileUploadTarget::Local { url } = &intent.upload else {
        panic!("expected local target")
    };
    url
}

async fn put(app: &Router, who: Who<'_>, path: &str, chunks: Vec<Bytes>) -> Response {
    let stream = futures_util::stream::iter(chunks.into_iter().map(Ok::<_, std::io::Error>));
    send(
        app,
        who.request(Method::PUT, path),
        Body::from_stream(stream),
    )
    .await
}

fn version_path(root: &str, version: &SpaceFileVersion) -> String {
    format!(
        "{root}/space-files/{}/versions/{}",
        version.path_id, version.version_id
    )
}

fn expired_download(url: &str) -> String {
    let bytes = URL_SAFE_NO_PAD
        .decode(url.strip_prefix("/downloads/").unwrap())
        .unwrap();
    let mut claims: Value = serde_json::from_slice(&bytes[..bytes.len() - 32]).unwrap();
    claims["exp"] = json!(time::OffsetDateTime::now_utc().unix_timestamp() - 1);
    let root = hmac::Key::new(hmac::HMAC_SHA256, SHARED_SECRET.as_bytes());
    let purpose = hmac::sign(&root, b"owlspace/file-download:v1:GET");
    let key = hmac::Key::new(hmac::HMAC_SHA256, purpose.as_ref());
    let mut expired = serde_json::to_vec(&claims).unwrap();
    expired.extend_from_slice(hmac::sign(&key, &expired).as_ref());
    format!("/downloads/{}", URL_SAFE_NO_PAD.encode(expired))
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn manifests_and_batches_are_exact_scoped_and_validated() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let files = tempfile::tempdir().unwrap();
    let f = HttpFixture::new(url, &pool, PayloadStorage::Local(files.path().into())).await;
    let owner = f.browser();
    let root = f.ws(BROWSER);
    let manifest = format!("{root}/space-files/manifest");
    let download = format!("{root}/space-files/download-batch");
    let stage = format!("pages/{}/site.html", Uuid::new_v4());
    let payload = b"<p>file</p>";
    let paths = ["notes/100% done.html", &stage];
    let mut refs = Vec::new();
    for (index, path) in paths.into_iter().enumerate() {
        let pending = f
            .create(
                owner,
                &root,
                upload(path, 0, &format!("batch-{index}"), payload),
            )
            .await;
        expect(
            put(
                &f.app,
                owner,
                local_url(&pending),
                vec![Bytes::from_static(payload)],
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
        refs.push(f.publish(owner, &root, pending.intent_id).await);
    }
    let response = call(
        &f.app,
        owner,
        Method::POST,
        &manifest,
        json!({"paths": [paths[1], paths[0], "missing"]}),
    )
    .await;
    let long_manifest = json!({"paths": (0..1000).map(|index| format!("{}/{index}.html", "nested".repeat(15))).collect::<Vec<_>>()});
    assert!(long_manifest.to_string().len() > 64 * 1024);
    let empty = read::<SpaceFileManifest>(
        call(&f.app, owner, Method::POST, &manifest, long_manifest).await,
        S::OK,
    )
    .await;
    assert!(empty.items.is_empty());
    let items = read::<SpaceFileManifest>(response, S::OK).await.items;
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].path.canonical_path, paths[0]);
    assert_eq!(items[0].current_version.as_ref().unwrap(), &refs[0]);
    for invalid in [
        json!(["../bad"]),
        json!(["a", "A"]),
        json!(["a/b", "A/c"]),
        json!(["Σ.txt", "ς.txt"]),
        json!(["S/f.txt", "ſ/f.txt"]),
        json!(["a", "a/b"]),
        json!(["a", "a"]),
        json!(["COM1.txt"]),
    ] {
        expect(
            call(
                &f.app,
                owner,
                Method::POST,
                &manifest,
                json!({"paths": invalid}),
            )
            .await,
            S::BAD_REQUEST,
        )
        .await;
    }
    let ordered: Vec<_> = refs
        .iter()
        .rev()
        .map(|version| json!({"path_id": version.path_id, "version_id": version.version_id}))
        .collect();
    let request = json!({"files": ordered});
    assert!(
        !call(
            &f.app,
            Who::Anonymous,
            Method::POST,
            &download,
            request.clone()
        )
        .await
        .status()
        .is_success()
    );
    let other_drive = format!("{download}?scope=organization");
    expect(
        call(&f.app, owner, Method::POST, &other_drive, request.clone()).await,
        S::NOT_FOUND,
    )
    .await;
    let response = call(&f.app, owner, Method::POST, &download, request).await;
    let tickets = read::<SpaceFileDownloadBatch>(response, S::OK)
        .await
        .downloads;
    assert_eq!(tickets.len(), 2);
    let first = call(
        &f.app,
        Who::Anonymous,
        Method::GET,
        &tickets[0].url,
        Value::Null,
    )
    .await;
    assert_eq!(first.status(), S::OK);
    assert!(
        first.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .contains("site.html")
    );
    assert_eq!(
        to_bytes(first.into_body(), 1024).await.unwrap().as_ref(),
        payload
    );

    let cleanup = format!(
        "{root}/space-files/{}/staging?expected_revision=1",
        refs[1].path_id
    );
    sqlx::query("UPDATE space_file_versions SET read_pinned_until = now() + interval '10 minutes' WHERE version_id = $1")
        .bind(refs[1].version_id).execute(&pool).await.unwrap();
    assert_eq!(
        f.status(owner, Method::DELETE, &cleanup, S::CONFLICT).await["code"],
        "file_referenced"
    );
    sqlx::query("UPDATE space_file_versions SET read_pinned_until = NULL WHERE version_id = $1")
        .bind(refs[1].version_id)
        .execute(&pool)
        .await
        .unwrap();
    f.status(owner, Method::DELETE, &cleanup, S::OK).await;
    let ordinary = format!(
        "{root}/space-files/{}/staging?expected_revision=1",
        refs[0].path_id
    );
    f.status(owner, Method::DELETE, &ordinary, S::BAD_REQUEST)
        .await;
    let tombstone = read::<SpaceFileManifest>(
        call(
            &f.app,
            owner,
            Method::POST,
            &manifest,
            json!({"paths": [stage]}),
        )
        .await,
        S::OK,
    )
    .await
    .items
    .pop()
    .unwrap();
    assert_eq!(tombstone.path.revision, 2);
    assert!(tombstone.current_version.is_none());
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn local_http_streams_and_replays_browser_and_machine_publications() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let files = tempfile::tempdir().unwrap();
    let f = HttpFixture::new(url, &pool, PayloadStorage::Local(files.path().into())).await;
    let owner = f.browser();
    let root = f.ws(BROWSER);
    let machine_root = f.ws(MACHINE);
    let listing = format!("{root}/space-files?prefix=dir%2F");
    let initial_snapshot = call(&f.app, owner, Method::GET, &listing, Value::Null).await;
    let cursor = initial_snapshot.headers()[REPLAY]
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        read::<SpaceFilesResponse>(initial_snapshot, S::OK)
            .await
            .paths,
        []
    );

    let path = "dir/100%2F done.html";
    let binary = Bytes::from(vec![0x7b; 96 * 1024]);
    let first = f
        .create(owner, &root, upload(path, 0, "browser-first", &binary))
        .await;
    let usage: WorkspaceUsageResponse = read(
        call(
            &f.app,
            owner,
            Method::GET,
            &format!("{root}/usage"),
            Value::Null,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(usage.files.space_files.reserved, 96 * 1024);
    assert_eq!(usage.files.space_files.max_file_size_bytes, 128 * 1024);
    let oversized = Bytes::from(vec![0; binary.len() + 1]);
    let wrong = Bytes::from(vec![0; binary.len()]);
    for chunk in [oversized, wrong, binary.slice(..1)] {
        assert_eq!(
            expect(
                put(&f.app, owner, local_url(&first), vec![chunk]).await,
                S::UNPROCESSABLE_ENTITY
            )
            .await["code"],
            "payload_verification_failed"
        );
    }
    expect(
        put(
            &f.app,
            owner,
            local_url(&first),
            vec![binary.slice(..40_000), binary.slice(40_000..)],
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let duplicate = put(&f.app, owner, local_url(&first), vec![binary.clone()]).await;
    assert_eq!(
        expect(duplicate, S::CONFLICT).await["code"],
        "intent_unavailable"
    );
    let first = f.publish(owner, &root, first.intent_id).await;
    let snapshot = call(&f.app, owner, Method::GET, &listing, Value::Null).await;
    assert_ne!(snapshot.headers()[REPLAY], cursor.as_str());
    let listed: SpaceFilesResponse = read(snapshot, S::OK).await;
    assert_eq!(listed.paths.len(), 1);
    assert_eq!(listed.paths[0].canonical_path, path);
    assert_eq!(listed.paths[0].current_version_id, Some(first.version_id));
    assert_eq!(listed.paths[0].revision, 1);
    let by_path: SpaceFileDetails = read(
        call(
            &f.app,
            owner,
            Method::GET,
            &format!("{root}/space-files/by-path?path=dir%2F100%252F+done.html"),
            Value::Null,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(by_path.current_version, Some(first.clone()));
    f.status(
        owner,
        Method::GET,
        &format!("{root}/space-files/by-path?path=dir%2F..%2Fsecret"),
        S::BAD_REQUEST,
    )
    .await;
    f.status(
        owner,
        Method::GET,
        &format!("{root}/space-files/by-path?path=dir%2F100%2F+done.html"),
        S::NOT_FOUND,
    )
    .await;

    let pat = f.pat("write", "all").await;
    let (_, agent) = f.agent().await;
    let machine_list = call(
        &f.app,
        Who::Bearer(&pat),
        Method::GET,
        &format!("{machine_root}/space-files"),
        Value::Null,
    )
    .await;
    assert!(!machine_list.headers().contains_key(REPLAY));
    assert_eq!(
        read::<SpaceFilesResponse>(machine_list, S::OK).await.paths,
        listed.paths
    );
    for (revision, token, bytes) in [
        (1, &pat, b"pat".as_slice()),
        (2, &agent, b"agent".as_slice()),
    ] {
        let machine = Who::Bearer(token);
        let staged = f
            .create(
                machine,
                &machine_root,
                upload(path, revision, "replacement", bytes),
            )
            .await;
        expect(
            put(
                &f.app,
                machine,
                local_url(&staged),
                vec![Bytes::copy_from_slice(bytes)],
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
        let version = f.publish(machine, &machine_root, staged.intent_id).await;
        assert_eq!(version.path_id, first.path_id);
        assert_ne!(version.version_id, first.version_id);
        assert_eq!(version.sha256, digest(bytes));
    }
    let previous: SpaceFileVersion = read(
        call(
            &f.app,
            Who::Bearer(&agent),
            Method::GET,
            &version_path(&machine_root, &first),
            Value::Null,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(previous, first);

    let download: SpaceFileDownload = read(
        call(
            &f.app,
            owner,
            Method::POST,
            &format!("{}/download", version_path(&root, &first)),
            Value::Null,
        )
        .await,
        S::OK,
    )
    .await;
    let response = call(
        &f.app,
        Who::Anonymous,
        Method::GET,
        &download.url,
        Value::Null,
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
            .starts_with("attachment; ")
    );
    assert!(!response.headers().contains_key(header::SET_COOKIE));
    assert_eq!(
        to_bytes(response.into_body(), binary.len()).await.unwrap(),
        binary
    );
    let mut tampered = URL_SAFE_NO_PAD
        .decode(download.url.strip_prefix("/downloads/").unwrap())
        .unwrap();
    *tampered.last_mut().unwrap() ^= 1;
    let tampered = format!("/downloads/{}", URL_SAFE_NO_PAD.encode(tampered));
    // A valid session does not rescue an invalid capability.
    for url in [tampered, expired_download(&download.url)] {
        f.status(owner, Method::GET, &url, S::UNAUTHORIZED).await;
    }
    f.status(Who::Anonymous, Method::HEAD, &download.url, S::NOT_FOUND)
        .await;

    let delete = format!(
        "{machine_root}/space-files/{}?expected_revision=3",
        first.path_id
    );
    let tombstone = f
        .status(Who::Bearer(&agent), Method::DELETE, &delete, S::OK)
        .await;
    assert_eq!(tombstone["revision"], 4);
    assert_eq!(tombstone["current_version_id"], Value::Null);
    let replay = f
        .status(
            owner,
            Method::GET,
            &format!("{root}/events?resource_kind=space_file&cursor={cursor}"),
            S::OK,
        )
        .await;
    let events: Vec<_> = replay["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["event_type"].as_str().unwrap())
        .collect();
    assert_eq!(
        events,
        [
            "space_file.published",
            "space_file.replaced",
            "space_file.replaced",
            "space_file.deleted"
        ]
    );
    assert_eq!(
        read::<SpaceFilesResponse>(
            call(&f.app, owner, Method::GET, &listing, Value::Null).await,
            S::OK
        )
        .await
        .paths,
        []
    );
}

#[tokio::test]
async fn usage_reports_deployment_audit_retention_and_organization_override() {
    use owlspace_server::authority::AuthorityLimits;
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let config = ServerConfig {
        database_url: Some(secret(url)),
        storage: Some(PayloadStorage::Local(root.path().into())),
        auth_local_signup_enabled: true,
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        audit_retention_days: Some(30),
        ..ServerConfig::default()
    };
    for (policy, expected) in [(None, 30), (Some(7), 7)] {
        let app = ServerBuilder::single_organization(config.clone())
            .with_quota_policy(AuthorityLimits {
                audit_retention_days: policy,
                ..AuthorityLimits::default()
            })
            .build()
            .await
            .unwrap();
        let (owner, _) = browser::login(&app, "owner@example.test", PASSWORD).await;
        let (org, workspace): (Uuid, Uuid) =
            sqlx::query_as("SELECT id,default_workspace_id FROM organizations")
                .fetch_one(&pool)
                .await
                .unwrap();
        for path in [
            format!("{BROWSER}/organizations/{org}/usage"),
            format!("{BROWSER}/organizations/{org}/workspaces/{workspace}/usage"),
        ] {
            let value = expect(
                call(&app, Who::Browser(&owner), Method::GET, &path, Value::Null).await,
                S::OK,
            )
            .await;
            assert_eq!(value["audit_retention_days"], json!(expected), "{path}");
        }
    }
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn file_http_authority_proof_quota_and_reclamation() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let files = tempfile::tempdir().unwrap();
    let f = HttpFixture::new(url, &pool, PayloadStorage::Local(files.path().into())).await;
    let owner = f.browser();
    let root = f.ws(BROWSER);
    let m = f.ws(MACHINE);
    let create = format!("{root}/space-files/upload-intents");
    let input = upload("test.html", 0, "owner-publish", b"data");
    let bad_origin = browser::request(
        &f.app,
        Method::POST,
        &create,
        input.clone(),
        Some(&f.owner),
        "https://example.invalid",
    )
    .await;
    let no_csrf = Request::builder()
        .method(Method::POST)
        .uri(&create)
        .header(header::COOKIE, &f.owner.cookie)
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/json");
    let no_csrf = send(&f.app, no_csrf, Body::from(input.to_string())).await;
    for response in [bad_origin, no_csrf] {
        assert_eq!(
            expect(response, S::FORBIDDEN).await["code"],
            "invalid_browser_proof"
        );
    }
    let quota = expect(
        call(
            &f.app,
            owner,
            Method::POST,
            &create,
            upload("large", 0, "quota", &vec![0; 128 * 1024 + 1]),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    assert_eq!(
        quota,
        json!({"code":"quota_exceeded", "scope":"workspace", "metric":"max_file_size_bytes", "limit":128 * 1024, "current":0})
    );
    let initial = f.create(owner, &root, input.clone()).await;
    expect(
        put(
            &f.app,
            owner,
            local_url(&initial),
            vec![Bytes::from_static(b"data")],
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let version = f.publish(owner, &root, initial.intent_id).await;
    let delete = format!("{root}/space-files/{}?expected_revision=1", version.path_id);
    let download = format!("{}/download", version_path(&root, &version));
    let (viewer, _) = browser::session(
        browser::call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            browser::registration("viewer@example.test"),
            None,
        )
        .await,
    )
    .await;
    sqlx::query("UPDATE organization_members SET role = 'viewer' WHERE organization_id = $1 AND role <> 'owner'")
        .bind(f.org).execute(&pool).await.unwrap();
    // No Chat Files owner evidence is available to these callers. Pool totals are private.
    sqlx::query("UPDATE workspace_usage SET chat_files_bytes = 123, chat_files_reserved_bytes = 456 WHERE (organization_id, workspace_id) = ($1, $2)")
        .bind(f.org).bind(f.workspace).execute(&pool).await.unwrap();
    let viewer = Who::Browser(&viewer);
    let usage: WorkspaceUsageResponse = serde_json::from_value(
        f.status(viewer, Method::GET, &format!("{root}/usage"), S::OK)
            .await,
    )
    .unwrap();
    assert_eq!(
        (usage.files.chat_files.used, usage.files.chat_files.reserved),
        (0, 0)
    );
    for path in [
        format!("{root}/space-files"),
        format!("{root}/usage"),
        version_path(&root, &version),
    ] {
        f.status(viewer, Method::GET, &path, S::OK).await;
    }
    f.status(viewer, Method::POST, &download, S::OK).await;
    expect(
        call(&f.app, viewer, Method::POST, &create, input.clone()).await,
        S::FORBIDDEN,
    )
    .await;
    f.status(viewer, Method::DELETE, &delete, S::FORBIDDEN)
        .await;
    let org_usage = f.org_usage(BROWSER);
    let usage: OrganizationUsageResponse = read(
        call(&f.app, owner, Method::GET, &org_usage, Value::Null).await,
        S::OK,
    )
    .await;
    assert_eq!(usage.files.space_files.used, 4);
    assert_eq!(
        (usage.files.chat_files.used, usage.files.chat_files.reserved),
        (0, 0)
    );
    f.status(viewer, Method::GET, &org_usage, S::FORBIDDEN)
        .await;

    let (machine, agent) = f.agent().await;
    let write_pat = f.pat("write", "all").await;
    let conflict = expect(
        call(
            &f.app,
            Who::Bearer(&write_pat),
            Method::POST,
            &format!("{m}/space-files/upload-intents"),
            upload("org-limit", 0, "org-limit", &vec![0; 128 * 1024]),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    assert_eq!(
        conflict,
        json!({"code":"quota_exceeded", "scope":"organization", "metric":"space_files_organization_bytes", "limit":128 * 1024})
    );
    let read_pat = f.pat("read", "all").await;
    let mcp_pat = f.pat("read", "mcp_only").await;
    for token in [&machine, &mcp_pat] {
        for path in [format!("{m}/space-files"), format!("{m}/usage")] {
            f.status(Who::Bearer(token), Method::GET, &path, S::UNAUTHORIZED)
                .await;
        }
    }
    for token in [&agent, &read_pat] {
        f.status(
            Who::Bearer(token),
            Method::GET,
            &format!("{m}/usage"),
            S::OK,
        )
        .await;
        f.status(Who::Bearer(token), Method::GET, &org_usage, S::UNAUTHORIZED)
            .await;
        f.status(
            Who::Bearer(token),
            Method::GET,
            &f.org_usage(MACHINE),
            S::NOT_FOUND,
        )
        .await;
    }
    expect(
        call(
            &f.app,
            Who::Bearer(&read_pat),
            Method::POST,
            &format!("{m}/space-files/upload-intents"),
            input.clone(),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let pending = f
        .create(owner, &root, upload("pending", 0, "owner-pending", b"data"))
        .await;
    sqlx::query("UPDATE organizations SET name = 'Suspended' WHERE id = $1")
        .bind(f.org)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        expect(
            call(
                &f.app,
                owner,
                Method::POST,
                &create,
                upload("new", 0, "blocked", b"x")
            )
            .await,
            S::FORBIDDEN
        )
        .await["code"],
        "organization_suspended"
    );
    f.status(owner, Method::POST, &download, S::OK).await;
    let cancel = format!("{create}/{}", pending.intent_id);
    f.status(owner, Method::DELETE, &cancel, S::NO_CONTENT)
        .await;
    sqlx::query("UPDATE workspaces SET status = 'archived' WHERE (organization_id,id) = ($1,$2)")
        .bind(f.org)
        .bind(f.workspace)
        .execute(&pool)
        .await
        .unwrap();
    f.status(owner, Method::DELETE, &delete, S::FORBIDDEN).await;
    sqlx::query("UPDATE workspaces SET status = 'active' WHERE (organization_id,id) = ($1,$2)")
        .bind(f.org)
        .bind(f.workspace)
        .execute(&pool)
        .await
        .unwrap();
    f.status(owner, Method::DELETE, &delete, S::OK).await;
    let usage: OrganizationUsageResponse = read(
        call(&f.app, owner, Method::GET, &org_usage, Value::Null).await,
        S::OK,
    )
    .await;
    assert_eq!(
        (
            usage.files.space_files.used,
            usage.files.space_files.reserved
        ),
        (0, 0)
    );
}

// Reuse the storage verification fixture's single RAII VersityGW container.
pub(super) async fn s3_round_trip(
    mut endpoint: reqwest::Url,
    bucket: String,
    client: &reqwest::Client,
) {
    // Browser requests use localhost; connect to the same test store on a distinct host.
    if endpoint.host_str() == Some("localhost") {
        endpoint.set_host(Some("127.0.0.1")).unwrap();
    }
    let (_db, url, pool) = common::postgres_migrated().await.unwrap();
    let f = HttpFixture::new(
        url,
        &pool,
        PayloadStorage::S3(S3Storage {
            endpoint,
            bucket,
            region: "us-east-1".into(),
            access_key: secret(super::S3_KEY),
            secret_key: secret(super::S3_SECRET),
        }),
    )
    .await;
    let owner = f.browser();
    let root = f.ws(BROWSER);
    let bytes = b"direct object store bytes\0\xff";
    let intent = f
        .create(owner, &root, upload("object.html", 0, "s3-http", bytes))
        .await;
    let SpaceFileUploadTarget::S3 {
        url,
        content_length,
        checksum_sha256,
    } = intent.upload
    else {
        panic!("expected a presigned upload");
    };
    let bad_local = format!(
        "{root}/space-files/upload-intents/{}/content",
        intent.intent_id
    );
    expect(
        put(&f.app, owner, &bad_local, vec![Bytes::from_static(bytes)]).await,
        S::NOT_FOUND,
    )
    .await;
    let put = client
        .put(url)
        .header(header::CONTENT_LENGTH, content_length.to_string())
        .header("x-amz-checksum-sha256", checksum_sha256)
        .body(bytes.as_slice())
        .send()
        .await
        .unwrap();
    assert!(put.status().is_success(), "{}", put.text().await.unwrap());
    let published = f.publish(owner, &root, intent.intent_id).await;
    let download: SpaceFileDownload = read(
        call(
            &f.app,
            owner,
            Method::POST,
            &format!("{}/download", version_path(&root, &published)),
            Value::Null,
        )
        .await,
        S::OK,
    )
    .await;
    let response = client.get(download.url).send().await.unwrap();
    assert_eq!(response.status(), S::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "application/octet-stream"
    );
    assert!(
        response.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("attachment; ")
    );
    assert_eq!(&response.bytes().await.unwrap()[..], bytes);
    let org = format!("{BROWSER}/organizations/{}", f.org);
    let private: SpaceFileVersion = read(call(&f.app, owner, Method::POST,
        &format!("{}/promote",version_path(&root,&published)),
        json!({"target_scope":"personal","path":"copied.bin","expected_revision":0,"operation_id":"s3-copy"})).await, S::OK).await;
    let download: SpaceFileDownload = read(
        call(
            &f.app,
            owner,
            Method::POST,
            &format!("{}/download?scope=personal", version_path(&org, &private)),
            Value::Null,
        )
        .await,
        S::OK,
    )
    .await;
    let response = client.get(download.url).send().await.unwrap();
    assert_eq!(response.status(), S::OK);
    assert_eq!(&response.bytes().await.unwrap()[..], bytes);
}

async fn scoped_publish(
    f: &HttpFixture,
    who: Who<'_>,
    root: &str,
    query: &str,
    path: &str,
    bytes: &'static [u8],
) -> SpaceFileVersion {
    scoped_publish_request(f, who, root, query, upload(path, 0, path, bytes), bytes).await
}

async fn scoped_publish_request(
    f: &HttpFixture,
    who: Who<'_>,
    root: &str,
    query: &str,
    request: Value,
    bytes: &'static [u8],
) -> SpaceFileVersion {
    let intent: SpaceFileUploadIntent = read(
        call(
            &f.app,
            who,
            Method::POST,
            &format!("{root}/space-files/upload-intents{query}"),
            request,
        )
        .await,
        S::CREATED,
    )
    .await;
    assert!(local_url(&intent).ends_with(query));
    expect(
        put(
            &f.app,
            who,
            local_url(&intent),
            vec![Bytes::from_static(bytes)],
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    read(
        call(
            &f.app,
            who,
            Method::POST,
            &format!(
                "{root}/space-files/upload-intents/{}/publish{query}",
                intent.intent_id
            ),
            Value::Null,
        )
        .await,
        S::OK,
    )
    .await
}

async fn scoped_person(f: &HttpFixture, email: &str) -> (Uuid, Browser) {
    let (session, body) = browser::session(
        browser::call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            browser::registration(email),
            None,
        )
        .await,
    )
    .await;
    (
        serde_json::from_value(body["account_id"].clone()).unwrap(),
        session,
    )
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn scoped_http_isolates_paths_authority_replay_and_copy_operations() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let storage = tempfile::tempdir().unwrap();
    let f = HttpFixture::new(url, &pool, PayloadStorage::Local(storage.path().into())).await;
    let org = format!("{BROWSER}/organizations/{}", f.org);
    let ws = f.ws(BROWSER);
    let owner = f.browser();
    let (viewer_id, viewer) = scoped_person(&f, "viewer@example.test").await;
    expect(
        call(
            &f.app,
            owner,
            Method::PUT,
            &format!("{org}/members/{viewer_id}"),
            json!({"role":"viewer"}),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let (_, member) = scoped_person(&f, "member@example.test").await;
    let viewer = Who::Browser(&viewer);
    let member = Who::Browser(&member);
    let path = "same%2Fname.txt";
    let workspace = scoped_publish(&f, owner, &ws, "", path, b"work").await;
    let org_version =
        scoped_publish(&f, owner, &org, "?scope=organization", path, b"private").await;
    let personal_version =
        scoped_publish(&f, member, &org, "?scope=personal", path, b"private").await;
    let (_, agent) = f.agent().await;
    let agent = Who::Bearer(&agent);
    let machine = f.ws(MACHINE);
    for (root, who, query, version) in [
        (&ws, owner, "", &workspace),
        (&org, viewer, "?scope=organization", &org_version),
        (&org, member, "?scope=personal", &personal_version),
        (&machine, agent, "?scope=organization", &org_version),
    ] {
        let response = call(
            &f.app,
            who,
            Method::GET,
            &format!("{root}/space-files{query}"),
            Value::Null,
        )
        .await;
        assert_eq!(response.headers().contains_key(REPLAY), query.is_empty());
        let rows = read::<SpaceFilesResponse>(response, S::OK).await.paths;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].canonical_path, path);
        assert_eq!(rows[0].current_version_id, Some(version.version_id));
    }
    for (root, who, scope) in [
        (&org, viewer, "organization"),
        (&org, member, "organization"),
        (&machine, agent, "organization"),
        (&org, viewer, "personal"),
        (&machine, agent, "personal"),
    ] {
        let response = call(
            &f.app,
            who,
            Method::POST,
            &format!("{root}/space-files/upload-intents?scope={scope}"),
            upload("forbidden.txt", 0, "forbidden", b"x"),
        )
        .await;
        assert!(
            matches!(response.status(), S::FORBIDDEN | S::NOT_FOUND),
            "{}",
            response.status()
        );
    }
    f.status(
        owner,
        Method::GET,
        &format!("{}?scope=personal", version_path(&org, &personal_version)),
        S::NOT_FOUND,
    )
    .await;
    let replayed: i64 = sqlx::query_scalar("SELECT count(*) FROM workspace_events WHERE organization_id=$1 AND resource_kind='space_file'")
        .bind(f.org).fetch_one(&pool).await.unwrap();
    assert_eq!(replayed, 1);
    let promote = |version: &SpaceFileVersion, source| {
        format!("{}/promote?scope={source}", version_path(&org, version))
    };
    let input = json!({"path": "promoted.txt", "target_scope":"workspace", "target_workspace_id":f.workspace,
        "expected_revision":0, "operation_id":"explicit-copy"});
    let copied: SpaceFileVersion = read(
        call(
            &f.app,
            member,
            Method::POST,
            &promote(&personal_version, "personal"),
            input.clone(),
        )
        .await,
        S::OK,
    )
    .await;
    let replay: SpaceFileVersion = read(
        call(
            &f.app,
            member,
            Method::POST,
            &promote(&personal_version, "personal"),
            input.clone(),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(copied.version_id, replay.version_id);
    let copy_stage: (bool, bool) = sqlx::query_as(
        "SELECT local_stage_reserved,
        EXISTS(SELECT 1 FROM blob_gc_jobs WHERE storage_key=i.stage_key) FROM upload_intents i
        WHERE i.operation_id='explicit-copy' AND i.source_key IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(copy_stage, (false, false));
    assert_eq!(personal_version.sha256, org_version.sha256);
    assert_eq!(personal_version.content_type, org_version.content_type);
    let source_keys: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT storage_key) FROM space_file_versions WHERE version_id=ANY($1)",
    )
    .bind(&[personal_version.version_id, org_version.version_id][..])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(source_keys, 2);
    expect(
        call(
            &f.app,
            member,
            Method::POST,
            &promote(&org_version, "organization"),
            input,
        )
        .await,
        S::CONFLICT,
    )
    .await;
    let download: SpaceFileDownload = read(
        call(
            &f.app,
            owner,
            Method::POST,
            &format!(
                "{}/download?scope=organization",
                version_path(&org, &org_version)
            ),
            Value::Null,
        )
        .await,
        S::OK,
    )
    .await;
    let response = call(
        &f.app,
        Who::Anonymous,
        Method::GET,
        &download.url,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), S::OK);
    assert_eq!(
        to_bytes(response.into_body(), 10).await.unwrap(),
        &b"private"[..]
    );
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn scoped_quota_reservations_serialize_at_the_organization_boundary() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let storage = tempfile::tempdir().unwrap();
    let f = HttpFixture::with_external_bytes(
        url,
        &pool,
        PayloadStorage::Local(storage.path().into()),
        7,
    )
    .await;
    let org = format!("{BROWSER}/organizations/{}", f.org);
    let root = f.ws(BROWSER);
    let owner = f.browser();
    let (member_id, member) = scoped_person(&f, "quota@example.test").await;
    let member = Who::Browser(&member);
    let default = format!("{org}/file-quotas/default-personal");
    let override_path = format!("{org}/members/{member_id}/personal-file-quota");
    let personal = format!("{org}/space-files/upload-intents?scope=personal");
    expect(
        call(
            &f.app,
            owner,
            Method::PUT,
            &default,
            json!({"quota_bytes":0}),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let blocked = expect(
        call(
            &f.app,
            member,
            Method::POST,
            &personal,
            upload("private", 0, "private", b"x"),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    assert_eq!(blocked["code"], "quota_exceeded");
    expect(
        call(
            &f.app,
            owner,
            Method::PUT,
            &override_path,
            json!({"quota_bytes": 65536}),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let bytes = vec![7; 65536];
    let names = format!("{root}/space-files/upload-intents?scope=organization");
    let workspace = format!("{root}/space-files/upload-intents");
    let seed = f
        .create(owner, &root, upload("base", 0, "base", &bytes))
        .await;
    let (one, two) = tokio::join!(
        call(
            &f.app,
            member,
            Method::POST,
            &personal,
            upload("private", 0, "private", &bytes)
        ),
        call(
            &f.app,
            owner,
            Method::POST,
            &names,
            upload("shared", 0, "shared", &bytes)
        ),
    );
    let mut statuses = [one.status(), two.status()];
    statuses.sort_unstable();
    assert_eq!(statuses, [S::CREATED, S::CONFLICT]);
    let usage: OrganizationUsageResponse = read(
        call(
            &f.app,
            owner,
            Method::GET,
            &format!("{org}/usage?detail_limit=1"),
            Value::Null,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(usage.files.space_files.reserved, 128 * 1024);
    assert_eq!(usage.files.space_files.limit, Some(128 * 1024 + 7));
    assert_eq!(usage.space_file_drives.external_bytes, 7);
    let over = expect(
        call(
            &f.app,
            owner,
            Method::POST,
            &workspace,
            upload("over.txt", 0, "plus-one", b"x"),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    assert_eq!(over["code"], "quota_exceeded");
    assert_eq!(over["metric"], "space_files_organization_bytes");
    assert_eq!(over["limit"], 128 * 1024 + 7);
    assert_eq!(usage.space_file_drives.workspace.reserved, 65536);
    assert_eq!(
        usage.space_file_drives.personal.reserved + usage.space_file_drives.organization.reserved,
        65536
    );
    assert!(usage.space_file_drives.next_member_after.is_some());
    let own: owlspace_types::files::StorageUsage = read(
        call(
            &f.app,
            member,
            Method::GET,
            &format!("{org}/space-files/personal-usage"),
            Value::Null,
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(own.limit, Some(65536));
    assert!(matches!(
        call(
            &f.app,
            member,
            Method::GET,
            &format!("{org}/usage"),
            Value::Null
        )
        .await
        .status(),
        S::FORBIDDEN | S::NOT_FOUND
    ));
    f.status(
        owner,
        Method::DELETE,
        &format!("{workspace}/{}", seed.intent_id),
        S::NO_CONTENT,
    )
    .await;
    expect(
        call(
            &f.app,
            owner,
            Method::PUT,
            &override_path,
            json!({"quota_bytes":null}),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    expect(
        call(
            &f.app,
            member,
            Method::POST,
            &personal,
            upload("different", 0, "different", b"x"),
        )
        .await,
        S::CONFLICT,
    )
    .await;
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn scoped_personal_retirement_batches_files_refunds_and_resumes_gc() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let storage = tempfile::tempdir().unwrap();
    let storage_config = PayloadStorage::Local(storage.path().into());
    let f = HttpFixture::new(url.clone(), &pool, storage_config.clone()).await;
    let org = format!("{BROWSER}/organizations/{}", f.org);
    let owner = f.browser();
    let (member_id, member) = scoped_person(&f, "retiring@example.test").await;
    let member = Who::Browser(&member);
    let members = format!("{org}/members/{member_id}");
    let root = format!("{org}/space-files/upload-intents");
    let now = time::OffsetDateTime::now_utc();
    let pinned = now + time::Duration::minutes(10);
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO space_paths (organization_id,scope,owner_account_id,path_id,canonical_path,revision)
        SELECT $1,'personal',$2,gen_random_uuid(),'bulk-'||n,1 FROM generate_series(1,500) n")
        .bind(f.org).bind(member_id).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO space_file_versions (organization_id,scope,owner_account_id,path_id,version_id,
        storage_key,size_bytes,sha256,content_type,created_by_account_id,read_pinned_until)
        SELECT organization_id,scope,owner_account_id,path_id,path_id,path_id::text,1,repeat('a',64),
            'text/plain',owner_account_id,CASE WHEN canonical_path='bulk-1' THEN $3 ELSE NULL END
        FROM space_paths WHERE (organization_id,owner_account_id)=($1,$2)")
        .bind(f.org).bind(member_id).bind(pinned).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE space_paths SET current_version_id=path_id WHERE (organization_id,owner_account_id)=($1,$2)")
        .bind(f.org).bind(member_id).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE organization_members SET personal_files_bytes=500 WHERE (organization_id,account_id)=($1,$2)")
        .bind(f.org).bind(member_id).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "UPDATE organization_file_usage SET space_files_bytes=500 WHERE organization_id=$1",
    )
    .bind(f.org)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let [(pinned_key,), (start_key,), (end_key,)]: [(String,); 3] = sqlx::query_as(
        "SELECT path_id::text FROM space_paths WHERE canonical_path IN ('bulk-1','bulk-2','bulk-500') ORDER BY canonical_path",
    ).fetch_all(&pool).await.unwrap().try_into().unwrap();
    for key in [&pinned_key, &start_key, &end_key] {
        tokio::fs::write(storage.path().join(key), b"x")
            .await
            .unwrap();
    }
    let intent: SpaceFileUploadIntent = read(
        call(
            &f.app,
            member,
            Method::POST,
            &format!("{root}?scope=personal"),
            upload("racing.txt", 0, "racing", b"x"),
        )
        .await,
        S::CREATED,
    )
    .await;
    expect(
        put(
            &f.app,
            member,
            local_url(&intent),
            vec![Bytes::from_static(b"x")],
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    // Recreate an interrupted publication after the candidate was written, before finalization.
    let candidate = Uuid::new_v4().to_string();
    let stage: String = sqlx::query_scalar(
        "UPDATE upload_intents SET status='publishing',
        candidate_key=$2, claim_generation=claim_generation+1 WHERE intent_id=$1
        AND local_stage_reserved AND local_copy_reserved RETURNING stage_key",
    )
    .bind(intent.intent_id)
    .bind(&candidate)
    .fetch_one(&pool)
    .await
    .unwrap();
    tokio::fs::write(storage.path().join(&candidate), b"x")
        .await
        .unwrap();
    let publication = format!("{root}/{}/publish?scope=personal", intent.intent_id);
    let (publish, demote) = tokio::join!(
        call(&f.app, member, Method::POST, &publication, Value::Null),
        call(
            &f.app,
            owner,
            Method::PUT,
            &members,
            json!({"role":"viewer"})
        )
    );
    assert!(
        matches!(publish.status(), S::NOT_FOUND | S::FORBIDDEN | S::CONFLICT),
        "{}",
        publish.status()
    );
    expect(demote, S::NO_CONTENT).await;
    let zero: (i64,i64,i64,i64) = sqlx::query_as("SELECT personal_files_bytes,personal_files_reserved_bytes,space_files_bytes,space_files_reserved_bytes
        FROM organization_members JOIN organization_file_usage USING (organization_id) WHERE (organization_id,account_id)=($1,$2)")
        .bind(f.org).bind(member_id).fetch_one(&pool).await.unwrap();
    assert_eq!(zero, (0, 0, 0, 0));
    let queued: (i64, bool) = sqlx::query_as(
        "SELECT count(*),coalesce(bool_and(j.workspace_id IS NULL AND j.owner_account_id=$2),false)
        FROM blob_gc_jobs j JOIN space_file_versions v USING (storage_key)
        JOIN space_paths p ON (p.organization_id,p.scope,p.ns_id,p.path_id)=(v.organization_id,v.scope,v.ns_id,v.path_id)
        WHERE j.organization_id=$1 AND p.canonical_path LIKE 'bulk-%'",
    )
    .bind(f.org)
    .bind(member_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(queued, (500, true));
    let retired: (String, bool, bool, bool, bool) = sqlx::query_as("SELECT i.status,
        i.local_stage_reserved,i.local_copy_reserved,
        EXISTS(SELECT 1 FROM blob_gc_jobs WHERE storage_key=i.candidate_key AND owner_account_id=$2 AND not_before<=clock_timestamp()),
        EXISTS(SELECT 1 FROM blob_gc_jobs WHERE storage_key=i.stage_key AND owner_account_id=$2 AND not_before=i.expires_at)
        FROM upload_intents i WHERE intent_id=$1")
        .bind(intent.intent_id).bind(member_id).fetch_one(&pool).await.unwrap();
    assert_eq!(retired, ("cancelled".into(), true, true, true, true));
    // Advance the stage's GC deadline after checking it was initially held until URL expiry.
    sqlx::query("UPDATE blob_gc_jobs SET not_before=clock_timestamp() WHERE storage_key=$1")
        .bind(&stage)
        .execute(&pool)
        .await
        .unwrap();
    let remaining: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM space_paths WHERE (organization_id,owner_account_id)=($1,$2)
        AND (current_version_id IS NOT NULL OR (canonical_path LIKE 'bulk-%' AND revision<>2))",
    )
    .bind(f.org)
    .bind(member_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(remaining, 0);
    let restart = || {
        ServerBuilder::single_organization(ServerConfig {
            database_url: Some(secret(url.clone())),
            storage: Some(storage_config.clone()),
            ..ServerConfig::default()
        })
        .build_server()
    };
    let files = restart().await.unwrap().files.unwrap();
    let mut busy = pool.begin().await.unwrap();
    sqlx::query("SELECT account_id FROM organization_members WHERE (organization_id,account_id)=($1,$2) FOR UPDATE")
        .bind(f.org).bind(member_id).execute(&mut *busy).await.unwrap();
    assert_eq!(files.run_file_jobs(1).await.unwrap().processed, 0);
    let cursor: Option<Uuid> =
        sqlx::query_scalar("SELECT workspace_id FROM due_scan_cursors WHERE queue='file-blob'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        cursor,
        Some(f.org),
        "nullable Workspace uses the Organization only as the cursor key"
    );
    busy.rollback().await.unwrap();
    drop(files);
    let files = restart().await.unwrap().files.unwrap();
    for _ in 0..8 {
        files.run_file_jobs(100).await.unwrap();
    }
    for key in [&start_key, &end_key, &candidate, &stage] {
        assert!(!storage.path().join(key).exists(), "{key}");
    }
    assert!(storage.path().join(&pinned_key).exists());
    let retired: (bool, bool) = sqlx::query_as(
        "SELECT local_stage_reserved,local_copy_reserved FROM upload_intents WHERE intent_id=$1",
    )
    .bind(intent.intent_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(retired, (false, false));
    let due_at: time::OffsetDateTime =
        sqlx::query_scalar("SELECT not_before FROM blob_gc_jobs WHERE storage_key=$1")
            .bind(&pinned_key)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(due_at.unix_timestamp(), pinned.unix_timestamp());
    expect(
        call(
            &f.app,
            owner,
            Method::PUT,
            &members,
            json!({"role":"member"}),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let recreated = scoped_publish_request(
        &f,
        member,
        &org,
        "?scope=personal",
        upload("bulk-2", 2, "recreate", b"x"),
        b"x",
    )
    .await;
    assert_eq!(recreated.path_id.to_string(), start_key);
    assert_ne!(recreated.version_id, recreated.path_id);
    f.status(owner, Method::DELETE, &members, S::NO_CONTENT)
        .await;
    let bytes: i64 = sqlx::query_scalar(
        "SELECT space_files_bytes FROM organization_file_usage WHERE organization_id=$1",
    )
    .bind(f.org)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(bytes, 0);
}

#[tokio::test]
async fn scoped_file_maintenance_repairs_all_drives_and_organization_total() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let storage = tempfile::tempdir().unwrap();
    let storage_config = PayloadStorage::Local(storage.path().into());
    let f = HttpFixture::new(url.clone(), &pool, storage_config.clone()).await;
    let owner = f.browser();
    let org = format!("{BROWSER}/organizations/{}", f.org);
    let ws = f.ws(BROWSER);
    for (root, query, used, reserved) in [
        (&ws, "", &b"ws"[..], &b"ws-reserve"[..]),
        (
            &org,
            "?scope=organization",
            &b"org"[..],
            &b"org-reserve"[..],
        ),
        (&org, "?scope=personal", &b"mine"[..], &b"mine-reserve"[..]),
    ] {
        scoped_publish(&f, owner, root, query, "repair.txt", used).await;
        expect(
            call(
                &f.app,
                owner,
                Method::POST,
                &format!("{root}/space-files/upload-intents{query}"),
                upload("pending.txt", 0, "repair-pending", reserved),
            )
            .await,
            S::CREATED,
        )
        .await;
    }
    sqlx::query(
        "UPDATE workspace_usage SET space_files_bytes=51,space_files_reserved_bytes=52
        WHERE (organization_id,workspace_id)=($1,$2)",
    )
    .bind(f.org)
    .bind(f.workspace)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE organization_members SET personal_files_bytes=61,personal_files_reserved_bytes=62
        WHERE organization_id=$1 AND role='owner'",
    )
    .bind(f.org)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE organization_file_usage SET org_drive_bytes=71,org_drive_reserved_bytes=72,
        space_files_bytes=81,space_files_reserved_bytes=82 WHERE organization_id=$1",
    )
    .bind(f.org)
    .execute(&pool)
    .await
    .unwrap();
    let built = ServerBuilder::single_organization(ServerConfig {
        database_url: Some(secret(url)),
        storage: Some(storage_config),
        ..ServerConfig::default()
    })
    .build_server()
    .await
    .unwrap();
    // The scheduler's periodic maintenance repairs counters from durable versions and live intents.
    built.jobs.unwrap().run_maintenance(None).await.unwrap();
    let repaired: (i64,i64,i64,i64,i64,i64,i64,i64) = sqlx::query_as("SELECT
        w.space_files_bytes,w.space_files_reserved_bytes,m.personal_files_bytes,m.personal_files_reserved_bytes,
        o.org_drive_bytes,o.org_drive_reserved_bytes,o.space_files_bytes,o.space_files_reserved_bytes
        FROM workspace_usage w JOIN organization_file_usage o USING (organization_id)
        JOIN organization_members m USING (organization_id)
        WHERE (w.organization_id,w.workspace_id)=($1,$2) AND m.role='owner'")
        .bind(f.org).bind(f.workspace).fetch_one(&pool).await.unwrap();
    assert_eq!(repaired, (2, 10, 4, 12, 3, 11, 9, 33));
}

#[tokio::test]
async fn scoped_delete_retires_all_versions_and_carries_read_pins_to_gc() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let storage = tempfile::tempdir().unwrap();
    let f = HttpFixture::new(url, &pool, PayloadStorage::Local(storage.path().into())).await;
    let owner = f.browser();
    let org = format!("{BROWSER}/organizations/{}", f.org);
    let pinned = time::OffsetDateTime::now_utc() + time::Duration::minutes(10);
    for scope in ["organization", "personal"] {
        let query = format!("?scope={scope}");
        let first = scoped_publish(&f, owner, &org, &query, "same.txt", b"v1").await;
        let second = scoped_publish_request(
            &f,
            owner,
            &org,
            &query,
            upload("same.txt", 1, "replace", b"v2"),
            b"v2",
        )
        .await;
        assert_eq!(first.path_id, second.path_id);
        sqlx::query("UPDATE space_file_versions SET read_pinned_until=$2 WHERE version_id=$1")
            .bind(first.version_id)
            .bind(pinned)
            .execute(&pool)
            .await
            .unwrap();
        let tombstone = f
            .status(
                owner,
                Method::DELETE,
                &format!(
                    "{org}/space-files/{}?scope={scope}&expected_revision=2",
                    first.path_id
                ),
                S::OK,
            )
            .await;
        assert_eq!(tombstone["revision"], 3);
        assert!(tombstone["current_version_id"].is_null());
        let retired: Vec<(Uuid,bool,bool,bool)> = sqlx::query_as("SELECT v.version_id,
            v.deleted_at=v.retirement_requested_at, j.not_before=GREATEST(v.deleted_at,v.read_pinned_until),
            j.workspace_id IS NULL AND j.owner_account_id IS NOT DISTINCT FROM v.owner_account_id
            FROM space_file_versions v JOIN blob_gc_jobs j USING (storage_key) WHERE v.path_id=$1
            ORDER BY v.version_id=$2 DESC")
            .bind(first.path_id).bind(first.version_id).fetch_all(&pool).await.unwrap();
        assert_eq!(
            retired,
            [
                (first.version_id, true, true, true),
                (second.version_id, true, true, true)
            ]
        );
    }
    let used: (i64, i64, i64) = sqlx::query_as(
        "SELECT o.space_files_bytes,o.org_drive_bytes,m.personal_files_bytes
        FROM organization_file_usage o JOIN organization_members m USING (organization_id)
        WHERE o.organization_id=$1 AND m.role='owner'",
    )
    .bind(f.org)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(used, (0, 0, 0));
}
