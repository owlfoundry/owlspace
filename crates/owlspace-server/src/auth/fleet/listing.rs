use std::collections::{HashMap, HashSet};

use futures_util::{StreamExt, stream};
use owlspace_types::fleet::{
    AgentPresence, MachineKind, MachineRegistration, WorkspaceMachineAgents,
};
use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use super::{
    bindings::{AGENT_REGISTRATION_COLUMNS, AgentRegistrationRow},
    cloud::{CloudPresenceProbe, cloud_presence_rows},
    machine_registrations,
};
use crate::{
    auth::{AuthService, Result, VerifiedSession},
    authority::{
        HumanCaller, OrgRole, WorkspaceAction, WorkspaceAdmission, WorkspaceScope,
        group_machine_grants,
    },
    channels::Reader,
    dispatch::{ExecutionTarget, busy_agents, resolve_presence},
};

impl AuthService {
    pub(super) async fn workspace_machines(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
    ) -> Result<Vec<MachineRegistration>> {
        let mut tx = self.begin_read().await?;
        let caller = self.recheck_caller(&mut tx, session).await?;
        let admission = self
            .authority
            .authorizer()
            .workspace_admission(&mut tx, caller, scope)
            .await?;
        let (machines, _) = readable_machines(&mut tx, scope, caller, admission).await?;
        tx.commit().await?;
        Ok(machines)
    }

    pub(super) async fn workspace_agent_list(
        &self,
        session: &VerifiedSession,
        scope: WorkspaceScope,
    ) -> Result<Vec<WorkspaceMachineAgents>> {
        let mut tx = self.begin_read().await?;
        let caller = self.recheck_caller(&mut tx, session).await?;
        let authorizer = self.authority.authorizer();
        let admission = authorizer
            .workspace_admission(&mut tx, caller, scope)
            .await?;
        let (machines, grants) = readable_machines(&mut tx, scope, caller, admission).await?;
        let mut fleet: Vec<_> = machines
            .into_iter()
            .map(|machine| WorkspaceMachineAgents {
                machine,
                agents: Vec::new(),
            })
            .collect();
        if fleet.is_empty() {
            tx.commit().await?;
            return Ok(fleet);
        }
        let machines: HashMap<_, _> = fleet
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                (
                    entry.machine.machine_id,
                    (index, entry.machine.kind == MachineKind::ManagedService),
                )
            })
            .collect();
        let rows = fleet_agents(
            &mut tx,
            scope,
            &machines.keys().copied().collect::<Vec<_>>(),
        )
        .await?;
        let owners: HashSet<_> = rows.iter().filter_map(|row| row.owner).collect();
        let owner_admissions = authorizer
            .workspace_admissions(&mut tx, scope, &owners.into_iter().collect::<Vec<_>>())
            .await?;
        let organization_suspended = !rows.is_empty()
            && self
                .authority
                .organization_suspended(&mut tx, scope.organization_id)
                .await?;
        let shared_can_write = admission.active && !organization_suspended;
        let caller_can_write = admission
            .authorize(caller.account_id, WorkspaceAction::Write)
            .is_ok();
        let reader = Reader::human(caller.account_id, admission);
        let (online, busy) = fleet_presence(&mut tx, scope, reader, &machines, &rows).await?;
        let cloud_targets = cloud_presence_targets(self, scope, &machines, &rows);
        let cloud_rows = cloud_presence_rows(&mut tx, scope, &cloud_targets).await?;
        // Release the snapshot before either built-in or injected executors probe presence.
        tx.commit().await?;
        let cloud_probes: HashMap<_, _> = cloud_rows
            .into_iter()
            .filter_map(|row| row.probe(self))
            .collect();
        let mut agents = stream::iter(rows)
            .map(|row| {
                let (index, managed) = machines[&row.machine_id];
                let cloud = cloud_probes.get(&row.machine_id);
                let online = online.contains(&row.machine_id);
                let busy = busy.contains(&row.agent.id);
                let owner_can_write = row.owner.map_or(shared_can_write, |id| {
                    owner_admissions.get(&id).is_some_and(|owner| {
                        owner
                            .authorize_agent_owner(id, WorkspaceAction::Write)
                            .is_ok()
                    })
                });
                let can_dispatch =
                    owner_can_write && caller_can_write && grants.contains(&row.machine_id);
                async move {
                    let presence = row
                        .presence(self, scope, managed, online, busy, cloud)
                        .await;
                    let admits_write = owner_can_write
                        && (row.owner.is_some()
                            || row.agent.credential_active && row.agent.can_respond);
                    (
                        index,
                        row.agent.registration(
                            can_dispatch,
                            admits_write,
                            organization_suspended,
                            presence,
                        ),
                    )
                }
            })
            .buffered(16);
        while let Some((index, registration)) = agents.next().await {
            fleet[index].agents.push(registration);
        }
        Ok(fleet)
    }
}

