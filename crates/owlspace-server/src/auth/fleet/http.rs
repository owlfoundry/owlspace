use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State, rejection::JsonRejection},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use owlspace_types::fleet::{
    AgentAutoConnect, AgentConnectClaim, AgentConnectExchange, AgentRegistration,
    AgentRegistrationRequest, CreateWorkspaceProject, DefaultAgentSelection,
    DefaultProjectSelection, EnrollmentInspection, EnrollmentRedemption, EnrollmentRequest,
    Instructions, ProjectDirectories, ProjectDirectoriesV2, ProjectRootMappings,
    RUNTIME_STATE_BINDING_VERSION, ReportRuntimeOptionCatalog, ReportRuntimeState,
    RuntimeCatalogHarness, SetAgentDefaultProject, SetAgentRuntimeConfig, UpdateWorkspaceProject,
    WorkspaceMachineAgents, WorkspaceProjectName,
};
use owlspace_types::runtime_accounts::{
    ReportRuntimeAccounts, RuntimeAccountReportReceipt, RuntimeLoginUpdate,
    SetRuntimeAccountPolicy, SetRuntimeUsageSharing, StartRuntimeLogin,
};
use serde::Deserialize;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Machine, bindings::InstructionTarget, device_login::BrowserLoginAction};
use crate::{
    auth::{
        AuthError, AuthService, BrowserMutation, Result, VerifiedSession,
        feed::Feed,
        files::{Credential, Surface},
        http::Source,
    },
    authority::WorkspaceScope,
    record_next_wake_at,
};

#[derive(Deserialize)]
struct OrgMachine {
    org: Uuid,
    machine: Uuid,
}

impl OrgMachine {
    const fn machine(&self) -> Machine {
        Machine {
            organization_id: self.org,
            id: self.machine,
        }
    }
}

#[derive(Deserialize)]
struct Workspace {
    org: Uuid,
    workspace: Uuid,
}

impl Workspace {
    const fn scope(&self) -> WorkspaceScope {
        WorkspaceScope {
            organization_id: self.org,
            workspace_id: self.workspace,
        }
    }
}

#[derive(Deserialize)]
struct Binding {
    org: Uuid,
    workspace: Uuid,
    machine: Uuid,
}

impl Binding {
    const fn scope(&self) -> WorkspaceScope {
        WorkspaceScope {
            organization_id: self.org,
            workspace_id: self.workspace,
        }
    }
    const fn machine(&self) -> Machine {
        Machine {
            organization_id: self.org,
            id: self.machine,
        }
    }
}

// 2,048 roots with 2,048-byte paths, names, IDs, and JSON escaping.
const PROJECT_JSON_LIMIT: DefaultBodyLimit = DefaultBodyLimit::max(32 * 1024 * 1024);

fn browser_context_routes() -> Router<AuthService> {
    super::instructions::routes()
        .merge(super::connectors::global_routes())
        .nest(
            "/organizations/{org}/memories/{scope}",
            super::memory::routes(),
        )
        .nest(
            "/organizations/{org}/connectors",
            super::connectors::organization_routes(),
        )
        .nest(
            "/organizations/{org}/workspaces/{workspace}/connectors",
            super::connectors::routes(),
        )
        .nest(
            "/organizations/{org}/skills",
            super::skills::browser_routes(),
        )
        .nest(
            "/organizations/{org}/workspaces/{workspace}/memories/{scope}",
            super::memory::routes(),
        )
        .nest(
            "/organizations/{org}/workspaces/{workspace}/skills",
            super::skills::browser_routes(),
        )
}

fn organization_enrollment_routes() -> Router<AuthService> {
    Router::new()
        .route(
            "/organizations/{org}/machine-enrollments",
            post(issue_enrollment),
        )
        .route(
            "/organizations/{org}/machine-enrollments/{setup_id}",
            get(enrollment_receipt),
        )
}

