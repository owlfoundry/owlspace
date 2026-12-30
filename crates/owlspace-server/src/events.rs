//! Transactional Workspace event log primitives and authenticated replay cursors.

use std::collections::BTreeMap;

use owlspace_types::{BrowserWsHint, WorkspaceEvent};
use sqlx::{AssertSqlSafe, PgConnection, Postgres, Transaction};
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

use crate::channels::Reader;

use crate::authority::{
    AuthorityError, WorkspaceScope, lock_workspace, visible_workspace_resource,
};

pub(crate) const DEFAULT_REPLAY_TTL: Duration = Duration::days(30);

/// Best-effort wake and public invalidation data collected in the owning transaction.
#[derive(Debug, Default)]
pub(crate) struct ReplayEffects {
    seqs: BTreeMap<Option<Uuid>, i64>,
    pub(crate) next_wake_at: Option<OffsetDateTime>,
}

impl ReplayEffects {
    pub(crate) fn record(
        &mut self,
        board: Option<Uuid>,
        (seq, wake): (i64, Option<OffsetDateTime>),
    ) {
        self.seqs
            .entry(board)
            .and_modify(|prior| *prior = (*prior).max(seq))
            .or_insert(seq);
        self.next_wake_at = self.next_wake_at.into_iter().chain(wake).min();
    }

    pub(crate) fn with_wake(wake: Option<OffsetDateTime>) -> Self {
        Self {
            next_wake_at: wake,
            ..Self::default()
        }
    }

    pub(crate) fn one(board: Option<Uuid>, entry: (i64, Option<OffsetDateTime>)) -> Self {
        let mut effects = Self::default();
        effects.record(board, entry);
        effects
    }

    pub(crate) fn committed(self, scope: WorkspaceScope) {
        crate::dispatch::ObserverEffects::committed(self.next_wake_at);
        if !self.seqs.is_empty() {
            crate::presence::spawn_after_commit(move |jobs| async move {
                self.publish(scope, jobs.auth()).await;
            });
        }
    }

    // Managed Agent handles can finish a claim outside the request or drain task.
    pub(crate) fn publish_detached(self, scope: WorkspaceScope, auth: &crate::auth::AuthService) {
        if !self.seqs.is_empty() && auth.state.carrier_gateway.is_some() {
            let auth = auth.clone();
            tokio::spawn(async move { self.publish(scope, &auth).await });
        }
    }