async fn readable_machines(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    caller: HumanCaller,
    admission: WorkspaceAdmission,
) -> Result<(Vec<MachineRegistration>, HashSet<Uuid>)> {
    let actor = admission.authorize(caller.account_id, WorkspaceAction::Read)?;
    let machines = machine_registrations(
        db,
        scope.organization_id,
        caller,
        actor.organization_role >= OrgRole::Admin,
        Some(scope.workspace_id),
        None,
    )
    .await?;
    let granted: HashSet<_> = group_machine_grants(
        db,
        scope,
        machines
            .iter()
            .map(|machine| (machine.machine_id, actor.principal_id))
            .collect(),
    )
    .await?
    .into_iter()
    .map(|(id, _)| id)
    .collect();
    let manages_policy = admission
        .authorize(caller.account_id, WorkspaceAction::ManagePolicy)
        .is_ok();
    let machines = machines
        .into_iter()
        .filter(|machine| {
            // Same owner, organization administrator, grant, or policy authority as fleet_read_actor.
            machine.owned_by_me || manages_policy || granted.contains(&machine.machine_id)
        })
        .collect();
    Ok((machines, granted))
}

#[derive(sqlx::FromRow)]
struct FleetAgentRow {
    machine_id: Uuid,
    owner: Option<Uuid>,
    byo: bool,
    #[sqlx(flatten)]
    agent: AgentRegistrationRow,
}

impl FleetAgentRow {
    fn presence_eligible(&self) -> bool {
        self.owner.is_some() || self.agent.credential_active
    }

    async fn presence(
        &self,
        auth: &AuthService,
        scope: WorkspaceScope,
        managed: bool,
        online: bool,
        busy: bool,
        cloud: Option<&CloudPresenceProbe<'_>>,
    ) -> AgentPresence {
        if !self.presence_eligible() {
            return AgentPresence::Offline;
        }
        let executor = auth.executor_for(scope, self.machine_id, managed, self.byo);
        if managed && self.byo {
            return match (executor, cloud) {
                (None, _) => AgentPresence::Unknown,
                (Some(_), None) => AgentPresence::Offline,
                (Some(_), Some(cloud)) => cloud.presence(self.agent.id, busy).await,
            };
        }
        resolve_presence(
            executor,
            ExecutionTarget {
                workspace: scope,
                machine_id: self.machine_id,
                agent_id: self.agent.id,
            },
            managed,
            online,
            busy,
        )
        .await
    }
}

async fn fleet_agents(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    machines: &[Uuid],
) -> Result<Vec<FleetAgentRow>> {
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        "SELECT a.machine_id, m.owner_account_id AS owner, c.provider_kind IS NOT NULL AS byo,
            {AGENT_REGISTRATION_COLUMNS}
         FROM agents a
         JOIN machines m ON (m.organization_id,m.id)=(a.organization_id,a.machine_id)
         LEFT JOIN cloud_service_connections c ON (c.organization_id,c.machine_id)=(a.organization_id,a.machine_id)
         WHERE (a.organization_id,a.workspace_id)=($1,$2) AND a.machine_id=ANY($3)
           AND a.removed_at IS NULL ORDER BY a.machine_id,a.id"
    )))
    .bind(scope.organization_id).bind(scope.workspace_id).bind(machines).fetch_all(db).await?)
}

fn cloud_presence_targets(
    auth: &AuthService,
    scope: WorkspaceScope,
    machines: &HashMap<Uuid, (usize, bool)>,
    rows: &[FleetAgentRow],
) -> Vec<Uuid> {
    rows.iter()
        .filter(|row| {
            row.byo
                && machines[&row.machine_id].1
                && row.presence_eligible()
                && auth
                    .executor_for(scope, row.machine_id, true, true)
                    .is_some()
        })
        .map(|row| row.agent.id)
        .collect()
}

async fn fleet_presence(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    reader: Reader,
    machines: &HashMap<Uuid, (usize, bool)>,
    rows: &[FleetAgentRow],
) -> Result<(HashSet<Uuid>, HashSet<Uuid>)> {
    let local: HashSet<_> = rows
        .iter()
        .filter(|row| row.presence_eligible() && !machines[&row.machine_id].1)
        .map(|row| row.machine_id)
        .collect();
    let online: HashSet<Uuid> = if local.is_empty() {
        HashSet::new()
    } else {
        sqlx::query_scalar("SELECT DISTINCT machine_id FROM ws_connections WHERE (organization_id,workspace_id)=($1,$2)
            AND machine_id=ANY($3) AND kind='machine' AND state='open' AND kick_requested_at IS NULL")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(local.into_iter().collect::<Vec<_>>())
        .fetch_all(&mut *db).await?.into_iter().collect()
    };
    let agents = rows
        .iter()
        .filter(|row| {
            row.presence_eligible()
                && (machines[&row.machine_id].1 || online.contains(&row.machine_id))
        })
        .map(|row| row.agent.id)
        .collect::<Vec<_>>();
    let busy = busy_agents(db, scope, reader, &agents)
        .await?
        .into_iter()
        .collect();
    Ok((online, busy))
}
