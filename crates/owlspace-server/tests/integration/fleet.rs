mod auto_connect;
mod avatars;
mod connect_codes;
mod folders;
pub(super) mod gateway;
mod retirement;
mod runtime_accounts;

use crate::common::{self, auth as browser};
use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode as S, header},
    response::Response,
};
use browser::{BROWSER, Browser, PASSWORD, call, expect, login, registration, secret, session};
use owlspace_server::{
    NEXT_WAKE_AT_HEADER, ServerConfig, ServerMode,
    auth::{AuthError, AuthService, ManagedAgentRegistration},
    authority::{
        Authority, AuthorityError, DefaultAccess, DispatchAction, GroupChange, HumanCaller,
        OrgRole, WorkspaceAction, WorkspaceRole, WorkspaceScope,
    },
};
use owlspace_types::{
    TenancyMode,
    fleet::{AgentPermission, AgentRegistrationRequest, DeliveryPurpose},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tower::ServiceExt;
use uuid::Uuid;

const M: &str = "/api/machine";
const MAINTENANCE_KEY: &str = "fleet-test-maintenance";

struct Fixture {
    app: Router,
    auth: AuthService,
    scope: WorkspaceScope,
    owner: Browser,
    caller: HumanCaller,
}

async fn fixture(url: String, pool: &PgPool) -> Fixture {
    fleet_fixture(url, pool, common::refused_http_url()).await
}

async fn fleet_fixture(url: String, pool: &PgPool, gateway_url: String) -> Fixture {
    fleet_fixture_with_jobs(url, pool, gateway_url).await.0
}

async fn fleet_fixture_with_jobs(
    url: String,
    pool: &PgPool,
    gateway_url: String,
) -> (Fixture, owlspace_server::jobs::JobRunner) {
    fixture_with_jobs(
        owlspace_server::ServerBuilder::single_organization(ServerConfig {
            mode: ServerMode::Core,
            gateway_url: Some(gateway_url),
            database_url: Some(secret(url)),
            auth_local_signup_enabled: true,
            bootstrap_admin_email: Some("owner@example.test".into()),
            bootstrap_admin_password: Some(secret(PASSWORD)),
            internal_shared_secret: Some(secret(MAINTENANCE_KEY)),
            ..ServerConfig::default()
        }),
        pool,
    )
    .await
}

async fn fixture_from_builder(builder: owlspace_server::ServerBuilder, pool: &PgPool) -> Fixture {
    fixture_with_jobs(builder, pool).await.0
}

async fn fixture_with_jobs(
    builder: owlspace_server::ServerBuilder,
    pool: &PgPool,
) -> (Fixture, owlspace_server::jobs::JobRunner) {
    let slot = std::sync::Arc::new(std::sync::OnceLock::new());
    let target = slot.clone();
    let built = builder
        .with_extension_routes(move |extension| {
            let auth = extension.auth;
            assert!(target.set(auth).is_ok());
            Router::new()
        })
        .build_server()
        .await
        .unwrap();
    let app = built.router;
    let auth = slot.get().unwrap().clone();
    let (organization_id, workspace_id) =
        sqlx::query_as("SELECT id, default_workspace_id FROM organizations WHERE kind = 'fixed'")
            .fetch_one(pool)
            .await
            .unwrap();
    let (owner, user) = login(&app, "owner@example.test", PASSWORD).await;
    let caller = HumanCaller {
        account_id: id(&user, "account_id"),
    };
    (
        Fixture {
            app,
            auth,
            scope: WorkspaceScope {
                organization_id,
                workspace_id,
            },
            owner,
            caller,
        },
        built.jobs.unwrap(),
    )
}

fn id(data: &Value, key: &str) -> Uuid {
    serde_json::from_value(data[key].clone()).unwrap()
}
fn text<'a>(data: &'a Value, key: &str) -> &'a str {
    data[key].as_str().unwrap()
}
fn ws(scope: WorkspaceScope) -> String {
    format!(
        "{BROWSER}/organizations/{}/workspaces/{}",
        scope.organization_id, scope.workspace_id
    )
}
fn binding(scope: WorkspaceScope, machine: Uuid) -> String {
    format!("{}/machines/{machine}", ws(scope))
}
fn enroll_path(scope: WorkspaceScope) -> String {
    format!(
        "{BROWSER}/organizations/{}/machine-enrollments",
        scope.organization_id
    )
}
fn data_path(scope: WorkspaceScope) -> String {
    format!(
        "{M}/organizations/{}/workspaces/{}/instructions",
        scope.organization_id, scope.workspace_id
    )
}

async fn transport(
    app: &Router,
    method: Method,
    path: &str,
    data: Value,
    bearer: Option<&str>,
) -> Response {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(bearer) = bearer {
        request = request.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
    }
    let body = if data.is_null() {
        Body::empty()
    } else {
        request = request.header(header::CONTENT_TYPE, "application/json");
        Body::from(data.to_string())
    };
    app.clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap()
}

async fn carrier_event(app: &Router, carrier: &Value, event: Value) -> Response {
    transport(
        app,
        Method::POST,
        "/internal/ws/event",
        json!({"carrier": carrier, "event": event}),
        Some(MAINTENANCE_KEY),
    )
    .await
}

async fn reserve_machine(app: &Router, workspace_id: Uuid, token: &str) -> Value {
    expect(transport(app, Method::POST, "/internal/ws/auth", json!({
        "kind": "machine", "workspace_id":workspace_id,"generation":Uuid::new_v4(),"token":token
    }), Some(MAINTENANCE_KEY)).await, S::OK).await
}

async fn open_machine(app: &Router, workspace_id: Uuid, token: &str) -> Value {
    let carrier = reserve_machine(app, workspace_id, token).await;
    expect(
        carrier_event(app, &carrier, json!({"type":"ws_open"})).await,
        S::NO_CONTENT,
    )
    .await;
    carrier
}

async fn acknowledge(app: &Router, carrier: &Value, version: Value) -> Response {
    carrier_event(
        app,
        carrier,
        json!({"type":"machine_frame","frame":{"type":"binding_ack","binding_version":version}}),
    )
    .await
}

async fn issue(f: &Fixture, kind: &str, workspaces: &[Uuid], recovery: Option<Uuid>) -> Value {
    let response = call(
        &f.app,
        Method::POST,
        &enroll_path(f.scope),
        json!({"kind": kind,
        "workspace_ids": workspaces, "recovery_machine_id": recovery}),
        Some(&f.owner),
    )
    .await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    expect(response, S::CREATED).await
}

fn redemption(scope: WorkspaceScope, code: &str, machine: Uuid, installation: Uuid) -> Value {
    json!({"code": code, "organization_id": scope.organization_id, "machine_id": machine,
        "installation_id": installation, "name": "test machine"})
}

async fn redeem(app: &Router, input: Value) -> Response {
    transport(
        app,
        Method::POST,
        &format!("{M}/enrollments/redeem"),
        input,
        None,
    )
    .await
}

async fn machine(f: &Fixture, kind: &str, workspaces: &[Uuid]) -> (Uuid, String) {
    let approval = issue(f, kind, workspaces, None).await;
    let machine = Uuid::new_v4();
    let body = expect(
        redeem(
            &f.app,
            redemption(f.scope, text(&approval, "code"), machine, Uuid::new_v4()),
        )
        .await,
        S::CREATED,
    )
    .await;
    (machine, text(&body, "credential").to_owned())
}

async fn snapshot(f: &Fixture, token: &str) -> Value {
    let (url, _server) = crate::cli_e2e::serve(f.app.clone()).await;
    let machine = owlspace_client::OwlSpaceClient::new(&url)
        .unwrap()
        .machine(owlspace_client::MachineCredential::new(token).unwrap());
    serde_json::to_value(machine.get_bindings().await.unwrap()).unwrap()
}

