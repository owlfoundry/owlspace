mod push_regressions;
mod webhook;

use std::{
    io::{BufRead, BufReader, Write as _},
    net::{Ipv4Addr, SocketAddr},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use reqwest::{Client, Method, Response, StatusCode as S};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, ConnectOptions as _, PgPool, postgres::PgConnectOptions};
use tempfile::TempDir;
use tokio::{net::TcpListener, sync::mpsc, task::JoinHandle};
use uuid::Uuid;

use crate::{
    MigrationMode, SchedulerMode, ServerBuilder, ServerConfig, ServerMode,
    authority::WorkspaceScope,
    config::{SecretSource, SecretValue},
    inbox::{self, NotificationCategory, NotificationInput},
    jobs::NEXT_WAKE_AT_HEADER,
    outbound::OutboundHttpClient,
};

const BROWSER: &str = "/api/browser";
const SUBS: &str = "/api/browser/push-subscriptions";
const ORIGIN: &str = "https://owlspace.example.test";
const HOST: &str = "push-fixture.example.test";
const PASSWORD: &str = "correct horse battery staple";
const INTERNAL: &str = "interop-internal";
const OWNER: &str = "owner@example.test";

struct Verifier {
    child: Child,
    messages: mpsc::UnboundedReceiver<Value>,
    dir: TempDir,
    setup: Value,
    host: &'static str,
}

impl Verifier {
    async fn start() -> Self {
        Self::start_for(HOST, "web_push_verifier.mjs").await
    }

    async fn start_for(host: &'static str, script: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut child = Command::new("node")
            .arg(format!(
                "{}/tests/interop/{script}",
                env!("CARGO_MANIFEST_DIR")
            ))
            .arg(dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, messages) = mpsc::unbounded_channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if tx
                    .send(serde_json::from_str(&line.unwrap()).unwrap())
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut fixture = Self {
            child,
            messages,
            dir,
            setup: Value::Null,
            host,
        };
        fixture.setup = fixture.next().await;
        assert!(fixture.setup["port"].is_number());
        fixture
    }

    fn endpoint(&self, route: &str) -> String {
        format!("https://{}:{}{route}", self.host, self.port())
    }

    fn port(&self) -> u16 {
        u16::try_from(self.setup["port"].as_u64().unwrap()).unwrap()
    }

    fn client(&self, root: &str) -> OutboundHttpClient {
        let cert =
            reqwest::Certificate::from_pem(&std::fs::read(self.dir.path().join(root)).unwrap())
                .unwrap();
        OutboundHttpClient::with_test_root(
            cert,
            self.host,
            SocketAddr::from((Ipv4Addr::LOCALHOST, self.port())),
        )
    }

    async fn next(&mut self) -> Value {
        let result = tokio::time::timeout(Duration::from_secs(10), self.messages.recv())
            .await
            .unwrap()
            .expect("Node verifier output");
        assert!(result.get("error").is_none(), "Node verifier: {result}");
        result
    }

    fn send(&mut self, command: &Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{command}").unwrap();
    }

    async fn receipt(&mut self, route: &str, category: &str) -> Value {
        let receipt = self.next().await;
        assert_eq!(receipt["route"], route);
        assert_eq!(receipt["payload"]["category"], category);
        receipt
    }
}

impl Drop for Verifier {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                result => {
                    eprintln!("could not reap Node verifier: {result:?}");
                    break;
                }
            }
        }
    }
}

struct Database {
    admin: PgConnectOptions,
    name: String,
}

impl Database {
    fn configured_url() -> Option<String> {
        use std::env::{self, VarError};
        match env::var("OWLSPACE_TEST_POSTGRES_URL") {
            Ok(url) if !url.is_empty() => Some(url),
            Ok(_) => panic!("OWLSPACE_TEST_POSTGRES_URL is empty"),
            Err(VarError::NotPresent) => match env::var("OWLSPACE_REQUIRE_DOCKER").as_deref() {
                Ok("0" | "false" | "FALSE") | Err(VarError::NotPresent) => {
                    eprintln!("PostgreSQL/Node interop not enabled; use make test-pg");
                    None
                }
                _ => panic!(
                    "notification interop requires OWLSPACE_TEST_POSTGRES_URL; use make test-pg"
                ),
            },
            Err(error) => panic!("invalid OWLSPACE_TEST_POSTGRES_URL: {error}"),
        }
    }

