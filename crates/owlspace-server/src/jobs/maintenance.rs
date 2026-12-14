use sqlx::{AssertSqlSafe, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    auth::ISOLATION,
    authority::{Authority, AuthorityError, WorkspaceScope, lock_accounts},
    events,
    files::SpaceFiles,
    inbox,
    kanban::{
        ARCHIVE_WORKSPACE_JOIN, CARD_JOINS, KanbanError, auto_archive_card, auto_archive_predicate,
    },
    presence,
};

use super::{JobError, JobRunner};

#[derive(Clone, Copy, sqlx::FromRow)]
struct ArchiveCandidate {
    completed_at: OffsetDateTime,
    organization_id: Uuid,
    workspace_id: Uuid,
    id: Uuid,
}

pub(super) async fn archive_terminal(
    pool: &PgPool,
    authority: &Authority,
    batch_size: u32,
) -> Result<u64, JobError> {
    let predicate = auto_archive_predicate();
    let candidates = format!("SELECT c.completed_at,c.organization_id,c.workspace_id,c.id
        FROM cards c {CARD_JOINS} {ARCHIVE_WORKSPACE_JOIN}
        WHERE {predicate} AND c.completed_at <= (SELECT clock_timestamp()) - interval '24 hours'
          AND NOT(c.organization_id=ANY($1)) AND NOT(c.workspace_id=ANY($2))
          AND ($3::timestamptz IS NULL OR (c.completed_at,c.organization_id,c.workspace_id,c.id)>($3,$4,$5,$6))
        ORDER BY c.completed_at,c.organization_id,c.workspace_id,c.id LIMIT 1");
    let mut cursor: Option<ArchiveCandidate> = None;
    let mut skipped_organizations = Vec::<Uuid>::new();
    let mut busy = Vec::<Uuid>::new();
    let mut archived = 0;
    while archived < u64::from(batch_size) {
        let mut tx = pool.begin_with(ISOLATION).await?;
        let candidate: Option<ArchiveCandidate> =
            sqlx::query_as(AssertSqlSafe(candidates.as_str()))
                .bind(&skipped_organizations)
                .bind(&busy)
                .bind(cursor.map(|c| c.completed_at))
                .bind(cursor.map(|c| c.organization_id))
                .bind(cursor.map(|c| c.workspace_id))
                .bind(cursor.map(|c| c.id))
                .fetch_optional(&mut *tx)
                .await?;
        let Some(candidate) = candidate else { break };
        cursor = Some(candidate);
        let scope = WorkspaceScope {
            organization_id: candidate.organization_id,
            workspace_id: candidate.workspace_id,
        };
        // Serialize admission with suspension without waiting on a busy Organization.
        let locked = sqlx::query_scalar::<_, i32>(
            "SELECT 1 FROM organizations WHERE id = $1 FOR SHARE SKIP LOCKED",
        )
        .bind(scope.organization_id)
        .fetch_optional(&mut *tx)
        .await?;
        if locked.is_none() {
            skipped_organizations.push(scope.organization_id);
            tx.rollback().await?;
            continue;
        }
        match authority
            .check_write_access(&mut tx, scope.organization_id)
            .await
        {
            Ok(()) => (),
            Err(AuthorityError::OrganizationSuspended) => {
                skipped_organizations.push(scope.organization_id);
                tx.rollback().await?;
                continue;
            }
            Err(error) => return Err(KanbanError::from(error).into()),
        }
        let replay_ttl = authority
            .workspace_replay_ttl(&mut tx, scope)
            .await
            .map_err(KanbanError::from)?;
        let locked = sqlx::query_scalar::<_, Uuid>("SELECT w.id FROM workspaces w
            WHERE (w.organization_id,w.id)=($1,$2) AND w.status='active' FOR UPDATE OF w SKIP LOCKED")
            .bind(scope.organization_id).bind(scope.workspace_id).fetch_optional(&mut *tx).await?;
        if locked.is_none() {
            busy.push(scope.workspace_id);
            tx.rollback().await?;
            continue;
        }
        let replay = auto_archive_card(
            &mut tx,
            scope,
            candidate.id,
            authority.authorizer(),
            replay_ttl,
        )
        .await?;
        tx.commit().await?;
        if let Some(replay) = replay {
            archived += 1;
            replay.committed(scope);
        }
    }
    Ok(archived)
}

pub(super) async fn files(files: &SpaceFiles) -> u64 {
    match files.maintain_files().await {
        Ok(processed) => processed,
        Err(error) => {
            tracing::warn!(%error, "file accounting maintenance failed");
            0
        }
    }
}

async fn prune_sessions(
    pool: &PgPool,
    jobs: &JobRunner,
    limit: i64,
    refresh: bool,
) -> sqlx::Result<u64> {
    let cutoff: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(pool)
        .await?;
    let mut changes = presence::Changes::default();
    let mut processed = 0;
    let (mut after_at, mut after_id) = (None, None);
    'pages: loop {
        let candidates: Vec<(OffsetDateTime, Uuid, Uuid)> = sqlx::query_as(
            "SELECT deadline, id, account_id FROM (
                SELECT id, account_id, CASE WHEN $1 THEN refresh_deadline ELSE expires_at END AS deadline FROM bff_sessions
             ) sessions WHERE deadline <= $2 AND ($3::timestamptz IS NULL OR (deadline, id) > ($3, $4))
             ORDER BY deadline, id LIMIT $5",
        ).bind(refresh).bind(cutoff).bind(after_at).bind(after_id).bind(limit).fetch_all(pool).await?;
        if candidates.is_empty() {
            break;
        }
        for (deadline, session, account) in candidates {
            (after_at, after_id) = (Some(deadline), Some(session));
            let mut tx = pool.begin().await?;
            lock_accounts(&mut tx, &[account]).await?;
            let keys =
                presence::account_keys(&mut tx, account, Some(session), None, None, false).await?;
            presence::lock_workspaces(&mut tx, &keys).await?;
            let selected: Option<Uuid> = sqlx::query_scalar("SELECT id FROM bff_sessions
                WHERE id = $1 AND account_id = $2 AND (CASE WHEN $3 THEN refresh_deadline ELSE expires_at END) <= $4
                FOR UPDATE SKIP LOCKED").bind(session).bind(account).bind(refresh).bind(cutoff).fetch_optional(&mut *tx).await?;
            if selected.is_none() {
                continue;
            }
            let transition =
                crate::carriers::kick_browser(&mut tx, account, Some(session), None, None).await?;
            crate::notifications::push::remove_session(&mut tx, account, Some(session)).await?;
            sqlx::query("DELETE FROM bff_sessions WHERE (id, account_id) = ($1, $2)")
                .bind(session)
                .bind(account)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            changes.extend(transition);
            processed += 1;
            if processed >= limit.unsigned_abs() {
                break 'pages;
            }
        }
    }
    changes.publish(jobs).await;
    Ok(processed)
}

// Independent retention batches do not hold locks across external delivery.
pub(super) async fn prune(
    pool: &PgPool,
    jobs: &JobRunner,
    authority: &Authority,
    batch_size: u32,
) -> Result<u64, JobError> {
    let limit = i64::from(batch_size);
    let mut processed = prune_sessions(pool, jobs, limit, false).await?;
    processed += prune_sessions(pool, jobs, limit, true).await?;
    for statement in [
        "WITH expired AS (
            SELECT organization_id, id FROM enrollments WHERE expires_at <= (SELECT clock_timestamp())
            ORDER BY expires_at ASC LIMIT $1 FOR UPDATE SKIP LOCKED
        ) DELETE FROM enrollments e USING expired
          WHERE (e.organization_id, e.id) = (expired.organization_id, expired.id)",
        "WITH expired AS (
            SELECT code_hash FROM agent_connect_codes WHERE expires_at <= (SELECT clock_timestamp())
            ORDER BY expires_at ASC LIMIT $1 FOR UPDATE SKIP LOCKED
        ) DELETE FROM agent_connect_codes c USING expired WHERE c.code_hash = expired.code_hash",
        // No surrogate key: use the physical row locator within this one statement only.
        "WITH expired AS (
            SELECT ctid FROM idempotency_records WHERE expires_at <= (SELECT clock_timestamp())
            ORDER BY expires_at ASC LIMIT $1 FOR UPDATE SKIP LOCKED
        ) DELETE FROM idempotency_records r USING expired WHERE r.ctid = expired.ctid",
        "WITH expired AS (
            SELECT id FROM password_reset_tokens
            WHERE expires_at <= (SELECT clock_timestamp()) OR consumed_at IS NOT NULL
            ORDER BY expires_at ASC LIMIT $1 FOR UPDATE SKIP LOCKED
        ) DELETE FROM password_reset_tokens t USING expired WHERE t.id = expired.id",
        "WITH expired AS (
            SELECT organization_id, id FROM invites
            WHERE expires_at IS NOT NULL AND expires_at <= (SELECT clock_timestamp())
            ORDER BY expires_at ASC LIMIT $1 FOR UPDATE SKIP LOCKED
        ) DELETE FROM invites i USING expired
          WHERE (i.organization_id, i.id) = (expired.organization_id, expired.id)",
        "WITH expired AS (
            SELECT project_id, app_id, event_id FROM webhook_receipts
            WHERE received_at <= (SELECT clock_timestamp() - interval '7 days')
            ORDER BY received_at ASC LIMIT $1 FOR UPDATE SKIP LOCKED
        ) DELETE FROM webhook_receipts r USING expired
          WHERE (r.project_id, r.app_id, r.event_id) = (expired.project_id, expired.app_id, expired.event_id)",
    ] {
        processed += sqlx::query(statement)
            .bind(limit)
            .execute(pool)
            .await?
            .rows_affected();
    }
    let mut tx = pool.begin().await?;
    let codes: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT organization_id, id FROM pat_exchange_codes
         WHERE expires_at <= (SELECT clock_timestamp()) OR consumed_at IS NOT NULL
         ORDER BY expires_at ASC LIMIT $1 FOR UPDATE SKIP LOCKED",
    )
    .bind(limit)
    .fetch_all(&mut *tx)
    .await?;
    if !codes.is_empty() {
        let (organizations, ids): (Vec<_>, Vec<_>) = codes.into_iter().unzip();
        // Workspace grants belong to the one-use code. The PAT's non-secret setup_id is
        // independent of the code and survives its removal.
        sqlx::query(
            "DELETE FROM pat_exchange_code_workspaces w
             USING unnest($1::uuid[], $2::uuid[]) AS codes(organization_id, id)
             WHERE (w.organization_id, w.code_id) = (codes.organization_id, codes.id)",
        )
        .bind(&organizations)
        .bind(&ids)
        .execute(&mut *tx)
        .await?;
        processed += sqlx::query(
            "DELETE FROM pat_exchange_codes c
             USING unnest($1::uuid[], $2::uuid[]) AS codes(organization_id, id)
             WHERE (c.organization_id, c.id) = (codes.organization_id, codes.id)",
        )
        .bind(&organizations)
        .bind(&ids)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    }
    tx.commit().await?;
    processed += prune_oauth(pool, limit).await?;
    let replay_start = std::time::Instant::now();
    for _ in 0..4 {
        let removed = events::prune(pool, batch_size).await?;
        processed += removed;
        if removed < u64::from(batch_size)
            || replay_start.elapsed() >= std::time::Duration::from_secs(1)
        {
            break;
        }
    }
    processed += inbox::prune(pool, batch_size).await?;
    processed += prune_automation(pool, authority, batch_size).await?;
    Ok(processed)
}

