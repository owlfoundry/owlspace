//! Workspace automation configuration and run-history domain services.

pub mod calendar;
pub(crate) mod match_events;
pub(crate) mod runner;
pub mod schedules;
pub mod triggers;

pub use crate::kanban::Caller;

use serde::Serialize;
use serde_json::json;
use sqlx::{Acquire, AssertSqlSafe, PgConnection, Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService},
    authority::{
        AuthorityError, AutomationLimits, DispatchAction, HumanCaller, InviteScope,
        WorkspaceAction, WorkspaceScope, lock_accounts, lock_workspace,
        records::{AuditActor, AuditOutcome, audit},
    },
    events::{self, WorkspaceEventInput},
    idempotency::{self, Idempotency},
};

/// Mark frozen automation due as part of the transaction that restores Organization writes.
/// The caller holds the exclusive Organization policy fence and records a committed wake
/// after committing if this returns `true`.
///
/// # Errors
/// Returns a persistence error; roll back the Organization change on failure.
pub async fn resume_write_suspended(
    tx: &mut Transaction<'_, Postgres>,
    organization_id: Uuid,
    now: OffsetDateTime,
) -> std::result::Result<bool, sqlx::Error> {
    let schedules = sqlx::query(
        "UPDATE schedules SET retry_at=$2, write_suspension_retry_at=NULL
        WHERE organization_id=$1 AND state='active' AND retry_at=write_suspension_retry_at",
    )
    .bind(organization_id)
    .bind(now)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    let triggers = sqlx::query("UPDATE trigger_runs SET retry_at=$2, write_suspension_retry_at=NULL
        WHERE organization_id=$1 AND state='pending_selection' AND retry_at=write_suspension_retry_at")
        .bind(organization_id).bind(now).execute(&mut **tx).await?.rows_affected();
    Ok(schedules != 0 || triggers != 0)
}

#[derive(Debug, thiserror::Error)]
pub enum AutomationError {
    #[error(transparent)]
    Authority(#[from] AuthorityError),
    #[error(transparent)]
    Credential(AuthError),
    #[error("automation resource not found")]
    NotFound,
    #[error("stale revision (current: {current})")]
    Revision { current: i64 },
    #[error("active automation limit reached")]
    QuotaExceeded {
        metric: &'static str,
        limit: i64,
        current: i64,
        manage_url: Option<String>,
    },
    #[error("{0}")]
    Invalid(&'static str),
    #[error(transparent)]
    Calendar(#[from] calendar::CalendarError),
    #[error("automation database operation failed")]
    Database(#[from] sqlx::Error),
}

impl AutomationError {
    pub(crate) fn quota_details(&self) -> Option<owlspace_types::auth::QuotaExceeded> {
        if let Self::QuotaExceeded {
            metric,
            limit,
            current,
            manage_url,
        } = self
        {
            Some(owlspace_types::auth::QuotaExceeded {
                scope: "workspace".into(),
                metric: (*metric).into(),
                limit: *limit,
                current: Some(*current),
                manage_url: manage_url.clone(),
            })
        } else {
            None
        }
    }
}

async fn rollback_automation_error(
    auth: &AuthService,
    mut tx: Tx<'_>,
    scope: WorkspaceScope,
    mut error: AutomationError,
) -> AutomationError {
    if let AutomationError::QuotaExceeded { manage_url, .. } = &mut error {
        match auth
            .authority()
            .limits(&mut tx, scope.organization_id)
            .await
        {
            Ok(limits) => *manage_url = limits.manage_url,
            Err(error) => tracing::warn!(%error, "failed to resolve quota management URL"),
        }
    }
    if let Err(rollback) = tx.rollback().await {
        tracing::warn!(%rollback, "failed to roll back automation operation");
    } else if let Some(quota) = error.quota_details() {
        auth.publish_usage(crate::UsageEvent::QuotaRejected {
            organization_id: scope.organization_id,
            workspace_id: Some(scope.workspace_id),
            quota,
        })
        .await;
    }
    error
}

impl From<AuthError> for AutomationError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::Authority(error) => error.into(),
            other => Self::Credential(other),
        }
    }
}

impl From<idempotency::Error> for AutomationError {
    fn from(error: idempotency::Error) -> Self {
        match error {
            idempotency::Error::Authority(error) => error.into(),
            idempotency::Error::Database(error) => error.into(),
            idempotency::Error::Invalid(reason) => Self::Invalid(reason),
        }
    }
}

type Result<T> = std::result::Result<T, AutomationError>;

type Tx<'a> = Transaction<'a, Postgres>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum State {
    Active,
    Paused,
    Completed,
    Deleted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Revision {
    pub id: Uuid,
    pub revision: i64,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Anchor {
    pub(crate) board: Option<Uuid>,
    pub(crate) card: Option<Uuid>,
    pub(crate) column: Option<Uuid>,
}

impl Anchor {
    pub(crate) async fn visible(
        self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
    ) -> std::result::Result<bool, sqlx::Error> {
        sqlx::query_scalar("SELECT
            ($4::uuid IS NOT NULL OR $3::uuid IS NULL OR EXISTS (SELECT 1 FROM boards b
                WHERE (b.organization_id, b.workspace_id, b.id) = ($1, $2, $3) AND b.archived_at IS NULL))
            AND ($4::uuid IS NULL OR EXISTS (SELECT 1 FROM cards c JOIN boards b
                ON (b.organization_id, b.workspace_id, b.id) = (c.organization_id, c.workspace_id, c.board_id)
                WHERE (c.organization_id, c.workspace_id, c.id) = ($1, $2, $4)
                    AND c.archived_at IS NULL AND b.archived_at IS NULL))
            AND ($5::uuid IS NULL OR EXISTS (SELECT 1 FROM columns c
                WHERE (c.organization_id, c.workspace_id, c.board_id, c.id) = ($1, $2, $3, $5)
                    AND c.archived_at IS NULL))")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(self.board).bind(self.card).bind(self.column)
            .fetch_one(db).await
    }
}

// `r` is the persisted configuration or run, `c` the current Card, and `b` its
// owning Board. A snapshot Board governs visibility only for Board-anchored rows.
pub(crate) const CARD_BOARD_JOINS: &str = "LEFT JOIN cards c
    ON (c.organization_id,c.workspace_id,c.id)=(r.organization_id,r.workspace_id,r.card_id)
    LEFT JOIN boards b ON (b.organization_id,b.workspace_id,b.id)=
        (r.organization_id,r.workspace_id,COALESCE(c.board_id,r.board_id))";
pub(crate) const CARD_BOARD_VISIBLE: &str =
    "(r.card_id IS NULL OR (c.id IS NOT NULL AND c.archived_at IS NULL))
    AND (COALESCE(c.board_id,r.board_id) IS NULL OR (b.id IS NOT NULL AND b.archived_at IS NULL))";

/// Visible runs and the continuation of this history query, if any.
pub struct RunPage<T> {
    pub runs: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Copy)]
struct RunWindow {
    limit: u32,
    before: Option<(OffsetDateTime, Uuid)>,
}

impl RunWindow {
    const SINGLE: Self = Self {
        limit: 1,
        before: None,
    };

    fn from_query(query: &owlspace_types::automation::RunHistoryQuery) -> Result<Self> {
        let limit = query.limit.unwrap_or(50);
        if !(1..=100).contains(&limit) {
            return Err(AutomationError::Invalid(
                "run history limit must be between 1 and 100",
            ));
        }
        let before = query.cursor.as_deref().map(|cursor| {
            let (micros, id) = cursor.split_once(':')?;
            let micros: i64 = micros.parse().ok()?;
            let at = OffsetDateTime::from_unix_timestamp_nanos(i128::from(micros) * 1_000).ok()?;
            Some((at, id.parse().ok()?))
        });
        let before = match before {
            Some(Some(key)) => Some(key),
            Some(None) => return Err(AutomationError::Invalid("invalid run history cursor")),
            None => None,
        };
        Ok(Self { limit, before })
    }

    fn page<T>(
        self,
        mut runs: Vec<T>,
        run_key: impl Fn(&T) -> (OffsetDateTime, Uuid),
    ) -> RunPage<T> {
        let next_cursor = if runs.len() > self.limit as usize {
            runs.pop();
            let (at, id) = run_key(runs.last().expect("nonzero page limit"));
            Some(format!("{}:{id}", at.unix_timestamp_nanos() / 1_000))
        } else {
            None
        };
        RunPage { runs, next_cursor }
    }
}

async fn visible_runs<T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> + Send + Unpin>(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    resource: Resource,
    config_id: Option<Uuid>,
    run_id: Option<Uuid>,
    window: RunWindow,
) -> Result<Vec<T>> {
    let (_, _, table, config_key) = resource.names();
    let (at, id) = window.before.unzip();
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        "SELECT r.* FROM {table} r {CARD_BOARD_JOINS}
        WHERE (r.organization_id,r.workspace_id)=($1,$2) AND {CARD_BOARD_VISIBLE}
            AND ($3::uuid IS NULL OR r.{config_key}=$3) AND ($4::uuid IS NULL OR r.id=$4)
            AND ($5::timestamptz IS NULL OR (r.created_at,r.id)<($5,$6))
        ORDER BY r.created_at DESC,r.id DESC LIMIT $7"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(config_id)
    .bind(run_id)
    .bind(at)
    .bind(id)
    .bind(i64::from(window.limit) + 1)
    .fetch_all(db)
    .await?)
}

#[derive(Clone, Copy)]
struct Actor {
    owner: Option<Uuid>,
    audit: AuditActor,
    // A Workspace-owned Agent acts on authority derived from its delivery, not a personal owner.
    managed_authorizer: Option<(Option<Uuid>, Option<Uuid>)>,
}

impl Actor {
    fn idempotency_ids(self) -> (Option<Uuid>, Option<Uuid>) {
        match self.audit {
            AuditActor::Human(_) => (self.owner, None),
            _ => self.audit.ids(),
        }
    }

    fn authorizer_ids(self) -> (Option<Uuid>, Option<Uuid>) {
        self.managed_authorizer.unwrap_or_else(|| self.audit.ids())
    }
}

async fn authorize(
    auth: &AuthService,
    tx: &mut Tx<'_>,
    scope: WorkspaceScope,
    caller: Caller<'_>,
    action: WorkspaceAction,
) -> Result<Actor> {
    let authz = auth.authority().authorizer();
    let human = match caller {
        Caller::Managed(managed) => {
            let access = managed.authorize_in(tx, scope, action).await?;
            return Ok(Actor {
                owner: None,
                audit: AuditActor::Agent(access.agent),
                managed_authorizer: Some(access.authorizer),
            });
        }
        Caller::Human(human) => authz.workspace(tx, human, scope, action).await?,
        Caller::Session(session) => {
            let human = auth.recheck_caller(tx, session).await?;
            authz.workspace(tx, human, scope, action).await?
        }
        Caller::Delegated(bearer, surface) => {
            auth.delegated_identity(tx, bearer, surface, scope, action)
                .await?
        }
        Caller::Agent(bearer) => {
            let agent = auth.agent_identity(tx, bearer, scope, action).await?;
            return Ok(Actor {
                owner: Some(agent.owner_account_id),
                audit: AuditActor::Agent(agent.principal_id),
                managed_authorizer: None,
            });
        }
    };
    Ok(Actor {
        owner: Some(human.account_id),
        audit: human.into(),
        managed_authorizer: None,
    })
}

async fn require_anchor(
    auth: &AuthService,
    tx: &mut Tx<'_>,
    scope: WorkspaceScope,
    caller: Caller<'_>,
    anchor: Anchor,
) -> Result<()> {
    if anchor.board.is_some() || anchor.card.is_some() || anchor.column.is_some() {
        match authorize(auth, tx, scope, caller, WorkspaceAction::Read).await {
            Ok(_) => (),
            Err(AutomationError::Authority(AuthorityError::Denied)) => {
                return Err(AutomationError::NotFound);
            }
            Err(error) => return Err(error),
        }
        if !anchor.visible(tx, scope).await? {
            return Err(AutomationError::NotFound);
        }
    }
    Ok(())
}

async fn require_targets(
    auth: &AuthService,
    tx: &mut Tx<'_>,
    scope: WorkspaceScope,
    actor: Actor,
    targets: &[Uuid],
    anchored: bool,
) -> Result<()> {
    if targets.is_empty() {
        return Err(AutomationError::Invalid(
            "at least one target Agent is required",
        ));
    }
    let rows: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT id, machine_id FROM agents
        WHERE (organization_id, workspace_id) = ($1, $2) AND id = ANY($3)
            AND removed_at IS NULL AND 'automation' = ANY(delivery_purposes)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(targets)
    .fetch_all(&mut **tx)
    .await?;
    if rows.len() != targets.len() {
        return Err(AuthorityError::Denied.into());
    }
    let authz = auth.authority().authorizer();
    for (id, machine_id) in rows {
        if let Some(authorizer) = actor.managed_authorizer {
            crate::dispatch::automation::authorize_target(
                tx, authz, scope, authorizer, id, anchored,
            )
            .await?;
        } else {
            let account_id = actor.owner.ok_or(AuthorityError::Denied)?;
            authz
                .dispatch_target_locked(
                    tx,
                    HumanCaller { account_id },
                    scope,
                    DispatchAction {
                        machine_id,
                        agent_id: Some(id),
                    },
                )
                .await?;
        }
        if let AuditActor::Agent(principal) = actor.audit {
            authz
                .check_dispatch_group(tx, scope, Some(principal), machine_id)
                .await?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Resource {
    Schedule,
    Trigger,
}

impl Resource {
    const fn names(self) -> (&'static str, &'static str, &'static str, &'static str) {
        // Config table, target table, run table, and owning FK column.
        match self {
            Self::Schedule => (
                "schedules",
                "schedule_targets",
                "schedule_runs",
                "schedule_id",
            ),
            Self::Trigger => (
                "event_triggers",
                "trigger_targets",
                "trigger_runs",
                "trigger_id",
            ),
        }
    }

    const fn kind(self) -> &'static str {
        match self {
            Self::Schedule => "schedule",
            Self::Trigger => "event_trigger",
        }
    }

    const fn operation(self, change: Change) -> &'static str {
        match (self, change) {
            (Self::Schedule, Change::Create) => "schedule.create",
            (Self::Schedule, Change::Update) => "schedule.update",
            (Self::Schedule, Change::Pause) => "schedule.pause",
            (Self::Schedule, Change::Resume) => "schedule.resume",
            (Self::Schedule, Change::Delete) => "schedule.delete",
            (Self::Trigger, Change::Create) => "event_trigger.create",
            (Self::Trigger, Change::Update) => "event_trigger.update",
            (Self::Trigger, Change::Pause) => "event_trigger.pause",
            (Self::Trigger, Change::Resume) => "event_trigger.resume",
            (Self::Trigger, Change::Delete) => "event_trigger.delete",
        }
    }

    async fn check_capacity(
        self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        limits: AutomationLimits,
    ) -> Result<()> {
        let (metric, cap) = match self {
            Self::Schedule => ("max_active_schedules", limits.max_active_schedules),
            Self::Trigger => (
                "max_active_event_triggers",
                limits.max_active_event_triggers,
            ),
        };
        if let Some(cap) = cap {
            let (table, ..) = self.names();
            let active: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
                "SELECT count(*) FROM {table}
                WHERE (organization_id, workspace_id) = ($1, $2) AND state = 'active'"
            )))
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .fetch_one(db)
            .await?;
            if active >= i64::from(cap) {
                return Err(AutomationError::QuotaExceeded {
                    metric,
                    limit: i64::from(cap),
                    current: active,
                    manage_url: None,
                });
            }
        }
        Ok(())
    }

    async fn replace_targets(
        self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        id: Uuid,
        agents: &[Uuid],
    ) -> Result<()> {
        let (_, table, _, key) = self.names();
        sqlx::query(AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE (organization_id, workspace_id, {key}) = ($1, $2, $3)"
        )))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(id)
        .execute(&mut *db)
        .await?;
        sqlx::query(AssertSqlSafe(format!("INSERT INTO {table} (organization_id, workspace_id, {key}, position, agent_id)
            SELECT $1, $2, $3, ordinality - 1, id FROM unnest($4::uuid[]) WITH ORDINALITY AS target(id, ordinality)")))
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(agents).execute(db).await?;
        Ok(())
    }

    async fn supersede(
        self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        filter: RunFilter<'_>,
        reason: &str,
        now: OffsetDateTime,
    ) -> std::result::Result<(), sqlx::Error> {
        let (_, _, runs, config_key) = self.names();
        let (filter, scope_ids): (_, &[_]) = match &filter {
            RunFilter::Configurations(ids) => (config_key, ids),
            RunFilter::Card(id) => ("card_id", std::slice::from_ref(id)),
        };
        let (delivery_key, clear_pin) = match self {
            Self::Schedule => ("schedule_run_id", ""),
            Self::Trigger => ("trigger_run_id", ", live_event_id = NULL"),
        };
        // Receipt acknowledges an offer, not a claim. Preserve deliveries already claimed
        // (and their running run), even when the configuration is changed or deleted.
        let stopped = sqlx::query_scalar(AssertSqlSafe(format!("WITH superseded AS (
            UPDATE {runs} r SET state = 'superseded', reason = $5, retry_at = NULL,
                updated_at = $4, terminal_at = $4{clear_pin}
            WHERE (r.organization_id, r.workspace_id) = ($1, $2) AND r.{filter} = ANY($3)
                AND r.state IN ('pending_selection', 'pending')
                AND NOT EXISTS (SELECT 1 FROM deliveries d WHERE (d.organization_id, d.workspace_id, d.{delivery_key})
                    = ($1, $2, r.id) AND d.state = 'claimed') RETURNING r.id
            ) UPDATE deliveries d SET state = 'superseded', reason = $5, retry_at = NULL,
                claim_by = NULL, attempt_lease_until = NULL, lease_until = NULL,
                task_status = 'superseded', task_observed_at = $4,
                status_dirty_generation = status_dirty_generation + 1, status_dirty_at = $4, updated_at = $4
            FROM superseded r WHERE (d.organization_id, d.workspace_id, d.{delivery_key}) = ($1, $2, r.id)
                AND d.state IN ('pending', 'offered', 'receipted', 'parked') RETURNING d.id")))
            .bind(scope.organization_id).bind(scope.workspace_id).bind(scope_ids).bind(now).bind(reason).fetch_all(&mut *db).await?;
        crate::cloud_agents::stop_deliveries(db, scope, &stopped).await?;
        Ok(())
    }
}

enum RunFilter<'a> {
    Configurations(&'a [Uuid]),
    Card(Uuid),
}

pub(crate) async fn card_archived(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card: Uuid,
    now: OffsetDateTime,
) -> std::result::Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE schedules SET state='paused',next_run_at=NULL,retry_at=NULL,updated_at=$4
        WHERE (organization_id,workspace_id,card_id)=($1,$2,$3) AND state='active'",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(card)
    .bind(now)
    .execute(&mut *db)
    .await?;
    for resource in [Resource::Schedule, Resource::Trigger] {
        resource
            .supersede(db, scope, RunFilter::Card(card), "anchor_archived", now)
            .await?;
    }
    Ok(())
}

pub(crate) async fn column_retired(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    board: Uuid,
    column: Uuid,
) -> std::result::Result<(), sqlx::Error> {
    let now: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut *db)
        .await?;
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "UPDATE event_triggers SET state='paused',updated_at=$5
        WHERE (organization_id,workspace_id,board_id,to_column_id)=($1,$2,$3,$4)
        AND state='active' RETURNING id",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(board)
    .bind(column)
    .bind(now)
    .fetch_all(&mut *db)
    .await?;
    if !ids.is_empty() {
        Resource::Trigger
            .supersede(
                db,
                scope,
                RunFilter::Configurations(&ids),
                "anchor_archived",
                now,
            )
            .await?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Create,
    Update,
    Pause,
    Resume,
    Delete,
}

#[derive(Clone, Copy)]
struct Current<'a> {
    revision: i64,
    state: State,
    anchor: Anchor,
    targets: &'a [Uuid],
    authorizer_account: Option<Uuid>,
    authorizer_principal: Option<Uuid>,
}

trait Config {
    const RESOURCE: Resource;
    type Fields: Serialize;
    type Row;
    type Validated;

    fn current(row: &Self::Row) -> Current<'_>;
    fn requested(fields: &Self::Fields) -> (Anchor, &[Uuid]);
    fn validate(
        fields: Option<&Self::Fields>,
        old: Option<&Self::Row>,
        change: Change,
        limits: AutomationLimits,
        now: OffsetDateTime,
    ) -> Result<Self::Validated>;
    fn changed_fields(
        fields: Option<&Self::Fields>,
        old: Option<&Self::Row>,
        change: Change,
    ) -> Vec<&'static str>;
    async fn load(
        db: &mut PgConnection,
        scope: WorkspaceScope,
        id: Uuid,
    ) -> Result<Option<Self::Row>>;
    async fn write(
        db: &mut PgConnection,
        scope: WorkspaceScope,
        write: Write<'_, Self>,
    ) -> Result<Revision>
    where
        Self: Sized;
}

struct Mutation<'a, C: Config> {
    change: Change,
    fence: Option<Revision>,
    fields: Option<&'a C::Fields>,
    key: &'a str,
}

struct Write<'a, C: Config> {
    mutation: &'a Mutation<'a, C>,
    validated: C::Validated,
    state: State,
    actor: Actor,
    now: OffsetDateTime,
}

