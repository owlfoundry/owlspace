use std::sync::{Arc, Mutex, OnceLock};

use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode as S, header},
};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use owlspace_server::{
    ServerBuilder, ServerConfig, ServerMode,
    auth::AuthError,
    authority::{HumanCaller, WorkspaceAction, WorkspaceScope},
    channels::{
        self, ChannelFields, Channels, Command, Content, Kind, Participant, PostingPolicy, Role,
    },
    cloud_agents::{
        ApprovalResumeReceipt, CloudAgentDriver, CloudBindingVerification, CloudDriverCapabilities,
        CloudDriverError, CloudDriverFuture, CloudSubmitReceipt, CloudTurnSubmit,
        DecryptedCloudConnection, PendingApprovals, RemoteContextRef, RemoteRunHandle,
        RemoteRunObservation, StopDisposition, SubmissionMode,
    },
    dispatch::{
        AttemptFence, Availability, DeliveryTransport, ExecutionTarget, ExecutorFuture,
        ManagedAgentExecutor, ManagedClaim, Offer, TransportDisposition,
    },
    kanban::Category,
};
use owlspace_types::cloud_agents::{CloudAgentBinding, CloudProviderCatalog, CloudProviderKind};
use ring::hmac;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;
use tower::ServiceExt;
use uuid::Uuid;

use crate::{
    cloud_runtime::{Fake, dispatch_card, to_state},
    common::{
        self,
        auth::{
            BROWSER, Browser, ORIGIN, PASSWORD, call, expect, login, registration, request, secret,
            session,
        },
    },
    kanban::{Fixture, human, rev},
};

pub(super) struct Catalogs {
    pub(super) verifies: bool,
    pub(super) kind: CloudProviderKind,
}

impl CloudAgentDriver for Catalogs {
    fn provider_kind(&self) -> CloudProviderKind {
        self.kind
    }
    fn capabilities(&self) -> CloudDriverCapabilities {
        CloudDriverCapabilities::default()
    }
    fn check_health<'a>(
        &'a self,
        _: &'a DecryptedCloudConnection,
    ) -> ExecutorFuture<'a, Availability> {
        Box::pin(async {
            Availability::Unavailable(owlspace_server::dispatch::UnavailableReason::Offline)
        })
    }
    fn submit_turn<'a>(
        &'a self,
        _: &'a DecryptedCloudConnection,
        _: Option<&'a RemoteContextRef>,
        _: CloudTurnSubmit<'a>,
    ) -> CloudDriverFuture<'a, CloudSubmitReceipt> {
        unreachable!()
    }
    fn observe_run<'a>(
        &'a self,
        _: &'a DecryptedCloudConnection,
        _: &'a RemoteRunHandle,
    ) -> CloudDriverFuture<'a, RemoteRunObservation> {
        unreachable!()
    }
    fn approve_pending<'a>(
        &'a self,
        _: &'a DecryptedCloudConnection,
        _: &'a RemoteRunHandle,
        _: &'a PendingApprovals,
        _: SubmissionMode,
    ) -> CloudDriverFuture<'a, ApprovalResumeReceipt> {
        unreachable!()
    }
    fn request_stop<'a>(
        &'a self,
        _: &'a DecryptedCloudConnection,
        _: &'a RemoteRunHandle,
    ) -> CloudDriverFuture<'a, StopDisposition> {
        unreachable!()
    }

    fn discover_catalog<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
    ) -> CloudDriverFuture<'a, CloudProviderCatalog> {
        assert_eq!(connection.api_key.expose(), "secret-provider-key");
        let data = match connection.provider_kind {
            CloudProviderKind::A13nService => json!({"provider_kind":"a13n_service",
                "agents":[{"id":"a13n_agent","name":"Agent","description":null,
                    "revisions":[{"id":"rev1","name":null}]}],
                "environments":[{"id":"env1","name":"Environment"}],
                "environment_templates":[{"id":"envtpl1","name":"Template"}],
                "browsers":[{"id":"browser1","name":"Browser"}],
                "memories":[{"id":"memory1","name":"Memory"}],
                "connections":[{"id":"connection1","name":"MCP connection"}]}),
            CloudProviderKind::AnthropicManaged => json!({"provider_kind":"anthropic_managed",
                "agents":[{"id":"anthropic_agent","name":"Agent","description":null,"versions":[1,2]}],
                "environments":[{"id":"env1","name":"Environment","kind":"cloud","networking":{"mode":"limited","allowed_hosts":["example.test"],"allow_package_managers":false},"packages":{"apt":[],"npm":[],"pip":[]}}],
                "vaults":[{"id":"vault1","name":"Vault"}]}),
            CloudProviderKind::OpenaiAgents => json!({"provider_kind":"openai_agents",
                "agents":[{"id":"openai_agent","name":null}],
                "environment_templates":[{"id":"envtpl1","name":"Template"}],
                "vaults":[{"id":"vault1","name":"Vault"}]}),
        };
        Box::pin(async move { Ok(serde_json::from_value(data).unwrap()) })
    }

    fn verify_binding<'a>(
        &'a self,
        _: &'a DecryptedCloudConnection,
        _: &'a CloudAgentBinding,
        input: CloudBindingVerification<'a>,
    ) -> CloudDriverFuture<'a, ()> {
        assert_eq!(input.mcp_url, format!("{ORIGIN}/api/mcp"));
        assert!(!input.agent_id.is_nil());
        Box::pin(async {
            if self.verifies {
                Ok(())
            } else {
                Err(CloudDriverError::Rejected)
            }
        })
    }
}

struct Executor(Arc<Mutex<Vec<(Offer, ManagedClaim)>>>);

impl ManagedAgentExecutor for Executor {
    fn handles_machine(&self, _: WorkspaceScope, _: Uuid) -> bool {
        true
    }
    fn check_availability(&self, _: ExecutionTarget) -> ExecutorFuture<'_, Availability> {
        Box::pin(async { Availability::Available })
    }
    fn deliver(&self, offer: Offer, claim: ManagedClaim) -> ExecutorFuture<'_, DeliveryTransport> {
        Box::pin(async move {
            assert_eq!(
                claim.receipt().await.unwrap(),
                TransportDisposition::Accepted
            );
            self.0.lock().unwrap().push((offer, claim));
            DeliveryTransport::Delivered
        })
    }
}