async fn prune_oauth(pool: &PgPool, limit: i64) -> Result<u64, JobError> {
    let mut processed = 0;
    for stmt in [
        // Keep consumed codes through their original lifetime so prompt replay still revokes
        // the grant. An already-terminal family no longer needs that evidence.
        "WITH grants AS MATERIALIZED (
            SELECT g.organization_id, g.id, g.revoked_at FROM oauth_grants g
            WHERE EXISTS (SELECT 1 FROM oauth_auth_codes c
                WHERE (c.organization_id, c.grant_id) = (g.organization_id, g.id)
                  AND (c.expires_at <= statement_timestamp() OR (c.consumed_at IS NOT NULL AND g.revoked_at IS NOT NULL)))
            ORDER BY g.organization_id, g.id LIMIT $1 FOR UPDATE OF g SKIP LOCKED
         ), locked AS (
            SELECT c.organization_id, c.id FROM grants g
            JOIN oauth_auth_codes c ON (c.organization_id, c.grant_id) = (g.organization_id, g.id)
            WHERE c.expires_at <= statement_timestamp() OR (c.consumed_at IS NOT NULL AND g.revoked_at IS NOT NULL)
            ORDER BY c.expires_at, c.id LIMIT $1 FOR UPDATE OF c SKIP LOCKED
         ) DELETE FROM oauth_auth_codes c USING locked l WHERE (c.organization_id, c.id) = (l.organization_id, l.id)",
        "WITH grants AS MATERIALIZED (
            SELECT g.organization_id, g.id, g.expires_at, g.revoked_at FROM oauth_grants g
            WHERE EXISTS (SELECT 1 FROM oauth_tokens t
                WHERE (t.organization_id, t.grant_id) = (g.organization_id, g.id)
                  AND ((t.kind = 'access' AND (t.expires_at <= statement_timestamp() OR t.revoked_at IS NOT NULL))
                    OR (t.kind = 'refresh' AND (g.expires_at <= statement_timestamp() OR g.revoked_at IS NOT NULL))))
            ORDER BY g.organization_id, g.id LIMIT $1 FOR UPDATE OF g SKIP LOCKED
         ), locked AS (
            SELECT t.organization_id, t.id FROM grants g
            JOIN oauth_tokens t ON (t.organization_id, t.grant_id) = (g.organization_id, g.id)
            WHERE (t.kind = 'access' AND (t.expires_at <= statement_timestamp() OR t.revoked_at IS NOT NULL))
               OR (t.kind = 'refresh' AND (g.expires_at <= statement_timestamp() OR g.revoked_at IS NOT NULL))
            ORDER BY t.expires_at, t.id LIMIT $1 FOR UPDATE OF t SKIP LOCKED
         ) DELETE FROM oauth_tokens t USING locked l WHERE (t.organization_id, t.id) = (l.organization_id, l.id)",
    ] {
        processed += sqlx::query(stmt).bind(limit).execute(pool).await?.rows_affected();
    }
    let mut tx = pool.begin().await?;
    let clients: Vec<String> = sqlx::query_scalar("SELECT c.client_id FROM oauth_clients c
        WHERE c.registration_method = 'dcr' AND c.created_at <= statement_timestamp() - interval '30 days'
          AND NOT EXISTS (SELECT 1 FROM oauth_grants g WHERE g.client_id = c.client_id)
        ORDER BY c.created_at, c.client_id LIMIT $1 FOR UPDATE OF c SKIP LOCKED")
        .bind(limit).fetch_all(&mut *tx).await?;
    if !clients.is_empty() {
        // Recheck in a fresh snapshot after locking the clients, excluding finalized consents.
        processed += sqlx::query(
            "DELETE FROM oauth_clients c WHERE c.client_id = ANY($1)
            AND NOT EXISTS (SELECT 1 FROM oauth_grants g WHERE g.client_id = c.client_id)",
        )
        .bind(clients)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    }
    tx.commit().await?;
    Ok(processed)
}