impl AuthService {
    #[expect(
        clippy::too_many_lines,
        reason = "keep related Fleet route declarations together"
    )]
    pub(in crate::auth) fn browser_fleet_routes() -> Router<Self> {
        let binding_routes = Router::new()
            .route("/", get(get_binding).put(attach).delete(detach))
            .route("/default-agent", put(set_default_agent))
            .route("/agents", get(list_agents).post(register_agent))
            .route("/agents/connect-code", post(issue_agent_connect_code))
            .route("/agents/auto-connect", post(issue_auto_connect))
            .route(
                "/agents/{agent}/connect-code",
                post(replace_agent_connect_code),
            )
            .route("/agents/{agent}", get(get_agent).delete(remove_agent))
            .route(
                "/agents/{agent}/default-project",
                put(set_agent_default_project),
            )
            .route(
                "/agents/{agent}/credential",
                post(replace_agent).delete(revoke_agent),
            )
            .route(
                "/agents/{agent}/instructions",
                get(get_agent_instructions)
                    .put(set_agent_instructions)
                    .layer(crate::auth::http::CONTENT_JSON_LIMIT),
            )
            .route(
                "/agents/{agent}/runtime-config",
                put(set_agent_runtime_config),
            )
            .route(
                "/instructions",
                get(get_machine_instructions)
                    .put(set_machine_instructions)
                    .layer(crate::auth::http::CONTENT_JSON_LIMIT),
            )
            .route("/project-directories", get(project_directories))
            .route(
                "/runtime-options/{harness}",
                get(runtime_option_catalog).post(refresh_runtime_option_catalog),
            )
            .route(
                "/agents/{agent}/runtime-usage",
                get(agent_runtime_usage).put(set_usage_sharing),
            )
            .route(
                "/agents/{agent}/runtime-account",
                put(set_runtime_account_policy),
            )
            .route(
                "/runtime-logins/{operation}",
                post(start_runtime_login)
                    .put(renew_runtime_login)
                    .delete(cancel_runtime_login),
            );
        organization_enrollment_routes()
            .route("/organizations/{org}/machines", get(organization_machines))
            .route(
                "/organizations/{org}/machines/{machine}",
                get(get_machine).delete(retire_machine),
            )
            .route(
                "/organizations/{org}/machines/{machine}/runtime-accounts",
                get(runtime_accounts),
            )
            .route(
                "/organizations/{org}/workspaces/{workspace}/machines",
                get(workspace_machines),
            )
            .route(
                "/organizations/{org}/workspaces/{workspace}/agents",
                get(workspace_agents),
            )
            .route(
                "/organizations/{org}/machines/{machine}/credential",
                delete(revoke_machine),
            )
            .nest(
                "/organizations/{org}/workspaces/{workspace}/machines/{machine}",
                binding_routes,
            )
            .route(
                "/organizations/{org}/workspaces/{workspace}/groups/{group}/machines/{machine}",
                put(grant_group_machine).delete(remove_group_machine),
            )
            .merge(browser_context_routes())
            .route(
                "/organizations/{org}/workspaces/{workspace}/projects",
                get(workspace_projects)
                    .post(create_project)
                    .layer(PROJECT_JSON_LIMIT),
            )
            .route(
                "/organizations/{org}/workspaces/{workspace}/projects/{project}",
                put(update_project).layer(PROJECT_JSON_LIMIT),
            )
            .route(
                "/organizations/{org}/workspaces/{workspace}/default-project",
                put(set_default_project),
            )
            .route(
                "/organizations/{org}/workspaces/{workspace}/projects/{project}/machines/{machine}",
                put(set_mapping).layer(PROJECT_JSON_LIMIT),
            )
    }

    pub(in crate::auth) fn machine_project_routes() -> Router<Self> {
        Router::new()
            .route(
                "/api/machine/organizations/{org}/workspaces/{workspace}/projects",
                get(machine_projects).post(create_machine_project),
            )
            .layer(Extension(Surface::Machine))
    }

    pub(in crate::auth) fn machine_fleet_routes() -> Router<Self> {
        Router::new()
            .nest("/api/machine/organizations/{org}/workspaces/{workspace}/skills", super::skills::machine_routes())
            .route("/api/machine/enrollments/inspect", post(inspect_enrollment))
            .route("/api/machine/enrollments/redeem", post(redeem_enrollment))
            .route("/api/machine/bindings", get(bindings))
            .route("/api/machine/runtime-option-catalog", put(report_runtime_option_catalog).layer(DefaultBodyLimit::max(512 * 1024)))
            .route("/api/machine/bindings/pages", get(binding_page))
            .route("/api/machine/runtime-accounts", put(report_runtime_accounts).layer(DefaultBodyLimit::max(128 * 1024)))
            .route("/api/machine/runtime-logins/claim", post(claim_runtime_login))
            .route("/api/machine/runtime-logins/{operation}", put(update_runtime_login).layer(DefaultBodyLimit::max(1024)))
            .route("/api/machine/organizations/{org}/workspaces/{workspace}/agents/{agent}/connect-exchange",
                post(exchange_agent_connect_code))
            .route("/api/machine/organizations/{org}/workspaces/{workspace}/agents/{agent}/connect-claim",
                post(claim_auto_connect))
            .route(
                "/api/machine/runtime-state",
                put(report_runtime_state).layer(DefaultBodyLimit::max(2 * 1024 * 1024)),
            )
            .route(
                "/api/machine/project-directories",
                put(publish_directories).layer(DefaultBodyLimit::max(owlspace_types::fleet::MAX_PROJECT_REPORT_BYTES)),
            )
            .route(
                "/api/machine/project-directories/v2",
                put(publish_directories_v2).layer(DefaultBodyLimit::max(owlspace_types::fleet::MAX_PROJECT_REPORT_BYTES)),
            )
            .route(
                "/api/machine/organizations/{org}/workspaces/{workspace}/instructions",
                get(agent_workspace_instructions),
            )
            .route(
                "/api/machine/organizations/{org}/workspaces/{workspace}/machines/{machine}/instructions",
                get(bearer_machine_instructions),
            )
            .route(
                "/api/machine/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/instructions",
                get(bearer_agent_instructions),
            )
    }
}

