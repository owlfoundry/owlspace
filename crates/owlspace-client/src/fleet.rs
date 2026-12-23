use owlspace_types::runtime_accounts::{
    ReportRuntimeAccounts, RuntimeAccountReportReceipt, RuntimeLoginClaim, RuntimeLoginUpdate,
};
use owlspace_types::{
    HealthResponse, MachineCapabilitiesResponse,
    fleet::{
        AgentConnectExchange, AgentCredentialIssued, EnrollmentApproval, EnrollmentInspection,
        EnrollmentRedemption, Instructions, MachineBindingSnapshot, MachineCredentialIssued,
        ProjectDirectories, ReportRuntimeState,
    },
};
use uuid::Uuid;

use crate::{MachineClient, OwlSpaceClient, WorkspaceClient, transport::endpoint};

impl OwlSpaceClient {
    endpoint!(health() -> HealthResponse, General, json, GET, "/healthz");
    endpoint!(capabilities() -> MachineCapabilitiesResponse, General, json, GET, "/api/machine/capabilities");
    endpoint!(
        inspect_enrollment(request: &EnrollmentInspection) -> EnrollmentApproval,
        General,
        json_read,
        POST,
        "/api/machine/enrollments/inspect",
        json(request)
    );
    endpoint!(
        redeem_enrollment(request: &EnrollmentRedemption) -> MachineCredentialIssued,
        General,
        json,
        POST,
        "/api/machine/enrollments/redeem",
        json(request)
    );
}

impl MachineClient {
    endpoint!(
        exchange_agent_connect_code(
            organization: Uuid,
            workspace: Uuid,
            agent: Uuid,
            request: &AgentConnectExchange,
        ) -> AgentCredentialIssued,
        General,
        json,
        POST,
        format!(
            "/api/machine/organizations/{organization}/workspaces/{workspace}/agents/{agent}/connect-exchange"
        ),
        json(request)
    );
    endpoint!(get_bindings() -> MachineBindingSnapshot, General, json, GET, "/api/machine/bindings", query(&[("project_wire_version", 2)]));
    endpoint!(
        put_project_directories(request: &ProjectDirectories) -> (),
        General,
        empty,
        PUT,
        "/api/machine/project-directories",
        json(request)
    );
    endpoint!(
        put_runtime_state(request: &ReportRuntimeState) -> (),
        General,
        empty,
        PUT,
        "/api/machine/runtime-state",
        json(request)
    );
    endpoint!(
        put_runtime_accounts(request: &ReportRuntimeAccounts) -> RuntimeAccountReportReceipt,
        General,
        json,
        PUT,
        "/api/machine/runtime-accounts",
        json(request)
    );
    endpoint!(claim_runtime_login() -> Option<RuntimeLoginClaim>, General, json, POST, "/api/machine/runtime-logins/claim");
    endpoint!(
        update_runtime_login(operation: Uuid, request: &RuntimeLoginUpdate) -> (),
        General,
        empty,
        PUT,
        format!("/api/machine/runtime-logins/{operation}"),
        json(request)
    );
}

impl<C> WorkspaceClient<C> {
    endpoint!(workspace_instructions() -> Instructions, General, json, GET, "/instructions");
    endpoint!(
        machine_instructions(machine: Uuid) -> Instructions,
        General,
        json,
        GET,
        format!("/machines/{machine}/instructions")
    );
    endpoint!(
        agent_instructions(machine: Uuid, agent: Uuid) -> Instructions,
        General,
        json,
        GET,
        format!("/machines/{machine}/agents/{agent}/instructions")
    );
}
