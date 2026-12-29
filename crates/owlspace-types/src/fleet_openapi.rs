use crate::{
    auth::AuthFailure,
    auth_openapi::{endpoint, json_endpoint},
    fleet::{
        AgentAutoConnect, AgentAutoConnectIssued, AgentConnectClaim, AgentConnectCodeIssued,
        AgentConnectExchange, AgentCredentialIssued, AgentRegistration, AgentRegistrationRequest,
        CreateWorkspaceProject, DefaultAgentSelection, DefaultProjectSelection, EnrollmentApproval,
        EnrollmentInspection, EnrollmentIssued, EnrollmentReceipt, EnrollmentRedemption,
        EnrollmentRequest, Instructions, MachineBindingManifest, MachineBindingPage,
        MachineBindingPageQuery, MachineCredentialIssued, MachineProjectDirectories,
        MachineRegistration, ProjectDirectories, ProjectDirectoriesV2, ProjectRootMappings,
        ReportRuntimeOptionCatalog, ReportRuntimeState, RuntimeCatalogHarness,
        RuntimeOptionCatalog, SetAgentDefaultProject, SetAgentRuntimeConfig,
        UpdateWorkspaceProject, WorkspaceMachine, WorkspaceMachineAgents, WorkspaceProject,
        WorkspaceProjects,
    },
};
use utoipa::{
    Modify,
    openapi::security::{Http, HttpAuthScheme, SecurityScheme},
};

pub(crate) struct FleetBearerSchemes;

impl Modify for FleetBearerSchemes {
    fn modify(&self, api: &mut utoipa::openapi::OpenApi) {
        let components = api.components.get_or_insert_with(Default::default);
        for name in ["machine_bearer", "agent_bearer", "scoped_pat"] {
            components.add_security_scheme(
                name,
                SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer)),
            );
        }
    }
}