    async fn create(url: &str) -> (Self, PgConnectOptions) {
        let admin = url
            .parse::<PgConnectOptions>()
            .unwrap()
            .database("postgres");
        let server = tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                if let Ok(connection) = admin.connect().await {
                    break connection;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("PostgreSQL 17 accepts connections");
        let mut server = server;
        let version: String = sqlx::query_scalar("SHOW server_version")
            .fetch_one(&mut server)
            .await
            .unwrap();
        assert!(
            version.starts_with("17."),
            "PostgreSQL 17 required: {version}"
        );
        let name = format!("push_interop_{}", Uuid::new_v4().simple());
        sqlx::raw_sql(AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&mut server)
            .await
            .unwrap();
        let options = admin.clone().database(&name);
        (Self { admin, name }, options)
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        let admin = self.admin.clone();
        let name = self.name.clone();
        let (done, cleanup) = std::sync::mpsc::channel();
        let worker = std::thread::Builder::new().spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map(|runtime| {
                    let result = runtime.block_on(async {
                        tokio::time::timeout(Duration::from_secs(5), async {
                            let mut connection = admin.connect().await?;
                            sqlx::raw_sql(AssertSqlSafe(format!(
                                "DROP DATABASE {name} WITH (FORCE)"
                            )))
                            .execute(&mut connection)
                            .await?;
                            Ok::<(), sqlx::Error>(())
                        })
                        .await
                    });
                    runtime.shutdown_background();
                    result
                });
            let _ = done.send(result);
        });
        if let Err(error) = worker {
            eprintln!("could not start notification DB cleanup: {error}");
        } else {
            match cleanup.recv_timeout(Duration::from_secs(6)) {
                Ok(Ok(Ok(Ok(())))) => {}
                result => eprintln!("notification DB cleanup did not complete: {result:?}"),
            }
        }
    }
}

#[derive(Clone)]
struct Browser {
    cookie: String,
    csrf: String,
    account: Uuid,
}

impl Browser {
    async fn from_response(response: Response) -> Self {
        let cookie = response.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned();
        let data = expect(response, S::OK).await;
        Self {
            cookie,
            csrf: data["csrf_token"].as_str().unwrap().to_owned(),
            account: uuid(&data["account_id"]),
        }
    }
}

struct Fixture {
    server: JoinHandle<()>,
    http: Client,
    base: String,
    pool: PgPool,
    jobs: crate::jobs::JobRunner,
    scope: WorkspaceScope,
}

impl Fixture {
    async fn new(options: PgConnectOptions, verifier: &Verifier, root: &str) -> Self {
        let mut cfg = Self::config(&options);
        cfg.web_push_vapid_public_key = Some(verifier.setup["vapid"].as_str().unwrap().into());
        cfg.web_push_vapid_private_key = Some(secret(verifier.setup["private"].as_str().unwrap()));
        cfg.web_push_vapid_subject = Some("mailto:push@example.test".into());
        let mut builder = ServerBuilder::single_organization(cfg);
        builder.test_outbound_client = Some(verifier.client(root));
        Self::serve(options, builder).await
    }

    fn config(options: &PgConnectOptions) -> ServerConfig {
        ServerConfig {
            mode: ServerMode::Core,
            scheduler: SchedulerMode::External,
            public_origin: ORIGIN.into(),
            pwa_base_path: "/app".into(),
            internal_shared_secret: Some(secret(INTERNAL)),
            auth_local_signup_enabled: true,
            bootstrap_admin_email: Some(OWNER.into()),
            bootstrap_admin_password: Some(secret(PASSWORD)),
            database_url: Some(secret(options.to_url_lossy().to_string())),
            migration_database_url: Some(secret(options.to_url_lossy().to_string())),
            migration_mode: MigrationMode::Apply,
            ..ServerConfig::default()
        }
    }

