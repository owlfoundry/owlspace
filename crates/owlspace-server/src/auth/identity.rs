//! Live bearer identity, shared by Machine HTTP and Remote MCP.

use std::collections::HashMap;

use axum::{Extension, Json, extract::State, http::HeaderMap};
use owlspace_types::{
    administration::WorkspaceStatus,
    auth::PatScope,
    fleet::{AgentPermission, DeliveryPurpose, MachineKind},
    identity::{
        AgentIdentity, EffectiveCapabilities, GrantedWorkspace, HumanCredentialKind, HumanIdentity,
        HumanOrganizationIdentity, MachineIdentity, OrganizationIdentity, OwnerIdentity, WhoAmI,
        WorkspaceIdentity,
    },
};
use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;
use sqlx::{Postgres, Transaction, types::Json as SqlJson};
use uuid::Uuid;

use super::{AuthError, AuthService, BearerSurface, McpCaller, Result, extract::ApiQuery};
use crate::authority::{AuthorityError, HumanCaller, OrgAction, WorkspaceAction, WorkspaceScope};
use crate::feed::{CursorCodec, Feed};

#[derive(Default, Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
#[serde(deny_unknown_fields)]
pub(crate) struct WhoAmIQuery {
    pub cursor: Option<String>,
    #[schemars(range(min = 1, max = 50), extend("x-mcp-default" = 50))]
    pub limit: Option<u16>,
}

pub(super) async fn http(
    State(auth): State<AuthService>,
    Extension(feed): Extension<Feed>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<WhoAmIQuery>,
) -> Result<Json<WhoAmI>> {
    Ok(Json(
        auth.whoami(
            super::parse_bearer(&headers)?,
            BearerSurface::Machine,
            &feed.cursor,
            query,
        )
        .await?,
    ))
}

impl AuthService {
    pub(crate) async fn whoami(
        &self,
        token: &str,
        surface: BearerSurface,
        cursor: &CursorCodec,
        query: WhoAmIQuery,
    ) -> Result<WhoAmI> {
        let mut tx = self.begin_read().await?;
        let caller = self
            .authenticate_bearer_snapshot(&mut tx, token, surface)
            .await?;
        let who = if caller.is_agent {
            if query.cursor.is_some() || query.limit.is_some() {
                return Err(AuthError::Invalid);
            }
            self.agent_identity_summary(&mut tx, &caller).await?
        } else {
            self.human_identity_summary(&mut tx, &caller, cursor, &query)
                .await?
        };
        tx.commit().await?;
        Ok(who)
    }

