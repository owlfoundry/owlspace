use std::sync::{Arc, Mutex};

use axum::{
    body::Body,
    http::{HeaderValue, Request},
};
use owlspace_server::{
    ServerBuilder, UsageEvent, UsageFuture, UsageResource, UsageSink, authority::AuthorityLimits,
};
use time::format_description::well_known::Rfc3339;
use tower::ServiceExt;

use super::*;

async fn browser_api(
    app: &Router,
    browser: &Browser,
    method: Method,
    path: &str,
    body: Value,
    status: S,
) -> Value {
    expect(call(app, method, path, body, Some(browser)).await, status).await
}

async fn context(app: &Router, browser: &Browser) -> Value {
    expect(
        request(
            app,
            Method::GET,
            "/api/browser/auth/session",
            Value::Null,
            Some(browser),
            "https://ignored.example",
        )
        .await,
        S::OK,
    )
    .await
}

async fn workspace(
    app: &Router,
    owner: &Browser,
    org: &str,
    name: &str,
    default_access: &str,
) -> Uuid {
    let body = browser_api(
        app,
        owner,
        Method::POST,
        &format!("{org}/workspaces"),
        json!({"name":name,"default_access":default_access}),
        S::CREATED,
    )
    .await;
    serde_json::from_value(body["workspace_id"].clone()).unwrap()
}

async fn open_local(
    url: String,
    customization: impl FnOnce(ServerBuilder) -> ServerBuilder,
) -> (Router, Browser, Uuid) {
    let app = customization(ServerBuilder::single_organization(ServerConfig {
        database_url: Some(secret(url)),
        auth_local_signup_enabled: true,
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        ..ServerConfig::default()
    }))
    .build()
    .await
    .unwrap();
    let (owner, info) = login(&app, "owner@example.test", PASSWORD).await;
    assert_eq!(info.as_object().unwrap().len(), 3);
    (
        app,
        owner,
        serde_json::from_value(info["account_id"].clone()).unwrap(),
    )
}

async fn sign_up(app: &Router, email: &str) -> (Browser, Uuid) {
    let (browser, body) = session(
        call(
            app,
            Method::POST,
            "/api/browser/auth/signup",
            registration(email),
            None,
        )
        .await,
    )
    .await;
    (
        browser,
        serde_json::from_value(body["account_id"].clone()).unwrap(),
    )
}

fn workspace_row(ctx: &Value, id: Uuid) -> Option<&Value> {
    ctx["organizations"][0]["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["workspace_id"] == json!(id))
}

#[derive(Default)]
struct SessionDiscovery(std::sync::Arc<std::sync::atomic::AtomicUsize>);

impl owlspace_server::CapabilitiesProvider for SessionDiscovery {
    fn browser_capabilities<'a>(
        &'a self,
        caller: Option<owlspace_server::BrowserCapabilityCaller>,
        locale: Option<&'a str>,
        db: &'a mut sqlx::PgConnection,
    ) -> std::pin::Pin<Box<dyn Future<Output = owlspace_server::BrowserCapabilities> + Send + 'a>>
    {
        Box::pin(async move {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let read_only: String = sqlx::query_scalar("SHOW transaction_read_only")
                .fetch_one(&mut *db)
                .await
                .unwrap();
            assert_eq!(read_only, "on");
            let caller = caller.filter(|caller| !caller.must_change_password);
            let notices = (caller.is_some() || locale.is_some()).then(|| {
                vec![owlspace_types::DeploymentNotice {
                    notice_id: caller
                        .map_or_else(|| "public".into(), |caller| caller.account_id.to_string()),
                    severity: "info".into(),
                    message: locale.unwrap_or("Scoped notice").into(),
                    href: None,
                    dismissible: false,
                }]
            });
            // Core must mask the badges even if a provider projects them for an anonymous caller.
            let mut organization_badges = Vec::new();
            if let Some(locale) = locale {
                let organization_id =
                    sqlx::query_scalar("SELECT id FROM organizations WHERE kind = 'fixed'")
                        .fetch_one(db)
                        .await
                        .unwrap();
                organization_badges.push(owlspace_types::OrganizationBadge {
                    organization_id,
                    label: locale.into(),
                    tone: None,
                    action_label: None,
                    action_href: None,
                });
            }
            owlspace_server::BrowserCapabilities {
                notices,
                organization_badges,
                ..Default::default()
            }
        })
    }
}

