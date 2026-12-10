use sqlx::PgPool;
use uuid::Uuid;

use crate::{events, files::SpaceFiles, inbox};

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

// Each batch commits independently. These rows are already ineligible at the authentication
// or replay boundary; pruning only releases storage and never takes authority locks.
pub(super) async fn prune(pool: &PgPool, batch_size: u32) -> Result<u64, sqlx::Error> {
    let limit = i64::from(batch_size);
    let mut processed = 0;
    for statement in [
        "WITH expired AS (
            SELECT id FROM bff_sessions WHERE expires_at <= (SELECT clock_timestamp())
            ORDER BY expires_at ASC LIMIT $1 FOR UPDATE SKIP LOCKED
        ) DELETE FROM bff_sessions s USING expired WHERE s.id = expired.id",
        "WITH expired AS (
            SELECT id FROM bff_sessions
            WHERE refresh_deadline IS NOT NULL AND refresh_deadline <= (SELECT clock_timestamp())
            ORDER BY refresh_deadline ASC LIMIT $1 FOR UPDATE SKIP LOCKED
        ), kicked AS (
            UPDATE ws_connections c SET kick_requested_at = statement_timestamp(), kick_retry_at = statement_timestamp()
            FROM expired WHERE c.bff_session_id = expired.id AND c.kick_requested_at IS NULL
        ) DELETE FROM bff_sessions s USING expired WHERE s.id = expired.id",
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
