use std::collections::HashSet;

use sqlx::{AssertSqlSafe, PgPool};
use time::OffsetDateTime;
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

use crate::{
    auth::ISOLATION,
    authority::{
        Authority, AuthorityError, WorkspaceScope, lock_busy, try_lock_accounts,
        try_lock_maintenance_org, try_lock_workspace,
    },
    files::SpaceFiles,
    kanban::{
        ARCHIVE_THRESHOLD, ARCHIVE_WORKSPACE_JOIN, CARD_JOINS, KanbanError, auto_archive_card,
        auto_archive_predicate,
    },
    presence,
};

use super::{
    JobError, JobRunner, maintenance_unit_deadline,
    pass::{ArchiveCursor, AuditCursor, AutomationCursor, Batch, BatchFailure, Checkpoint},
};

#[derive(Clone, Copy, sqlx::FromRow)]
struct ArchiveCandidate {
    expires_at: Option<OffsetDateTime>,
    completed_at: OffsetDateTime,
    organization_id: Uuid,
    workspace_id: Uuid,
    id: Uuid,
}

pub(super) async fn archive_terminal(
    checkpoint: Checkpoint<'_>,
    authority: &Authority,
    cutoff: OffsetDateTime,
    batch_size: u32,
    cursor: &mut ArchiveCursor,
    deadline: Instant,
) -> Result<Batch, JobError> {
    let pool = checkpoint.pool;
    let predicate = auto_archive_predicate("$1");
    let scan_limit = i64::from((4 * batch_size).max(64));
    let query = format!(
        "WITH page AS MATERIALIZED (
        SELECT c.completed_at,c.organization_id,c.workspace_id,c.id FROM cards c
        WHERE c.archived_at IS NULL AND c.completed_at <= $1
          AND (c.completed_at,c.organization_id,c.workspace_id,c.id)>
              (COALESCE($3::timestamptz,'-infinity'),$4::uuid,$5::uuid,$6::uuid)
        ORDER BY c.completed_at,c.organization_id,c.workspace_id,c.id LIMIT $2
    ) SELECT p.*, eligible.expires_at FROM page p LEFT JOIN LATERAL (
        SELECT c.completed_at + {ARCHIVE_THRESHOLD} * interval '24 hours' AS expires_at
        FROM cards c {CARD_JOINS} {ARCHIVE_WORKSPACE_JOIN}
        WHERE (c.organization_id,c.workspace_id,c.id)=(p.organization_id,p.workspace_id,p.id)
          AND {predicate}
    ) eligible ON true ORDER BY p.completed_at,p.organization_id,p.workspace_id,p.id"
    );
    let candidates: Vec<ArchiveCandidate> = sqlx::query_as(AssertSqlSafe(query))
        .bind(cutoff)
        .bind(scan_limit)
        .bind(cursor.completed_at)
        .bind(cursor.organization_id)
        .bind(cursor.workspace_id)
        .bind(cursor.card_id)
        .fetch_all(pool)
        .await?;
    let oldest_expiry = candidates.iter().filter_map(|row| row.expires_at).min();
    let mut batch = Batch {
        oldest_expiry,
        ..Batch::default()
    };
    let mut deferred = ArchiveDeferred::default();
    let count = candidates.len();
    for candidate in candidates {
        let Some(unit_deadline) = maintenance_unit_deadline(deadline) else {
            batch.more_possible = true;
            break;
        };
        if batch.processed >= u64::from(batch_size) {
            batch.more_possible = true;
            break;
        }
        let (processed, blocked) = match timeout_at(
            unit_deadline,
            archive_one(pool, authority, cutoff, candidate, &mut deferred),
        )
        .await
        {
            Ok(Ok(result)) => result,
            Ok(Err(error)) => {
                batch.record_error(error);
                (false, true)
            }
            Err(_) => {
                batch.record_timeout();
                tracing::warn!(card_id = %candidate.id, "card archive maintenance timed out");
                (false, true)
            }
        };
        let next = ArchiveCursor {
            completed_at: Some(candidate.completed_at),
            organization_id: Some(candidate.organization_id),
            workspace_id: Some(candidate.workspace_id),
            card_id: Some(candidate.id),
            revisit: cursor.revisit || blocked,
        };
        checkpoint.archive(next).await?;
        *cursor = next;
        batch.advanced = true;
        batch.processed += u64::from(processed);
    }
    batch.more_possible |= count == usize::try_from(scan_limit).expect("bounded scan limit");
    batch.blocked = cursor.revisit;
    if !batch.more_possible && cursor.completed_at.is_some() {
        checkpoint.archive(ArchiveCursor::default()).await?;
        *cursor = ArchiveCursor::default();
        batch.advanced = false;
    }
    Ok(batch)
}

