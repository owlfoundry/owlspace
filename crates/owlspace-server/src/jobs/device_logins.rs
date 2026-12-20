use sqlx::PgPool;
use time::OffsetDateTime;

use super::DueJobOutcome;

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
        "SELECT MIN(LEAST(deadline, browser_until, claim_until)) FROM runtime_device_logins
         WHERE status IN ('pending', 'running', 'publishing')",
    )
    .fetch_one(pool)
    .await?;
    Ok(DueJobOutcome {
        processed,
        next_wake_at,
    })
}
