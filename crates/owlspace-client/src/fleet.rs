use std::collections::{BTreeMap, HashMap};

use owlspace_types::runtime_accounts::{
    ReportRuntimeAccounts, RuntimeAccountReportReceipt, RuntimeLoginClaim, RuntimeLoginUpdate,
};
use owlspace_types::{
    HealthResponse, MachineCapabilitiesResponse,
    fleet::{
        AgentConnectClaim, AgentConnectExchange, AgentCredentialIssued, BoundProject,
        EnrollmentApproval, EnrollmentInspection, EnrollmentRedemption, Instructions,
        MAX_PROJECT_REPORT_BYTES, MachineBinding, MachineBindingEntry, MachineBindingManifest,
        MachineBindingPage, MachineBindingPageQuery, MachineBindingSnapshot,
        MachineCredentialIssued, ProjectDirectories, ProjectDirectoriesV2, ProjectRoot,
        RUNTIME_STATE_BINDING_VERSION, ReportRuntimeState,
    },
};
use uuid::Uuid;

use crate::{ClientError, MachineClient, OwlSpaceClient, WorkspaceClient, transport::endpoint};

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
    endpoint!(
        claim_auto_connect(
            organization: Uuid,
            workspace: Uuid,
            agent: Uuid,
            request: &AgentConnectClaim,
        ) -> AgentCredentialIssued,
        General,
        json,
        POST,
        format!(
            "/api/machine/organizations/{organization}/workspaces/{workspace}/agents/{agent}/connect-claim"
        ),
        json(request)
    );
    endpoint!(get_binding_manifest() -> MachineBindingManifest, General, json, GET, "/api/machine/bindings");
    endpoint!(
        get_binding_page(query: &MachineBindingPageQuery) -> MachineBindingPage,
        General,
        json,
        GET,
        "/api/machine/bindings/pages",
        query(query)
    );

    /// Assemble all pages from a single binding version, restarting if that version moves.
    ///
    /// # Errors
    /// Returns an HTTP or protocol error, or a conflict after repeated concurrent updates.
    pub async fn get_bindings(&self) -> Result<MachineBindingSnapshot, ClientError> {
        for attempt in 0..3 {
            let manifest = self.get_binding_manifest().await?;
            match self.read_bindings(&manifest).await {
                Err(ClientError::Conflict(_)) if attempt < 2 => (),
                result => return result,
            }
        }
        unreachable!("the final attempt returns its result")
    }

    async fn read_bindings(
        &self,
        manifest: &MachineBindingManifest,
    ) -> Result<MachineBindingSnapshot, ClientError> {
        let mut cursor = None;
        let mut accumulator = Bindings::default();
        loop {
            let page = self
                .get_binding_page(&MachineBindingPageQuery {
                    binding_version: manifest.binding_version,
                    cursor: cursor.clone(),
                })
                .await?;
            if page.binding_version != manifest.binding_version
                || page.next_cursor.is_some()
                    && (page.next_cursor == cursor || page.entries.is_empty())
            {
                return Err(ClientError::Protocol);
            }
            for entry in page.entries {
                accumulator.push(entry)?;
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                return accumulator.finish(manifest);
            }
        }
    }

    /// Replace the reported Machine directory catalog within the shared JSON wire budget.
    ///
    /// # Errors
    /// Returns HTTP 413 if the serialized report exceeds the shared request budget.
    pub async fn put_project_directories(
        &self,
        request: &ProjectDirectories,
    ) -> Result<(), ClientError> {
        self.put_directory_report("/api/machine/project-directories", request)
            .await
    }

    /// Replace directories and their harness suggestions.
    /// # Errors
    /// Returns an HTTP, transport, or serialization error. The caller handles rolling compatibility.
    pub async fn put_project_directories_v2(
        &self,
        request: &ProjectDirectoriesV2,
    ) -> Result<(), ClientError> {
        self.put_directory_report("/api/machine/project-directories/v2", request)
            .await
    }

    async fn put_directory_report(
        &self,
        path: &str,
        request: &impl serde::Serialize,
    ) -> Result<(), ClientError> {
        let body = serde_json::to_vec(request).map_err(|_| ClientError::Protocol)?;
        if body.len() > MAX_PROJECT_REPORT_BYTES {
            return Err(ClientError::HttpStatus(
                reqwest::StatusCode::PAYLOAD_TOO_LARGE,
            ));
        }
        let request = self
            .request(reqwest::Method::PUT, path)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body);
        crate::transport::empty(request, crate::error::Surface::General).await
    }
    endpoint!(
        put_runtime_option_catalog(
            request: &owlspace_types::fleet::ReportRuntimeOptionCatalog,
        ) -> (),
        General,
        empty,
        PUT,
        "/api/machine/runtime-option-catalog",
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
    /// Report against the exact binding snapshot used to compute effective settings.
    ///
    /// # Errors
    /// Returns conflict if the binding version changed before the report committed.
    pub async fn put_runtime_state_for_binding(
        &self,
        version: i64,
        report: &ReportRuntimeState,
    ) -> Result<(), ClientError> {
        let request = self
            .request(reqwest::Method::PUT, "/api/machine/runtime-state")
            .header(RUNTIME_STATE_BINDING_VERSION, version.to_string())
            .json(report);
        crate::transport::empty(request, crate::error::Surface::General).await
    }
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

#[derive(Default)]
struct Bindings {
    workspaces: BTreeMap<Uuid, MachineBinding>,
    projects: BTreeMap<(Uuid, Uuid), ProjectRows>,
}

struct ProjectRows {
    primary_root_id: Uuid,
    roots: Vec<(i16, ProjectRoot)>,
    mappings: HashMap<Uuid, String>,
}

impl Bindings {
    fn push(&mut self, entry: MachineBindingEntry) -> Result<(), ClientError> {
        match entry {
            MachineBindingEntry::Workspace {
                workspace_id,
                name,
                default_agent_id,
                default_project_id,
            } => {
                if self
                    .workspaces
                    .insert(
                        workspace_id,
                        MachineBinding {
                            workspace_id,
                            workspace_name: name,
                            default_agent_id,
                            default_project_id,
                            projects: Vec::new(),
                            agents: Vec::new(),
                        },
                    )
                    .is_some()
                {
                    return Err(ClientError::Protocol);
                }
            }
            MachineBindingEntry::Agent {
                workspace_id,
                agent,
            } => {
                self.workspaces
                    .get_mut(&workspace_id)
                    .ok_or(ClientError::Protocol)?
                    .agents
                    .push(agent);
            }
            MachineBindingEntry::ProjectRoot {
                workspace_id,
                project_id,
                primary_root_id,
                position,
                root,
                path,
            } => {
                let project = self
                    .projects
                    .entry((workspace_id, project_id))
                    .or_insert_with(|| ProjectRows {
                        primary_root_id,
                        roots: Vec::new(),
                        mappings: HashMap::new(),
                    });
                if project.primary_root_id != primary_root_id {
                    return Err(ClientError::Protocol);
                }
                if let Some(path) = path {
                    project.mappings.insert(root.root_id, path);
                }
                project.roots.push((position, root));
            }
        }
        Ok(())
    }

    fn finish(
        mut self,
        manifest: &MachineBindingManifest,
    ) -> Result<MachineBindingSnapshot, ClientError> {
        if usize::try_from(manifest.workspace_count).ok() != Some(self.workspaces.len()) {
            return Err(ClientError::Protocol);
        }
        for ((workspace, project_id), mut rows) in self.projects {
            rows.roots
                .sort_unstable_by_key(|(position, root)| (*position, root.root_id));
            self.workspaces
                .get_mut(&workspace)
                .ok_or(ClientError::Protocol)?
                .projects
                .push(BoundProject {
                    project_id,
                    primary_root_id: rows.primary_root_id,
                    roots: rows.roots.into_iter().map(|(_, root)| root).collect(),
                    mappings: rows.mappings,
                });
        }
        Ok(MachineBindingSnapshot {
            organization_id: manifest.organization_id,
            machine_id: manifest.machine_id,
            binding_version: manifest.binding_version,
            bindings: self.workspaces.into_values().collect(),
            runtime_option_catalog_request: manifest.runtime_option_catalog_request,
        })
    }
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
