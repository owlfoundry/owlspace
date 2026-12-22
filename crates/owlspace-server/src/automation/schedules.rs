use serde::Serialize;
use sqlx::{AssertSqlSafe, PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    auth::AuthService,
    authority::{AutomationLimits, WorkspaceAction, WorkspaceScope},
};

use super::calendar::{Calendar, Timing, utc_micros};
use super::{
    Anchor, AutomationError, Caller, Change, Config, Current, Mutation, MutationResult, Resource,
    Result, Revision, State, Write, authorize, mutate, mutate_in,
};

#[derive(Debug, Clone, Serialize)]
pub struct ScheduleFields {
    pub name: String,
    pub timing: Timing,
    pub timezone: String,
    pub prompt: String,
    pub board_id: Option<Uuid>,
    pub card_id: Option<Uuid>,
    pub target_agent_ids: Vec<Uuid>,
    pub failure_limit: i32,
}

#[derive(Debug, sqlx::FromRow)]
pub struct Schedule {
    pub id: Uuid,
    pub revision: i64,
    pub name: String,
    pub state: State,
    pub kind: String,
    pub once_at: Option<OffsetDateTime>,
    pub interval_seconds: Option<i64>,
    pub interval_origin: Option<OffsetDateTime>,
    pub cron_expr: Option<String>,
    pub timezone: String,
    pub prompt: String,
    pub board_id: Option<Uuid>,
    pub card_id: Option<Uuid>,
    pub target_agent_ids: Vec<Uuid>,
    pub next_run_at: Option<OffsetDateTime>,
    pub(crate) retry_at: Option<OffsetDateTime>,
    pub consecutive_failures: i32,
    pub failure_limit: i32,
    pub authorizer_account_id: Option<Uuid>,
    pub authorizer_principal_id: Option<Uuid>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub deleted_at: Option<OffsetDateTime>,
}

impl Schedule {
    fn anchor(&self) -> Anchor {
        Anchor {
            board: self.board_id,
            card: self.card_id,
            column: None,
        }
    }

    pub(crate) fn timing(&self) -> Timing {
        match self.kind.as_str() {
            "once" => Timing::Once {
                once_at: self.once_at.expect("once kind has once_at"),
            },
            "interval" => Timing::Interval {
                interval_seconds: self
                    .interval_seconds
                    .expect("interval kind has interval_seconds"),
            },
            "cron" => Timing::Cron {
                cron_expr: self.cron_expr.clone().expect("cron kind has cron_expr"),
            },
            _ => unreachable!("schedule kind is checked by PostgreSQL"),
        }
    }
}

#[derive(Debug, sqlx::FromRow)]
pub struct ScheduleRun {
    pub id: Uuid,
    pub schedule_id: Uuid,
    pub schedule_revision: i64,
    pub scheduled_for: OffsetDateTime,
    pub state: String,
    pub selected_agent_id: Option<Uuid>,
    pub prompt: String,
    pub board_id: Option<Uuid>,
    pub card_id: Option<Uuid>,
    pub authorizer_account_id: Option<Uuid>,
    pub authorizer_principal_id: Option<Uuid>,
    pub correlation_id: Uuid,
    pub reason: Option<String>,
    pub retry_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    pub terminal_at: Option<OffsetDateTime>,
}

pub struct Schedules<'a>(&'a AuthService);

/// Committed audit and invalidation effects of an in-transaction pause.
#[must_use = "publish schedule pause effects only after the transaction commits"]
pub struct SchedulePause {
    scope: WorkspaceScope,
    result: MutationResult,
}

impl SchedulePause {
    #[must_use]
    pub const fn revision(&self) -> Revision {
        self.result.revision
    }

    /// Publish the replay invalidation after the caller commits the transaction.
    pub fn publish(self, auth: &AuthService) {
        self.result.publish(auth, self.scope, true);
    }
}

impl<'a> Schedules<'a> {
    #[must_use]
    pub const fn new(auth: &'a AuthService) -> Self {
        Self(auth)
    }