    async fn serve(options: PgConnectOptions, builder: ServerBuilder) -> Self {
        let built = builder.build_server().await.unwrap();
        assert!(
            built.scheduler.is_none(),
            "external mode owns no local timers"
        );
        let jobs = built.jobs.unwrap();
        // Serve the production router on TCP. The tests drive the private tick independently of the hot worker.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server =
            tokio::spawn(async move { axum::serve(listener, built.router).await.unwrap() });
        let pool = PgPool::connect_with(options).await.unwrap();
        let (organization_id, workspace_id) =
            sqlx::query_as("SELECT id, default_workspace_id FROM organizations")
                .fetch_one(&pool)
                .await
                .unwrap();
        Self {
            server,
            pool,
            jobs,
            base,
            http: Client::builder().no_proxy().build().unwrap(),
            scope: WorkspaceScope {
                organization_id,
                workspace_id,
            },
        }
    }

    fn workspace(&self) -> String {
        format!(
            "{BROWSER}/organizations/{}/workspaces/{}",
            self.scope.organization_id, self.scope.workspace_id
        )
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Value,
        browser: Option<&Browser>,
    ) -> Response {
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.base))
            .header("origin", ORIGIN)
            .header("idempotency-key", Uuid::new_v4().to_string());
        if let Some(browser) = browser {
            request = request
                .header("cookie", &browser.cookie)
                .header("x-owlspace-csrf", &browser.csrf);
        }
        if !body.is_null() {
            request = request.json(&body);
        }
        request.send().await.unwrap()
    }

    async fn login(&self, email: &str, password: &str, previous: Option<&Browser>) -> Response {
        self.call(
            Method::POST,
            &format!("{BROWSER}/auth/login"),
            json!({"email": email, "password": password}),
            previous,
        )
        .await
    }

    async fn signup(&self, email: &str, previous: Option<&Browser>) -> Browser {
        Browser::from_response(
            self.call(
                Method::POST,
                &format!("{BROWSER}/auth/signup"),
                json!({"email": email, "password": PASSWORD, "display_name": "Fixture User"}),
                previous,
            )
            .await,
        )
        .await
    }

    async fn subscriptions(&self, user: &Browser) -> Value {
        expect(
            self.call(Method::GET, SUBS, Value::Null, Some(user)).await,
            S::OK,
        )
        .await
    }

    async fn register(&self, user: &Browser, verifier: &Verifier, route: &str) -> Uuid {
        let body = expect(
            self.call(
                Method::PUT,
                SUBS,
                json!({ "endpoint": verifier.endpoint(route),
                    "keys": { "p256dh": verifier.setup["p256dh"], "auth": verifier.setup["auth"] }
                }),
                Some(user),
            )
            .await,
            S::OK,
        )
        .await;
        let id = uuid(&body["id"]);
        assert_eq!(body, json!({"id": id}));
        id
    }

    async fn unsubscribe(&self, user: &Browser, id: Uuid) {
        expect(
            self.call(Method::DELETE, SUBS, json!({"id": id}), Some(user))
                .await,
            S::NO_CONTENT,
        )
        .await;
    }

    async fn tick(&self) -> Value {
        expect(
            self.http
                .post(format!("{}/internal/jobs/tick", self.base))
                .bearer_auth(INTERNAL)
                .send()
                .await
                .unwrap(),
            S::OK,
        )
        .await
    }

    async fn channel(&self, owner: &Browser) -> Uuid {
        let channel = expect(
            self.call(
                Method::POST,
                &format!("{}/channels", self.workspace()),
                json!({"kind":"public", "name": format!("Fixture {}", Uuid::new_v4().simple())}),
                Some(owner),
            )
            .await,
            S::CREATED,
        )
        .await;
        uuid(&channel["id"])
    }

    async fn mention(&self, owner: &Browser, user: &Browser, channel: Uuid) -> bool {
        let response = self.call(Method::POST, &format!("{}/channels/{channel}/messages", self.workspace()), json!({
            "expected_thread_epoch": 1, "body": "Fixture message must stay inside the Inbox", "mentioned_account_ids": [user.account],
        }), Some(owner)).await;
        let wake = response.headers().contains_key(NEXT_WAKE_AT_HEADER);
        expect(response, S::CREATED).await;
        wake
    }

    async fn notice(
        &self,
        user: &Browser,
        channel: Uuid,
        category: NotificationCategory,
    ) -> inbox::RecordedBatch {
        let mut transaction = self.pool.begin().await.unwrap();
        let batch = inbox::record_batch(
            &mut transaction,
            self.scope,
            [NotificationInput {
                id: Uuid::new_v4(),
                scope: self.scope,
                recipient_account_id: user.account,
                category,
                reason: "fixture".into(),
                anchor_kind: "channel".into(),
                anchor_id: channel,
                source_kind: "fixture".into(),
                source_id: Uuid::new_v4(),
                gate_id: None,
                message_id: None,
                comment_id: None,
                title: Some("Private title".into()),
                body: Some("Private body".into()),
                created_at: None,
            }],
        )
        .await
        .unwrap();
        transaction.commit().await.unwrap();
        batch
    }

    async fn delivery(&self, subscription: Uuid) -> (String, i16, Option<String>, Option<i16>) {
        sqlx::query_as("SELECT state, attempt_count, outcome_code, last_http_status FROM notification_deliveries
            WHERE subscription_id = $1 ORDER BY created_at DESC LIMIT 1").bind(subscription).fetch_one(&self.pool).await.unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn uuid(value: &Value) -> Uuid {
    serde_json::from_value(value.clone()).unwrap()
}
fn secret(value: impl Into<String>) -> SecretSource {
    SecretSource::Inline(SecretValue::new(value.into()))
}

async fn expect(response: Response, status: S) -> Value {
    let actual = response.status();
    let data = response.bytes().await.unwrap();
    let body: Value = serde_json::from_slice(&data).unwrap_or(Value::Null);
    assert_eq!(actual, status, "response code: {}", body["code"]);
    body
}

#[tokio::test]
async fn postgres_17_and_node_24_web_push_interop() {
    let Some(url) = Database::configured_url() else {
        return;
    };
    let mut verifier = Verifier::start().await;
    let (_database, options) = Database::create(&url).await;
    let fixture = Box::pin(Fixture::new(options.clone(), &verifier, "ca.pem")).await;
    let owner = Browser::from_response(fixture.login(OWNER, PASSWORD, None).await).await;
    let user = fixture.signup("reader@example.test", None).await;
    let caps = expect(
        fixture
            .call(
                Method::GET,
                &format!("{BROWSER}/capabilities"),
                Value::Null,
                Some(&user),
            )
            .await,
        S::OK,
    )
    .await;
    verifier.send(&json!({"capability": caps["web_push_vapid_public_key"]}));
    assert_eq!(verifier.next().await, json!({"configured": true}));
    let machine = expect(
        fixture
            .call(Method::GET, "/api/machine/capabilities", Value::Null, None)
            .await,
        S::OK,
    )
    .await;
    assert!(machine.get("web_push_vapid_public_key").is_none());
    retries_redirect_and_gone(&fixture, &mut verifier, &owner, &user).await;
    escalation_and_replacement(&fixture, &mut verifier, &owner, &user).await;
    visibility_and_recovery(&fixture, &mut verifier, &owner, &user).await;
    push_regressions::disabled_higher_category(&fixture, &verifier, &owner, &user).await;
    session_switch(&fixture, &verifier, &owner, &user).await;
    push_regressions::switch_and_invite(&fixture, &verifier, &owner).await;
    push_regressions::ordered_cleanup(&fixture, &verifier, &owner).await;
    // A different trust store, same production URL validator, destination, and TLS settings.
    let untrusted = Box::pin(Fixture::new(options, &verifier, "leaf.pem")).await;
    let untrusted_user = untrusted.signup("untrusted@example.test", None).await;
    let id = untrusted
        .register(&untrusted_user, &verifier, "/untrusted")
        .await;
    let channel = untrusted.channel(&owner).await;
    assert!(untrusted.mention(&owner, &untrusted_user, channel).await);
    untrusted.tick().await;
    assert_eq!(
        untrusted.delivery(id).await,
        ("pending".into(), 1, None, None)
    );
    verifier.send(&json!({"stats": true}));
    let counts = verifier.next().await;
    assert_eq!(
        counts,
        json!({"counts": {"/retry": 2, "/redirect": 1, "/gone": 1, "/held": 2, "/held-gone": 1}})
    );
}

async fn retries_redirect_and_gone(f: &Fixture, v: &mut Verifier, owner: &Browser, user: &Browser) {
    let retry = f.register(user, v, "/retry").await;
    assert_eq!(retry, f.register(user, v, "/retry").await);
    assert_eq!(
        f.subscriptions(user).await,
        json!({"subscriptions":[{"id":retry}]})
    );
    f.unsubscribe(owner, retry).await;
    assert_eq!(
        f.subscriptions(user).await["subscriptions"][0]["id"],
        retry.to_string()
    );
    let channel = f.channel(owner).await;
    assert!(f.mention(owner, user, channel).await);
    assert!(
        !f.mention(owner, user, channel).await,
        "same urgency must not queue another generation"
    );
    let tick = f.tick().await;
    let first = v.receipt("/retry", "mention").await;
    assert_eq!(
        f.delivery(retry).await,
        ("pending".into(), 1, None, Some(503))
    );
    let due: time::OffsetDateTime = sqlx::query_scalar("UPDATE notification_deliveries SET retry_at = clock_timestamp() WHERE subscription_id = $1 RETURNING retry_at")
        .bind(retry).fetch_one(&f.pool).await.unwrap();
    let planned = time::OffsetDateTime::parse(
        tick["next_wake_at"].as_str().unwrap(),
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    assert!((planned - due) > time::Duration::seconds(20));
    f.tick().await;
    let second = v.receipt("/retry", "mention").await;
    assert_eq!(first["payload"]["tag"], second["payload"]["tag"]);
    assert_ne!(first["sender"], second["sender"]);
    assert_eq!(
        f.delivery(retry).await,
        ("succeeded".into(), 2, Some("delivered".into()), Some(201))
    );
    f.unsubscribe(user, retry).await;
    let redirect = f.register(user, v, "/redirect").await;
    let channel = f.channel(owner).await;
    assert!(f.mention(owner, user, channel).await);
    f.tick().await;
    v.receipt("/redirect", "mention").await;
    assert_eq!(
        f.delivery(redirect).await,
        ("failed".into(), 1, Some("http_rejected".into()), Some(302))
    );
    f.unsubscribe(user, redirect).await;
    f.register(user, v, "/gone").await;
    let channel = f.channel(owner).await;
    assert!(f.mention(owner, user, channel).await);
    f.tick().await;
    v.receipt("/gone", "mention").await;
    assert_eq!(f.subscriptions(user).await, json!({"subscriptions":[]}));
}

async fn escalation_and_replacement(
    f: &Fixture,
    v: &mut Verifier,
    owner: &Browser,
    user: &Browser,
) {
    let original = f.register(user, v, "/held").await;
    let channel = f.channel(owner).await;
    assert!(f.mention(owner, user, channel).await);
    let mut tick = std::pin::pin!(f.tick());
    let first = tokio::select! { m = v.receipt("/held", "mention") => m, _ = &mut tick => panic!("attempt was not held") };
    let before: (Uuid, i64) = sqlx::query_as("SELECT attempt_token, claimed_generation FROM notification_deliveries WHERE subscription_id = $1 AND state = 'sending'")
        .bind(original).fetch_one(&f.pool).await.unwrap();
    assert!(
        f.notice(user, channel, NotificationCategory::NeedsAction)
            .await
            .next_wake_at
            .is_some()
    );
    let after: (Uuid, i64, i64) = sqlx::query_as("SELECT attempt_token, claimed_generation, wanted_generation FROM notification_deliveries WHERE subscription_id = $1 AND state = 'sending'")
        .bind(original).fetch_one(&f.pool).await.unwrap();
    assert_eq!(after, (before.0, before.1, before.1 + 1));
    // A second Core sweep sees the durable lease but does not duplicate this live attempt.
    assert!(f.tick().await["next_wake_at"].is_string());
    v.send(&json!({"release": 201}));
    assert!(tick.await["next_wake_at"].is_string());
    assert_eq!(f.delivery(original).await.1, 0);
    f.tick().await;
    let second = v.receipt("/held", "needs_action").await;
    assert_eq!(first["payload"]["tag"], second["payload"]["tag"]);
    f.unsubscribe(user, original).await;

    let old = f.register(user, v, "/held-gone").await;
    let channel = f.channel(owner).await;
    assert!(f.mention(owner, user, channel).await);
    let mut tick = std::pin::pin!(f.tick());
    tokio::select! { _ = v.receipt("/held-gone", "mention") => (), _ = &mut tick => panic!("attempt was not held") }
    let new = f.register(owner, v, "/held-gone").await;
    assert_ne!(old, new, "cross-account handover requires a new binding ID");
    v.send(&json!({"release": 410}));
    tick.await;
    assert_eq!(
        f.subscriptions(owner).await,
        json!({"subscriptions":[{"id":new}]})
    );
    assert_eq!(f.subscriptions(user).await, json!({"subscriptions":[]}));
    f.unsubscribe(owner, new).await;
}

async fn visibility_and_recovery(f: &Fixture, v: &mut Verifier, owner: &Browser, user: &Browser) {
    let id = f.register(user, v, "/unexpected").await;
    for action in ["read", "done"] {
        let channel = f.channel(owner).await;
        let batch = f.notice(user, channel, NotificationCategory::Mention).await;
        assert!(batch.next_wake_at.is_some());
        expect(
            f.call(
                Method::POST,
                &format!("{}/inbox/{action}", f.workspace()),
                json!({ "notification_ids": batch.ids }),
                Some(user),
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
        f.tick().await;
        assert_eq!(
            f.delivery(id).await,
            ("skipped".into(), 0, Some("skipped_ineligible".into()), None)
        );
    }
    let channel = f.channel(owner).await;
    assert!(
        f.notice(user, channel, NotificationCategory::System)
            .await
            .next_wake_at
            .is_none()
    );
    expect(
        f.call(
            Method::PATCH,
            &format!("{BROWSER}/notification-preferences"),
            json!({"push_system": true}),
            Some(user),
        )
        .await,
        S::OK,
    )
    .await;
    let channel = f.channel(owner).await;
    assert!(
        f.notice(user, channel, NotificationCategory::System)
            .await
            .next_wake_at
            .is_some()
    );
    expect(
        f.call(
            Method::PATCH,
            &format!("{BROWSER}/notification-preferences"),
            json!({"push_system": false}),
            Some(user),
        )
        .await,
        S::OK,
    )
    .await;
    f.tick().await;
    assert_eq!(f.delivery(id).await.0, "skipped");

    let channel = f.channel(owner).await;
    assert!(f.mention(owner, user, channel).await);
    sqlx::query("UPDATE notification_deliveries SET state = 'sending', attempt_count = 5, claimed_generation = wanted_generation,
        retry_at = NULL, attempt_token = gen_random_uuid(), lease_until = clock_timestamp() WHERE subscription_id = $1 AND state = 'pending'")
        .bind(id).execute(&f.pool).await.unwrap();
    f.tick().await;
    assert_eq!(
        f.delivery(id).await,
        (
            "failed".into(),
            5,
            Some("attempt_outcome_unknown".into()),
            None
        )
    );
    f.unsubscribe(user, id).await;
}

async fn session_switch(f: &Fixture, v: &Verifier, owner: &Browser, user: &Browser) {
    let id = f.register(user, v, "/unexpected").await;
    expect(
        f.login(OWNER, "incorrect password", Some(user)).await,
        S::UNAUTHORIZED,
    )
    .await;
    assert_eq!(
        f.subscriptions(user).await,
        json!({"subscriptions":[{"id":id}]})
    );
    assert_eq!(push_regressions::generation(f, user).await, 0);
    let new_owner = Browser::from_response(f.login(OWNER, PASSWORD, Some(user)).await).await;
    assert_eq!(f.subscriptions(user).await, json!({"subscriptions":[]}));
    assert_eq!(push_regressions::generation(f, user).await, 1);
    f.register(&new_owner, v, "/unexpected").await;
    let next = f.signup("switch@example.test", Some(&new_owner)).await;
    assert_eq!(
        f.subscriptions(&new_owner).await,
        json!({"subscriptions":[]})
    );
    assert_eq!(push_regressions::generation(f, &new_owner).await, 1);
    let id = f.register(user, v, "/unexpected").await;
    let channel = f.channel(owner).await;
    assert!(f.mention(owner, user, channel).await);
    expect(
        f.call(
            Method::DELETE,
            &format!("{BROWSER}/auth/session"),
            Value::Null,
            Some(user),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    f.tick().await;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM push_subscriptions WHERE id = $1)")
            .bind(id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert!(!exists, "logical session revocation must delete bindings");
    assert_eq!(f.subscriptions(&next).await, json!({"subscriptions":[]}));
}