#[derive(Default)]
struct ArchiveDeferred {
    busy_orgs: HashSet<Uuid>,
    busy_workspaces: HashSet<Uuid>,
    suspended: HashSet<Uuid>,
}

async fn archive_one(
    pool: &PgPool,
    authority: &Authority,
    cutoff: OffsetDateTime,
    candidate: ArchiveCandidate,
    deferred: &mut ArchiveDeferred,
) -> Result<(bool, bool), JobError> {
    let scope = WorkspaceScope {
        organization_id: candidate.organization_id,
        workspace_id: candidate.workspace_id,
    };
    if candidate.expires_at.is_none() || deferred.suspended.contains(&scope.organization_id) {
        return Ok((false, false));
    }
    if deferred.busy_orgs.contains(&scope.organization_id)
        || deferred.busy_workspaces.contains(&scope.workspace_id)
    {
        return Ok((false, true));
    }
    let mut tx = pool.begin_with(ISOLATION).await?;
    if !try_lock_maintenance_org(&mut tx, scope.organization_id).await? {
        deferred.busy_orgs.insert(scope.organization_id);
        return Ok((false, true));
    }
    match authority
        .check_write_access(&mut tx, scope.organization_id)
        .await
    {
        Ok(()) => (),
        Err(AuthorityError::OrganizationSuspended) => {
            deferred.suspended.insert(scope.organization_id);
            return Ok((false, false));
        }
        Err(error) => return Err(KanbanError::from(error).into()),
    }
    if !try_lock_workspace(&mut tx, scope)
        .await
        .map_err(KanbanError::from)?
    {
        deferred.busy_workspaces.insert(scope.workspace_id);
        return Ok((false, true));
    }
    sqlx::query("SET LOCAL lock_timeout = '40ms'")
        .execute(&mut *tx)
        .await?;
    let replay_ttl = authority
        .workspace_replay_ttl(&mut tx, scope)
        .await
        .map_err(KanbanError::from)?;
    let replay = match auto_archive_card(
        &mut tx,
        scope,
        candidate.id,
        authority.authorizer(),
        replay_ttl,
        cutoff,
    )
    .await
    {
        Ok(replay) => replay,
        Err(KanbanError::Database(error)) if lock_busy(&error) => return Ok((false, true)),
        Err(error) => return Err(error.into()),
    };
    tx.commit().await?;
    if let Some(replay) = replay {
        replay.committed(scope);
        return Ok((true, false));
    }
    Ok((false, false))
}

pub(super) async fn files(
    files: &SpaceFiles,
    cutoff: OffsetDateTime,
    batch: u32,
    deadline: Instant,
    lease_token: Uuid,
) -> Result<Batch, JobError> {
    let result = files
        .maintain_files(cutoff, batch, deadline, lease_token)
        .await?;
    let processed = result.processed;
    if processed > 0 {
        tracing::info!(
            maintenance_workspaces_reconciled_total = processed,
            "file accounting maintenance batch committed"
        );
    }
    Ok(Batch {
        processed,
        more_possible: result.more_possible,
        blocked: result.blocked,
        advanced: result.advanced,
        budget_yield: result.budget_yield,
        failure: (result.failed != 0).then_some(BatchFailure::Error(JobError::FileMaintenance {
            processed,
            failed: result.failed,
            next_wake_at: None,
        })),
        ..Batch::default()
    })
}

pub(super) async fn prune_sessions(
    pool: &PgPool,
    jobs: &JobRunner,
    cutoff: OffsetDateTime,
    batch: u32,
    refresh: bool,
) -> sqlx::Result<Batch> {
    let column = if refresh {
        "refresh_deadline"
    } else {
        "expires_at"
    };
    let rows: Vec<(Uuid, Uuid)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT id,account_id FROM bff_sessions WHERE {column}<=$1 ORDER BY {column},id LIMIT $2"
    )))
    .bind(cutoff)
    .bind(i64::from(batch))
    .fetch_all(pool)
    .await?;
    let count = rows.len();
    let mut changed = presence::Changes::default();
    let mut processed = 0;
    for (session, account) in rows {
        match drop_session(pool, cutoff, column, session, account).await {
            Ok(Some(change)) => {
                processed += 1;
                changed.extend(change);
            }
            Ok(None) => (),
            Err(error) if lock_busy(&error) => (),
            Err(error) => return Err(error),
        }
    }
    // Publish out of the bounded slice; the authoritative presence edits have committed.
    if processed != 0 {
        let jobs = jobs.clone();
        tokio::spawn(async move { changed.publish(&jobs).await });
    }
    Ok(Batch::counted(processed, count as u64, batch))
}

