use sqlx::PgConnection;
use uuid::Uuid;

use crate::{auth::AuthError, authority::WorkspaceScope};

/// Fixed UTC windows shared by a Viewer's message writes in one Workspace.
/// A zero limit in either window rejects every Viewer text write without counter SQL.
#[derive(Clone, Copy, Debug)]
pub struct ViewerPostingRateLimit {
    pub per_minute: u32,
    pub per_hour: u32,
}

impl ViewerPostingRateLimit {
    pub(super) async fn record(
        self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        account: Uuid,
    ) -> Result<(), AuthError> {
        if self.per_minute == 0 || self.per_hour == 0 {
            return Err(AuthError::RateLimited);
        }
        let row = sqlx::query_scalar::<_, i64>(
            "WITH now AS MATERIALIZED (SELECT clock_timestamp() AS t)
             INSERT INTO viewer_posting_rate_limits AS rate
                (organization_id, workspace_id, account_id, minute_start, minute_count, hour_start, hour_count, updated_at)
             SELECT $1, $2, $3, date_trunc('minute', t, 'UTC'), 1, date_trunc('hour', t, 'UTC'), 1, t FROM now
             ON CONFLICT (organization_id, workspace_id, account_id) DO UPDATE SET
                minute_count = CASE WHEN rate.minute_start < excluded.minute_start THEN 1 ELSE rate.minute_count + 1 END,
                hour_count = CASE WHEN rate.hour_start < excluded.hour_start THEN 1 ELSE rate.hour_count + 1 END,
                minute_start = GREATEST(rate.minute_start, excluded.minute_start),
                hour_start = GREATEST(rate.hour_start, excluded.hour_start),
                updated_at = GREATEST(rate.updated_at, excluded.updated_at)
             WHERE (rate.minute_start < excluded.minute_start OR rate.minute_count < $4)
               AND (rate.hour_start < excluded.hour_start OR rate.hour_count < $5)
             RETURNING 1::bigint",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(account)
        .bind(i64::from(self.per_minute))
        .bind(i64::from(self.per_hour))
        .fetch_optional(db)
        .await?;
        if row.is_none() {
            return Err(AuthError::RateLimited);
        }
        Ok(())
    }
}
