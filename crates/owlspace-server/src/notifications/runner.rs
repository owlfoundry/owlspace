//! Durable outbound notification admission, HTTPS attempts, and fenced settlement.

mod webhook;
pub(crate) use webhook::WebhookRunner;

use std::{sync::Arc, time::Duration};

use futures_util::{StreamExt as _, future, stream};
use reqwest::StatusCode;
use ring::hmac;
use serde::Serialize;
use sqlx::{PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService, ISOLATION},
    authority::{
        AuthorityError, WorkspaceScope, lock_accounts, lock_busy, lock_workspace,
        try_lock_accounts, try_lock_workspace,
    },
    inbox::{self, NotificationCategory},
    jobs::{
        DueJobOutcome, JobError,
        scan::{Queue, Scan},
    },
    outbound::{OutboundHttpClient, OutboundUrl},
};

use super::{
    push::{self, Anchor},
    vapid::{self, Vapid},
};

#[derive(Clone)]
pub(crate) struct PushRunner {
    vapid: Arc<Vapid>,
    client: OutboundHttpClient,
    inbox_target: String,
}

struct Candidate {
    organization_id: Uuid,
    workspace_id: Uuid,
    id: Uuid,
    account_id: Uuid,
    subscription_id: Uuid,
}

impl Candidate {
    fn scope(&self) -> WorkspaceScope {
        WorkspaceScope {
            organization_id: self.organization_id,
            workspace_id: self.workspace_id,
        }
    }
}

#[derive(sqlx::FromRow)]
struct Binding {
    session_id: Uuid,
    endpoint: String,
    p256dh: Vec<u8>,
    auth_secret: Vec<u8>,
}

#[derive(sqlx::FromRow)]
struct Delivery {
    category: String,
    anchor_kind: String,
    anchor_id: Uuid,
    state: String,
    attempt_count: i16,
    wanted_generation: i64,
    claimed_generation: Option<i64>,
}

struct Attempt {
    binding: Binding,
    delivery: Delivery,
    category: NotificationCategory,
    token: Uuid,
}

enum Claim {
    Unchanged,
    Updated,
    Send(Box<Attempt>),
}

impl PushRunner {
    pub(crate) fn new(vapid: Vapid, client: OutboundHttpClient, base_path: &str) -> Self {
        Self {
            vapid: Arc::new(vapid),
            client,
            inbox_target: format!("{}/inbox", base_path.trim_end_matches('/')),
        }
    }