    /// List visible, non-deleted schedule configurations.
    ///
    /// # Errors
    /// Returns an authorization or database error.
    pub async fn list(&self, scope: WorkspaceScope, caller: Caller<'_>) -> Result<Vec<Schedule>> {
        let mut tx = self.0.begin_read().await?;
        authorize(self.0, &mut tx, scope, caller, WorkspaceAction::Read).await?;
        Self::list_snapshot(&mut tx, scope).await
    }

    pub(crate) async fn list_snapshot(
        db: &mut PgConnection,
        scope: WorkspaceScope,
    ) -> Result<Vec<Schedule>> {
        let mut visible = Vec::new();
        for row in rows(db, scope, None).await? {
            if row.state != State::Deleted && row.anchor().visible(db, scope).await? {
                visible.push(row);
            }
        }
        Ok(visible)
    }

    /// Read a visible, non-deleted configuration.
    ///
    /// # Errors
    /// Returns not found for missing, deleted, or hidden schedules, or an admission error.
    pub async fn get(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        id: Uuid,
    ) -> Result<Schedule> {
        let mut tx = self.0.begin_read().await?;
        authorize(self.0, &mut tx, scope, caller, WorkspaceAction::Read).await?;
        let row = visible_schedule(&mut tx, scope, id).await?;
        if row.state == State::Deleted {
            return Err(AutomationError::NotFound);
        }
        Ok(row)
    }

    /// Create a schedule, returning the original revision on an idempotent retry.
    ///
    /// # Errors
    /// Rejects invalid timing, hidden anchors, denied authority, or exceeded policy.
    pub async fn create(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        fields: &ScheduleFields,
        key: &str,
    ) -> Result<Revision> {
        mutate::<Self>(
            self.0,
            scope,
            caller,
            Mutation {
                change: Change::Create,
                fence: None,
                fields: Some(fields),
                key,
            },
        )
        .await
    }

    /// Replace fields at the expected revision, preserving the schedule's state.
    ///
    /// # Errors
    /// Rejects stale revisions, invalid fields, hidden anchors, or denied authority.
    pub async fn update(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        expected: Revision,
        fields: &ScheduleFields,
        key: &str,
    ) -> Result<Revision> {
        mutate::<Self>(
            self.0,
            scope,
            caller,
            Mutation {
                change: Change::Update,
                fence: Some(expected),
                fields: Some(fields),
                key,
            },
        )
        .await
    }

    /// Pause the schedule and supersede its unclaimed runs.
    ///
    /// # Errors
    /// Rejects stale revisions, invalid state transitions, or denied authority.
    pub async fn pause(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        expected: Revision,
        key: &str,
    ) -> Result<Revision> {
        self.transition(scope, caller, expected, key, Change::Pause)
            .await
    }