    async fn agent_identity_summary(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: &McpCaller,
    ) -> Result<WhoAmI> {
        let workspace_id = *caller
            .workspaces
            .keys()
            .next()
            .ok_or(AuthError::Unauthorized)?;
        let scope = WorkspaceScope {
            workspace_id,
            organization_id: caller.organization_id,
        };
        let (profile, owner_admission) = self
            .agent_discovery(tx, caller.token.expose(), scope)
            .await?;
        let identity = profile.identity;
        owner_admission.authorize_agent_owner(identity.owner_account_id, WorkspaceAction::Read)?;
        let row: AgentRow = sqlx::query_as(
            "SELECT o.name AS org_name, w.name AS workspace_name, to_jsonb(w.status) AS status,
             a.name AS agent_name, to_jsonb(a.permissions) AS permissions, to_jsonb(a.delivery_purposes) AS purposes,
             COALESCE(b.default_agent_id = a.id, false) AS is_default_agent,
             m.name AS machine_name, to_jsonb(m.kind) AS machine_kind, account.display_name AS owner_name
             FROM agents a
             JOIN organizations o ON a.organization_id = o.id
             JOIN workspaces w ON (a.organization_id,a.workspace_id) = (w.organization_id,w.id)
             JOIN machines m ON (a.organization_id,a.machine_id) = (m.organization_id,m.id)
             JOIN workspace_machines b ON (a.organization_id,a.workspace_id,a.machine_id) = (b.organization_id,b.workspace_id,b.machine_id)
             JOIN accounts account ON a.owner_account_id = account.id
             WHERE (a.organization_id,a.workspace_id,a.id) = ($1,$2,$3)",
        )
        .bind(scope.organization_id).bind(scope.workspace_id).bind(identity.agent_id)
        .fetch_one(&mut **tx).await?;
        let writes = write_allowed(self, tx, scope.organization_id).await?;
        let has = |permission, action| {
            row.permissions.0.contains(&permission)
                && owner_admission
                    .authorize_agent_owner(identity.owner_account_id, action)
                    .is_ok()
        };
        let effective_capabilities = EffectiveCapabilities {
            read: has(AgentPermission::Read, WorkspaceAction::Read),
            write: writes && has(AgentPermission::Write, WorkspaceAction::Write),
            automation_write: writes
                && has(
                    AgentPermission::AutomationWrite,
                    WorkspaceAction::AutomationWrite,
                ),
        };
        Ok(WhoAmI::Agent {
            organization: OrganizationIdentity {
                id: scope.organization_id,
                name: row.org_name,
            },
            workspace: WorkspaceIdentity {
                id: scope.workspace_id,
                name: row.workspace_name,
                status: row.status.0,
            },
            agent: Box::new(AgentIdentity {
                agent_id: identity.agent_id,
                principal_id: identity.principal_id,
                name: row.agent_name,
                permissions: row.permissions.0,
                delivery_purposes: row.purposes.0,
                is_default_agent: row.is_default_agent,
            }),
            owner: OwnerIdentity {
                account_id: identity.owner_account_id,
                principal_id: owner_admission.principal_id,
                display_name: row.owner_name,
            },
            machine: MachineIdentity {
                machine_id: identity.machine_id,
                name: row.machine_name,
                kind: row.machine_kind.0,
            },
            effective_capabilities,
        })
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one live identity and Workspace page snapshot"
    )]
    async fn human_identity_summary(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: &McpCaller,
        cursor: &CursorCodec,
        query: &WhoAmIQuery,
    ) -> Result<WhoAmI> {
        let account_id = caller.account_id.ok_or(AuthError::Unauthorized)?;
        let org = caller.organization_id;
        let authorized = self
            .authority()
            .authorizer()
            .organization(tx, HumanCaller { account_id }, org, OrgAction::Discover)
            .await?;
        let role = authorized.organization_role.into();
        let (name, display_name): (String, String) = sqlx::query_as(
            "SELECT o.name, a.display_name FROM organizations o CROSS JOIN accounts a WHERE o.id=$1 AND a.id=$2",
        ).bind(org).bind(account_id).fetch_one(&mut **tx).await?;
        let available: Vec<_> = caller
            .discovery_snapshot(self, tx)
            .await?
            .into_iter()
            .filter(|row| row.admitted(WorkspaceAction::Read).is_some())
            .collect();
        let binding = serde_json::to_vec(&(
            "whoami",
            org,
            account_id,
            caller.credential_id,
            role,
            &caller.workspaces,
        ))
        .map_err(|_| AuthError::Internal)?;
        let after: Option<Uuid> = query
            .cursor
            .as_deref()
            .map(|at| cursor.verify(&binding, at))
            .transpose()?;
        let limit =
            usize::try_from(crate::feed::page_limit(query.limit)?).expect("bounded page size");
        let mut page: Vec<_> = available
            .into_iter()
            .filter(|row| after.is_none_or(|after| row.scope.workspace_id > after))
            .take(limit + 1)
            .collect();
        let next_cursor = if page.len() > limit {
            page.pop();
            Some(cursor.sign(
                &binding,
                page.last().expect("positive limit").scope.workspace_id,
            )?)
        } else {
            None
        };
        let ids: Vec<_> = page.iter().map(|row| row.scope.workspace_id).collect();
        let names: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT id,name FROM workspaces WHERE organization_id=$1 AND id=ANY($2)",
        )
        .bind(org)
        .bind(ids)
        .fetch_all(&mut **tx)
        .await?;
        let writes = write_allowed(self, tx, org).await?;
        let mut names: HashMap<_, _> = names.into_iter().collect();
        let workspaces = page
            .into_iter()
            .filter_map(|row| {
                let workspace_id = row.scope.workspace_id;
                let name = names.remove(&workspace_id)?;
                Some(GrantedWorkspace {
                    workspace_id,
                    name,
                    status: if row.admission.active {
                        WorkspaceStatus::Active
                    } else {
                        WorkspaceStatus::Archived
                    },
                    principal_id: row.admission.principal_id,
                    workspace_role: row.admission.workspace_role.map(Into::into),
                    granted_scope: if caller.workspaces[&workspace_id] == "write" {
                        PatScope::Write
                    } else {
                        PatScope::Read
                    },
                    effective_capabilities: EffectiveCapabilities {
                        read: true,
                        write: writes && row.admitted(WorkspaceAction::Write).is_some(),
                        automation_write: writes
                            && row.admitted(WorkspaceAction::AutomationWrite).is_some(),
                    },
                })
            })
            .collect();
        let credential_kind = if caller
            .token
            .expose()
            .starts_with(super::oauth::ACCESS_PREFIX)
        {
            HumanCredentialKind::Oauth
        } else {
            HumanCredentialKind::Pat
        };
        Ok(WhoAmI::Human {
            credential_kind,
            human: HumanIdentity {
                account_id,
                display_name,
            },
            organization: HumanOrganizationIdentity {
                id: org,
                name,
                role,
            },
            workspaces,
            next_cursor,
        })
    }
}

pub(crate) async fn write_allowed(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    org: Uuid,
) -> Result<bool> {
    match auth.authority().check_write_access(tx, org).await {
        Ok(()) => Ok(true),
        Err(AuthorityError::OrganizationSuspended | AuthorityError::Denied) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

#[derive(sqlx::FromRow)]
struct AgentRow {
    org_name: String,
    workspace_name: String,
    status: SqlJson<WorkspaceStatus>,
    agent_name: String,
    permissions: SqlJson<Vec<AgentPermission>>,
    purposes: SqlJson<Vec<DeliveryPurpose>>,
    is_default_agent: bool,
    machine_name: String,
    machine_kind: SqlJson<MachineKind>,
    owner_name: String,
}