const RUN_TABLES: [(&str, &str, &str); 2] = [
    ("schedule_runs", "schedule_run", "schedule_run_id"),
    ("trigger_runs", "trigger_run", "trigger_run_id"),
];

fn unpinned_run(anchor_kind: &str, child_key: &str) -> String {
    format!("NOT EXISTS (SELECT 1 FROM notifications n
        WHERE (n.organization_id,n.workspace_id)=(r.organization_id,r.workspace_id) AND n.archived_at IS NULL
          AND ((n.anchor_kind='{anchor_kind}' AND n.anchor_id=r.id)
            OR (n.source_id=r.id AND n.source_kind IN ('{anchor_kind}','schedule_circuit_pause'))))
      AND NOT EXISTS (SELECT 1 FROM workspace_events e
        WHERE (e.organization_id,e.workspace_id)=(r.organization_id,r.workspace_id)
          AND e.resource_kind='{anchor_kind}' AND e.resource_id=r.id)
      AND NOT EXISTS (SELECT 1 FROM deliveries d
        WHERE (d.organization_id,d.workspace_id,d.{child_key})=(r.organization_id,r.workspace_id,r.id)
          AND d.state NOT IN ('succeeded','failed','superseded'))")
}

#[derive(sqlx::FromRow)]
struct TerminalRun {
    terminal_at: OffsetDateTime,
    organization_id: Uuid,
    workspace_id: Uuid,
    id: Uuid,
    kind: String,
}