pub(super) async fn fixture(
    url: &str,
    pool: &PgPool,
    configure: impl FnOnce(ServerBuilder) -> ServerBuilder,
) -> (Fixture, Browser) {
    let slot = Arc::new(OnceLock::new());
    let capture = slot.clone();
    let built = configure(ServerBuilder::single_organization(ServerConfig {
        mode: ServerMode::Core,
        gateway_url: Some(common::refused_http_url()),
        database_url: Some(secret(url)),
        auth_local_signup_enabled: true,
        bootstrap_admin_email: Some("cloud-owner@example.test".into()),
        bootstrap_admin_password: Some(secret(PASSWORD)),
        internal_shared_secret: Some(secret("internal-cloud-agent-integration")),
        webhook_encryption_key: Some(secret(URL_SAFE_NO_PAD.encode([42; 32]))),
        ..ServerConfig::default()
    }))
    .with_extension_routes(move |extension| {
        let auth = extension.auth;
        assert!(capture.set(auth).is_ok());
        Router::new()
    })
    .build_server()
    .await
    .unwrap();
    let (organization_id, workspace_id) =
        sqlx::query_as("SELECT id,default_workspace_id FROM organizations WHERE kind='fixed'")
            .fetch_one(pool)
            .await
            .unwrap();
    let (browser, owner) = login(&built.router, "cloud-owner@example.test", PASSWORD).await;
    (
        Fixture {
            app: built.router,
            jobs: built.jobs.unwrap(),
            pool: pool.clone(),
            auth: slot.get().unwrap().clone(),
            scope: WorkspaceScope {
                organization_id,
                workspace_id,
            },
            owner: field(&owner, "account_id"),
        },
        browser,
    )
}

pub(super) fn org(f: &Fixture) -> String {
    format!("{BROWSER}/organizations/{}", f.scope.organization_id)
}
fn workspace(f: &Fixture) -> String {
    format!("{}/workspaces/{}", org(f), f.scope.workspace_id)
}
fn field(body: &Value, field: &str) -> Uuid {
    serde_json::from_value(body[field].clone()).unwrap()
}

fn connection_input(f: &Fixture, provider: &str) -> Value {
    let base = (provider == "a13n_service").then_some("http://localhost:8123/");
    json!({"provider_kind":provider,"base_url":base,"name":"Cloud provider","api_key":"secret-provider-key","workspace_ids":[f.scope.workspace_id]})
}

