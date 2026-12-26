//! A deleted Workspace keeps its billing identity and audit principals. Its business
//! data is reclaimed leaf-first, so a parent cascade never sets the batch size.

use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::authority::lock_busy;

use super::pass::Batch;

#[derive(Clone, Copy)]
enum Step {
    Delete(&'static str),
    Child(&'static str, &'static str, &'static str),
    Clear(&'static str, &'static str, &'static str),
    ClearDefaultProject,
    AdditionalProjectRoots,
}

use Step::{Child, Clear, Delete};

// The tombstone checkpoints this order. Delete scoped child rows explicitly before
// their parents; break nullable references in batches before deleting either side.
const STEPS: &[Step] = &[
    Delete("notification_deliveries"),
    Delete("outbound_webhooks"),
    Delete("notifications"),
    Delete("delivery_context_observations"),
    Delete("cloud_delivery_runs"),
    Delete("cloud_context_bindings"),
    Delete("deliveries"),
    Delete("schedule_runs"),
    Delete("trigger_runs"),
    Delete("schedule_targets"),
    Delete("trigger_targets"),
    Delete("schedules"),
    Delete("event_triggers"),
    Delete("workspace_events"),
    Delete("workspace_event_heads"),
    Delete("guard_counters"),
    Delete("upload_intents"),
    Delete("attachments"),
    Delete("card_artifacts"),
    Clear(
        "space_paths",
        "current_version_id IS NOT NULL",
        "current_version_id=NULL",
    ),
    Delete("space_file_versions"),
    Delete("space_paths"),
    Delete("channel_message_card_links"),
    Delete("card_comment_card_links"),
    Delete("channel_messages"),
    Delete("channel_read_cursors"),
    Delete("channel_members"),
    Delete("channels"),
    Delete("card_comments"),
    Delete("card_activity"),
    Delete("card_subscriptions"),
    Delete("card_dependencies"),
    Delete("card_labels"),
    Delete("work_claims"),
    Delete("blocking_gates"),
    Clear(
        "cards",
        "parent_card_id IS NOT NULL OR execution_agent_id IS NOT NULL",
        "parent_card_id=NULL,execution_agent_id=NULL,execution_authorizer_account_id=NULL,execution_authorizer_principal_id=NULL",
    ),
    Delete("card_assignees"),
    Delete("cards"),
    Delete("milestones"),
    Delete("labels"),
    Delete("saved_view_defaults"),
    Delete("saved_views"),
    Delete("columns"),
    Delete("boards"),
    Delete("instruction_items"),
    Delete("memory_files"),
    Child("skill_files", "skills", "skill_id"),
    Delete("skills"),
    Child("connector_tools", "connectors", "connector_id"),
    Child("connector_auth_flows", "connectors", "connector_id"),
    Delete("connectors"),
    Delete("workspace_project_machines"),
    Delete("idempotency_records"),
    Step::ClearDefaultProject,
    Step::AdditionalProjectRoots,
    Delete("workspace_projects"),
];

pub(super) async fn purge(
    pool: &PgPool,
    cutoff: OffsetDateTime,
    limit: u32,
) -> sqlx::Result<Batch> {
    match purge_batch(pool, cutoff, limit).await {
        Err(error) if lock_busy(&error) => Ok(Batch {
            blocked: true,
            ..Batch::default()
        }),
        result => result,
    }
}

async fn purge_batch(pool: &PgPool, cutoff: OffsetDateTime, limit: u32) -> sqlx::Result<Batch> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL lock_timeout = '35ms'")
        .execute(&mut *tx)
        .await?;
    let workspace: Option<(Uuid, Uuid, i16)> = sqlx::query_as(
        "SELECT w.organization_id,w.id,w.cleanup_step FROM workspaces w
         WHERE w.status='deleted' AND w.cleanup_completed_at IS NULL AND w.deleted_at <= $1 - interval '24 hours'
           AND NOT EXISTS (SELECT 1 FROM blob_gc_jobs b WHERE (b.organization_id,b.workspace_id)=(w.organization_id,w.id))
           AND NOT EXISTS (SELECT 1 FROM ws_connections c WHERE (c.organization_id,c.workspace_id)=(w.organization_id,w.id))
           AND NOT EXISTS (SELECT 1 FROM upload_intents i WHERE (i.organization_id,i.workspace_id)=(w.organization_id,w.id)
                       AND (i.status IN ('pending','publishing') OR i.local_stage_reserved OR i.local_copy_reserved))
           AND NOT EXISTS (SELECT 1 FROM cloud_delivery_runs r WHERE (r.organization_id,r.workspace_id)=(w.organization_id,w.id)
                       AND (r.state NOT IN ('succeeded','failed','superseded','stopped') OR r.stop_confirmed_at IS NULL))
           AND NOT EXISTS (SELECT 1 FROM notification_deliveries n WHERE (n.organization_id,n.workspace_id)=(w.organization_id,w.id)
                       AND n.state='sending' AND n.lease_until>statement_timestamp())
           AND (w.files_retired_at IS NOT NULL OR (
               NOT EXISTS (SELECT 1 FROM space_file_versions v WHERE (v.organization_id,v.workspace_id)=(w.organization_id,w.id) AND v.deleted_at IS NULL)
               AND NOT EXISTS (SELECT 1 FROM attachments a WHERE (a.organization_id,a.workspace_id)=(w.organization_id,w.id) AND a.deleted_at IS NULL)))
         ORDER BY w.deleted_at,w.organization_id,w.id LIMIT 1 FOR UPDATE OF w SKIP LOCKED",
    ).bind(cutoff).fetch_optional(&mut *tx).await?;
    let Some((org, workspace, next)) = workspace else {
        return Ok(Batch::default());
    };
    let start = usize::from(next.cast_unsigned());
    let mut cursor = start;
    let mut remaining = u64::from(limit);
    // Advance through a few empty tables without prolonging the Workspace transaction.
    for _ in 0..8 {
        let Some(step) = STEPS.get(cursor) else { break };
        let removed = step.apply(&mut tx, org, workspace, remaining).await?;
        if removed == remaining {
            remaining = 0;
            break;
        }
        remaining -= removed;
        cursor += 1;
    }
    let complete = cursor == STEPS.len();
    sqlx::query("UPDATE workspaces SET cleanup_step=$3,
        cleanup_completed_at=CASE WHEN $4 THEN statement_timestamp() END WHERE (organization_id,id)=($1,$2)")
        .bind(org).bind(workspace).bind(i16::try_from(cursor).expect("bounded cleanup steps"))
        .bind(complete).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Batch {
        processed: u64::from(limit) - remaining,
        more_possible: true,
        advanced: complete || cursor > start,
        ..Batch::default()
    })
}

impl Step {
    async fn apply(
        self,
        db: &mut PgConnection,
        org: Uuid,
        workspace: Uuid,
        limit: u64,
    ) -> sqlx::Result<u64> {
        let (table, join, condition, mutation) = match self {
            Self::Delete(table) => (
                table,
                String::new(),
                "(e.organization_id,e.workspace_id)=($1,$2)",
                format!("DELETE FROM {table} t USING selected s"),
            ),
            Self::Child(table, parent, key) => (
                table,
                format!("JOIN {parent} p ON (p.organization_id,p.id)=(e.organization_id,e.{key})"),
                "(p.organization_id,p.workspace_id)=($1,$2)",
                format!("DELETE FROM {table} t USING selected s"),
            ),
            Self::ClearDefaultProject => {
                return Ok(sqlx::query("UPDATE workspaces SET default_project_id=NULL
                    WHERE (organization_id,id)=($1,$2) AND default_project_id IS NOT NULL")
                    .bind(org).bind(workspace).execute(db).await?.rows_affected());
            }
            Self::AdditionalProjectRoots => (
                "workspace_project_roots",
                "JOIN workspace_projects p ON (p.organization_id,p.workspace_id,p.id)=(e.organization_id,e.workspace_id,e.project_id)".into(),
                "(e.organization_id,e.workspace_id)=($1,$2) AND e.id<>p.primary_root_id",
                "DELETE FROM workspace_project_roots t USING selected s".into(),
            ),
            Self::Clear(table, condition, set) => (
                table,
                String::new(),
                condition,
                format!("UPDATE {table} t SET {set} FROM selected s"),
            ),
        };
        let scoped = if matches!(self, Self::Clear(..)) {
            "AND (e.organization_id,e.workspace_id)=($1,$2)"
        } else {
            ""
        };
        Ok(sqlx::query(AssertSqlSafe(format!("WITH selected AS (
            SELECT e.ctid FROM {table} e {join} WHERE ({condition}) {scoped} LIMIT $3 FOR UPDATE OF e
        ) {mutation} WHERE t.ctid=s.ctid")))
            .bind(org).bind(workspace).bind(i64::try_from(limit).expect("bounded cleanup rows"))
            .execute(db).await?.rows_affected())
    }
}
