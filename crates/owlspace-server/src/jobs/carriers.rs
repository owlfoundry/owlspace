use std::{
    collections::{BTreeSet, HashMap},
    time::Duration,
};

use axum::http::StatusCode;
use futures_util::{StreamExt as _, stream};
use owlspace_types::{
    BrowserWsHint,
    ws::{
        GatewayMachineFrame, GatewayPushRequest, GatewayUnavailable, GatewayUnavailableReason,
        WsCarrier,
    },
};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

use super::{
    DueJobOutcome, JobRunner, RETRY_DELAY,
    scan::{Queue, Scan},
};
use crate::{
    auth::{AuthError, AuthService, ISOLATION},
    authority::{AuthorityError, WorkspaceScope, lock_busy, try_lock_accounts, try_lock_workspace},
    carriers::CarrierRow,
    config::SecretValue,
    gateway::Sockets,
    presence,
};

pub(crate) const LOCAL_GATEWAY_URL: &str = "in-process";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const PARALLEL_ATTEMPTS: usize = 32;

#[derive(Clone)]
pub(crate) enum GatewayClient {
    Local(Sockets),
    Remote {
        client: reqwest::Client,
        secret: SecretValue,
    },
}

#[derive(PartialEq, Eq)]
pub(crate) enum Attempt {
    Delivered,
    Gone,
    Retry,
    Permanent,
}

impl GatewayClient {
    async fn kick(&self, url: &str, carrier: &WsCarrier) -> Attempt {
        match self {
            Self::Local(sockets) => {
                sockets.kick(carrier);
                Attempt::Delivered
            }
            Self::Remote { .. } => self.send(url, "/internal/ws/kick", carrier).await,
        }
    }

    pub(crate) async fn push(&self, url: &str, body: GatewayPushRequest) -> Attempt {
        match self {
            Self::Local(sockets) => match sockets.push(body).await.0 {
                StatusCode::OK => Attempt::Delivered,
                StatusCode::GONE => Attempt::Gone,
                _ => Attempt::Retry,
            },
            Self::Remote { .. } => self.send(url, "/internal/ws/push", &body).await,
        }
    }

    async fn send(&self, url: &str, path: &str, body: &impl serde::Serialize) -> Attempt {
        let Self::Remote { client, secret } = self else {
            unreachable!()
        };
        // A split Core has no way to address the sockets of the stopped All process.
        if url == LOCAL_GATEWAY_URL {
            return Attempt::Gone;
        }
        // This address is copied from trusted Core deployment configuration at reservation.
        let request = client
            .post(format!("{}{path}", url.trim_end_matches('/')))
            .bearer_auth(secret.expose())
            .timeout(REQUEST_TIMEOUT)
            .json(body);
        let result = async {
            let response = request.send().await.ok()?;
            match response.status() {
                StatusCode::OK => Some(Attempt::Delivered),
                StatusCode::GONE => {
                    match response.json::<GatewayUnavailable>().await.ok()?.reason {
                        GatewayUnavailableReason::NotConnected
                        | GatewayUnavailableReason::EpochMismatch => Some(Attempt::Gone),
                        GatewayUnavailableReason::PendingOpen => None,
                    }
                }
                _ => None,
            }
        }
        .await;
        result.unwrap_or(Attempt::Retry)
    }

