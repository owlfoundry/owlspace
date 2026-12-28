//! Firing has two transactions: read the inputs, then fence the commit after transport I/O.

use futures_util::{StreamExt as _, stream};
use sqlx::{PgConnection, PgPool};
use time::{Duration, OffsetDateTime};
use tokio::time::Instant;
use uuid::Uuid;

use crate::{
    authority::{
        AuthorityError, Authorizer, WorkspaceAction, WorkspaceScope, try_lock_accounts,
        try_lock_workspace,
    },
    dispatch::{
        Availability, Dispatch, ExecutionTarget, MANAGED_REQUEST_TIMEOUT, ObserverEffects,
        automation as admission, human,
    },
    inbox::{self, NotificationCategory, NotificationInput},
    jobs::{
        DueJobOutcome, JobRunner,
        scan::{Attempt, Queue, QueueBackoffs, Sweep},
    },
};

use super::{
    Anchor, AutomationError, Config, Result, Revision, State, Tx, audit_circuit_pause,
    calendar::Calendar,
    schedules::{Schedule, Schedules},
    triggers::{EventTrigger, EventTriggers, TriggerRun},
};

const RETRY_DELAY: Duration = Duration::seconds(15);
const SUSPENSION_RETRY_DELAY: Duration = Duration::minutes(10);
const PARALLEL: usize = 8;

type Identity = (Option<Uuid>, Option<Uuid>);

#[derive(Clone, Copy, sqlx::FromRow)]
struct Key {
    organization_id: Uuid,
    workspace_id: Uuid,
    id: Uuid,
}

impl Key {
    const fn scope(self) -> WorkspaceScope {
        WorkspaceScope {
            organization_id: self.organization_id,
            workspace_id: self.workspace_id,
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Schedule,
    Trigger,
}

impl Kind {
    const fn source(self) -> &'static str {
        match self {
            Self::Schedule => "schedule_run",
            Self::Trigger => "trigger_run",
        }
    }

    async fn lock(self, tx: &mut Tx<'_>, key: Key) -> Result<bool> {
        let query = match self {
            Self::Schedule => "SELECT id FROM schedules WHERE (organization_id, workspace_id, id) = ($1, $2, $3)
                FOR UPDATE NOWAIT",
            Self::Trigger => "SELECT r.id FROM trigger_runs r JOIN event_triggers t
                ON (t.organization_id, t.workspace_id, t.id) = (r.organization_id, r.workspace_id, r.trigger_id)
                WHERE (r.organization_id, r.workspace_id, r.id) = ($1, $2, $3) FOR UPDATE OF r, t NOWAIT",
        };
        Ok(sqlx::query_scalar::<_, Uuid>(query)
            .bind(key.organization_id)
            .bind(key.workspace_id)
            .bind(key.id)
            .fetch_optional(&mut **tx)
            .await?
            .is_some())
    }

    async fn load(self, db: &mut PgConnection, key: Key) -> Result<Option<Occurrence>> {
        Ok(match self {
            Self::Schedule => Schedules::load(db, key.scope(), key.id)
                .await?
                .map(Occurrence::Schedule),
            Self::Trigger => {
                let Some(run): Option<TriggerRun> = sqlx::query_as(
                    "SELECT * FROM trigger_runs WHERE (organization_id, workspace_id, id) = ($1, $2, $3)",
                )
                .bind(key.organization_id).bind(key.workspace_id).bind(key.id)
                .fetch_optional(&mut *db).await? else { return Ok(None) };
                EventTriggers::load(db, key.scope(), run.trigger_id)
                    .await?
                    .map(|config| Occurrence::Trigger(Box::new(run), config))
            }
        })
    }
}

enum Occurrence {
    Schedule(Schedule),
    Trigger(Box<TriggerRun>, EventTrigger),
}

impl Occurrence {
    fn deadline(&self) -> Option<OffsetDateTime> {
        match self {
            Self::Schedule(s) if s.state == State::Active => s.retry_at.or(s.next_run_at),
            Self::Trigger(r, _) if r.state == "pending_selection" => {
                Some(r.retry_at.unwrap_or(r.created_at))
            }
            _ => None,
        }
    }