    /// Pause in a caller-owned transaction, with the same authority, audit, revision,
    /// and pending-run supersession as [`Self::pause`]. Call before taking Workspace
    /// locks for other operations so this operation can lock all affected accounts.
    ///
    /// # Errors
    /// Rejects stale revisions, invalid state transitions, or denied authority.
    pub async fn pause_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        expected: Revision,
        key: &str,
    ) -> Result<SchedulePause> {
        let result = mutate_in::<Self>(
            self.0,
            tx,
            scope,
            caller,
            Mutation {
                change: Change::Pause,
                fence: Some(expected),
                fields: None,
                key,
            },
        )
        .await?;
        Ok(SchedulePause { scope, result })
    }

    /// Resume a paused schedule and calculate a new deadline.
    ///
    /// # Errors
    /// Rejects stale revisions, completed schedules, denied authority, or exceeded policy.
    pub async fn resume(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        expected: Revision,
        key: &str,
    ) -> Result<Revision> {
        self.transition(scope, caller, expected, key, Change::Resume)
            .await
    }

    /// Tombstone the schedule, preserving run history.
    ///
    /// # Errors
    /// Rejects stale revisions, hidden schedules, or denied authority.
    pub async fn delete(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        expected: Revision,
        key: &str,
    ) -> Result<Revision> {
        self.transition(scope, caller, expected, key, Change::Delete)
            .await
    }

    async fn transition(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        expected: Revision,
        key: &str,
        change: Change,
    ) -> Result<Revision> {
        mutate::<Self>(
            self.0,
            scope,
            caller,
            Mutation {
                change,
                fence: Some(expected),
                fields: None,
                key,
            },
        )
        .await
    }

    /// List visible run snapshots, including history of a deleted schedule.
    ///
    /// # Errors
    /// Returns not found for a missing or hidden configuration, or an admission error.
    pub async fn list_runs(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        schedule_id: Uuid,
        query: &owlspace_types::automation::RunHistoryQuery,
    ) -> Result<super::RunPage<ScheduleRun>> {
        let window = super::RunWindow::from_query(query)?;
        let runs = self
            .runs(scope, caller, Some(schedule_id), None, window)
            .await?;
        Ok(window.page(runs, |row| (row.created_at, row.id)))
    }

    /// Read a scoped run with its historical input and outcome.
    ///
    /// # Errors
    /// Returns not found for missing or hidden runs, or an admission error.
    pub async fn get_run(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        schedule_id: Uuid,
        run_id: Uuid,
    ) -> Result<ScheduleRun> {
        self.runs(
            scope,
            caller,
            Some(schedule_id),
            Some(run_id),
            super::RunWindow::SINGLE,
        )
        .await?
        .pop()
        .ok_or(AutomationError::NotFound)
    }

    pub(crate) async fn run_by_id(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        run: Uuid,
    ) -> Result<ScheduleRun> {
        self.runs(scope, caller, None, Some(run), super::RunWindow::SINGLE)
            .await?
            .pop()
            .ok_or(AutomationError::NotFound)
    }

    async fn runs(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        schedule_id: Option<Uuid>,
        run_id: Option<Uuid>,
        window: super::RunWindow,
    ) -> Result<Vec<ScheduleRun>> {
        let mut tx = if let Caller::Managed(managed) = caller {
            managed.begin_read(self.0, scope).await?
        } else {
            self.0.begin_read().await?
        };
        authorize(self.0, &mut tx, scope, caller, WorkspaceAction::Read).await?;
        if let Some(id) = schedule_id {
            visible_schedule(&mut tx, scope, id).await?;
        }
        super::visible_runs(
            &mut tx,
            scope,
            Resource::Schedule,
            schedule_id,
            run_id,
            window,
        )
        .await
    }
}

async fn visible_schedule(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Uuid,
) -> Result<Schedule> {
    let row = Schedules::load(db, scope, id)
        .await?
        .ok_or(AutomationError::NotFound)?;
    if !row.anchor().visible(db, scope).await? {
        return Err(AutomationError::NotFound);
    }
    Ok(row)
}