json_endpoint!(issue_enrollment, post "/api/browser/organizations/{org}/machine-enrollments", 201 "Single-use enrollment code" => EnrollmentIssued,
    request_body (content = EnrollmentRequest),
    params(("org" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(enrollment_receipt, get "/api/browser/organizations/{org}/machine-enrollments/{setup_id}", 200 "Status of the caller's unexpired local enrollment" => EnrollmentReceipt,
    params(("org" = Uuid, Path), ("setup_id" = Uuid, Path)), security(("browser_session" = [])));
json_endpoint!(list_organization_machines, get "/api/browser/organizations/{org}/machines", 200 "Machines owned by the caller, or all Organization Machines for an administrator" => Vec<MachineRegistration>,
    params(("org" = Uuid, Path)), security(("browser_session" = [])));
json_endpoint!(list_workspace_machines, get "/api/browser/organizations/{org}/workspaces/{workspace}/machines", 200 "Attached Machines visible to the caller" => Vec<MachineRegistration>,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)), security(("browser_session" = [])));
json_endpoint!(get_machine, get "/api/browser/organizations/{org}/machines/{machine}", 200 "Organization Machine metadata without credentials" => MachineRegistration,
    params(("org" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [])));
endpoint!(retire_machine, delete "/api/browser/organizations/{org}/machines/{machine}", 204 "Owner-bound Local Daemon permanently retired",
    params(("org" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(revoke_machine, delete "/api/browser/organizations/{org}/machines/{machine}/credential", 204 "Machine Credential revoked",
    params(("org" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(get_binding, get "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}", 200 "Workspace Machine and authorized Agent presence" => WorkspaceMachine,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [])));
endpoint!(attach_machine, put "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}", 204 "Machine attached within its Organization",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(detach_machine, delete "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}", 204 "Machine detached from this Workspace",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(set_default_agent, put "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/default-agent", 204 "Default Agent within this Workspace Machine binding",
    request_body (content = DefaultAgentSelection),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(list_workspace_agents, get "/api/browser/organizations/{org}/workspaces/{workspace}/agents", 200 "Visible attached Machines with their Agents, reader-scoped presence, and eligibility" => [WorkspaceMachineAgents],
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
    security(("browser_session" = [])));
json_endpoint!(list_agents, get "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents", 200 "Workspace Machine Agents with reader-scoped transport presence and eligibility" => [AgentRegistration],
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [])));
json_endpoint!(get_agent, get "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}", 200 "Workspace Machine Agent with reader-scoped transport presence and eligibility" => AgentRegistration,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("browser_session" = [])));
json_endpoint!(register_agent, post "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents", 201 "Agent registered and credential shown once" => AgentCredentialIssued,
    request_body (content = AgentRegistrationRequest),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(remove_agent, delete "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}", 204 "Agent removed and credential revoked",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(replace_agent_credential, post "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/credential", 201 "Revoked credential replaced" => AgentCredentialIssued,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(revoke_agent, delete "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/credential", 204 "Agent Credential revoked",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(issue_agent_connect_code, post "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/connect-code", 201 "Agent and one-time connection code issued" => AgentConnectCodeIssued,
    request_body (content = AgentRegistrationRequest),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(issue_auto_connect, post "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/auto-connect", 201 "Machine Owner authorized automatic Agent connection" => AgentAutoConnectIssued,
    request_body (content = AgentAutoConnect),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(replace_agent_connect_code, post "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/connect-code", 201 "Replacement one-time connection code issued" => AgentConnectCodeIssued,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(get_agent_instructions, get "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/instructions", 200 "Agent instructions" => Instructions,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("browser_session" = [])));
endpoint!(set_agent_instructions, put "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/instructions", 204 "Agent instructions saved",
    request_body (content = Instructions),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(set_agent_default_project, put "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/default-project", 204 "Agent default project saved",
    request_body (content = SetAgentDefaultProject),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
#[utoipa::path(put, path = "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/runtime-config",
    request_body(content = SetAgentRuntimeConfig, description = "Desired overrides; null or an empty object clears them"),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])),
    responses((status = 204, description = "Agent runtime configuration saved",
        headers(("X-OwlSpace-Next-Wake-At" = String, description = "Binding invalidation wake time"))),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
pub(crate) fn set_agent_runtime_config() {}
json_endpoint!(get_machine_instructions, get "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/instructions", 200 "Machine scheduling instructions in this Workspace" => Instructions,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [])));
endpoint!(set_machine_instructions, put "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/instructions", 204 "Machine scheduling instructions saved",
    request_body (content = Instructions),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(grant_group_machine, put "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}/machines/{machine}", 204 "Explicit Workspace Machine dispatch grant",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("group" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(remove_group_machine, delete "/api/browser/organizations/{org}/workspaces/{workspace}/groups/{group}/machines/{machine}", 204 "Workspace Machine dispatch grant removed",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("group" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
#[utoipa::path(get, path = "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/project-directories",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [])),
    responses((status = 200, description = "Authorized Machine directories and Workspace project mappings", body = MachineProjectDirectories,
        headers(("x-owlspace-replay-cursor" = String, description = "Start Workspace replay with resource_kind=project after this snapshot"))),
        (status = "default", body = AuthFailure)))]
#[allow(dead_code)]
pub(crate) fn get_project_directories() {}
#[utoipa::path(
    get,
    path = "/api/browser/organizations/{org}/workspaces/{workspace}/projects",
    tag = "browser",
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
    security(("browser_session" = [])),
    responses(
        (status = 200, description = "Workspace logical projects", body = WorkspaceProjects,
         headers(("x-owlspace-replay-cursor" = String, description = "Start Workspace replay with resource_kind=project after this snapshot"))),
        (status = "default", description = "Authentication or action failed", body = AuthFailure)
    )
)]
#[allow(dead_code)]
pub(crate) fn list_workspace_projects() {}
json_endpoint!(create_project, post "/api/browser/organizations/{org}/workspaces/{workspace}/projects", 201 "Workspace project created" => WorkspaceProject,
    request_body (content = CreateWorkspaceProject),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(update_project, put "/api/browser/organizations/{org}/workspaces/{workspace}/projects/{project}", 200 "Workspace project definition updated" => WorkspaceProject,
    request_body (content = UpdateWorkspaceProject),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("project" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(set_default_project, put "/api/browser/organizations/{org}/workspaces/{workspace}/default-project", 204 "Workspace default project updated",
    request_body (content = DefaultProjectSelection),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(set_project_mapping, put "/api/browser/organizations/{org}/workspaces/{workspace}/projects/{project}/machines/{machine}", 204 "Project mapping on this Machine updated",
    request_body (content = ProjectRootMappings),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("project" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(inspect_enrollment, post "/api/machine/enrollments/inspect", 200 "Approved Organization, Machine kind and Workspace attachments" => EnrollmentApproval,
    request_body (content = EnrollmentInspection));
json_endpoint!(redeem_enrollment, post "/api/machine/enrollments/redeem", 201 "One-time enrollment consumed and Machine Credential issued" => MachineCredentialIssued,
    request_body (content = EnrollmentRedemption));
json_endpoint!(exchange_agent_connect_code, post "/api/machine/organizations/{org}/workspaces/{workspace}/agents/{agent}/connect-exchange", 200 "Connection code consumed and Agent Credential issued" => AgentCredentialIssued,
    request_body (content = AgentConnectExchange),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("machine_bearer" = [])));
#[utoipa::path(post, path = "/api/machine/organizations/{org}/workspaces/{workspace}/agents/{agent}/connect-claim", operation_id = "claim_auto_connect",
    request_body(content = AgentConnectClaim),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("machine_bearer" = [])),
    responses((status = 200, description = "Auto-connect intent consumed and Agent Credential issued once", body = AgentCredentialIssued,
        headers(("Cache-Control" = String, description = "no-store"))),
        (status = "default", description = "Authentication or action failed", body = AuthFailure)))]
#[allow(dead_code)]
pub(crate) fn claim_auto_connect() {}
json_endpoint!(binding_manifest, get "/api/machine/bindings", 200 "Current binding version and workspace count" => MachineBindingManifest,
    security(("machine_bearer" = [])));
#[utoipa::path(get, path = "/api/machine/bindings/pages", operation_id = "binding_page",
    params(MachineBindingPageQuery), security(("machine_bearer" = [])),
    responses((status = 200, description = "Bounded page of Workspace, Agent, and project root bindings", body = MachineBindingPage,
        headers(("Cache-Control" = String, description = "no-store"))),
        (status = 409, description = "Binding version changed; restart at the manifest", body = AuthFailure),
        (status = "default", description = "Authentication or action failed", body = AuthFailure)))]
#[allow(dead_code)]
fn binding_page() {}
endpoint!(publish_directories, put "/api/machine/project-directories", 204 "Machine directory list replaced",
    request_body (content = ProjectDirectories),
    security(("machine_bearer" = [])));
endpoint!(publish_directories_v2, put "/api/machine/project-directories/v2", 204 "Machine directories and harness suggestions replaced",
    request_body (content = ProjectDirectoriesV2), security(("machine_bearer" = [])));

endpoint!(report_runtime_state, put "/api/machine/runtime-state", 204 "Machine capabilities and supplied Agent observations recorded atomically",
    request_body (content = ReportRuntimeState),
    params(("X-OwlSpace-Binding-Version" = Option<i64>, Header, description = "Binding version used to assemble this report")),
    security(("machine_bearer" = [])));
json_endpoint!(agent_workspace_instructions, get "/api/machine/organizations/{org}/workspaces/{workspace}/instructions", 200 "Workspace instructions for an Agent or all-surface Scoped PAT" => Instructions,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path)),
    security(("agent_bearer" = []), ("scoped_pat" = [])));
json_endpoint!(bearer_machine_instructions, get "/api/machine/organizations/{org}/workspaces/{workspace}/machines/{machine}/instructions", 200 "Machine instructions for an authorized human or an Agent of this Machine" => Instructions,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("agent_bearer" = []), ("scoped_pat" = [])));
json_endpoint!(bearer_agent_instructions, get "/api/machine/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/instructions", 200 "Agent instructions for an authorized human or the addressed Agent" => Instructions,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("agent_bearer" = []), ("scoped_pat" = [])));

use crate::runtime_accounts::{
    AgentRuntimeUsage, MachineRuntimeAccounts, ReportRuntimeAccounts, RuntimeAccountReportReceipt,
    RuntimeLogin, RuntimeLoginClaim, RuntimeLoginUpdate, SetRuntimeAccountPolicy,
    SetRuntimeUsageSharing, StartRuntimeLogin,
};

json_endpoint!(runtime_accounts, get "/api/browser/organizations/{org}/machines/{machine}/runtime-accounts", 200 "Owner-only Machine runtime accounts" => MachineRuntimeAccounts,
    params(("org" = Uuid, Path), ("machine" = Uuid, Path)),
    security(("browser_session" = [])));
json_endpoint!(agent_runtime_usage, get "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/runtime-usage", 200 "Effective Agent account usage" => AgentRuntimeUsage,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("browser_session" = [])));
endpoint!(set_runtime_usage_sharing, put "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/runtime-usage", 204 "Agent usage sharing updated",
    request_body(content = SetRuntimeUsageSharing),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(set_runtime_account_policy, put "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/agents/{agent}/runtime-account", 204 "Agent runtime account policy updated",
    request_body(content = SetRuntimeAccountPolicy),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("agent" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(start_runtime_login, post "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/runtime-logins/{operation}", 200 "Device login started or already recorded" => RuntimeLogin,
    request_body(content = StartRuntimeLogin),
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("operation" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(renew_runtime_login, put "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/runtime-logins/{operation}", 200 "Browser lease and device login status" => RuntimeLogin,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("operation" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(cancel_runtime_login, delete "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/runtime-logins/{operation}", 200 "Device login cancelled or already terminal" => RuntimeLogin,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("operation" = Uuid, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
json_endpoint!(report_runtime_accounts, put "/api/machine/runtime-accounts", 200 "Binding-scoped directory replaced and unconfirmed slots reconciled" => RuntimeAccountReportReceipt,
    request_body(content = ReportRuntimeAccounts),
    security(("machine_bearer" = [])));
json_endpoint!(claim_runtime_login, post "/api/machine/runtime-logins/claim", 200 "One-time device login lease, if pending" => Option<RuntimeLoginClaim>,
    security(("machine_bearer" = [])));
endpoint!(update_runtime_login, put "/api/machine/runtime-logins/{operation}", 204 "Device login lease renewed or outcome recorded",
    request_body(content = RuntimeLoginUpdate), params(("operation" = Uuid, Path)),
    security(("machine_bearer" = [])));

json_endpoint!(runtime_option_catalog, get "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/runtime-options/{harness}", 200 "Cached owner-only option catalog" => RuntimeOptionCatalog,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("harness" = RuntimeCatalogHarness, Path)),
    security(("browser_session" = [])));
json_endpoint!(refresh_runtime_option_catalog, post "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/runtime-options/{harness}", 200 "Cached result or explicit non-session preview request" => RuntimeOptionCatalog,
    params(("org" = Uuid, Path), ("workspace" = Uuid, Path), ("machine" = Uuid, Path), ("harness" = RuntimeCatalogHarness, Path)),
    security(("browser_session" = [], "origin" = [], "csrf" = [])));
endpoint!(report_runtime_option_catalog, put "/api/machine/runtime-option-catalog", 204 "Options preview resolved",
    request_body(content = ReportRuntimeOptionCatalog), security(("machine_bearer" = [])));