    fn revision(&self) -> i64 {
        match self {
            Self::Schedule(s) => s.revision,
            Self::Trigger(r, _) => r.trigger_revision,
        }
    }

    fn superseded(&self) -> bool {
        matches!(self, Self::Trigger(run, config) if config.state != State::Active || config.revision != run.trigger_revision)
    }

    fn targets(&self) -> &[Uuid] {
        match self {
            Self::Schedule(s) => &s.target_agent_ids,
            Self::Trigger(_, t) => &t.target_agent_ids,
        }
    }

    fn authorizer(&self) -> Identity {
        match self {
            Self::Schedule(s) => (s.authorizer_account_id, s.authorizer_principal_id),
            Self::Trigger(r, _) => (r.authorizer_account_id, r.authorizer_principal_id),
        }
    }

    fn actor(&self) -> (&str, Identity) {
        match self {
            Self::Schedule(_) => {
                let actor = self.authorizer();
                (if actor.1.is_some() { "agent" } else { "member" }, actor)
            }
            Self::Trigger(r, _) => (
                &r.source_actor_kind,
                (r.source_actor_account_id, r.source_actor_principal_id),
            ),
        }
    }

    fn anchor(&self) -> Anchor {
        let (board, card) = match self {
            Self::Schedule(s) => (s.board_id, s.card_id),
            Self::Trigger(r, _) => (r.board_id, r.card_id),
        };
        Anchor {
            board,
            card,
            column: None,
        }
    }