async fn drop_session(
    pool: &PgPool,
    cutoff: OffsetDateTime,
    column: &str,
    session: Uuid,
    account: Uuid,
) -> sqlx::Result<Option<presence::Changes>> {
    let mut tx = pool.begin().await?;
    if !try_lock_accounts(&mut tx, &[account]).await? {
        tx.rollback().await?;
        return Ok(None);
    }
    sqlx::query("SET LOCAL lock_timeout = '100ms'")
        .execute(&mut *tx)
        .await?;
    let keys = presence::account_keys(&mut tx, account, Some(session), None, None, false).await?;
    presence::lock_workspaces(&mut tx, &keys).await?;
    let selected: Option<Uuid> = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT id FROM bff_sessions WHERE (id,account_id)=($1,$2) AND {column}<=$3 FOR UPDATE NOWAIT"
    ))).bind(session).bind(account).bind(cutoff).fetch_optional(&mut *tx).await?;
    if selected.is_none() {
        return Ok(None);
    }
    let transition =
        crate::carriers::kick_browser(&mut tx, account, Some(session), None, None).await?;
    crate::notifications::push::remove_session(&mut tx, account, Some(session)).await?;
    sqlx::query("DELETE FROM bff_sessions WHERE (id,account_id)=($1,$2)")
        .bind(session)
        .bind(account)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(transition))
}

pub(super) async fn prune_pat_codes(
    pool: &PgPool,
    cutoff: OffsetDateTime,
    batch: u32,
) -> sqlx::Result<Batch> {
    let mut tx = pool.begin().await?;
    let candidates: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT organization_id,id FROM pat_exchange_codes WHERE expires_at<=$1 OR consumed_at<=$1
         ORDER BY expires_at,id LIMIT $2",
    )
    .bind(cutoff)
    .bind(i64::from(batch))
    .fetch_all(&mut *tx)
    .await?;
    let count = candidates.len();
    let (organizations, ids): (Vec<_>, Vec<_>) = candidates.into_iter().unzip();
    let locked: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT c.organization_id,c.id FROM unnest($1::uuid[],$2::uuid[]) AS k(org,id)
         JOIN pat_exchange_codes c ON (c.organization_id,c.id)=(k.org,k.id)
         WHERE c.expires_at<=$3 OR c.consumed_at<=$3 ORDER BY c.organization_id,c.id FOR UPDATE OF c SKIP LOCKED",
    ).bind(organizations).bind(ids).bind(cutoff).fetch_all(&mut *tx).await?;
    let (organizations, ids): (Vec<_>, Vec<_>) = locked.into_iter().unzip();
    if !ids.is_empty() {
        // The PAT's non-secret setup id is independent of its one-use code.
        sqlx::query("DELETE FROM pat_exchange_code_workspaces w USING unnest($1::uuid[],$2::uuid[]) k(org,id)
            WHERE (w.organization_id,w.code_id)=(k.org,k.id)")
            .bind(&organizations).bind(&ids).execute(&mut *tx).await?;
        sqlx::query(
            "DELETE FROM pat_exchange_codes c USING unnest($1::uuid[],$2::uuid[]) k(org,id)
            WHERE (c.organization_id,c.id)=(k.org,k.id)",
        )
        .bind(&organizations)
        .bind(&ids)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Batch::counted(ids.len() as u64, count as u64, batch))
}

