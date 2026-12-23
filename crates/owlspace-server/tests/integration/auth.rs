mod account_change;
mod administration;
mod idle_session;
mod owlauth;

use crate::common::{self, auth as browser};
use axum::{
    Router,
    http::{Method, StatusCode as S, header},
};
use browser::{
    BROWSER, Browser, PASSWORD, build, call, expect, login, registration, request, secret, session,
};
use owlspace_server::{
    ServerConfig,
    auth::{AuthError, AuthService, BearerSurface},
    authority::{
        AuthorityError, DefaultAccess, HumanCaller, InviteBounds, InviteMint, InviteScope, OrgRole,
        WorkspaceAction, WorkspaceRole, WorkspaceScope,
    },
    config::SecretSource,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

const EXCHANGE: &str = "/api/machine/pat-exchange";

async fn scope(pool: &PgPool) -> WorkspaceScope {
    let (organization_id, workspace_id) =
        sqlx::query_as("SELECT id, default_workspace_id FROM organizations WHERE kind = 'fixed'")
            .fetch_one(pool)
            .await
            .unwrap();
    WorkspaceScope {
        organization_id,
        workspace_id,
    }
}

async fn post(app: &Router, path: &str, input: Value, browser: &Browser, status: S) -> Value {
    expect(
        call(
            app,
            Method::POST,
            &format!("{BROWSER}{path}"),
            input,
            Some(browser),
        )
        .await,
        status,
    )
    .await
}

async fn anonymous_post(app: &Router, path: &str, input: Value, status: S) -> Value {
    expect(
        call(app, Method::POST, &format!("{BROWSER}{path}"), input, None).await,
        status,
    )
    .await
}

#[tokio::test]
async fn startup_bootstraps_from_password_file_and_never_reads_it_again() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let db = secret(url);
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), format!("{PASSWORD}\n")).unwrap();
    let config = ServerConfig {
        database_url: Some(db),
        pwa_base_path: "/owl/".into(),
        bootstrap_admin_email: Some("  ADMIN@EXAMPLE.TEST  ".into()),
        bootstrap_admin_password: Some(SecretSource::File(file.path().to_owned())),
        ..ServerConfig::default()
    };
    let (app, _) = build(config.clone()).await;
    let signed_in = call(
        &app,
        Method::POST,
        &format!("{BROWSER}/auth/login"),
        json!({"email":"admin@example.test", "password":PASSWORD}),
        None,
    )
    .await;
    assert!(
        signed_in.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .split("; ")
            .any(|part| part == "Max-Age=604800")
    );
    let (_, account) = session(signed_in).await;
    let actual: (String, String, String) = sqlx::query_as("SELECT c.email, m.role, w.role FROM organization_members m JOIN local_credentials c ON c.account_id=m.account_id JOIN members w ON w.account_id=c.account_id AND w.organization_id=m.organization_id")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(
        actual,
        ("admin@example.test".into(), "owner".into(), "admin".into())
    );
    assert!(!account["must_change_password"].as_bool().unwrap());
    assert_eq!(
        initial_names(&pool).await,
        ("OwlSpace".into(), "OwlSpace".into())
    );
    file.close().unwrap();
    let (restarted, _) = build(config).await;
    for method in [Method::GET, Method::POST] {
        expect(
            call(&restarted, method, "/api/browser/setup", Value::Null, None).await,
            S::NOT_FOUND,
        )
        .await;
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM accounts")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn setup_api_is_independent_of_the_spa_mount() {
    for base in ["/", "/app/"] {
        let Some((_db, url, _pool)) = common::postgres_migrated().await else {
            return;
        };
        let (app, _) = build(ServerConfig {
            database_url: Some(secret(url)),
            pwa_base_path: base.into(),
            ..ServerConfig::default()
        })
        .await;
        let page = format!("{base}setup");
        let input = registration("setup@example.test");
        for method in [Method::GET, Method::POST] {
            expect(
                call(&app, method, &page, input.clone(), None).await,
                S::NOT_FOUND,
            )
            .await;
        }
        let api = "/api/browser/setup";
        expect(
            call(&app, Method::GET, api, Value::Null, None).await,
            S::NO_CONTENT,
        )
        .await;
        expect(
            request(
                &app,
                Method::POST,
                api,
                input.clone(),
                None,
                "https://other.example",
            )
            .await,
            S::FORBIDDEN,
        )
        .await;
        expect(call(&app, Method::POST, api, input, None).await, S::CREATED).await;
        expect(
            call(&app, Method::GET, api, Value::Null, None).await,
            S::NOT_FOUND,
        )
        .await;
    }
}

