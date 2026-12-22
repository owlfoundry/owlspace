use std::sync::Arc;

use axum::http::HeaderMap;
use rmcp::model::{CallToolRequestParams, CallToolResult, ErrorData};
use serde::Serialize;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService, Caller, McpCaller, McpPrincipal},
    authority::WorkspaceScope,
    dispatch::{ManagedClaim, ManagedToolCaller, ManagedWorkerFence},
};

use super::{
    AgentMcp, AgentMcpOutcome, MAX_MCP_REQUEST_BYTES, MAX_RESPONSE, ToolResponseBudget,
    bound_result, groups, read, write_domain_error,
};

#[derive(Clone, Copy)]
pub(super) enum InvocationCaller<'a> {
    Bearer(&'a McpCaller),
    Managed(&'a ManagedToolCaller),
}

impl<'a> InvocationCaller<'a> {
    pub(super) fn bearer(self) -> Result<&'a McpCaller, ErrorData> {
        match self {
            Self::Bearer(caller) => Ok(caller),
            Self::Managed(_) => Err(read::hidden()),
        }
    }

    pub(super) fn workspace_caller(self) -> Caller<'a> {
        match self {
            Self::Bearer(caller) => read::workspace_caller(caller),
            Self::Managed(caller) => Caller::Managed(caller),
        }
    }

    pub(super) async fn begin_read(
        self,
        auth: &AuthService,
    ) -> Result<Transaction<'_, Postgres>, AuthError> {
        match self {
            Self::Bearer(_) => auth.begin_read().await,
            Self::Managed(caller) => caller.begin_read(auth, caller.scope()).await,
        }
    }

    pub(super) async fn read_workspace(
        self,
        auth: &AuthService,
        tx: &mut Transaction<'_, Postgres>,
        workspace: Uuid,
    ) -> Result<(WorkspaceScope, Option<McpPrincipal>), AuthError> {
        match self {
            Self::Bearer(caller) => caller
                .read_workspace(auth, tx, workspace)
                .await
                .map(|(scope, actor)| (scope, Some(actor))),
            Self::Managed(caller) if caller.scope().workspace_id == workspace => {
                Ok((caller.scope(), None))
            }
            Self::Managed(_) => Err(AuthError::NotFound),
        }
    }

    pub(super) fn managed_cursor(
        caller: &ManagedToolCaller,
        selector: impl Serialize,
    ) -> Result<Vec<u8>, ErrorData> {
        serde_json::to_vec(&(
            "managed_tool",
            caller.scope().organization_id,
            caller.scope().workspace_id,
            caller.generation(),
            selector,
        ))
        .map_err(|_| read::internal())
    }
}

pub(super) fn supports(target: groups::Target, name: &str) -> bool {
    use groups::Handler;
    target.actor.allows(true)
        && match target.handler {
            Handler::Read => matches!(
                name,
                "list_boards"
                    | "list_columns"
                    | "list_cards"
                    | "get_card"
                    | "list_channels"
                    | "get_channel_messages"
                    | "get_channel_message"
                    | "get_card_comment"
                    | "list_space_files"
                    | "list_schedules"
                    | "list_event_triggers"
            ),
            Handler::Write => matches!(
                name,
                "create_card"
                    | "update_card"
                    | "move_card"
                    | "add_card_comment"
                    | "open_blocking_gate"
                    | "resolve_blocking_gate"
                    | "post_channel_message"
                    | "edit_channel_message"
                    | "create_schedule"
                    | "update_schedule"
                    | "set_schedule_state"
                    | "create_event_trigger"
                    | "update_event_trigger"
                    | "set_event_trigger_state"
                    | "get_attachment_download_url"
                    | "get_space_file_download_url"
                    | "promote_attachment_to_space_file"
            ),
            Handler::Skill => matches!(name, "list_skills" | "read_skill"),
            Handler::Context => matches!(
                name,
                "get_instructions" | "instruction_list" | "memory_file_view" | "memory_file_grep"
            ),
            Handler::Collaboration(_) => matches!(
                name,
                "create_board"
                    | "update_board"
                    | "create_column"
                    | "update_column"
                    | "retire_column"
                    | "add_card_dependency"
                    | "remove_card_dependency"
                    | "dispatch_card"
                    | "create_card_from_message"
                    | "list_attachments"
                    | "assign_card"
                    | "list_schedule_runs"
                    | "get_schedule_run"
                    | "list_trigger_runs"
                    | "get_trigger_run"
                    | "list_agents"
                    | "list_members"
            ),
            _ => false,
        }
}

impl AgentMcp {
    /// Invoke an MCP tool as the active Workspace-owned Agent of a managed delivery.
    /// The generation, anchor, runtime worker lease, and live authority are rechecked
    /// in Core's operation transaction. The invocation has no bearer or personal scope.
    pub async fn call_managed_tool(
        &self,
        claim: &ManagedClaim,
        generation: Uuid,
        worker: Arc<dyn ManagedWorkerFence>,
        request: CallToolRequestParams,
    ) -> AgentMcpOutcome {
        let work = async {
            if serde_json::to_vec(&request)
                .map_err(|_| read::internal())?
                .len()
                > MAX_MCP_REQUEST_BYTES
            {
                return Err(ErrorData::invalid_params(
                    "MCP request exceeds the byte limit",
                    None,
                ));
            }
            let _permit = self.permit(false)?;
            let caller = ManagedToolCaller::new(claim, generation, worker);
            let headers = HeaderMap::new();
            if request.name == groups::DISCOVER {
                return self
                    .server
                    .discover_managed_tools(&caller, request, ToolResponseBudget(MAX_RESPONSE))
                    .await;
            }
            let groups::Invocation { target, request } =
                self.server.decode_target(&request, &headers)?;
            if !supports(target, &request.name) {
                return Err(read::hidden());
            }
            let result: Result<CallToolResult, ErrorData> = match target.handler {
                groups::Handler::Read => {
                    let budget = matches!(
                        request.name.as_ref(),
                        "get_channel_messages" | "get_channel_message" | "get_card_comment"
                    )
                    .then_some(ToolResponseBudget(MAX_RESPONSE));
                    self.server
                        .call_read_as(InvocationCaller::Managed(&caller), request, true, budget)
                        .await
                }
                groups::Handler::Write => {
                    self.server
                        .call_write_managed(&caller, request, &headers)
                        .await
                }
                groups::Handler::Context => {
                    self.server
                        .call_managed_context_read(
                            &caller,
                            request,
                            ToolResponseBudget(MAX_RESPONSE),
                        )
                        .await
                }
                groups::Handler::Skill => {
                    self.server
                        .call_skill_tool(InvocationCaller::Managed(&caller), request)
                        .await
                }
                groups::Handler::Collaboration(route) => {
                    self.server
                        .call_collaboration(
                            InvocationCaller::Managed(&caller),
                            request,
                            route,
                            &headers,
                            target.requires_idempotency_key,
                        )
                        .await
                }
                _ => Err(read::hidden()),
            };
            bound_result(result.or_else(write_domain_error))
        };
        Box::pin(self.collect_tool(work)).await
    }
}