pub(crate) fn bearer(headers: &HeaderMap) -> Result<&str> {
    let mut headers = headers.get_all(header::AUTHORIZATION).iter();
    let (scheme, value) = headers
        .next()
        .and_then(|part| part.to_str().ok())
        .and_then(|part| part.split_once(' '))
        .ok_or(AuthError::Unauthorized)?;
    if !scheme.eq_ignore_ascii_case("bearer") || value.is_empty() || headers.next().is_some() {
        return Err(AuthError::Unauthorized);
    }
    Ok(value)
}

fn response(body: impl IntoResponse, wake: Option<OffsetDateTime>) -> Response {
    let mut response = body.into_response();
    if let Some(wake) = wake {
        record_next_wake_at(&mut response, wake);
    }
    response
}

async fn issue_enrollment(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(org): Path<Uuid>,
    Json(input): Json<EnrollmentRequest>,
) -> Result<impl IntoResponse> {
    let session = service.verify_provider_session(session).await?;
    Ok((
        StatusCode::CREATED,
        Json(service.issue_enrollment(&session, org, input).await?),
    ))
}

async fn enrollment_receipt(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path((org, setup_id)): Path<(Uuid, Uuid)>,
) -> Result<impl IntoResponse> {
    Ok(Json(
        service.enrollment_receipt(&session, org, setup_id).await?,
    ))
}

async fn inspect_enrollment(
    State(service): State<AuthService>,
    Source(source): Source,
    Json(input): Json<EnrollmentInspection>,
) -> Result<impl IntoResponse> {
    service.limiter.check("enrollment.inspect", source, 30)?;
    Ok(Json(service.inspect_enrollment(&input.code).await?))
}

async fn redeem_enrollment(
    State(service): State<AuthService>,
    Source(source): Source,
    Json(input): Json<EnrollmentRedemption>,
) -> Result<Response> {
    service.limiter.check("enrollment.redeem", source, 15)?;
    let (body, wake) = service.redeem_enrollment(input).await?;
    Ok(response((StatusCode::CREATED, Json(body)), wake))
}

async fn organization_machines(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(org): Path<Uuid>,
) -> Result<impl IntoResponse> {
    Ok(Json(service.organization_machines(&session, org).await?))
}

async fn workspace_machines(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(path): Path<Workspace>,
) -> Result<impl IntoResponse> {
    Ok(Json(
        service.workspace_machines(&session, path.scope()).await?,
    ))
}