pub(super) async fn prune_oauth(
    pool: &PgPool,
    cutoff: OffsetDateTime,
    batch: u32,
) -> sqlx::Result<Batch> {
    let mut result = Batch::default();
    for (table, eligible) in [
        // Keep consumed codes through their original lifetime so prompt replay still revokes
        // the grant. An already-terminal family no longer needs that evidence.
        (
            "oauth_auth_codes",
            "c.expires_at <= $2 OR (c.consumed_at <= $2 AND g.revoked_at <= $2)",
        ),
        (
            "oauth_tokens",
            "(c.kind='access' AND (c.expires_at <= $2 OR c.revoked_at <= $2))
                       OR (c.kind='refresh' AND (g.expires_at <= $2 OR g.revoked_at <= $2))",
        ),
    ] {
        let (candidates, processed): (i64, i64) = sqlx::query_as(AssertSqlSafe(format!(
            "WITH candidates AS MATERIALIZED (
                SELECT c.organization_id,c.grant_id,c.id FROM {table} c JOIN oauth_grants g
                  ON (g.organization_id,g.id)=(c.organization_id,c.grant_id)
                WHERE {eligible} ORDER BY c.expires_at,c.id LIMIT $1
             ), keys AS (
                SELECT DISTINCT organization_id,grant_id FROM candidates
             ), grants AS MATERIALIZED (
                SELECT g.organization_id,g.id,g.expires_at,g.revoked_at FROM keys k JOIN oauth_grants g
                  ON (g.organization_id,g.id)=(k.organization_id,k.grant_id)
                ORDER BY g.organization_id,g.id FOR UPDATE OF g SKIP LOCKED
             ), locked AS (
                SELECT c.organization_id,c.id FROM candidates k JOIN {table} c
                  ON (c.organization_id,c.id)=(k.organization_id,k.id)
                JOIN grants g ON (g.organization_id,g.id)=(c.organization_id,c.grant_id)
                WHERE {eligible} ORDER BY c.organization_id,c.id FOR UPDATE OF c SKIP LOCKED
             ), removed AS (
                DELETE FROM {table} c USING locked l WHERE (c.organization_id,c.id)=(l.organization_id,l.id) RETURNING 1
             ) SELECT (SELECT count(*) FROM candidates),count(*) FROM removed",
        ))).bind(i64::from(batch)).bind(cutoff).fetch_one(pool).await?;
        result.processed += processed.cast_unsigned();
        result.more_possible |= candidates == i64::from(batch);
        result.blocked |= candidates > processed;
    }
    let mut tx = pool.begin().await?;
    let clients: Vec<String> = sqlx::query_scalar(
        "SELECT c.client_id FROM oauth_clients c
        WHERE c.registration_method='dcr' AND c.created_at <= $2 - interval '30 days'
          AND NOT EXISTS (SELECT 1 FROM oauth_grants g WHERE g.client_id=c.client_id)
        ORDER BY c.created_at,c.client_id LIMIT $1",
    )
    .bind(i64::from(batch))
    .bind(cutoff)
    .fetch_all(&mut *tx)
    .await?;
    if !clients.is_empty() {
        let locked: Vec<String> = sqlx::query_scalar(
            "SELECT client_id FROM oauth_clients
            WHERE client_id=ANY($1) ORDER BY client_id FOR UPDATE SKIP LOCKED",
        )
        .bind(&clients)
        .fetch_all(&mut *tx)
        .await?;
        // Use a fresh snapshot to exclude consents finalized before acquiring the client lock.
        result.processed += sqlx::query(
            "DELETE FROM oauth_clients c WHERE c.client_id=ANY($1)
            AND NOT EXISTS (SELECT 1 FROM oauth_grants g WHERE g.client_id=c.client_id)",
        )
        .bind(&locked)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        result.more_possible |= clients.len() == batch as usize;
        result.blocked |= clients.len() != locked.len();
    }
    tx.commit().await?;
    Ok(result)
}

const RUN_TABLES: [(&str, &str, &str); 2] = [
    ("schedule_runs", "schedule_run", "schedule_run_id"),
    ("trigger_runs", "trigger_run", "trigger_run_id"),
];

fn unpinned_run(anchor_kind: &str, child_key: &str) -> String {
    format!("NOT EXISTS (SELECT 1 FROM notifications n
        WHERE (n.organization_id,n.workspace_id)=(r.organization_id,r.workspace_id) AND n.archived_at IS NULL
          AND ((n.anchor_kind='{anchor_kind}' AND n.anchor_id=r.id)
            OR (n.source_id IS NOT NULL AND n.source_id=r.id AND n.source_kind IN ('{anchor_kind}','schedule_circuit_pause'))))
      AND NOT EXISTS (SELECT 1 FROM workspace_events e
        WHERE (e.organization_id,e.workspace_id)=(r.organization_id,r.workspace_id)
          AND e.resource_kind IN ('schedule_run','trigger_run') AND e.resource_kind='{anchor_kind}' AND e.resource_id=r.id)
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
    kind: i16,
    unpinned: bool,
}

impl TerminalRun {
    fn scope(&self) -> WorkspaceScope {
        WorkspaceScope {
            organization_id: self.organization_id,
            workspace_id: self.workspace_id,
        }
    }
}