    fn config_anchor(&self) -> (&'static str, Uuid) {
        match self {
            Self::Schedule(s) => ("schedule", s.id),
            Self::Trigger(r, _) => ("event_trigger", r.trigger_id),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::FromRow)]
struct Target {
    id: Uuid,
    machine_id: Uuid,
    owner_account_id: Option<Uuid>,
    managed: bool,
    byo: bool,
    agent_credential_version: i64,
    machine_credential_version: i64,
    binding_version: i64,
}

async fn targets(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    agents: &[Uuid],
) -> Result<Vec<Target>> {
    Ok(sqlx::query_as("SELECT a.id, a.machine_id, a.owner_account_id, m.kind = 'managed_service' AS managed,
            a.credential_version AS agent_credential_version, m.credential_version AS machine_credential_version,
            m.binding_version, EXISTS (SELECT 1 FROM cloud_service_connections c
                WHERE (c.organization_id,c.machine_id)=(m.organization_id,m.id)) AS byo
        FROM unnest($3::uuid[]) WITH ORDINALITY wanted(id, position)
        JOIN agents a ON (a.organization_id, a.workspace_id, a.id) = ($1, $2, wanted.id)
        JOIN machines m ON (m.organization_id, m.id) = (a.organization_id, a.machine_id)
        ORDER BY wanted.position")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(agents).fetch_all(db).await?)
}

async fn accounts(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    item: &Occurrence,
    targets: &[Target],
) -> Result<Vec<Uuid>> {
    let (account, principal) = item.authorizer();
    let (_, (actor, actor_principal)) = item.actor();
    let principals: Vec<Uuid> = principal.into_iter().chain(actor_principal).collect();
    let mut accounts: Vec<Uuid> = sqlx::query_scalar("SELECT COALESCE(m.account_id, a.owner_account_id)
        FROM principals p
        LEFT JOIN members m ON (m.organization_id, m.workspace_id, m.id) = (p.organization_id, p.workspace_id, p.member_id)
        LEFT JOIN agents a ON (a.organization_id, a.workspace_id, a.id) = (p.organization_id, p.workspace_id, p.agent_id)
        WHERE (p.organization_id, p.workspace_id) = ($1, $2) AND p.id = ANY($3)
            AND (m.account_id IS NOT NULL OR a.owner_account_id IS NOT NULL)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(principals).fetch_all(db).await?;
    accounts.extend(account.into_iter().chain(actor));
    accounts.extend(targets.iter().filter_map(|target| target.owner_account_id));
    accounts.sort_unstable();
    accounts.dedup();
    Ok(accounts)
}

struct Preflight {
    revision: i64,
    deadline: OffsetDateTime,
    accounts: Vec<Uuid>,
    targets: Vec<Target>,
}

async fn preflight(pool: &PgPool, kind: Kind, key: Key) -> Result<Option<Preflight>> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    let Some(item) = kind.load(&mut tx, key).await? else {
        return Ok(None);
    };
    let Some(deadline) = item.deadline() else {
        return Ok(None);
    };
    let now: OffsetDateTime = sqlx::query_scalar("SELECT statement_timestamp()")
        .fetch_one(&mut *tx)
        .await?;
    if deadline > now {
        return Ok(None);
    }
    let targets = if item.superseded() {
        Vec::new()
    } else {
        targets(&mut tx, key.scope(), item.targets()).await?
    };
    let accounts = accounts(&mut tx, key.scope(), &item, &targets).await?;
    tx.commit().await?;
    Ok(Some(Preflight {
        revision: item.revision(),
        deadline,
        accounts,
        targets,
    }))
}

fn managed_executor(
    dispatch: &Dispatch,
    scope: WorkspaceScope,
    target: Target,
) -> Option<&dyn crate::dispatch::ManagedAgentExecutor> {
    dispatch
        .auth
        .executor_for(scope, target.machine_id, target.managed, target.byo)
}

enum Probe {
    Gateway,
    Unknown,
    Known(Availability),
}

async fn probe(dispatch: &Dispatch, scope: WorkspaceScope, target: Target) -> Probe {
    let Some(executor) = managed_executor(dispatch, scope, target) else {
        return Probe::Gateway;
    };
    match tokio::time::timeout(
        MANAGED_REQUEST_TIMEOUT,
        executor.check_availability(ExecutionTarget {
            workspace: scope,
            machine_id: target.machine_id,
            agent_id: target.id,
        }),
    )
    .await
    {
        Ok(availability) => Probe::Known(availability),
        Err(_) => Probe::Unknown,
    }
}

#[derive(Clone, Copy)]
enum Decision {
    Defer,
    Selected(Target, bool),
    Unavailable,
    Overlap,
    Superseded(&'static str),
    Failed,
    Guard(&'static str),
}

impl Decision {
    const fn state_reason(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::Selected(..) => ("pending", None),
            Self::Unavailable => ("skipped_no_available_target", None),
            Self::Overlap => ("skipped_overlap", None),
            Self::Superseded(reason) => ("superseded", Some(reason)),
            Self::Failed => ("failed", Some("authority_denied")),
            Self::Guard(reason) => ("skipped_guard", Some(reason)),
            Self::Defer => unreachable!(),
        }
    }
}

async fn choose(
    tx: &mut Tx<'_>,
    dispatch: &Dispatch,
    scope: WorkspaceScope,
    item: &Occurrence,
    live: &[Target],
    probes: &[(Target, Probe)],
) -> Result<Decision> {
    let authz = dispatch.auth.authority().authorizer();
    let anchor = item.anchor();
    for &id in item.targets() {
        match admission::authorize_target(
            tx,
            authz,
            scope,
            item.authorizer(),
            id,
            anchor.board.is_some() || anchor.card.is_some(),
        )
        .await
        {
            Ok(()) => (),
            Err(AuthorityError::Denied) => return Ok(Decision::Failed),
            Err(error) => return Err(error.into()),
        }
        let target = *live
            .iter()
            .find(|target| target.id == id)
            .expect("authorized target has Machine metadata");
        let managed = managed_executor(dispatch, scope, target).is_some();
        let prior = probes.iter().find(|(before, _)| before.id == id);
        if managed {
            match prior {
                Some((before, Probe::Known(availability))) if *before == target => {
                    match availability {
                        Availability::Available => return Ok(Decision::Selected(target, true)),
                        Availability::Unavailable(_) => (),
                    }
                }
                _ => return Ok(Decision::Defer),
            }
        } else if !target.byo && admission::carrier_available(tx, scope, target.machine_id).await? {
            return Ok(Decision::Selected(target, false));
        }
    }
    Ok(Decision::Unavailable)
}

async fn overlap(tx: &mut Tx<'_>, key: Key) -> Result<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM schedule_runs
        WHERE (organization_id, workspace_id, schedule_id) = ($1, $2, $3) AND state IN ('pending', 'running'))")
        .bind(key.organization_id).bind(key.workspace_id).bind(key.id).fetch_one(&mut **tx).await?)
}

async fn update_trigger(
    tx: &mut Tx<'_>,
    key: Key,
    now: OffsetDateTime,
    decision: Decision,
) -> Result<()> {
    let (state, reason) = decision.state_reason();
    let target = match decision {
        Decision::Selected(target, _) => Some(target.id),
        _ => None,
    };
    sqlx::query(
        "UPDATE trigger_runs SET state = $4, reason = $5, selected_agent_id = $6, retry_at = NULL, write_suspension_retry_at = NULL,
        live_event_id = CASE WHEN $6::uuid IS NOT NULL THEN live_event_id END,
        updated_at = $7, terminal_at = CASE WHEN $6 IS NULL THEN $7 END
        WHERE (organization_id, workspace_id, id) = ($1, $2, $3)",
    )
    .bind(key.organization_id)
    .bind(key.workspace_id)
    .bind(key.id)
    .bind(state)
    .bind(reason)
    .bind(target)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

struct Settlement {
    run: Uuid,
    correlation: Uuid,
    causation: Option<Uuid>,
    circuit_pause: bool,
}

async fn finish_schedule(
    tx: &mut Tx<'_>,
    dispatch: &Dispatch,
    key: Key,
    schedule: &Schedule,
    now: OffsetDateTime,
    decision: Decision,
    board: Option<Uuid>,
) -> Result<Settlement> {
    let run = Uuid::new_v4();
    let (state, reason) = decision.state_reason();
    let target = match decision {
        Decision::Selected(target, _) => Some(target.id),
        _ => None,
    };
    let slot = schedule
        .next_run_at
        .expect("active due schedule has a slot");
    sqlx::query("INSERT INTO schedule_runs (organization_id, workspace_id, id, schedule_id, schedule_revision,
        scheduled_for, state, selected_agent_id, prompt, board_id, card_id, authorizer_account_id,
        authorizer_principal_id, correlation_id, reason, created_at, updated_at, terminal_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $3, $14, $15, $15,
            CASE WHEN $8::uuid IS NULL THEN $15 END)")
        .bind(key.organization_id).bind(key.workspace_id).bind(run).bind(key.id).bind(schedule.revision)
        .bind(slot).bind(state).bind(target).bind(&schedule.prompt).bind(board.or(schedule.board_id)).bind(schedule.card_id)
        .bind(schedule.authorizer_account_id).bind(schedule.authorizer_principal_id).bind(reason).bind(now)
        .execute(&mut **tx).await?;
    let recurring = schedule.kind != "once";
    let failed = recurring && matches!(decision, Decision::Failed);
    let failures = schedule
        .consecutive_failures
        .saturating_add(i32::from(failed));
    let circuit_pause = failed && failures >= schedule.failure_limit;
    let anchor_archived = matches!(decision, Decision::Superseded("anchor_archived"));
    let (state, next) = if circuit_pause || (recurring && anchor_archived) {
        (State::Paused, None)
    } else {
        let floor = if recurring {
            dispatch
                .auth
                .authority()
                .automation_limits(tx, key.scope())
                .await?
                .min_schedule_interval_seconds
        } else {
            0
        };
        let next = Calendar::new(&schedule.timing(), &schedule.timezone, 0)?.next_after_due(
            now,
            slot,
            schedule.interval_origin,
            floor,
        )?;
        (
            if next.is_some() {
                State::Active
            } else {
                State::Completed
            },
            next,
        )
    };
    sqlx::query("UPDATE schedules SET state = $4, next_run_at = $5, retry_at = NULL, write_suspension_retry_at = NULL, consecutive_failures = $6, updated_at = $7
        WHERE (organization_id, workspace_id, id) = ($1, $2, $3)")
        .bind(key.organization_id).bind(key.workspace_id).bind(key.id).bind(state).bind(next).bind(failures).bind(now)
        .execute(&mut **tx).await?;
    if anchor_archived {
        super::Resource::Schedule
            .supersede(
                tx,
                key.scope(),
                super::RunFilter::Configurations(&[key.id]),
                "anchor_archived",
                now,
            )
            .await?;
    }
    if circuit_pause {
        audit_circuit_pause(
            tx,
            key.scope(),
            Revision {
                id: key.id,
                revision: schedule.revision,
            },
            run,
        )
        .await?;
    }
    Ok(Settlement {
        run,
        correlation: run,
        causation: None,
        circuit_pause,
    })
}

async fn reserve(tx: &mut Tx<'_>, input: Reservation<'_>) -> Result<()> {
    let Reservation {
        key,
        kind,
        item,
        settlement,
        target,
        route,
        board,
        actor,
        now,
    } = input;
    let id = Uuid::new_v4();
    let schedule = matches!(kind, Kind::Schedule).then_some(settlement.run);
    let trigger = matches!(kind, Kind::Trigger).then_some(settlement.run);
    let (authorizer_account, authorizer_principal) = item.authorizer();
    sqlx::query("INSERT INTO deliveries (organization_id, workspace_id, id, machine_id, target_agent_id,
        purpose, input_kind, source_kind, source_id, source_revision, schedule_run_id, trigger_run_id,
        actor_kind, actor_account_id, actor_principal_id, authorizer_account_id, authorizer_principal_id,
        correlation_id, causation_id, card_id, board_id, route_mode, project_id,
        state, retry_at, reserved_at, updated_at, pending_since, status_dirty_generation, status_dirty_at)
        VALUES ($1, $2, $3, $4, $5, 'automation', 'automation', $6, $7, $8, $9, $10,
            $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21, 'pending', $22, $22, $22, $22, 1, $22)")
        .bind(key.organization_id).bind(key.workspace_id).bind(id).bind(target.machine_id).bind(target.id)
        .bind(kind.source()).bind(settlement.run).bind(item.revision()).bind(schedule).bind(trigger)
        .bind(actor.0).bind(actor.1.0).bind(actor.1.1).bind(authorizer_account).bind(authorizer_principal)
        .bind(settlement.correlation).bind(settlement.causation).bind(item.anchor().card).bind(board)
        .bind(route.0).bind(route.1).bind(now).execute(&mut **tx).await?;
    Ok(())
}

struct Reservation<'a> {
    key: Key,
    kind: Kind,
    item: &'a Occurrence,
    settlement: &'a Settlement,
    target: Target,
    route: (&'static str, Option<Uuid>),
    board: Option<Uuid>,
    actor: (&'a str, Identity),
    now: OffsetDateTime,
}

pub(crate) async fn notice_recipients(
    tx: &mut Tx<'_>,
    authz: Authorizer,
    scope: WorkspaceScope,
    preferred: Option<Uuid>,
) -> std::result::Result<Vec<Uuid>, AuthorityError> {
    if let Some(account) = preferred {
        match authz
            .workspace(tx, human(account), scope, WorkspaceAction::Read)
            .await
        {
            Ok(_) => return Ok(vec![account]),
            Err(AuthorityError::Denied) => (),
            Err(error) => return Err(error),
        }
    }
    let candidates: Vec<Uuid> = sqlx::query_scalar("SELECT account_id FROM organization_members
        WHERE organization_id = $1 AND active AND role IN ('owner', 'admin') UNION
        SELECT account_id FROM members WHERE (organization_id, workspace_id) = ($1, $2) AND active AND role = 'admin'")
        .bind(scope.organization_id).bind(scope.workspace_id).fetch_all(&mut **tx).await?;
    let mut recipients = Vec::new();
    for candidate in candidates {
        match authz.workspace_admission(tx, human(candidate), scope).await {
            Ok(admission)
                if admission.administrator()
                    && admission
                        .authorize(candidate, WorkspaceAction::Read)
                        .is_ok() =>
            {
                recipients.push(candidate);
            }
            Ok(_) | Err(AuthorityError::Denied) => (),
            Err(error) => return Err(error),
        }
    }
    Ok(recipients)
}

fn notices(
    scope: WorkspaceScope,
    anchor: (&str, Uuid),
    kind: &str,
    source: Uuid,
    reason: &str,
    recipients: Vec<Uuid>,
) -> impl Iterator<Item = NotificationInput> {
    let (anchor_kind, anchor_id) = anchor;
    recipients
        .into_iter()
        .map(move |account| NotificationInput {
            id: Uuid::new_v4(),
            scope,
            recipient_account_id: account,
            category: NotificationCategory::System,
            reason: reason.into(),
            anchor_kind: anchor_kind.into(),
            anchor_id,
            source_kind: kind.into(),
            source_id: source,
            gate_id: None,
            message_id: None,
            comment_id: None,
            title: None,
            body: None,
            created_at: None,
        })
}

#[expect(
    clippy::too_many_lines,
    reason = "one fenced automation admission with early rollback paths"
)]
async fn pass_one(jobs: &JobRunner, pool: &PgPool, kind: Kind, key: Key) -> Result<Attempt> {
    let scope = key.scope();
    let dispatch = jobs.dispatch();
    let Some(before) = preflight(pool, kind, key).await? else {
        return Ok(Attempt::Stale);
    };
    let probes = stream::iter(before.targets.iter().copied())
        .map(|target| async move { (target, probe(dispatch, scope, target).await) })
        .buffer_unordered(PARALLEL)
        .collect::<Vec<_>>()
        .await;

    let lane = dispatch.auth.admit_workspace_worker(scope).await;
    let authority = dispatch.auth.authority();
    let mut tx = pool.begin().await?;
    if !try_lock_accounts(&mut tx, &before.accounts).await?
        || !authority
            .try_lock_org_shared(&mut tx, scope.organization_id)
            .await?
    {
        tx.rollback().await?;
        tracing::debug!(queue = "automation", skipped_busy = 1, "authority busy");
        return Ok(Attempt::Busy);
    }
    let suspended = match authority
        .check_write_access(&mut tx, scope.organization_id)
        .await
    {
        Ok(()) => false,
        Err(AuthorityError::OrganizationSuspended) => true,
        Err(error) => return Err(error.into()),
    };
    if !try_lock_workspace(&mut tx, scope).await? {
        tx.rollback().await?;
        tracing::debug!(queue = "automation", skipped_busy = 1, "authority busy");
        return Ok(Attempt::Busy);
    }
    match kind.lock(&mut tx, key).await {
        Ok(true) => (),
        Ok(false) => {
            tx.rollback().await?;
            return Ok(Attempt::Stale);
        }
        Err(AutomationError::Database(error)) if crate::authority::lock_busy(&error) => {
            tx.rollback().await?;
            tracing::debug!(queue = "automation", skipped_busy = 1, "occurrence busy");
            return Ok(Attempt::Busy);
        }
        Err(error) => return Err(error),
    }
    let Some(item) = kind.load(&mut tx, key).await? else {
        tx.rollback().await?;
        return Ok(Attempt::Stale);
    };
    let now: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut *tx)
        .await?;
    if item.revision() != before.revision
        || item.deadline() != Some(before.deadline)
        || before.deadline > now
    {
        tx.rollback().await?;
        return Ok(Attempt::Stale);
    }
    if suspended {
        // This only parks already-durable work; suspension permits no reservation.
        return defer(tx, kind, key, now, true).await;
    }
    if item.superseded() {
        update_trigger(
            &mut tx,
            key,
            now,
            Decision::Superseded("configuration_changed"),
        )
        .await?;
        tx.commit().await?;
        return Ok(Attempt::Performed(1));
    }
    let live = targets(&mut tx, scope, item.targets()).await?;
    if accounts(&mut tx, scope, &item, &live)
        .await?
        .iter()
        .any(|account| before.accounts.binary_search(account).is_err())
    {
        tx.rollback().await?;
        return Ok(Attempt::Stale);
    }

    if pause_hidden_trigger(&mut tx, scope, &item, now).await? {
        tx.commit().await?;
        return Ok(Attempt::Performed(1));
    }
    let anchor = item.anchor();
    let decision = if !anchor.visible(&mut tx, scope).await? {
        Decision::Superseded("anchor_archived")
    } else if matches!(kind, Kind::Schedule) && overlap(&mut tx, key).await? {
        Decision::Overlap
    } else {
        choose(&mut tx, dispatch, scope, &item, &live, &probes).await?
    };
    if matches!(decision, Decision::Defer) {
        return defer(tx, kind, key, now, false).await;
    }
    commit_firing(
        jobs,
        tx,
        Firing {
            kind,
            key,
            item,
            now,
        },
        decision,
        lane,
    )
    .await
}

async fn pause_hidden_trigger(
    tx: &mut Tx<'_>,
    scope: WorkspaceScope,
    item: &Occurrence,
    now: OffsetDateTime,
) -> Result<bool> {
    let Occurrence::Trigger(_, config) = item else {
        return Ok(false);
    };
    if config.anchor().visible(tx, scope).await? {
        return Ok(false);
    }
    sqlx::query(
        "UPDATE event_triggers SET state='paused',updated_at=$4
        WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND state='active'",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(config.id)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    super::Resource::Trigger
        .supersede(
            tx,
            scope,
            super::RunFilter::Configurations(&[config.id]),
            "anchor_archived",
            now,
        )
        .await?;
    Ok(true)
}

async fn defer(
    mut tx: Tx<'_>,
    kind: Kind,
    key: Key,
    now: OffsetDateTime,
    suspended: bool,
) -> Result<Attempt> {
    let retry = now
        + if suspended {
            SUSPENSION_RETRY_DELAY
        } else {
            RETRY_DELAY
        };
    let query = match kind {
        Kind::Schedule => {
            "UPDATE schedules SET retry_at = $4, write_suspension_retry_at = $5
            WHERE (organization_id, workspace_id, id) = ($1, $2, $3)"
        }
        Kind::Trigger => {
            "UPDATE trigger_runs SET retry_at = $4, write_suspension_retry_at = $5
            WHERE (organization_id, workspace_id, id) = ($1, $2, $3)"
        }
    };
    sqlx::query(query)
        .bind(key.organization_id)
        .bind(key.workspace_id)
        .bind(key.id)
        .bind(retry)
        .bind(suspended.then_some(retry))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Attempt::Performed(0))
}

struct Firing {
    kind: Kind,
    key: Key,
    item: Occurrence,
    now: OffsetDateTime,
}

#[expect(
    clippy::too_many_lines,
    reason = "one atomic run, delivery, and Inbox settlement"
)]
async fn commit_firing(
    jobs: &JobRunner,
    mut tx: Tx<'_>,
    firing: Firing,
    mut decision: Decision,
    lane: tokio::sync::MutexGuard<'_, ()>,
) -> Result<Attempt> {
    let Firing {
        kind,
        key,
        item,
        now,
    } = &firing;
    let (kind, key, now) = (*kind, *key, *now);
    let dispatch = jobs.dispatch();
    let authz = dispatch.auth.authority().authorizer();
    let scope = key.scope();
    let anchor = item.anchor();
    let (authorizer_account, authorizer_principal) = item.authorizer();
    let human_authorizer = if let Some(principal) = authorizer_principal {
        admission::member_account(&mut tx, scope, principal).await?
    } else {
        authorizer_account
    };
    let mut actor = item.actor();
    if matches!(kind, Kind::Schedule) && human_authorizer.is_some() {
        actor.0 = "member";
    }
    let (board, logical_project) =
        admission::project_anchor(&mut tx, scope, anchor.card, anchor.board).await?;
    let mut effects = ObserverEffects::default();
    let mut route = None;
    if let Decision::Selected(target, managed) = decision {
        let guard = admission::GuardCheck {
            scope,
            card: anchor.card.zip(board),
            agent_initiated: actor.0 == "agent",
            target: target.id,
            source: Uuid::new_v4(),
            now,
        };
        if let Some((reason, source)) =
            admission::guard_reservation(&mut tx, authz, guard, &mut effects).await?
        {
            decision = Decision::Guard(reason);
            if anchor.card.is_none() {
                let recipients = notice_recipients(&mut tx, authz, scope, human_authorizer).await?;
                let anchor = board.map_or_else(|| item.config_anchor(), |board| ("board", board));
                effects
                    .notices
                    .extend(notices(scope, anchor, reason, source, reason, recipients));
            }
        } else {
            route = Some(admission::reservation_route(managed, logical_project));
        }
    }
    let settlement = match item {
        Occurrence::Schedule(schedule) => {
            finish_schedule(&mut tx, dispatch, key, schedule, now, decision, board).await?
        }
        Occurrence::Trigger(run, _) => {
            update_trigger(&mut tx, key, now, decision).await?;
            Settlement {
                run: run.id,
                correlation: run.correlation_id,
                causation: Some(run.source_event_id),
                circuit_pause: false,
            }
        }
    };
    if let Decision::Selected(target, _) = decision {
        reserve(
            &mut tx,
            Reservation {
                key,
                kind,
                item,
                settlement: &settlement,
                target,
                route: route.expect("selected target has a frozen route"),
                board,
                actor,
                now,
            },
        )
        .await?;
    }
    effects.notices.extend(
        failure_notices(
            &mut tx,
            authz,
            &firing,
            decision,
            &settlement,
            human_authorizer,
        )
        .await?,
    );
    commit_notices(jobs, tx, scope, effects.notices, lane).await?;
    dispatch
        .auth
        .publish_usage(match kind {
            Kind::Schedule => crate::UsageEvent::ScheduleRun {
                scope,
                run_id: settlement.run,
            },
            Kind::Trigger => crate::UsageEvent::TriggerRun {
                scope,
                run_id: settlement.run,
            },
        })
        .await;
    Ok(Attempt::Performed(1))
}

async fn commit_notices(
    jobs: &JobRunner,
    mut tx: Tx<'_>,
    scope: WorkspaceScope,
    notices: Vec<NotificationInput>,
    lane: tokio::sync::MutexGuard<'_, ()>,
) -> Result<()> {
    let mut recipients: Vec<_> = notices
        .iter()
        .map(|notice| notice.recipient_account_id)
        .collect();
    recipients.sort_unstable();
    recipients.dedup();
    let batch = inbox::record_batch(&mut tx, scope, notices).await?;
    tx.commit().await?;
    drop(lane);
    crate::dispatch::ObserverEffects::committed(batch.next_wake_at);
    for recipient in recipients {
        inbox::hint(jobs, scope, recipient).await;
    }
    Ok(())
}

async fn failure_notices(
    tx: &mut Tx<'_>,
    authz: Authorizer,
    firing: &Firing,
    decision: Decision,
    settlement: &Settlement,
    human_authorizer: Option<Uuid>,
) -> Result<Vec<NotificationInput>> {
    let Firing {
        kind, key, item, ..
    } = firing;
    let scope = key.scope();
    let mut output = Vec::new();
    if matches!(decision, Decision::Failed) {
        let recipients = notice_recipients(tx, authz, scope, human_authorizer).await?;
        output.extend(notices(
            scope,
            item.config_anchor(),
            kind.source(),
            settlement.run,
            "authority_denied",
            recipients,
        ));
    }
    if settlement.circuit_pause {
        let recipients = notice_recipients(tx, authz, scope, None).await?;
        output.extend(notices(
            scope,
            item.config_anchor(),
            "schedule_circuit_pause",
            settlement.run,
            "schedule_paused",
            recipients,
        ));
    }
    Ok(output)
}

pub(crate) struct AutomationPass {
    schedules: Sweep,
    triggers: Sweep,
}

impl AutomationPass {
    // The dispatch pass can open a Card gate and commit additional matches.
    // Query deadlines after it finishes so those matches wake the next pass.
    pub(crate) async fn outcome(
        self,
        pool: &PgPool,
        backoffs: &QueueBackoffs,
    ) -> Result<DueJobOutcome> {
        let (schedule, trigger) = tokio::try_join!(
            Queue::Schedule.wake(pool, &self.schedules, backoffs),
            Queue::Trigger.wake(pool, &self.triggers, backoffs),
        )?;
        Ok(DueJobOutcome {
            processed: self.schedules.processed + self.triggers.processed,
            next_wake_at: schedule.into_iter().chain(trigger).min(),
        })
    }
}

pub(crate) async fn run_due(
    jobs: &JobRunner,
    pool: &PgPool,
    max: u32,
    deadline: Instant,
) -> Result<AutomationPass> {
    let (schedules, triggers) = tokio::try_join!(
        Queue::Schedule.scan(pool, "", max, PARALLEL / 2, deadline, |key| pass_one(
            jobs,
            pool,
            Kind::Schedule,
            key
        )),
        Queue::Trigger.scan(pool, "", max, PARALLEL / 2, deadline, |key| pass_one(
            jobs,
            pool,
            Kind::Trigger,
            key
        )),
    )?;
    Ok(AutomationPass {
        schedules,
        triggers,
    })
}