async fn load_current<C: Config>(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Option<Uuid>,
) -> Result<Option<C::Row>> {
    if let Some(id) = id {
        C::load(db, scope, id).await
    } else {
        Ok(None)
    }
}

async fn lock_owners(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    caller_accounts: &[Uuid],
    current: Option<Current<'_>>,
    requested: &[Uuid],
) -> Result<Vec<Uuid>> {
    let mut agents = requested.to_vec();
    let mut accounts = caller_accounts.to_vec();
    if let Some(current) = current {
        agents.extend_from_slice(current.targets);
        accounts.extend(current.authorizer_account);
        if let Some(principal) = current.authorizer_principal {
            let account: Option<Uuid> = sqlx::query_scalar(
                "SELECT COALESCE(m.account_id, a.owner_account_id)
                FROM principals p LEFT JOIN members m ON (m.organization_id, m.workspace_id, m.id) =
                    (p.organization_id, p.workspace_id, p.member_id)
                LEFT JOIN agents a ON (a.organization_id, a.workspace_id, a.id) =
                    (p.organization_id, p.workspace_id, p.agent_id)
                WHERE (p.organization_id, p.workspace_id, p.id) = ($1, $2, $3)",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(principal)
            .fetch_optional(&mut *db)
            .await?
            .flatten();
            accounts.extend(account);
        }
    }
    let mut owners: Vec<Uuid> = sqlx::query_scalar(
        "SELECT owner_account_id FROM agents
        WHERE (organization_id, workspace_id) = ($1, $2) AND id = ANY($3)
                  AND owner_account_id IS NOT NULL",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(&agents)
    .fetch_all(db)
    .await?;
    accounts.append(&mut owners);
    Ok(accounts)
}

struct MutationLocks<'a> {
    id: Option<Uuid>,
    change: Change,
    requested_agents: &'a [Uuid],
    extra_accounts: &'a [Uuid],
}

struct LockedConfig<T> {
    actor: Actor,
    old: Option<T>,
    admission: std::result::Result<(), AuthorityError>,
    replay_ttl: Duration,
}

// Acquire locks in account → Organization → Workspace order. A concurrent edit
// can introduce a new authorizer or target owner during the wait; retry the lock
// phase through a savepoint rather than inverting the lock order.
async fn lock_mutation<C: Config>(
    auth: &AuthService,
    tx: &mut Tx<'_>,
    scope: WorkspaceScope,
    caller: Caller<'_>,
    plan: MutationLocks<'_>,
) -> Result<LockedConfig<C::Row>> {
    let mut caller_accounts = if let Caller::Managed(managed) = caller {
        managed.account_locks(tx, scope).await?
    } else {
        authorize(auth, tx, scope, caller, WorkspaceAction::AutomationWrite)
            .await?
            .owner
            .into_iter()
            .collect()
    };
    caller_accounts.extend_from_slice(plan.extra_accounts);
    loop {
        let mut locks = tx.begin().await?;
        let before = load_current::<C>(&mut locks, scope, plan.id).await?;
        let accounts = lock_owners(
            &mut locks,
            scope,
            &caller_accounts,
            before.as_ref().map(C::current),
            plan.requested_agents,
        )
        .await?;
        lock_accounts(&mut locks, &accounts).await?;
        let admission = if plan.change == Change::Delete {
            Ok(())
        } else {
            auth.authority()
                .lock_org_exclusive(&mut locks, scope.organization_id)
                .await?;
            auth.authority()
                .check_write_access(&mut locks, scope.organization_id)
                .await
        };
        let replay_ttl = auth
            .authority()
            .workspace_replay_ttl(&mut locks, scope)
            .await?;
        lock_workspace(&mut locks, scope).await?;
        let actor = authorize(
            auth,
            &mut locks,
            scope,
            caller,
            WorkspaceAction::AutomationWrite,
        )
        .await?;
        let old = load_current::<C>(&mut locks, scope, plan.id).await?;
        let current_accounts = if let Caller::Managed(managed) = caller {
            managed.account_locks(&mut locks, scope).await?
        } else {
            actor.owner.into_iter().collect()
        };
        if lock_owners(
            &mut locks,
            scope,
            &current_accounts,
            old.as_ref().map(C::current),
            plan.requested_agents,
        )
        .await?
        .iter()
        .any(|id| !accounts.contains(id))
        {
            locks.rollback().await?;
            continue;
        }
        locks.commit().await?;
        return Ok(LockedConfig {
            actor,
            old,
            admission,
            replay_ttl,
        });
    }
}

fn check_fence(
    current: Option<Current<'_>>,
    fence: Option<Revision>,
    change: Change,
) -> Result<()> {
    if let (Some(old), Some(fence)) = (current, fence) {
        if old.state == State::Deleted {
            return Err(AutomationError::NotFound);
        }
        if old.revision != fence.revision {
            return Err(AutomationError::Revision {
                current: old.revision,
            });
        }
        match (old.state, change) {
            (State::Completed, Change::Update | Change::Pause | Change::Resume) => {
                return Err(AutomationError::Invalid(
                    "completed schedules cannot be changed or enabled",
                ));
            }
            (State::Active, Change::Resume) => {
                return Err(AutomationError::Invalid("automation is already active"));
            }
            (State::Paused, Change::Pause) => {
                return Err(AutomationError::Invalid("automation is already paused"));
            }
            _ => (),
        }
    }
    Ok(())
}

async fn record_change(
    tx: &mut Tx<'_>,
    scope: WorkspaceScope,
    actor: AuditActor,
    revision: Revision,
    (resource, op): (Resource, &'static str),
    changed_fields: &[&'static str],
    (now, expires_at): (OffsetDateTime, OffsetDateTime),
) -> Result<(Uuid, (i64, Option<OffsetDateTime>))> {
    let audit_id = audit(
        tx,
        InviteScope::Workspace(scope),
        actor,
        revision.id,
        AuditOutcome::Automation {
            operation: op,
            revision: revision.revision,
            changed_fields,
        },
    )
    .await?;
    let (account, principal) = actor.ids();
    let entry = events::append_with_wake(tx, scope, WorkspaceEventInput {
        event_id: Uuid::new_v4(), event_type: op.into(), resource_kind: resource.kind().into(),
        resource_id: revision.id, resource_revision: Some(revision.revision), actor_kind: actor.kind().into(),
        actor_id: principal.or(account), audit_event_id: Some(audit_id), correlation_id: None, causation_id: None,
        payload: json!({"principal_kind": actor.kind(), "revision": revision.revision, "changed_fields": changed_fields}),
        occurred_at: now,
    }, expires_at).await?;
    Ok((audit_id, entry))
}

async fn authorize_config<'a>(
    auth: &AuthService,
    tx: &mut Tx<'_>,
    scope: WorkspaceScope,
    caller: Caller<'_>,
    actor: Actor,
    current: Option<Current<'a>>,
    (request, existing, change): (Option<(Anchor, &'a [Uuid])>, bool, Change),
) -> Result<&'a [Uuid]> {
    if existing && current.is_none() {
        return Err(AutomationError::NotFound);
    }
    if let Some(current) = current {
        require_anchor(auth, tx, scope, caller, current.anchor).await?;
    }
    if matches!(change, Change::Pause | Change::Delete) {
        return Ok(&[]);
    }
    if let Some((anchor, _)) = request {
        require_anchor(auth, tx, scope, caller, anchor).await?;
    }
    let targets = request.map_or_else(
        || current.map_or(&[][..], |entry| entry.targets),
        |(_, ids)| ids,
    );
    let mut distinct = std::collections::HashSet::new();
    if !targets.iter().all(|id| distinct.insert(*id)) {
        return Err(AutomationError::Invalid("target Agents must be distinct"));
    }
    let anchor = request
        .map(|(anchor, _)| anchor)
        .or_else(|| current.map(|entry| entry.anchor));
    let anchored = anchor.is_some_and(|anchor| {
        anchor.board.is_some() || anchor.card.is_some() || anchor.column.is_some()
    });
    require_targets(auth, tx, scope, actor, targets, anchored).await?;
    Ok(targets)
}

async fn mutation_limits(
    auth: &AuthService,
    db: &mut PgConnection,
    scope: WorkspaceScope,
    change: Change,
) -> Result<AutomationLimits> {
    if change == Change::Delete {
        Ok(AutomationLimits::default())
    } else {
        Ok(auth.authority().automation_limits(db, scope).await?)
    }
}

async fn replay_mutation(
    db: &mut PgConnection,
    idempotency: &Idempotency<'_>,
) -> Result<Option<Revision>> {
    let Some(audit_id) = idempotency.replay(db).await? else {
        return Ok(None);
    };
    Ok(Some(sqlx::query_as("SELECT target_id AS id, (details->>'revision')::bigint AS revision FROM audit_events WHERE id = $1")
        .bind(audit_id).fetch_one(db).await?))
}

struct MutationResult {
    revision: Revision,
    effects: events::ReplayEffects,
    deadline: Option<OffsetDateTime>,
}

impl MutationResult {
    fn replayed(revision: Revision) -> Self {
        Self {
            revision,
            effects: events::ReplayEffects::default(),
            deadline: None,
        }
    }

    fn publish(self, auth: &AuthService, scope: WorkspaceScope, detached: bool) -> Revision {
        if detached {
            self.effects.publish_detached(scope, auth);
        } else {
            self.effects.committed(scope);
        }
        if let Some(deadline) = self.deadline {
            crate::jobs::record_committed_wake(deadline);
            auth.state.dispatch_wake.arm_earlier(deadline);
        }
        self.revision
    }
}

async fn mutate<C: Config>(
    auth: &AuthService,
    scope: WorkspaceScope,
    caller: Caller<'_>,
    mutation: Mutation<'_, C>,
) -> Result<Revision> {
    let mut tx = auth.begin().await?;
    match mutate_in(auth, &mut tx, scope, caller, mutation).await {
        Ok(result) => {
            tx.commit().await?;
            Ok(result.publish(auth, scope, false))
        }
        Err(error) => Err(rollback_automation_error(auth, tx, scope, error).await),
    }
}

async fn mutate_in<C: Config>(
    auth: &AuthService,
    tx: &mut Tx<'_>,
    scope: WorkspaceScope,
    caller: Caller<'_>,
    mutation: Mutation<'_, C>,
) -> Result<MutationResult> {
    let locked = lock_mutation::<C>(
        auth,
        tx,
        scope,
        caller,
        MutationLocks {
            id: mutation.fence.map(|fence| fence.id),
            change: mutation.change,
            requested_agents: mutation.fields.map_or(&[], |fields| C::requested(fields).1),
            extra_accounts: &[],
        },
    )
    .await?;
    mutate_locked(auth, tx, scope, caller, mutation, locked).await
}

#[expect(
    clippy::too_many_lines,
    reason = "keep mutation fences, audit and replay together"
)]
async fn mutate_locked<C: Config>(
    auth: &AuthService,
    tx: &mut Tx<'_>,
    scope: WorkspaceScope,
    caller: Caller<'_>,
    mutation: Mutation<'_, C>,
    locked: LockedConfig<C::Row>,
) -> Result<MutationResult> {
    let LockedConfig {
        actor,
        old,
        admission,
        replay_ttl,
    } = locked;
    let request = mutation.fields.map(C::requested);
    let resource = C::RESOURCE;
    let op = resource.operation(mutation.change);
    let current = old.as_ref().map(C::current);
    let targets = authorize_config(
        auth,
        tx,
        scope,
        caller,
        actor,
        current,
        (request, mutation.fence.is_some(), mutation.change),
    )
    .await?;
    // Report suspension only after transaction-local authority and anchor visibility.
    admission?;

    let limits = mutation_limits(auth, tx, scope, mutation.change).await?;
    let state = match mutation.change {
        Change::Create | Change::Resume => State::Active,
        Change::Pause => State::Paused,
        Change::Delete => State::Deleted,
        Change::Update => current.expect("update has a current configuration").state,
    };
    let capacity =
        if state == State::Active && !current.is_some_and(|entry| entry.state == State::Active) {
            resource.check_capacity(tx, scope, limits).await
        } else {
            Ok(())
        };
    let idempotency = Idempotency::new_for_ids(
        scope,
        actor.idempotency_ids(),
        op,
        mutation.key,
        &(mutation.fence, mutation.fields),
    )?;
    if let Some(result) = replay_mutation(tx, &idempotency).await? {
        return Ok(MutationResult::replayed(result));
    }
    check_fence(current, mutation.fence, mutation.change)?;
    capacity?;
    let now = calendar::utc_micros(
        sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(&mut **tx)
            .await?,
    );
    let validated = C::validate(mutation.fields, old.as_ref(), mutation.change, limits, now)?;
    let revision = C::write(
        tx,
        scope,
        Write {
            mutation: &mutation,
            validated,
            state,
            actor,
            now,
        },
    )
    .await?;
    if mutation.fields.is_some() {
        resource
            .replace_targets(tx, scope, revision.id, targets)
            .await?;
    }
    if matches!(
        mutation.change,
        Change::Update | Change::Pause | Change::Delete
    ) {
        resource
            .supersede(
                tx,
                scope,
                RunFilter::Configurations(&[revision.id]),
                "configuration_changed",
                now,
            )
            .await?;
    }
    let fields = C::changed_fields(mutation.fields, old.as_ref(), mutation.change);
    let (audit_id, entry) = record_change(
        tx,
        scope,
        actor.audit,
        revision,
        (resource, op),
        &fields,
        (now, now + replay_ttl),
    )
    .await?;
    idempotency.record(tx, audit_id).await?;
    let deadline: Option<OffsetDateTime> =
        if matches!(resource, Resource::Schedule) && state == State::Active {
            sqlx::query_scalar(
            "SELECT next_run_at FROM schedules WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(revision.id)
        .fetch_one(&mut **tx)
        .await?
        } else {
            None
        };
    let board = match (current, request) {
        (Some(before), Some((after, _))) if before.anchor.board != after.board => None,
        (Some(before), _) => before.anchor.board,
        (None, after) => after.and_then(|(anchor, _)| anchor.board),
    };
    if let Caller::Managed(managed) = caller {
        managed
            .authorize_in(tx, scope, WorkspaceAction::AutomationWrite)
            .await?;
    }
    Ok(MutationResult {
        revision,
        effects: events::ReplayEffects::one(board, entry),
        deadline,
    })
}

/// Record the audit entry for a system circuit pause on the owning transaction.
///
/// # Errors
/// Returns a database error if the Workspace or audit constraint rejects the entry.
pub async fn audit_circuit_pause(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    revision: Revision,
    cause_run_id: Uuid,
) -> std::result::Result<Uuid, AuthorityError> {
    audit(
        db,
        InviteScope::Workspace(scope),
        AuditActor::System,
        revision.id,
        AuditOutcome::ScheduleCircuitPause {
            revision: revision.revision,
            cause_run_id,
        },
    )
    .await
}

// Durable source event fields are not authority to expose related Cards or deleted bodies.
pub(crate) fn redact_source_event(payload: &mut serde_json::Value) {
    if let Some(fields) = payload.as_object_mut() {
        fields.retain(|field, _| {
            matches!(
                field.as_str(),
                "card_id"
                    | "board_id"
                    | "revision"
                    | "from_category"
                    | "to_category"
                    | "from_column_id"
                    | "to_column_id"
                    | "comment_id"
                    | "content_changed"
            )
        });
    }
}