pub(super) async fn prune_automation(
    pool: &PgPool,
    authority: &Authority,
    cutoff: OffsetDateTime,
    batch_size: u32,
    mut cursor: AutomationCursor,
    deadline: Instant,
) -> Result<Batch, JobError> {
    let rows = terminal_run_page(pool, cutoff, cursor, batch_size.max(32)).await?;
    let mut result = Batch {
        more_possible: rows.len() == batch_size.max(32) as usize,
        ..Batch::default()
    };
    let mut policies = std::collections::HashMap::new();
    let mut busy_orgs = Vec::new();
    let mut busy_workspaces = Vec::new();
    for row in rows {
        if result.processed >= u64::from(batch_size) {
            result.more_possible = true;
            break;
        }
        let Some(attempt_deadline) = maintenance_unit_deadline(deadline) else {
            result.more_possible = true;
            break;
        };
        cursor.after = Some((
            row.terminal_at,
            row.organization_id,
            row.workspace_id,
            row.id,
            row.kind,
        ));
        result.advanced = true;
        if !row.unpinned {
            continue;
        }
        let scope = row.scope();
        let key = (scope.organization_id, scope.workspace_id);
        if busy_orgs.contains(&scope.organization_id) || busy_workspaces.contains(&key) {
            result.blocked = true;
            continue;
        }
        // Use the remaining batch budget, leaving the caller time to save progress.
        // Row lock contention is handled separately by NOWAIT and lock_timeout.
        let attempt = timeout_at(attempt_deadline, async {
            // Read each policy at most once in the bounded page. Recheck under the
            // Organization and Workspace fences before an eligible deletion.
            let threshold = match policies.entry(key) {
                std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let mut conn = pool.acquire().await?;
                    let days = authority
                        .automation_limits(&mut conn, scope)
                        .await
                        .map_err(KanbanError::from)?
                        .automation_run_retention_days;
                    let threshold: OffsetDateTime =
                        sqlx::query_scalar("SELECT $1::timestamptz - $2 * interval '1 day'")
                            .bind(cutoff)
                            .bind(i64::from(days))
                            .fetch_one(&mut *conn)
                            .await?;
                    *e.insert(threshold)
                }
            };
            if row.terminal_at > threshold {
                return Ok(TerminalPrune::Ineligible);
            }
            prune_terminal_run(
                pool,
                authority,
                &row,
                cutoff,
                &mut busy_orgs,
                &mut busy_workspaces,
            )
            .await
        })
        .await;
        match attempt {
            Ok(Ok(TerminalPrune::Pruned(expiry))) => {
                result.processed += 1;
                result.oldest_expiry =
                    Some(result.oldest_expiry.map_or(expiry, |old| old.min(expiry)));
            }
            Ok(Ok(TerminalPrune::Ineligible)) => (),
            Ok(Ok(TerminalPrune::Busy)) => result.blocked = true,
            Err(_) => {
                result.blocked = true;
                result.record_timeout();
            }
            Ok(Err(JobError::Database(error))) if lock_busy(&error) => result.blocked = true,
            Ok(Err(error)) => {
                result.blocked = true;
                result.record_error(error);
            }
        }
    }
    cursor.revisit |= result.blocked;
    if !result.more_possible {
        result.blocked = cursor.revisit;
        cursor = AutomationCursor::default();
        result.advanced = false;
    }
    result.automation = Some(cursor);
    Ok(result)
}

async fn terminal_run_page(
    pool: &PgPool,
    cutoff: OffsetDateTime,
    cursor: AutomationCursor,
    limit: u32,
) -> sqlx::Result<Vec<TerminalRun>> {
    let branches = RUN_TABLES.map(|(table, _, _)| {
        let kind = i16::from(table == RUN_TABLES[1].0);
        let after = match cursor.after {
            Some((_, _, _, _, last_kind)) if kind > last_kind => {
                "AND (terminal_at,organization_id,workspace_id,id) >= ($3,$4,$5,$6)"
            }
            Some(_) => "AND (terminal_at,organization_id,workspace_id,id) > ($3,$4,$5,$6)",
            None => "",
        };
        format!(
            "(SELECT terminal_at,organization_id,workspace_id,id,{kind}::smallint AS kind
            FROM {table} WHERE terminal_at <= $1 {after}
            ORDER BY terminal_at,organization_id,workspace_id,id LIMIT $2)"
        )
    });
    let schedule_unpinned = unpinned_run(RUN_TABLES[0].1, RUN_TABLES[0].2);
    let trigger_unpinned = unpinned_run(RUN_TABLES[1].1, RUN_TABLES[1].2);
    let query = format!("WITH page AS MATERIALIZED (
        {} UNION ALL {} ORDER BY terminal_at,organization_id,workspace_id,id,kind LIMIT $2
    ) SELECT r.*, CASE kind WHEN 0 THEN ({schedule_unpinned}) ELSE ({trigger_unpinned}) END AS unpinned
      FROM page r ORDER BY terminal_at,organization_id,workspace_id,id,kind", branches[0],branches[1]);
    let mut query = sqlx::query_as(AssertSqlSafe(query))
        .bind(cutoff)
        .bind(i64::from(limit));
    if let Some((at, org, workspace, id, _)) = cursor.after {
        query = query.bind(at).bind(org).bind(workspace).bind(id);
    }
    query.fetch_all(pool).await
}

