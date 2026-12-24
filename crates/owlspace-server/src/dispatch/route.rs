use sqlx::{AssertSqlSafe, Postgres, Transaction};
use uuid::Uuid;

use crate::authority::WorkspaceScope;

pub(super) async fn channel_project(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    project: Option<Uuid>,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COALESCE($3,default_project_id) FROM workspaces WHERE (organization_id,id)=($1,$2)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(project)
    .fetch_one(&mut **tx)
    .await
}

pub(super) async fn automation_anchor(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    card: Option<Uuid>,
    board: Option<Uuid>,
) -> Result<(Option<Uuid>, Option<Uuid>), sqlx::Error> {
    sqlx::query_as("SELECT b.id, COALESCE(c.project_id, b.project_id, w.default_project_id)
        FROM workspaces w
        LEFT JOIN cards c ON (c.organization_id, c.workspace_id, c.id) = (w.organization_id, w.id, $3)
        LEFT JOIN boards b ON (b.organization_id, b.workspace_id, b.id) = (w.organization_id, w.id, COALESCE(c.board_id, $4))
        WHERE (w.organization_id, w.id) = ($1, $2)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(board)
        .fetch_one(&mut **tx).await
}

pub(crate) fn reservation(managed: bool, project: Option<Uuid>) -> (&'static str, Option<Uuid>) {
    match (managed, project) {
        (true, _) => ("managed", None),
        (false, Some(id)) => ("project", Some(id)),
        (false, None) => ("greenfield", None),
    }
}

pub(super) async fn project_is_multi(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    project: Uuid,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM workspace_project_roots
        WHERE (organization_id,workspace_id,project_id)=($1,$2,$3) OFFSET 1)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(project)
    .fetch_one(&mut **tx)
    .await
}

pub(crate) enum RouteChange {
    Card(Uuid),
    Board(Uuid),
    Channel(Uuid),
    Workspace,
    Project {
        project: Uuid,
        machine: Option<Uuid>,
    },
}

/// Fence unclaimed local deliveries when the governing logical project changes.
/// The Workspace's authority fence is held by the governing mutation.
pub(crate) async fn supersede_routes(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    change: RouteChange,
) -> Result<bool, sqlx::Error> {
    let (filter, id, project) = match change {
        RouteChange::Card(id) => ("target.card_id=$3", Some(id), None),
        RouteChange::Board(id) => ("COALESCE(c.board_id,target.board_id)=$3", Some(id), None),
        RouteChange::Channel(id) => ("target.channel_id=$3", Some(id), None),
        RouteChange::Project { project, machine } => (
            "($3::uuid IS NULL OR target.machine_id=$3)",
            machine,
            Some(project),
        ),
        RouteChange::Workspace => ("$3::uuid IS NULL", None, None),
    };
    let result=sqlx::query(AssertSqlSafe(format!("WITH current_route AS (
        SELECT target.id, p.id AS project_id
        FROM deliveries target JOIN workspaces w ON (w.organization_id,w.id)=(target.organization_id,target.workspace_id)
        LEFT JOIN cards c ON (c.organization_id,c.workspace_id,c.id)=(target.organization_id,target.workspace_id,target.card_id)
        LEFT JOIN boards b ON (b.organization_id,b.workspace_id,b.id)=(target.organization_id,target.workspace_id,COALESCE(c.board_id,target.board_id))
        LEFT JOIN channels ch ON (ch.organization_id,ch.workspace_id,ch.id)=(target.organization_id,target.workspace_id,target.channel_id)
        LEFT JOIN workspace_projects p ON (p.organization_id,p.workspace_id,p.id)
            =(target.organization_id,target.workspace_id,COALESCE(c.project_id,b.project_id,ch.project_id,w.default_project_id))
        WHERE (target.organization_id,target.workspace_id)=($1,$2) AND ({filter})
            AND ($4::uuid IS NULL OR p.id=$4 OR target.project_id=$4)
            AND target.route_mode<>'managed' AND target.state IN ('pending','offered','receipted','parked')
    ) UPDATE deliveries d SET state='superseded',reason='project_route_changed',retry_at=NULL,claim_by=NULL,
        attempt_lease_until=NULL,lease_until=NULL,task_status='superseded',task_observed_at=clock_timestamp(),
        status_dirty_generation=status_dirty_generation+1,status_dirty_at=clock_timestamp(),updated_at=clock_timestamp()
        FROM current_route WHERE (d.organization_id,d.workspace_id,d.id)=($1,$2,current_route.id)
        AND (d.project_id IS DISTINCT FROM current_route.project_id OR d.project_id=$4)")))
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(project).execute(&mut **tx).await?;
    let changed = result.rows_affected() > 0;
    if changed {
        super::automation::settle_superseded_runs(tx, scope).await?;
    }
    Ok(changed)
}