async fn connection(f: &Fixture, owner: &Browser, provider: &str) -> Uuid {
    let created = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{}/cloud/connections", org(f)),
            connection_input(f, provider),
            Some(owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    assert!(!created.to_string().contains("secret-provider-key"));
    assert_eq!(created["provider_kind"], provider);
    field(&created, "machine_id")
}

async fn agent(f: &Fixture, owner: &Browser, machine: Uuid) -> (Uuid, String) {
    let uri = format!("{}/cloud/agents", workspace(f));
    let id = Uuid::new_v4();
    let input = json!({"machine_id":machine,"agent_id":id,"name":"Cloud Agent","permissions":["read","write","dispatch"]});
    let response = call(&f.app, Method::POST, &uri, input.clone(), Some(owner)).await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let issued = expect(response, S::CREATED).await;
    assert_eq!(field(&issued, "agent_id"), id);
    assert_eq!(issued["mcp_url"], format!("{ORIGIN}/api/mcp"));
    let credential = issued["credential"].as_str().unwrap().to_owned();
    assert!(credential.starts_with("owls_agent_"));
    let repeated = expect(
        call(&f.app, Method::POST, &uri, input, Some(owner)).await,
        S::CONFLICT,
    )
    .await;
    assert!(repeated.get("credential").is_none());
    (id, credential)
}

async fn refresh(f: &Fixture, owner: &Browser, machine: Uuid) -> Value {
    expect(
        call(
            &f.app,
            Method::POST,
            &format!("{}/cloud/refresh/{machine}", org(f)),
            Value::Null,
            Some(owner),
        )
        .await,
        S::OK,
    )
    .await
}

fn bind_path(f: &Fixture, target: Uuid) -> String {
    format!("{}/cloud/binding/{target}", workspace(f))
}

pub(super) fn a13n_binding() -> Value {
    json!({"binding":{"provider_kind":"a13n_service","remote_agent_id":"a13n_agent","environment":{"mode":"agent_default"}}})
}

async fn active(f: &Fixture, credential: &str) -> bool {
    let mut tx = f.auth.begin_read().await.unwrap();
    match f
        .auth
        .authorize_agent(&mut tx, credential, f.scope, WorkspaceAction::Read)
        .await
    {
        Ok(_) => true,
        Err(AuthError::Unauthorized) => false,
        Err(error) => panic!("unexpected credential result: {error}"),
    }
}

async fn insert_run(f: &Fixture, machine: Uuid, agent: Uuid, delivery: Uuid, attempt: i64) {
    sqlx::query("INSERT INTO cloud_delivery_runs (organization_id,workspace_id,delivery_id,attempt_generation,machine_id,agent_id,binding_revision,submission_key,state,next_poll_at)
       VALUES ($1,$2,$3,$4,$5,$6,1,$3::uuid::text,'running',statement_timestamp()+interval '1 hour')")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(delivery).bind(attempt).bind(machine).bind(agent).execute(&f.pool).await.unwrap();
}

async fn stop_requested(f: &Fixture, id: Uuid) -> Option<OffsetDateTime> {
    sqlx::query_scalar("SELECT stop_requested_at FROM cloud_delivery_runs WHERE delivery_id=$1")
        .bind(id)
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

async fn add_workspace(f: &Fixture, owner: &Browser, name: &str, access: &str) -> Uuid {
    let row = expect(
        call(
            &f.app,
            Method::POST,
            &format!("{}/workspaces", org(f)),
            json!({"name":name,"default_access":access}),
            Some(owner),
        )
        .await,
        S::CREATED,
    )
    .await;
    field(&row, "workspace_id")
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "Exercise the complete scope lifecycle and its visibility in one fixture"
)]
async fn shared_cloud_machine_transitions_and_inheritance_preserve_workspace_privacy() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |b| b).await;
    let private = add_workspace(&f, &owner, "Private", "none").await;
    let root = format!("{}/cloud/connections", org(&f));
    let mut input = connection_input(&f, "a13n_service");
    input["workspace_scope"] = json!("all_workspaces");
    let error = expect(
        call(&f.app, Method::POST, &root, input.clone(), Some(&owner)).await,
        S::BAD_REQUEST,
    )
    .await;
    assert_eq!(error["code"], "invalid_input");
    input["workspace_ids"] = json!([]);
    let shared = expect(
        call(&f.app, Method::POST, &root, input, Some(&owner)).await,
        S::CREATED,
    )
    .await;
    let shared_id = field(&shared, "machine_id");
    let selected_id = connection(&f, &owner, "a13n_service").await;
    let mut initial = vec![private, f.scope.workspace_id];
    initial.sort_unstable();
    assert_eq!(shared["workspace_ids"], json!(initial));
    let selected_route = format!("{root}/{selected_id}");
    let old_binding = format!("{}/machines/{shared_id}", workspace(&f));
    expect(
        call(
            &f.app,
            Method::DELETE,
            &old_binding,
            Value::Null,
            Some(&owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let future = add_workspace(&f, &owner, "Future", "none").await;
    let list = || call(&f.app, Method::GET, &root, Value::Null, Some(&owner));
    let rows = expect(list().await, S::OK).await;
    let mut other = vec![private, future];
    other.sort_unstable();
    let shared = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|r| field(r, "machine_id") == shared_id)
        .unwrap();
    let selected = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|r| field(r, "machine_id") == selected_id)
        .unwrap();
    assert_eq!(shared["workspace_scope"], "all_workspaces");
    assert_eq!(shared["workspace_ids"], json!(other));
    assert_eq!(selected["workspace_ids"], json!([f.scope.workspace_id]));
    expect(
        call(&f.app, Method::PUT, &old_binding, Value::Null, Some(&owner)).await,
        S::NO_CONTENT,
    )
    .await;

    let scope = |value: &'static str| json!({"workspace_scope":value});
    let selected_binding = format!("{}/machines/{selected_id}", workspace(&f));
    expect(
        call(
            &f.app,
            Method::DELETE,
            &selected_binding,
            Value::Null,
            Some(&owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let promoted = expect(
        call(
            &f.app,
            Method::PATCH,
            &selected_route,
            scope("all_workspaces"),
            Some(&owner),
        )
        .await,
        S::OK,
    )
    .await;
    let mut current = vec![private, future, f.scope.workspace_id];
    current.sort_unstable();
    assert_eq!(promoted["workspace_ids"], json!(current));
    let demoted = expect(
        call(
            &f.app,
            Method::PATCH,
            &selected_route,
            scope("selected_workspaces"),
            Some(&owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(demoted["workspace_ids"], promoted["workspace_ids"]);
    let later = add_workspace(&f, &owner, "Later", "none").await;
    let rows = expect(list().await, S::OK).await;
    let find = |id| {
        rows.as_array()
            .unwrap()
            .iter()
            .find(|r| field(r, "machine_id") == id)
            .unwrap()
    };
    assert!(
        find(shared_id)["workspace_ids"]
            .as_array()
            .unwrap()
            .contains(&json!(later))
    );
    assert!(
        !find(selected_id)["workspace_ids"]
            .as_array()
            .unwrap()
            .contains(&json!(later))
    );

    let (member, user) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("cloud-workspace-member@example.test"),
            None,
        )
        .await,
    )
    .await;
    let members = format!(
        "{}/memberships/{}",
        workspace(&f),
        field(&user, "account_id")
    );
    expect(
        call(
            &f.app,
            Method::PUT,
            &members,
            json!({"role":"member"}),
            Some(&owner),
        )
        .await,
        S::NO_CONTENT,
    )
    .await;
    let visible = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{}/machines", workspace(&f)),
            Value::Null,
            Some(&member),
        )
        .await,
        S::OK,
    )
    .await;
    let row = visible
        .as_array()
        .unwrap()
        .iter()
        .find(|r| field(r, "machine_id") == shared_id)
        .unwrap();
    assert_eq!(row["workspace_ids"], json!([f.scope.workspace_id]));
    let binding = expect(
        call(
            &f.app,
            Method::GET,
            &old_binding,
            Value::Null,
            Some(&member),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(binding["provider_kind"], "a13n_service");
    assert_eq!(binding["workspace_scope"], "all_workspaces");
    assert!(binding.get("workspace_ids").is_none() && binding.get("base_url").is_none());
    expect(
        call(&f.app, Method::GET, &root, Value::Null, Some(&member)).await,
        S::FORBIDDEN,
    )
    .await;
}

#[tokio::test]
async fn cloud_registration_is_carrierless_and_api_key_cannot_follow_origin_or_scope() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, std::convert::identity).await;
    let path = format!("{}/cloud/connections", org(&f));
    expect(
        call(&f.app, Method::GET, &path, Value::Null, None).await,
        S::UNAUTHORIZED,
    )
    .await;
    expect(
        request(
            &f.app,
            Method::POST,
            &path,
            connection_input(&f, "a13n_service"),
            Some(&owner),
            "https://wrong.example",
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let machine = connection(&f, &owner, "a13n_service").await;
    let records = expect(
        call(&f.app, Method::GET, &path, Value::Null, Some(&owner)).await,
        S::OK,
    )
    .await;
    assert_eq!(records[0]["base_url"], "http://localhost:8123");
    assert_eq!(records[0]["api_key_configured"], true);
    let (kind, mint_count, encrypted): (String,i64,Vec<u8>) = sqlx::query_as("SELECT m.kind,(SELECT count(*) FROM machine_credentials WHERE machine_id=$1),c.encrypted_api_key
         FROM machines m JOIN cloud_service_connections c ON (m.organization_id,m.id)=(c.organization_id,c.machine_id) WHERE m.id=$1")
        .bind(machine).fetch_one(&pool).await.unwrap();
    assert_eq!((kind.as_str(), mint_count), ("managed_service", 0));
    assert!(
        !encrypted
            .windows(b"secret-provider-key".len())
            .any(|window| window == b"secret-provider-key")
    );
    let recovery = format!("{}/machine-enrollments", org(&f));
    expect(
        call(
            &f.app,
            Method::POST,
            &recovery,
            json!({"kind":"managed_service","recovery_machine_id":machine}),
            Some(&owner),
        )
        .await,
        S::CONFLICT,
    )
    .await;
    let path = format!("{path}/{machine}");
    for input in [
        json!({"base_url":"https://new.example.test"}),
        json!({"external_scope_id":"different"}),
        json!({"base_url":"https://new.example.test","api_key":"secret-provider-key"}),
    ] {
        expect(
            call(&f.app, Method::PATCH, &path, input, Some(&owner)).await,
            S::BAD_REQUEST,
        )
        .await;
    }
    let updated = expect(call(&f.app,Method::PATCH,&path,json!({"base_url":"https://new.example.test/","external_scope_id":"new","api_key":"new-provider-key"}),Some(&owner)).await,S::OK).await;
    assert_eq!(updated["base_url"], "https://new.example.test");
    assert_eq!(updated["external_scope_id"], "new");
    let (id, credential) = agent(&f, &owner, machine).await;
    assert!(active(&f, &credential).await);
    let binding = expect(
        call(
            &f.app,
            Method::GET,
            &bind_path(&f, id),
            Value::Null,
            Some(&owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert!(binding["binding"].is_null());
    let purposes: Vec<String> =
        sqlx::query_scalar("SELECT delivery_purposes FROM agents WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(purposes, Vec::<String>::new());
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "Exercise the same binding lifecycle across all providers"
)]
async fn cloud_bindings_are_typed_verified_and_revoked_across_providers() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder
            .with_cloud_agent_driver(Catalogs {
                verifies: true,
                kind: CloudProviderKind::A13nService,
            })
            .with_cloud_agent_driver(Catalogs {
                verifies: true,
                kind: CloudProviderKind::AnthropicManaged,
            })
            .with_cloud_agent_driver(Catalogs {
                verifies: true,
                kind: CloudProviderKind::OpenaiAgents,
            })
    })
    .await;
    for (provider, wrong, correct) in [
        (
            "a13n_service",
            json!({"binding":{"provider_kind":"a13n_service","remote_agent_id":"a13n_agent","revision_id":"unknown","environment":{"mode":"run_fresh","template_id":"envtpl1"}}}),
            json!({"binding":{"provider_kind":"a13n_service","remote_agent_id":"a13n_agent","revision_id":"rev1","environment":{"mode":"run_fresh","template_id":"envtpl1"},"extra_environment_mounts":[{"name":"data","environment_id":"env1"}],"browser_ids":["browser1"],"memory_mounts":[{"name":"memory","memory_id":"memory1","access":"read"}]}}),
        ),
        (
            "anthropic_managed",
            json!({"binding":{"provider_kind":"anthropic_managed","remote_agent_id":"anthropic_agent","environment_id":"unknown"}}),
            json!({"binding":{"provider_kind":"anthropic_managed","remote_agent_id":"anthropic_agent","version":2,"environment_id":"env1","vault_ids":["vault1"],"resources":[{"type":"file","file_id":"file_abc"}]}}),
        ),
        (
            "openai_agents",
            json!({"binding":{"provider_kind":"openai_agents","remote_agent_id":"openai_agent","environment":{"type":"template","environment_template_id":"unknown"}}}),
            json!({"binding":{"provider_kind":"openai_agents","remote_agent_id":"openai_agent","environment":{"type":"template","environment_template_id":"envtpl1","override":{"container_size":"small"}},"vault_ids":["vault1"]}}),
        ),
    ] {
        let machine = connection(&f, &owner, provider).await;
        let (id, credential) = agent(&f, &owner, machine).await;
        let uri = bind_path(&f, id);
        expect(
            call(&f.app, Method::PUT, &uri, correct.clone(), Some(&owner)).await,
            S::CONFLICT,
        )
        .await;
        let catalog = refresh(&f, &owner, machine).await;
        assert_eq!(catalog["catalog"]["provider_kind"], provider);
        assert!(!catalog.to_string().contains("secret-provider-key"));
        if provider == "openai_agents" {
            assert_eq!(catalog["catalog"]["agents"][0]["name"], Value::Null);
            assert!(catalog["catalog"]["agents"][0].get("description").is_none());
        }
        if provider == "anthropic_managed" {
            let no_environment = json!({"binding":{"provider_kind":"anthropic_managed","remote_agent_id":"anthropic_agent"}});
            expect(
                call(&f.app, Method::PUT, &uri, no_environment, Some(&owner)).await,
                S::UNPROCESSABLE_ENTITY,
            )
            .await;
            expect(
                call(&f.app, Method::PUT, &uri, a13n_binding(), Some(&owner)).await,
                S::BAD_REQUEST,
            )
            .await;
        }
        expect(
            call(&f.app, Method::PUT, &uri, wrong, Some(&owner)).await,
            S::BAD_REQUEST,
        )
        .await;
        let bound = expect(
            call(&f.app, Method::PUT, &uri, correct.clone(), Some(&owner)).await,
            S::OK,
        )
        .await;
        assert_eq!(bound["binding_revision"], 1);
        assert_eq!(bound["auto_approve"], true);
        assert!(bound["verified_at"].is_string());
        let mut edited = correct;
        edited["auto_approve"] = Value::Bool(false);
        let bound = expect(
            call(&f.app, Method::PUT, &uri, edited, Some(&owner)).await,
            S::OK,
        )
        .await;
        assert_eq!(bound["binding_revision"], 2);
        assert_eq!(bound["auto_approve"], false);
        assert!(bound.get("credential").is_none());
        assert!(active(&f, &credential).await);
        let capabilities: Vec<String> =
            sqlx::query_scalar("SELECT delivery_purposes FROM agents WHERE id=$1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(capabilities, ["work", "attention", "automation"]);
        let run = Uuid::new_v4();
        insert_run(&f, machine, id, run, 1).await;
        if provider == "openai_agents" {
            expect(
                call(
                    &f.app,
                    Method::DELETE,
                    &format!("{}/cloud/connections/{machine}", org(&f)),
                    Value::Null,
                    Some(&owner),
                )
                .await,
                S::NO_CONTENT,
            )
            .await;
        } else {
            expect(
                call(&f.app, Method::DELETE, &uri, Value::Null, Some(&owner)).await,
                S::NO_CONTENT,
            )
            .await;
            let unbound = expect(
                call(&f.app, Method::GET, &uri, Value::Null, Some(&owner)).await,
                S::OK,
            )
            .await;
            assert!(unbound["binding"].is_null());
        }
        assert!(!active(&f, &credential).await);
        assert!(stop_requested(&f, run).await.is_some());
        let capabilities: Vec<String> =
            sqlx::query_scalar("SELECT delivery_purposes FROM agents WHERE id=$1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(capabilities, Vec::<String>::new());
    }
}

#[tokio::test]
async fn cloud_browser_rejects_nonowners_for_agent_registration_and_binding() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, std::convert::identity).await;
    let connections = format!("{}/cloud/connections", org(&f));
    let machine = connection(&f, &owner, "a13n_service").await;
    let (member, _) = session(
        call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/auth/signup"),
            registration("cloud-member@example.test"),
            None,
        )
        .await,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::GET,
            &connections,
            Value::Null,
            Some(&member),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    expect(
        call(
            &f.app,
            Method::POST,
            &connections,
            connection_input(&f, "a13n_service"),
            Some(&member),
        )
        .await,
        S::FORBIDDEN,
    )
    .await;
    let agents = format!("{}/cloud/agents", workspace(&f));
    let registration = json!({"machine_id":machine,"agent_id":Uuid::new_v4(),"name":"Cloud Agent","permissions":["read"]});
    expect(
        call(&f.app, Method::POST, &agents, registration, Some(&member)).await,
        S::FORBIDDEN,
    )
    .await;
    let (id, _) = agent(&f, &owner, machine).await;
    let binding = bind_path(&f, id);
    expect(
        call(&f.app, Method::PUT, &binding, a13n_binding(), Some(&member)).await,
        S::FORBIDDEN,
    )
    .await;
}

pub(super) async fn verified_agent(
    f: &Fixture,
    owner: &Browser,
    provider: &str,
    body: Value,
) -> (Uuid, Uuid, String) {
    let machine = connection(f, owner, provider).await;
    let (id, credential) = agent(f, owner, machine).await;
    refresh(f, owner, machine).await;
    expect(
        call(&f.app, Method::PUT, &bind_path(f, id), body, Some(owner)).await,
        S::OK,
    )
    .await;
    (machine, id, credential)
}

async fn workspace_agent_list(f: &Fixture, owner: &Browser) -> Value {
    expect(
        call(
            &f.app,
            Method::GET,
            &format!("{}/agents", workspace(f)),
            Value::Null,
            Some(owner),
        )
        .await,
        S::OK,
    )
    .await
}

#[tokio::test]
async fn workspace_cloud_agent_list_batches_sql_and_shares_connection_health() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    common::trace_core_queries(&pool).await;
    let fake = Fake::default();
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder.with_cloud_agent_driver(fake.clone())
    })
    .await;
    let (shared, busy, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    fake.take_health_checks();
    let (small, small_count) = common::query_count(workspace_agent_list(&f, &owner)).await;
    assert_eq!(small.as_array().unwrap().len(), 1);
    assert_eq!(small[0]["agents"][0]["presence"], "online");
    assert_eq!(fake.take_health_checks(), 1);
    assert!(
        small_count > 0,
        "PostgreSQL statement tracing must be active"
    );

    let (idle, _) = agent(&f, &owner, shared).await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &bind_path(&f, idle),
            a13n_binding(),
            Some(&owner),
        )
        .await,
        S::OK,
    )
    .await;
    let (unverified, _) = agent(&f, &owner, shared).await;
    let (other, other_idle, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let (_, delivery) = dispatch_card(&f, busy).await;
    to_state(&f, delivery, "submitting").await;
    fake.take_health_checks();

    let (large, large_count) = common::query_count(workspace_agent_list(&f, &owner)).await;
    assert_eq!(
        large_count, small_count,
        "fleet SQL count must not grow with Machines or Agents"
    );
    assert_eq!(
        fake.take_health_checks(),
        2,
        "probe each connected Machine once"
    );
    let groups = large.as_array().unwrap();
    assert_eq!(groups.len(), 2);
    for (machine, expected) in [
        (
            shared,
            vec![(busy, "busy"), (idle, "online"), (unverified, "offline")],
        ),
        (other, vec![(other_idle, "online")]),
    ] {
        let group = groups
            .iter()
            .find(|row| field(&row["machine"], "machine_id") == machine)
            .unwrap();
        let legacy = expect(
            call(
                &f.app,
                Method::GET,
                &format!("{}/machines/{machine}/agents", workspace(&f)),
                Value::Null,
                Some(&owner),
            )
            .await,
            S::OK,
        )
        .await;
        assert_eq!(group["agents"], legacy);
        let registrations = legacy.as_array().unwrap();
        assert_eq!(registrations.len(), expected.len());
        for (id, presence) in expected {
            let row = registrations
                .iter()
                .find(|row| field(row, "agent_id") == id)
                .unwrap();
            assert_eq!(row["presence"], presence);
        }
    }
}

#[tokio::test]
async fn cloud_key_only_change_disables_an_idle_binding() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder.with_cloud_agent_driver(Catalogs {
            verifies: true,
            kind: CloudProviderKind::OpenaiAgents,
        })
    })
    .await;
    let (machine, id, credential) = verified_agent(
        &f,
        &owner,
        "openai_agents",
        json!({"binding":{
            "provider_kind":"openai_agents", "remote_agent_id":"openai_agent"
        }}),
    )
    .await;
    let before: i64 = sqlx::query_scalar(
        "SELECT configuration_revision FROM cloud_service_connections WHERE machine_id=$1",
    )
    .bind(machine)
    .fetch_one(&pool)
    .await
    .unwrap();
    let connection = expect(
        call(
            &f.app,
            Method::PATCH,
            &format!("{}/cloud/connections/{machine}", org(&f)),
            json!({"api_key":"different-project-key"}),
            Some(&owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert_eq!(connection["base_url"], "https://api.openai.com");
    assert!(connection["external_scope_id"].is_null());
    assert!(connection["catalog_refreshed_at"].is_null());
    let binding = expect(
        call(
            &f.app,
            Method::GET,
            &bind_path(&f, id),
            Value::Null,
            Some(&owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert!(binding["binding"].is_null());
    assert!(binding["verified_at"].is_null());
    assert!(active(&f, &credential).await);
    let (purposes, revision): (Vec<String>, i64) = sqlx::query_as("SELECT a.delivery_purposes,c.configuration_revision
        FROM agents a JOIN cloud_service_connections c USING (organization_id,machine_id) WHERE a.id=$1 AND c.catalog_json IS NULL")
        .bind(id).fetch_one(&pool).await.unwrap();
    assert_eq!(purposes, Vec::<String>::new());
    assert_eq!(revision, before + 1);
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "Exercise the same verified connection before and after the run settles"
)]
async fn cloud_connection_retarget_invalidates_verification_but_preserves_the_credential() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder.with_cloud_agent_driver(Catalogs {
            verifies: true,
            kind: CloudProviderKind::A13nService,
        })
    })
    .await;
    let (machine, id, credential) =
        verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let binding = bind_path(&f, id);
    sqlx::query("INSERT INTO cloud_skill_mappings (organization_id,machine_id,provider_kind,content_digest,remote_id)
        VALUES ($1,$2,'a13n_service','digest','skill_from_old_tenant')")
        .bind(f.scope.organization_id).bind(machine).execute(&pool).await.unwrap();
    let run = Uuid::new_v4();
    insert_run(&f, machine, id, run, 1).await;
    let path = format!("{}/cloud/connections/{machine}", org(&f));
    let before = expect(
        call(&f.app, Method::GET, &binding, Value::Null, Some(&owner)).await,
        S::OK,
    )
    .await;
    let revision: i64 = sqlx::query_scalar(
        "SELECT configuration_revision FROM cloud_service_connections WHERE machine_id=$1",
    )
    .bind(machine)
    .fetch_one(&pool)
    .await
    .unwrap();
    for (key, status) in [
        ("different-provider-key", S::CONFLICT),
        ("secret-provider-key", S::OK),
    ] {
        expect(
            call(
                &f.app,
                Method::PATCH,
                &path,
                json!({"api_key": key}),
                Some(&owner),
            )
            .await,
            status,
        )
        .await;
    }
    let settings = json!({"base_url":"https://new.example.test","api_key":"new-provider-key"});
    expect(
        call(&f.app, Method::PATCH, &path, settings.clone(), Some(&owner)).await,
        S::CONFLICT,
    )
    .await;
    let after = expect(
        call(&f.app, Method::GET, &binding, Value::Null, Some(&owner)).await,
        S::OK,
    )
    .await;
    assert_eq!(after, before);
    assert!(after["verified_at"].is_string());
    let unchanged: (i64, bool) = sqlx::query_as(
        "SELECT configuration_revision,catalog_json IS NOT NULL
        FROM cloud_service_connections WHERE machine_id=$1",
    )
    .bind(machine)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(unchanged, (revision, true));
    assert!(stop_requested(&f, run).await.is_none());
    sqlx::query("UPDATE cloud_delivery_runs SET state='succeeded' WHERE delivery_id=$1")
        .bind(run)
        .execute(&pool)
        .await
        .unwrap();
    expect(
        call(&f.app, Method::PATCH, &path, settings, Some(&owner)).await,
        S::OK,
    )
    .await;
    let cache_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM cloud_skill_mappings WHERE machine_id=$1")
            .bind(machine)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(cache_count, 0);
    let unbound = expect(
        call(&f.app, Method::GET, &binding, Value::Null, Some(&owner)).await,
        S::OK,
    )
    .await;
    assert!(unbound["binding"].is_null());
    assert!(unbound["verified_at"].is_null());
    assert_eq!(unbound["binding_revision"], 1);
    assert!(active(&f, &credential).await);
    let purposes: Vec<String> =
        sqlx::query_scalar("SELECT delivery_purposes FROM agents WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(purposes, Vec::<String>::new());
    let catalog = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{}/cloud/catalog/{machine}", org(&f)),
            Value::Null,
            Some(&owner),
        )
        .await,
        S::OK,
    )
    .await;
    assert!(catalog["catalog"].is_null());
    assert!(stop_requested(&f, run).await.is_none());
}

#[tokio::test]
async fn cloud_channel_reset_keeps_claimed_turn_but_authorizer_revocation_stops_it() {
    assert_cloud_turn_stops_on_authority_loss(false).await;
}

#[tokio::test]
async fn account_suspension_supersedes_carrierless_turn_and_requests_stop() {
    assert_cloud_turn_stops_on_authority_loss(true).await;
}

#[expect(
    clippy::too_many_lines,
    reason = "Exercise multiple authority transitions on the same live turn"
)]
async fn assert_cloud_turn_stops_on_authority_loss(suspend_account: bool) {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder.with_cloud_agent_driver(Fake::default())
    })
    .await;
    let (_, target, _) = verified_agent(&f, &owner, "a13n_service", a13n_binding()).await;
    let (author, principal) = f.person("member", Some("member")).await;
    sqlx::query(
        "INSERT INTO group_principals (organization_id,workspace_id,group_id,principal_id)
        SELECT organization_id,workspace_id,id,$3 FROM groups
        WHERE (organization_id,workspace_id)=($1,$2) AND name='default'",
    )
    .bind(f.scope.organization_id)
    .bind(f.scope.workspace_id)
    .bind(principal.unwrap())
    .execute(&pool)
    .await
    .unwrap();
    let channels = Channels::new(&f.auth);
    let manager = channels::Caller::Human(HumanCaller {
        account_id: f.owner,
    });
    let channel = channels
        .create(
            f.scope,
            manager,
            Kind::Private,
            ChannelFields {
                default_response_agent_id: None,
                name: "Cloud turn".into(),
                topic: String::new(),
                instructions: String::new(),
                project_id: None,
                posting_policy: PostingPolicy::AllMembers,
                loop_guard_warning_override: None,
                loop_guard_hard_stop_override: None,
            },
        )
        .await
        .unwrap()
        .channel
        .unwrap();
    for participant in [Participant::Human(author), Participant::Agent(target)] {
        channels
            .apply(
                f.scope,
                manager,
                channel.id,
                Command::SetMember {
                    participant,
                    role: Role::Member,
                },
            )
            .await
            .unwrap();
    }
    let authorizer = channels::Caller::Human(HumanCaller { account_id: author });
    channels
        .apply(
            f.scope,
            authorizer,
            channel.id,
            Command::Append {
                expected_thread_epoch: channel.thread_epoch,
                content: Content {
                    body: "Cloud attention".into(),
                    mentioned_agent_ids: vec![target],
                    ..Content::default()
                },
            },
        )
        .await
        .unwrap();
    let delivery: Uuid = sqlx::query_scalar("SELECT id FROM deliveries WHERE channel_id=$1")
        .bind(channel.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    to_state(&f, delivery, "running").await;
    channels
        .apply(
            f.scope,
            manager,
            channel.id,
            Command::Reset {
                expected_thread_epoch: channel.thread_epoch,
            },
        )
        .await
        .unwrap();
    assert!(stop_requested(&f, delivery).await.is_none());
    if suspend_account {
        let response = call(
            &f.app,
            Method::POST,
            &format!("{BROWSER}/accounts/{author}/disable"),
            json!({"expected_revision":1}),
            Some(&owner),
        )
        .await;
        assert!(
            response
                .headers()
                .contains_key(owlspace_server::NEXT_WAKE_AT_HEADER)
        );
        expect(response, S::NO_CONTENT).await;
    } else {
        let result = channels
            .apply(
                f.scope,
                manager,
                channel.id,
                Command::RemoveMember(Participant::Human(author)),
            )
            .await
            .unwrap();
        assert!(result.next_wake_at.is_some());
    }
    assert!(stop_requested(&f, delivery).await.is_some());
    let state: String = sqlx::query_scalar("SELECT state FROM deliveries WHERE id=$1")
        .bind(delivery)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(state, "superseded");
}