#[tokio::test]
async fn browser_discovery_projects_notices_and_badges_once_on_the_same_snapshot() {
    let Some((_db, url, _pool)) = common::postgres_migrated().await else {
        return;
    };
    let discovery = SessionDiscovery::default();
    let projections = discovery.0.clone();
    let (app, owner, _) =
        open_local(url, |builder| builder.with_capabilities_provider(discovery)).await;
    let long_browser_header =
        "zh-CN,zh;q=0.9,en-US;q=0.8,en;q=0.7,ja;q=0.6,fr;q=0.5,de;q=0.4,ko;q=0.3";
    let oversized_tag = "a".repeat(65);
    for (input, accepted) in [
        (Some("  zh-CN  "), Some("zh-CN")),
        (Some("en-US,en;q=0.9"), Some("en-US")),
        (Some(long_browser_header), Some("zh-CN")),
        (Some(" "), None),
        (Some("zh_CN"), None),
        (Some("*"), None),
        (Some("中文"), None),
        (Some(oversized_tag.as_str()), None),
        (None, None),
    ] {
        for (path, cache_control) in [
            ("/api/browser/capabilities", "private, no-store"),
            ("/api/browser/auth/session", "no-store"),
        ] {
            let before = projections.load(std::sync::atomic::Ordering::Relaxed);
            let mut req = Request::get(path).header(header::COOKIE, &owner.cookie);
            if let Some(value) = input {
                req = req.header(
                    header::ACCEPT_LANGUAGE,
                    HeaderValue::from_bytes(value.as_bytes()).unwrap(),
                );
            }
            let response = app
                .clone()
                .oneshot(req.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.headers()[header::CACHE_CONTROL], cache_control);
            assert_eq!(
                projections.load(std::sync::atomic::Ordering::Relaxed),
                before + 1
            );
            let body = expect(response, S::OK).await;
            let capabilities = body.get("capabilities").unwrap_or(&body);
            assert_eq!(
                capabilities["notices"][0]["message"],
                accepted.unwrap_or("Scoped notice")
            );
            assert_eq!(
                capabilities["organization_badges"][0]["label"].as_str(),
                accepted
            );
        }
    }
    let response = app
        .oneshot(
            Request::get("/api/browser/capabilities")
                .header(header::ACCEPT_LANGUAGE, "zh-CN")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let public = expect(response, S::OK).await;
    assert_eq!(public["notices"][0]["notice_id"], "public");
    assert_eq!(public["notices"][0]["message"], "zh-CN");
    assert!(public.get("organization_badges").is_none());
}

#[tokio::test]
async fn session_capabilities_share_verified_caller_and_preserve_public_discovery() {
    let Some((_db, url, _pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, owner, owner_id) = open_local(url, |builder| {
        builder.with_capabilities_provider(SessionDiscovery::default())
    })
    .await;
    let capabilities = "/api/browser/capabilities";
    let session = "/api/browser/auth/session";
    let anonymous = expect(
        call(&app, Method::GET, capabilities, Value::Null, None).await,
        S::OK,
    )
    .await;
    assert!(anonymous.get("notices").is_none());
    expect(
        call(&app, Method::GET, session, Value::Null, None).await,
        S::UNAUTHORIZED,
    )
    .await;

    let embedded = context(&app, &owner).await;
    let standalone = browser_api(&app, &owner, Method::GET, capabilities, Value::Null, S::OK).await;
    assert_eq!(embedded["capabilities"], standalone);
    assert_eq!(standalone["notices"][0]["notice_id"], json!(owner_id));
    browser_api(
        &app,
        &owner,
        Method::POST,
        "/api/browser/accounts",
        registration("temporary@example.test"),
        S::CREATED,
    )
    .await;
    let (temporary, _) = login(&app, "temporary@example.test", PASSWORD).await;
    let forced = context(&app, &temporary).await;
    assert_eq!(forced["must_change_password"], true);
    assert_eq!(forced["organizations"], json!([]));
    assert_eq!(forced["capabilities"], anonymous);
    assert_eq!(
        browser_api(
            &app,
            &temporary,
            Method::GET,
            capabilities,
            Value::Null,
            S::OK
        )
        .await,
        anonymous
    );
    browser_api(
        &app,
        &owner,
        Method::DELETE,
        session,
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(
        browser_api(&app, &owner, Method::GET, capabilities, Value::Null, S::OK).await,
        anonymous
    );
    browser_api(
        &app,
        &owner,
        Method::GET,
        session,
        Value::Null,
        S::UNAUTHORIZED,
    )
    .await;
}

#[derive(Clone, Default)]
struct UsageLog(Arc<Mutex<Vec<UsageEvent>>>);

impl UsageSink for UsageLog {
    fn record(&self, event: UsageEvent) -> UsageFuture<'_> {
        self.0.lock().unwrap().push(event);
        Box::pin(std::future::ready(Ok(())))
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "trace one Workspace from creation through deletion"
)]
async fn session_scope_discovers_effective_access_and_workspace_lifecycle() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let usage = UsageLog::default();
    let (app, owner, owner_id) =
        open_local(url, |builder| builder.with_usage_sink(usage.clone())).await;
    let fixed = scope(&pool).await;
    let org = format!("{BROWSER}/organizations/{}", fixed.organization_id);
    let initial = context(&app, &owner).await;
    assert_eq!(initial["account_id"], json!(owner_id));
    assert_eq!(initial["email"], "owner@example.test");
    assert_eq!(initial["csrf_token"], owner.csrf);
    assert_eq!(initial["organizations"][0]["kind"], "fixed");
    assert_eq!(initial["organizations"][0]["role"], "owner");
    assert_eq!(initial["organizations"][0]["suspended"], false);
    assert_eq!(
        workspace_row(&initial, fixed.workspace_id).unwrap()["is_default"],
        true
    );
    browser_api(
        &app,
        &owner,
        Method::POST,
        "/api/browser/organizations",
        json!({"name":"extra"}),
        S::NOT_FOUND,
    )
    .await;
    browser_api(
        &app,
        &owner,
        Method::PATCH,
        &org,
        json!({"name":"Renamed tenant"}),
        S::NO_CONTENT,
    )
    .await;
    let display_change = json!({"display_name":"  Edited Owner  "});
    let mut wrong_csrf = owner.clone();
    wrong_csrf.csrf = "wrong".to_owned();
    browser_api(
        &app,
        &wrong_csrf,
        Method::PATCH,
        "/api/browser/me",
        display_change.clone(),
        S::FORBIDDEN,
    )
    .await;
    expect(
        request(
            &app,
            Method::PATCH,
            "/api/browser/me",
            display_change.clone(),
            Some(&owner),
            "https://other.example",
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    browser_api(
        &app,
        &owner,
        Method::PATCH,
        "/api/browser/me",
        display_change,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(context(&app, &owner).await["display_name"], "Edited Owner");
    let (member, member_id) = sign_up(&app, "member@example.test").await;
    let read = workspace(&app, &owner, &org, "Read", "read").await;
    let private = workspace(&app, &owner, &org, "Private", "none").await;
    let write = workspace(&app, &owner, &org, "Write", "write").await;
    let explicit: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM members WHERE account_id = $1 AND workspace_id = ANY($2)",
    )
    .bind(member_id)
    .bind([read, private, write].as_slice())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(explicit, 0);
    let general: String =
        sqlx::query_scalar("SELECT name FROM channels WHERE workspace_id = $1 AND is_default")
            .bind(read)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(general, "general");
    let discovery = context(&app, &member).await;
    assert_eq!(discovery["organizations"][0]["name"], "Renamed tenant");
    assert_eq!(
        workspace_row(&discovery, read).unwrap()["effective_role"],
        "viewer"
    );
    assert_eq!(
        workspace_row(&discovery, write).unwrap()["effective_role"],
        "member"
    );
    assert!(workspace_row(&discovery, private).is_none());
    assert_eq!(
        workspace_row(&context(&app, &owner).await, private).unwrap()["effective_role"],
        "admin"
    );

    let ws = format!("{org}/workspaces/{read}");
    let path = |suffix: &str| format!("{ws}/{suffix}");
    let default_archive = format!("{org}/workspaces/{}/archive", fixed.workspace_id);
    browser_api(
        &app,
        &owner,
        Method::POST,
        &default_archive,
        Value::Null,
        S::BAD_REQUEST,
    )
    .await;
    browser_api(
        &app,
        &owner,
        Method::POST,
        &path("reopen"),
        Value::Null,
        S::BAD_REQUEST,
    )
    .await;
    browser_api(
        &app,
        &member,
        Method::PATCH,
        &ws,
        json!({"name":"Denied"}),
        S::FORBIDDEN,
    )
    .await;
    let machine = Uuid::new_v4();
    sqlx::query("INSERT INTO machines (organization_id,id,owner_account_id,installation_id,kind,name) VALUES ($1,$2,$3,$2,'local_daemon','Test Machine')")
        .bind(fixed.organization_id).bind(machine).bind(owner_id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO workspace_machines (organization_id,workspace_id,machine_id) VALUES ($1,$2,$3)")
        .bind(fixed.organization_id).bind(read).bind(machine).execute(&pool).await.unwrap();
    browser_api(
        &app,
        &owner,
        Method::PATCH,
        &ws,
        json!({"name":"Renamed space","default_access":"write"}),
        S::NO_CONTENT,
    )
    .await;
    let binding: i64 = sqlx::query_scalar("SELECT binding_version FROM machines WHERE id = $1")
        .bind(machine)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(binding, 1);
    let discovery = context(&app, &member).await;
    let ws_info = workspace_row(&discovery, read).unwrap();
    assert_eq!(ws_info["name"], "Renamed space");
    assert_eq!(ws_info["effective_role"], "member");
    assert_eq!(ws_info["default_access"], "write");
    browser_api(
        &app,
        &owner,
        Method::POST,
        &path("archive"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(
        workspace_row(&context(&app, &member).await, read).unwrap()["lifecycle"],
        "archived"
    );
    browser_api(
        &app,
        &owner,
        Method::POST,
        &path("reopen"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(
        workspace_row(&context(&app, &member).await, read).unwrap()["lifecycle"],
        "active"
    );
    browser_api(
        &app,
        &owner,
        Method::DELETE,
        &format!("{org}/workspaces/{}", fixed.workspace_id),
        Value::Null,
        S::BAD_REQUEST,
    )
    .await;
    browser_api(
        &app,
        &owner,
        Method::DELETE,
        &ws,
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    browser_api(
        &app,
        &owner,
        Method::POST,
        &path("reopen"),
        Value::Null,
        S::BAD_REQUEST,
    )
    .await;
    assert!(workspace_row(&context(&app, &owner).await, read).is_none());
    let deltas: Vec<_> = usage
        .0
        .lock()
        .unwrap()
        .iter()
        .filter_map(|event| match event {
            UsageEvent::ResourceDelta {
                workspace_id: Some(workspace_id),
                resource: UsageResource::Workspace,
                delta,
                ..
            } if *workspace_id == read => Some(*delta),
            _ => None,
        })
        .collect();
    assert_eq!(deltas, [1, -1]);
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "verify authority from membership through Group grant cleanup"
)]
async fn explicit_memberships_and_group_removal_are_workspace_scoped() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, owner, owner_id) = open_local(url, std::convert::identity).await;
    let (_, new_account) = sign_up(&app, "person@example.test").await;
    let fixed = scope(&pool).await;
    let org = format!("{BROWSER}/organizations/{}", fixed.organization_id);
    let ws_id = workspace(&app, &owner, &org, "Test", "write").await;
    let ws = format!("{org}/workspaces/{ws_id}");
    let memberships = format!("{ws}/memberships");
    let membership = format!("{memberships}/{new_account}");
    let list = browser_api(
        &app,
        &owner,
        Method::GET,
        &format!("{org}/members"),
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(list.as_array().unwrap().len(), 2);
    let before = browser_api(&app, &owner, Method::GET, &memberships, Value::Null, S::OK).await;
    assert_eq!(before.as_array().unwrap().len(), 1);
    browser_api(
        &app,
        &owner,
        Method::PUT,
        &membership,
        json!({"role":"member"}),
        S::NO_CONTENT,
    )
    .await;
    let list = browser_api(&app, &owner, Method::GET, &memberships, Value::Null, S::OK).await;
    let member = list
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["account_id"] == json!(new_account))
        .unwrap();
    let principal = member["principal_id"].as_str().unwrap();
    assert_eq!(member["role"], "member");
    let group_url = format!("{ws}/groups");
    let groups = browser_api(&app, &owner, Method::GET, &group_url, Value::Null, S::OK).await;
    let default_group = groups[0]["group_id"].as_str().unwrap();
    assert_eq!(groups[0]["name"], "default");
    let default_path = format!("{group_url}/{default_group}");
    browser_api(
        &app,
        &owner,
        Method::PATCH,
        &default_path,
        json!({"name":"Other"}),
        S::BAD_REQUEST,
    )
    .await;
    browser_api(
        &app,
        &owner,
        Method::DELETE,
        &default_path,
        Value::Null,
        S::BAD_REQUEST,
    )
    .await;
    let group = browser_api(
        &app,
        &owner,
        Method::POST,
        &group_url,
        json!({"name":"New group"}),
        S::CREATED,
    )
    .await;
    let group_id: Uuid = serde_json::from_value(group["group_id"].clone()).unwrap();
    let group = format!("{group_url}/{group_id}");
    browser_api(
        &app,
        &owner,
        Method::PATCH,
        &group,
        json!({"name":"Renamed group"}),
        S::NO_CONTENT,
    )
    .await;
    let group_principal = format!("{group}/principals/{principal}");
    browser_api(
        &app,
        &owner,
        Method::PUT,
        &group_principal,
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    browser_api(
        &app,
        &owner,
        Method::DELETE,
        &group_principal,
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    browser_api(
        &app,
        &owner,
        Method::PUT,
        &group_principal,
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let machine = Uuid::new_v4();
    sqlx::query("INSERT INTO machines (organization_id,id,owner_account_id,installation_id,kind,name) VALUES ($1,$2,$3,$2,'local_daemon','Test machine')")
        .bind(fixed.organization_id).bind(machine).bind(owner_id).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO workspace_machines (organization_id,workspace_id,machine_id) VALUES ($1,$2,$3)")
        .bind(fixed.organization_id).bind(ws_id).bind(machine).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO group_machines (organization_id,workspace_id,group_id,machine_id,automatic) VALUES ($1,$2,$3,$4,true)")
        .bind(fixed.organization_id).bind(ws_id).bind(Uuid::parse_str(default_group).unwrap()).bind(machine).execute(&pool).await.unwrap();
    browser_api(
        &app,
        &owner,
        Method::PUT,
        &format!("{group}/machines/{machine}"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let grants = browser_api(&app, &owner, Method::GET, &group_url, Value::Null, S::OK).await;
    let rows = grants.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let renamed = rows
        .iter()
        .find(|row| row["group_id"] == json!(group_id))
        .unwrap();
    let default = rows
        .iter()
        .find(|row| row["group_id"] == default_group)
        .unwrap();
    assert_eq!(renamed["name"], "Renamed group");
    assert_eq!(renamed["principal_ids"], json!([principal]));
    assert_eq!(
        renamed["machine_grants"],
        json!([{"machine_id":machine,"automatic":false}])
    );
    assert_eq!(
        default["machine_grants"],
        json!([{"machine_id":machine,"automatic":true}])
    );
    browser_api(
        &app,
        &owner,
        Method::DELETE,
        &group,
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let children: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM group_principals WHERE group_id = $1) + (SELECT count(*) FROM group_machines WHERE group_id = $1)")
        .bind(group_id).fetch_one(&pool).await.unwrap();
    assert_eq!(children, 0);
    browser_api(
        &app,
        &owner,
        Method::PUT,
        &group_principal,
        Value::Null,
        S::FORBIDDEN,
    )
    .await;
    browser_api(
        &app,
        &owner,
        Method::DELETE,
        &membership,
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let explicit = browser_api(&app, &owner, Method::GET, &memberships, Value::Null, S::OK).await;
    assert_eq!(explicit.as_array().unwrap().len(), 1);
    browser_api(
        &app,
        &owner,
        Method::DELETE,
        &format!("{org}/members/{new_account}"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    let org_members = browser_api(
        &app,
        &owner,
        Method::GET,
        &format!("{org}/members"),
        Value::Null,
        S::OK,
    )
    .await;
    assert_eq!(org_members.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn concurrent_owner_changes_recheck_old_role_and_preserve_one_active_owner() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, first, first_id) = open_local(url, std::convert::identity).await;
    let (second, second_id) = sign_up(&app, "second@example.test").await;
    let fixed = scope(&pool).await;
    let org = format!("{BROWSER}/organizations/{}", fixed.organization_id);
    let member = |target| format!("{org}/members/{target}");
    let a = member(first_id);
    let b = member(second_id);
    browser_api(
        &app,
        &first,
        Method::PUT,
        &b,
        json!({"role":"owner"}),
        S::NO_CONTENT,
    )
    .await;
    let (a, b) = tokio::join!(
        call(
            &app,
            Method::PUT,
            &a,
            json!({"role":"member"}),
            Some(&first)
        ),
        call(
            &app,
            Method::PUT,
            &b,
            json!({"role":"viewer"}),
            Some(&second)
        ),
    );
    let loser = if a.status() == S::NO_CONTENT {
        b
    } else {
        assert_eq!(b.status(), S::NO_CONTENT);
        a
    };
    assert_eq!(expect(loser, S::CONFLICT).await["code"], "last_org_owner");
    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM organization_members WHERE organization_id = $1 AND active AND role='owner'")
        .bind(fixed.organization_id).fetch_one(&pool).await.unwrap();
    assert_eq!(remaining, 1);
}

async fn preview(app: &Router, token: &str, status: S) -> Value {
    let response = call(
        app,
        Method::GET,
        &format!("{BROWSER}/invites/{token}"),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    expect(response, status).await
}

async fn create_invite(app: &Router, browser: &Browser, path: &str, body: Value) -> Value {
    let response = call(app, Method::POST, path, body, Some(browser)).await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    expect(response, S::CREATED).await
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise invite lifecycle with real concurrent Browser joins"
)]
async fn invite_scope_preview_bounds_and_concurrent_seats() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, owner, _) = open_local(url, |builder| {
        builder.with_quota_policy(AuthorityLimits {
            billable_seats: Some(2),
            ..AuthorityLimits::default()
        })
    })
    .await;
    let fixed = scope(&pool).await;
    let org = format!("{BROWSER}/organizations/{}", fixed.organization_id);
    let ws = format!("{org}/workspaces/{}", fixed.workspace_id);
    let org_invites = format!("{org}/invites");
    let ws_invites = format!("{ws}/invites");
    let now = OffsetDateTime::now_utc();
    let expires = (now + Duration::hours(1)).format(&Rfc3339).unwrap();
    let past_deadline = (now - Duration::hours(1)).format(&Rfc3339).unwrap();
    for invalid in [
        json!({"role":"member"}),
        json!({"role":"admin","expires_at":expires,"max_uses":0}),
        json!({"role":"member","expires_at":past_deadline,"max_uses":1}),
    ] {
        browser_api(
            &app,
            &owner,
            Method::POST,
            &org_invites,
            invalid,
            S::BAD_REQUEST,
        )
        .await;
    }
    let viewer = create_invite(&app, &owner, &org_invites, json!({"role":"viewer"})).await;
    let viewer_token = viewer["token"].as_str().unwrap();
    let viewer_id = viewer["invite_id"].as_str().unwrap();
    let limited = create_invite(
        &app,
        &owner,
        &ws_invites,
        json!({"role":"viewer","max_uses":1}),
    )
    .await;
    let limited_token = limited["token"].as_str().unwrap();
    assert_eq!(
        preview(&app, limited_token, S::OK).await,
        json!({"organization_name":"OwlSpace","workspace_name":"OwlSpace","role":"viewer","auth_providers":["local_password"]})
    );
    let org_list = browser_api(&app, &owner, Method::GET, &org_invites, Value::Null, S::OK).await;
    assert_eq!(org_list.as_array().unwrap().len(), 1);
    assert_eq!(org_list[0]["invite_id"], viewer_id);
    assert!(org_list[0].get("token").is_none() && org_list[0].get("verifier").is_none());
    let ws_list = browser_api(&app, &owner, Method::GET, &ws_invites, Value::Null, S::OK).await;
    assert_eq!(ws_list.as_array().unwrap().len(), 1);
    assert_eq!(ws_list[0]["invite_id"], limited["invite_id"]);
    assert_eq!(ws_list[0]["uses_count"], 0);
    browser_api(
        &app,
        &owner,
        Method::DELETE,
        &format!("{ws_invites}/{viewer_id}"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(preview(&app, viewer_token, S::OK).await["role"], "viewer");
    let join = |token: &str, email| json!({"token":token,"registration":registration(email)});
    let (a, _) = session(
        call(
            &app,
            Method::POST,
            "/api/browser/auth/invite-registration",
            join(limited_token, "a@example.test"),
            None,
        )
        .await,
    )
    .await;
    let (b, _) = session(
        call(
            &app,
            Method::POST,
            "/api/browser/auth/invite-registration",
            join(viewer_token, "b@example.test"),
            None,
        )
        .await,
    )
    .await;
    let unavailable = preview(&app, "unknown", S::NOT_FOUND).await;
    assert_eq!(
        preview(&app, limited_token, S::NOT_FOUND).await,
        unavailable
    );
    assert_eq!(
        browser_api(&app, &owner, Method::GET, &ws_invites, Value::Null, S::OK).await,
        json!([])
    );
    let first = create_invite(
        &app,
        &owner,
        &org_invites,
        json!({"role":"member","max_uses":1,"expires_at": expires}),
    )
    .await;
    let second = create_invite(
        &app,
        &owner,
        &org_invites,
        json!({"role":"member","max_uses":1,"expires_at": expires}),
    )
    .await;
    let redeemer = "/api/browser/auth/invite";
    let (r1, r2) = tokio::join!(
        call(
            &app,
            Method::POST,
            redeemer,
            json!({"token":first["token"]}),
            Some(&a)
        ),
        call(
            &app,
            Method::POST,
            redeemer,
            json!({"token":second["token"]}),
            Some(&b)
        ),
    );
    let (loser, used, unused) = if r1.status() == S::NO_CONTENT {
        (r2, first, second)
    } else {
        assert_eq!(r2.status(), S::NO_CONTENT);
        (r1, second, first)
    };
    assert_eq!(expect(loser, S::CONFLICT).await["code"], "quota_exceeded");
    assert_eq!(
        preview(&app, used["token"].as_str().unwrap(), S::NOT_FOUND).await,
        unavailable
    );
    assert_eq!(
        preview(&app, unused["token"].as_str().unwrap(), S::OK).await["role"],
        "member"
    );
    let unused_id: Uuid = serde_json::from_value(unused["invite_id"].clone()).unwrap();
    sqlx::query(
        "UPDATE invites SET expires_at = clock_timestamp() - interval '1 hour' WHERE id = $1",
    )
    .bind(unused_id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        preview(&app, unused["token"].as_str().unwrap(), S::NOT_FOUND).await,
        unavailable
    );
    browser_api(
        &app,
        &owner,
        Method::DELETE,
        &format!("{org_invites}/{viewer_id}"),
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(preview(&app, viewer_token, S::NOT_FOUND).await, unavailable);
    assert_eq!(
        browser_api(&app, &owner, Method::GET, &org_invites, Value::Null, S::OK).await,
        json!([])
    );
}

#[derive(Clone)]
struct SuspensionPolicy {
    suspended: Arc<std::sync::atomic::AtomicBool>,
    broken_projection: Arc<std::sync::atomic::AtomicBool>,
}

impl owlspace_server::authority::QuotaPolicy for SuspensionPolicy {
    fn limits<'a>(
        &'a self,
        _: &'a mut sqlx::PgConnection,
        _: Uuid,
    ) -> owlspace_server::authority::AuthorityFuture<'a, AuthorityLimits> {
        Box::pin(std::future::ready(Ok(AuthorityLimits {
            billable_seats: Some(2),
            ..AuthorityLimits::default()
        })))
    }

    fn check_write_access<'a>(
        &'a self,
        db: &'a mut sqlx::PgConnection,
        org: Uuid,
    ) -> owlspace_server::authority::AuthorityFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE")
                .bind(org)
                .execute(db)
                .await?;
            if self.suspended.load(std::sync::atomic::Ordering::SeqCst) {
                Err(AuthorityError::OrganizationSuspended)
            } else {
                Ok(())
            }
        })
    }

    fn organization_suspended<'a>(
        &'a self,
        db: &'a mut sqlx::PgConnection,
        _: Uuid,
    ) -> owlspace_server::authority::AuthorityFuture<'a, bool> {
        Box::pin(async move {
            let mode: String = sqlx::query_scalar("SHOW transaction_read_only")
                .fetch_one(&mut *db)
                .await?;
            assert_eq!(mode, "on");
            if self
                .broken_projection
                .load(std::sync::atomic::Ordering::SeqCst)
            {
                sqlx::query("SELECT 1 / 0").execute(db).await?;
            }
            Ok(self.suspended.load(std::sync::atomic::Ordering::SeqCst))
        })
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "verify suspension projection and post-settlement usage on admin mutations"
)]
async fn suspension_projection_and_usage_follow_the_transaction_outcome() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let policy = SuspensionPolicy {
        suspended: Arc::new(AtomicBool::new(false)),
        broken_projection: Arc::new(AtomicBool::new(false)),
    };
    let usage = UsageLog::default();
    let (app, owner, _) = open_local(url, |builder| {
        builder
            .with_quota_policy(policy.clone())
            .with_usage_sink(usage.clone())
    })
    .await;
    let fixed = scope(&pool).await;
    let org = format!("{BROWSER}/organizations/{}", fixed.organization_id);
    let workspace_id = workspace(&app, &owner, &org, "Delete me", "none").await;
    let ws = format!("{org}/workspaces/{workspace_id}");
    let user = Uuid::new_v4();
    let other = Uuid::new_v4();
    for id in [user, other] {
        sqlx::query("INSERT INTO accounts (id, display_name) VALUES ($1, 'User')")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        browser_api(
            &app,
            &owner,
            Method::PUT,
            &format!("{org}/members/{id}"),
            json!({"role":"viewer"}),
            S::NO_CONTENT,
        )
        .await;
    }
    usage.0.lock().unwrap().clear();
    let promote = |id| format!("{ws}/memberships/{id}");
    for status in [S::NO_CONTENT, S::NO_CONTENT] {
        browser_api(
            &app,
            &owner,
            Method::PUT,
            &promote(user),
            json!({"role":"member"}),
            status,
        )
        .await;
    }
    assert_eq!(
        browser_api(
            &app,
            &owner,
            Method::PUT,
            &promote(other),
            json!({"role":"member"}),
            S::CONFLICT
        )
        .await["code"],
        "quota_exceeded"
    );
    browser_api(
        &app,
        &owner,
        Method::PUT,
        &format!("{org}/members/{user}"),
        json!({"role":"viewer"}),
        S::NO_CONTENT,
    )
    .await;
    {
        let events = usage.0.lock().unwrap();
        assert!(matches!(events.as_slice(), [
            UsageEvent::ResourceDelta { resource: UsageResource::Seat, delta: 1, .. },
            UsageEvent::QuotaRejected { workspace_id: Some(id), .. },
            UsageEvent::ResourceDelta { resource: UsageResource::Seat, delta: -1, .. },
        ] if *id == workspace_id));
    }
    policy.suspended.store(true, SeqCst);
    assert_eq!(
        context(&app, &owner).await["organizations"][0]["suspended"],
        true
    );
    let denied = browser_api(
        &app,
        &owner,
        Method::PATCH,
        &ws,
        json!({"name":"Rejected","default_access":"write"}),
        S::FORBIDDEN,
    )
    .await;
    assert_eq!(denied["code"], "organization_suspended");
    assert_eq!(usage.0.lock().unwrap().len(), 3);
    assert_eq!(
        workspace_row(&context(&app, &owner).await, workspace_id).unwrap()["name"],
        "Delete me"
    );
    browser_api(
        &app,
        &owner,
        Method::DELETE,
        &ws,
        Value::Null,
        S::NO_CONTENT,
    )
    .await;
    assert!(workspace_row(&context(&app, &owner).await, workspace_id).is_none());
    policy.broken_projection.store(true, SeqCst);
    assert_eq!(
        browser_api(
            &app,
            &owner,
            Method::GET,
            "/api/browser/auth/session",
            Value::Null,
            S::INTERNAL_SERVER_ERROR
        )
        .await["code"],
        "internal_error"
    );
}
