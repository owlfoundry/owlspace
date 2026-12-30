//! Workspace collaboration directory without fleet configuration or group topology.

use std::collections::{HashMap, HashSet};

use axum::{
    Extension, Json, Router,
    extract::{FromRequestParts, Path, State},
    http::request::Parts,
    routing::get,
};
use futures_util::{StreamExt, stream};
use owlspace_types::{
    fleet::{AgentPermission, AgentPresence, DeliveryPurpose, MachineKind},
    identity::{
        DirectoryAgent, DirectoryAgents, DirectoryMember, DirectoryMembers, HumanIdentity,
        MachineIdentity,
    },
};
use serde::Deserialize;
use sqlx::{Postgres, Transaction, types::Json as SqlJson};
use uuid::Uuid;

use crate::auth::{
    AuthError, AuthService, BearerSurface, McpPrincipal, Result, extract::ApiQuery,
    identity::write_allowed,
};
use crate::{
    authority::{WorkspaceAction, WorkspaceScope, group_machine_grants},
    channels::Reader,
    dispatch::{ExecutionTarget, ToolAccess, busy_agents, resolve_presence},
    feed::roster_rows,
    files::http::{Credential, Surface},
    kanban::http::McpManaged,
};

pub(crate) fn routes() -> Router<AuthService> {
    Router::new()
        .route(
            "/api/machine/organizations/{org}/workspaces/{workspace}/directory/members",
            get(members),
        )
        .route(
            "/api/machine/organizations/{org}/workspaces/{workspace}/directory/agents",
            get(agents),
        )
        .layer(Extension(Surface::Machine))
}

#[derive(Deserialize)]
struct DirectoryPath {
    org: Uuid,
    workspace: Uuid,
}