async fn prune_automation(
    pool: &PgPool,
    authority: &Authority,
    batch_size: u32,
) -> Result<u64, JobError> {
    if batch_size == 0 {
        return Ok(0);
    }
    let mut connection = pool.acquire().await?;
    let scopes: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT organization_id,workspace_id FROM schedule_runs WHERE terminal_at IS NOT NULL
         UNION SELECT organization_id,workspace_id FROM trigger_runs WHERE terminal_at IS NOT NULL",
    )
    .fetch_all(&mut *connection)
    .await?;
    let (organizations, workspaces): (Vec<_>, Vec<_>) = scopes.into_iter().unzip();
    let mut retention = Vec::with_capacity(organizations.len());
    for (&organization_id, &workspace_id) in organizations.iter().zip(&workspaces) {
        let scope = WorkspaceScope {
            organization_id,
            workspace_id,
        };
        let limits = authority
            .automation_limits(&mut connection, scope)
            .await
            .map_err(KanbanError::from)?;
        retention.push(i64::from(limits.automation_run_retention_days));
    }
    drop(connection);
    let queries = RUN_TABLES.map(|(table, kind, child)| {
        let unpinned = unpinned_run(kind, child);
        format!("SELECT r.terminal_at,r.organization_id,r.workspace_id,r.id,'{kind}'::text AS kind
            FROM {table} r JOIN policies p USING (organization_id,workspace_id)
            WHERE r.terminal_at < statement_timestamp() - p.days * interval '1 day' AND {unpinned}
              AND NOT(r.organization_id=ANY($9)) AND NOT(r.workspace_id=ANY($10))
              AND ($4::timestamptz IS NULL OR (r.terminal_at,r.organization_id,r.workspace_id,r.id,'{kind}'::text)
                   > ($4,$5,$6,$7,$8))")
    });
    let candidates = format!("WITH policies AS (
        SELECT * FROM unnest($1::uuid[],$2::uuid[],$3::bigint[]) AS p(organization_id,workspace_id,days)
    ) {} UNION ALL {} ORDER BY terminal_at,organization_id,workspace_id,id,kind LIMIT $11", queries[0], queries[1]);
    let mut cursor: Option<TerminalRun> = None;
    let mut busy_orgs = Vec::new();
    let mut busy_workspaces = Vec::new();
    let mut pruned = 0;
    while pruned < u64::from(batch_size) {
        let after = cursor.as_ref();
        let rows: Vec<TerminalRun> = sqlx::query_as(AssertSqlSafe(candidates.as_str()))
            .bind(&organizations)
            .bind(&workspaces)
            .bind(&retention)
            .bind(after.map(|r| r.terminal_at))
            .bind(after.map(|r| r.organization_id))
            .bind(after.map(|r| r.workspace_id))
            .bind(after.map(|r| r.id))
            .bind(after.map(|r| r.kind.as_str()))
            .bind(&busy_orgs)
            .bind(&busy_workspaces)
            .bind(i64::from(batch_size) - i64::try_from(pruned).expect("batch bound"))
            .fetch_all(pool)
            .await?;
        if rows.is_empty() {
            break;
        }
        for row in rows {
            if !busy_orgs.contains(&row.organization_id)
                && !busy_workspaces.contains(&row.workspace_id)
            {
                pruned +=
                    prune_terminal_run(pool, authority, &row, &mut busy_orgs, &mut busy_workspaces)
                        .await?;
            }
            cursor = Some(row);
        }
    }
    Ok(pruned)
}