    pub(crate) async fn invalidate(
        &self,
        pool: &PgPool,
        scope: WorkspaceScope,
        member_ids: Vec<String>,
        hint: BrowserWsHint,
    ) -> Result<usize, sqlx::Error> {
        if member_ids.is_empty() {
            return Ok(0);
        }
        let carriers: Vec<(String, String, i64)> = sqlx::query_as("SELECT gateway_url, principal_id, connection_epoch FROM ws_connections
            WHERE (organization_id, workspace_id) = ($1, $2) AND kind = 'browser' AND kick_requested_at IS NULL
            AND authority_expires_at > statement_timestamp() AND principal_id = ANY($3) AND state = 'open'")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(&member_ids).fetch_all(pool).await?;
        Ok(self.send_browser(scope, carriers, hint).await)
    }

    pub(crate) async fn invalidate_accounts(
        &self,
        pool: &PgPool,
        scope: WorkspaceScope,
        accounts: &[Uuid],
        hint: BrowserWsHint,
    ) -> Result<usize, sqlx::Error> {
        if accounts.is_empty() {
            return Ok(0);
        }
        let carriers = sqlx::query_as(
            "SELECT c.gateway_url, c.principal_id, c.connection_epoch FROM ws_connections c
             JOIN bff_sessions s ON (s.id, s.account_id) = (c.bff_session_id, c.account_id)
             WHERE (c.organization_id,c.workspace_id)=($1,$2) AND c.account_id=ANY($3)
               AND c.kind = 'browser' AND c.state = 'open' AND c.kick_requested_at IS NULL
               AND c.authority_expires_at > statement_timestamp()
               AND s.revoked_at IS NULL AND s.expires_at > statement_timestamp()",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(accounts)
        .fetch_all(pool)
        .await?;
        Ok(self.send_browser(scope, carriers, hint).await)
    }

    pub(crate) async fn invalidate_channel(
        &self,
        auth: &AuthService,
        scope: WorkspaceScope,
        channel: Uuid,
        inbox: &[Uuid],
    ) -> Result<(), AuthError> {
        let mut channel_routes = Vec::new();
        let mut inbox_routes = Vec::new();
        for row in auth
            .authorized_browser_carriers(scope, Some(channel), inbox)
            .await?
        {
            let route = (row.gateway_url, row.principal_id, row.connection_epoch);
            if row.inbox {
                inbox_routes.push(route.clone());
            }
            channel_routes.push(route);
        }
        self.send_browser(
            scope,
            channel_routes,
            BrowserWsHint {
                scope: "channels".into(),
                seq: None,
            },
        )
        .await;
        self.send_browser(
            scope,
            inbox_routes,
            BrowserWsHint {
                scope: "inbox".into(),
                seq: None,
            },
        )
        .await;
        Ok(())
    }

    pub(crate) async fn send_browser(
        &self,
        scope: WorkspaceScope,
        carriers: Vec<(String, String, i64)>,
        hint: BrowserWsHint,
    ) -> usize {
        let mut routes = HashMap::<String, (BTreeSet<String>, Vec<i64>)>::new();
        for (url, principal, epoch) in carriers {
            let (members, epochs) = routes.entry(url).or_default();
            members.insert(principal);
            epochs.push(epoch);
        }
        stream::iter(routes)
            .map(|(url, (members, epochs))| {
                let push = GatewayPushRequest::Browser {
                    workspace_id: scope.workspace_id.to_string(),
                    member_ids: members.into_iter().collect(),
                    epochs,
                    hint: hint.clone(),
                };
                async move { self.push(&url, push).await }
            })
            .buffer_unordered(PARALLEL_ATTEMPTS)
            .filter(|result| std::future::ready(*result == Attempt::Delivered))
            .count()
            .await
    }
}

pub(super) async fn run(
    pool: &PgPool,
    gateway: &GatewayClient,
    jobs: &JobRunner,
    max: u32,
    deadline: Instant,
) -> Result<DueJobOutcome, sqlx::Error> {
    let promote_until = (deadline - REQUEST_TIMEOUT).min(Instant::now() + Duration::from_secs(2));
    let promoted = promote_expirations(pool, jobs, max, promote_until).await?;
    let (mut kicked, mut bindings_sent) = (0, 0);
    let mut kick_remaining = max;
    let mut binding_remaining = max;
    // Start only rounds with enough time for one Gateway attempt. No leases
    // are taken for requests still queued behind another round's I/O.
    while (kick_remaining > 0 || binding_remaining > 0)
        && Instant::now() + REQUEST_TIMEOUT < deadline
    {
        let round = u32::try_from(PARALLEL_ATTEMPTS).expect("small carrier round");
        let kick_limit = kick_remaining.min(round);
        let binding_limit = binding_remaining.min(round);
        let (kicks, bindings) = tokio::join!(
            kick_round(pool, gateway, kick_limit, None),
            binding_round(pool, gateway, binding_limit),
        );
        let (kicks, bindings) = (kicks?, bindings?);
        kicked += kicks;
        bindings_sent += bindings;
        kick_remaining = if kicks < kick_limit {
            0
        } else {
            kick_remaining - kicks
        };
        binding_remaining = if bindings < binding_limit {
            0
        } else {
            binding_remaining - bindings
        };
    }

    let now = OffsetDateTime::now_utc();
    let next_wake_at = timeout_at(
        Instant::now() + Duration::from_secs(2),
        sqlx::query_scalar::<_, Option<OffsetDateTime>>("SELECT min(CASE WHEN retry_busy AND due_at <= statement_timestamp()
              THEN statement_timestamp() + $4 * interval '1 second' ELSE due_at END) FROM (
            SELECT COALESCE(kick_lease_until, kick_retry_at) AS due_at, $1 AS retry_busy
                FROM ws_connections WHERE kick_requested_at IS NOT NULL
            UNION ALL SELECT LEAST(CASE WHEN state = 'pending' THEN pending_expires_at END, authority_expires_at), $2
                FROM ws_connections WHERE kick_requested_at IS NULL AND (state = 'pending' OR authority_expires_at IS NOT NULL)
            UNION ALL SELECT COALESCE(binding_lease_until, binding_retry_at), $3
                FROM machines WHERE retired_at IS NULL AND binding_version > acked_binding_version
            ) deadlines")
            .bind(kicked == 0 && promoted == 0).bind(promoted == 0).bind(bindings_sent == 0)
            .bind(RETRY_DELAY.as_seconds_f64()).fetch_one(pool),
    ).await.unwrap_or(Ok(Some(OffsetDateTime::now_utc() + RETRY_DELAY)))?;
    Ok(DueJobOutcome {
        processed: u64::from(promoted + kicked + bindings_sent),
        next_wake_at: next_wake_at.map(|wake| wake.max(now)),
    })
}

#[derive(Clone, Copy)]
struct KickTarget {
    account: Uuid,
    browser_only: bool,
}

// The operator runs in a separate process and cannot address in-process sockets.
// Leave those rows due for the serving All process. Do not lease work without a transport.
pub(crate) async fn push_account_kicks(
    pool: &PgPool,
    gateway: Option<&GatewayClient>,
    account: Uuid,
    browser_only: bool,
) -> sqlx::Result<i64> {
    if let Some(gateway) = gateway {
        kick_round(
            pool,
            gateway,
            32,
            Some(KickTarget {
                account,
                browser_only,
            }),
        )
        .await?;
    }
    sqlx::query_scalar("SELECT count(*) FROM ws_connections c WHERE c.kick_requested_at IS NOT NULL
        AND (c.account_id = $1 OR (NOT $2 AND c.kind = 'machine' AND EXISTS (SELECT 1 FROM machines m
            WHERE (m.organization_id,m.id)=(c.organization_id,c.machine_id) AND m.owner_account_id=$1)))")
        .bind(account).bind(browser_only).fetch_one(pool).await
}

async fn kick_round(
    pool: &PgPool,
    gateway: &GatewayClient,
    limit: u32,
    target: Option<KickTarget>,
) -> sqlx::Result<u32> {
    if limit == 0 {
        return Ok(0);
    }
    let batch = i64::from(limit);
    let kicks: Vec<CarrierRow> = sqlx::query_as("WITH due AS (SELECT c.connection_epoch FROM ws_connections c
        WHERE c.kick_requested_at IS NOT NULL AND COALESCE(c.kick_lease_until, c.kick_retry_at) <= statement_timestamp()
        AND ($2::uuid IS NULL OR (c.gateway_url <> $4 AND (c.account_id = $2 OR (NOT $3 AND c.kind = 'machine'
            AND EXISTS (SELECT 1 FROM machines m WHERE (m.organization_id,m.id)=(c.organization_id,c.machine_id)
                AND m.owner_account_id=$2)))))
        ORDER BY COALESCE(c.kick_lease_until, c.kick_retry_at), c.connection_epoch LIMIT $1 FOR UPDATE SKIP LOCKED)
        UPDATE ws_connections c SET kick_lease_until = statement_timestamp() + interval '5 minutes'
        FROM due WHERE c.connection_epoch = due.connection_epoch RETURNING c.*")
        .bind(batch).bind(target.map(|target| target.account)).bind(target.is_some_and(|target| target.browser_only))
        .bind(LOCAL_GATEWAY_URL).fetch_all(pool).await?;
    let processed = u32::try_from(kicks.len()).expect("bounded kick round");
    let attempts = stream::iter(kicks)
        .map(|row| async move { settle_kick(pool, gateway, row).await })
        .buffer_unordered(PARALLEL_ATTEMPTS);
    finish(attempts).await?;

    Ok(processed)
}

async fn binding_round(pool: &PgPool, gateway: &GatewayClient, limit: u32) -> sqlx::Result<u32> {
    if limit == 0 {
        return Ok(0);
    }
    let batch = i64::from(limit);
    let bindings: Vec<BindingAttempt> = sqlx::query_as("WITH due AS (SELECT organization_id, id FROM machines
        WHERE retired_at IS NULL AND binding_version > acked_binding_version AND COALESCE(binding_lease_until, binding_retry_at) <= statement_timestamp()
        ORDER BY COALESCE(binding_lease_until, binding_retry_at), organization_id, id LIMIT $1 FOR UPDATE SKIP LOCKED)
        UPDATE machines m SET binding_lease_until = statement_timestamp() + interval '5 minutes'
        FROM due WHERE (m.organization_id, m.id) = (due.organization_id, due.id)
        RETURNING m.organization_id, m.id, m.binding_version, m.binding_lease_until").bind(batch).fetch_all(pool).await?;
    let processed = u32::try_from(bindings.len()).expect("bounded binding round");
    let attempts = stream::iter(bindings)
        .map(|binding| async move { settle_binding(pool, gateway, binding).await })
        .buffer_unordered(PARALLEL_ATTEMPTS);
    finish(attempts).await?;

    Ok(processed)
}

#[derive(sqlx::FromRow)]
struct ExpiringCarrier {
    organization_id: Uuid,
    workspace_id: Uuid,
    account_id: Option<Uuid>,
    connection_epoch: i64,
}

async fn promote_expirations(
    pool: &PgPool,
    jobs: &JobRunner,
    max: u32,
    deadline: Instant,
) -> sqlx::Result<u32> {
    let Ok(scan) = timeout_at(deadline, Scan::open(pool, Queue::CarrierExpiry)).await else {
        return Ok(0);
    };
    let mut scan = scan?;
    let mut promoted = 0;
    let mut visits = max.saturating_add(32);
    let mut busy = false;
    while promoted < max && visits > 0 && Instant::now() < deadline {
        let candidates = timeout_at(
            deadline,
            scan.page::<ExpiringCarrier>(pool, ",account_id,connection_epoch", visits.min(16)),
        )
        .await;
        let Ok(candidates) = candidates else { break };
        let candidates = candidates?;
        if candidates.is_empty() {
            break;
        }
        let mut changes = presence::Changes::default();
        let mut failure = None;
        for (key, row) in candidates {
            scan.advance(key);
            visits -= 1;
            match timeout_at(deadline, promote_expiration(pool, row)).await {
                Ok(Ok(Some(transition))) => {
                    changes.extend(transition);
                    promoted += 1;
                    if promoted == max {
                        break;
                    }
                }
                Ok(Ok(None)) => busy = true,
                Ok(Err(error)) if lock_busy(&error) => busy = true,
                Ok(Err(error)) => {
                    failure = Some(error);
                    break;
                }
                Err(_) => {
                    busy = true;
                    break;
                }
            }
        }
        // Hand off each small page even if its successor or Gateway delivery fails.
        let jobs = jobs.clone();
        tokio::spawn(async move { changes.publish(&jobs).await });
        if let Some(error) = failure {
            return Err(error);
        }
    }
    scan.save(pool, busy).await?;
    Ok(promoted)
}

async fn promote_expiration(
    pool: &PgPool,
    row: ExpiringCarrier,
) -> sqlx::Result<Option<presence::Changes>> {
    let mut tx = pool.begin_with(ISOLATION).await?;
    sqlx::query("SET LOCAL lock_timeout = '50ms'")
        .execute(&mut *tx)
        .await?;
    let before = if let Some(account) = row.account_id {
        let key = presence::Key {
            organization_id: row.organization_id,
            workspace_id: row.workspace_id,
            account,
        };
        if !lock_expiration_authority(&mut tx, key).await? {
            tx.rollback().await?;
            tracing::debug!(
                queue = "carrier_expiration",
                skipped_busy = 1,
                "authority unavailable"
            );
            return Ok(None);
        }
        presence::Before::capture(&mut tx, vec![key]).await?
    } else {
        presence::Before::default()
    };
    let count = sqlx::query("WITH due AS (SELECT connection_epoch FROM ws_connections
        WHERE connection_epoch = $1 AND kick_requested_at IS NULL
          AND ((state = 'pending' AND pending_expires_at <= statement_timestamp()) OR authority_expires_at <= statement_timestamp())
        FOR UPDATE SKIP LOCKED)
        UPDATE ws_connections c SET kick_requested_at = statement_timestamp(), kick_retry_at = statement_timestamp()
        FROM due WHERE c.connection_epoch = due.connection_epoch")
        .bind(row.connection_epoch).execute(&mut *tx).await?.rows_affected();
    if count == 0 {
        tx.rollback().await?;
        return Ok(None);
    }
    let transition = before.changes(&mut tx).await?;
    tx.commit().await?;
    Ok(Some(transition))
}

async fn lock_expiration_authority(
    db: &mut PgConnection,
    key: presence::Key,
) -> sqlx::Result<bool> {
    if !try_lock_accounts(db, &[key.account]).await? {
        return Ok(false);
    }
    let scope = WorkspaceScope {
        organization_id: key.organization_id,
        workspace_id: key.workspace_id,
    };
    match try_lock_workspace(db, scope).await {
        Ok(locked) => Ok(locked),
        Err(AuthorityError::Denied) => Ok(false),
        Err(AuthorityError::Database(error)) => Err(error),
        Err(error) => Err(sqlx::Error::Protocol(error.to_string())),
    }
}

async fn finish(
    attempts: impl futures_util::Stream<Item = Result<(), sqlx::Error>>,
) -> Result<(), sqlx::Error> {
    // Complete all claimed attempts, even when one result cannot be persisted. Its lease
    // becomes the recovery deadline; the caller will also arm a fallback on failure.
    attempts
        .fold(Ok(()), |outcome, result| async { outcome.and(result) })
        .await
}

async fn settle_kick(
    pool: &PgPool,
    gateway: &GatewayClient,
    row: CarrierRow,
) -> Result<(), sqlx::Error> {
    let result = gateway.kick(&row.gateway_url, &row.wire()).await;
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL lock_timeout = '50ms'")
        .execute(&mut *tx)
        .await?;
    if result == Attempt::Retry {
        sqlx::query("UPDATE ws_connections SET kick_lease_until = NULL, kick_retry_at = statement_timestamp() + interval '30 seconds'
            WHERE (organization_id, workspace_id, connection_epoch, kick_lease_until) = ($1, $2, $3, $4)")
            .bind(row.organization_id).bind(row.workspace_id).bind(row.connection_epoch).bind(row.kick_lease_until).execute(&mut *tx).await?;
    } else {
        // A leased kick is already outside the online set; reaping cannot publish a second edge.
        sqlx::query("DELETE FROM ws_connections WHERE (organization_id, workspace_id, connection_epoch, kick_lease_until) = ($1, $2, $3, $4)")
            .bind(row.organization_id).bind(row.workspace_id).bind(row.connection_epoch).bind(row.kick_lease_until).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct BindingAttempt {
    organization_id: Uuid,
    id: Uuid,
    binding_version: i64,
    binding_lease_until: OffsetDateTime,
}

async fn settle_binding(
    pool: &PgPool,
    gateway: &GatewayClient,
    binding: BindingAttempt,
) -> Result<(), sqlx::Error> {
    let carrier: Option<CarrierRow> = sqlx::query_as(
        "SELECT c.* FROM ws_connections c JOIN machines m
        ON (c.organization_id, c.machine_id) = (m.organization_id, m.id)
        WHERE (m.organization_id, m.id, m.binding_lease_until) = ($1, $2, $3)
        AND m.retired_at IS NULL AND m.binding_version > m.acked_binding_version AND c.kind = 'machine' AND c.state = 'open'
        AND c.credential_version = m.credential_version AND c.kick_requested_at IS NULL
        ORDER BY c.connection_epoch DESC LIMIT 1",
    )
    .bind(binding.organization_id)
    .bind(binding.id)
    .bind(binding.binding_lease_until)
    .fetch_optional(pool)
    .await?;
    if let Some(carrier) = carrier {
        let result = gateway
            .push(
                &carrier.gateway_url,
                GatewayPushRequest::Machine {
                    workspace_id: carrier.workspace_id.to_string(),
                    machine_id: binding.id.to_string(),
                    epoch: carrier.connection_epoch,
                    frame: GatewayMachineFrame::BindingsChanged {
                        binding_version: binding.binding_version,
                    },
                },
            )
            .await;
        if result == Attempt::Gone {
            // A concurrent revocation owns its own kick; never delete it or a new epoch here.
            sqlx::query("DELETE FROM ws_connections WHERE (organization_id, workspace_id, machine_id, connection_epoch) = ($1, $2, $3, $4)
                AND kick_requested_at IS NULL")
                .bind(carrier.organization_id).bind(carrier.workspace_id).bind(binding.id).bind(carrier.connection_epoch).execute(pool).await?;
        }
    }
    // Release the lease and calculate retry together. Serialize with a simultaneous ws_open,
    // binding mutation or ACK so new versions/carriers do not inherit an abandoned retry time.
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL lock_timeout = '50ms'")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT id FROM machines WHERE (organization_id, id) = ($1, $2) FOR UPDATE")
        .bind(binding.organization_id)
        .bind(binding.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE machines m SET binding_lease_until = NULL, binding_retry_at = CASE
        WHEN binding_version <= acked_binding_version OR NOT EXISTS (SELECT 1 FROM ws_connections c
            WHERE (c.organization_id, c.machine_id, c.credential_version) = (m.organization_id, m.id, m.credential_version)
            AND c.kind = 'machine' AND c.state = 'open' AND c.kick_requested_at IS NULL) THEN NULL
        WHEN binding_version > $4 THEN statement_timestamp()
        ELSE statement_timestamp() + (CASE binding_retry_count
            WHEN 0 THEN 30 WHEN 1 THEN 60 WHEN 2 THEN 180 WHEN 3 THEN 300 ELSE 900 END) * interval '1 second' END,
        binding_retry_count=CASE WHEN binding_version=$4 AND binding_version>acked_binding_version
            THEN least(binding_retry_count+1,5) ELSE binding_retry_count END
        WHERE (organization_id, id, binding_lease_until) = ($1, $2, $3)")
        .bind(binding.organization_id).bind(binding.id).bind(binding.binding_lease_until).bind(binding.binding_version)
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