enum TerminalPrune {
    Ineligible,
    Busy,
    Pruned(OffsetDateTime),
}

async fn prune_terminal_run(
    pool: &PgPool,
    authority: &Authority,
    run: &TerminalRun,
    cutoff: OffsetDateTime,
    busy_orgs: &mut Vec<Uuid>,
    busy_workspaces: &mut Vec<(Uuid, Uuid)>,
) -> Result<TerminalPrune, JobError> {
    let mut tx = pool.begin_with(ISOLATION).await?;
    let scope = run.scope();
    // Policy writers take the Organization's exclusive lock; recheck under that fence.
    if !try_lock_maintenance_org(&mut tx, scope.organization_id).await? {
        busy_orgs.push(scope.organization_id);
        tx.rollback().await?;
        return Ok(TerminalPrune::Busy);
    }
    if !try_lock_workspace(&mut tx, scope)
        .await
        .map_err(KanbanError::from)?
    {
        busy_workspaces.push((scope.organization_id, scope.workspace_id));
        tx.rollback().await?;
        return Ok(TerminalPrune::Busy);
    }
    let days = authority
        .automation_limits(&mut tx, scope)
        .await
        .map_err(KanbanError::from)?
        .automation_run_retention_days;
    sqlx::query("SET LOCAL lock_timeout = '50ms'")
        .execute(&mut *tx)
        .await?;
    let (table, kind, child) = RUN_TABLES[usize::from(run.kind.cast_unsigned())];
    let unpinned = unpinned_run(kind, child);
    let locked = sqlx::query_scalar::<_, OffsetDateTime>(AssertSqlSafe(format!(
        "SELECT r.terminal_at + $4 * interval '1 day' FROM {table} r
        WHERE (r.organization_id,r.workspace_id,r.id)=($1,$2,$3)
          AND r.terminal_at <= $5 - $4 * interval '1 day' AND {unpinned}
        FOR UPDATE OF r NOWAIT"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(run.id)
    .bind(i64::from(days))
    .bind(cutoff)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(expiry) = locked else {
        tx.rollback().await?;
        return Ok(TerminalPrune::Ineligible);
    };
    // Status publication updates terminal deliveries without taking the Workspace fence.
    // Skip a busy child before deleting so that it cannot stall this sweep or its Workspace.
    let child_ready: bool = sqlx::query_scalar(AssertSqlSafe(format!(
        "WITH locked AS (
        SELECT id FROM deliveries WHERE (organization_id,workspace_id,{child})=($1,$2,$3)
            AND state IN ('succeeded','failed','superseded') ORDER BY id FOR UPDATE SKIP LOCKED
        ) SELECT (SELECT count(*) FROM locked) = (SELECT count(*) FROM deliveries
                   WHERE (organization_id,workspace_id,{child})=($1,$2,$3))"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(run.id)
    .fetch_one(&mut *tx)
    .await?;
    if !child_ready {
        tx.rollback().await?;
        return Ok(TerminalPrune::Busy);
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
    Ok(if count == 0 {
        TerminalPrune::Ineligible
    } else {
        TerminalPrune::Pruned(expiry)
    })
}

pub(super) async fn prune_cloud_bindings(
    pool: &PgPool,
    cutoff: OffsetDateTime,
    limit: u32,
) -> sqlx::Result<Batch> {
    let mut tx = pool.begin().await?;
    let candidates: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "SELECT b.organization_id,b.workspace_id,b.id FROM cloud_context_bindings b
         WHERE b.isolated_at <= $1 - interval '30 days' AND NOT EXISTS (
            SELECT 1 FROM cloud_delivery_runs r
             WHERE (r.organization_id,r.workspace_id,r.context_binding_id)=(b.organization_id,b.workspace_id,b.id))
         ORDER BY b.isolated_at,b.id LIMIT $2",
    )
    .bind(cutoff)
    .bind(i64::from(limit))
    .fetch_all(&mut *tx)
    .await?;
    let count = candidates.len();
    let (mut orgs, mut workspaces, mut ids) = (Vec::new(), Vec::new(), Vec::new());
    for (org, workspace, id) in candidates {
        orgs.push(org);
        workspaces.push(workspace);
        ids.push(id);
    }
    let (orgs, workspaces, ids) = sqlx::query_as::<_, (Vec<Uuid>, Vec<Uuid>, Vec<Uuid>)>(
        "SELECT COALESCE(array_agg(organization_id),'{}'),COALESCE(array_agg(workspace_id),'{}'),COALESCE(array_agg(id),'{}')
          FROM (SELECT b.organization_id,b.workspace_id,b.id FROM cloud_context_bindings b
            JOIN unnest($1::uuid[],$2::uuid[],$3::uuid[]) AS k(org,workspace,id)
             ON (b.organization_id,b.workspace_id,b.id)=(k.org,k.workspace,k.id)
            ORDER BY b.organization_id,b.workspace_id,b.id FOR UPDATE OF b SKIP LOCKED) locked",
    )
    .bind(orgs).bind(workspaces).bind(ids).fetch_one(&mut *tx).await?;
    // The binding lock excludes new FK references; recheck using the next statement's snapshot.
    let processed = sqlx::query("DELETE FROM cloud_context_bindings b USING unnest($1::uuid[],$2::uuid[],$3::uuid[]) k(org,workspace,id)
        WHERE (b.organization_id,b.workspace_id,b.id)=(k.org,k.workspace,k.id) AND NOT EXISTS (
            SELECT 1 FROM cloud_delivery_runs r
             WHERE (r.organization_id,r.workspace_id,r.context_binding_id)=(b.organization_id,b.workspace_id,b.id))")
        .bind(orgs).bind(workspaces).bind(ids).execute(&mut *tx).await?.rows_affected();
    tx.commit().await?;
    Ok(Batch::counted(processed, count as u64, limit))
}

const DELIVERY_ELIGIBLE: &str = "e.purpose IN ('work','attention')
    AND e.state IN ('succeeded','failed','superseded') AND e.updated_at <= $1 - interval '30 days'
    AND EXISTS (SELECT 1 FROM deliveries d
        WHERE (d.organization_id,d.workspace_id,COALESCE(d.card_id,d.channel_id),d.target_agent_id)
            =(e.organization_id,e.workspace_id,COALESCE(e.card_id,e.channel_id),e.target_agent_id)
        AND d.purpose IN ('work','attention') AND d.state IN ('succeeded','failed','superseded')
        AND (d.reserved_at,d.id)>(e.reserved_at,e.id))
    AND (e.purpose <> 'work' OR EXISTS (SELECT 1 FROM deliveries d
        WHERE (d.organization_id,d.workspace_id,d.card_id,d.target_agent_id)
            =(e.organization_id,e.workspace_id,e.card_id,e.target_agent_id)
        AND d.purpose='work' AND d.state IN ('succeeded','failed','superseded')
        AND (d.reserved_at,d.id)>(e.reserved_at,e.id)))
    AND (e.input_kind <> 'explicit_mention' OR EXISTS (SELECT 1 FROM deliveries d
        WHERE (d.organization_id,d.workspace_id,d.source_kind,d.source_id,d.target_agent_id)
            =(e.organization_id,e.workspace_id,e.source_kind,e.source_id,e.target_agent_id)
        AND d.purpose='attention' AND d.input_kind='explicit_mention'
        AND d.state IN ('succeeded','failed','superseded') AND (d.reserved_at,d.id)>(e.reserved_at,e.id)))
    AND NOT EXISTS (SELECT 1 FROM deliveries d WHERE (d.organization_id,d.workspace_id)=(e.organization_id,e.workspace_id)
        AND (d.retry_of_delivery_id=e.id OR d.parked_blocker_delivery_id=e.id)
        AND d.state NOT IN ('succeeded','failed','superseded'))
    AND NOT EXISTS (SELECT 1 FROM cloud_delivery_runs r
        WHERE (r.organization_id,r.workspace_id,r.delivery_id)=(e.organization_id,e.workspace_id,e.id)
        AND r.state NOT IN ('succeeded','failed','superseded','stopped'))";

pub(super) async fn prune_deliveries(
    pool: &PgPool,
    cutoff: OffsetDateTime,
    limit: u32,
) -> Result<Batch, JobError> {
    let candidates: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT e.organization_id,e.workspace_id,e.id FROM deliveries e WHERE {DELIVERY_ELIGIBLE}
         ORDER BY e.updated_at,e.id LIMIT $2"
    )))
    .bind(cutoff)
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await?;
    let count = candidates.len();
    let mut processed = 0;
    let mut scopes = std::collections::BTreeMap::<_, Vec<_>>::new();
    for (org, workspace, id) in candidates {
        scopes.entry((org, workspace)).or_default().push(id);
    }
    for ((organization_id, workspace_id), ids) in scopes {
        let mut tx = pool.begin().await?;
        let scope = WorkspaceScope {
            organization_id,
            workspace_id,
        };
        if !try_lock_workspace(&mut tx, scope)
            .await
            .map_err(KanbanError::from)?
        {
            continue;
        }
        sqlx::query("SET LOCAL lock_timeout = '35ms'")
            .execute(&mut *tx)
            .await?;
        let removed = sqlx::query(AssertSqlSafe(format!(
            "WITH locked AS (SELECT e.id FROM deliveries e
                WHERE (e.organization_id,e.workspace_id)=($2,$3) AND e.id=ANY($4) AND {DELIVERY_ELIGIBLE}
                FOR UPDATE OF e SKIP LOCKED)
             DELETE FROM deliveries e USING locked l WHERE (e.organization_id,e.workspace_id,e.id)=($2,$3,l.id)")))
            .bind(cutoff).bind(organization_id).bind(workspace_id).bind(ids).execute(&mut *tx).await;
        match removed {
            Ok(removed) => {
                tx.commit().await?;
                processed += removed.rows_affected();
            }
            Err(error) if lock_busy(&error) => (),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(Batch::counted(processed, count as u64, limit))
}

pub(super) async fn prune_audit(
    checkpoint: Checkpoint<'_>,
    authority: &Authority,
    cutoff: OffsetDateTime,
    limit: u32,
    cursor: &mut AuditCursor,
    deadline: Instant,
) -> Result<Batch, JobError> {
    const ORGANIZATIONS: i64 = 16;
    let pool = checkpoint.pool;
    let organizations: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM organizations o WHERE ($1::uuid IS NULL OR id > $1) AND EXISTS (
            SELECT 1 FROM audit_events e WHERE e.organization_id=o.id AND e.occurred_at <= $2 - interval '1 day')
         ORDER BY id LIMIT $3",
    )
    .bind(cursor.after).bind(cutoff).bind(ORGANIZATIONS).fetch_all(pool).await?;
    let mut batch = Batch::default();
    let mut remaining = i64::from(limit.min(1000));
    for org in &organizations {
        let Some(unit_deadline) = maintenance_unit_deadline(deadline) else {
            batch.more_possible = true;
            break;
        };
        if remaining == 0 {
            batch.more_possible = true;
            break;
        }
        let (processed, busy) = match timeout_at(
            unit_deadline,
            prune_audit_org(pool, authority, cutoff, remaining, *org),
        )
        .await
        {
            Ok(Ok(result)) => result,
            Ok(Err(error)) => {
                batch.record_error(error);
                (0, true)
            }
            Err(_) => {
                batch.record_timeout();
                tracing::warn!(organization_id = %org, "audit maintenance timed out");
                (0, true)
            }
        };
        batch.processed += processed.cast_unsigned();
        remaining -= processed;
        if remaining == 0 && !busy {
            // The cap cut into this Organization; restart here on continuation.
            batch.more_possible = true;
            break;
        }
        let next = AuditCursor {
            after: Some(*org),
            revisit: cursor.revisit || busy,
        };
        checkpoint.audit(next).await?;
        *cursor = next;
        batch.advanced = true;
    }
    batch.more_possible |=
        organizations.len() == usize::try_from(ORGANIZATIONS).expect("fixed batch");
    batch.blocked = cursor.revisit;
    if !batch.more_possible && cursor.after.is_some() {
        checkpoint.audit(AuditCursor::default()).await?;
        *cursor = AuditCursor::default();
        batch.advanced = false;
    }
    Ok(batch)
}

async fn prune_audit_org(
    pool: &PgPool,
    authority: &Authority,
    cutoff: OffsetDateTime,
    remaining: i64,
    org: Uuid,
) -> Result<(i64, bool), JobError> {
    let mut tx = pool.begin().await?;
    if !try_lock_maintenance_org(&mut tx, org).await? {
        return Ok((0, true));
    }
    let Some(days) = authority
        .usage_limits(&mut tx, org)
        .await
        .map_err(KanbanError::from)?
        .audit_retention_days
    else {
        return Ok((0, false));
    };
    let (candidates, processed): (i64, i64) = sqlx::query_as(
        "WITH candidates AS MATERIALIZED (
            SELECT id FROM audit_events WHERE organization_id=$1 AND occurred_at <= $2 - $3 * interval '24 hours'
            ORDER BY occurred_at,id LIMIT $4
         ), locked AS (SELECT e.id FROM audit_events e JOIN candidates c USING (id) FOR UPDATE OF e SKIP LOCKED),
         removed AS (DELETE FROM audit_events e USING locked l WHERE e.id=l.id RETURNING 1)
         SELECT (SELECT count(*) FROM candidates),count(*) FROM removed",
    ).bind(org).bind(cutoff).bind(f64::from(days)).bind(remaining).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok((processed, processed < candidates))
}