impl From<DirectoryPath> for WorkspaceScope {
    fn from(path: DirectoryPath) -> Self {
        Self {
            organization_id: path.org,
            workspace_id: path.workspace,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MembersQuery {
    pub query: Option<String>,
    pub cursor: Option<Uuid>,
    pub limit: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AgentsQuery {
    pub query: Option<String>,
    pub cursor: Option<Uuid>,
    pub limit: Option<u16>,
    #[serde(default)]
    pub dispatchable_only: bool,
}

enum DirectoryCaller {
    Bearer(String, BearerSurface),
    Managed(McpManaged),
}

impl FromRequestParts<AuthService> for DirectoryCaller {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, auth: &AuthService) -> Result<Self> {
        if let Some(managed) = parts.extensions.get::<McpManaged>() {
            return Ok(Self::Managed(managed.clone()));
        }
        let Credential::Bearer(token, surface) =
            Credential::from_request_parts(parts, auth).await?
        else {
            return Err(AuthError::Unauthorized);
        };
        Ok(Self::Bearer(token, surface))
    }
}

async fn members(
    State(auth): State<AuthService>,
    Path(path): Path<DirectoryPath>,
    caller: DirectoryCaller,
    ApiQuery(query): ApiQuery<MembersQuery>,
) -> Result<Json<DirectoryMembers>> {
    Ok(Json(
        auth.directory_members(caller, path.into(), query).await?,
    ))
}

async fn agents(
    State(auth): State<AuthService>,
    Path(path): Path<DirectoryPath>,
    caller: DirectoryCaller,
    ApiQuery(query): ApiQuery<AgentsQuery>,
) -> Result<Json<DirectoryAgents>> {
    Ok(Json(
        auth.directory_agents(caller, path.into(), query).await?,
    ))
}

struct Admission {
    reader: Reader,
    human: Option<Uuid>,
    agent: Option<Uuid>,
    owner: Option<Uuid>,
    dispatch_principals: Vec<Option<Uuid>>,
    managed: Option<ToolAccess>,
}

impl AuthService {
    async fn directory_admission(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        token: &str,
        surface: BearerSurface,
        scope: WorkspaceScope,
    ) -> Result<Admission> {
        let caller = self
            .authenticate_bearer_snapshot(tx, token, surface)
            .await?;
        if caller.organization_id != scope.organization_id {
            return Err(AuthError::NotFound);
        }
        let row = caller
            .discovery_snapshot(self, tx)
            .await?
            .into_iter()
            .find(|row| row.scope == scope)
            .ok_or(AuthError::NotFound)?;
        let (reader, human, agent, owner) = match row
            .admitted(WorkspaceAction::Read)
            .ok_or(AuthError::NotFound)?
        {
            McpPrincipal::Human(human) => (
                Reader::human(human.account_id, row.admission),
                Some(human.account_id),
                None,
                None,
            ),
            McpPrincipal::Agent(agent) => (
                Reader::agent(agent.agent_id),
                None,
                Some(agent.agent_id),
                Some(agent.owner_account_id),
            ),
        };
        let mut dispatch_principals = Vec::new();
        if write_allowed(self, tx, scope.organization_id).await? {
            if let Some(agent) = row.agent {
                if ["write", "dispatch"].iter().all(|required| {
                    agent
                        .permissions
                        .iter()
                        .any(|permission| permission == required)
                }) && let Ok(owner) = row
                    .admission
                    .authorize_agent_owner(row.account, WorkspaceAction::Write)
                {
                    dispatch_principals
                        .extend([owner.principal_id, Some(agent.identity.principal_id)]);
                }
            } else if let Some(McpPrincipal::Human(human)) = row.admitted(WorkspaceAction::Write) {
                dispatch_principals.push(human.principal_id);
            }
        }
        Ok(Admission {
            reader,
            human,
            agent,
            owner,
            dispatch_principals,
            managed: None,
        })
    }

    async fn directory_snapshot(
        &self,
        scope: WorkspaceScope,
        caller: &DirectoryCaller,
    ) -> Result<(Transaction<'_, Postgres>, Admission)> {
        match caller {
            DirectoryCaller::Bearer(token, surface) => {
                let mut tx = self.begin_read().await?;
                let admission = self
                    .directory_admission(&mut tx, token, *surface, scope)
                    .await?;
                Ok((tx, admission))
            }
            DirectoryCaller::Managed(managed) => {
                let mut tx = managed.0.begin_read(self, scope).await?;
                let access = managed
                    .0
                    .authorize_in(&mut tx, scope, WorkspaceAction::Read)
                    .await?;
                let managed = if write_allowed(self, &mut tx, scope.organization_id).await? {
                    match managed
                        .0
                        .authorize_in(&mut tx, scope, WorkspaceAction::Write)
                        .await
                    {
                        Ok(access) => Some(access),
                        Err(AuthError::Authority(crate::authority::AuthorityError::Denied)) => None,
                        Err(error) => return Err(error),
                    }
                } else {
                    None
                };
                Ok((
                    tx,
                    Admission {
                        reader: Reader::managed(access),
                        human: None,
                        agent: Some(access.agent),
                        owner: None,
                        dispatch_principals: Vec::new(),
                        managed,
                    },
                ))
            }
        }
    }

    async fn directory_members(
        &self,
        caller: DirectoryCaller,
        scope: WorkspaceScope,
        query: MembersQuery,
    ) -> Result<DirectoryMembers> {
        let text = query_text(query.query.as_deref())?;
        let limit = crate::feed::page_limit(query.limit)?;
        let (mut tx, admission) = self.directory_snapshot(scope, &caller).await?;
        let mut rows = roster_rows(&mut tx, scope, query.cursor, text, limit + 1).await?;
        let next_cursor = page_end(&mut rows, limit, |row| row.account_id);
        tx.commit().await?;
        Ok(DirectoryMembers {
            items: rows
                .into_iter()
                .map(|row| DirectoryMember {
                    account_id: row.account_id,
                    principal_id: row.principal_id,
                    display_name: row.display_name,
                    presence: row.presence,
                    is_self: admission.human == Some(row.account_id),
                    is_my_owner: admission.owner == Some(row.account_id),
                })
                .collect(),
            next_cursor,
        })
    }

    async fn directory_agents(
        &self,
        caller: DirectoryCaller,
        scope: WorkspaceScope,
        query: AgentsQuery,
    ) -> Result<DirectoryAgents> {
        let text = query_text(query.query.as_deref())?;
        let limit = crate::feed::page_limit(query.limit)?;
        let (mut tx, admission) = self.directory_snapshot(scope, &caller).await?;
        if query.dispatchable_only
            && admission.dispatch_principals.is_empty()
            && admission.managed.is_none()
        {
            return Ok(DirectoryAgents {
                items: Vec::new(),
                next_cursor: None,
            });
        }
        let mut rows = self
            .directory_agent_rows(&mut tx, scope, &admission, &query, text, limit)
            .await?;
        let next_cursor = page_end(&mut rows, limit, |(row, _)| row.id);
        let local_machines: Vec<_> = rows
            .iter()
            .filter_map(|(row, _)| {
                (row.kind.0 == MachineKind::LocalDaemon).then_some(row.machine_id)
            })
            .collect();
        let online: Vec<Uuid> = sqlx::query_scalar(
            "SELECT DISTINCT machine_id FROM ws_connections WHERE (organization_id,workspace_id)=($1,$2)
             AND machine_id=ANY($3) AND kind='machine' AND state='open' AND kick_requested_at IS NULL",
        ).bind(scope.organization_id).bind(scope.workspace_id).bind(local_machines).fetch_all(&mut *tx).await?;
        let agent_ids: Vec<_> = rows.iter().map(|(row, _)| row.id).collect();
        let busy: HashSet<_> = busy_agents(&mut tx, scope, admission.reader, &agent_ids)
            .await?
            .into_iter()
            .collect();
        tx.commit().await?;
        let items = stream::iter(rows)
            .map(|(row, can_dispatch)| {
                let online = online.contains(&row.machine_id);
                let busy = busy.contains(&row.id);
                async move {
                    let managed = row.kind.0 == MachineKind::ManagedService;
                    let presence = if row.credential_active {
                        resolve_presence(
                            self.executor_for(scope, row.machine_id, managed, row.byo),
                            ExecutionTarget {
                                workspace: scope,
                                machine_id: row.machine_id,
                                agent_id: row.id,
                            },
                            managed,
                            online,
                            busy,
                        )
                        .await
                    } else {
                        AgentPresence::Offline
                    };
                    DirectoryAgent {
                        agent_id: row.id,
                        principal_id: row.id,
                        name: row.name,
                        owner: row.owner_id.zip(row.owner_name).map(
                            |(account_id, display_name)| HumanIdentity {
                                account_id,
                                display_name,
                            },
                        ),
                        machine: MachineIdentity {
                            machine_id: row.machine_id,
                            name: row.machine_name,
                            kind: row.kind.0,
                        },
                        is_default_agent: row.is_default_agent,
                        is_self: admission.agent == Some(row.id),
                        presence,
                        credential_active: row.credential_active,
                        delivery_purposes: row.purposes.0,
                        can_dispatch,
                    }
                }
            })
            .buffered(16)
            .collect()
            .await;
        Ok(DirectoryAgents { items, next_cursor })
    }

    async fn directory_agent_rows(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        admission: &Admission,
        query: &AgentsQuery,
        text: Option<&str>,
        limit: i64,
    ) -> Result<Vec<(AgentRow, bool)>> {
        let mut results = Vec::new();
        let target = usize::try_from(limit + 1).expect("bounded page size");
        let batch = if query.dispatchable_only { 100 } else { target };
        let mut after = query.cursor;
        while results.len() < target {
            let rows = sqlx::query_as::<_, AgentRow>(AGENT_ROWS)
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(after)
                .bind(text)
                .bind(i64::try_from(batch).expect("bounded batch size"))
                .bind(query.dispatchable_only)
                .fetch_all(&mut **tx)
                .await?;
            let more = rows.len() == batch;
            after = rows.last().map(|row| row.id);
            let (grants, owners) = if admission.dispatch_principals.is_empty() {
                (HashSet::new(), HashMap::new())
            } else {
                let pairs = rows
                    .iter()
                    .filter(|row| row.dispatch_ready())
                    .flat_map(|row| {
                        admission
                            .dispatch_principals
                            .iter()
                            .map(move |principal| (row.machine_id, *principal))
                    })
                    .collect();
                let owner_ids: Vec<_> = rows.iter().filter_map(|row| row.owner_id).collect();
                (
                    group_machine_grants(tx, scope, pairs).await?,
                    self.authority()
                        .authorizer()
                        .workspace_admissions(tx, scope, &owner_ids)
                        .await?,
                )
            };
            for row in rows {
                let can_dispatch = if !row.dispatch_ready() {
                    false
                } else if let Some(access) = admission.managed {
                    crate::dispatch::managed_directory_dispatch(
                        tx,
                        self.authority().authorizer(),
                        scope,
                        access,
                        row.id,
                    )
                    .await?
                } else {
                    let owner_ok = row.owner_id.is_none_or(|id| {
                        owners.get(&id).is_some_and(|owner| {
                            owner
                                .authorize_agent_owner(id, WorkspaceAction::Write)
                                .is_ok()
                        })
                    });
                    owner_ok
                        && !admission.dispatch_principals.is_empty()
                        && admission
                            .dispatch_principals
                            .iter()
                            .all(|principal| grants.contains(&(row.machine_id, *principal)))
                };
                if !query.dispatchable_only || can_dispatch {
                    results.push((row, can_dispatch));
                    if results.len() == target {
                        break;
                    }
                }
            }
            if !more {
                break;
            }
        }
        Ok(results)
    }
}

fn query_text(text: Option<&str>) -> Result<Option<&str>> {
    let text = text.map(str::trim).filter(|text| !text.is_empty());
    if text.is_some_and(|text| text.len() > 512) {
        return Err(AuthError::Invalid);
    }
    Ok(text)
}

fn page_end<T>(rows: &mut Vec<T>, limit: i64, id: impl FnOnce(&T) -> Uuid) -> Option<Uuid> {
    if rows.len() == usize::try_from(limit + 1).expect("bounded page size") {
        rows.pop();
        rows.last().map(id)
    } else {
        None
    }
}

#[derive(sqlx::FromRow)]
struct AgentRow {
    id: Uuid,
    name: String,
    owner_id: Option<Uuid>,
    owner_name: Option<String>,
    machine_id: Uuid,
    machine_name: String,
    kind: SqlJson<MachineKind>,
    is_default_agent: bool,
    credential_active: bool,
    purposes: SqlJson<Vec<DeliveryPurpose>>,
    permissions: SqlJson<Vec<AgentPermission>>,
    byo: bool,
}

impl AgentRow {
    fn dispatch_ready(&self) -> bool {
        self.credential_active
            && !self.purposes.0.is_empty()
            && self.permissions.0.contains(&AgentPermission::Read)
    }
}

const AGENT_ROWS: &str = "SELECT a.id,a.name,owner.id AS owner_id,owner.display_name AS owner_name,
    m.id AS machine_id,m.name AS machine_name,to_jsonb(m.kind) AS kind,
    COALESCE(b.default_agent_id=a.id,false) AS is_default_agent, (a.ownership_mode='workspace_shared' OR c.id IS NOT NULL) AS credential_active,
    to_jsonb(a.delivery_purposes) AS purposes, to_jsonb(a.permissions) AS permissions, s.machine_id IS NOT NULL AS byo
    FROM agents a
    LEFT JOIN accounts owner ON owner.id=a.owner_account_id
    JOIN machines m ON (m.organization_id,m.id)=(a.organization_id,a.machine_id)
    JOIN workspace_machines b ON (b.organization_id,b.workspace_id,b.machine_id)=(a.organization_id,a.workspace_id,a.machine_id)
    LEFT JOIN cloud_service_connections s ON (s.organization_id,s.machine_id)=(a.organization_id,a.machine_id)
    LEFT JOIN LATERAL (SELECT c.id FROM agent_credentials c WHERE
      (c.organization_id,c.workspace_id,c.agent_id,c.credential_version)=(a.organization_id,a.workspace_id,a.id,a.credential_version)
      AND c.revoked_at IS NULL LIMIT 1) c ON true
    WHERE (a.organization_id,a.workspace_id)=($1,$2) AND a.removed_at IS NULL AND a.disabled_at IS NULL AND b.detached_at IS NULL
      AND ($3::uuid IS NULL OR a.id>$3) AND ($4::text IS NULL OR strpos(lower(a.name),lower($4))>0)
      AND (NOT $6 OR a.ownership_mode='workspace_shared' OR c.id IS NOT NULL)
    ORDER BY a.id LIMIT $5";
