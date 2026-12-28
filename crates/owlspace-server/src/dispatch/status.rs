use std::collections::{HashMap, HashSet};

use futures_util::{StreamExt as _, stream};
pub use owlspace_types::fleet::AgentPresence;
use owlspace_types::{
    BrowserWsHint,
    discussion::{MentionDelivery, MentionDeliveryReason, MentionDeliveryStatus},
    dispatch::{CloudInterventionReason, RouteResolution},
};
use sqlx::{AssertSqlSafe, PgConnection, PgPool, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    authority::{HumanCaller, WorkspaceAction, WorkspaceScope},
    jobs::{
        GatewayClient,
        scan::{Queue, Scan, Sweep},
    },
    kanban::{self, links::CardReference},
};

use super::{
    Availability, Dispatch, ExecutionTarget, ManagedAgentExecutor, UnavailableReason,
    drain::MAX_PENDING_AGE,
    lifecycle::{DeliveryError, RUN_LEASE, Result},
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskObservation {
    pub delivery_id: Uuid,
    pub status: TaskStatus,
    pub observed_at: Option<OffsetDateTime>,
    pub route_resolution: Option<RouteResolution>,
    pub intervention_reason: Option<CloudInterventionReason>,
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
        let (machine, managed, byo, disabled): (_, _, _, bool) = sqlx::query_as("SELECT a.machine_id,m.kind='managed_service',
                EXISTS (SELECT 1 FROM cloud_service_connections c WHERE (c.organization_id,c.machine_id)=(a.organization_id,a.machine_id)), a.disabled_at IS NOT NULL
            FROM agents a JOIN machines m ON (m.organization_id,m.id)=(a.organization_id,a.machine_id)
            JOIN workspace_machines b ON (b.organization_id,b.workspace_id,b.machine_id)=(a.organization_id,a.workspace_id,a.machine_id)
            WHERE (a.organization_id,a.workspace_id,a.id)=($1,$2,$3) AND a.removed_at IS NULL AND b.detached_at IS NULL")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(agent).fetch_optional(&mut *tx).await?.ok_or(DeliveryError::NotFound)?;
        if disabled {
            return Ok(AgentPresence::Offline);
        }
        let reader = crate::channels::Reader::human(reader.account_id, admission);
        let snapshot = binding_presence(&mut tx, scope, reader, machine, managed, &[agent]).await?;
        tx.commit().await?;
        Ok(snapshot
            .resolve(
                self.auth.executor_for(scope, machine, managed, byo),
                scope,
                machine,
                managed,
                &[agent],
            )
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
        stream::iter(agents.iter().copied())
            .map(|agent| async move {
                let presence = resolve_presence(
                    executor,
                    ExecutionTarget {
                        workspace: scope,
                        machine_id: machine,
                        agent_id: agent,
                    },
                    managed,
                    self.online,
                    self.busy.contains(&agent),
                )
                .await;
                (agent, presence)
            })
            .buffer_unordered(16)
            .collect()
            .await
    }
}

pub(crate) async fn resolve_presence(
    executor: Option<&dyn ManagedAgentExecutor>,
    target: ExecutionTarget,
    managed: bool,
    online: bool,
    busy: bool,
) -> AgentPresence {
    if !managed {
        return if online {
            online_presence(busy)
        } else {
            AgentPresence::Offline
        };
    }
    let Some(executor) = executor else {
        return AgentPresence::Unknown;
    };
    managed_presence(executor.check_availability(target), busy).await
}

pub(crate) async fn managed_presence(
    check: impl Future<Output = Availability>,
    busy: bool,
) -> AgentPresence {
    match tokio::time::timeout(std::time::Duration::from_secs(5), check).await {
        Ok(Availability::Unavailable(UnavailableReason::Offline)) => AgentPresence::Offline,
        Ok(
            Availability::Available
            | Availability::Unavailable(UnavailableReason::Capacity | UnavailableReason::Draining),
        ) => online_presence(busy),
        Err(_) => AgentPresence::Unknown,
    }
}

pub(crate) fn online_presence(busy: bool) -> AgentPresence {
    if busy {
        AgentPresence::Busy
    } else {
        AgentPresence::Online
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
    let online = if !managed && !agents.is_empty() {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM ws_connections
            WHERE (organization_id,workspace_id,machine_id)=($1,$2,$3)
            AND kind='machine' AND state='open' AND kick_requested_at IS NULL)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(machine)
        .fetch_one(&mut **tx)
        .await?
    } else {
        false
    };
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

pub(crate) async fn busy_agents(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    reader: crate::channels::Reader,
    agents: &[Uuid],
) -> std::result::Result<Vec<Uuid>, sqlx::Error> {
    if agents.is_empty() {
        return Ok(Vec::new());
    }
    let acl = crate::channels::Reader::scoped_sql("ch", "$4", "$5", 6);
    sqlx::query_scalar(AssertSqlSafe(format!("SELECT DISTINCT d.target_agent_id FROM deliveries d
        LEFT JOIN channels ch ON (ch.organization_id,ch.workspace_id,ch.id)=(d.organization_id,d.workspace_id,d.channel_id)
        WHERE (d.organization_id,d.workspace_id)=($1,$2) AND d.target_agent_id=ANY($3)
        AND d.state='claimed' AND d.lease_until>statement_timestamp()
        AND (d.card_id IS NOT NULL OR (ch.archived_at IS NULL AND ch.thread_epoch=d.thread_epoch AND {acl}))")))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(agents)
        .bind(reader.id)
        .bind(reader.kind)
        .bind(reader.managed)
        .bind(reader.discussion.map(|(channel, _)| channel))
        .bind(reader.discussion.map(|(_, epoch)| epoch))
        .fetch_all(db)
        .await
}

#[derive(sqlx::FromRow)]
pub(crate) struct ChannelActivity {
    pub agent_id: Uuid,
    pub delivery_id: Uuid,
    pub live: bool,
    pub phase: String,
    pub reason: Option<String>,
    pub intervention: Option<String>,
    pub updated_at: OffsetDateTime,
}

pub(crate) fn retryable_reason(reason: Option<&str>) -> bool {
    matches!(
        reason,
        Some(
            "execution_lease_expired"
                | "claim_deadline_expired"
                | "delivery_deadline_expired"
                | "executor_failed"
                | "executor_refused"
                | "project_roots_unavailable"
                | "multi_root_unsupported"
        )
    )
}

// Match the settled delivery to that exact Cloud claim. Provider fields stay inside the Core.
const CLOUD_INTERVENTION_JOIN: &str = "LEFT JOIN cloud_delivery_runs cr ON
    (cr.organization_id,cr.workspace_id,cr.delivery_id,cr.attempt_generation,cr.claim_generation,cr.terminal_operation_id)=
    (d.organization_id,d.workspace_id,d.id,d.attempt_generation,d.claim_generation,d.terminal_operation_id)
    AND d.state='failed' AND d.reason='executor_failed'";

pub(crate) fn intervention_reason(code: Option<&str>) -> Option<CloudInterventionReason> {
    match code {
        Some("approval_required") => Some(CloudInterventionReason::ApprovalRequired),
        Some("intervention_required") => Some(CloudInterventionReason::InterventionRequired),
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub(crate) enum MentionAnchor {
    Channel(Uuid),
    Card(Uuid),
}

type MentionOutcome = (MentionDeliveryStatus, Option<MentionDeliveryReason>);
pub(crate) type MentionOutcomes = HashMap<(Uuid, Uuid), MentionOutcome>;

/// Look up only the latest attention reservation for each source and target.
pub(crate) async fn mention_outcomes(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    anchor: MentionAnchor,
    sources: &[Uuid],
) -> sqlx::Result<MentionOutcomes> {
    #[derive(sqlx::FromRow)]
    struct Row {
        source_id: Uuid,
        target_agent_id: Uuid,
        state: String,
        live: bool,
        intervention: Option<String>,
        reason: Option<String>,
    }
    if sources.is_empty() {
        return Ok(HashMap::new());
    }
    let (kind, column, anchor) = match anchor {
        MentionAnchor::Channel(id) => ("channel_message", "channel_id", id),
        MentionAnchor::Card(id) => ("card_comment", "card_id", id),
    };
    let rows: Vec<Row> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT DISTINCT ON (d.source_id,d.target_agent_id)
        d.source_id,d.target_agent_id,d.state,
        COALESCE(CASE d.state
            WHEN 'pending' THEN LEAST(d.claim_by,d.pending_since + $6::bigint * interval '1 second')>statement_timestamp()
            WHEN 'offered' THEN d.claim_by>statement_timestamp()
            WHEN 'receipted' THEN d.claim_by>statement_timestamp()
            WHEN 'claimed' THEN d.lease_until>statement_timestamp()
            WHEN 'parked' THEN true
            ELSE false END,false) AS live,
        cr.last_error AS intervention,d.reason FROM deliveries d {CLOUD_INTERVENTION_JOIN}
        WHERE (d.organization_id,d.workspace_id,d.{column})=($1,$2,$3) AND d.source_kind=$4
            AND d.source_id=ANY($5) AND d.purpose='attention' AND d.input_kind='explicit_mention' AND NOT d.source_detached
        ORDER BY d.source_id,d.target_agent_id,d.reserved_at DESC,d.id DESC"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(anchor)
    .bind(kind)
    .bind(sources)
    .bind(MAX_PENDING_AGE.whole_seconds())
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            use MentionDeliveryReason as Reason;
            use MentionDeliveryStatus as Status;
            let outcome = match row.state.as_str() {
                "pending" | "offered" | "receipted" | "parked" if row.live => {
                    (Status::Queued, None)
                }
                "claimed" if row.live => (Status::Running, None),
                "succeeded" => (Status::Succeeded, None),
                "pending" | "offered" | "receipted" | "failed" | "claimed" => (
                    Status::Failed,
                    Some(match intervention_reason(row.intervention.as_deref()) {
                        Some(CloudInterventionReason::ApprovalRequired) => Reason::ApprovalRequired,
                        Some(CloudInterventionReason::InterventionRequired) => {
                            Reason::InterventionRequired
                        }
                        None => match row.reason.as_deref() {
                            Some("business_skip_disabled") => Reason::BusinessSkipDisabled,
                            Some("business_skip_insufficient_capacity") => {
                                Reason::BusinessSkipInsufficientCapacity
                            }
                            Some("business_skip_capacity_contended") => {
                                Reason::BusinessSkipCapacityContended
                            }
                            _ => Reason::DeliveryFailed,
                        },
                    }),
                ),
                _ => (Status::NotAwakened, Some(Reason::NotScheduled)),
            };
            ((row.source_id, row.target_agent_id), outcome)
        })
        .collect())
}

pub(crate) fn mention_deliveries(
    outcomes: &MentionOutcomes,
    source: Uuid,
    agents: &[Uuid],
) -> Vec<MentionDelivery> {
    agents
        .iter()
        .filter_map(|&agent_id| {
            let &(status, reason) = outcomes.get(&(source, agent_id))?;
            Some(MentionDelivery {
                agent_id,
                status,
                reason,
            })
        })
        .collect()
}

/// Project one activity per Agent, for a Channel already admitted in this snapshot.
pub(crate) async fn channel_activities(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    epoch: i64,
) -> std::result::Result<Vec<ChannelActivity>, sqlx::Error> {
    let channel_source_live = super::store::channel_source_live();
    sqlx::query_as(AssertSqlSafe(format!("WITH candidates AS (
        SELECT d.id,d.target_agent_id,d.state,d.reason,d.reserved_at,d.updated_at,d.failure_channel_seq,
            d.organization_id,d.workspace_id,d.attempt_generation,d.claim_generation,d.terminal_operation_id,
            d.machine_id,d.task_status,d.task_observed_at,d.task_carrier_epoch,
            COALESCE(CASE d.state
            WHEN 'pending' THEN LEAST(d.claim_by,d.pending_since + $5::bigint * interval '1 second')>statement_timestamp()
            WHEN 'offered' THEN d.claim_by>statement_timestamp()
            WHEN 'receipted' THEN d.claim_by>statement_timestamp()
            WHEN 'claimed' THEN d.lease_until>statement_timestamp()
            WHEN 'parked' THEN EXISTS (SELECT 1 FROM deliveries b
                WHERE (b.organization_id,b.workspace_id,b.id,b.claim_generation)=
                    (d.organization_id,d.workspace_id,d.parked_blocker_delivery_id,d.parked_blocker_claim_generation)
                AND b.state='claimed' AND b.lease_until>statement_timestamp())
            ELSE false END,false) AS timely,
            CASE WHEN d.input_kind='explicit_mention' AND d.state IN ('pending','offered','receipted','parked','failed')
                 THEN {channel_source_live} ELSE true END AS source_valid
        FROM deliveries d WHERE (d.organization_id,d.workspace_id,d.channel_id,d.thread_epoch)=($1,$2,$3,$4)
    ), selected AS (
        SELECT DISTINCT ON(target_agent_id) *, timely AND source_valid AS is_live FROM candidates
        ORDER BY target_agent_id, is_live DESC, reserved_at DESC, id DESC
    )
    SELECT d.target_agent_id AS agent_id,d.id AS delivery_id,d.is_live AS live,
        CASE WHEN NOT d.is_live THEN 'failed'
            WHEN d.state <> 'claimed' THEN 'queued'
            WHEN d.task_status='running' AND d.task_observed_at>statement_timestamp()-$6::bigint*interval '1 second'
                AND (d.task_carrier_epoch IS NULL OR EXISTS (SELECT 1 FROM ws_connections c
                    WHERE (c.organization_id,c.workspace_id,c.machine_id,c.connection_epoch)=
                        (d.organization_id,d.workspace_id,d.machine_id,d.task_carrier_epoch)
                    AND c.state='open' AND c.kick_requested_at IS NULL)) THEN 'running'
            ELSE 'starting' END AS phase,
        CASE WHEN NOT d.is_live AND d.reason IN ('execution_lease_expired','claim_deadline_expired',
            'delivery_deadline_expired','executor_failed','executor_refused','project_roots_unavailable',
            'multi_root_unsupported','business_skip_disabled',
            'business_skip_insufficient_capacity','business_skip_capacity_contended') THEN d.reason END AS reason,
        cr.last_error AS intervention,d.updated_at
    FROM selected d {CLOUD_INTERVENTION_JOIN} WHERE d.is_live OR (d.source_valid AND d.state='failed' AND NOT EXISTS (
        SELECT 1 FROM channel_messages m WHERE (m.organization_id,m.workspace_id,m.channel_id,m.thread_epoch)=($1,$2,$3,$4)
            AND m.entry_kind='message' AND m.seq>d.failure_channel_seq
    )) ORDER BY d.target_agent_id")))
        .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).bind(epoch)
        .bind(MAX_PENDING_AGE.whole_seconds()).bind(RUN_LEASE.whole_seconds()).fetch_all(db).await
}

/// Projects tasks for Cards already admitted by the caller's read snapshot.
pub(crate) async fn card_tasks(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    cards: &[Uuid],
) -> std::result::Result<Vec<(Uuid, TaskObservation)>, sqlx::Error> {
    #[derive(sqlx::FromRow)]
    struct CardTask {
        card_id: Uuid,
        delivery_id: Uuid,
        status: TaskStatus,
        observed_at: Option<OffsetDateTime>,
        route_resolution: Option<Json<RouteResolution>>,
        intervention: Option<String>,
    }
    if cards.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<CardTask> = sqlx::query_as(AssertSqlSafe(format!("SELECT d.card_id,d.id AS delivery_id,
        CASE WHEN d.state IN ('succeeded','failed','superseded') THEN d.state
            WHEN d.state IN ('pending','offered','receipted') AND LEAST(d.claim_by,d.pending_since + $4::bigint * interval '1 second')>statement_timestamp() THEN 'queued'
            WHEN d.state='claimed' AND d.lease_until>statement_timestamp()
                AND d.task_observed_at>statement_timestamp() - $5::bigint * interval '1 second'
                AND (d.task_carrier_epoch IS NULL OR EXISTS (SELECT 1 FROM ws_connections c
                   WHERE (c.organization_id,c.workspace_id,c.machine_id,c.connection_epoch)=(d.organization_id,d.workspace_id,d.machine_id,d.task_carrier_epoch)
                   AND c.state='open' AND c.kick_requested_at IS NULL)) THEN COALESCE(d.task_status,'unknown') ELSE 'unknown' END AS status,
        COALESCE(d.task_observed_at,d.reserved_at) AS observed_at,
        to_jsonb(d.route_resolution) AS route_resolution,cr.last_error AS intervention
        FROM (SELECT DISTINCT unnest($3::uuid[]) AS id) card
        CROSS JOIN LATERAL (SELECT * FROM deliveries
            WHERE (organization_id,workspace_id,card_id)=($1,$2,card.id) AND purpose='work'
            ORDER BY reserved_at DESC,id DESC LIMIT 1) d
        {CLOUD_INTERVENTION_JOIN}")))
        .bind(scope.organization_id).bind(scope.workspace_id).bind(cards).bind(MAX_PENDING_AGE.whole_seconds())
        .bind(RUN_LEASE.whole_seconds()).fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            (
                row.card_id,
                TaskObservation {
                    delivery_id: row.delivery_id,
                    status: row.status,
                    observed_at: row
                        .observed_at
                        .filter(|_| row.status != TaskStatus::Unknown),
                    route_resolution: row.route_resolution.map(|Json(value)| value),
                    intervention_reason: intervention_reason(row.intervention.as_deref()),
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
) -> Result<Sweep> {
    #[derive(sqlx::FromRow)]
    struct DirtyStatus {
        organization_id: Uuid,
        workspace_id: Uuid,
        id: Uuid,
        channel_id: Option<Uuid>,
        status_dirty_generation: i64,
        refresh: bool,
    }
    let mut scan = Scan::open(pool, Queue::Status).await?;
    let rows = scan.page::<DirtyStatus>(pool,
        ",channel_id,status_dirty_generation,
        COALESCE(purpose='work' AND reason='project_route_changed' AND state='superseded',false) AS refresh",
        max,
    ).await?;
    let mut scopes = std::collections::BTreeMap::<_, Vec<_>>::new();
    let mut sweep = Sweep::default();
    for (position, row) in rows {
        scan.advance(position);
        let (org, ws, id) = (row.organization_id, row.workspace_id, row.id);
        if row.refresh {
            let key = store::Key {
                scope: WorkspaceScope {
                    organization_id: org,
                    workspace_id: ws,
                },
                id,
            };
            let _lane = dispatch.auth.admit_workspace_worker(key.scope).await;
            match store::lock_attempt(&dispatch.auth, key, true, store::Policy::Read).await? {
                store::LockAttempt::Admitted((mut tx, d, _)) => {
                    dispatch.refresh_route(&mut tx, key, &d).await?;
                    tx.commit().await?;
                }
                store::LockAttempt::Busy => {
                    sweep.busy = true;
                    continue;
                }
                store::LockAttempt::Stale => continue,
            }
        }
        scopes
            .entry((org, ws, row.channel_id))
            .or_default()
            .push((id, row.status_dirty_generation));
    }
    for ((org, ws, channel), rows) in scopes {
        if let Some(gateway) = gateway {
            let scope = WorkspaceScope {
                organization_id: org,
                workspace_id: ws,
            };
            let carriers = dispatch
                .auth
                .authorized_browser_carriers(scope, channel, &[])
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
            let changed = sqlx::query("WITH locked AS (
                SELECT id FROM deliveries WHERE (organization_id,workspace_id,id)=($1,$2,$3)
                  AND status_dirty_generation=$4 AND status_notified_generation<$4 FOR UPDATE SKIP LOCKED
            ) UPDATE deliveries SET status_notified_generation=$4
               WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND id IN (SELECT id FROM locked)")
                .bind(org).bind(ws).bind(id).bind(generation).execute(pool).await?.rows_affected();
            sweep.processed += changed;
            sweep.busy |= changed == 0;
        }
    }
    scan.save(pool, sweep.busy).await?;
    Ok(sweep)
}
