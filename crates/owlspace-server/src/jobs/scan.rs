//! Index-ordered due queue scans. The cursor is a fairness hint, never a claim.

use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
};

use futures_util::{StreamExt as _, stream};
use sqlx::{AssertSqlSafe, FromRow, PgPool, Row, postgres::PgRow};
use time::OffsetDateTime;
use tokio::time::Instant;
use uuid::Uuid;

#[derive(Clone, Copy)]
pub(crate) enum Queue {
    Dispatch,
    Status,
    Schedule,
    Trigger,
    FileIntent,
    FileBlob,
    FileRetirement,
    CarrierExpiry,
    Notifications { push: bool, webhook: bool },
}

impl Queue {
    const fn table(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Dispatch => (
                "deliveries",
                "dispatch_due_at",
                "dispatch_due_at IS NOT NULL",
            ),
            Self::Status => (
                "deliveries",
                "status_dirty_at",
                "status_dirty_generation > status_notified_generation",
            ),
            Self::Schedule => (
                "schedules",
                "COALESCE(retry_at, next_run_at)",
                "state = 'active'",
            ),
            Self::Trigger => (
                "trigger_runs",
                "COALESCE(retry_at, created_at)",
                "state = 'pending_selection'",
            ),
            Self::FileIntent => (
                "(SELECT intent_id AS id,organization_id,workspace_id,owner_account_id,expires_at,status FROM upload_intents) i",
                "expires_at",
                "status IN ('pending','publishing')",
            ),
            Self::FileBlob => ("blob_gc_jobs", "GREATEST(not_before,lease_until)", "true"),
            Self::FileRetirement => (
                "(SELECT organization_id,id AS workspace_id,id,deleted_at FROM workspaces
                  WHERE status='deleted' AND files_retired_at IS NULL) retirement",
                "deleted_at",
                "true",
            ),
            Self::CarrierExpiry => (
                // The existing cursor stores its final tiebreaker as a UUID.
                // The global carrier epoch maps losslessly to the low 64 bits.
                "(SELECT organization_id,workspace_id,account_id,connection_epoch,
                    lpad(to_hex(connection_epoch),32,'0')::uuid AS id,
                    LEAST(CASE WHEN state='pending' THEN pending_expires_at END,authority_expires_at) AS expires_at
                  FROM ws_connections WHERE kick_requested_at IS NULL AND (state='pending' OR authority_expires_at IS NOT NULL)) carriers",
                "expires_at",
                "true",
            ),
            Self::Notifications { push, webhook } => (
                "(SELECT organization_id,workspace_id,id,account_id,subscription_id,webhook_id,kind,retry_at AS deadline
                  FROM notification_deliveries WHERE state='pending'
                  UNION ALL SELECT organization_id,workspace_id,id,account_id,subscription_id,webhook_id,kind,lease_until
                  FROM notification_deliveries WHERE state='sending') notifications",
                "deadline",
                match (push, webhook) {
                    (true, true) => "true",
                    (true, false) => "kind='push'",
                    (false, true) => "kind='webhook'",
                    (false, false) => "false",
                },
            ),
        }
    }

    const fn workspace_order(self) -> &'static str {
        match self {
            Self::FileIntent | Self::FileBlob => "coalesce(workspace_id, organization_id)",
            _ => "workspace_id",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Dispatch => "dispatch",
            Self::Status => "status",
            Self::Schedule => "schedule",
            Self::Trigger => "trigger",
            Self::FileIntent => "file-intent",
            Self::FileBlob => "file-blob",
            Self::FileRetirement => "file-retirement",
            Self::CarrierExpiry => "carrier-expiry",
            Self::Notifications { .. } => "notifications",
        }
    }

    /// Only this queue's overdue minimum is deferred; preserve an earlier future
    /// deadline and the independent minima of other queues.
    pub(crate) async fn wake(
        self,
        pool: &PgPool,
        sweep: &Sweep,
        backoffs: &QueueBackoffs,
    ) -> sqlx::Result<Option<OffsetDateTime>> {
        let retry_ms = backoffs.next(self, sweep);
        let (table, due, pending) = self.table();
        let query = format!(
            "WITH head AS (SELECT min({due}) AS due FROM {table} WHERE {pending})
            SELECT CASE WHEN $1::bigint > 0 AND due <= statement_timestamp() THEN least(
               statement_timestamp() + $1 * interval '1 millisecond',
               (SELECT min({due}) FROM {table} WHERE {pending} AND {due} > statement_timestamp())
            ) ELSE due END FROM head"
        );
        sqlx::query_scalar(AssertSqlSafe(query))
            .bind(retry_ms)
            .fetch_one(pool)
            .await
    }

    pub(crate) async fn scan<T, E, F, Fut>(
        self,
        pool: &PgPool,
        columns: &'static str,
        limit: u32,
        parallel: usize,
        deadline: Instant,
        run: F,
    ) -> Result<Sweep, E>
    where
        T: for<'a> sqlx::FromRow<'a, PgRow> + Clone + Send + Unpin,
        E: From<sqlx::Error>,
        F: Fn(T) -> Fut,
        Fut: Future<Output = Result<Attempt, E>>,
    {
        let mut scan = Scan::open(pool, self).await?;
        let mut sweep = Sweep::default();
        let mut admitted = 0;
        let mut budget = limit.saturating_add(32);
        let mut busy = VecDeque::new();
        while admitted < limit && budget > 0 && Instant::now() < deadline {
            let size = (limit - admitted).min(budget);
            let batch = scan.page::<T>(pool, columns, size).await?;
            if batch.is_empty() {
                break;
            }
            let mut results = stream::iter(batch)
                .take_while(|_| std::future::ready(Instant::now() < deadline))
                .map(|(key, row)| {
                    scan.advance(key);
                    budget -= 1;
                    let result = run(row.clone());
                    async move { result.await.map(|attempt| (row, attempt)) }
                })
                .buffer_unordered(parallel);
            while let Some(result) = results.next().await {
                let (row, attempt) = result?;
                match attempt {
                    Attempt::Performed(count) => {
                        admitted += 1;
                        sweep.processed += count;
                    }
                    Attempt::Busy => busy.push_back(row),
                    Attempt::Stale => (),
                }
            }
        }
        // Same-tick settlements can briefly hold a fence after admission releases
        // its lane. Revisit a busy candidate once after useful work completes,
        // without walking a wholly busy queue twice or increasing the scan budget.
        if admitted > 0 {
            while admitted < limit && budget > 0 && Instant::now() < deadline {
                let Some(row) = busy.pop_front() else { break };
                budget -= 1;
                match Box::pin(run(row)).await? {
                    Attempt::Performed(count) => {
                        admitted += 1;
                        sweep.processed += count;
                    }
                    Attempt::Busy => sweep.busy = true,
                    Attempt::Stale => (),
                }
            }
        }
        sweep.busy |= !busy.is_empty();
        scan.save(pool, sweep.busy).await?;
        Ok(sweep)
    }
}

