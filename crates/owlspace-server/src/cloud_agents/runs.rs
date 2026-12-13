use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use crate::authority::WorkspaceScope;

const STOP: &str = "UPDATE cloud_delivery_runs SET
    stop_requested_at=COALESCE(stop_requested_at,statement_timestamp()),
    next_poll_at=LEAST(next_poll_at,statement_timestamp()),updated_at=statement_timestamp()
    WHERE stop_requested_at IS NULL AND stop_confirmed_at IS NULL
        AND state NOT IN ('succeeded','failed','superseded','stopped')";

pub(crate) async fn stop_machine(
    db: &mut PgConnection,
    org: Uuid,
    machine: Uuid,
) -> sqlx::Result<()> {
    sqlx::query(AssertSqlSafe(format!(
        "{STOP} AND (organization_id,machine_id)=($1,$2)"
    )))
    .bind(org)
    .bind(machine)
    .execute(db)
    .await?;
    Ok(())
}

pub(crate) async fn stop_agents(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    agents: &[Uuid],
) -> sqlx::Result<()> {
    sqlx::query(AssertSqlSafe(format!(
        "{STOP} AND (organization_id,workspace_id)=($1,$2) AND agent_id=ANY($3)"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(agents)
    .execute(db)
    .await?;
    Ok(())
}

pub(crate) async fn stop_deliveries(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    deliveries: &[Uuid],
) -> sqlx::Result<()> {
    if !deliveries.is_empty() {
        sqlx::query(AssertSqlSafe(format!(
            "{STOP} AND (organization_id,workspace_id)=($1,$2) AND delivery_id=ANY($3)"
        )))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(deliveries)
        .execute(db)
        .await?;
    }
    Ok(())
}
