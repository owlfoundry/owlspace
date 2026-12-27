use reqwest::StatusCode;
use ring::hmac;
use sqlx::{PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{MAX_ATTEMPTS, retry_seconds};
use crate::{
    auth::{AuthService, ISOLATION},
    authority::{WorkspaceScope, lock_busy, try_lock_workspace},
    jobs::JobError,
    notifications::webhooks::{self, EncryptionKey},
    outbound::{OutboundHttpClient, OutboundUrl},
};

#[derive(Clone)]
pub(crate) struct WebhookRunner {
    pub(crate) key: std::sync::Arc<EncryptionKey>,
    pub(crate) client: OutboundHttpClient,
    #[cfg(test)]
    pub(crate) test_clock: Option<std::sync::Arc<std::sync::atomic::AtomicI64>>,
}

pub(super) struct Candidate {
    pub(super) organization_id: Uuid,
    pub(super) workspace_id: Uuid,
    pub(super) id: Uuid,
    pub(super) webhook_id: Uuid,
}

#[derive(sqlx::FromRow)]
struct Registration {
    workspace_id: Option<Uuid>,
    target_workspace_ids: Option<Vec<Uuid>>,
    url: String,
    signing_secret_envelope: Vec<u8>,
    enabled: bool,
    event_types: Vec<String>,
}

#[derive(sqlx::FromRow)]
struct Delivery {
    state: String,
    attempt_count: i16,
    event_id: Uuid,
    live_event_id: Option<Uuid>,
    event_type: String,
    raw_body: Vec<u8>,
}

struct Attempt {
    token: Uuid,
    count: i16,
    event_id: Uuid,
    url: OutboundUrl,
    signing_key: hmac::Key,
    raw_body: Vec<u8>,
}

enum Claim {
    Unchanged,
    Updated,
    Send(Box<Attempt>),
}

impl WebhookRunner {
    #[allow(clippy::unused_self)] // A fixture controls seconds only in test builds.
    fn timestamp(&self) -> i64 {
        #[cfg(test)]
        if let Some(clock) = &self.test_clock {
            return clock.load(std::sync::atomic::Ordering::Relaxed);
        }
        OffsetDateTime::now_utc().unix_timestamp()
    }

    pub(super) async fn process(
        &self,
        pool: &PgPool,
        auth: &AuthService,
        candidate: Candidate,
        can_launch: &(impl Fn() -> bool + Sync),
    ) -> Result<u64, JobError> {
        let claim = {
            let _lane = auth
                .admit_workspace_worker(WorkspaceScope {
                    organization_id: candidate.organization_id,
                    workspace_id: candidate.workspace_id,
                })
                .await;
            self.claim(pool, auth, &candidate, can_launch).await?
        };
        match claim {
            Claim::Unchanged => Ok(0),
            Claim::Updated => Ok(1),
            Claim::Send(attempt) => {
                let headers = webhooks::headers(
                    &attempt.signing_key,
                    attempt.event_id,
                    self.timestamp(),
                    &attempt.raw_body,
                );
                let status = self
                    .client
                    .post(attempt.url, headers, attempt.raw_body)
                    .await;
                let (state, code, retry) = super::http_outcome(status, attempt.count);
                let settled = sqlx::query("UPDATE notification_deliveries SET state = $5, attempt_token = NULL,
                            lease_until = NULL, retry_at = clock_timestamp() + make_interval(secs => $7::int),
                            finished_at = CASE WHEN $7 IS NULL THEN clock_timestamp() END,
                            outcome_code = NULLIF($6, ''), last_http_status = $8
                        WHERE (organization_id, workspace_id, id, attempt_token) = ($1,$2,$3,$4)
                          AND kind = 'webhook' AND state = 'sending'")
                        .bind(candidate.organization_id).bind(candidate.workspace_id).bind(candidate.id)
                        .bind(attempt.token).bind(state).bind(code).bind(retry)
                        .bind(status.map(|status: StatusCode| status.as_u16().cast_signed()))
                        .execute(pool).await;
                auth.publish_usage(crate::UsageEvent::Delivery {
                    scope: WorkspaceScope {
                        organization_id: candidate.organization_id,
                        workspace_id: candidate.workspace_id,
                    },
                    kind: crate::UsageDelivery::Webhook {
                        token: attempt.token,
                    },
                    delivery_id: candidate.id,
                })
                .await;
                settled?;
                Ok(1)
            }
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one ordered and fenced Webhook claim transaction"
    )]
    async fn claim(
        &self,
        pool: &PgPool,
        auth: &AuthService,
        key: &Candidate,
        can_launch: &(impl Fn() -> bool + Sync),
    ) -> Result<Claim, JobError> {
        let mut tx = pool.begin_with(ISOLATION).await?;
        let scope = WorkspaceScope {
            organization_id: key.organization_id,
            workspace_id: key.workspace_id,
        };
        if !super::authority_acquired(
            auth.authority()
                .try_lock_org_shared(&mut tx, scope.organization_id)
                .await,
        )? || !super::authority_acquired(try_lock_workspace(&mut tx, scope).await)?
        {
            tx.rollback().await?;
            tracing::debug!(queue = "webhook", skipped_busy = 1, "authority unavailable");
            return Ok(Claim::Unchanged);
        }
        let registration: Option<Registration> = match sqlx::query_as("SELECT workspace_id, target_workspace_ids, url, signing_secret_envelope, enabled, event_types
            FROM outbound_webhooks WHERE organization_id = $1 AND id = $2 FOR NO KEY UPDATE NOWAIT")
             .bind(key.organization_id).bind(key.webhook_id).fetch_optional(&mut *tx).await
        {
            Ok(row) => row,
            Err(error) if lock_busy(&error) => {
                tx.rollback().await?;
                tracing::debug!(queue = "webhook", skipped_busy = 1, "registration busy");
                return Ok(Claim::Unchanged);
            }
            Err(error) => return Err(error.into()),
        };
        // A registration deleted before claim cascades its deliveries.
        let Some(registration) = registration else {
            return Ok(Claim::Unchanged);
        };
        // A replica may have started before the first registration was created. Verify the
        // envelope before touching any delivery state, including recovery of an expired lease.
        let signing_key = self
            .key
            .open(
                key.webhook_id,
                key.organization_id,
                registration.workspace_id,
                &registration.signing_secret_envelope,
            )
            .map_err(|_| JobError::WebhookEncryption)?;
        let delivery: Option<Delivery> = sqlx::query_as("SELECT state, attempt_count, event_id, live_event_id, event_type, raw_body
            FROM notification_deliveries WHERE (organization_id, workspace_id, id, webhook_id) = ($1,$2,$3,$4)
              AND kind = 'webhook' AND ((state = 'pending' AND retry_at <= clock_timestamp()) OR (state = 'sending' AND lease_until <= clock_timestamp()))
            FOR UPDATE SKIP LOCKED")
            .bind(key.organization_id).bind(key.workspace_id).bind(key.id).bind(key.webhook_id)
            .fetch_optional(&mut *tx).await?;
        let Some(delivery) = delivery else {
            return Ok(Claim::Unchanged);
        };
        if delivery.state == "sending" {
            let retry = retry_seconds(delivery.attempt_count);
            sqlx::query(
                "UPDATE notification_deliveries SET
                state = CASE WHEN $4 IS NULL THEN 'failed' ELSE 'pending' END,
                attempt_token = NULL, lease_until = NULL,
                retry_at = clock_timestamp() + make_interval(secs => $4::int),
                finished_at = CASE WHEN $4 IS NULL THEN clock_timestamp() END,
                outcome_code = CASE WHEN $4 IS NULL THEN 'attempt_outcome_unknown' END,
                last_http_status = NULL
                WHERE (organization_id, workspace_id, id) = ($1,$2,$3)",
            )
            .bind(key.organization_id)
            .bind(key.workspace_id)
            .bind(key.id)
            .bind(retry)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Ok(Claim::Updated);
        }
        let in_scope = registration
            .workspace_id
            .is_none_or(|id| id == key.workspace_id)
            && registration
                .target_workspace_ids
                .as_ref()
                .is_none_or(|ids| ids.contains(&key.workspace_id));
        if !in_scope {
            return finish_without_send(tx, key, "skipped", "skipped_ineligible").await;
        }
        let workspace_allows: bool = sqlx::query_scalar(
            "SELECT status = 'active' AND ($3 OR inherit_org_webhooks)
                FROM workspaces WHERE (organization_id, id) = ($1,$2)",
        )
        .bind(key.organization_id)
        .bind(key.workspace_id)
        .bind(registration.workspace_id.is_some())
        .fetch_one(&mut *tx)
        .await?;
        if !workspace_allows
            || !registration.enabled
            || delivery.live_event_id.is_none()
            || !registration.event_types.contains(&delivery.event_type)
            || !webhooks::EVENT_TYPES.contains(&delivery.event_type.as_str())
        {
            return finish_without_send(tx, key, "skipped", "skipped_ineligible").await;
        }
        let Ok(url) = OutboundUrl::parse(&registration.url) else {
            return finish_without_send(tx, key, "failed", "url_rejected").await;
        };
        debug_assert!(delivery.attempt_count < MAX_ATTEMPTS);
        if !can_launch() {
            return Ok(Claim::Unchanged);
        }
        let token = Uuid::new_v4();
        let count = sqlx::query_scalar("UPDATE notification_deliveries SET state = 'sending',
            attempt_count = attempt_count + 1, attempt_token = $4, lease_until = clock_timestamp() + interval '20 seconds', retry_at = NULL
            WHERE (organization_id, workspace_id, id) = ($1,$2,$3) RETURNING attempt_count")
            .bind(key.organization_id).bind(key.workspace_id).bind(key.id).bind(token).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(Claim::Send(Box::new(Attempt {
            token,
            count,
            event_id: delivery.event_id,
            url,
            signing_key,
            raw_body: delivery.raw_body,
        })))
    }
}

async fn finish_without_send(
    mut tx: Transaction<'_, Postgres>,
    key: &Candidate,
    state: &str,
    code: &str,
) -> Result<Claim, JobError> {
    sqlx::query("UPDATE notification_deliveries SET state = $4, outcome_code = $5,
        retry_at = NULL, finished_at = clock_timestamp() WHERE (organization_id, workspace_id, id) = ($1,$2,$3)")
        .bind(key.organization_id).bind(key.workspace_id).bind(key.id).bind(state).bind(code)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Claim::Updated)
}