async fn workspace_agents(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(path): Path<Workspace>,
) -> Result<Json<Vec<WorkspaceMachineAgents>>> {
    Ok(Json(
        service.workspace_agent_list(&session, path.scope()).await?,
    ))
}

async fn get_machine(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(path): Path<OrgMachine>,
) -> Result<impl IntoResponse> {
    Ok(Json(
        service
            .machine_registration(&session, path.machine())
            .await?,
    ))
}

async fn retire_machine(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<OrgMachine>,
) -> Result<Response> {
    let session = service.verify_provider_session(session).await?;
    let wake = service.retire_machine(&session, path.machine()).await?;
    Ok(response(StatusCode::NO_CONTENT, wake))
}

async fn revoke_machine(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<OrgMachine>,
) -> Result<Response> {
    service.revoke_machine(&session, path.machine()).await?;
    Ok(response(
        StatusCode::NO_CONTENT,
        Some(OffsetDateTime::now_utc()),
    ))
}

async fn get_binding(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(path): Path<Binding>,
) -> Result<impl IntoResponse> {
    Ok(Json(
        service
            .workspace_machine(&session, path.scope(), path.machine, None)
            .await?,
    ))
}

async fn list_agents(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(path): Path<Binding>,
) -> Result<Json<Vec<AgentRegistration>>> {
    let binding = service
        .workspace_machine(&session, path.scope(), path.machine, None)
        .await?;
    Ok(Json(binding.agents))
}

async fn get_agent(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path((org, workspace, machine, agent)): Path<(Uuid, Uuid, Uuid, Uuid)>,
) -> Result<Json<AgentRegistration>> {
    let mut binding = service
        .workspace_machine(
            &session,
            WorkspaceScope {
                organization_id: org,
                workspace_id: workspace,
            },
            machine,
            Some(agent),
        )
        .await?;
    Ok(Json(binding.agents.pop().ok_or(AuthError::NotFound)?))
}

async fn attach(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<Binding>,
) -> Result<Response> {
    let wake = service
        .change_attachment(&session, path.scope(), path.machine(), true)
        .await?;
    Ok(response(StatusCode::NO_CONTENT, wake))
}

async fn detach(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<Binding>,
) -> Result<Response> {
    let wake = service
        .change_attachment(&session, path.scope(), path.machine(), false)
        .await?;
    Ok(response(StatusCode::NO_CONTENT, wake))
}

async fn set_default_agent(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<Binding>,
    Json(input): Json<DefaultAgentSelection>,
) -> Result<Response> {
    let wake = service
        .change_default_agent(
            &session,
            path.scope(),
            path.machine(),
            input.default_agent_id,
        )
        .await?;
    Ok(response(StatusCode::NO_CONTENT, wake))
}

async fn register_agent(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<Binding>,
    Json(input): Json<AgentRegistrationRequest>,
) -> Result<Response> {
    let session = service.verify_provider_session(session).await?;
    let (issued, wake) = service
        .issue_agent(&session, path.scope(), path.machine, input)
        .await?;
    Ok(response((StatusCode::CREATED, Json(issued)), Some(wake)))
}

async fn issue_agent_connect_code(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<Binding>,
    Json(input): Json<AgentRegistrationRequest>,
) -> Result<Response> {
    let session = service.verify_provider_session(session).await?;
    let (code, wake) = service
        .issue_agent_connect_code(&session, path.scope(), path.machine, input)
        .await?;
    Ok(response(
        (
            StatusCode::CREATED,
            [(header::CACHE_CONTROL, "no-store")],
            Json(code),
        ),
        Some(wake),
    ))
}

async fn issue_auto_connect(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<Binding>,
    Json(input): Json<AgentAutoConnect>,
) -> Result<Response> {
    let session = service.verify_provider_session(session).await?;
    let (issued, wake) = service
        .issue_auto_connect(&session, path.scope(), path.machine(), input)
        .await?;
    Ok(response(
        (
            StatusCode::CREATED,
            [(header::CACHE_CONTROL, "no-store")],
            Json(issued),
        ),
        wake,
    ))
}