#[tokio::test]
async fn cloud_remote_mcp_verification_failure_does_not_enable_dispatch() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder.with_cloud_agent_driver(Catalogs {
            verifies: false,
            kind: CloudProviderKind::A13nService,
        })
    })
    .await;
    let machine = connection(&f, &owner, "a13n_service").await;
    refresh(&f, &owner, machine).await;
    let (id, credential) = agent(&f, &owner, machine).await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &bind_path(&f, id),
            a13n_binding(),
            Some(&owner),
        )
        .await,
        S::BAD_GATEWAY,
    )
    .await;
    assert!(active(&f, &credential).await);
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM cloud_agent_bindings WHERE agent_id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn cloud_dispatch_never_uses_wrapper_or_gateway_and_stop_survives_lease_expiry() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let wrapper = Arc::new(Mutex::new(vec![]));
    let (f, owner) = fixture(&url, &pool, |builder| {
        builder
            .with_cloud_agent_driver(Catalogs {
                verifies: true,
                kind: CloudProviderKind::A13nService,
            })
            .with_managed_agent_executor(Executor(wrapper.clone()))
    })
    .await;
    let machine = connection(&f, &owner, "a13n_service").await;
    let (id, _) = agent(&f, &owner, machine).await;
    refresh(&f, &owner, machine).await;
    expect(
        call(
            &f.app,
            Method::PUT,
            &bind_path(&f, id),
            a13n_binding(),
            Some(&owner),
        )
        .await,
        S::OK,
    )
    .await;
    sqlx::query("INSERT INTO ws_connections (organization_id,workspace_id,kind,principal_id,machine_id,
        credential_version,daemon_generation,gateway_url,state) VALUES ($1,$2,'machine',$3::uuid::text,$3,1,gen_random_uuid(),$4,'open')")
        .bind(f.scope.organization_id).bind(f.scope.workspace_id).bind(machine).bind(common::refused_http_url()).execute(&pool).await.unwrap();
    let card = f
        .create(
            human(f.owner),
            f.board("Cloud dispatch").await,
            "Cloud work",
        )
        .await;
    let card = f.move_default(&card, Category::Ready).await;
    let delivery = f
        .kanban()
        .dispatch_card(
            f.scope,
            human(f.owner),
            rev(card.id, card.revision),
            id,
            "cloud-dispatch",
        )
        .await
        .unwrap()
        .delivery_id
        .unwrap();
    f.jobs.run_due_jobs(None).await.unwrap();
    let current: (String, i64, Option<i64>) =
        sqlx::query_as("SELECT state,attempt_generation,offer_epoch FROM deliveries WHERE id=$1")
            .bind(delivery)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(current, ("offered".into(), 1, None));
    assert!(wrapper.lock().unwrap().is_empty());

    let (fresh, _) = fixture(&url, &pool, |builder| {
        builder
            .with_managed_agent_executor(Executor(wrapper.clone()))
            .with_cloud_agent_driver(Fake::default())
    })
    .await;
    sqlx::query("UPDATE deliveries SET retry_at=statement_timestamp() WHERE id=$1")
        .bind(delivery)
        .execute(&pool)
        .await
        .unwrap();
    to_state(&fresh, delivery, "running").await;
    assert!(wrapper.lock().unwrap().is_empty());
    let target = ExecutionTarget {
        workspace: f.scope,
        machine_id: machine,
        agent_id: id,
    };
    let fence = AttemptFence {
        workspace: f.scope,
        delivery_id: delivery,
        attempt_generation: current.1,
    };
    let wrong = fresh.jobs.dispatch().managed_claim(target, fence).unwrap();
    assert!(wrong.reconcile().await.is_err());
    sqlx::query(
        "UPDATE deliveries SET lease_until=statement_timestamp()-interval '1 second' WHERE id=$1",
    )
    .bind(delivery)
    .execute(&pool)
    .await
    .unwrap();
    fresh.jobs.run_due_jobs(None).await.unwrap();
    assert!(stop_requested(&f, delivery).await.is_some());
}

