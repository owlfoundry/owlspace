//! Transactional Workspace event log primitives and authenticated replay cursors.

use owlspace_types::WorkspaceEvent;
use sqlx::{AssertSqlSafe, PgConnection, Postgres, Transaction};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

use crate::channels::Reader;

use crate::authority::{
    AuthorityError, WorkspaceScope, lock_workspace, visible_workspace_resource,
};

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
    pub expires_at: Option<OffsetDateTime>,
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

/// Allocate the next sequence while holding the Workspace authority lock and append the event.
///
/// # Errors
/// Rejects a missing Workspace, a private stream, or a database failure.
pub async fn append(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    event: WorkspaceEventInput,
) -> Result<i64, AuthorityError> {
    Ok(append_with_wake(tx, scope, event).await?.0)
}

pub(crate) async fn append_with_wake(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    event: WorkspaceEventInput,
) -> Result<(i64, Option<OffsetDateTime>), AuthorityError> {
    if matches!(
        event.resource_kind.as_str(),
        "channel" | "dm" | "channel_message" | "message" | "inbox" | "notification"
    ) {
        return Err(AuthorityError::Invalid(
            "Private Inbox notices, Channel and DM messages do not enter Workspace replay",
        ));
    }
    lock_workspace(tx, scope).await?;
    let seq: i64 = sqlx::query_scalar(
        "UPDATE workspace_event_heads
         SET last_seq = last_seq + 1
         WHERE (organization_id, workspace_id) = ($1, $2)
         RETURNING last_seq",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO workspace_events
         (organization_id, workspace_id, seq, event_id, event_type, resource_kind, resource_id,
          resource_revision, actor_kind, actor_id, audit_event_id, correlation_id, causation_id,
          payload, occurred_at, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(seq)
    .bind(event.event_id)
    .bind(&event.event_type)
    .bind(&event.resource_kind)
    .bind(event.resource_id)
    .bind(event.resource_revision)
    .bind(&event.actor_kind)
    .bind(event.actor_id)
    .bind(event.audit_event_id)
    .bind(event.correlation_id)
    .bind(event.causation_id)
    .bind(&event.payload)
    .bind(event.occurred_at)
    .bind(event.expires_at)
    .execute(&mut **tx)
    .await?;
    let wake = crate::notifications::webhooks::enqueue(tx, scope, &event).await?;
    Ok((seq, wake))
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
    let workspaces: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT w.organization_id, w.id
         FROM workspaces w
         JOIN workspace_event_heads h ON (h.organization_id, h.workspace_id) = (w.organization_id, w.id)
         JOIN workspace_events e ON (e.organization_id, e.workspace_id, e.seq)
                                  = (h.organization_id, h.workspace_id, h.pruned_before_seq + 1)
         WHERE e.expires_at <= statement_timestamp()
         AND NOT EXISTS (SELECT 1 FROM trigger_runs r
            WHERE (r.organization_id,r.workspace_id,r.live_event_id)=(e.organization_id,e.workspace_id,e.event_id))
         ORDER BY w.organization_id, w.id LIMIT $1 FOR UPDATE OF w SKIP LOCKED",
    )
    .bind(i64::from(batch_size))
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
        let (current, last) = head(&mut tx, scope).await?;
        let pinned: Option<i64> = sqlx::query_scalar(
            "SELECT min(e.seq) FROM trigger_runs r JOIN workspace_events e
            ON (e.organization_id, e.workspace_id, e.event_id) = (r.organization_id, r.workspace_id, r.live_event_id)
            WHERE (r.organization_id, r.workspace_id) = ($1, $2) AND r.live_event_id IS NOT NULL",
        )
        .bind(organization_id)
        .bind(workspace_id)
        .fetch_one(&mut *tx)
        .await?;
        let upper_bound = last
            .min(current.saturating_add(budget))
            .min(pinned.map_or(last, |seq| seq - 1));
        let expired: Vec<i64> = sqlx::query_scalar(
            "SELECT seq FROM workspace_events
             WHERE (organization_id, workspace_id) = ($1, $2) AND seq > $3 AND seq <= $4
               AND expires_at <= statement_timestamp()
             ORDER BY seq FOR UPDATE SKIP LOCKED",
        )
        .bind(organization_id)
        .bind(workspace_id)
        .bind(current)
        .bind(upper_bound)
        .fetch_all(&mut *tx)
        .await?;
        let mut target = current;
        for seq in expired {
            if seq != target + 1 {
                break;
            }
            target = seq;
        }
        if target == current {
            continue;
        }
        budget -= target - current;
        removed += sqlx::query(
            "DELETE FROM workspace_events
             WHERE (organization_id, workspace_id) = ($1, $2) AND seq <= $3",
        )
        .bind(organization_id)
        .bind(workspace_id)
        .bind(target)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        sqlx::query(
            "UPDATE workspace_event_heads SET pruned_before_seq = $3
             WHERE (organization_id, workspace_id) = ($1, $2)",
        )
        .bind(organization_id)
        .bind(workspace_id)
        .bind(target)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(removed)
}