async fn prune_terminal_run(
    pool: &PgPool,
    authority: &Authority,
    run: &TerminalRun,
    busy_orgs: &mut Vec<Uuid>,
    busy_workspaces: &mut Vec<Uuid>,
) -> Result<u64, JobError> {
    let mut tx = pool.begin_with(ISOLATION).await?;
    let scope = WorkspaceScope {
        organization_id: run.organization_id,
        workspace_id: run.workspace_id,
    };
    // Policy writers take the Organization's exclusive lock; recheck under that fence.
    let organization = sqlx::query_scalar::<_, i32>(
        "SELECT 1 FROM organizations WHERE id=$1 FOR SHARE SKIP LOCKED",
    )
    .bind(scope.organization_id)
    .fetch_optional(&mut *tx)
    .await?;
    if organization.is_none() {
        busy_orgs.push(scope.organization_id);
        tx.rollback().await?;
        return Ok(0);
    }
    let workspace = sqlx::query_scalar::<_, i32>(
        "SELECT 1 FROM workspaces WHERE (organization_id,id)=($1,$2) FOR UPDATE SKIP LOCKED",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_optional(&mut *tx)
    .await?;
    if workspace.is_none() {
        busy_workspaces.push(scope.workspace_id);
        tx.rollback().await?;
        return Ok(0);
    }
    let days = authority
        .automation_limits(&mut tx, scope)
        .await
        .map_err(KanbanError::from)?
        .automation_run_retention_days;
    let (table, kind, child) = RUN_TABLES
        .into_iter()
        .find(|(_, kind, _)| *kind == run.kind)
        .expect("terminal run came from the union");
    let unpinned = unpinned_run(kind, child);
    let locked = sqlx::query_scalar::<_, Uuid>(AssertSqlSafe(format!(
        "SELECT r.id FROM {table} r
        WHERE (r.organization_id,r.workspace_id,r.id)=($1,$2,$3)
          AND r.terminal_at < statement_timestamp() - $4 * interval '1 day' AND {unpinned}
        FOR UPDATE OF r SKIP LOCKED"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(run.id)
    .bind(i64::from(days))
    .fetch_optional(&mut *tx)
    .await?;
    if locked.is_none() {
        tx.rollback().await?;
        return Ok(0);
    }
    // Status publication updates terminal deliveries without taking the Workspace fence.
    // Skip a busy child before deleting so that it cannot stall this sweep or its Workspace.
    let child_ready: bool = sqlx::query_scalar(AssertSqlSafe(format!("SELECT
        NOT EXISTS (SELECT 1 FROM deliveries WHERE (organization_id,workspace_id,{child})=($1,$2,$3))
        OR EXISTS (SELECT 1 FROM deliveries WHERE (organization_id,workspace_id,{child})=($1,$2,$3)
            AND state IN ('succeeded','failed','superseded') FOR UPDATE SKIP LOCKED)")))
        .bind(scope.organization_id).bind(scope.workspace_id).bind(run.id).fetch_one(&mut *tx).await?;
    if !child_ready {
        tx.rollback().await?;
        return Ok(0);
    }
    sqlx::query(AssertSqlSafe(format!(
        "DELETE FROM deliveries WHERE (organization_id,workspace_id,{child})=($1,$2,$3)"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(run.id)
    .execute(&mut *tx)
    .await?;
    let count = sqlx::query(AssertSqlSafe(format!(
        "DELETE FROM {table} WHERE (organization_id,workspace_id,id)=($1,$2,$3)"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(run.id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    Ok(count)
}

pub(super) async fn prune_notification_deliveries(
    pool: &PgPool,
    batch_size: u32,
) -> sqlx::Result<u64> {
    let deleted = sqlx::query("WITH expired AS (
        SELECT id FROM notification_deliveries WHERE finished_at <= statement_timestamp() - interval '30 days'
        ORDER BY finished_at, id LIMIT $1 FOR UPDATE SKIP LOCKED
    ) DELETE FROM notification_deliveries d USING expired e WHERE d.id = e.id")
        .bind(i64::from(batch_size)).execute(pool).await?;
    Ok(deleted.rows_affected())
}