async fn rows(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Option<Uuid>,
) -> Result<Vec<Schedule>> {
    Ok(sqlx::query_as("SELECT s.*, ARRAY(SELECT t.agent_id FROM schedule_targets t
        WHERE (t.organization_id, t.workspace_id, t.schedule_id) = (s.organization_id, s.workspace_id, s.id)
        ORDER BY t.position) AS target_agent_ids FROM schedules s
        WHERE (s.organization_id, s.workspace_id) = ($1, $2) AND ($3::uuid IS NULL OR s.id = $3)
        ORDER BY s.created_at, s.id")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_all(db).await?)
}

pub(super) struct ScheduleTiming {
    kind: &'static str,
    once_at: Option<OffsetDateTime>,
    interval_seconds: Option<i64>,
    interval_origin: Option<OffsetDateTime>,
    cron_expr: Option<String>,
    next_run_at: Option<OffsetDateTime>,
}

impl Config for Schedules<'_> {
    const RESOURCE: Resource = Resource::Schedule;
    type Fields = ScheduleFields;
    type Row = Schedule;
    type Validated = Option<ScheduleTiming>;

    fn current(row: &Schedule) -> Current<'_> {
        Current {
            revision: row.revision,
            state: row.state,
            anchor: row.anchor(),
            targets: &row.target_agent_ids,
            authorizer_account: row.authorizer_account_id,
            authorizer_principal: row.authorizer_principal_id,
        }
    }

    fn requested(fields: &ScheduleFields) -> (Anchor, &[Uuid]) {
        (
            Anchor {
                board: fields.board_id,
                card: fields.card_id,
                column: None,
            },
            &fields.target_agent_ids,
        )
    }

    fn validate(
        fields: Option<&ScheduleFields>,
        old: Option<&Schedule>,
        change: Change,
        limits: AutomationLimits,
        now: OffsetDateTime,
    ) -> Result<Self::Validated> {
        if matches!(change, Change::Pause | Change::Delete) {
            return Ok(None);
        }
        let (timing, timezone) = if let Some(fields) = fields {
            if fields.name.trim().is_empty() {
                return Err(AutomationError::Invalid("schedule name must not be empty"));
            }
            if fields.failure_limit <= 0 {
                return Err(AutomationError::Invalid("failure_limit must be positive"));
            }
            if fields.board_id.is_some() && fields.card_id.is_some() {
                return Err(AutomationError::Invalid(
                    "supply at most one schedule anchor",
                ));
            }
            (fields.timing.clone(), fields.timezone.as_str())
        } else {
            let old = old.expect("a resumed schedule exists");
            (old.timing(), old.timezone.as_str())
        };
        let calendar = Calendar::new(&timing, timezone, 0)?;
        if let Timing::Interval { interval_seconds } = timing
            && interval_seconds.unsigned_abs() < limits.min_schedule_interval_seconds
        {
            return Err(AutomationError::QuotaExceeded {
                metric: "min_schedule_interval_seconds",
                limit: i64::try_from(limits.min_schedule_interval_seconds).unwrap_or(i64::MAX),
                current: interval_seconds,
                manage_url: None,
            });
        }
        let next_run_at =
            if change == Change::Update && old.is_some_and(|row| row.state == State::Paused) {
                None
            } else if let Timing::Once { once_at } = timing
                && change != Change::Resume
            {
                Some(utc_micros(once_at))
            } else {
                Some(calendar.next_on_enable(now)?)
            };
        let (kind, once_at, interval_seconds, interval_origin, cron_expr) = match timing {
            Timing::Once { once_at } => ("once", Some(utc_micros(once_at)), None, None, None),
            Timing::Interval { interval_seconds } => {
                ("interval", None, Some(interval_seconds), Some(now), None)
            }
            Timing::Cron { cron_expr } => ("cron", None, None, None, Some(cron_expr)),
        };
        Ok(Some(ScheduleTiming {
            kind,
            once_at,
            interval_seconds,
            interval_origin,
            cron_expr,
            next_run_at,
        }))
    }

    fn changed_fields(
        fields: Option<&ScheduleFields>,
        old: Option<&Schedule>,
        change: Change,
    ) -> Vec<&'static str> {
        let Some(fields) = fields else {
            return match change {
                Change::Resume if old.is_some_and(|row| row.kind == "interval") => vec![
                    "state",
                    "interval_origin",
                    "next_run_at",
                    "consecutive_failures",
                    "authorizer",
                ],
                Change::Resume => {
                    vec!["state", "next_run_at", "consecutive_failures", "authorizer"]
                }
                Change::Delete => vec!["state", "next_run_at", "deleted_at", "authorizer"],
                _ => vec!["state", "next_run_at", "authorizer"],
            };
        };
        let Some(old) = old else {
            return vec![
                "name",
                "timing",
                "timezone",
                "prompt",
                "board_id",
                "card_id",
                "target_agent_ids",
                "failure_limit",
                "state",
                "next_run_at",
                "authorizer",
            ];
        };
        let mut changed = vec!["authorizer"];
        for (field, differs) in [
            ("name", fields.name.trim() != old.name),
            ("timing", fields.timing != old.timing()),
            ("timezone", fields.timezone != old.timezone),
            ("prompt", fields.prompt != old.prompt),
            ("board_id", fields.board_id != old.board_id),
            ("card_id", fields.card_id != old.card_id),
            (
                "target_agent_ids",
                fields.target_agent_ids != old.target_agent_ids,
            ),
            ("failure_limit", fields.failure_limit != old.failure_limit),
            (
                "interval_origin",
                matches!(fields.timing, Timing::Interval { .. }) || old.interval_origin.is_some(),
            ),
            ("next_run_at", old.state == State::Active),
        ] {
            if differs {
                changed.push(field);
            }
        }
        changed
    }

    async fn load(
        db: &mut PgConnection,
        scope: WorkspaceScope,
        id: Uuid,
    ) -> Result<Option<Schedule>> {
        Ok(rows(db, scope, Some(id)).await?.pop())
    }

    async fn write(
        db: &mut PgConnection,
        scope: WorkspaceScope,
        write: Write<'_, Self>,
    ) -> Result<Revision> {
        let Write {
            mutation,
            validated,
            state,
            actor,
            now,
        } = write;
        let (account, principal) = actor.authorizer_ids();
        if let (Some(fields), Some(timing)) = (mutation.fields, validated.as_ref()) {
            let id = mutation.fence.map_or_else(Uuid::new_v4, |fence| fence.id);
            let query = if mutation.change == Change::Create {
                "INSERT INTO schedules (organization_id, workspace_id, id, name, state, kind, once_at, interval_seconds,
                interval_origin, cron_expr, timezone, prompt, board_id, card_id, next_run_at, failure_limit,
                authorizer_account_id, authorizer_principal_id, created_at, updated_at)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $19)
                RETURNING id, revision"
            } else {
                "UPDATE schedules SET name = $4, state = $5, kind = $6, once_at = $7, interval_seconds = $8,
                interval_origin = $9, cron_expr = $10, timezone = $11, prompt = $12, board_id = $13, card_id = $14,
                next_run_at = $15, retry_at = NULL, failure_limit = $16, authorizer_account_id = $17, authorizer_principal_id = $18,
                updated_at = $19, revision = revision + 1
                WHERE (organization_id, workspace_id, id, revision) = ($1, $2, $3, $20) RETURNING id, revision"
            };
            let query = sqlx::query_as(AssertSqlSafe(query))
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(id)
                .bind(fields.name.trim())
                .bind(state)
                .bind(timing.kind)
                .bind(timing.once_at)
                .bind(timing.interval_seconds)
                .bind(timing.interval_origin)
                .bind(&timing.cron_expr)
                .bind(&fields.timezone)
                .bind(&fields.prompt)
                .bind(fields.board_id)
                .bind(fields.card_id)
                .bind(timing.next_run_at)
                .bind(fields.failure_limit)
                .bind(account)
                .bind(principal)
                .bind(now);
            let query = if let Some(fence) = mutation.fence {
                query.bind(fence.revision)
            } else {
                query
            };
            return Ok(query.fetch_one(db).await?);
        }
        let fence = mutation.fence.expect("transition has a revision fence");
        Ok(sqlx::query_as("UPDATE schedules SET state = $4, updated_at = $5, revision = revision + 1,
            deleted_at = CASE WHEN $4 = 'deleted' THEN $5 END, next_run_at = $6, retry_at = NULL,
            interval_origin = COALESCE($7, interval_origin), authorizer_account_id = $8, authorizer_principal_id = $9,
            consecutive_failures = CASE WHEN $4 = 'active' THEN 0 ELSE consecutive_failures END
            WHERE (organization_id, workspace_id, id, revision) = ($1, $2, $3, $10) RETURNING id, revision")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(fence.id).bind(state).bind(now)
            .bind(validated.as_ref().and_then(|timing| timing.next_run_at))
            .bind(validated.as_ref().and_then(|timing| timing.interval_origin)).bind(account).bind(principal).bind(fence.revision)
            .fetch_one(db).await?)
    }
}