async fn additional_workspace(f: &Fixture, name: &str, access: DefaultAccess) -> WorkspaceScope {
    let mut tx = f.auth.begin().await.unwrap();
    let scope = f
        .auth
        .authority()
        .create_workspace(&mut tx, f.caller, f.scope.organization_id, name, access)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    scope
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn enrollment_is_single_use_and_recoverable_by_machine_id() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let now: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&pool)
        .await
        .unwrap();
    expect(
        call(
            &f.app,
            Method::POST,
            &enroll_path(f.scope),
            json!({"kind":"local_daemon","workspace_ids":vec![f.scope.workspace_id; 1025]}),
            Some(&f.owner),
        )
        .await,
        S::BAD_REQUEST,
    )
    .await;
    let issued = issue(&f, "local_daemon", &[f.scope.workspace_id; 1024], None).await;
    let expires = OffsetDateTime::parse(text(&issued, "expires_at"), &Rfc3339).unwrap();
    assert!((600..=605).contains(&(expires - now).whole_seconds()));
    let code = text(&issued, "code");
    let inspect_path = format!("{M}/enrollments/inspect");
    let inspect = || {
        transport(
            &f.app,
            Method::POST,
            &inspect_path,
            json!({"code": code}),
            None,
        )
    };
    let approval = expect(inspect().await, S::OK).await;
    assert_eq!(approval["workspace_ids"], json!([f.scope.workspace_id]));
    let machine = Uuid::new_v4();
    let installation = Uuid::new_v4();
    let input = redemption(f.scope, code, machine, installation);
    let mut wrong_org = input.clone();
    wrong_org["organization_id"] = json!(Uuid::new_v4());
    expect(redeem(&f.app, wrong_org).await, S::FORBIDDEN).await;
    let (left, right) = tokio::join!(redeem(&f.app, input.clone()), redeem(&f.app, input));
    let (issued, replay) = if left.status() == S::CREATED {
        (left, right)
    } else {
        (right, left)
    };
    assert_eq!(issued.headers()[header::CACHE_CONTROL], "no-store");
    assert!(issued.headers().contains_key(NEXT_WAKE_AT_HEADER));
    let body = expect(issued, S::CREATED).await;
    assert_eq!(id(&body, "machine_id"), machine);
    let token = text(&body, "credential");
    expect(replay, S::UNAUTHORIZED).await;
    expect(inspect().await, S::UNAUTHORIZED).await;
    let another = issue(&f, "local_daemon", &[], None).await;
    expect(
        redeem(
            &f.app,
            redemption(
                f.scope,
                text(&another, "code"),
                Uuid::new_v4(),
                installation,
            ),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    assert_eq!(snapshot(&f, token).await["binding_version"], 1);
    let machine_path = format!(
        "{BROWSER}/organizations/{}/machines/{machine}",
        f.scope.organization_id
    );
    let registered = expect(
        call(
            &f.app,
            Method::GET,
            &machine_path,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(registered["credential_active"], true);
    assert!(registered.get("credential").is_none());
    expect(
        call(
            &f.app,
            Method::DELETE,
            &format!("{machine_path}/credential"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    expect(
        transport(
            &f.app,
            Method::GET,
            &format!("{M}/bindings"),
            Value::Null,
            Some(token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let recovery = issue(&f, "local_daemon", &[], Some(machine)).await;
    let code = text(&recovery, "code");
    expect(
        redeem(
            &f.app,
            redemption(f.scope, code, Uuid::new_v4(), installation),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    expect(
        redeem(&f.app, redemption(f.scope, code, machine, Uuid::new_v4())).await,
        S::CONFLICT,
    )
    .await;
    let replacement = expect(
        redeem(&f.app, redemption(f.scope, code, machine, installation)).await,
        S::CREATED,
    )
    .await;
    let replacement = text(&replacement, "credential");
    assert_ne!(replacement, token);
    assert_eq!(
        snapshot(&f, replacement).await["bindings"][0]["workspace_id"],
        json!(f.scope.workspace_id)
    );
    expect(
        transport(
            &f.app,
            Method::GET,
            &format!("{M}/bindings"),
            Value::Null,
            Some(token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let stale_approval = issue(&f, "local_daemon", &[f.scope.workspace_id], None).await;
    // The ID is the public lookup portion of the code, not its verifier.
    let expired_code = text(&stale_approval, "code");
    let expired_id = Uuid::parse_str(
        expired_code
            .strip_prefix("owls_enroll_")
            .unwrap()
            .split_once('.')
            .unwrap()
            .0,
    )
    .unwrap();
    sqlx::query(
        "UPDATE enrollments SET expires_at = clock_timestamp() - interval '1 second' WHERE id = $1",
    )
    .bind(expired_id)
    .execute(&pool)
    .await
    .unwrap();
    expect(
        redeem(
            &f.app,
            redemption(f.scope, expired_code, Uuid::new_v4(), Uuid::new_v4()),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let report = expect(
        transport(
            &f.app,
            Method::POST,
            "/internal/jobs/maintenance",
            Value::Null,
            Some(MAINTENANCE_KEY),
        )
        .await,
        S::OK,
    )
    .await;
    // Maintenance prunes the enrollment; the ordinary tick parks the binding retry.
    assert_eq!(report["processed"], 1);
    let report = expect(
        transport(
            &f.app,
            Method::POST,
            "/internal/jobs/tick",
            Value::Null,
            Some(MAINTENANCE_KEY),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(report["processed"], 1);
    let rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM enrollment_workspaces WHERE enrollment_id = $1")
            .bind(expired_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(rows, 0);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn agents_are_scoped_and_old_credentials_stay_revoked() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let other = additional_workspace(&f, "other", DefaultAccess::None).await;
    let (machine, machine_token) = machine(
        &f,
        "local_daemon",
        &[f.scope.workspace_id, other.workspace_id],
    )
    .await;
    let (other_machine, _) = self::machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let (fresh_session, _) = login(&f.app, "owner@example.test", PASSWORD).await;
    let path = binding(f.scope, machine);
    let input = json!({"agent_id":Uuid::new_v4(), "name":"local", "permissions":["read","write","dispatch"]});
    let uri = format!("{path}/agents");
    let result = call(
        &f.app,
        Method::POST,
        &uri,
        input.clone(),
        Some(&fresh_session),
    )
    .await;
    expect(
        call(&f.app, Method::POST, &uri, input, Some(&f.owner)).await,
        S::CONFLICT,
    )
    .await;
    assert_eq!(result.headers()[header::CACHE_CONTROL], "no-store");
    let agent = expect(result, S::CREATED).await;
    let agent_id = id(&agent, "agent_id");
    let agent_token = text(&agent, "credential");
    let other_path = binding(other, machine);
    let selection = json!({"default_agent_id": agent_id});
    expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{}/default-agent", binding(f.scope, other_machine)),
            selection.clone(),
            Some(&f.owner),
        )
        .await,
        S::NOT_FOUND,
    )
    .await;
    let mut tx = pool.begin().await.unwrap();
    let bad_default = sqlx::query("UPDATE workspace_machines SET default_agent_id = $4 WHERE (organization_id, workspace_id, machine_id) = ($1,$2,$3)")
        .bind(other.organization_id).bind(other.workspace_id).bind(machine).bind(agent_id).execute(&mut *tx).await.unwrap_err();
    assert_eq!(
        bad_default.as_database_error().unwrap().constraint(),
        Some("workspace_machines_default_agent_fk")
    );
    tx.rollback().await.unwrap();
    expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{other_path}/default-agent"),
            selection.clone(),
            Some(&f.owner),
        )
        .await,
        S::NOT_FOUND,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{path}/default-agent"),
            selection,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let fleet = expect(
        call(&f.app, Method::GET, &path, Value::Null, Some(&f.owner)).await,
        S::OK,
    )
    .await;
    assert_eq!(
        fleet["agents"][0]["delivery_purposes"],
        json!(["attention", "automation", "work"])
    );
    assert_eq!(fleet["agents"][0]["presence"], "offline");
    assert_eq!(fleet["agents"][0]["credential_active"], true);
    assert_eq!(fleet["agents"][0]["owner_can_write"], true);
    assert!(fleet["agents"][0].get("credential").is_none());
    let carried = data_path(f.scope);
    expect(
        transport(
            &f.app,
            Method::GET,
            &carried,
            Value::Null,
            Some(machine_token.as_str()),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    expect(
        transport(
            &f.app,
            Method::GET,
            &format!("{}/instructions", ws(f.scope)),
            Value::Null,
            Some(&machine_token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    expect(
        transport(
            &f.app,
            Method::GET,
            &format!("{M}/bindings"),
            Value::Null,
            Some(agent_token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    expect(
        transport(
            &f.app,
            Method::GET,
            &data_path(other),
            Value::Null,
            Some(agent_token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    expect(
        transport(
            &f.app,
            Method::GET,
            &carried,
            Value::Null,
            Some(agent_token),
        )
        .await,
        S::OK,
    )
    .await;
    let removable = expect(
        call(
            &f.app,
            Method::POST,
            &uri,
            json!({"agent_id":Uuid::new_v4(),"name":"removable","permissions":["read"]}),
            Some(&f.owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    let removable_token = text(&removable, "credential");
    expect(
        transport(
            &f.app,
            Method::GET,
            &carried,
            Value::Null,
            Some(removable_token),
        )
        .await,
        S::OK,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::DELETE,
            &format!("{uri}/{}", id(&removable, "agent_id")),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    expect(
        transport(
            &f.app,
            Method::GET,
            &carried,
            Value::Null,
            Some(removable_token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let secret_uri = format!("{path}/agents/{agent_id}/credential");
    expect(
        call(
            &f.app,
            Method::POST,
            &secret_uri,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::DELETE,
            &secret_uri,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    expect(
        transport(
            &f.app,
            Method::GET,
            &carried,
            Value::Null,
            Some(agent_token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let replacement = expect(
        call(
            &f.app,
            Method::POST,
            &secret_uri,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    let replacement = text(&replacement, "credential");
    expect(
        transport(
            &f.app,
            Method::GET,
            &carried,
            Value::Null,
            Some(replacement),
        )
        .await,
        S::OK,
    )
    .await;
    expect(
        call(&f.app, Method::DELETE, &path, Value::Null, Some(&f.owner)).await,
        S::NO_CONTENT,
    )
    .await;
    expect(
        transport(
            &f.app,
            Method::GET,
            &carried,
            Value::Null,
            Some(replacement),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let snapshot_after = snapshot(&f, &machine_token).await;
    assert_eq!(snapshot_after["bindings"].as_array().unwrap().len(), 1);
    assert_eq!(
        snapshot_after["bindings"][0]["workspace_id"],
        json!(other.workspace_id)
    );
    expect(
        call(&f.app, Method::PUT, &path, Value::Null, Some(&f.owner)).await,
        S::NO_CONTENT,
    )
    .await;
    expect(
        transport(
            &f.app,
            Method::GET,
            &carried,
            Value::Null,
            Some(replacement),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
}

async fn admit_dispatch(
    f: &Fixture,
    scope: WorkspaceScope,
    caller: HumanCaller,
    action: DispatchAction,
) -> Result<Uuid, AuthorityError> {
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .authorizer()
        .dispatch(&mut tx, caller, scope, action)
        .await
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn dispatch_grants_follow_live_policy_and_agent_authority_intersects_owner() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let restricted = additional_workspace(&f, "restricted", DefaultAccess::Read).await;
    let (machine, _) = machine(
        &f,
        "managed_service",
        &[f.scope.workspace_id, restricted.workspace_id],
    )
    .await;
    let mut agents = Vec::new();
    for scope in [f.scope, restricted] {
        let mut tx = f.auth.begin().await.unwrap();
        let request = ManagedAgentRegistration {
            scope,
            machine_id: machine,
            agent: AgentRegistrationRequest {
                agent_id: Uuid::new_v4(),
                name: "managed coordinator".into(),
                permissions: vec![
                    AgentPermission::Read,
                    AgentPermission::AutomationWrite,
                    AgentPermission::Dispatch,
                ],
            },
            delivery_purposes: vec![DeliveryPurpose::Attention, DeliveryPurpose::Automation],
        };
        let (agent, effects) = f
            .auth
            .register_managed_agent(&mut tx, f.caller, &request)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        effects.publish(&f.auth).await;
        agents.push(agent);
        let fleet = expect(
            call(
                &f.app,
                Method::GET,
                &binding(scope, machine),
                Value::Null,
                Some(&f.owner),
            )
            .await,
            S::OK,
        )
        .await;
        assert_eq!(
            fleet["agents"][0]["delivery_purposes"],
            json!(["attention", "automation"])
        );
    }
    let open_action = DispatchAction {
        machine_id: machine,
        agent_id: Some(agents[0].agent_id),
    };
    let restricted_action = DispatchAction {
        machine_id: machine,
        agent_id: Some(agents[1].agent_id),
    };
    assert_eq!(
        admit_dispatch(&f, f.scope, f.caller, open_action)
            .await
            .unwrap(),
        agents[0].agent_id
    );
    assert!(matches!(
        admit_dispatch(&f, restricted, f.caller, restricted_action).await,
        Err(AuthorityError::Denied)
    ));
    let default_group: Uuid = sqlx::query_scalar(
        "SELECT id FROM groups WHERE (organization_id, workspace_id, name) = ($1,$2,'default')",
    )
    .bind(restricted.organization_id)
    .bind(restricted.workspace_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let restricted_grant = format!(
        "{}/groups/{default_group}/machines/{machine}",
        ws(restricted)
    );
    expect(
        call(
            &f.app,
            Method::PUT,
            &restricted_grant,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(
        admit_dispatch(&f, restricted, f.caller, restricted_action)
            .await
            .unwrap(),
        agents[1].agent_id
    );
    let mut tx = f.auth.begin().await.unwrap();
    let token = &agents[1].credential;
    assert!(matches!(
        f.auth
            .authorize_agent(&mut tx, token, restricted, WorkspaceAction::Write)
            .await,
        Err(AuthError::Authority(AuthorityError::Denied))
    ));
    assert!(
        f.auth
            .authorize_agent(&mut tx, token, restricted, WorkspaceAction::AutomationWrite)
            .await
            .is_ok()
    );
    assert_eq!(
        f.auth
            .dispatch_agent(&mut tx, token, restricted, restricted_action)
            .await
            .unwrap(),
        agents[1].agent_id
    );
    tx.rollback().await.unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .change_group(
            &mut tx,
            f.caller,
            restricted,
            GroupChange::Membership {
                group: default_group,
                principal: agents[1].agent_id,
                present: false,
            },
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    assert!(
        f.auth
            .dispatch_agent(&mut tx, token, restricted, restricted_action)
            .await
            .is_err()
    );
    tx.rollback().await.unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .change_group(
            &mut tx,
            f.caller,
            restricted,
            GroupChange::Membership {
                group: default_group,
                principal: agents[1].agent_id,
                present: true,
            },
        )
        .await
        .unwrap();
    f.auth
        .authority()
        .set_default_access(&mut tx, f.caller, f.scope, DefaultAccess::None)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(
        admit_dispatch(&f, f.scope, f.caller, open_action)
            .await
            .is_err()
    );
    assert!(
        admit_dispatch(&f, restricted, f.caller, restricted_action)
            .await
            .is_ok()
    );
    expect(
        call(
            &f.app,
            Method::DELETE,
            &restricted_grant,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert!(
        admit_dispatch(&f, restricted, f.caller, restricted_action)
            .await
            .is_err()
    );

    let (member, info) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("member@example.test"),
            None,
        )
        .await,
    )
    .await;
    let account = id(&info, "account_id");
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_member(
            &mut tx,
            f.caller,
            restricted,
            account,
            Some(WorkspaceRole::Member),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let member_fixture = Fixture {
        app: f.app.clone(),
        auth: f.auth.clone(),
        scope: f.scope,
        owner: member,
        caller: HumanCaller {
            account_id: account,
        },
    };
    let (member_machine, member_machine_token) =
        self::machine(&member_fixture, "local_daemon", &[restricted.workspace_id]).await;
    let member_agent = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{}/agents", binding(restricted, member_machine)),
            json!({"agent_id":Uuid::new_v4(),"name":"member agent", "permissions":["read","write"]}),
            Some(&member_fixture.owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    let member_token = text(&member_agent, "credential");
    // Dispatch uses the same transaction as the operation that commits the target.
    // A different target owner's authority and the Workspace grant must both stay fenced.
    let target_grant = format!(
        "{}/groups/{default_group}/machines/{member_machine}",
        ws(restricted)
    );
    expect(
        call(
            &f.app,
            Method::PUT,
            &target_grant,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let mut admitted = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .authorizer()
        .dispatch(
            &mut admitted,
            f.caller,
            restricted,
            DispatchAction {
                machine_id: member_machine,
                agent_id: Some(id(&member_agent, "agent_id")),
            },
        )
        .await
        .unwrap();
    let owner_locked = sqlx::query("SELECT id FROM accounts WHERE id = $1 FOR UPDATE NOWAIT")
        .bind(account)
        .execute(&pool)
        .await
        .unwrap_err();
    assert_eq!(
        owner_locked.as_database_error().unwrap().code().unwrap(),
        "55P03"
    );
    let workspace_locked = sqlx::query(
        "SELECT id FROM workspaces WHERE (organization_id, id) = ($1,$2) FOR UPDATE NOWAIT",
    )
    .bind(restricted.organization_id)
    .bind(restricted.workspace_id)
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        workspace_locked
            .as_database_error()
            .unwrap()
            .code()
            .unwrap(),
        "55P03"
    );
    admitted.rollback().await.unwrap();
    let agent = id(&member_agent, "agent_id");
    let registration = format!("{}/agents/{agent}", binding(restricted, member_machine));
    let live = browser_fleet_get(&f, &registration, &f.owner, S::OK).await;
    assert_eq!(live["dm_eligible"], true);
    let mut tx = f.auth.begin().await.unwrap();
    assert!(
        f.auth
            .authorize_agent(&mut tx, member_token, restricted, WorkspaceAction::Write)
            .await
            .is_ok()
    );
    tx.rollback().await.unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_member(
            &mut tx,
            f.caller,
            restricted,
            account,
            Some(WorkspaceRole::Viewer),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let demoted = browser_fleet_get(&f, &registration, &f.owner, S::OK).await;
    assert_eq!(demoted["credential_active"], true);
    assert_eq!(demoted["owner_can_write"], false);
    assert_eq!(demoted["dm_eligible"], false);
    expect_agent_dm(&f, restricted, agent, S::FORBIDDEN).await;
    let mut tx = f.auth.begin().await.unwrap();
    assert!(
        f.auth
            .authorize_agent(&mut tx, member_token, restricted, WorkspaceAction::Write)
            .await
            .is_err()
    );
    tx.rollback().await.unwrap();
    expect(
        transport(
            &f.app,
            Method::GET,
            &data_path(restricted),
            Value::Null,
            Some(member_token),
        )
        .await,
        S::OK,
    )
    .await;
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_organization_member(
            &mut tx,
            f.caller,
            f.scope.organization_id,
            account,
            Some(OrgRole::Viewer),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    expect(
        transport(
            &f.app,
            Method::GET,
            &data_path(restricted),
            Value::Null,
            Some(member_token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    expect(
        transport(
            &f.app,
            Method::GET,
            &format!("{M}/bindings"),
            Value::Null,
            Some(&member_machine_token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn binding_changes_coalesce_without_publishing_folder_paths() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (machine, token) = machine(&f, "local_daemon", &[]).await;
    assert_eq!(snapshot(&f, &token).await["binding_version"], 0);
    let path = binding(f.scope, machine);
    let result = call(&f.app, Method::PUT, &path, Value::Null, Some(&f.owner)).await;
    assert!(result.headers().contains_key(NEXT_WAKE_AT_HEADER));
    expect(result, S::NO_CONTENT).await;
    let result = call(&f.app, Method::PUT, &path, Value::Null, Some(&f.owner)).await;
    assert!(!result.headers().contains_key(NEXT_WAKE_AT_HEADER));
    expect(result, S::NO_CONTENT).await;
    let approval = snapshot(&f, &token).await;
    assert_eq!(approval["binding_version"], 1);
    let root = "/local/hello";
    let directories = format!("{M}/folders/v2");
    let too_many = json!({"suggestions":[], "directories": (0..2049).map(|i| json!({"name":"hello", "path":format!("/local/p{i}")})).collect::<Vec<_>>()});
    for invalid in [
        too_many,
        json!({"suggestions":[],"directories":[{"name":"hello","path":""}]}),
        json!({"suggestions":[],"directories":[{"name":"hi","path":root},{"name":"hi","path":root}]}),
    ] {
        expect(
            transport(&f.app, Method::PUT, &directories, invalid, Some(&token)).await,
            S::BAD_REQUEST,
        )
        .await;
    }
    let report = json!({"suggestions":[],"directories":[{"name":"hello","path":root},{"name":"hello","path":"/other/hello"}]});
    expect(
        transport(
            &f.app,
            Method::PUT,
            &directories,
            report.clone(),
            Some(&token),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let view = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{path}/agent-folders"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(view["inventory"]["directories"], report["directories"]);
    let agent = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{path}/agents"),
            json!({"agent_id":Uuid::new_v4(),"name":"local","permissions":[]}),
            Some(&f.owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    let agent = id(&agent, "agent_id");
    expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{path}/default-agent"),
            json!({"default_agent_id":agent}),
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let current = snapshot(&f, &token).await;
    assert_eq!(current["binding_version"], 3);
    assert!(!current.to_string().contains(root));
    let state = || {
        sqlx::query_as::<_, (i64, i64, Option<OffsetDateTime>)>("SELECT binding_version, acked_binding_version, binding_retry_at FROM machines WHERE (organization_id, id) = ($1,$2)")
        .bind(f.scope.organization_id).bind(machine).fetch_one(&pool)
    };
    let carrier = open_machine(&f.app, f.scope.workspace_id, &token).await;
    let original_deadline = state().await.unwrap().2.unwrap();
    for (version, status) in [(1, S::NO_CONTENT), (0, S::NO_CONTENT), (4, S::FORBIDDEN)] {
        expect(acknowledge(&f.app, &carrier, json!(version)).await, status).await;
    }
    assert_eq!(state().await.unwrap(), (3, 1, Some(original_deadline)));
    expect(acknowledge(&f.app, &carrier, json!(3)).await, S::NO_CONTENT).await;
    assert_eq!(state().await.unwrap(), (3, 3, None));

    let mut tx = pool.begin().await.unwrap();
    let team = Authority::new(TenancyMode::MultiOrganization)
        .create_organization(&mut tx, f.caller, "other org")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let other = WorkspaceScope {
        organization_id: team.organization_id,
        workspace_id: team.default_workspace_id,
    };
    expect(
        call(
            &f.app,
            Method::PUT,
            &binding(other, machine),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::POST,
            &enroll_path(f.scope),
            json!({"kind":"local_daemon", "workspace_ids":[other.workspace_id]}),
            Some(&f.owner),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let rejected = sqlx::query("INSERT INTO workspace_machines (organization_id, workspace_id, machine_id) VALUES ($1,$2,$3)")
        .bind(other.organization_id).bind(other.workspace_id).bind(machine).execute(&pool).await.unwrap_err();
    assert_eq!(
        rejected.as_database_error().unwrap().code().unwrap(),
        "23503"
    );
    expect(
        call(
            &f.app,
            Method::DELETE,
            &format!("{path}/agents/{agent}"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let latest = snapshot(&f, &token).await;
    assert_eq!(latest["binding_version"], 4);
    assert_eq!(latest["bindings"][0]["default_agent_id"], Value::Null);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn owner_losing_private_workspace_access_retires_the_binding_and_advances_version() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let workspace = additional_workspace(&f, "private", DefaultAccess::None).await;
    let (member, info) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("edge@example.test"),
            None,
        )
        .await,
    )
    .await;
    let account = id(&info, "account_id");
    let membership = |role| {
        let f = &f;
        async move {
            let mut tx = f.auth.begin().await.unwrap();
            f.auth
                .authority()
                .set_workspace_member(&mut tx, f.caller, workspace, account, role)
                .await
                .unwrap();
            tx.commit().await.unwrap();
        }
    };
    membership(Some(WorkspaceRole::Member)).await;
    let m = Fixture {
        app: f.app.clone(),
        auth: f.auth.clone(),
        scope: f.scope,
        owner: member,
        caller: HumanCaller {
            account_id: account,
        },
    };
    let (machine_id, token) = machine(
        &m,
        "local_daemon",
        &[f.scope.workspace_id, workspace.workspace_id],
    )
    .await;
    let path = binding(workspace, machine_id);
    let agent = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{path}/agents"),
            json!({"agent_id":Uuid::new_v4(),"name":"private agent","permissions":["read"]}),
            Some(&m.owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    let agent_token = text(&agent, "credential");
    let agent_path = format!("{path}/agents/{}", id(&agent, "agent_id"));
    let view = snapshot(&f, &token).await;
    assert_eq!(view["binding_version"], 2);
    assert_eq!(view["bindings"].as_array().unwrap().len(), 2);
    let carrier = open_machine(&f.app, f.scope.workspace_id, &token).await;
    expect(acknowledge(&f.app, &carrier, json!(2)).await, S::NO_CONTENT).await;
    membership(Some(WorkspaceRole::Viewer)).await;
    for endpoint in [&path, &agent_path, &format!("{agent_path}/credential")] {
        expect(
            call(
                &f.app,
                Method::DELETE,
                endpoint,
                Value::Null,
                Some(&m.owner),
            )
            .await,
            S::FORBIDDEN,
        )
        .await;
    }
    expect(
        transport(
            &f.app,
            Method::GET,
            &data_path(workspace),
            Value::Null,
            Some(agent_token),
        )
        .await,
        S::OK,
    )
    .await;
    membership(None).await;
    let view = snapshot(&f, &token).await;
    assert_eq!(view["binding_version"], 3);
    assert_eq!(view["bindings"].as_array().unwrap().len(), 1);
    assert_eq!(
        view["bindings"][0]["workspace_id"],
        json!(f.scope.workspace_id)
    );
    expect(
        transport(
            &f.app,
            Method::GET,
            &data_path(workspace),
            Value::Null,
            Some(agent_token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    membership(Some(WorkspaceRole::Member)).await;
    // Granting membership doesn't silently reattach a formerly authorized Machine.
    expect(
        call(&f.app, Method::PUT, &path, Value::Null, Some(&f.owner)).await,
        S::FORBIDDEN,
    )
    .await;
    expect(
        call(&f.app, Method::PUT, &path, Value::Null, Some(&m.owner)).await,
        S::NO_CONTENT,
    )
    .await;
    expect(
        transport(
            &f.app,
            Method::GET,
            &data_path(workspace),
            Value::Null,
            Some(agent_token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_workspace_lifecycle(
            &mut tx,
            f.caller,
            workspace,
            owlspace_server::authority::WorkspaceLifecycle::Delete,
        )
        .await
        .unwrap()
        .commit(tx, f.auth.authority())
        .await
        .unwrap();
    let view = snapshot(&f, &token).await;
    assert_eq!(view["binding_version"], 5);
    assert_eq!(view["bindings"].as_array().unwrap().len(), 1);
    // The same owner has only baseline access to the other Workspace. Making it
    // private retires that attachment in the policy mutation itself.
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_default_access(&mut tx, f.caller, f.scope, DefaultAccess::None)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let view = snapshot(&f, &token).await;
    assert_eq!(view["binding_version"], 6);
    assert_eq!(view["bindings"], json!([]));
}

async fn signup_without_workspace_membership(f: &Fixture, email: &str) -> Fixture {
    let (owner, user) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration(email),
            None,
        )
        .await,
    )
    .await;
    Fixture {
        app: f.app.clone(),
        auth: f.auth.clone(),
        scope: f.scope,
        owner,
        caller: HumanCaller {
            account_id: id(&user, "account_id"),
        },
    }
}

async fn assert_no_local_member(pool: &PgPool, scope: WorkspaceScope, account: Uuid) {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM members WHERE (organization_id, workspace_id, account_id) = ($1, $2, $3))")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(account).fetch_one(pool).await.unwrap();
    assert!(!exists);
}

async fn register_agent(f: &Fixture, scope: WorkspaceScope, machine: Uuid) -> (Uuid, String) {
    let agent = Uuid::new_v4();
    let response = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{}/agents", binding(scope, machine)),
            json!({"agent_id": agent, "name": "organization agent", "permissions": ["read", "write", "dispatch"]}),
            Some(&f.owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    assert_eq!(id(&response, "agent_id"), agent);
    (agent, text(&response, "credential").to_owned())
}

async fn create_agent_group(f: &Fixture, scope: WorkspaceScope, agent: Uuid) -> Uuid {
    let mut tx = f.auth.begin().await.unwrap();
    let group = f
        .auth
        .authority()
        .change_group(&mut tx, f.caller, scope, GroupChange::Create("custom"))
        .await
        .unwrap();
    f.auth
        .authority()
        .change_group(
            &mut tx,
            f.caller,
            scope,
            GroupChange::Membership {
                group,
                principal: agent,
                present: true,
            },
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    group
}

#[tokio::test]
async fn byo_candidates_use_live_group_grants_and_the_owner_ceiling() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let member = signup_without_workspace_membership(&f, "byo-owner@example.test").await;
    let scope = f.scope;
    let (machine, _) = machine(&member, "local_daemon", &[]).await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &binding(scope, machine),
            Value::Null,
            Some(&member.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let (agent, _) = register_agent(&member, scope, machine).await;
    let authz = f.auth.authority().authorizer();
    let candidates = || async {
        let mut tx = f.auth.begin_read().await.unwrap();
        authz
            .byo_dispatch_candidates(&mut tx, f.caller, scope)
            .await
            .unwrap()
    };
    let listed = candidates().await;
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (
            listed[0].id,
            listed[0].machine_id,
            listed[0].owner_account_id
        ),
        (agent, machine, member.caller.account_id)
    );
    let mut tx = f.auth.begin_read().await.unwrap();
    assert_eq!(
        authz
            .manageable_workspaces(&mut tx, f.caller)
            .await
            .unwrap()[0]
            .workspace_id,
        scope.workspace_id
    );
    assert!(
        authz
            .manageable_workspaces(&mut tx, member.caller)
            .await
            .unwrap()
            .is_empty()
    );
    tx.commit().await.unwrap();
    let grant: Uuid = sqlx::query_scalar("DELETE FROM group_machines WHERE (organization_id,workspace_id,machine_id)=($1,$2,$3) RETURNING group_id")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(machine).fetch_one(&pool).await.unwrap();
    assert!(candidates().await.is_empty());
    sqlx::query("INSERT INTO group_machines (organization_id,workspace_id,machine_id,group_id) VALUES ($1,$2,$3,$4)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(machine).bind(grant).execute(&pool).await.unwrap();
    assert_eq!(candidates().await.len(), 1);
    sqlx::query(
        "UPDATE organization_members SET role='viewer' WHERE (organization_id,account_id)=($1,$2)",
    )
    .bind(scope.organization_id)
    .bind(member.caller.account_id)
    .execute(&pool)
    .await
    .unwrap();
    assert!(candidates().await.is_empty());
    let mut tx = f.auth.begin().await.unwrap();
    assert!(matches!(
        authz
            .dispatch(
                &mut tx,
                f.caller,
                scope,
                DispatchAction {
                    machine_id: machine,
                    agent_id: Some(agent)
                }
            )
            .await,
        Err(AuthorityError::Denied)
    ));
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn open_workspace_org_member_can_use_fleet_without_a_local_member_row() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let member = signup_without_workspace_membership(&f, "org-member@example.test").await;
    let scope = f.scope;
    let (machine, machine_token) = machine(&member, "local_daemon", &[]).await;
    let path = binding(scope, machine);
    expect(
        call(&f.app, Method::PUT, &path, Value::Null, Some(&member.owner)).await,
        S::NO_CONTENT,
    )
    .await;
    let (agent, old_token) = register_agent(&member, scope, machine).await;
    let credential = format!("{path}/agents/{agent}/credential");
    expect(
        call(
            &f.app,
            Method::DELETE,
            &credential,
            Value::Null,
            Some(&member.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let replacement = expect(
        call(
            &f.app,
            Method::POST,
            &credential,
            Value::Null,
            Some(&member.owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    let token = text(&replacement, "credential");
    assert_ne!(token, old_token);
    let instructions = data_path(scope);
    expect(
        transport(
            &f.app,
            Method::GET,
            &instructions,
            Value::Null,
            Some(&old_token),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    expect(
        transport(&f.app, Method::GET, &instructions, Value::Null, Some(token)).await,
        S::OK,
    )
    .await;
    let fleet = expect(
        call(&f.app, Method::GET, &path, Value::Null, Some(&member.owner)).await,
        S::OK,
    )
    .await;
    assert_eq!(fleet["agents"][0]["agent_id"], json!(agent));
    assert_eq!(fleet["agents"][0]["presence"], "offline");
    let group = create_agent_group(&f, scope, agent).await;
    let action = DispatchAction {
        machine_id: machine,
        agent_id: Some(agent),
    };
    assert_eq!(
        admit_dispatch(&f, scope, member.caller, action)
            .await
            .unwrap(),
        agent
    );
    let mut tx = f.auth.begin().await.unwrap();
    assert_eq!(
        f.auth
            .authorize_agent(&mut tx, token, scope, WorkspaceAction::Write)
            .await
            .unwrap()
            .agent_id,
        agent
    );
    assert_eq!(
        f.auth
            .dispatch_agent(&mut tx, token, scope, action)
            .await
            .unwrap(),
        agent
    );
    tx.rollback().await.unwrap();

    // An Org-only member can read another owner's Fleet via the implicit default Group grant.
    let (shared_machine, _) = self::machine(&f, "local_daemon", &[scope.workspace_id]).await;
    expect(
        call(
            &f.app,
            Method::GET,
            &binding(scope, shared_machine),
            Value::Null,
            Some(&member.owner),
        )
        .await,
        S::OK,
    )
    .await;

    let folders = format!("{path}/agent-folders");
    expect(
        call(
            &f.app,
            Method::GET,
            &folders,
            Value::Null,
            Some(&member.owner),
        )
        .await,
        S::OK,
    )
    .await;
    expect(
        call(&f.app, Method::GET, &folders, Value::Null, Some(&f.owner)).await,
        S::FORBIDDEN,
    )
    .await;
    assert!(
        !snapshot(&f, &machine_token)
            .await
            .to_string()
            .contains("workspace_folders")
    );

    let default_group: Uuid = sqlx::query_scalar(
        "SELECT id FROM groups WHERE (organization_id, workspace_id, name) = ($1, $2, 'default')",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let default_grant = format!("{}/groups/{default_group}/machines/{machine}", ws(scope));
    expect(
        call(
            &f.app,
            Method::DELETE,
            &default_grant,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    // A custom Group that contains both the Agent and the Machine is not an implicit human grant.
    let custom_grant = format!("{}/groups/{group}/machines/{machine}", ws(scope));
    expect(
        call(
            &f.app,
            Method::PUT,
            &custom_grant,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert!(matches!(
        admit_dispatch(&f, scope, member.caller, action).await,
        Err(AuthorityError::Denied)
    ));
    expect(
        call(
            &f.app,
            Method::PUT,
            &folders,
            json!({"folders":[],"targets":[{"agent_id":agent,"expected_folders_revision":0}]}),
            Some(&member.owner),
        )
        .await,
        S::OK,
    )
    .await;
    let mut tx = f.auth.begin().await.unwrap();
    assert!(matches!(
        f.auth.dispatch_agent(&mut tx, token, scope, action).await,
        Err(AuthError::Authority(AuthorityError::Denied))
    ));
    // Group changes control dispatch, not the Agent's independent data permission.
    assert!(
        f.auth
            .authorize_agent(&mut tx, token, scope, WorkspaceAction::Write)
            .await
            .is_ok()
    );
    tx.rollback().await.unwrap();
    expect(
        call(
            &f.app,
            Method::PUT,
            &default_grant,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    assert_eq!(
        admit_dispatch(&f, scope, member.caller, action)
            .await
            .unwrap(),
        agent
    );

    for (access, read_status, fleet_status) in [
        (DefaultAccess::Read, S::OK, S::OK),
        (DefaultAccess::None, S::UNAUTHORIZED, S::NOT_FOUND),
    ] {
        let mut tx = f.auth.begin().await.unwrap();
        f.auth
            .authority()
            .set_default_access(&mut tx, f.caller, scope, access)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert!(matches!(
            admit_dispatch(&f, scope, member.caller, action).await,
            Err(AuthorityError::Denied)
        ));
        // Even a different caller with Write and a Group grant cannot dispatch this target.
        assert!(matches!(
            admit_dispatch(&f, scope, f.caller, action).await,
            Err(AuthorityError::Denied)
        ));
        let mut tx = f.auth.begin().await.unwrap();
        let write = f
            .auth
            .authorize_agent(&mut tx, token, scope, WorkspaceAction::Write)
            .await;
        assert!(matches!(
            (access, write),
            (DefaultAccess::Read, Err(AuthError::Authority(AuthorityError::Denied)))
            // With no read access left the Machine is detached and the Agent revoked.
            | (DefaultAccess::None, Err(AuthError::Unauthorized))
        ));
        tx.rollback().await.unwrap();
        expect(
            transport(&f.app, Method::GET, &instructions, Value::Null, Some(token)).await,
            read_status,
        )
        .await;
        let fleet = expect(
            call(&f.app, Method::GET, &path, Value::Null, Some(&f.owner)).await,
            fleet_status,
        )
        .await;
        if access == DefaultAccess::Read {
            assert_eq!(fleet["agents"][0]["presence"], "offline");
            assert_eq!(fleet["agents"][0]["credential_active"], true);
            assert_eq!(fleet["agents"][0]["owner_can_write"], false);
            let listed = expect_grouped_agents(&f, &f.owner, scope).await;
            let group = listed
                .as_array()
                .unwrap()
                .iter()
                .find(|row| id(&row["machine"], "machine_id") == machine)
                .unwrap();
            assert_eq!(group["agents"], fleet["agents"]);
            assert_eq!(group["agents"][0]["response_eligible"], false);
            assert_eq!(group["agents"][0]["dispatch_eligible"], false);
        }
    }
    assert_no_local_member(&pool, scope, member.caller.account_id).await;
    let mut tx = f.auth.begin().await.unwrap();
    assert!(matches!(
        f.auth
            .authority()
            .change_group(
                &mut tx,
                f.caller,
                scope,
                GroupChange::Membership {
                    group,
                    principal: agent,
                    present: true,
                }
            )
            .await,
        Err(AuthorityError::Denied)
    ));
    tx.rollback().await.unwrap();
}

#[tokio::test]
async fn org_admin_can_use_agent_authority_in_a_private_workspace_without_local_membership() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let admin = signup_without_workspace_membership(&f, "org-admin@example.test").await;
    let scope = additional_workspace(&f, "private", DefaultAccess::None).await;
    let mut tx = f.auth.begin().await.unwrap();
    f.auth
        .authority()
        .set_organization_member(
            &mut tx,
            f.caller,
            scope.organization_id,
            admin.caller.account_id,
            Some(OrgRole::Admin),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let (machine, _) = machine(&admin, "local_daemon", &[]).await;
    let path = binding(scope, machine);
    expect(
        call(&f.app, Method::PUT, &path, Value::Null, Some(&admin.owner)).await,
        S::NO_CONTENT,
    )
    .await;
    let (agent, token) = register_agent(&admin, scope, machine).await;
    create_agent_group(&f, scope, agent).await;
    assert_no_local_member(&pool, scope, admin.caller.account_id).await;
    let fleet = expect(
        call(&f.app, Method::GET, &path, Value::Null, Some(&admin.owner)).await,
        S::OK,
    )
    .await;
    assert_eq!(fleet["agents"][0]["agent_id"], json!(agent));
    assert_eq!(fleet["agents"][0]["presence"], "offline");

    // Fleet settings allow administrators to act on a Machine owned by another member.
    // Runtime account management stays with the Machine owner.
    let (owner_machine, _) = self::machine(&f, "local_daemon", &[scope.workspace_id]).await;
    let (owner_agent, _) = register_agent(&f, scope, owner_machine).await;
    let owner_path = binding(scope, owner_machine);
    for (suffix, body, status) in [
        (
            "instructions".to_owned(),
            json!({"instructions":"Machine guidance"}),
            S::NO_CONTENT,
        ),
        (
            format!("agents/{owner_agent}/instructions"),
            json!({"instructions":"Agent guidance"}),
            S::NO_CONTENT,
        ),
        (
            format!("agents/{owner_agent}/runtime-config"),
            json!({"model":"opencode-go/fixture"}),
            S::NO_CONTENT,
        ),
        (
            format!("agents/{owner_agent}/runtime-account"),
            json!({"expected_revision":0,"choice":{"mode":"native_default"}}),
            S::FORBIDDEN,
        ),
    ] {
        expect(
            call(
                &f.app,
                Method::PUT,
                &format!("{owner_path}/{suffix}"),
                body,
                Some(&admin.owner),
            )
            .await,
            status,
        )
        .await;
    }
    expect(
        transport(
            &f.app,
            Method::GET,
            &data_path(scope),
            Value::Null,
            Some(&token),
        )
        .await,
        S::OK,
    )
    .await;
    let mut tx = f.auth.begin().await.unwrap();
    assert_eq!(
        f.auth
            .authorize_agent(&mut tx, &token, scope, WorkspaceAction::Write)
            .await
            .unwrap()
            .agent_id,
        agent
    );
    tx.rollback().await.unwrap();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn fleet_reads_skip_row_locks_and_machine_directory_writes_fence_organization() {
    use std::time::Duration;
    use tokio::time::timeout;

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let scope = f.scope;
    let (machine, token) = machine(&f, "local_daemon", &[scope.workspace_id]).await;
    let (agent, agent_token) = register_agent(&f, scope, machine).await;
    let pat = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/pats"),
            json!({
                "organization_id": scope.organization_id,
                "workspaces": [{"workspace_id": scope.workspace_id, "scope": "read"}],
                "label": "Fleet read", "surface": "all",
            }),
            Some(&f.owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    let code = issue(&f, "local_daemon", &[], None).await;
    let version = snapshot(&f, &token).await["binding_version"].clone();
    let window = Duration::from_secs(5);

    let mut org_lock = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE")
        .bind(scope.organization_id)
        .fetch_one(&mut *org_lock)
        .await
        .unwrap();
    let acknowledged = timeout(window, async {
        let carrier = open_machine(&f.app, scope.workspace_id, &token).await;
        acknowledge(&f.app, &carrier, version).await
    })
    .await
    .expect("carrier ACK does not wait for Organization lock");
    expect(acknowledged, S::NO_CONTENT).await;
    let (response, ()) = tokio::join!(
        async {
            transport(
                &f.app,
                Method::PUT,
                &format!("{M}/folders/v2"),
                json!({"suggestions":[],"directories":[{"name":"project","path":"/local/project"}]}),
                Some(&token),
            )
            .await
        },
        async {
            crate::feeds::wait_for_lock(&pool, "SELECT id FROM organizations WHERE id = $1").await;
            org_lock.rollback().await.unwrap();
        }
    );
    expect(response, S::NO_CONTENT).await;
    // Keep every row a read might have locked fenced on a separate connection.
    let mut locks = pool.begin().await.unwrap();
    for (statement, id) in [
        (
            "SELECT id FROM accounts WHERE id = $1 FOR UPDATE",
            f.caller.account_id,
        ),
        (
            "SELECT id FROM organizations WHERE id = $1 FOR UPDATE",
            scope.organization_id,
        ),
        (
            "SELECT id FROM workspaces WHERE id = $1 FOR UPDATE",
            scope.workspace_id,
        ),
        ("SELECT id FROM machines WHERE id = $1 FOR UPDATE", machine),
    ] {
        sqlx::query(statement)
            .bind(id)
            .fetch_one(&mut *locks)
            .await
            .unwrap();
    }
    sqlx::query("SELECT id FROM enrollments WHERE consumed_at IS NULL FOR UPDATE")
        .fetch_one(&mut *locks)
        .await
        .unwrap();
    let path = binding(scope, machine);
    for route in [
        format!(
            "{BROWSER}/organizations/{}/machines/{machine}",
            scope.organization_id
        ),
        path.clone(),
        format!("{path}/instructions"),
        format!("{path}/agents/{agent}/instructions"),
        format!("{path}/agent-folders"),
        format!("{}/instructions", ws(scope)),
    ] {
        let response = timeout(
            window,
            call(&f.app, Method::GET, &route, Value::Null, Some(&f.owner)),
        )
        .await
        .unwrap_or_else(|_| panic!("Browser read waited for a row lock: {route}"));
        expect(response, S::OK).await;
    }
    for (method, route, body, bearer) in [
        (
            Method::POST,
            format!("{M}/enrollments/inspect"),
            json!({"code": text(&code, "code")}),
            None,
        ),
        (
            Method::GET,
            format!("{M}/bindings"),
            Value::Null,
            Some(token.as_str()),
        ),
        (
            Method::GET,
            data_path(scope),
            Value::Null,
            Some(agent_token.as_str()),
        ),
        (
            Method::GET,
            data_path(scope),
            Value::Null,
            Some(text(&pat, "token")),
        ),
    ] {
        let response = timeout(window, transport(&f.app, method, &route, body, bearer))
            .await
            .unwrap_or_else(|_| panic!("Machine read waited for a row lock: {route}"));
        expect(response, S::OK).await;
    }
    locks.rollback().await.unwrap();
    let (sibling, _) = register_agent(&f, scope, machine).await;
    let machine_path = path.replacen(BROWSER, M, 1);
    for (suffix, label) in [
        ("instructions".to_owned(), "Machine"),
        (format!("agents/{agent}/instructions"), "Agent"),
    ] {
        expect(
            call(
                &f.app,
                Method::PUT,
                &format!("{path}/{suffix}"),
                json!({"instructions":label}),
                Some(&f.owner),
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
        for bearer in [&agent_token, text(&pat, "token")] {
            let response = expect(
                transport(
                    &f.app,
                    Method::GET,
                    &format!("{machine_path}/{suffix}"),
                    Value::Null,
                    Some(bearer),
                )
                .await,
                S::OK,
            )
            .await;
            assert_eq!(response["instructions"], label);
        }
        expect(
            transport(
                &f.app,
                Method::GET,
                &format!("{machine_path}/{suffix}"),
                Value::Null,
                Some(&token),
            )
            .await,
            S::UNAUTHORIZED,
        )
        .await;
    }
    expect(
        transport(
            &f.app,
            Method::GET,
            &format!("{machine_path}/agents/{sibling}/instructions"),
            Value::Null,
            Some(&agent_token),
        )
        .await,
        S::NOT_FOUND,
    )
    .await;
}

const PLAN_URL: &str = "https://example.test/manage";

struct FleetPlan;

impl owlspace_server::authority::QuotaPolicy for FleetPlan {
    fn limits<'a>(
        &'a self,
        _: &'a mut sqlx::PgConnection,
        _: Uuid,
    ) -> owlspace_server::authority::AuthorityFuture<'a, owlspace_server::authority::AuthorityLimits>
    {
        Box::pin(std::future::ready(Ok(
            owlspace_server::authority::AuthorityLimits {
                billable_seats: Some(7),
                workspaces: Some(8),
                max_machines: Some(1),
                max_agents: Some(1),
                replay_retention_days: 14,
                audit_retention_days: Some(60),
                manage_url: Some(PLAN_URL.into()),
                ..Default::default()
            },
        )))
    }

    fn automation_limits<'a>(
        &'a self,
        _: &'a mut sqlx::PgConnection,
        _: WorkspaceScope,
    ) -> owlspace_server::authority::AuthorityFuture<'a, owlspace_server::authority::AutomationLimits>
    {
        Box::pin(std::future::ready(Ok(
            owlspace_server::authority::AutomationLimits {
                max_active_schedules: Some(2),
                min_schedule_interval_seconds: 90,
                max_active_event_triggers: Some(5),
                automation_run_retention_days: 21,
            },
        )))
    }
}

fn planned_server(url: String) -> owlspace_server::ServerBuilder {
    owlspace_server::ServerBuilder::single_organization(ServerConfig {
        mode: ServerMode::Core,
        gateway_url: Some(common::refused_http_url()),
        database_url: Some(secret(url)),
        bootstrap_admin_email: Some("owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        internal_shared_secret: Some(secret(MAINTENANCE_KEY)),
        ..ServerConfig::default()
    })
    .with_quota_policy(FleetPlan)
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn organization_fleet_cap_serializes_machine_and_agent_admission_and_projects_limits() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_from_builder(planned_server(url), &pool).await;
    let second = additional_workspace(&f, "Second", DefaultAccess::Write).await;
    let workspaces = [f.scope.workspace_id, second.workspace_id];
    let a = issue(&f, "local_daemon", &workspaces, None).await;
    let b = issue(&f, "local_daemon", &workspaces, None).await;
    let (left, right) = tokio::join!(
        redeem(
            &f.app,
            redemption(f.scope, text(&a, "code"), Uuid::new_v4(), Uuid::new_v4())
        ),
        redeem(
            &f.app,
            redemption(f.scope, text(&b, "code"), Uuid::new_v4(), Uuid::new_v4())
        ),
    );
    let (created, rejected) = if left.status() == S::CREATED {
        (left, right)
    } else {
        (right, left)
    };
    let created = expect(created, S::CREATED).await;
    let machine = id(&created, "machine_id");
    let rejected = expect(rejected, S::CONFLICT).await;
    assert_eq!(
        rejected,
        json!({"code":"quota_exceeded","scope":"organization","metric":"max_machines","limit":1,"manage_url":PLAN_URL})
    );
    assert_eq!(
        snapshot(&f, text(&created, "credential")).await["bindings"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let a = format!("{}/agents", binding(f.scope, machine));
    let b = format!("{}/agents", binding(second, machine));
    let mut registration =
        json!({"agent_id":Uuid::new_v4(), "name":"First", "permissions":["read"]});
    let (left, right) = tokio::join!(
        call(
            &f.app,
            Method::POST,
            &a,
            registration.clone(),
            Some(&f.owner)
        ),
        call(
            &f.app,
            Method::POST,
            &b,
            json!({"agent_id":Uuid::new_v4(), "name":"Second", "permissions":["read"]}),
            Some(&f.owner)
        ),
    );
    let (created, rejected, winner) = if left.status() == S::CREATED {
        (left, right, &a)
    } else {
        (right, left, &b)
    };
    let agent = expect(created, S::CREATED).await;
    let rejected = expect(rejected, S::CONFLICT).await;
    assert_eq!(
        rejected,
        json!({"code":"quota_exceeded","scope":"organization","metric":"max_agents","limit":1,"manage_url":PLAN_URL})
    );
    registration["agent_id"] = agent["agent_id"].clone();
    let duplicate = expect(
        call(&f.app, Method::POST, winner, registration, Some(&f.owner)).await,
        S::CONFLICT,
    )
    .await;
    assert_eq!(duplicate["code"], "conflict");

    let org = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{BROWSER}/organizations/{}/usage", f.scope.organization_id),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(org["machines"], json!({"used":1,"limit":1}));
    assert_eq!(org["agents"], json!({"used":1,"limit":1}));
    assert_eq!(org["seats"], json!({"used":1,"limit":7}));
    assert_eq!(org["workspaces"], json!({"used":2,"limit":8}));
    assert_eq!(org["event_triggers"], 0);
    assert_eq!(org["replay_retention_days"], 14);
    assert_eq!(org["audit_retention_days"], 60);
    assert_eq!(org["manage_url"], PLAN_URL);
    assert!(org.get("automation_run_retention_days").is_none());
    let usage = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{}/usage", ws(f.scope)),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(usage["machines"], 1);
    assert_eq!(usage["schedules"], json!({"used":0,"limit":2}));
    assert_eq!(usage["event_triggers"], json!({"used":0,"limit":5}));
    assert_eq!(usage["min_schedule_interval_seconds"], 90);
    assert_eq!(usage["automation_run_retention_days"], 21);
    assert_eq!(usage["manage_url"], PLAN_URL);
}

#[derive(Clone)]
struct CheckingSink {
    pool: PgPool,
    records: std::sync::Arc<std::sync::Mutex<Vec<(owlspace_server::UsageEvent, i64)>>>,
}

impl owlspace_server::UsageSink for CheckingSink {
    fn record(&self, event: owlspace_server::UsageEvent) -> owlspace_server::UsageFuture<'_> {
        Box::pin(async move {
            use owlspace_server::UsageEvent;
            let organization_id = match &event {
                UsageEvent::ResourceDelta {
                    organization_id, ..
                }
                | UsageEvent::QuotaRejected {
                    organization_id, ..
                } => *organization_id,
                UsageEvent::ScheduleRun { scope, run_id } => {
                    let committed: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM schedule_runs WHERE id = $1)",
                    )
                    .bind(run_id)
                    .fetch_one(&self.pool)
                    .await?;
                    if !committed {
                        return Err(std::io::Error::other("run is not committed").into());
                    }
                    scope.organization_id
                }
                _ => return Ok(()),
            };
            let mut check = self.pool.begin().await?;
            sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE NOWAIT")
                .bind(organization_id)
                .fetch_one(&mut *check)
                .await?;
            let active: i64 = sqlx::query_scalar("SELECT count(*) FROM machine_credentials WHERE organization_id = $1 AND revoked_at IS NULL")
                .bind(organization_id).fetch_one(&mut *check).await?;
            check.rollback().await?;
            self.records.lock().unwrap().push((event, active));
            Err(std::io::Error::other("test sink failure").into())
        })
    }
}

#[derive(Clone)]
struct WorkspaceDeletionSink {
    pool: PgPool,
    records: std::sync::Arc<std::sync::Mutex<Vec<(owlspace_server::UsageEvent, bool)>>>,
}

impl owlspace_server::UsageSink for WorkspaceDeletionSink {
    fn record(&self, event: owlspace_server::UsageEvent) -> owlspace_server::UsageFuture<'_> {
        Box::pin(async move {
            use owlspace_server::UsageEvent;
            let scope = match event {
                UsageEvent::ResourceDelta {
                    organization_id,
                    workspace_id: Some(workspace_id),
                    ..
                } => Some(WorkspaceScope {
                    organization_id,
                    workspace_id,
                }),
                UsageEvent::StorageDelta { scope, .. } => scope.workspace(),
                _ => None,
            };
            let committed = if let Some(scope) = scope {
                sqlx::query_scalar(
                    "SELECT w.status = 'deleted' AND u.space_files_bytes = 0
                            AND u.space_files_reserved_bytes = 0 AND u.chat_files_bytes = 0
                            AND u.chat_files_reserved_bytes = 0
                     FROM workspaces w JOIN workspace_usage u
                        ON (w.organization_id, w.id) = (u.organization_id, u.workspace_id)
                     WHERE (w.organization_id, w.id) = ($1, $2)",
                )
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .fetch_optional(&self.pool)
                .await?
                .unwrap_or(false)
            } else {
                false
            };
            self.records.lock().unwrap().push((event, committed));
            Ok(())
        })
    }
}

#[derive(Clone, Default)]
struct CountingManagedPresence(std::sync::Arc<std::sync::atomic::AtomicUsize>);

impl owlspace_server::dispatch::ManagedAgentExecutor for CountingManagedPresence {
    fn handles_machine(&self, _: WorkspaceScope, _: Uuid) -> bool {
        true
    }

    fn check_availability(
        &self,
        _: owlspace_server::dispatch::ExecutionTarget,
    ) -> owlspace_server::dispatch::ExecutorFuture<'_, owlspace_server::dispatch::Availability>
    {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Box::pin(async {
            owlspace_server::dispatch::Availability::Unavailable(
                owlspace_server::dispatch::UnavailableReason::Draining,
            )
        })
    }

    fn deliver(
        &self,
        _: owlspace_server::dispatch::Offer,
        _: owlspace_server::dispatch::ManagedClaim,
    ) -> owlspace_server::dispatch::ExecutorFuture<'_, owlspace_server::dispatch::DeliveryTransport>
    {
        panic!("presence checks must not offer a delivery")
    }
}

struct CustomerFleetPlan;

impl owlspace_server::authority::QuotaPolicy for CustomerFleetPlan {
    fn fleet_quota_scope(&self) -> owlspace_server::authority::FleetQuotaScope {
        owlspace_server::authority::FleetQuotaScope::CustomerOwned
    }

    fn limits<'a>(
        &'a self,
        db: &'a mut sqlx::PgConnection,
        org: Uuid,
    ) -> owlspace_server::authority::AuthorityFuture<'a, owlspace_server::authority::AuthorityLimits>
    {
        FleetPlan.limits(db, org)
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "compares admission and both usage scopes on the same fleet"
)]
async fn customer_fleet_quota_and_organization_usage_exclude_workspace_owned_fleet() {
    use owlspace_server::authority::{
        ActiveOrganizationFleet, FleetQuotaScope, active_organization_fleet,
    };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture_from_builder(
        planned_server(url).with_quota_policy(CustomerFleetPlan),
        &pool,
    )
    .await;
    let scope = f.scope;
    let second = additional_workspace(&f, "Second binding", DefaultAccess::Write).await;
    let (machine, _) = machine(
        &f,
        "local_daemon",
        &[scope.workspace_id, second.workspace_id],
    )
    .await;
    register_agent(&f, scope, machine).await;
    let shared_machine = Uuid::new_v4();
    let mut tx = f.auth.begin().await.unwrap();
    let effects = f
        .auth
        .register_workspace_machine(
            &mut tx,
            f.caller,
            scope,
            shared_machine,
            Uuid::new_v4(),
            "Hosted",
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    effects.publish(&f.auth).await;
    let mut tx = f.auth.begin().await.unwrap();
    let effects = f
        .auth
        .register_workspace_agent(
            &mut tx,
            f.caller,
            &ManagedAgentRegistration {
                scope,
                machine_id: shared_machine,
                agent: AgentRegistrationRequest {
                    agent_id: Uuid::new_v4(),
                    name: "Hosted".into(),
                    permissions: vec![AgentPermission::Read],
                },
                delivery_purposes: vec![DeliveryPurpose::Attention],
            },
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    effects.publish(&f.auth).await;
    let rejected = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{}/agents", binding(second, machine)),
            json!({"agent_id":Uuid::new_v4(),"name":"Over cap","permissions":["read"]}),
            Some(&f.owner),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    assert_eq!(rejected["metric"], "max_agents");
    let mut read = f.auth.begin_read().await.unwrap();
    for (mode, count) in [
        (FleetQuotaScope::All, 2),
        (FleetQuotaScope::CustomerOwned, 1),
    ] {
        assert_eq!(
            active_organization_fleet(&mut read, scope.organization_id, mode)
                .await
                .unwrap(),
            ActiveOrganizationFleet {
                machines: count,
                agents: count
            }
        );
    }
    read.commit().await.unwrap();
    let usage = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{BROWSER}/organizations/{}/usage", scope.organization_id),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(usage["machines"], json!({"used":1,"limit":1}));
    assert_eq!(usage["agents"], json!({"used":1,"limit":1}));
    let physical = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{}/usage", ws(scope)),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(physical["machines"], 2);
    assert_eq!(physical["agents"], 2);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn shared_fleet_usage_directory_and_presence_follow_the_active_binding() {
    use owlspace_server::{
        UsageEvent, UsageResource,
        authority::{AuthorityLimits, WorkspaceLifecycle},
        dispatch::AgentPresence,
    };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let sink = WorkspaceDeletionSink {
        pool: pool.clone(),
        records: std::sync::Arc::default(),
    };
    let probes = CountingManagedPresence::default();
    let (f, jobs) = fixture_with_jobs(
        planned_server(url)
            .with_quota_policy(AuthorityLimits {
                max_machines: Some(2),
                max_agents: Some(3),
                ..AuthorityLimits::default()
            })
            .with_usage_sink(sink.clone())
            .with_managed_agent_executor(probes.clone()),
        &pool,
    )
    .await;
    let scope = additional_workspace(&f, "Shared fleet accounting", DefaultAccess::Write).await;
    let (local, _) = machine(&f, "local_daemon", &[scope.workspace_id]).await;
    let (local_agent, token) = register_agent(&f, scope, local).await;
    let shared_machine = Uuid::new_v4();
    let mut tx = f.auth.begin().await.unwrap();
    let effects = f
        .auth
        .register_workspace_machine(
            &mut tx,
            f.caller,
            scope,
            shared_machine,
            Uuid::new_v4(),
            "Shared fleet",
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    effects.publish(&f.auth).await;
    let mut shared = Vec::new();
    for name in ["Shared active", "Shared disabled"] {
        let agent = Uuid::new_v4();
        let mut tx = f.auth.begin().await.unwrap();
        let effects = f
            .auth
            .register_workspace_agent(
                &mut tx,
                f.caller,
                &ManagedAgentRegistration {
                    scope,
                    machine_id: shared_machine,
                    agent: AgentRegistrationRequest {
                        agent_id: agent,
                        name: name.into(),
                        permissions: vec![AgentPermission::Read, AgentPermission::Write],
                    },
                    delivery_purposes: vec![DeliveryPurpose::Attention],
                },
            )
            .await
            .unwrap();
        tx.commit().await.unwrap();
        effects.publish(&f.auth).await;
        shared.push(agent);
    }
    let directory = async |suffix: &str| {
        let path = format!(
            "{M}/organizations/{}/workspaces/{}/directory/agents{suffix}",
            scope.organization_id, scope.workspace_id
        );
        expect(
            transport(&f.app, Method::GET, &path, Value::Null, Some(&token)).await,
            S::OK,
        )
        .await
    };
    let entries = directory("").await;
    let rows = entries["items"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|row| row["agent_id"] == local_agent.to_string()
                && row["owner"]["account_id"] == f.caller.account_id.to_string())
    );
    assert!(
        rows.iter()
            .any(|row| row["agent_id"] == shared[0].to_string()
                && row.get("owner").is_none()
                && row["can_dispatch"] == true)
    );
    assert_eq!(
        directory("?dispatchable_only=true").await["items"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    sqlx::query("UPDATE agents SET permissions=ARRAY['read'] WHERE id=$1")
        .bind(local_agent)
        .execute(&pool)
        .await
        .unwrap();
    let read_only = directory("").await;
    assert!(
        read_only["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["can_dispatch"] == false)
    );
    assert_eq!(
        directory("?dispatchable_only=true").await["items"],
        json!([])
    );

    let workspace_usage = || async {
        expect(
            call(
                &f.app,
                Method::GET,
                &format!("{}/usage", ws(scope)),
                Value::Null,
                Some(&f.owner),
            )
            .await,
            S::OK,
        )
        .await
    };
    assert_eq!(workspace_usage().await["machines"], 2);
    assert_eq!(workspace_usage().await["agents"], 3);
    for (agent, enabled, total) in [
        (shared[0], false, 2),
        (shared[0], true, 3),
        (shared[1], false, 2),
    ] {
        let mut tx = f.auth.begin().await.unwrap();
        let effects = f
            .auth
            .set_workspace_agent_enabled(&mut tx, f.caller, scope, shared_machine, agent, enabled)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        effects.publish(&f.auth).await;
        assert_eq!(workspace_usage().await["agents"], total);
        let snapshot = directory("").await;
        assert_eq!(
            snapshot["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["agent_id"] == agent.to_string()),
            enabled
        );
        let before = probes.0.load(std::sync::atomic::Ordering::Relaxed);
        let presence = jobs
            .dispatch()
            .agent_presence(scope, f.caller, agent)
            .await
            .unwrap();
        assert_eq!(
            presence,
            if enabled {
                AgentPresence::Online
            } else {
                AgentPresence::Offline
            }
        );
        assert_eq!(
            probes.0.load(std::sync::atomic::Ordering::Relaxed) - before,
            usize::from(enabled)
        );
        let before = probes.0.load(std::sync::atomic::Ordering::Relaxed);
        let fleet = expect(
            call(
                &f.app,
                Method::GET,
                &binding(scope, shared_machine),
                Value::Null,
                Some(&f.owner),
            )
            .await,
            S::OK,
        )
        .await;
        let rows = fleet["agents"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows.iter()
                .find(|row| row["agent_id"] == agent.to_string())
                .unwrap()["presence"],
            if enabled { "online" } else { "offline" }
        );
        assert_eq!(
            probes.0.load(std::sync::atomic::Ordering::Relaxed) - before,
            usize::try_from(total - 1).unwrap()
        );
    }
    let org_usage = || async {
        expect(
            call(
                &f.app,
                Method::GET,
                &format!("{BROWSER}/organizations/{}/usage", scope.organization_id),
                Value::Null,
                Some(&f.owner),
            )
            .await,
            S::OK,
        )
        .await
    };
    assert_eq!(org_usage().await["machines"], json!({"used":2,"limit":2}));
    let org = f.auth.authority();
    let mut tx = f.auth.begin().await.unwrap();
    let effects = org
        .set_workspace_lifecycle(&mut tx, f.caller, scope, WorkspaceLifecycle::Delete)
        .await
        .unwrap();
    effects.commit(tx, org).await.unwrap();
    assert_eq!(org_usage().await["machines"], json!({"used":1,"limit":2}));
    assert_eq!(org_usage().await["agents"], json!({"used":0,"limit":3}));
    let detached: bool = sqlx::query_scalar("SELECT detached_at IS NOT NULL FROM workspace_machines WHERE (organization_id,workspace_id,machine_id)=($1,$2,$3)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(shared_machine).fetch_one(&pool).await.unwrap();
    assert!(detached);
    let records = sink.records.lock().unwrap();
    let mut machines = Vec::new();
    let mut agents = Vec::new();
    for (event, _) in &*records {
        if let UsageEvent::ResourceDelta {
            workspace_id,
            resource,
            delta,
            ..
        } = event
        {
            match (workspace_id, resource) {
                (None, UsageResource::Machine) => machines.push(*delta),
                (Some(id), UsageResource::Agent) if *id == scope.workspace_id => {
                    agents.push(*delta);
                }
                _ => (),
            }
        }
    }
    assert_eq!(machines, [1, 1, -1]);
    assert_eq!(agents, [1, 1, 1, -1, 1, -1, -2]);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn workspace_delete_meters_active_agents_and_both_storage_ledgers_once_after_commit() {
    use owlspace_server::{
        StoragePool, UsageEvent, UsageResource,
        auth::ManagedMachineRegistration,
        authority::{AuthorityLimits, WorkspaceLifecycle},
    };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let sink = WorkspaceDeletionSink {
        pool: pool.clone(),
        records: std::sync::Arc::default(),
    };
    let f = fixture_from_builder(
        planned_server(url)
            .with_quota_policy(AuthorityLimits::default())
            .with_usage_sink(sink.clone()),
        &pool,
    )
    .await;
    let scope = additional_workspace(&f, "Retire", DefaultAccess::None).await;
    let managed = ManagedMachineRegistration {
        organization_id: scope.organization_id,
        machine_id: Uuid::new_v4(),
        installation_id: Uuid::new_v4(),
        name: "Managed".into(),
        workspace_ids: vec![f.scope.workspace_id, scope.workspace_id],
    };
    let authority = f.auth.authority();
    let mut tx = f.auth.begin().await.unwrap();
    let (_, effects) = f
        .auth
        .register_managed_machine(&mut tx, f.caller, &managed)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    effects.publish(&f.auth).await;
    for (workspace, remove) in [
        (scope, false),
        (scope, false),
        (scope, true),
        (f.scope, false),
    ] {
        let agent = ManagedAgentRegistration {
            scope: workspace,
            machine_id: managed.machine_id,
            agent: AgentRegistrationRequest {
                agent_id: Uuid::new_v4(),
                name: "Agent".into(),
                permissions: vec![AgentPermission::Read],
            },
            delivery_purposes: vec![DeliveryPurpose::Work],
        };
        let mut tx = f.auth.begin().await.unwrap();
        let (issued, effects) = f
            .auth
            .register_managed_agent(&mut tx, f.caller, &agent)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        effects.publish(&f.auth).await;
        if remove {
            let mut tx = f.auth.begin().await.unwrap();
            let effects = f
                .auth
                .disable_agent(
                    &mut tx,
                    f.caller,
                    scope,
                    managed.machine_id,
                    issued.agent_id,
                )
                .await
                .unwrap();
            tx.commit().await.unwrap();
            effects.publish(&f.auth).await;
        }
    }
    sqlx::query(
        "INSERT INTO workspace_usage (organization_id, workspace_id, space_files_bytes,
             space_files_reserved_bytes, chat_files_bytes, chat_files_reserved_bytes)
         VALUES ($1, $2, 13, 3, 29, 5)
         ON CONFLICT (organization_id, workspace_id) DO UPDATE
         SET space_files_bytes = 13, space_files_reserved_bytes = 3,
             chat_files_bytes = 29, chat_files_reserved_bytes = 5",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE organization_file_usage SET space_files_bytes = 13, space_files_reserved_bytes = 3
         WHERE organization_id = $1",
    )
    .bind(scope.organization_id)
    .execute(&pool)
    .await
    .unwrap();
    sink.records.lock().unwrap().clear();

    let mut tx = f.auth.begin().await.unwrap();
    let effects = authority
        .set_workspace_lifecycle(&mut tx, f.caller, scope, WorkspaceLifecycle::Delete)
        .await
        .unwrap();
    assert!(sink.records.lock().unwrap().is_empty());
    tx.rollback().await.unwrap();
    drop(effects);
    assert!(sink.records.lock().unwrap().is_empty());

    let mut tx = f.auth.begin().await.unwrap();
    let effects = authority
        .set_workspace_lifecycle(&mut tx, f.caller, scope, WorkspaceLifecycle::Delete)
        .await
        .unwrap();
    assert!(sink.records.lock().unwrap().is_empty());
    effects.commit(tx, authority).await.unwrap();
    let resource = |resource, delta| UsageEvent::ResourceDelta {
        organization_id: scope.organization_id,
        workspace_id: Some(scope.workspace_id),
        resource,
        delta,
    };
    assert_eq!(
        *sink.records.lock().unwrap(),
        [
            (resource(UsageResource::Workspace, -1), true),
            (resource(UsageResource::Agent, -2), true),
            (
                UsageEvent::StorageDelta {
                    scope: scope.into(),
                    pool: StoragePool::SpaceFiles,
                    used: -13,
                    reserved: -3
                },
                true
            ),
            (
                UsageEvent::StorageDelta {
                    scope: scope.into(),
                    pool: StoragePool::ChatFiles,
                    used: -29,
                    reserved: -5
                },
                true
            ),
        ]
    );
    sink.records.lock().unwrap().clear();

    let mut tx = f.auth.begin().await.unwrap();
    authority
        .set_workspace_lifecycle(&mut tx, f.caller, scope, WorkspaceLifecycle::Delete)
        .await
        .unwrap()
        .commit(tx, authority)
        .await
        .unwrap();
    assert!(sink.records.lock().unwrap().is_empty());
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn managed_fleet_effects_are_explicit_and_meter_only_settled_transactions() {
    use owlspace_server::{
        UsageEvent, UsageResource,
        auth::ManagedMachineRegistration,
        automation::{
            Caller,
            calendar::Timing,
            schedules::{ScheduleFields, Schedules},
        },
    };
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let sink = CheckingSink {
        pool: pool.clone(),
        records: std::sync::Arc::default(),
    };
    let f = fixture_from_builder(planned_server(url).with_usage_sink(sink.clone()), &pool).await;
    {
        let mut rows = sink.records.lock().unwrap();
        assert!(matches!(rows.as_slice(), [
            (UsageEvent::ResourceDelta { organization_id, resource: UsageResource::Seat, delta: 1, .. }, 0),
            (UsageEvent::ResourceDelta { workspace_id: Some(workspace_id), resource: UsageResource::Workspace, delta: 1, .. }, 0)
        ] if *organization_id == f.scope.organization_id && *workspace_id == f.scope.workspace_id));
        rows.clear();
    }
    let managed = ManagedMachineRegistration {
        organization_id: f.scope.organization_id,
        machine_id: Uuid::new_v4(),
        installation_id: Uuid::new_v4(),
        name: "Managed".into(),
        workspace_ids: Vec::new(),
    };
    let mut tx = f.auth.begin().await.unwrap();
    let rollback = f
        .auth
        .register_managed_machine(&mut tx, f.caller, &managed)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    assert!(sink.records.lock().unwrap().is_empty());
    // Discard the effects from the rolled-back transaction.
    drop(rollback);
    let mut tx = f.auth.begin().await.unwrap();
    let (machine, effects) = f
        .auth
        .register_managed_machine(&mut tx, f.caller, &managed)
        .await
        .unwrap();
    assert!(sink.records.lock().unwrap().is_empty());
    tx.commit().await.unwrap();
    effects.publish(&f.auth).await;
    let mut tx = f.auth.begin().await.unwrap();
    assert!(
        f.auth
            .attach_managed_machine(&mut tx, f.caller, f.scope, managed.machine_id)
            .await
            .unwrap()
            .is_some()
    );
    tx.commit().await.unwrap();
    let agent = ManagedAgentRegistration {
        scope: f.scope,
        machine_id: managed.machine_id,
        agent: AgentRegistrationRequest {
            agent_id: Uuid::new_v4(),
            name: "Agent".into(),
            permissions: vec![AgentPermission::Read],
        },
        delivery_purposes: vec![DeliveryPurpose::Work, DeliveryPurpose::Automation],
    };
    let version = snapshot(&f, &machine.credential).await["binding_version"]
        .as_i64()
        .unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    let (issued, effects) = f
        .auth
        .register_managed_agent(&mut tx, f.caller, &agent)
        .await
        .unwrap();
    assert!(effects.next_wake_at.is_some());
    tx.commit().await.unwrap();
    effects.publish(&f.auth).await;
    assert_eq!(
        snapshot(&f, &machine.credential).await["binding_version"],
        version + 1
    );

    let enrollment = issue(&f, "local_daemon", &[], None).await;
    expect(
        redeem(
            &f.app,
            redemption(
                f.scope,
                text(&enrollment, "code"),
                Uuid::new_v4(),
                Uuid::new_v4(),
            ),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    assert!(
        matches!(&sink.records.lock().unwrap()[2], (UsageEvent::QuotaRejected { quota, .. }, 1) if quota.metric == "max_machines")
    );
    Schedules::new(&f.auth)
        .create(
            f.scope,
            Caller::Human(f.caller),
            &ScheduleFields {
                name: "test usage after firing".into(),
                timing: Timing::Once {
                    once_at: OffsetDateTime::UNIX_EPOCH,
                },
                timezone: "UTC".into(),
                prompt: "Record run".into(),
                board_id: None,
                card_id: None,
                target_agent_ids: vec![issued.agent_id],
                failure_limit: 5,
            },
            "usage-after-firing",
        )
        .await
        .unwrap();
    expect(
        transport(
            &f.app,
            Method::POST,
            "/internal/jobs/tick",
            json!({}),
            Some(MAINTENANCE_KEY),
        )
        .await,
        S::OK,
    )
    .await;
    assert!(matches!(
        sink.records.lock().unwrap()[3].0,
        UsageEvent::ScheduleRun { .. }
    ));
    let mut tx = f.auth.begin().await.unwrap();
    let effects = f
        .auth
        .disable_agent(
            &mut tx,
            f.caller,
            f.scope,
            managed.machine_id,
            issued.agent_id,
        )
        .await
        .unwrap();
    assert!(effects.next_wake_at.is_some());
    tx.commit().await.unwrap();
    effects.publish(&f.auth).await;
    assert_eq!(
        snapshot(&f, &machine.credential).await["binding_version"],
        version + 2
    );

    let replacement = ManagedAgentRegistration {
        agent: AgentRegistrationRequest {
            agent_id: Uuid::new_v4(),
            ..agent.agent
        },
        ..agent
    };
    let mut tx = f.auth.begin().await.unwrap();
    let (_, effects) = f
        .auth
        .register_managed_agent(&mut tx, f.caller, &replacement)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    effects.publish(&f.auth).await;
    let path = binding(f.scope, managed.machine_id);
    for _ in 0..2 {
        expect(
            call(&f.app, Method::DELETE, &path, Value::Null, Some(&f.owner)).await,
            S::NO_CONTENT,
        )
        .await;
    }

    let mut tx = f.auth.begin().await.unwrap();
    let effects = f
        .auth
        .disable_managed_machine(
            &mut tx,
            f.caller,
            f.scope.organization_id,
            managed.machine_id,
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    effects.publish(&f.auth).await;
    expect(
        transport(
            &f.app,
            Method::GET,
            &format!("{M}/bindings"),
            Value::Null,
            Some(&machine.credential),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    let rows = sink.records.lock().unwrap();
    assert!(matches!(
        rows[0],
        (
            UsageEvent::ResourceDelta {
                resource: UsageResource::Machine,
                delta: 1,
                ..
            },
            1
        )
    ));
    assert!(matches!(
        rows[1],
        (
            UsageEvent::ResourceDelta {
                resource: UsageResource::Agent,
                delta: 1,
                ..
            },
            1
        )
    ));
    assert!(matches!(
        rows[4],
        (
            UsageEvent::ResourceDelta {
                resource: UsageResource::Agent,
                delta: -1,
                ..
            },
            1
        )
    ));
    assert!(matches!(
        rows[6],
        (
            UsageEvent::ResourceDelta {
                resource: UsageResource::Agent,
                delta: -1,
                ..
            },
            1
        )
    ));
    assert_eq!(rows.len(), 8);
    assert!(matches!(
        rows[7],
        (
            UsageEvent::ResourceDelta {
                resource: UsageResource::Machine,
                delta: -1,
                ..
            },
            0
        )
    ));
}

#[tokio::test]
async fn machine_registration_reports_ownership_relative_to_each_org_admin() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let a = signup_without_workspace_membership(&f, "fleet-admin-a@example.test").await;
    let b = signup_without_workspace_membership(&f, "fleet-admin-b@example.test").await;
    let org = format!("{BROWSER}/organizations/{}", f.scope.organization_id);
    for admin in [&a, &b] {
        expect(
            call(
                &f.app,
                Method::PUT,
                &format!("{org}/members/{}", admin.caller.account_id),
                json!({"role":"admin"}),
                Some(&f.owner),
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
    }
    let (machine, _) = machine(&a, "local_daemon", &[f.scope.workspace_id]).await;
    let detail = format!("{org}/machines/{machine}");
    for (admin, owner) in [(&a.owner, true), (&b.owner, false)] {
        let row = expect(
            call(&f.app, Method::GET, &detail, Value::Null, Some(admin)).await,
            S::OK,
        )
        .await;
        assert_eq!(row["owned_by_me"], owner);
        for list in [
            format!("{org}/machines"),
            format!("{}/machines", ws(f.scope)),
        ] {
            let rows = expect(
                call(&f.app, Method::GET, &list, Value::Null, Some(admin)).await,
                S::OK,
            )
            .await;
            let row = rows
                .as_array()
                .unwrap()
                .iter()
                .find(|row| id(row, "machine_id") == machine)
                .unwrap();
            assert_eq!(row["owned_by_me"], owner);
        }
    }
}

async fn browser_fleet_get(f: &Fixture, path: &str, caller: &Browser, status: S) -> Value {
    expect(
        call(&f.app, Method::GET, path, Value::Null, Some(caller)).await,
        status,
    )
    .await
}

async fn expect_agent_dm(f: &Fixture, scope: WorkspaceScope, agent: Uuid, status: S) {
    expect(
        call(
            &f.app,
            Method::PUT,
            &format!("{}/agent-dms/{agent}", ws(scope)),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        status,
    )
    .await;
}

async fn expect_grouped_agents(f: &Fixture, browser: &Browser, scope: WorkspaceScope) -> Value {
    let grouped = browser_fleet_get(f, &format!("{}/agents", ws(scope)), browser, S::OK).await;
    let groups = grouped.as_array().unwrap();
    let machines: Vec<_> = groups.iter().map(|row| &row["machine"]).collect();
    assert_eq!(
        json!(machines),
        browser_fleet_get(f, &format!("{}/machines", ws(scope)), browser, S::OK).await
    );
    for group in groups {
        let machine = id(&group["machine"], "machine_id");
        assert_eq!(group["machine"]["credential_active"], true);
        assert_eq!(
            group["agents"],
            browser_fleet_get(
                f,
                &format!("{}/agents", binding(scope, machine)),
                browser,
                S::OK
            )
            .await
        );
    }
    grouped
}

fn assert_online_registrations(rows: &Value, online: Uuid, revoked: Uuid, can_write: bool) {
    let registrations = rows.as_array().unwrap();
    assert_eq!(registrations.len(), 2);
    for (agent, active) in [(online, true), (revoked, false)] {
        let row = registrations
            .iter()
            .find(|row| id(row, "agent_id") == agent)
            .unwrap();
        assert_eq!(row["credential_active"], active);
        assert_eq!(row["owner_can_write"], true);
        assert_eq!(row["dispatch_eligible"], can_write && active);
        assert_eq!(row["response_eligible"], can_write && active);
        assert_eq!(row["dm_eligible"], can_write && active);
        assert_eq!(row["presence"], "online");
        assert!(row.get("credential").is_none());
    }
}

#[tokio::test]
async fn workspace_agents_match_visible_machine_lists_and_scoped_registration_state() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let private = additional_workspace(&f, "Private fleet", DefaultAccess::None).await;
    let (shared, shared_token) = machine(
        &f,
        "local_daemon",
        &[f.scope.workspace_id, private.workspace_id],
    )
    .await;
    let (empty, _) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let (private_only, _) = machine(&f, "local_daemon", &[private.workspace_id]).await;
    let (online, _) = register_agent(&f, f.scope, shared).await;
    let (revoked, _) = register_agent(&f, f.scope, shared).await;
    let (private_agent, _) = register_agent(&f, private, shared).await;
    expect(
        call(
            &f.app,
            Method::DELETE,
            &format!("{}/agents/{revoked}/credential", binding(f.scope, shared)),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let private_path = format!("{}/agents", ws(private));
    let member = signup_without_workspace_membership(&f, "list-reader@example.test").await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &format!(
                "{BROWSER}/organizations/{}/members/{}",
                f.scope.organization_id, member.caller.account_id
            ),
            json!({"role":"viewer"}),
            Some(&f.owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let default_group: Uuid = sqlx::query_scalar(
        "SELECT id FROM groups WHERE (organization_id,workspace_id,name)=($1,$2,'default')",
    )
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    for (target, method) in [(shared, Method::PUT), (empty, Method::DELETE)] {
        expect(
            call(
                &f.app,
                method,
                &format!("{}/groups/{default_group}/machines/{target}", ws(f.scope)),
                Value::Null,
                Some(&f.owner),
            )
            .await,
            S::NO_CONTENT,
        )
        .await;
    }
    let registration = format!("{}/agents/{online}", binding(f.scope, shared));
    let offline = browser_fleet_get(&f, &registration, &f.owner, S::OK).await;
    assert_eq!(offline["presence"], "offline");
    assert_eq!(offline["dm_eligible"], true);
    open_machine(&f.app, f.scope.workspace_id, &shared_token).await;
    expect_agent_dm(&f, f.scope, online, S::OK).await;
    for (browser, length, can_write) in [(&f.owner, 2, true), (&member.owner, 1, false)] {
        let list = expect_grouped_agents(&f, browser, f.scope).await;
        let groups = list.as_array().unwrap();
        assert_eq!(groups.len(), length);
        for group in groups {
            let machine = id(&group["machine"], "machine_id");
            assert_ne!(machine, private_only);
            if machine == empty {
                assert_eq!(group["agents"], json!([]));
                continue;
            }
            assert_eq!(machine, shared);
            assert_online_registrations(&group["agents"], online, revoked, can_write);
        }
    }
    let private_rows = browser_fleet_get(&f, &private_path, &f.owner, S::OK).await;
    let private_groups = private_rows.as_array().unwrap();
    assert_eq!(private_groups.len(), 2);
    let agents = &private_groups
        .iter()
        .find(|row| id(&row["machine"], "machine_id") == shared)
        .unwrap()["agents"];
    assert_eq!(agents.as_array().unwrap().len(), 1);
    assert_eq!(id(&agents[0], "agent_id"), private_agent);
    assert_eq!(agents[0]["presence"], "offline");
    browser_fleet_get(&f, &private_path, &member.owner, S::FORBIDDEN).await;
}

#[tokio::test]
async fn machine_directories_apply_organization_ownership_and_workspace_attachment() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (attached, _) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let (unattached, _) = machine(&f, "local_daemon", &[]).await;
    let (member, _) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("fleet-reader@example.test"),
            None,
        )
        .await,
    )
    .await;
    let org = format!(
        "{BROWSER}/organizations/{}/machines",
        f.scope.organization_id
    );
    let workspace = format!("{}/machines", ws(f.scope));
    let listed = expect(
        call(&f.app, Method::GET, &org, Value::Null, Some(&f.owner)).await,
        S::OK,
    )
    .await;
    let ids: std::collections::BTreeSet<_> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|row| id(row, "machine_id"))
        .collect();
    assert_eq!(ids, [attached, unattached].into_iter().collect());
    let listed = expect(
        call(&f.app, Method::GET, &org, Value::Null, Some(&member)).await,
        S::OK,
    )
    .await;
    assert_eq!(listed, json!([]));
    let listed = expect(
        call(&f.app, Method::GET, &workspace, Value::Null, Some(&f.owner)).await,
        S::OK,
    )
    .await;
    let entries = listed.as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(id(&entries[0], "machine_id"), attached);
    assert!(
        entries[0].get("bindings").is_none()
            && entries[0].get("agents").is_none()
            && entries[0].get("credential").is_none()
    );

    let foreign = Uuid::new_v4();
    expect(
        call(
            &f.app,
            Method::GET,
            &format!("{BROWSER}/organizations/{foreign}/machines"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::GET,
            &format!(
                "{BROWSER}/organizations/{foreign}/workspaces/{}/machines",
                f.scope.workspace_id
            ),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "cover config validation, admission and both clearing forms with the same binding"
)]
async fn browser_agent_runtime_config_validates_and_clears_fresh_session_up() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (machine, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let (agent, _) = register_agent(&f, f.scope, machine).await;
    let path = format!("{}/agents/{agent}", binding(f.scope, machine));
    let config_path = format!("{path}/runtime-config");
    let (ordinary_session, _) = login(&f.app, "owner@example.test", PASSWORD).await;
    let input = json!({"harness":" opencode ","channel":"acp","model":" opencode-go/fixture ","max_concurrent_turns":256});
    let baseline = snapshot(&f, &token).await["binding_version"]
        .as_i64()
        .unwrap();
    let mut bad_csrf = ordinary_session.clone();
    bad_csrf.csrf = "wrong".into();
    for (origin, session) in [
        ("https://other.example", &ordinary_session),
        (browser::ORIGIN, &bad_csrf),
    ] {
        expect(
            browser::request(
                &f.app,
                Method::PUT,
                &config_path,
                input.clone(),
                Some(session),
                origin,
            )
            .await,
            S::FORBIDDEN,
        )
        .await;
    }
    for invalid in [
        json!({"model":"opencode-go/../fixture"}),
        json!({"max_concurrent_turns":-1}),
        json!({"command":"codex"}),
    ] {
        expect(
            call(
                &f.app,
                Method::PUT,
                &config_path,
                invalid,
                Some(&ordinary_session),
            )
            .await,
            S::BAD_REQUEST,
        )
        .await;
    }
    assert_eq!(snapshot(&f, &token).await["binding_version"], baseline);

    // Exercise both forms of clearing. The shared call helper omits the body for Value::Null.
    for (step, clear_body) in ["null", "{}"].into_iter().enumerate() {
        let response = call(
            &f.app,
            Method::PUT,
            &config_path,
            input.clone(),
            Some(&ordinary_session),
        )
        .await;
        assert!(response.headers().contains_key(NEXT_WAKE_AT_HEADER));
        expect(response, S::NO_CONTENT).await;
        let view = snapshot(&f, &token).await;
        assert_eq!(
            view["binding_version"],
            baseline + i64::try_from(step * 2 + 1).unwrap()
        );
        let desired = &view["bindings"][0]["agents"][0]["desired_runtime_config"];
        assert_eq!(view["bindings"][0]["agents"][0]["agent_id"], json!(agent));
        assert_eq!(desired["harness"], "opencode");
        assert_eq!(desired["model"], "opencode-go/fixture");
        assert_eq!(desired["max_concurrent_turns"], 256);
        let detail = expect(
            call(
                &f.app,
                Method::GET,
                &path,
                Value::Null,
                Some(&ordinary_session),
            )
            .await,
            S::OK,
        )
        .await;
        assert_eq!(detail["desired_runtime_config"], *desired);
        let clear = Request::put(&config_path)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ORIGIN, browser::ORIGIN)
            .header(header::COOKIE, &ordinary_session.cookie)
            .header("x-owlspace-csrf", &ordinary_session.csrf)
            .body(Body::from(clear_body))
            .unwrap();
        expect(f.app.clone().oneshot(clear).await.unwrap(), S::NO_CONTENT).await;
        let cleared = expect(
            call(
                &f.app,
                Method::GET,
                &path,
                Value::Null,
                Some(&ordinary_session),
            )
            .await,
            S::OK,
        )
        .await;
        assert_eq!(cleared["desired_runtime_config"], Value::Null);
        assert_eq!(
            snapshot(&f, &token).await["bindings"][0]["agents"][0]["desired_runtime_config"],
            Value::Null
        );
    }
}

#[derive(Clone)]
struct RuntimeReportPolicy(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl owlspace_server::authority::QuotaPolicy for RuntimeReportPolicy {
    fn limits<'a>(
        &'a self,
        _: &'a mut sqlx::PgConnection,
        _: Uuid,
    ) -> owlspace_server::authority::AuthorityFuture<'a, owlspace_server::authority::AuthorityLimits>
    {
        Box::pin(std::future::ready(Ok(
            owlspace_server::authority::AuthorityLimits::default(),
        )))
    }

    fn check_write_access<'a>(
        &'a self,
        _: &'a mut sqlx::PgConnection,
        _: Uuid,
    ) -> owlspace_server::authority::AuthorityFuture<'a, ()> {
        Box::pin(std::future::ready(
            if self.0.load(std::sync::atomic::Ordering::Relaxed) {
                Err(AuthorityError::OrganizationSuspended)
            } else {
                Ok(())
            },
        ))
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise the public report, atomic scope fences, and mapped read authority"
)]
async fn machine_runtime_state_reports_atomically_under_existing_fleet_authority() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let suspension = RuntimeReportPolicy(std::sync::Arc::default());
    let f = fixture_from_builder(
        planned_server(url).with_quota_policy(suspension.clone()),
        &pool,
    )
    .await;
    let scope = f.scope;
    let (machine_id, token) = machine(&f, "local_daemon", &[scope.workspace_id]).await;
    let (agent, agent_token) = register_agent(&f, scope, machine_id).await;
    let other = additional_workspace(&f, "No binding here", DefaultAccess::Read).await;
    let (other_id, _) = machine(
        &f,
        "local_daemon",
        &[scope.workspace_id, other.workspace_id],
    )
    .await;
    let (foreign_agent, _) = register_agent(&f, scope, other_id).await;
    let (unattached_agent, _) = register_agent(&f, other, other_id).await;
    let other_org = Uuid::new_v4();
    let foreign_workspace = Uuid::new_v4();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("INSERT INTO organizations (id, kind, name, default_workspace_id) VALUES ($1, 'team', 'Other Organization', $2)")
        .bind(other_org).bind(foreign_workspace).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "INSERT INTO workspaces (organization_id, id, name) VALUES ($1, $2, 'Foreign Workspace')",
    )
    .bind(other_org)
    .bind(foreign_workspace)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let pat = expect(call(&f.app, Method::POST, &format!("{BROWSER}/pats"), json!({
        "organization_id":scope.organization_id,"workspaces":[{"workspace_id":scope.workspace_id,"scope":"write"}],
        "label":"Fleet writer","surface":"all"
    }), Some(&f.owner)).await, S::CREATED).await;
    let report_path = format!("{M}/runtime-state");
    let entry = |workspace_id: Uuid, agent_id: Uuid| {
        json!({
            "workspace_id":workspace_id,"agent_id":agent_id,"effective":{"harness":"kimi-code","channel":"acp","model":" kimi-code/fixture ","max_concurrent_turns":8},
            "config_source":"local_override"
        })
    };
    let observed = json!({"harnesses":[{"harness":"kimi-code","available_channels":["acp"],"version":"1.2.3+local"}],
        "agents":[entry(scope.workspace_id, agent)]});
    let report = |data, credential| transport(&f.app, Method::PUT, &report_path, data, credential);
    expect(
        call(
            &f.app,
            Method::PUT,
            &report_path,
            observed.clone(),
            Some(&f.owner),
        )
        .await,
        S::UNAUTHORIZED,
    )
    .await;
    for non_machine in [&agent_token, text(&pat, "token")] {
        expect(
            report(observed.clone(), Some(non_machine)).await,
            S::UNAUTHORIZED,
        )
        .await;
    }
    let baseline = snapshot(&f, &token).await["binding_version"].clone();
    let db_now =
        || sqlx::query_scalar::<_, OffsetDateTime>("SELECT clock_timestamp()").fetch_one(&pool);
    let before = db_now().await.unwrap();
    expect(report(observed.clone(), Some(&token)).await, S::NO_CONTENT).await;
    let after = db_now().await.unwrap();
    let workspace_list = format!("{}/machines", ws(scope));
    let registrations = expect(
        call(
            &f.app,
            Method::GET,
            &workspace_list,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    let capabilities = &registrations
        .as_array()
        .unwrap()
        .iter()
        .find(|machine| machine["machine_id"] == json!(machine_id))
        .unwrap()["observed_runtime_capabilities"];
    assert_eq!(capabilities["harnesses"], observed["harnesses"]);
    let reported_at = OffsetDateTime::parse(text(capabilities, "reported_at"), &Rfc3339).unwrap();
    assert!((before..=after).contains(&reported_at));
    let agent_path = format!("{}/agents/{agent}", binding(scope, machine_id));
    let view = expect(
        call(
            &f.app,
            Method::GET,
            &agent_path,
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    let state = &view["observed_runtime_state"];
    assert_eq!(state["config_source"], "local_override");
    assert_eq!(state["effective"]["channel"], "acp");
    assert_eq!(state["effective"]["model"], "kimi-code/fixture");
    assert_eq!(state["effective"]["max_concurrent_turns"], 8);
    let mut invalid = observed.clone();
    invalid["agents"][0]["effective"]["model"] = json!("kimi-code/fixture/extra");
    expect(report(invalid, Some(&token)).await, S::BAD_REQUEST).await;
    assert_eq!(state["reported_at"], capabilities["reported_at"]);
    assert_eq!(view["desired_runtime_config"], Value::Null);
    for (workspace, agent_id) in [
        (scope.workspace_id, foreign_agent),
        (other.workspace_id, unattached_agent),
        (foreign_workspace, agent),
    ] {
        expect(report(json!({"harnesses":[],"agents":[entry(scope.workspace_id, agent), entry(workspace, agent_id)]}), Some(&token)).await, S::NOT_FOUND).await;
    }
    // The maximum-size legal report reaches the live Agent check.
    let unregistered: Vec<_> = (0..2048)
        .map(|_| entry(scope.workspace_id, Uuid::new_v4()))
        .collect();
    expect(
        report(json!({"harnesses":[],"agents":unregistered}), Some(&token)).await,
        S::NOT_FOUND,
    )
    .await;
    let unknown_field = json!({"harnesses":[],"agents":[],"reported_at":"2026-01-01T00:00:00Z"});
    expect(report(unknown_field, Some(&token)).await, S::BAD_REQUEST).await;
    suspension
        .0
        .store(true, std::sync::atomic::Ordering::Relaxed);
    for blocked in [
        report(observed, Some(&token)).await,
        call(
            &f.app,
            Method::PUT,
            &format!("{agent_path}/runtime-config"),
            json!({"harness":"codex"}),
            Some(&f.owner),
        )
        .await,
    ] {
        assert_eq!(
            expect(blocked, S::FORBIDDEN).await["code"],
            "organization_suspended"
        );
    }
    assert_eq!(snapshot(&f, &token).await["binding_version"], baseline);
    assert_eq!(
        expect(
            call(
                &f.app,
                Method::GET,
                &workspace_list,
                Value::Null,
                Some(&f.owner)
            )
            .await,
            S::OK
        )
        .await,
        registrations
    );
    assert_eq!(
        expect(
            call(
                &f.app,
                Method::GET,
                &agent_path,
                Value::Null,
                Some(&f.owner)
            )
            .await,
            S::OK
        )
        .await["observed_runtime_state"],
        *state
    );
    let other_list = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{}/machines", ws(other)),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(other_list.as_array().unwrap().len(), 1);
    assert_eq!(other_list[0]["machine_id"], json!(other_id));
    assert_eq!(other_list[0]["observed_runtime_capabilities"], Value::Null);
    let foreign_scope = WorkspaceScope {
        organization_id: other_org,
        workspace_id: foreign_workspace,
    };
    expect(
        call(
            &f.app,
            Method::GET,
            &format!("{}/agents/{agent}", binding(foreign_scope, machine_id)),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
}

fn runtime_harness_inventory(count: usize, channels: &[String]) -> Value {
    Value::Array(
        (0..count)
            .map(|index| {
                json!({"harness":format!("harness-{index}"),"available_channels":channels,"version":"1.2.3"})
            })
            .collect(),
    )
}

async fn runtime_capabilities(f: &Fixture, machine_id: Uuid) -> Value {
    let response = call(
        &f.app,
        Method::GET,
        &format!(
            "{BROWSER}/organizations/{}/machines/{machine_id}",
            f.scope.organization_id
        ),
        Value::Null,
        Some(&f.owner),
    )
    .await;
    assert_eq!(response.status(), S::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    let machine: Value = serde_json::from_slice(&bytes).unwrap();
    machine["observed_runtime_capabilities"].clone()
}

#[tokio::test]
async fn machine_folders_round_trip_large_inventory() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let (machine_id, token) = machine(&f, "local_daemon", &[f.scope.workspace_id]).await;
    let report_path = format!("{M}/folders/v2");
    let directories = |suffix: &str| {
        (0..2048)
            .map(|index| json!({"name":"project","path":format!("/local/{index:04}/{suffix}")}))
            .collect::<Vec<_>>()
    };
    let report = |directories: &[Value]| {
        transport(
            &f.app,
            Method::PUT,
            &report_path,
            json!({"suggestions":[],"directories":directories}),
            Some(&token),
        )
    };
    let expected = directories(&"x".repeat(1100));
    assert!(
        json!({"suggestions":[],"directories":expected})
            .to_string()
            .len()
            > 2 * 1024 * 1024
    );
    expect(report(&expected).await, S::NO_CONTENT).await;

    // A valid replacement inventory padded beyond the shared wire budget is rejected.
    let mut oversized =
        json!({"suggestions":[],"directories":directories("different")}).to_string();
    let limit = owlspace_types::fleet::MAX_FOLDER_REPORT_BYTES;
    oversized.extend(std::iter::repeat_n(' ', limit + 1 - oversized.len()));
    let request = Request::builder()
        .method(Method::PUT)
        .uri(&report_path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(oversized))
        .unwrap();
    assert_eq!(
        f.app.clone().oneshot(request).await.unwrap().status(),
        S::PAYLOAD_TOO_LARGE
    );
    let response = call(
        &f.app,
        Method::GET,
        &format!("{}/agent-folders", binding(f.scope, machine_id)),
        Value::Null,
        Some(&f.owner),
    )
    .await;
    assert_eq!(response.status(), S::OK);
    let bytes = axum::body::to_bytes(response.into_body(), limit)
        .await
        .unwrap();
    let actual: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(
        actual["inventory"]["directories"] == json!(expected),
        "directory inventory changed"
    );
}

#[tokio::test]
async fn machine_runtime_state_replaces_inventory_without_clearing_previous_agent_batches() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let workspace_id = f.scope.workspace_id;
    let (machine_id, token) = machine(&f, "local_daemon", &[workspace_id]).await;
    let report_path = format!("{M}/runtime-state");
    let report = |harnesses: &Value, batch: &[Value]| {
        transport(
            &f.app,
            Method::PUT,
            &report_path,
            json!({"harnesses":harnesses,"agents":batch}),
            Some(&token),
        )
    };
    let channels = |prefix: &str| {
        (0..64)
            .map(|index| format!("{prefix}-{index:02}"))
            .collect::<Vec<_>>()
    };
    // Legal channel names can still push the complete body beyond 2 MiB.
    let oversized = runtime_harness_inventory(1024, &channels(&"x".repeat(36)));
    expect(report(&oversized, &[]).await, S::BAD_REQUEST).await;
    let channels = channels("runtime-test-channel");
    let mut agents = Vec::new();
    for _ in 0..3 {
        let (agent_id, _) = register_agent(&f, f.scope, machine_id).await;
        agents.push(json!({
            "workspace_id":workspace_id,"agent_id":agent_id,
            "effective":{"harness":"harness-0","model":format!("model-{agent_id}")},
            "config_source":"auto_detected"
        }));
    }
    for (count, batch) in [1024, 32].into_iter().zip(agents.chunks(2)) {
        let harnesses = runtime_harness_inventory(count, &channels);
        expect(report(&harnesses, batch).await, S::NO_CONTENT).await;
        assert!(
            runtime_capabilities(&f, machine_id).await["harnesses"] == harnesses,
            "inventory of {count} harnesses changed"
        );
    }
    let registrations = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{}/agents", binding(f.scope, machine_id)),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    let registrations = registrations.as_array().unwrap();
    assert_eq!(registrations.len(), agents.len());
    for agent in registrations {
        let agent_id = id(agent, "agent_id");
        let state = &agent["observed_runtime_state"];
        assert_eq!(state["config_source"], "auto_detected");
        assert_eq!(state["effective"]["harness"], "harness-0");
        assert_eq!(state["effective"]["model"], format!("model-{agent_id}"));
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "Check service lifecycle and negative constraints against the same persisted fleet"
)]
async fn workspace_owned_fleet_reuses_the_binding_and_enforces_schema_boundaries() {
    use owlspace_server::automation::{
        Caller, State,
        calendar::Timing,
        schedules::{ScheduleFields, Schedules},
    };

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let scope = f.scope;
    let other = additional_workspace(&f, "Other Workspace", DefaultAccess::Read).await;
    let machine = Uuid::new_v4();
    let installation = Uuid::new_v4();
    let agent = Uuid::new_v4();
    let mut request = ManagedAgentRegistration {
        scope,
        machine_id: machine,
        agent: AgentRegistrationRequest {
            agent_id: agent,
            name: "  Managed peer  ".into(),
            permissions: vec![AgentPermission::Read, AgentPermission::Write],
        },
        delivery_purposes: vec![DeliveryPurpose::Work],
    };
    let mut tx = f.auth.begin().await.unwrap();
    let _ = f
        .auth
        .register_workspace_machine(
            &mut tx,
            f.caller,
            scope,
            machine,
            installation,
            "Shared Machine",
        )
        .await
        .unwrap();
    let _ = f
        .auth
        .register_workspace_machine(
            &mut tx,
            f.caller,
            scope,
            machine,
            installation,
            "Shared Machine",
        )
        .await
        .unwrap();
    assert!(matches!(
        f.auth
            .register_workspace_agent(&mut tx, f.caller, &request)
            .await,
        Err(AuthError::Invalid)
    ));
    request.delivery_purposes = vec![DeliveryPurpose::Attention, DeliveryPurpose::Automation];
    let _ = f
        .auth
        .register_workspace_agent(&mut tx, f.caller, &request)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let mut tx = f.auth.begin().await.unwrap();
    assert!(
        f.auth
            .attach_workspace_machine(&mut tx, f.caller, other, machine)
            .await
            .is_err()
    );
    tx.rollback().await.unwrap();
    let schedules = Schedules::new(&f.auth);
    let caller = Caller::Human(f.caller);
    let schedule = schedules
        .create(
            scope,
            caller,
            &ScheduleFields {
                name: "Managed heartbeat".into(),
                timing: Timing::Once {
                    once_at: OffsetDateTime::now_utc() + time::Duration::hours(2),
                },
                timezone: "UTC".into(),
                prompt: "Check pending work".into(),
                board_id: None,
                card_id: None,
                target_agent_ids: vec![agent],
                failure_limit: 3,
            },
            "managed-heartbeat-create",
        )
        .await
        .unwrap();
    let mut tx = f.auth.begin().await.unwrap();
    let pause = schedules
        .pause_in(&mut tx, scope, caller, schedule, "managed-heartbeat-pause")
        .await
        .unwrap();
    assert_eq!(pause.revision().revision, schedule.revision + 1);
    tx.rollback().await.unwrap();
    let active = schedules.list(scope, caller).await.unwrap();
    assert_eq!(active[0].state, State::Active);
    assert_eq!(active[0].revision, schedule.revision);

    let mut tx = f.auth.begin().await.unwrap();
    let pause = schedules
        .pause_in(&mut tx, scope, caller, schedule, "managed-heartbeat-pause")
        .await
        .unwrap();
    let _ = f
        .auth
        .rename_managed_agent(&mut tx, f.caller, scope, machine, agent, "  Renamed peer  ")
        .await
        .unwrap();
    sqlx::query(
        "DELETE FROM group_principals WHERE (organization_id,workspace_id,principal_id)=($1,$2,$3)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(agent)
    .execute(&mut *tx)
    .await
    .unwrap();
    let _ = f
        .auth
        .set_workspace_agent_enabled(&mut tx, f.caller, scope, machine, agent, false)
        .await
        .unwrap();
    let _ = f
        .auth
        .set_workspace_machine_enabled(&mut tx, f.caller, scope, machine, false)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    pause.publish(&f.auth);
    let paused = schedules.list(scope, caller).await.unwrap();
    assert_eq!(paused[0].state, State::Paused);
    assert_eq!(paused[0].revision, schedule.revision + 1);
    assert!(paused[0].next_run_at.is_none());

    let detached = sqlx::query("INSERT INTO workspace_machines (organization_id,workspace_id,machine_id,ownership_mode,detached_at)
        VALUES ($1,$2,$3,'workspace_shared',clock_timestamp())")
        .bind(scope.organization_id).bind(other.workspace_id).bind(machine).execute(&pool).await.unwrap_err();
    assert_eq!(
        detached.as_database_error().unwrap().code().as_deref(),
        Some("23505")
    );
    let bearer = sqlx::query("INSERT INTO agent_credentials (id,organization_id,workspace_id,agent_id,verifier,credential_version)
        VALUES (gen_random_uuid(),$1,$2,$3,decode(repeat('00',32),'hex'),1)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(agent).execute(&pool).await.unwrap_err();
    assert_eq!(
        bearer.as_database_error().unwrap().code().as_deref(),
        Some("23503")
    );
    let owner = sqlx::query(
        "UPDATE agents SET owner_account_id=$4 WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(agent)
    .bind(f.caller.account_id)
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        owner.as_database_error().unwrap().code().as_deref(),
        Some("23514")
    );

    let mut tx = f.auth.begin().await.unwrap();
    let _ = f
        .auth
        .set_workspace_machine_enabled(&mut tx, f.caller, scope, machine, true)
        .await
        .unwrap();
    let _ = f
        .auth
        .set_workspace_agent_enabled(&mut tx, f.caller, scope, machine, agent, true)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let current: (String, Option<Uuid>, bool, bool) = sqlx::query_as("SELECT a.name,a.owner_account_id,a.disabled_at IS NULL,
        EXISTS (SELECT 1 FROM group_principals p WHERE (p.organization_id,p.workspace_id,p.principal_id)=(a.organization_id,a.workspace_id,a.id))
        FROM agents a WHERE (a.organization_id,a.workspace_id,a.id)=($1,$2,$3) AND a.removed_at IS NULL")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(agent).fetch_one(&pool).await.unwrap();
    assert_eq!(current, ("Renamed peer".into(), None, true, false));
}

#[tokio::test]
async fn workspace_owned_read_only_agent_can_open_dm_while_enabled() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let scope = f.scope;
    let machine = Uuid::new_v4();
    let agent = Uuid::new_v4();
    let mut tx = f.auth.begin().await.unwrap();
    let _ = f
        .auth
        .register_workspace_machine(
            &mut tx,
            f.caller,
            scope,
            machine,
            Uuid::new_v4(),
            "Shared DM Machine",
        )
        .await
        .unwrap();
    let _ = f
        .auth
        .register_workspace_agent(
            &mut tx,
            f.caller,
            &ManagedAgentRegistration {
                scope,
                machine_id: machine,
                agent: AgentRegistrationRequest {
                    agent_id: agent,
                    name: "Shared DM Agent".into(),
                    permissions: vec![AgentPermission::Read],
                },
                delivery_purposes: vec![DeliveryPurpose::Attention],
            },
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let registration = format!("{}/agents/{agent}", binding(scope, machine));
    for enabled in [false, true] {
        let mut tx = f.auth.begin().await.unwrap();
        let _ = f
            .auth
            .set_workspace_agent_enabled(&mut tx, f.caller, scope, machine, agent, enabled)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let detail = browser_fleet_get(&f, &registration, &f.owner, S::OK).await;
        let grouped =
            browser_fleet_get(&f, &format!("{}/agents", ws(scope)), &f.owner, S::OK).await;
        assert_eq!(grouped[0]["agents"], json!([detail]));
        assert_eq!(detail["credential_active"], enabled);
        assert_eq!(detail["owner_can_write"], false);
        assert_eq!(detail["dm_eligible"], enabled);
        expect_agent_dm(&f, scope, agent, if enabled { S::OK } else { S::FORBIDDEN }).await;
    }
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "Run registration, rename, and enable against the same pre-policy fleet"
)]
async fn prospective_name_policy_rejects_normalized_collisions_without_migrating_old_duplicates() {
    use owlspace_server::authority::{AuthorityFuture, AuthorityLimits, QuotaPolicy};
    use owlspace_types::fleet::OwnershipMode;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    struct Names(Arc<AtomicBool>);
    impl QuotaPolicy for Names {
        fn limits<'a>(
            &'a self,
            _: &'a mut sqlx::PgConnection,
            _: Uuid,
        ) -> AuthorityFuture<'a, AuthorityLimits> {
            Box::pin(std::future::ready(Ok(AuthorityLimits::default())))
        }

        fn check_agent_name<'a>(
            &'a self,
            db: &'a mut sqlx::PgConnection,
            scope: WorkspaceScope,
            agent_id: Uuid,
            mode: OwnershipMode,
            name: &'a str,
        ) -> AuthorityFuture<'a, ()> {
            Box::pin(async move {
                assert_eq!(mode, OwnershipMode::WorkspaceShared);
                if !self.0.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let names: Vec<String> = sqlx::query_scalar(
                    "SELECT name FROM agents WHERE (organization_id,workspace_id)=($1,$2) AND id<>$3",
                ).bind(scope.organization_id).bind(scope.workspace_id).bind(agent_id).fetch_all(db).await?;
                if names
                    .iter()
                    .any(|existing| unicase::UniCase::new(existing.trim()).to_folded_case() == name)
                {
                    return Err(AuthorityError::Invalid("Agent name already exists"));
                }
                Ok(())
            })
        }
    }

    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let enabled = Arc::new(AtomicBool::new(false));
    let f = fixture_from_builder(
        owlspace_server::ServerBuilder::single_organization(ServerConfig {
            mode: ServerMode::Core,
            database_url: Some(secret(url)),
            auth_local_signup_enabled: true,
            bootstrap_admin_email: Some("owner@example.test".into()),
            bootstrap_admin_password: Some(secret(PASSWORD)),
            internal_shared_secret: Some(secret(MAINTENANCE_KEY)),
            ..ServerConfig::default()
        })
        .with_quota_policy(Names(enabled.clone())),
        &pool,
    )
    .await;
    let machine = Uuid::new_v4();
    let (first, second, candidate) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let input = |agent_id, name: &str| ManagedAgentRegistration {
        scope: f.scope,
        machine_id: machine,
        agent: AgentRegistrationRequest {
            agent_id,
            name: name.into(),
            permissions: vec![AgentPermission::Read],
        },
        delivery_purposes: vec![DeliveryPurpose::Attention],
    };
    let mut tx = f.auth.begin().await.unwrap();
    let _ = f
        .auth
        .register_workspace_machine(
            &mut tx,
            f.caller,
            f.scope,
            machine,
            Uuid::new_v4(),
            "Policy machine",
        )
        .await
        .unwrap();
    for id in [first, second] {
        let _ = f
            .auth
            .register_workspace_agent(&mut tx, f.caller, &input(id, "Straße"))
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    enabled.store(true, Ordering::Relaxed);
    let mut tx = f.auth.begin().await.unwrap();
    assert!(
        f.auth
            .register_workspace_agent(&mut tx, f.caller, &input(candidate, "  STRASSE  "))
            .await
            .is_err()
    );
    let _ = f
        .auth
        .register_workspace_agent(&mut tx, f.caller, &input(candidate, "different"))
        .await
        .unwrap();
    assert!(
        f.auth
            .rename_managed_agent(&mut tx, f.caller, f.scope, machine, candidate, "sTRAsse")
            .await
            .is_err()
    );
    let _ = f
        .auth
        .set_workspace_agent_enabled(&mut tx, f.caller, f.scope, machine, candidate, false)
        .await
        .unwrap();
    let _ = f
        .auth
        .set_workspace_agent_enabled(&mut tx, f.caller, f.scope, machine, candidate, true)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let names: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM agents WHERE machine_id=$1 AND disabled_at IS NULL ORDER BY id",
    )
    .bind(machine)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        names
            .iter()
            .filter(|name| name.as_str() == "Straße")
            .count(),
        2
    );
    assert!(names.iter().any(|name| name == "different"));
}
