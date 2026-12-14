use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, State, rejection::JsonRejection},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use owlspace_types::fleet::{
    AgentConnectExchange, AgentRegistration, AgentRegistrationRequest, DefaultAgentSelection,
    DefaultProjectSelection, EnrollmentInspection, EnrollmentRedemption, EnrollmentRequest,
    Instructions, ProjectDirectories, ProjectMapping, ReportRuntimeState, SetAgentRuntimeConfig,
    WorkspaceProjectName,
};
use serde::Deserialize;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Machine, bindings::InstructionTarget, context::ContextTarget};
use crate::{
    auth::{
        AuthError, AuthService, BrowserMutation, Result, VerifiedSession, feed::Feed, http::Source,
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

fn browser_context_routes() -> Router<AuthService> {
    Router::new()
        .route(
            "/organizations/{org}/workspaces/{workspace}/instructions",
            get(get_workspace_instructions)
                .put(set_workspace_instructions)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/instructions/personal",
            get(get_personal_instructions)
                .put(set_personal_instructions)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .route(
            "/organizations/{org}/instructions",
            get(get_organization_instructions)
                .put(set_organization_instructions)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .route(
            "/organizations/{org}/personal/instructions",
            get(get_personal_instructions)
                .put(set_personal_instructions)
                .layer(crate::auth::http::CONTENT_JSON_LIMIT),
        )
        .nest(
            "/organizations/{org}/memories/{scope}",
            super::memory::routes(),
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

impl AuthService {
    pub(in crate::auth) fn browser_fleet_routes() -> Router<Self> {
        let binding_routes = Router::new()
            .route("/", get(get_binding).put(attach).delete(detach))
            .route("/default-agent", put(set_default_agent))
            .route("/agents", get(list_agents).post(register_agent))
            .route("/agents/connect-code", post(issue_agent_connect_code))
            .route(
                "/agents/{agent}/connect-code",
                post(replace_agent_connect_code),
            )
            .route("/agents/{agent}", get(get_agent).delete(remove_agent))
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
            .route("/project-directories", get(project_directories));
        Router::new()
            .route(
                "/organizations/{org}/machine-enrollments",
                post(issue_enrollment),
            )
            .route("/organizations/{org}/machines", get(organization_machines))
            .route("/organizations/{org}/machines/{machine}", get(get_machine))
            .route(
                "/organizations/{org}/workspaces/{workspace}/machines",
                get(workspace_machines),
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
                get(workspace_projects).post(create_project),
            )
            .route(
                "/organizations/{org}/workspaces/{workspace}/default-project",
                put(set_default_project),
            )
            .route(
                "/organizations/{org}/workspaces/{workspace}/projects/{project}/machines/{machine}",
                put(set_mapping),
            )
    }

    pub(in crate::auth) fn machine_fleet_routes() -> Router<Self> {
        Router::new()
            .nest("/api/machine/organizations/{org}/workspaces/{workspace}/skills", super::skills::machine_routes())
            .route("/api/machine/enrollments/inspect", post(inspect_enrollment))
            .route("/api/machine/enrollments/redeem", post(redeem_enrollment))
            .route("/api/machine/bindings", get(bindings))
            .route("/api/machine/organizations/{org}/workspaces/{workspace}/agents/{agent}/connect-exchange",
                post(exchange_agent_connect_code))
            .route(
                "/api/machine/runtime-state",
                put(report_runtime_state).layer(DefaultBodyLimit::max(2 * 1024 * 1024)),
            )
            .route(
                "/api/machine/project-directories",
                put(publish_directories).layer(DefaultBodyLimit::max(2 * 1024 * 1024)),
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

async fn get_workspace_instructions(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(path): Path<Workspace>,
) -> Result<impl IntoResponse> {
    Ok(Json(
        service
            .workspace_instructions(path.scope(), Some(&session), None)
            .await?,
    ))
}

async fn get_personal_instructions(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(target): Path<ContextTarget>,
) -> Result<Json<Instructions>> {
    Ok(Json(Instructions {
        instructions: service.context_instructions(&session, target, true).await?,
    }))
}

async fn set_personal_instructions(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(target): Path<ContextTarget>,
    Json(input): Json<Instructions>,
) -> Result<StatusCode> {
    service
        .set_context_instructions(&session, target, true, &input.instructions)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_organization_instructions(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(target): Path<ContextTarget>,
) -> Result<Json<Instructions>> {
    Ok(Json(Instructions {
        instructions: service
            .context_instructions(&session, target, false)
            .await?,
    }))
}

async fn set_organization_instructions(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(target): Path<ContextTarget>,
    Json(input): Json<Instructions>,
) -> Result<StatusCode> {
    service
        .set_context_instructions(&session, target, false, &input.instructions)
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
            .workspace_instructions(path.scope(), None, Some(bearer(&headers)?))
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

async fn set_workspace_instructions(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<Workspace>,
    Json(input): Json<Instructions>,
) -> Result<StatusCode> {
    service
        .set_instructions(
            &session,
            path.scope(),
            InstructionTarget::Workspace,
            &input.instructions,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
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
    service.report_runtime_state(credential, input).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn bindings(
    State(service): State<AuthService>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    Ok(Json(service.binding_snapshot(bearer(&headers)?).await?))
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
    Json(input): Json<WorkspaceProjectName>,
) -> Result<impl IntoResponse> {
    Ok((
        StatusCode::CREATED,
        Json(
            service
                .create_project(&session, path.scope(), &input.name)
                .await?,
        ),
    ))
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
    Json(input): Json<ProjectMapping>,
) -> Result<Response> {
    let path = Binding {
        org,
        workspace,
        machine,
    };
    Ok(response(
        StatusCode::NO_CONTENT,
        service
            .set_mapping(
                &session,
                path.scope(),
                path.machine(),
                project,
                input.path.as_deref(),
            )
            .await?,
    ))
}