async fn replace_agent_connect_code(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, machine, agent)): Path<(Uuid, Uuid, Uuid, Uuid)>,
) -> Result<impl IntoResponse> {
    let path = Binding {
        org,
        workspace,
        machine,
    };
    let session = service.verify_provider_session(session).await?;
    let code = service
        .replace_agent_connect_code(&session, path.scope(), path.machine(), agent)
        .await?;
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(code),
    ))
}

async fn exchange_agent_connect_code(
    State(service): State<AuthService>,
    Source(source): Source,
    Path((org, workspace_id, agent)): Path<(Uuid, Uuid, Uuid)>,
    headers: HeaderMap,
    Json(input): Json<AgentConnectExchange>,
) -> Result<impl IntoResponse> {
    service
        .limiter
        .check("agent.connect.exchange", source, 30)?;
    let scope = WorkspaceScope {
        organization_id: org,
        workspace_id,
    };
    let issued = service
        .exchange_agent_connect_code(scope, agent, bearer(&headers)?, &input.code)
        .await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(issued)))
}

async fn claim_auto_connect(
    State(service): State<AuthService>,
    Source(source): Source,
    Path((organization_id, workspace_id, agent)): Path<(Uuid, Uuid, Uuid)>,
    headers: HeaderMap,
    Json(input): Json<AgentConnectClaim>,
) -> Result<impl IntoResponse> {
    service.limiter.check("agent.connect.claim", source, 30)?;
    let scope = WorkspaceScope {
        organization_id,
        workspace_id,
    };
    let issued = service
        .claim_auto_connect(scope, agent, bearer(&headers)?, input.request_id)
        .await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(issued)))
}

async fn replace_agent(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, machine, agent)): Path<(Uuid, Uuid, Uuid, Uuid)>,
) -> Result<impl IntoResponse> {
    let path = Binding {
        org,
        workspace,
        machine,
    };
    let session = service.verify_provider_session(session).await?;
    Ok((
        StatusCode::CREATED,
        Json(
            service
                .replace_agent(&session, path.scope(), path.machine(), agent)
                .await?,
        ),
    ))
}

async fn revoke_agent(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, machine, agent)): Path<(Uuid, Uuid, Uuid, Uuid)>,
) -> Result<Response> {
    let path = Binding {
        org,
        workspace,
        machine,
    };
    Ok(response(
        StatusCode::NO_CONTENT,
        service
            .retire_agent(&session, path.scope(), path.machine(), agent, false)
            .await?,
    ))
}

async fn remove_agent(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, machine, agent)): Path<(Uuid, Uuid, Uuid, Uuid)>,
) -> Result<Response> {
    let path = Binding {
        org,
        workspace,
        machine,
    };
    Ok(response(
        StatusCode::NO_CONTENT,
        service
            .retire_agent(&session, path.scope(), path.machine(), agent, true)
            .await?,
    ))
}