async fn initial_names(pool: &PgPool) -> (String, String) {
    sqlx::query_as(
        "SELECT o.name, w.name FROM organizations o
         JOIN workspaces w ON (w.organization_id, w.id) = (o.id, o.default_workspace_id)
         WHERE o.kind = 'fixed'",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn setup_names_the_fixed_organization_and_default_workspace() {
    for (organization, workspace, expected) in [
        (None, None, ("OwlSpace", "OwlSpace")),
        (Some(" "), Some("\t"), ("OwlSpace", "OwlSpace")),
        (Some("  Acme  "), Some(" "), ("Acme", "Acme")),
        (Some("Acme"), Some("  Research  "), ("Acme", "Research")),
    ] {
        let Some((_db, url, pool)) = common::postgres_migrated().await else {
            return;
        };
        let (app, _) = build(ServerConfig {
            database_url: Some(secret(url)),
            ..ServerConfig::default()
        })
        .await;
        let mut input = registration("setup@example.test");
        if let Some(name) = organization {
            input["organization_name"] = json!(name);
        }
        if let Some(name) = workspace {
            input["workspace_name"] = json!(name);
        }
        anonymous_post(&app, "/setup", input, S::CREATED).await;
        assert_eq!(
            initial_names(&pool).await,
            (expected.0.into(), expected.1.into())
        );
    }
}

#[tokio::test]
async fn setup_rejects_a_nul_in_organization_name_without_consuming_first_boot() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (app, _) = build(ServerConfig {
        database_url: Some(secret(url)),
        ..ServerConfig::default()
    })
    .await;
    let mut input = registration("setup@example.test");
    input["organization_name"] = json!("Invalid\0team");
    anonymous_post(&app, "/setup", input.clone(), S::BAD_REQUEST).await;
    let remaining: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM accounts), (SELECT count(*) FROM organizations),
                (SELECT count(*) FROM workspaces)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(remaining, (0, 0, 0));
    input["organization_name"] = json!("Valid team");
    anonymous_post(&app, "/setup", input, S::CREATED).await;
    assert_eq!(
        initial_names(&pool).await,
        ("Valid team".into(), "Valid team".into())
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise a single local deployment through onboarding and recovery"
)]
async fn setup_invite_and_password_lifecycle() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let db = secret(url);
    let (app, auth) = build(ServerConfig {
        database_url: Some(db),
        ..ServerConfig::default()
    })
    .await;
    let available = call(&app, Method::GET, "/api/browser/setup", Value::Null, None).await;
    assert!(!available.headers().contains_key(header::SET_COOKIE));
    expect(available, S::NO_CONTENT).await;
    let (a, b) = tokio::join!(
        call(
            &app,
            Method::POST,
            "/api/browser/setup",
            registration("owner@example.test"),
            None
        ),
        call(
            &app,
            Method::POST,
            "/api/browser/setup",
            registration("owner@example.test"),
            None
        ),
    );
    let mut statuses = [a.status(), b.status()];
    statuses.sort_unstable();
    assert_eq!(statuses, [S::CREATED, S::NOT_FOUND]);
    expect(
        call(&app, Method::POST, "/api/browser/setup", Value::Null, None).await,
        S::NOT_FOUND,
    )
    .await;
    anonymous_post(
        &app,
        "/auth/signup",
        registration("closed@example.test"),
        S::NOT_FOUND,
    )
    .await;
    let (owner, info) = login(&app, "owner@example.test", PASSWORD).await;
    let owner_id: Uuid = serde_json::from_value(info["account_id"].clone()).unwrap();
    let boundary = scope(&pool).await;
    let mut tx = auth.begin().await.unwrap();
    let invite = auth
        .authority()
        .mint_invite(
            &mut tx,
            HumanCaller {
                account_id: owner_id,
            },
            InviteMint {
                scope: InviteScope::Workspace(boundary),
                role: WorkspaceRole::Member,
                idempotency_key: "local-invite",
                bounds: InviteBounds {
                    max_uses: Some(1),
                    expires_at: Some(OffsetDateTime::now_utc() + Duration::HOUR),
                },
            },
        )
        .await
        .unwrap()
        .token
        .unwrap();
    tx.commit().await.unwrap();
    let invite_path = format!("{BROWSER}/auth/invite-registration");
    let (a, b) = tokio::join!(
        call(
            &app,
            Method::POST,
            &invite_path,
            json!({"token":invite,"registration":registration("a@example.test")}),
            None
        ),
        call(
            &app,
            Method::POST,
            &invite_path,
            json!({"token":invite,"registration":registration("b@example.test")}),
            None
        ),
    );
    let (winner, loser) = if a.status() == S::OK { (a, b) } else { (b, a) };
    let (member, member_info) = session(winner).await;
    expect(loser, S::BAD_REQUEST).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM local_credentials")
            .fetch_one(&pool)
            .await
            .unwrap(),
        2
    );

    let created = post(
        &app,
        "/accounts",
        registration("created@example.test"),
        &owner,
        S::CREATED,
    )
    .await;
    let (temporary, account) = login(&app, "created@example.test", PASSWORD).await;
    assert_eq!(account["account_id"], created["account_id"]);
    assert_eq!(account["must_change_password"], true);
    assert_eq!(account.as_object().unwrap().len(), 3);
    let context = expect(
        call(
            &app,
            Method::GET,
            "/api/browser/auth/session",
            Value::Null,
            Some(&temporary),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(context["account_id"], created["account_id"]);
    assert_eq!(context["email"], "created@example.test");
    assert_eq!(context["display_name"], "Test Account");
    assert_eq!(context["must_change_password"], true);
    assert_eq!(context["organizations"], json!([]));
    expect(
        call(
            &app,
            Method::PATCH,
            "/api/browser/me",
            json!({"display_name":"Premature"}),
            Some(&temporary),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let blocked = post(&app, "/pats", json!({}), &temporary, S::FORBIDDEN).await;
    assert_eq!(blocked["code"], "password_change_required");
    let new_password = "a different correct battery";
    post(
        &app,
        "/auth/change-password",
        json!({"current_password":"incorrect password","new_password":new_password}),
        &temporary,
        S::UNAUTHORIZED,
    )
    .await;
    post(
        &app,
        "/auth/change-password",
        json!({"current_password":PASSWORD,"new_password":new_password}),
        &temporary,
        S::NO_CONTENT,
    )
    .await;
    expect(
        call(
            &app,
            Method::GET,
            &format!("{BROWSER}/auth/session"),
            Value::Null,
            Some(&temporary),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    assert_eq!(
        login(&app, "created@example.test", new_password).await.1["must_change_password"],
        false
    );

    let reset_path = format!(
        "/accounts/{}/password-reset",
        member_info["account_id"].as_str().unwrap()
    );
    let issued = call(
        &app,
        Method::POST,
        &format!("{BROWSER}{reset_path}"),
        Value::Null,
        Some(&owner),
    )
    .await;
    assert_eq!(issued.headers()[header::CACHE_CONTROL], "no-store");
    let issued = expect(issued, S::CREATED).await;
    let token = issued["reset_path"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap();
    let reset = json!({"token":token,"new_password":new_password});
    anonymous_post(&app, "/auth/reset-password", reset.clone(), S::NO_CONTENT).await;
    anonymous_post(&app, "/auth/reset-password", reset, S::UNAUTHORIZED).await;
    expect(
        call(
            &app,
            Method::GET,
            &format!("{BROWSER}/auth/session"),
            Value::Null,
            Some(&member),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let disable_owner = format!("/accounts/{owner_id}/disable");
    assert_eq!(
        post(&app, &disable_owner, Value::Null, &owner, S::CONFLICT).await["code"],
        "last_org_owner"
    );
}

fn grant(scope: WorkspaceScope, mode: &str) -> Value {
    json!({"organization_id":scope.organization_id,"workspaces":[{"workspace_id":scope.workspace_id,"scope":mode}],"label":"Integration test"})
}

async fn admits(
    auth: &AuthService,
    token: &str,
    surface: BearerSurface,
    scope: WorkspaceScope,
    action: WorkspaceAction,
) -> bool {
    pat_admission(auth, token, surface, scope, action)
        .await
        .is_ok()
}

async fn pat_admission(
    auth: &AuthService,
    token: &str,
    surface: BearerSurface,
    scope: WorkspaceScope,
    action: WorkspaceAction,
) -> Result<(), AuthError> {
    let mut tx = auth.begin().await.unwrap();
    let result = auth
        .authorize_bearer(&mut tx, token, surface, scope, action)
        .await;
    tx.rollback().await.unwrap();
    result.map(|_| ())
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "follow one account and its issued credentials through their full lifecycle"
)]
async fn scoped_credentials_exchange_once_and_revoke_under_live_authority() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let db = secret(url);
    let config = ServerConfig {
        database_url: Some(db),
        auth_local_signup_enabled: true,
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        ..ServerConfig::default()
    };
    let (app, auth) = build(config.clone()).await;
    let boundary = scope(&pool).await;
    let read = grant(boundary, "read");
    let mut write = grant(boundary, "write");
    write["surface"] = json!("all");
    let (owner, owner_info) = login(&app, "owner@example.test", PASSWORD).await;
    let actor = HumanCaller {
        account_id: serde_json::from_value(owner_info["account_id"].clone()).unwrap(),
    };
    let (member, info) = session(
        call(
            &app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("member@example.test"),
            None,
        )
        .await,
    )
    .await;
    let member_id: Uuid = serde_json::from_value(info["account_id"].clone()).unwrap();
    let mut bad_proof = member.clone();
    bad_proof.csrf = owner.csrf.clone();
    assert_eq!(
        post(&app, "/pats", read.clone(), &bad_proof, S::FORBIDDEN).await["code"],
        "invalid_browser_proof"
    );
    expect(
        request(
            &app,
            Method::POST,
            &format!("{BROWSER}/pats"),
            read.clone(),
            Some(&member),
            "http://other.example.test",
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let pat = post(&app, "/pats", read.clone(), &member, S::CREATED).await;
    let token = pat["token"].as_str().unwrap();
    // These reads must not wait on the account or Workspace writer.
    let mut held = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM accounts WHERE id=$1 FOR UPDATE")
        .bind(member_id)
        .execute(&mut *held)
        .await
        .unwrap();
    sqlx::query("SELECT id FROM workspaces WHERE organization_id=$1 AND id=$2 FOR UPDATE")
        .bind(boundary.organization_id)
        .bind(boundary.workspace_id)
        .execute(&mut *held)
        .await
        .unwrap();
    for action in [WorkspaceAction::Read, WorkspaceAction::Discover] {
        assert!(
            tokio::time::timeout(
                std::time::Duration::from_secs(3),
                admits(&auth, token, BearerSurface::Mcp, boundary, action)
            )
            .await
            .unwrap()
        );
    }
    held.rollback().await.unwrap();

    assert_eq!(pat["pat"]["surface"], "mcp_only");
    assert!(token.starts_with("owls_mcp_"));
    assert!(
        admits(
            &auth,
            token,
            BearerSurface::Mcp,
            boundary,
            WorkspaceAction::Read
        )
        .await
    );
    assert!(
        !admits(
            &auth,
            token,
            BearerSurface::Machine,
            boundary,
            WorkspaceAction::Read
        )
        .await
    );
    assert!(matches!(
        pat_admission(
            &auth,
            token,
            BearerSurface::Mcp,
            boundary,
            WorkspaceAction::Write
        )
        .await,
        Err(AuthError::Authority(AuthorityError::Denied))
    ));
    assert!(
        !admits(
            &auth,
            token,
            BearerSurface::Mcp,
            boundary,
            WorkspaceAction::ManagePolicy
        )
        .await
    );
    let mut tx = auth.begin().await.unwrap();
    let other = auth
        .authority()
        .create_workspace(
            &mut tx,
            HumanCaller { ..actor },
            boundary.organization_id,
            "Other",
            DefaultAccess::Write,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(
        pat_admission(
            &auth,
            token,
            BearerSurface::Mcp,
            other,
            WorkspaceAction::Read
        )
        .await,
        Err(AuthError::Authority(AuthorityError::Denied))
    ));

    let timed_pat = post(&app, "/pats", read.clone(), &member, S::CREATED).await;
    let timed_pat_id: Uuid = serde_json::from_value(timed_pat["pat"]["id"].clone()).unwrap();
    sqlx::query("UPDATE personal_access_tokens SET expires_at=clock_timestamp() WHERE id=$1")
        .bind(timed_pat_id)
        .execute(&pool)
        .await
        .unwrap();
    let stale_bearer = timed_pat["token"].as_str().unwrap();
    let missing = WorkspaceScope {
        workspace_id: Uuid::new_v4(),
        ..boundary
    };
    for scope in [boundary, missing] {
        assert!(matches!(
            pat_admission(
                &auth,
                stale_bearer,
                BearerSurface::Mcp,
                scope,
                WorkspaceAction::Write
            )
            .await,
            Err(AuthError::Unauthorized)
        ));
    }

    let issued = post(
        &app,
        "/pat-exchange-codes",
        write.clone(),
        &member,
        S::CREATED,
    )
    .await;
    let code = &issued["code"];
    let setup_id: Uuid = serde_json::from_value(issued["exchange"]["setup_id"].clone()).unwrap();
    expect(
        call(
            &app,
            Method::POST,
            EXCHANGE,
            json!({"code":code,"surface":"all"}),
            None,
        )
        .await,
        S::UNPROCESSABLE_ENTITY,
    )
    .await;
    let body = json!({"code":code});
    let (a, b) = tokio::join!(
        call(&app, Method::POST, EXCHANGE, body.clone(), None),
        call(&app, Method::POST, EXCHANGE, body.clone(), None)
    );
    let (winner, loser) = if a.status() == S::OK { (a, b) } else { (b, a) };
    assert_eq!(winner.headers()[header::CACHE_CONTROL], "no-store");
    let minted = expect(winner, S::OK).await;
    assert_eq!(minted["pat"]["setup_id"], setup_id.to_string());
    let rejected = expect(loser, S::UNAUTHORIZED).await;
    assert!(rejected.get("token").is_none());
    expect(
        call(&app, Method::POST, EXCHANGE, body, None).await,
        S::UNAUTHORIZED,
    )
    .await;
    let all = minted["token"].as_str().unwrap();
    assert!(all.starts_with("owls_pat_"));
    for surface in [BearerSurface::Machine, BearerSurface::Mcp] {
        assert!(admits(&auth, all, surface, boundary, WorkspaceAction::Write).await);
    }
    // The exchange code was consumed but its original expiry is still in the future.
    let jobs = owlspace_server::ServerBuilder::single_organization(config)
        .build_server()
        .await
        .unwrap()
        .jobs
        .unwrap();
    assert_eq!(jobs.run_maintenance(None).await.unwrap().processed, 1);
    assert!(
        !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT FROM pat_exchange_codes WHERE id = $1)"
        )
        .bind(setup_id)
        .fetch_one(&pool)
        .await
        .unwrap()
    );
    assert!(
        admits(
            &auth,
            all,
            BearerSurface::Machine,
            boundary,
            WorkspaceAction::Write
        )
        .await
    );
    let mut tx = auth.begin().await.unwrap();
    auth.authority()
        .set_organization_member(&mut tx, actor, boundary.organization_id, member_id, None)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(
        pat_admission(
            &auth,
            all,
            BearerSurface::Machine,
            boundary,
            WorkspaceAction::Read
        )
        .await,
        Err(AuthError::Authority(AuthorityError::Denied))
    ));
    let listing = format!(
        "{BROWSER}/organizations/{}/pat-credentials",
        boundary.organization_id
    );
    let listed = expect(
        call(&app, Method::GET, &listing, Value::Null, Some(&member)).await,
        S::OK,
    )
    .await;
    let recovered = listed["pats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["setup_id"] == setup_id.to_string())
        .unwrap();
    let revoke = format!(
        "{BROWSER}/organizations/{}/pats/{}",
        boundary.organization_id,
        recovered["id"].as_str().unwrap()
    );
    expect(
        call(&app, Method::DELETE, &revoke, Value::Null, Some(&member)).await,
        S::NO_CONTENT,
    )
    .await;
    let mut tx = auth.begin().await.unwrap();
    auth.authority()
        .set_organization_member(
            &mut tx,
            actor,
            boundary.organization_id,
            member_id,
            Some(OrgRole::Member),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(
        pat_admission(
            &auth,
            all,
            BearerSurface::Machine,
            boundary,
            WorkspaceAction::Read
        )
        .await,
        Err(AuthError::Unauthorized)
    ));
    for scope in [boundary, missing] {
        assert!(matches!(
            pat_admission(
                &auth,
                all,
                BearerSurface::Machine,
                scope,
                WorkspaceAction::Write
            )
            .await,
            Err(AuthError::Unauthorized)
        ));
    }

    let pending = post(
        &app,
        "/pat-exchange-codes",
        write.clone(),
        &member,
        S::CREATED,
    )
    .await;
    let cancelled = post(
        &app,
        "/pat-exchange-codes",
        read.clone(),
        &member,
        S::CREATED,
    )
    .await;
    let cancel = format!(
        "{BROWSER}/organizations/{}/pat-exchange-codes/{}",
        boundary.organization_id,
        cancelled["exchange"]["setup_id"].as_str().unwrap()
    );
    expect(
        call(&app, Method::DELETE, &cancel, Value::Null, Some(&member)).await,
        S::NO_CONTENT,
    )
    .await;
    expect(
        call(
            &app,
            Method::POST,
            EXCHANGE,
            json!({"code":cancelled["code"]}),
            None,
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let expired = post(
        &app,
        "/pat-exchange-codes",
        read.clone(),
        &member,
        S::CREATED,
    )
    .await;
    let expired_id: Uuid = serde_json::from_value(expired["exchange"]["setup_id"].clone()).unwrap();
    sqlx::query("UPDATE pat_exchange_codes SET expires_at=clock_timestamp() WHERE id=$1")
        .bind(expired_id)
        .execute(&pool)
        .await
        .unwrap();
    expect(
        call(
            &app,
            Method::POST,
            EXCHANGE,
            json!({"code":expired["code"]}),
            None,
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT FROM pat_exchange_codes WHERE id = $1)"
        )
        .bind(expired_id)
        .fetch_one(&pool)
        .await
        .unwrap()
    );
    crate::scheduler::next_maintenance_window(&pool).await;
    assert_eq!(jobs.run_maintenance(None).await.unwrap().processed, 1);

    sqlx::query("UPDATE organization_members SET role='viewer' WHERE account_id=$1")
        .bind(member_id)
        .execute(&pool)
        .await
        .unwrap();
    expect(
        call(
            &app,
            Method::POST,
            EXCHANGE,
            json!({"code":pending["code"]}),
            None,
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    post(&app, "/pats", write, &member, S::FORBIDDEN).await;
    assert!(
        admits(
            &auth,
            token,
            BearerSurface::Mcp,
            boundary,
            WorkspaceAction::Read
        )
        .await
    );
    post(
        &app,
        &format!("/accounts/{member_id}/disable"),
        Value::Null,
        &owner,
        S::NO_CONTENT,
    )
    .await;
    let live: (String, i64, i64, i64) = sqlx::query_as("SELECT status, (SELECT count(*) FROM bff_sessions WHERE account_id=$1 AND revoked_at IS NULL), (SELECT count(*) FROM personal_access_tokens WHERE account_id=$1 AND revoked_at IS NULL), (SELECT count(*) FROM pat_exchange_codes WHERE account_id=$1 AND revoked_at IS NULL AND consumed_at IS NULL) FROM accounts WHERE id=$1").bind(member_id).fetch_one(&pool).await.unwrap();
    assert_eq!(live, ("disabled".into(), 0, 0, 0));
    expect(
        call(
            &app,
            Method::POST,
            EXCHANGE,
            json!({"code":pending["code"]}),
            None,
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    assert!(
        !admits(
            &auth,
            token,
            BearerSurface::Mcp,
            boundary,
            WorkspaceAction::Read
        )
        .await
    );
}

#[tokio::test]
async fn anonymous_writes_require_exact_origin_and_limit_only_the_trusted_peer() {
    use axum::{body::Body, extract::ConnectInfo, http::Request};
    use std::net::SocketAddr;
    use tower::ServiceExt;

    let Some((_db, url, _pool)) = common::postgres_migrated().await else {
        return;
    };
    let db = secret(url);
    let (app, _) = build(ServerConfig {
        database_url: Some(db),
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        ..ServerConfig::default()
    })
    .await;
    let uri = format!("{BROWSER}/auth/login");
    for origins in [
        vec![],
        vec!["null"],
        vec!["https://evil.example"],
        vec![browser::ORIGIN, browser::ORIGIN],
    ] {
        let mut builder = Request::post(&uri);
        for origin in origins {
            builder = builder.header(header::ORIGIN, origin);
        }
        let response = app
            .clone()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(
            expect(response, S::FORBIDDEN).await["code"],
            "invalid_browser_proof"
        );
    }
    let login_from = |peer: &str, forwarded: usize, email: &str| {
        app.clone().oneshot(
            Request::post(&uri)
                .header(header::ORIGIN, browser::ORIGIN)
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", format!("203.0.113.{forwarded}"))
                .extension(ConnectInfo(peer.parse::<SocketAddr>().unwrap()))
                .body(Body::from(
                    json!({"email":email,"password":PASSWORD}).to_string(),
                ))
                .unwrap(),
        )
    };
    for attempt in 0..10 {
        let email = format!("absent{attempt}@example.test");
        let response = login_from("192.0.2.10:1234", attempt, &email)
            .await
            .unwrap();
        expect(response, S::UNAUTHORIZED).await;
    }
    let same_peer = login_from("192.0.2.10:7789", 10, "owner@example.test")
        .await
        .unwrap();
    expect(same_peer, S::TOO_MANY_REQUESTS).await;
    let other_peer = login_from("192.0.2.11:1234", 10, "owner@example.test")
        .await
        .unwrap();
    session(other_peer).await;
}

#[tokio::test]
async fn expired_credentials_invite_and_idempotency_are_rejected_before_pruning() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let db = secret(url);
    let (app, auth) = build(ServerConfig {
        database_url: Some(db),
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        ..ServerConfig::default()
    })
    .await;
    let (owner, info) = login(&app, "owner@example.test", PASSWORD).await;
    let account_id = serde_json::from_value(info["account_id"].clone()).unwrap();
    let actor = HumanCaller { account_id };
    assert_expired_reset_denied(&app, &pool, &owner, account_id).await;

    let mut tx = auth.begin().await.unwrap();
    let boundary = scope(&pool).await;
    let request = || InviteMint {
        scope: InviteScope::Workspace(boundary),
        role: WorkspaceRole::Viewer,
        idempotency_key: "expiry-check",
        bounds: InviteBounds {
            max_uses: None,
            expires_at: None,
        },
    };
    let invite = auth
        .authority()
        .mint_invite(&mut tx, actor, request())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(sqlx::query("UPDATE invites SET expires_at = clock_timestamp() WHERE organization_id = $1 AND id = $2")
        .bind(boundary.organization_id).bind(invite.id).execute(&pool).await.unwrap().rows_affected(), 1);
    anonymous_post(
        &app,
        "/auth/invite-registration",
        json!({"token": invite.token.unwrap(),
        "registration": registration("viewer@example.test")}),
        S::BAD_REQUEST,
    )
    .await;

    assert_eq!(sqlx::query("UPDATE idempotency_records SET expires_at = clock_timestamp() WHERE key = 'expiry-check'")
        .execute(&pool).await.unwrap().rows_affected(), 1);
    let mut tx = auth.begin().await.unwrap();
    let reminted = auth
        .authority()
        .mint_invite(&mut tx, actor, request())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_ne!(reminted.id, invite.id);
    assert!(reminted.token.is_some());

    assert_eq!(
        sqlx::query("UPDATE bff_sessions SET expires_at = clock_timestamp() WHERE account_id = $1")
            .bind(account_id)
            .execute(&pool)
            .await
            .unwrap()
            .rows_affected(),
        1
    );
    expect(
        call(
            &app,
            Method::GET,
            &format!("{BROWSER}/auth/session"),
            Value::Null,
            Some(&owner),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let expired_rows: (i64, i64, i64) = sqlx::query_as("SELECT
        (SELECT count(*) FROM bff_sessions WHERE expires_at <= clock_timestamp()),
        (SELECT count(*) FROM password_reset_tokens WHERE expires_at <= clock_timestamp() AND consumed_at IS NULL),
        (SELECT count(*) FROM invites WHERE expires_at <= clock_timestamp())")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(expired_rows, (1, 1, 1));
}

async fn assert_expired_reset_denied(
    app: &Router,
    pool: &PgPool,
    owner: &Browser,
    account_id: Uuid,
) {
    let issued = post(
        app,
        &format!("/accounts/{account_id}/password-reset"),
        Value::Null,
        owner,
        S::CREATED,
    )
    .await;
    let token = issued["reset_path"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap();
    assert_eq!(
        sqlx::query(
            "UPDATE password_reset_tokens SET expires_at = clock_timestamp() WHERE account_id = $1"
        )
        .bind(account_id)
        .execute(pool)
        .await
        .unwrap()
        .rows_affected(),
        1
    );
    anonymous_post(
        app,
        "/auth/reset-password",
        json!({"token": token, "new_password": PASSWORD}),
        S::UNAUTHORIZED,
    )
    .await;
}