pub(crate) enum Attempt {
    Performed(u64),
    Busy,
    Stale,
}

#[derive(Default)]
pub(crate) struct Sweep {
    pub processed: u64,
    pub busy: bool,
}

impl Sweep {
    pub(crate) const fn back_off(&self) -> bool {
        self.busy && self.processed == 0
    }
}

/// Consecutive zero-progress sweeps for each queue on this Core.
#[derive(Default)]
pub(crate) struct QueueBackoffs(Mutex<HashMap<&'static str, usize>>);

impl QueueBackoffs {
    fn next(&self, queue: Queue, sweep: &Sweep) -> i64 {
        self.next_for(queue.name(), sweep)
    }

    pub(crate) fn next_for(&self, queue: &'static str, sweep: &Sweep) -> i64 {
        const DELAYS_MS: [i64; 6] = [500, 1_000, 2_000, 4_000, 8_000, 15_000];
        let mut counters = self.0.lock().expect("queue backoff counters");
        if !sweep.back_off() {
            counters.remove(queue);
            return 0;
        }
        let index = counters.entry(queue).or_default();
        let delay = DELAYS_MS[*index];
        *index = (*index + 1).min(DELAYS_MS.len() - 1);
        delay
    }
}

#[derive(Clone, Copy, sqlx::FromRow)]
pub(crate) struct Position {
    due_at: OffsetDateTime,
    organization_id: Uuid,
    #[sqlx(rename = "cursor_workspace_id")]
    workspace_id: Uuid,
    id: Uuid,
}

pub(crate) struct Scan {
    queue: Queue,
    generation: i64,
    cutoff: OffsetDateTime,
    pass_cutoff: Option<OffsetDateTime>,
    start: Option<Position>,
    after: Option<Position>,
    last: Option<Position>,
    wrapped: bool,
}

impl Scan {
    pub(crate) async fn open(pool: &PgPool, queue: Queue) -> sqlx::Result<Self> {
        let row = sqlx::query(
            "SELECT *,workspace_id AS cursor_workspace_id,statement_timestamp() AS cutoff FROM due_scan_cursors WHERE queue=$1",
        )
        .bind(queue.name())
        .fetch_one(pool)
        .await?;
        let start = if row
            .try_get::<Option<OffsetDateTime>, _>("due_at")?
            .is_some()
        {
            Some(Position::from_row(&row)?)
        } else {
            None
        };
        Ok(Self {
            queue,
            generation: row.try_get("generation")?,
            cutoff: row.try_get("cutoff")?,
            pass_cutoff: row.try_get("pass_cutoff")?,
            start,
            after: start,
            last: None,
            wrapped: false,
        })
    }

    pub(crate) async fn page<T>(
        &mut self,
        pool: &PgPool,
        columns: &'static str,
        limit: u32,
    ) -> sqlx::Result<Vec<(Position, T)>>
    where
        T: for<'a> sqlx::FromRow<'a, PgRow> + Send + Unpin,
    {
        loop {
            let (table, due, pending) = self.queue.table();
            let ceiling = self.start.filter(|_| self.wrapped);
            let workspace_order = self.queue.workspace_order();
            let key = format!("({due},organization_id,{workspace_order},id)");
            let lower = self.after.map(|_| format!("AND {key} > ($3,$4,$5,$6)"));
            let upper = ceiling.map(|_| {
                let args = if lower.is_some() {
                    "$7,$8,$9,$10"
                } else {
                    "$3,$4,$5,$6"
                };
                format!("AND {key} <= ({args})")
            });
            let query = format!(
                "SELECT {due} AS due_at,organization_id,workspace_id,{workspace_order} AS cursor_workspace_id,id{columns}
                FROM {table} WHERE {pending} AND {due} <= $1 {} {}
                ORDER BY {due},organization_id,{workspace_order},id LIMIT $2",
                lower.as_deref().unwrap_or_default(),
                upper.as_deref().unwrap_or_default()
            );
            // Freeze the forward scan's horizon so new arrivals cannot postpone wrap.
            let cutoff = if self.wrapped {
                self.cutoff
            } else {
                self.pass_cutoff.unwrap_or(self.cutoff).min(self.cutoff)
            };
            let mut query = sqlx::query(AssertSqlSafe(query))
                .bind(cutoff)
                .bind(i64::from(limit));
            for key in self.after.into_iter().chain(ceiling) {
                query = query
                    .bind(key.due_at)
                    .bind(key.organization_id)
                    .bind(key.workspace_id)
                    .bind(key.id);
            }
            let rows = query.fetch_all(pool).await?;
            if !rows.is_empty() || self.wrapped || self.start.is_none() {
                return rows
                    .into_iter()
                    .map(|r| Ok((Position::from_row(&r)?, T::from_row(&r)?)))
                    .collect();
            }
            self.wrapped = true;
            self.after = None;
        }
    }

    pub(crate) fn advance(&mut self, key: Position) {
        self.last = Some(key);
        self.after = Some(key);
    }

    pub(crate) async fn save(&self, pool: &PgPool, busy: bool) -> sqlx::Result<()> {
        // Healthy queues always start at the oldest item. After contention,
        // preserve the actual attempted prefix so replacement replicas can cross it.
        if !busy && self.start.is_none() {
            return Ok(());
        }
        let last = if self.wrapped && !busy {
            None
        } else {
            self.last
        };
        let pass_cutoff = last.map(|_| {
            if self.wrapped {
                self.cutoff
            } else {
                self.pass_cutoff.unwrap_or(self.cutoff)
            }
        });
        sqlx::query(
            "UPDATE due_scan_cursors SET due_at=$3, organization_id=$4,workspace_id=$5,id=$6,
              pass_cutoff=$7,generation=generation+1 WHERE queue=$1 AND generation=$2",
        )
        .bind(self.queue.name())
        .bind(self.generation)
        .bind(last.map(|k| k.due_at))
        .bind(last.map(|k| k.organization_id))
        .bind(last.map(|k| k.workspace_id))
        .bind(last.map(|k| k.id))
        .bind(pass_cutoff)
        .execute(pool)
        .await?;
        Ok(())
    }
}

#[test]
fn busy_queue_backoff_is_local_to_one_queue_and_resets_with_progress() {
    let backoffs = QueueBackoffs::default();
    let locked = Sweep {
        processed: 0,
        busy: true,
    };
    for delay in [500, 1000, 2000, 4000, 8000, 15000, 15000] {
        assert_eq!(backoffs.next(Queue::Dispatch, &locked), delay);
    }
    assert_eq!(backoffs.next(Queue::Status, &locked), 500);
    assert_eq!(
        backoffs.next(
            Queue::Dispatch,
            &Sweep {
                processed: 1,
                busy: true
            }
        ),
        0
    );
    assert_eq!(backoffs.next(Queue::Dispatch, &locked), 500);
    assert_eq!(backoffs.next(Queue::Status, &Sweep::default()), 0);
    assert_eq!(backoffs.next(Queue::Status, &locked), 500);
}
