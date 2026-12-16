use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    http::{Method, Request, StatusCode as S, header},
    response::Response,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use owlspace_server::config::S3Storage;
use owlspace_types::files::{
    OrganizationUsageResponse, SpaceFileDetails, SpaceFileDownload, SpaceFileUploadIntent,
    SpaceFileUploadTarget, SpaceFileVersion, SpaceFilesResponse, WorkspaceUsageResponse,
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
            space_files_organization_bytes: Some(128 * 1024),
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
    endpoint: reqwest::Url,
    bucket: String,
    client: &reqwest::Client,
) {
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
}