#[tokio::test]
async fn cloud_webhooks_are_signed_deduplicated_and_project_only_configured_state() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let (f, owner) = fixture(&url, &pool, std::convert::identity).await;
    let machine = connection(&f, &owner, "a13n_service").await;
    let config_path = format!("{}/cloud/webhooks/{machine}", org(&f));
    let get = expect(
        call(&f.app, Method::GET, &config_path, Value::Null, Some(&owner)).await,
        S::OK,
    )
    .await;
    assert_eq!(get["secret_configured"], false);
    let rotate = call(&f.app, Method::PUT, &config_path, json!({}), Some(&owner)).await;
    assert_eq!(rotate.headers()[header::CACHE_CONTROL], "no-store");
    let issued = expect(rotate, S::OK).await;
    let ingress = format!("/api/cloud-agents/webhooks/{machine}");
    assert_eq!(issued["webhook_url"], format!("{ORIGIN}{ingress}"));
    let key = issued["webhook_secret"]
        .as_str()
        .unwrap()
        .strip_prefix("whsec_")
        .unwrap();
    let key = hmac::Key::new(hmac::HMAC_SHA256, &STANDARD.decode(key).unwrap());
    let get = expect(
        call(&f.app, Method::GET, &config_path, Value::Null, Some(&owner)).await,
        S::OK,
    )
    .await;
    assert_eq!(get["secret_configured"], true);
    assert!(get.get("webhook_secret").is_none());
    let event = r#"{"type":"agent.session.updated"}"#;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    for (id, timestamp, request_body, want) in [
        ("hook-id", now, "{}", S::UNAUTHORIZED),
        ("stale", now - 301, event, S::UNAUTHORIZED),
        ("hook-id", now, event, S::NO_CONTENT),
        ("hook-id", now, event, S::NO_CONTENT),
    ] {
        let signature = STANDARD.encode(hmac::sign(
            &key,
            format!("{id}.{timestamp}.{event}").as_bytes(),
        ));
        let response = f
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(&ingress)
                    .method(Method::POST)
                    .header("webhook-id", id)
                    .header("webhook-timestamp", timestamp.to_string())
                    .header("webhook-signature", format!("v1,{signature}"))
                    .body(Body::from(request_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        expect(response, want).await;
    }
    let received: Vec<String> =
        sqlx::query_scalar("SELECT event_type FROM cloud_webhook_receipts WHERE machine_id=$1")
            .bind(machine)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(received, ["agent.session.updated"]);
}

pub(super) async fn cloud_skill(f: &Fixture, owner: &Browser, scope: &str, slug: &str) {
    expect(call(&f.app, Method::POST,
        &format!("{}/workspaces/{}/skills", org(f), f.scope.workspace_id),
        json!({"scope": scope, "files": [
            {"path":"SKILL.md", "content":format!("---\nname: {slug}\ndescription: Cloud instructions\n---\n# {slug}\n\nScope fixture: {scope}\n")},
            {"path":"references/common.md", "content":"Same bytes in each package."},
        ]}), Some(owner)).await, S::CREATED).await;
}

pub(super) async fn owner_dm(f: &Fixture, agent: Uuid) -> Uuid {
    let sent = Channels::new(&f.auth)
        .send_dm(
            f.scope,
            channels::Caller::Human(HumanCaller {
                account_id: f.owner,
            }),
            agent,
            1,
            Content {
                body: "Private DM".into(),
                ..Content::default()
            },
        )
        .await
        .unwrap();
    sqlx::query_scalar("SELECT id FROM deliveries WHERE latest_input_id=$1")
        .bind(sent.message_id.unwrap())
        .fetch_one(&f.pool)
        .await
        .unwrap()
}

pub(super) fn multipart_file<'a>(
    headers: &axum::http::HeaderMap,
    bytes: &'a [u8],
    field: &str,
) -> (&'a str, &'a [u8]) {
    let content_type = headers[header::CONTENT_TYPE].to_str().unwrap();
    let boundary = content_type
        .strip_prefix("multipart/form-data; boundary=")
        .unwrap();
    let rest = bytes
        .strip_prefix(format!("--{boundary}\r\n").as_bytes())
        .unwrap();
    let header_end = rest
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .unwrap();
    let part_headers = std::str::from_utf8(&rest[..header_end]).unwrap();
    assert!(
        part_headers.contains(&format!("name=\"{field}\"")),
        "{part_headers}"
    );
    let data = rest[header_end + 4..]
        .strip_suffix(format!("\r\n--{boundary}--\r\n").as_bytes())
        .unwrap();
    (part_headers, data)
}

pub(super) async fn read_cloud_skill(
    f: &Fixture,
    token: &str,
    scope: &str,
    slug: &str,
    delivery: Uuid,
) -> Value {
    let response = f.app.clone().oneshot(Request::post("/api/mcp")
        .header(header::HOST, "localhost:8080")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header("mcp-protocol-version", "2025-11-25")
        .body(Body::from(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":crate::common::mcp::call_params(("call_read_tool","skills.read_skill"), json!({"workspace_id":f.scope.workspace_id,"delivery_id":delivery,"scope":scope,"slug":slug}))}).to_string())).unwrap()).await.unwrap();
    expect(response, S::OK).await
}