async fn grant_group_machine(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, group, machine)): Path<(Uuid, Uuid, Uuid, Uuid)>,
) -> Result<StatusCode> {
    service
        .change_group_machine(
            &session,
            Workspace { org, workspace }.scope(),
            machine,
            group,
            true,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_group_machine(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, group, machine)): Path<(Uuid, Uuid, Uuid, Uuid)>,
) -> Result<StatusCode> {
    service
        .change_group_machine(
            &session,
            Workspace { org, workspace }.scope(),
            machine,
            group,
            false,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn agent_workspace_instructions(
    State(service): State<AuthService>,
    Path(path): Path<Workspace>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    Ok(Json(
        service
            .workspace_instructions(path.scope(), bearer(&headers)?)
            .await?,
    ))
}

async fn bearer_machine_instructions(
    State(service): State<AuthService>,
    Path(path): Path<Binding>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    Ok(Json(
        service
            .bearer_fleet_instructions(bearer(&headers)?, path.scope(), path.machine, None)
            .await?,
    ))
}

async fn bearer_agent_instructions(
    State(service): State<AuthService>,
    Path((org, workspace, machine, agent)): Path<(Uuid, Uuid, Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    Ok(Json(
        service
            .bearer_fleet_instructions(
                bearer(&headers)?,
                Workspace { org, workspace }.scope(),
                machine,
                Some(agent),
            )
            .await?,
    ))
}

async fn get_machine_instructions(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(path): Path<Binding>,
) -> Result<impl IntoResponse> {
    Ok(Json(
        service
            .fleet_instructions(&session, path.scope(), path.machine, None)
            .await?,
    ))
}

async fn get_agent_instructions(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path((org, workspace, machine, agent)): Path<(Uuid, Uuid, Uuid, Uuid)>,
) -> Result<impl IntoResponse> {
    Ok(Json(
        service
            .fleet_instructions(
                &session,
                Workspace { org, workspace }.scope(),
                machine,
                Some(agent),
            )
            .await?,
    ))
}

async fn set_machine_instructions(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<Binding>,
    Json(input): Json<Instructions>,
) -> Result<StatusCode> {
    service
        .set_instructions(
            &session,
            path.scope(),
            InstructionTarget::Machine(path.machine),
            &input.instructions,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_agent_instructions(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, machine, agent)): Path<(Uuid, Uuid, Uuid, Uuid)>,
    Json(input): Json<Instructions>,
) -> Result<StatusCode> {
    service
        .set_instructions(
            &session,
            Workspace { org, workspace }.scope(),
            InstructionTarget::Agent(machine, agent),
            &input.instructions,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_agent_default_project(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, machine, agent)): Path<(Uuid, Uuid, Uuid, Uuid)>,
    input: std::result::Result<Json<SetAgentDefaultProject>, JsonRejection>,
) -> Result<Response> {
    let Json(input) = input.map_err(|_| AuthError::Invalid)?;
    let wake = service
        .set_agent_default_project(
            &session,
            Workspace { org, workspace }.scope(),
            machine,
            agent,
            input,
        )
        .await?;
    Ok(response(StatusCode::NO_CONTENT, wake))
}

async fn set_agent_runtime_config(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, machine, agent)): Path<(Uuid, Uuid, Uuid, Uuid)>,
    input: std::result::Result<Json<SetAgentRuntimeConfig>, JsonRejection>,
) -> Result<Response> {
    let Json(input) = input.map_err(|_| AuthError::Invalid)?;
    let wake = service
        .set_runtime_config(
            &session,
            Workspace { org, workspace }.scope(),
            machine,
            agent,
            input,
        )
        .await?;
    Ok(response(StatusCode::NO_CONTENT, Some(wake)))
}

async fn report_runtime_state(
    State(service): State<AuthService>,
    headers: HeaderMap,
    input: std::result::Result<Json<ReportRuntimeState>, JsonRejection>,
) -> Result<StatusCode> {
    let credential = bearer(&headers)?;
    let Json(input) = input.map_err(|_| AuthError::Invalid)?;
    let version = headers
        .get(RUNTIME_STATE_BINDING_VERSION)
        .map(|value| {
            value
                .to_str()
                .ok()
                .and_then(|value| value.parse::<i64>().ok())
                .filter(|version| *version >= 0)
                .ok_or(AuthError::Invalid)
        })
        .transpose()?;
    service
        .report_runtime_state(credential, version, input)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn bindings(
    State(service): State<AuthService>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    Ok(Json(service.binding_manifest(bearer(&headers)?).await?))
}

async fn binding_page(
    State(service): State<AuthService>,
    headers: HeaderMap,
    Query(query): Query<owlspace_types::fleet::MachineBindingPageQuery>,
) -> Result<impl IntoResponse> {
    Ok(Json(
        service
            .binding_page(
                bearer(&headers)?,
                query.binding_version,
                query.cursor.as_deref(),
            )
            .await?,
    ))
}

async fn publish_directories(
    State(service): State<AuthService>,
    headers: HeaderMap,
    Json(input): Json<ProjectDirectories>,
) -> Result<StatusCode> {
    service
        .publish_directories(bearer(&headers)?, input)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn publish_directories_v2(
    State(service): State<AuthService>,
    headers: HeaderMap,
    Json(input): Json<ProjectDirectoriesV2>,
) -> Result<StatusCode> {
    service
        .publish_directories_v2(bearer(&headers)?, input)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn runtime_option_catalog(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path((org, workspace, machine, harness)): Path<(Uuid, Uuid, Uuid, RuntimeCatalogHarness)>,
) -> Result<impl IntoResponse> {
    let path = Binding {
        org,
        workspace,
        machine,
    };
    let catalog = service
        .runtime_option_catalog(&session, path.scope(), path.machine(), harness)
        .await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(catalog)))
}

async fn refresh_runtime_option_catalog(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, machine, harness)): Path<(Uuid, Uuid, Uuid, RuntimeCatalogHarness)>,
) -> Result<Response> {
    let session = service.verify_provider_session(session).await?;
    let path = Binding {
        org,
        workspace,
        machine,
    };
    let (catalog, wake) = service
        .refresh_runtime_option_catalog(&session, path.scope(), machine, harness)
        .await?;
    Ok(response(
        ([(header::CACHE_CONTROL, "no-store")], Json(catalog)),
        wake,
    ))
}