    async fn publish(self, scope: WorkspaceScope, auth: &crate::auth::AuthService) {
        for (board, seq) in self.seqs {
            let hint = BrowserWsHint {
                scope: board.map_or_else(|| "workspace".into(), |id| format!("board:{id}")),
                seq: Some(seq.cast_unsigned()),
            };
            if let Err(error) = auth.push_workspace_hint(scope, hint).await {
                tracing::warn!(%error, "could not publish Workspace replay invalidation");
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct WorkspaceEventInput {
    pub event_id: Uuid,
    pub event_type: String,
    pub resource_kind: String,
    pub resource_id: Uuid,
    pub resource_revision: Option<i64>,
    pub actor_kind: String,
    pub actor_id: Option<Uuid>,
    pub audit_event_id: Option<Uuid>,
    pub correlation_id: Option<Uuid>,
    pub causation_id: Option<Uuid>,
    pub payload: serde_json::Value,
    pub occurred_at: OffsetDateTime,
}

/// Initialize the replay head within the Workspace creation transaction.
pub(crate) async fn ensure_head(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO workspace_event_heads (organization_id, workspace_id)
         VALUES ($1, $2) ON CONFLICT (organization_id, workspace_id) DO NOTHING",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Append with the retention resolved on this transaction before taking its Workspace lock.
/// Use [`crate::authority::Authority::workspace_replay_ttl`] once per Workspace in the transaction.
///
/// # Errors
/// Rejects invalid retention, a missing Workspace, a private stream, or a database failure.
pub async fn append(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    event: WorkspaceEventInput,
    replay_ttl: Duration,
) -> Result<i64, AuthorityError> {
    let expires_at = event
        .occurred_at
        .checked_add(replay_ttl)
        .filter(|expires_at| *expires_at > event.occurred_at)
        .ok_or(AuthorityError::Invalid(
            "Workspace replay expiry is invalid",
        ))?;
    Ok(append_with_wake(tx, scope, event, expires_at).await?.0)
}

/// Append with the expiry the producer resolved before acquiring its Workspace lock.
pub(crate) async fn append_with_wake(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    event: WorkspaceEventInput,
    expires_at: OffsetDateTime,
) -> Result<(i64, Option<OffsetDateTime>), AuthorityError> {
    append_batch_with_wake(tx, scope, &[(event, expires_at)]).await
}

/// Append one contiguous sequence range and enqueue matching outbound deliveries.
pub(crate) async fn append_batch_with_wake(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    batch: &[(WorkspaceEventInput, OffsetDateTime)],
) -> Result<(i64, Option<OffsetDateTime>), AuthorityError> {
    debug_assert!(!batch.is_empty());
    if batch.iter().any(|(event, _)| {
        matches!(
            event.resource_kind.as_str(),
            "channel" | "dm" | "channel_message" | "message" | "inbox" | "notification"
        )
    }) {
        return Err(AuthorityError::Invalid(
            "Private Inbox notices, Channel and DM messages do not enter Workspace replay",
        ));
    }
    lock_workspace(tx, scope).await?;
    let size = i64::try_from(batch.len())
        .map_err(|_| AuthorityError::Invalid("Workspace event batch is too large"))?;
    let last: i64 = sqlx::query_scalar("WITH head AS (
            UPDATE workspace_event_heads SET last_seq=last_seq+$3 WHERE (organization_id,workspace_id)=($1,$2)
            RETURNING last_seq
        ), inserted AS (
            INSERT INTO workspace_events (organization_id,workspace_id,seq,event_id,event_type,resource_kind,resource_id,
                resource_revision,actor_kind,actor_id,audit_event_id,correlation_id,causation_id,payload,occurred_at,expires_at)
            SELECT $1,$2,head.last_seq-$3+e.ordinality,e.event_id,e.event_type,e.resource_kind,e.resource_id,
                e.resource_revision,e.actor_kind,e.actor_id,e.audit_event_id,e.correlation_id,e.causation_id,e.payload,e.occurred_at,e.expires_at
            FROM head CROSS JOIN unnest($4::uuid[],$5::text[],$6::text[],$7::uuid[],$8::bigint[],$9::text[],$10::uuid[],
                   $11::uuid[],$12::uuid[],$13::uuid[],$14::jsonb[],$15::timestamptz[],$16::timestamptz[])
                 WITH ORDINALITY AS e(event_id,event_type,resource_kind,resource_id,resource_revision,actor_kind,actor_id,
                                     audit_event_id,correlation_id,causation_id,payload,occurred_at,expires_at,ordinality)
            ORDER BY e.ordinality
        ) SELECT last_seq FROM head")
    .bind(scope.organization_id).bind(scope.workspace_id).bind(size)
    .bind(batch.iter().map(|(e, _)| e.event_id).collect::<Vec<_>>())
    .bind(batch.iter().map(|(e, _)| e.event_type.as_str()).collect::<Vec<_>>())
    .bind(batch.iter().map(|(e, _)| e.resource_kind.as_str()).collect::<Vec<_>>())
    .bind(batch.iter().map(|(e, _)| e.resource_id).collect::<Vec<_>>())
    .bind(batch.iter().map(|(e, _)| e.resource_revision).collect::<Vec<_>>())
    .bind(batch.iter().map(|(e, _)| e.actor_kind.as_str()).collect::<Vec<_>>())
    .bind(batch.iter().map(|(e, _)| e.actor_id).collect::<Vec<_>>())
    .bind(batch.iter().map(|(e, _)| e.audit_event_id).collect::<Vec<_>>())
    .bind(batch.iter().map(|(e, _)| e.correlation_id).collect::<Vec<_>>())
    .bind(batch.iter().map(|(e, _)| e.causation_id).collect::<Vec<_>>())
    .bind(batch.iter().map(|(e, _)| sqlx::types::Json(&e.payload)).collect::<Vec<_>>())
    .bind(batch.iter().map(|(e, _)| e.occurred_at).collect::<Vec<_>>())
    .bind(batch.iter().map(|(_, expires)| *expires).collect::<Vec<_>>())
    .fetch_one(&mut **tx).await?;
    let wake = crate::notifications::webhooks::enqueue_batch(
        tx,
        scope,
        batch.iter().map(|(event, _)| event),
    )
    .await?;
    Ok((last, wake))
}

#[derive(sqlx::FromRow)]
pub(crate) struct EventRow {
    pub seq: i64,
    event_id: Uuid,
    event_type: String,
    resource_kind: String,
    resource_id: Uuid,
    resource_revision: Option<i64>,
    actor_kind: String,
    actor_id: Option<Uuid>,
    audit_event_id: Option<Uuid>,
    correlation_id: Option<Uuid>,
    causation_id: Option<Uuid>,
    payload: serde_json::Value,
    occurred_at: OffsetDateTime,
    pub visible: bool,
}

impl EventRow {
    pub(crate) fn project(
        self,
        kind: Option<&str>,
        event_type: Option<&str>,
    ) -> Option<Result<WorkspaceEvent, time::error::Format>> {
        (self.visible
            && kind.is_none_or(|kind| self.resource_kind == kind)
            && event_type.is_none_or(|event_type| self.event_type == event_type))
        .then(|| self.into_wire())
    }

    fn into_wire(self) -> Result<WorkspaceEvent, time::error::Format> {
        Ok(WorkspaceEvent {
            seq: self.seq.cast_unsigned(),
            event_id: self.event_id,
            event_type: self.event_type,
            resource_kind: self.resource_kind,
            resource_id: self.resource_id,
            resource_revision: self.resource_revision,
            actor_kind: self.actor_kind,
            actor_id: self.actor_id,
            audit_event_id: self.audit_event_id,
            correlation_id: self.correlation_id,
            causation_id: self.causation_id,
            payload: self.payload,
            occurred_at: self.occurred_at.format(&Rfc3339)?,
        })
    }
}

pub(crate) async fn head(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<(i64, i64), sqlx::Error> {
    Ok(sqlx::query_as(
        "SELECT pruned_before_seq, last_seq FROM workspace_event_heads
         WHERE (organization_id, workspace_id) = ($1, $2)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_optional(db)
    .await?
    .unwrap_or_default())
}

pub(crate) async fn scan(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    after: i64,
    limit: i64,
    reader: Reader,
) -> Result<Vec<EventRow>, sqlx::Error> {
    let visible = visible_workspace_resource("e.resource_kind", "e.resource_id", "$5", "$6");
    let sql = format!(
        "SELECT seq, event_id, event_type, resource_kind, resource_id, resource_revision, actor_kind,
                actor_id, audit_event_id, correlation_id, causation_id, payload, occurred_at, {visible} AS visible
         FROM workspace_events e
         WHERE (organization_id, workspace_id) = ($1, $2) AND seq > $3
         ORDER BY seq LIMIT $4"
    );
    sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(after)
        .bind(limit)
        .bind(reader.id)
        .bind(reader.kind)
        .fetch_all(db)
        .await
}

/// Advance eligible Workspace watermarks atomically with prefix deletion. Append and prune
/// acquire the Workspace authority lock before touching the head. Skip busy Workspaces.
///
/// # Errors
/// Returns a database error if the sweep could not commit.
pub async fn prune(pool: &sqlx::PgPool, batch_size: u32) -> Result<u64, sqlx::Error> {
    let mut tx = pool.begin_with(crate::auth::ISOLATION).await?;
    let cutoff: OffsetDateTime = sqlx::query_scalar("SELECT statement_timestamp()")
        .fetch_one(&mut *tx)
        .await?;
    let workspaces: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT w.organization_id, w.id
         FROM workspaces w
         JOIN workspace_event_heads h ON (h.organization_id, h.workspace_id) = (w.organization_id, w.id)
         JOIN workspace_events e ON (e.organization_id, e.workspace_id, e.seq)
                                  = (h.organization_id, h.workspace_id, h.pruned_before_seq + 1)
         WHERE e.expires_at <= $2
         AND NOT EXISTS (SELECT 1 FROM trigger_runs r
            WHERE (r.organization_id,r.workspace_id,r.live_event_id)=(e.organization_id,e.workspace_id,e.event_id))
         ORDER BY w.organization_id, w.id LIMIT $1 FOR UPDATE OF w SKIP LOCKED",
    )
    .bind(i64::from(batch_size))
    .bind(cutoff)
    .fetch_all(&mut *tx)
    .await?;
    let mut removed = 0;
    let mut budget = i64::from(batch_size);
    for (organization_id, workspace_id) in workspaces {
        let scope = WorkspaceScope {
            organization_id,
            workspace_id,
        };
        if budget == 0 {
            break;
        }
        let count = prune_prefix(&mut tx, scope, cutoff, budget).await?;
        budget = budget.saturating_sub(i64::try_from(count).unwrap_or(i64::MAX));
        removed += count;
    }
    tx.commit().await?;
    Ok(removed)
}

pub(crate) async fn prune_prefix(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    cutoff: OffsetDateTime,
    budget: i64,
) -> Result<u64, sqlx::Error> {
    let (current, last) = head(db, scope).await?;
    let WorkspaceScope {
        organization_id,
        workspace_id,
    } = scope;
    let pinned: Option<i64> = sqlx::query_scalar(
        "SELECT min(e.seq) FROM trigger_runs r JOIN workspace_events e
        ON (e.organization_id, e.workspace_id, e.event_id) = (r.organization_id, r.workspace_id, r.live_event_id)
        WHERE (r.organization_id, r.workspace_id) = ($1, $2) AND r.live_event_id IS NOT NULL",
    )
    .bind(organization_id)
    .bind(workspace_id)
    .fetch_one(&mut *db)
    .await?;
    let upper_bound = last
        .min(current.saturating_add(budget))
        .min(pinned.map_or(last, |seq| seq - 1));
    let expired: Vec<i64> = sqlx::query_scalar(
        "SELECT seq FROM workspace_events
         WHERE (organization_id, workspace_id) = ($1, $2) AND seq > $3 AND seq <= $4
           AND expires_at <= $5
         ORDER BY seq FOR UPDATE SKIP LOCKED",
    )
    .bind(organization_id)
    .bind(workspace_id)
    .bind(current)
    .bind(upper_bound)
    .bind(cutoff)
    .fetch_all(&mut *db)
    .await?;
    let mut target = current;
    for seq in expired {
        if seq != target + 1 {
            break;
        }
        target = seq;
    }
    if target == current {
        return Ok(0);
    }
    let removed = sqlx::query(
        "DELETE FROM workspace_events
         WHERE (organization_id, workspace_id) = ($1, $2) AND seq <= $3",
    )
    .bind(organization_id)
    .bind(workspace_id)
    .bind(target)
    .execute(&mut *db)
    .await?
    .rows_affected();
    sqlx::query(
        "UPDATE workspace_event_heads SET pruned_before_seq = $3
         WHERE (organization_id, workspace_id) = ($1, $2)",
    )
    .bind(organization_id)
    .bind(workspace_id)
    .bind(target)
    .execute(&mut *db)
    .await?;
    Ok(removed)
}