    async fn process(
        &self,
        pool: &PgPool,
        auth: &AuthService,
        candidate: Candidate,
        can_launch: &(impl Fn() -> bool + Sync),
    ) -> Result<u64, JobError> {
        let claim = {
            let _lane = auth.admit_workspace_worker(candidate.scope()).await;
            claim(pool, auth, &candidate, can_launch).await?
        };
        match claim {
            Claim::Unchanged => Ok(0),
            Claim::Updated => Ok(1),
            Claim::Send(attempt) => {
                let outcome = self.send(&candidate, &attempt).await;
                let settled = settle(pool, auth, &candidate, &attempt, outcome).await;
                auth.publish_usage(crate::UsageEvent::Delivery {
                    scope: WorkspaceScope {
                        organization_id: candidate.organization_id,
                        workspace_id: candidate.workspace_id,
                    },
                    kind: crate::UsageDelivery::WebPush {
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

    async fn send(&self, key: &Candidate, attempt: &Attempt) -> Outcome {
        #[derive(Serialize)]
        struct Payload<'a> {
            category: NotificationCategory,
            target: &'a str,
            tag: &'a str,
        }
        let Ok(url) = OutboundUrl::parse(&attempt.binding.endpoint) else {
            return Outcome::RejectedUrl;
        };
        let tag = notification_tag(key, attempt);
        let payload = Payload {
            category: attempt.category,
            target: &self.inbox_target,
            tag: &tag,
        };
        let Ok(plaintext) = serde_json::to_vec(&payload) else {
            return Outcome::EncryptionError;
        };
        let Ok(body) = vapid::encrypt(
            &attempt.binding.p256dh,
            &attempt.binding.auth_secret,
            &plaintext,
        ) else {
            return Outcome::EncryptionError;
        };
        let Ok(headers) = self.vapid.headers(&url, attempt.category) else {
            return Outcome::EncryptionError;
        };
        Outcome::Http(self.client.post(url, headers, body).await)
    }
}

fn notification_tag(key: &Candidate, attempt: &Attempt) -> String {
    let mut tag = hmac::Context::with_key(&hmac::Key::new(
        hmac::HMAC_SHA256,
        &attempt.binding.auth_secret,
    ));
    tag.update(b"owlspace/web-push-tag/v1\0");
    for id in [key.account_id, key.organization_id, key.workspace_id] {
        tag.update(id.as_bytes());
    }
    tag.update(attempt.delivery.anchor_kind.as_bytes());
    tag.update(b"\0");
    tag.update(attempt.delivery.anchor_id.as_bytes());
    hex::encode(tag.sign())
}

fn authority_acquired(result: Result<bool, AuthorityError>) -> Result<bool, JobError> {
    match result {
        Ok(acquired) => Ok(acquired),
        Err(AuthorityError::Denied) => Ok(false),
        Err(AuthorityError::Database(error)) => Err(error.into()),
        Err(_) => Err(JobError::HookFailed),
    }
}

async fn lock_binding(
    tx: &mut Transaction<'_, Postgres>,
    auth: &AuthService,
    key: &Candidate,
    no_wait: bool,
) -> Result<Option<Binding>, JobError> {
    let authority = auth.authority();
    if no_wait {
        if !try_lock_accounts(tx, &[key.account_id]).await?
            || !authority_acquired(authority.try_lock_org_shared(tx, key.organization_id).await)?
            || !authority_acquired(try_lock_workspace(tx, key.scope()).await)?
        {
            tracing::debug!(queue = "push", skipped_busy = 1, "authority unavailable");
            return Ok(None);
        }
    } else {
        lock_accounts(tx, &[key.account_id]).await?;
        if !authority_acquired(
            authority
                .lock_org_shared(tx, key.organization_id)
                .await
                .map(|()| true),
        )? || !authority_acquired(lock_workspace(tx, key.scope()).await.map(|()| true))?
        {
            return Ok(None);
        }
    }
    let sql = if no_wait {
        "SELECT session_id, endpoint, p256dh, auth_secret FROM push_subscriptions WHERE account_id = $1 AND id = $2 FOR UPDATE NOWAIT"
    } else {
        "SELECT session_id, endpoint, p256dh, auth_secret FROM push_subscriptions WHERE account_id = $1 AND id = $2 FOR UPDATE"
    };
    match sqlx::query_as(sql)
        .bind(key.account_id)
        .bind(key.subscription_id)
        .fetch_optional(&mut **tx)
        .await
    {
        Ok(binding) => Ok(binding),
        Err(error) if no_wait && lock_busy(&error) => {
            tracing::debug!(queue = "push", skipped_busy = 1, "subscription busy");
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

async fn claim(
    pool: &PgPool,
    auth: &AuthService,
    key: &Candidate,
    can_launch: &(impl Fn() -> bool + Sync),
) -> Result<Claim, JobError> {
    let mut tx = pool.begin_with(ISOLATION).await?;
    let Some(binding) = lock_binding(&mut tx, auth, key, true).await? else {
        tx.rollback().await?;
        return Ok(Claim::Unchanged);
    };
    let delivery: Option<Delivery> = sqlx::query_as("SELECT category, anchor_kind, anchor_id, state, attempt_count, wanted_generation, claimed_generation
        FROM notification_deliveries WHERE (organization_id, workspace_id, id, subscription_id) = ($1,$2,$3,$4)
          AND kind = 'push' AND ((state = 'pending' AND retry_at <= clock_timestamp()) OR (state = 'sending' AND lease_until <= clock_timestamp()))
        FOR UPDATE SKIP LOCKED")
        .bind(key.organization_id).bind(key.workspace_id).bind(key.id).bind(key.subscription_id)
        .fetch_optional(&mut *tx).await?;
    let Some(delivery) = delivery else {
        return Ok(Claim::Unchanged);
    };
    if delivery.state == "sending" {
        recover(&mut tx, key, &delivery).await?;
        tx.commit().await?;
        return Ok(Claim::Updated);
    }
    let category = push::parse_category(&delivery.category).map_err(|_| JobError::HookFailed)?;
    if !eligible(&mut tx, auth, key, binding.session_id, &delivery, category).await? {
        sqlx::query("UPDATE notification_deliveries SET state = 'skipped', finished_at = clock_timestamp(),
            retry_at = NULL, outcome_code = 'skipped_ineligible' WHERE (organization_id, workspace_id, id) = ($1,$2,$3)")
            .bind(key.organization_id).bind(key.workspace_id).bind(key.id).execute(&mut *tx).await?;
        tx.commit().await?;
        return Ok(Claim::Updated);
    }
    // Lock acquisition and admission checks may have consumed the launch budget.
    if !can_launch() {
        return Ok(Claim::Unchanged);
    }
    let token = Uuid::new_v4();
    let count = sqlx::query_scalar("UPDATE notification_deliveries SET state = 'sending',
        attempt_count = CASE WHEN claimed_generation = wanted_generation THEN attempt_count + 1 ELSE 1 END,
        attempt_token = $4, lease_until = clock_timestamp() + interval '20 seconds', retry_at = NULL,
        claimed_generation = wanted_generation WHERE (organization_id, workspace_id, id) = ($1,$2,$3)
        RETURNING attempt_count")
        .bind(key.organization_id).bind(key.workspace_id).bind(key.id).bind(token).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Claim::Send(Box::new(Attempt {
        binding,
        delivery: Delivery {
            attempt_count: count,
            ..delivery
        },
        category,
        token,
    })))
}

async fn eligible(
    tx: &mut Transaction<'_, Postgres>,
    auth: &AuthService,
    key: &Candidate,
    session: Uuid,
    delivery: &Delivery,
    category: NotificationCategory,
) -> Result<bool, JobError> {
    match auth
        .check_carrier_session(tx, session, key.account_id)
        .await
    {
        Ok(_) => (),
        Err(AuthError::Unauthorized) => return Ok(false),
        Err(AuthError::Database(error)) => return Err(error.into()),
        Err(_) => return Err(JobError::HookFailed),
    }
    let anchor = Anchor {
        account: key.account_id,
        kind: &delivery.anchor_kind,
        id: delivery.anchor_id,
    };
    let unread = push::visible_unread_category(
        tx,
        key.scope(),
        &anchor,
        Some(auth.authority().authorizer()),
        Some(category),
    )
    .await
    .map_err(|error| match error {
        AuthorityError::Database(error) => JobError::Database(error),
        _ => JobError::HookFailed,
    })?;
    if unread.is_none() {
        return Ok(false);
    }
    Ok(push::allows(
        &inbox::preferences(tx, key.account_id).await?,
        category,
    ))
}

// Admission stops halfway through the scheduled tick. The final request has
// up to five seconds for delivery before settlement and downstream hooks.
pub(crate) const TICK_CLAIM_BUDGET: Duration = Duration::from_secs(15);
const PARALLEL: usize = 8;

#[derive(sqlx::FromRow)]
struct DueCandidate {
    organization_id: Uuid,
    workspace_id: Uuid,
    id: Uuid,
    account_id: Option<Uuid>,
    subscription_id: Option<Uuid>,
    webhook_id: Option<Uuid>,
}

pub(crate) async fn run_due(
    pool: &PgPool,
    auth: &AuthService,
    push: Option<&PushRunner>,
    webhook: Option<&WebhookRunner>,
    batch: u32,
    can_launch: impl Fn() -> bool + Sync,
) -> Result<DueJobOutcome, JobError> {
    let can_launch = &can_launch;
    let mut outcome = run_deliveries(
        pool,
        push.is_some(),
        webhook.is_some(),
        batch,
        can_launch,
        |candidate| async move {
            let DueCandidate {
                organization_id,
                workspace_id,
                id,
                account_id,
                subscription_id,
                webhook_id,
            } = candidate;
            if let (Some(runner), Some(webhook_id)) = (webhook, webhook_id) {
                runner
                    .process(
                        pool,
                        auth,
                        webhook::Candidate {
                            organization_id,
                            workspace_id,
                            id,
                            webhook_id,
                        },
                        can_launch,
                    )
                    .await
            } else if let (Some(runner), Some(account_id), Some(subscription_id)) =
                (push, account_id, subscription_id)
            {
                runner
                    .process(
                        pool,
                        auth,
                        Candidate {
                            organization_id,
                            workspace_id,
                            id,
                            account_id,
                            subscription_id,
                        },
                        can_launch,
                    )
                    .await
            } else {
                Err(JobError::HookFailed)
            }
        },
    )
    .await?;
    // A replica started before the first webhook may lack a key. Preserve its
    // retries for a correctly configured replica without suppressing Web Push.
    if webhook.is_none()
        && let Some(wake) = delivery_wake(pool, false, true, true).await?
    {
        tracing::warn!(
            queue = "webhook",
            "notification queue lacks a usable key on this Core"
        );
        outcome.arm_earlier(wake);
    }
    Ok(outcome)
}

#[derive(Default)]
struct DeliveryPass {
    processed: u64,
    busy: bool,
    failed: bool,
}

impl DeliveryPass {
    fn defer_overdue(&self) -> bool {
        self.failed || (self.busy && self.processed == 0)
    }
}

async fn run_deliveries<F>(
    pool: &PgPool,
    push: bool,
    webhook: bool,
    batch: u32,
    can_launch: impl Fn() -> bool,
    process: impl Fn(DueCandidate) -> F,
) -> Result<DueJobOutcome, JobError>
where
    F: Future<Output = Result<u64, JobError>>,
{
    if !push && !webhook {
        return Ok(DueJobOutcome::default());
    }
    let queue = Queue::Notifications { push, webhook };
    let mut scan = Scan::open(pool, queue).await?;
    let mut processed = 0;
    let mut visits = batch.saturating_add(32);
    let mut push_pass = DeliveryPass::default();
    let mut webhook_pass = DeliveryPass::default();
    while visits > 0 && processed < u64::from(batch) && can_launch() {
        let remaining = batch - u32::try_from(processed).expect("bounded attempts");
        let candidates = scan
            .page::<DueCandidate>(
                pool,
                ",account_id,subscription_id,webhook_id",
                remaining.min(visits),
            )
            .await?;
        if candidates.is_empty() {
            break;
        }
        // Walk past locked rows without changing account/Workspace/row lock order.
        // Stop admitting claims at the deadline but settle everything in the buffer.
        let mut results = stream::iter(candidates)
            .take_while(|_| future::ready(can_launch()))
            .map(|(key, candidate)| {
                visits -= 1;
                scan.advance(key);
                let is_webhook = candidate.webhook_id.is_some();
                let attempt = process(candidate);
                async move { (is_webhook, attempt.await) }
            })
            .buffer_unordered(PARALLEL);
        while let Some((is_webhook, result)) = results.next().await {
            let (pass, queue) = if is_webhook {
                (&mut webhook_pass, "webhook")
            } else {
                (&mut push_pass, "push")
            };
            match result {
                Ok(0) => pass.busy = true,
                Ok(delta) => {
                    pass.processed += delta;
                    processed += delta;
                }
                Err(error) => {
                    if !pass.failed {
                        tracing::warn!(queue, %error, "notification queue encountered a failed row");
                    }
                    pass.failed = true;
                }
            }
        }
    }
    scan.save(
        pool,
        push_pass.busy || push_pass.failed || webhook_pass.busy || webhook_pass.failed,
    )
    .await?;
    let (push_wake, webhook_wake) = tokio::try_join!(
        async {
            if push {
                delivery_wake(pool, true, false, push_pass.defer_overdue()).await
            } else {
                Ok(None)
            }
        },
        async {
            if webhook {
                delivery_wake(pool, false, true, webhook_pass.defer_overdue()).await
            } else {
                Ok(None)
            }
        },
    )?;
    Ok(DueJobOutcome {
        processed,
        next_wake_at: push_wake.into_iter().chain(webhook_wake).min(),
    })
}

async fn delivery_wake(
    pool: &PgPool,
    push: bool,
    webhook: bool,
    retry_busy: bool,
) -> sqlx::Result<Option<OffsetDateTime>> {
    // Keep one indexed minimum per state. Aggregating the union of pending
    // and sending rows would scan the whole queue every time we arm an alarm.
    sqlx::query_scalar(
        "WITH head AS (SELECT LEAST(
            (SELECT retry_at FROM notification_deliveries WHERE state='pending'
                AND (($1 AND kind='push') OR ($2 AND kind='webhook')) ORDER BY retry_at LIMIT 1),
            (SELECT lease_until FROM notification_deliveries WHERE state='sending'
                AND (($1 AND kind='push') OR ($2 AND kind='webhook')) ORDER BY lease_until LIMIT 1)
        ) AS due_at) SELECT CASE WHEN $3 AND due_at <= statement_timestamp() THEN LEAST(
            statement_timestamp() + interval '30 seconds',
            (SELECT retry_at FROM notification_deliveries WHERE state='pending' AND retry_at > statement_timestamp()
                AND (($1 AND kind='push') OR ($2 AND kind='webhook')) ORDER BY retry_at LIMIT 1),
            (SELECT lease_until FROM notification_deliveries WHERE state='sending' AND lease_until > statement_timestamp()
                AND (($1 AND kind='push') OR ($2 AND kind='webhook')) ORDER BY lease_until LIMIT 1)
        ) ELSE due_at END FROM head",
    ).bind(push).bind(webhook).bind(retry_busy).fetch_one(pool).await
}

fn http_outcome(
    status: Option<StatusCode>,
    count: i16,
) -> (&'static str, &'static str, Option<i32>) {
    if status.is_some_and(|s| s.is_success()) {
        ("succeeded", "delivered", None)
    } else if status.is_none_or(|s| {
        s.is_server_error()
            || matches!(
                s,
                StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS
            )
    }) {
        if count < MAX_ATTEMPTS {
            ("pending", "", retry_seconds(count))
        } else {
            ("failed", "retries_exhausted", None)
        }
    } else {
        ("failed", "http_rejected", None)
    }
}

const MAX_ATTEMPTS: i16 = 5;

fn retry_seconds(count: i16) -> Option<i32> {
    match count {
        1 => Some(30),
        2 => Some(120),
        3 => Some(600),
        4 => Some(1800),
        _ => None,
    }
}

async fn recover(
    tx: &mut Transaction<'_, Postgres>,
    key: &Candidate,
    delivery: &Delivery,
) -> sqlx::Result<()> {
    let newer = Some(delivery.wanted_generation) > delivery.claimed_generation;
    let retry = if newer {
        Some(0)
    } else {
        retry_seconds(delivery.attempt_count)
    };
    sqlx::query("UPDATE notification_deliveries SET state = CASE WHEN $4::int IS NULL THEN 'failed' ELSE 'pending' END,
        attempt_token = NULL, lease_until = NULL, retry_at = clock_timestamp() + make_interval(secs => $4),
        attempt_count = CASE WHEN $5 THEN 0 ELSE attempt_count END,
        finished_at = CASE WHEN $4 IS NULL THEN clock_timestamp() END,
        outcome_code = CASE WHEN $4 IS NULL THEN 'attempt_outcome_unknown' END
        WHERE (organization_id, workspace_id, id) = ($1,$2,$3)")
        .bind(key.organization_id).bind(key.workspace_id).bind(key.id).bind(retry).bind(newer)
        .execute(&mut **tx).await?;
    Ok(())
}

#[derive(Clone, Copy)]
enum Outcome {
    Http(Option<StatusCode>),
    RejectedUrl,
    EncryptionError,
}

async fn settle(
    pool: &PgPool,
    auth: &AuthService,
    key: &Candidate,
    attempt: &Attempt,
    outcome: Outcome,
) -> Result<(), JobError> {
    let (state, code, status, retry) = match outcome {
        Outcome::Http(Some(StatusCode::NOT_FOUND | StatusCode::GONE)) => {
            let mut tx = pool.begin_with(ISOLATION).await?;
            if lock_binding(&mut tx, auth, key, false).await?.is_some() {
                sqlx::query("DELETE FROM push_subscriptions p WHERE (p.account_id, p.id) = ($6,$5) AND EXISTS (
                    SELECT 1 FROM notification_deliveries d WHERE (organization_id, workspace_id, id, attempt_token, subscription_id) = ($1,$2,$3,$4,p.id)
                    AND state = 'sending')")
                    .bind(key.organization_id).bind(key.workspace_id).bind(key.id).bind(attempt.token).bind(key.subscription_id).bind(key.account_id)
                    .execute(&mut *tx).await?;
                tx.commit().await?;
            }
            return Ok(());
        }
        Outcome::Http(status) => {
            let (state, code, retry) = http_outcome(status, attempt.delivery.attempt_count);
            (state, code, status, retry)
        }
        Outcome::RejectedUrl => ("failed", "url_rejected", None, None),
        Outcome::EncryptionError => ("failed", "encryption_error", None, None),
    };
    sqlx::query("UPDATE notification_deliveries SET
        state = CASE WHEN wanted_generation > claimed_generation THEN 'pending' ELSE $6 END,
        attempt_count = CASE WHEN wanted_generation > claimed_generation THEN 0 ELSE attempt_count END,
        attempt_token = NULL, lease_until = NULL,
        retry_at = CASE WHEN wanted_generation > claimed_generation THEN clock_timestamp()
            ELSE clock_timestamp() + make_interval(secs => $7::int) END,
        finished_at = CASE WHEN wanted_generation = claimed_generation AND $7 IS NULL THEN clock_timestamp() END,
        outcome_code = CASE WHEN wanted_generation = claimed_generation THEN NULLIF($8, '') END,
        last_http_status = $9
        WHERE (organization_id, workspace_id, id, attempt_token, subscription_id) = ($1,$2,$3,$4,$5) AND state = 'sending'")
        .bind(key.organization_id).bind(key.workspace_id).bind(key.id).bind(attempt.token).bind(key.subscription_id)
        .bind(state).bind(retry).bind(code).bind(status.map(|status| status.as_u16().cast_signed())).execute(pool).await?;
    Ok(())
}