async fn report_runtime_option_catalog(
    State(service): State<AuthService>,
    headers: HeaderMap,
    Json(input): Json<ReportRuntimeOptionCatalog>,
) -> Result<StatusCode> {
    service
        .report_runtime_option_catalog(bearer(&headers)?, input)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn project_directories(
    State(service): State<AuthService>,
    Extension(replay): Extension<Feed>,
    session: VerifiedSession,
    Path(path): Path<Binding>,
) -> Result<impl IntoResponse> {
    let (directories, cursor) = service
        .project_directories(&replay, &session, path.scope(), path.machine)
        .await?;
    let cursor = HeaderValue::from_str(&cursor).map_err(|_| AuthError::Internal)?;
    Ok(([("x-owlspace-replay-cursor", cursor)], Json(directories)))
}

async fn workspace_projects(
    State(service): State<AuthService>,
    Extension(replay): Extension<Feed>,
    session: VerifiedSession,
    Path(path): Path<Workspace>,
) -> Result<impl IntoResponse> {
    let (projects, cursor) = service
        .workspace_projects(&replay, &session, path.scope())
        .await?;
    let cursor = HeaderValue::from_str(&cursor).map_err(|_| AuthError::Internal)?;
    Ok(([("x-owlspace-replay-cursor", cursor)], Json(projects)))
}

async fn create_project(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<Workspace>,
    Json(input): Json<CreateWorkspaceProject>,
) -> Result<impl IntoResponse> {
    let project = service
        .create_project(crate::auth::Caller::Session(&session), path.scope(), input)
        .await?;
    Ok((StatusCode::CREATED, Json(project)))
}

async fn update_project(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, id)): Path<(Uuid, Uuid, Uuid)>,
    Json(input): Json<UpdateWorkspaceProject>,
) -> Result<Response> {
    let scope = WorkspaceScope {
        organization_id: org,
        workspace_id: workspace,
    };
    let (project, wake) = service.update_project(&session, scope, id, input).await?;
    Ok(response(Json(project), wake))
}

async fn machine_projects(
    State(service): State<AuthService>,
    credential: Credential,
    Path(path): Path<Workspace>,
) -> std::result::Result<impl IntoResponse, crate::files::FileError> {
    let mut tx = service.begin_read().await?;
    let scope = path.scope();
    credential
        .caller(&service)
        .authorize(
            service.authority(),
            &mut tx,
            scope,
            crate::authority::WorkspaceAction::Read,
        )
        .await?;
    let projects = AuthService::project_rows(&mut tx, scope).await?;
    tx.commit().await.map_err(AuthError::from)?;
    Ok(Json(projects))
}

async fn create_machine_project(
    State(service): State<AuthService>,
    credential: Credential,
    Path(path): Path<Workspace>,
    Json(input): Json<WorkspaceProjectName>,
) -> Result<impl IntoResponse> {
    let project = service
        .create_project(
            credential.actor(),
            path.scope(),
            CreateWorkspaceProject {
                name: input.name,
                machine_id: None,
                roots: None,
            },
        )
        .await?;
    Ok((StatusCode::CREATED, Json(project)))
}

async fn set_default_project(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<Workspace>,
    Json(input): Json<DefaultProjectSelection>,
) -> Result<Response> {
    Ok(response(
        StatusCode::NO_CONTENT,
        service
            .set_default_project(&session, path.scope(), input.default_project_id)
            .await?,
    ))
}

