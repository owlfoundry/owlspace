use sqlx::PgPool;
use time::OffsetDateTime;

use super::{DueJobOutcome, RETRY_DELAY};

pub(super) async fn expire(pool: &PgPool, batch: u32) -> Result<DueJobOutcome, sqlx::Error> {
    let processed = sqlx::query(
        "WITH due AS (
            SELECT organization_id, machine_id, id FROM runtime_device_logins
            WHERE status IN ('pending', 'running', 'publishing') AND LEAST(deadline, browser_until, claim_until) <= statement_timestamp()
            ORDER BY LEAST(deadline, browser_until, claim_until)
            LIMIT $1 FOR UPDATE SKIP LOCKED
         ) UPDATE runtime_device_logins l SET status = 'expired', user_code = NULL, verification_page = NULL FROM due
           WHERE (l.organization_id, l.machine_id, l.id) = (due.organization_id, due.machine_id, due.id)",
    )
    .bind(i64::from(batch)).execute(pool).await?.rows_affected();
    let next_wake_at: Option<OffsetDateTime> = sqlx::query_scalar(
        "WITH pending AS NOT MATERIALIZED (
            SELECT LEAST(deadline, browser_until, claim_until) AS due_at FROM runtime_device_logins
            WHERE status IN ('pending', 'running', 'publishing')
         ) SELECT CASE WHEN $1 AND EXISTS (SELECT 1 FROM pending WHERE due_at <= statement_timestamp())
            THEN LEAST(statement_timestamp() + $2 * interval '1 second',
                (SELECT min(due_at) FROM pending WHERE due_at > statement_timestamp()))
            ELSE (SELECT min(due_at) FROM pending) END",
    )
    .bind(processed < u64::from(batch))
    .bind(RETRY_DELAY.as_seconds_f64())
    .fetch_one(pool)
    .await?;
    Ok(DueJobOutcome {
        processed,
        next_wake_at,
    })
}
