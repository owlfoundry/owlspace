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
        let locked = sqlx::query_scalar::<_, Uuid>("SELECT w.id FROM workspaces w
            WHERE (w.organization_id,w.id)=($1,$2) AND w.status='active' FOR UPDATE OF w SKIP LOCKED")
            .bind(scope.organization_id).bind(scope.workspace_id).fetch_optional(&mut *tx).await?;
        if locked.is_none() {
            busy.push(scope.workspace_id);
            tx.rollback().await?;
            continue;
        }
        let changed =
            auto_archive_card(&mut tx, scope, candidate.id, authority.authorizer()).await?;
        tx.commit().await?;
        archived += u64::from(changed);
    }
    Ok(archived)
}

// Recover Workspaces created by older Core processes after the Channels migration.
pub(super) async fn backfill_general(pool: &PgPool) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query(
        "INSERT INTO channels (organization_id, workspace_id, id, kind, name, is_default, posting_policy)
         SELECT organization_id, id, gen_random_uuid(), 'public', 'general', true, 'all_members'
         FROM workspaces WHERE status <> 'deleted'
         ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await?
    .rows_affected())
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
    let cutoff = OffsetDateTime::now_utc();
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
    batch_size: u32,
) -> Result<u64, sqlx::Error> {
    let limit = i64::from(batch_size);
    let mut processed = prune_sessions(pool, jobs, limit, false).await?;
    processed += prune_sessions(pool, jobs, limit, true).await?;
    for statement in [
        "WITH expired AS (
            SELECT organization_id, id FROM enrollments WHERE expires_at <= (SELECT clock_timestamp())
            ORDER BY expires_at ASC LIMIT $1 FOR UPDATE SKIP LOCKED
        ) DELETE FROM enrollments e USING expired
          WHERE (e.organization_id, e.id) = (expired.organization_id, expired.id)",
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
    processed += events::prune(pool, batch_size).await?;
    processed += inbox::prune(pool, batch_size).await?;
    Ok(processed)
}
