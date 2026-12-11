use std::collections::{HashMap, HashSet};

use futures_util::{StreamExt as _, stream};
use owlspace_types::BrowserWsHint;
pub use owlspace_types::fleet::AgentPresence;
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    authority::{HumanCaller, WorkspaceAction, WorkspaceScope},
    jobs::GatewayClient,
    kanban::{self, links::CardReference},
};

use super::{
    Availability, Dispatch, ExecutionTarget, ManagedAgentExecutor, UnavailableReason,
    lifecycle::{DeliveryError, Result},
    store,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum TaskStatus {
    Queued,
    Running,
    Succeeded,
    Failed,
    Superseded,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct TaskObservation {
    pub delivery_id: Uuid,
    pub status: TaskStatus,
    pub observed_at: Option<OffsetDateTime>,
}

impl Dispatch {
    /// Read the latest advisory task for a currently readable Card.
    /// # Errors
    /// Returns authority, unknown Card, or persistence errors.
    pub async fn card_task(
        &self,
        scope: WorkspaceScope,
        reader: HumanCaller,
        card: Uuid,
    ) -> Result<Option<TaskObservation>> {
        let mut tx = self.auth.begin_read().await?;
        self.auth
            .authority()
            .authorizer()
            .workspace(&mut tx, reader, scope, WorkspaceAction::Read)
            .await?;
        kanban::find_card(&mut tx, scope, CardReference::Id(card)).await?;
        let task = card_tasks(&mut tx, scope, &[card])
            .await?
            .pop()
            .map(|(id, task)| {
                debug_assert_eq!(id, card);
                task
            });
        tx.commit().await?;
        Ok(task)
    }

    /// Derive presence from current transport and work visible to this reader.
    /// # Errors
    /// Returns authority, unknown Agent, or persistence errors.
    pub async fn agent_presence(
        &self,
        scope: WorkspaceScope,
        reader: HumanCaller,
        agent: Uuid,
    ) -> Result<AgentPresence> {
        let mut tx = self.auth.begin_read().await?;
        let admission = self
            .auth
            .authority()
            .authorizer()
            .workspace_admission(&mut tx, reader, scope)
            .await?;
        admission.authorize(reader.account_id, WorkspaceAction::Read)?;
        let (machine,managed,available):(Uuid,bool,bool)=sqlx::query_as("SELECT a.machine_id,m.kind='managed_service',
            a.removed_at IS NULL AND b.detached_at IS NULL AND EXISTS(SELECT 1 FROM agent_credentials c
                WHERE (c.organization_id,c.workspace_id,c.agent_id,c.credential_version)=(a.organization_id,a.workspace_id,a.id,a.credential_version)
                AND c.revoked_at IS NULL) FROM agents a JOIN machines m ON (m.organization_id,m.id)=(a.organization_id,a.machine_id)
            JOIN workspace_machines b ON (b.organization_id,b.workspace_id,b.machine_id)=(a.organization_id,a.workspace_id,a.machine_id)
            WHERE (a.organization_id,a.workspace_id,a.id)=($1,$2,$3)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(agent).fetch_optional(&mut *tx).await?.ok_or(DeliveryError::NotFound)?;
        if !available {
            return Ok(AgentPresence::Offline);
        }
        let reader = crate::channels::Reader::human(reader.account_id, admission);
        let snapshot = binding_presence(&mut tx, scope, reader, machine, managed, &[agent]).await?;
        tx.commit().await?;
        Ok(snapshot
            .resolve(self.managed.as_deref(), scope, machine, managed, &[agent])
            .await[&agent])
    }
}

pub(crate) struct PresenceSnapshot {
    online: bool,
    busy: HashSet<Uuid>,
}

impl PresenceSnapshot {
    /// Resolve external availability only after releasing the snapshot transaction.
    pub(crate) async fn resolve(
        &self,
        executor: Option<&dyn ManagedAgentExecutor>,
        scope: WorkspaceScope,
        machine: Uuid,
        managed: bool,
        agents: &[Uuid],
    ) -> HashMap<Uuid, AgentPresence> {
        let executor = executor.filter(|e| managed && e.handles_machine(scope, machine));
        stream::iter(agents.iter().copied())
            .map(|agent| async move {
                let presence = if !managed {
                    if self.online {
                        self.online_presence(agent)
                    } else {
                        AgentPresence::Unknown
                    }
                } else if let Some(e) = executor {
                    let check = e.check_availability(ExecutionTarget {
                        workspace: scope,
                        machine_id: machine,
                        agent_id: agent,
                    });
                    match tokio::time::timeout(std::time::Duration::from_secs(5), check).await {
                        Ok(Availability::Unavailable(UnavailableReason::Offline)) => {
                            AgentPresence::Offline
                        }
                        Ok(Availability::Available | Availability::Unavailable(_)) => {
                            self.online_presence(agent)
                        }
                        Err(_) => AgentPresence::Unknown,
                    }
                } else {
                    AgentPresence::Unknown
                };
                (agent, presence)
            })
            .buffer_unordered(16)
            .collect()
            .await
    }

    fn online_presence(&self, agent: Uuid) -> AgentPresence {
        if self.busy.contains(&agent) {
            AgentPresence::Busy
        } else {
            AgentPresence::Online
        }
    }
}

/// Use current carrier state and reader-visible active claims from the same snapshot.
pub(crate) async fn binding_presence(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    scope: WorkspaceScope,
    reader: crate::channels::Reader,
    machine: Uuid,
    managed: bool,
    agents: &[Uuid],
) -> Result<PresenceSnapshot> {
    let online =
        !managed && !agents.is_empty() && store::carrier(tx, scope, machine).await?.is_some();
    let busy = if online || managed {
        busy_agents(tx, scope, reader, agents)
            .await?
            .into_iter()
            .collect()
    } else {
        HashSet::new()
    };
    Ok(PresenceSnapshot { online, busy })
}

async fn busy_agents(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    reader: crate::channels::Reader,
    agents: &[Uuid],
) -> std::result::Result<Vec<Uuid>, sqlx::Error> {
    if agents.is_empty() {
        return Ok(Vec::new());
    }
    let acl = crate::channels::read_sql("ch", "$4", "$5");
    sqlx::query_scalar(AssertSqlSafe(format!("SELECT DISTINCT d.target_agent_id FROM deliveries d
        LEFT JOIN channels ch ON (ch.organization_id,ch.workspace_id,ch.id)=(d.organization_id,d.workspace_id,d.channel_id)
        WHERE (d.organization_id,d.workspace_id)=($1,$2) AND d.target_agent_id=ANY($3)
        AND d.state='claimed' AND d.lease_until>statement_timestamp()
        AND (d.card_id IS NOT NULL OR (ch.archived_at IS NULL AND ch.thread_epoch=d.thread_epoch AND {acl}))")))
        .bind(scope.organization_id).bind(scope.workspace_id).bind(agents).bind(reader.id).bind(reader.kind).fetch_all(db).await
}

/// Projects tasks for Cards already admitted by the caller's read snapshot.
pub(crate) async fn card_tasks(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    cards: &[Uuid],
) -> std::result::Result<Vec<(Uuid, TaskObservation)>, sqlx::Error> {
    if cards.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<(Uuid, Uuid, TaskStatus, Option<OffsetDateTime>)> = sqlx::query_as("SELECT DISTINCT ON (d.card_id) d.card_id, d.id,
        CASE WHEN d.state IN ('succeeded','failed','superseded') THEN d.state
            WHEN d.state IN ('pending','offered','receipted') AND COALESCE(d.claim_by,d.reserved_at+interval '5 minutes')>statement_timestamp() THEN 'queued'
            WHEN d.state='claimed' AND d.lease_until>statement_timestamp() AND d.task_observed_at>statement_timestamp()-interval '2 minutes'
                AND (d.task_carrier_epoch IS NULL OR EXISTS (SELECT 1 FROM ws_connections c
                   WHERE (c.organization_id,c.workspace_id,c.machine_id,c.connection_epoch)=(d.organization_id,d.workspace_id,d.machine_id,d.task_carrier_epoch)
                   AND c.state='open' AND c.kick_requested_at IS NULL)) THEN COALESCE(d.task_status,'unknown') ELSE 'unknown' END,
        COALESCE(d.task_observed_at,d.reserved_at) FROM deliveries d
        WHERE (d.organization_id,d.workspace_id)=($1,$2) AND d.card_id=ANY($3) AND d.purpose='work'
        ORDER BY d.card_id,d.reserved_at DESC,d.id DESC")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(cards).fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(|(card, delivery_id, status, observed_at)| {
            (
                card,
                TaskObservation {
                    delivery_id,
                    status,
                    observed_at: observed_at.filter(|_| status != TaskStatus::Unknown),
                },
            )
        })
        .collect())
}

pub(super) async fn publish(
    dispatch: &Dispatch,
    pool: &PgPool,
    gateway: Option<&GatewayClient>,
    max: u32,
) -> Result<u64> {
    #[derive(sqlx::FromRow)]
    struct DirtyStatus {
        organization_id: Uuid,
        workspace_id: Uuid,
        id: Uuid,
        channel_id: Option<Uuid>,
        status_dirty_generation: i64,
        refresh: bool,
    }
    let rows: Vec<DirtyStatus> = sqlx::query_as("SELECT organization_id,workspace_id,id,channel_id,status_dirty_generation,
        COALESCE(purpose='work' AND reason='project_route_changed' AND state='superseded',false) AS refresh FROM deliveries
        WHERE status_dirty_generation>status_notified_generation ORDER BY status_dirty_at,organization_id,workspace_id,id LIMIT $1")
        .bind(i64::from(max)).fetch_all(pool).await?;
    let mut scopes = std::collections::BTreeMap::<_, Vec<_>>::new();
    for row in rows {
        let (org, ws, id) = (row.organization_id, row.workspace_id, row.id);
        if row.refresh {
            let key = store::Key {
                scope: WorkspaceScope {
                    organization_id: org,
                    workspace_id: ws,
                },
                id,
            };
            if let Some((mut tx, d)) = store::lock(&dispatch.auth, key, true).await? {
                dispatch.refresh_route(&mut tx, key, &d).await?;
                tx.commit().await?;
            } else {
                continue;
            }
        }
        scopes
            .entry((org, ws, row.channel_id))
            .or_default()
            .push((id, row.status_dirty_generation));
    }
    let mut processed = 0;
    for ((org, ws, channel), rows) in scopes {
        if let Some(gateway) = gateway {
            let scope = WorkspaceScope {
                organization_id: org,
                workspace_id: ws,
            };
            let carriers = dispatch
                .auth
                .authorized_browser_carriers(scope, channel)
                .await?;
            let routes = carriers
                .into_iter()
                .map(|c| (c.gateway_url, c.principal_id, c.connection_epoch))
                .collect();
            gateway
                .send_browser(
                    scope,
                    routes,
                    BrowserWsHint {
                        scope: "workspace".into(),
                        seq: None,
                    },
                )
                .await;
        }
        // Publish before the CAS. A crash can repeat a generic hint, but cannot
        // lose one or clear a generation that arrived during Gateway I/O.
        for (id, generation) in rows {
            processed+=sqlx::query("UPDATE deliveries SET status_notified_generation=$4 WHERE (organization_id,workspace_id,id)=($1,$2,$3)
                AND status_dirty_generation=$4 AND status_notified_generation<$4")
                .bind(org).bind(ws).bind(id).bind(generation).execute(pool).await?.rows_affected();
        }
    }
    Ok(processed)
}