async fn set_mapping(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, workspace, project, machine)): Path<(Uuid, Uuid, Uuid, Uuid)>,
    Json(input): Json<ProjectRootMappings>,
) -> Result<Response> {
    let path = Binding {
        org,
        workspace,
        machine,
    };
    Ok(response(
        StatusCode::NO_CONTENT,
        service
            .set_mapping(&session, path.scope(), path.machine(), project, input)
            .await?,
    ))
}

async fn runtime_accounts(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(path): Path<OrgMachine>,
) -> Result<impl IntoResponse> {
    Ok(Json(
        service.runtime_accounts(&session, path.machine()).await?,
    ))
}

#[derive(Deserialize)]
struct AgentPath {
    #[serde(flatten)]
    binding: Binding,
    agent: Uuid,
}

async fn agent_runtime_usage(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(path): Path<AgentPath>,
) -> Result<impl IntoResponse> {
    Ok(Json(
        service
            .agent_runtime_usage(
                &session,
                path.binding.scope(),
                path.binding.machine(),
                path.agent,
            )
            .await?,
    ))
}

async fn set_usage_sharing(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<AgentPath>,
    Json(input): Json<SetRuntimeUsageSharing>,
) -> Result<StatusCode> {
    service
        .set_usage_sharing(
            &session,
            path.binding.scope(),
            path.binding.machine(),
            path.agent,
            input.share_runtime_usage,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_runtime_account_policy(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<AgentPath>,
    Json(input): Json<SetRuntimeAccountPolicy>,
) -> Result<Response> {
    let wake = service
        .set_runtime_account_policy(
            &session,
            path.binding.scope(),
            path.binding.machine(),
            path.agent,
            input,
        )
        .await?;
    Ok(response(StatusCode::NO_CONTENT, wake))
}

#[derive(Deserialize)]
struct RuntimeLoginPath {
    #[serde(flatten)]
    binding: Binding,
    operation: Uuid,
}

async fn browser_runtime_login(
    service: AuthService,
    session: VerifiedSession,
    path: RuntimeLoginPath,
    action: BrowserLoginAction,
) -> Result<Response> {
    let (login, wake) = service
        .browser_runtime_login(
            &session,
            path.binding.scope(),
            path.binding.machine(),
            path.operation,
            action,
        )
        .await?;
    Ok(response(
        ([(header::CACHE_CONTROL, "no-store")], Json(login)),
        wake,
    ))
}

async fn start_runtime_login(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<RuntimeLoginPath>,
    input: std::result::Result<Json<StartRuntimeLogin>, JsonRejection>,
) -> Result<Response> {
    let Json(input) = input.map_err(|_| AuthError::InvalidInput)?;
    browser_runtime_login(
        service,
        session,
        path,
        BrowserLoginAction::Start(input.provider),
    )
    .await
}

async fn renew_runtime_login(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<RuntimeLoginPath>,
) -> Result<Response> {
    browser_runtime_login(service, session, path, BrowserLoginAction::Renew).await
}

async fn cancel_runtime_login(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<RuntimeLoginPath>,
) -> Result<Response> {
    browser_runtime_login(service, session, path, BrowserLoginAction::Cancel).await
}

async fn report_runtime_accounts(
    State(service): State<AuthService>,
    headers: HeaderMap,
    input: std::result::Result<Json<ReportRuntimeAccounts>, JsonRejection>,
) -> Result<Json<RuntimeAccountReportReceipt>> {
    let Json(input) = input.map_err(|_| AuthError::InvalidInput)?;
    Ok(Json(
        service
            .report_runtime_accounts(bearer(&headers)?, input)
            .await?,
    ))
}

async fn claim_runtime_login(
    State(service): State<AuthService>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(service.claim_runtime_login(bearer(&headers)?).await?),
    ))
}

async fn update_runtime_login(
    State(service): State<AuthService>,
    headers: HeaderMap,
    Path(operation): Path<Uuid>,
    input: std::result::Result<Json<RuntimeLoginUpdate>, JsonRejection>,
) -> Result<StatusCode> {
    let Json(input) = input.map_err(|_| AuthError::InvalidInput)?;
    service
        .update_runtime_login(bearer(&headers)?, operation, input)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
