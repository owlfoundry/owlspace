use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::authority::{
    AuthorityError, Authorizer, DispatchAction, WorkspaceAction, WorkspaceScope,
};

use super::{Agent, Anchor, ObserverEffects, PRODUCTION, guard, human, route, store};

pub(crate) async fn member_account(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    principal: Uuid,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar("SELECT m.account_id FROM principals p JOIN members m
        ON (m.organization_id, m.workspace_id, m.id) = (p.organization_id, p.workspace_id, p.member_id)
        WHERE (p.organization_id, p.workspace_id, p.id) = ($1, $2, $3)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(principal).fetch_optional(&mut **tx).await
}

pub(crate) async fn authorize_target(
    tx: &mut Transaction<'_, Postgres>,
    authz: Authorizer,
    scope: WorkspaceScope,
    authorizer: (Option<Uuid>, Option<Uuid>),
    target: Uuid,
    anchored: bool,
) -> Result<(), AuthorityError> {
    let agent = Agent::load(tx, scope, target)
        .await?
        .ok_or(AuthorityError::Denied)?;
    if !agent.has("read") || !agent.delivery_purposes.iter().any(|p| p == "automation") {
        return Err(AuthorityError::Denied);
    }
    let (account, principal) = authorizer;
    let human_account = if let Some(principal) = principal {
        member_account(tx, scope, principal).await?
    } else {
        account
    };
    let account = if let Some(account) = human_account {
        let admitted = authz
            .workspace(tx, human(account), scope, WorkspaceAction::AutomationWrite)
            .await?;
        if let Some(principal) = principal
            && admitted.principal_id != Some(principal)
        {
            return Err(AuthorityError::Denied);
        }
        account
    } else {
        let principal = principal.ok_or(AuthorityError::Denied)?;
        let actor = Agent::load(tx, scope, principal)
            .await?
            .ok_or(AuthorityError::Denied)?;
        if !actor.has("automation_write") || (anchored && !actor.has("read")) {
            return Err(AuthorityError::Denied);
        }
        let owner = actor.owner_account_id.ok_or(AuthorityError::Denied)?;
        authz
            .agent_owner(tx, scope, owner, WorkspaceAction::AutomationWrite)
            .await?;
        authz
            .check_dispatch_group(tx, scope, Some(principal), agent.machine_id)
            .await?;
        owner
    };
    authz
        .dispatch_target_locked(
            tx,
            human(account),
            scope,
            DispatchAction {
                machine_id: agent.machine_id,
                agent_id: Some(target),
            },
        )
        .await?;
    Ok(())
}

pub(crate) async fn carrier_available(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    machine: Uuid,
) -> Result<bool, sqlx::Error> {
    Ok(store::carrier_for_commit(tx, scope, machine)
        .await?
        .is_some())
}

pub(crate) async fn project_anchor(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    card: Option<Uuid>,
    board: Option<Uuid>,
) -> Result<(Option<Uuid>, Option<Uuid>), sqlx::Error> {
    route::automation_anchor(tx, scope, card, board).await
}

pub(crate) async fn reservation_route(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    machine: Uuid,
    managed: bool,
    logical_project: Option<Uuid>,
) -> Result<(&'static str, Option<Uuid>), sqlx::Error> {
    if managed {
        return Ok(("managed", None));
    }
    let project = route::project_for_machine(tx, scope, machine, logical_project).await?;
    Ok((
        if project.is_some() {
            "project"
        } else {
            "greenfield"
        },
        project,
    ))
}

pub(crate) struct GuardCheck {
    pub scope: WorkspaceScope,
    pub card: Option<(Uuid, Uuid)>,
    pub agent_initiated: bool,
    pub target: Uuid,
    pub source: Uuid,
    pub now: OffsetDateTime,
}

pub(crate) async fn guard_reservation(
    tx: &mut Transaction<'_, Postgres>,
    authz: Authorizer,
    input: GuardCheck,
    effects: &mut ObserverEffects,
) -> Result<Option<(&'static str, Uuid)>, AuthorityError> {
    let anchor = input.card.map(|(id, board)| Anchor::Card {
        id,
        board,
        generation: None,
    });
    let counter = if let Some(anchor) = anchor.filter(|_| input.agent_initiated) {
        let (policy, counter) = guard::prepare(tx, input.scope, anchor).await?;
        if counter.as_ref().is_some_and(guard::Counter::paused) {
            return Ok(Some(("loop_guard_hard_stop", input.source)));
        }
        counter.map(|counter| (anchor, policy, counter))
    } else {
        None
    };
    if let Some((reason, source)) =
        guard::rate_denial(tx, input.scope, input.target, input.now, PRODUCTION.rates).await?
    {
        if let Some(anchor) = anchor {
            guard::notice(tx, authz, input.scope, anchor, reason, source, effects).await?;
        }
        return Ok(Some((reason, source)));
    }
    if let Some((anchor, policy, counter)) = counter {
        for (emit, reason) in counter.admit(tx, input.scope, policy).await? {
            if emit {
                guard::notice(
                    tx,
                    authz,
                    input.scope,
                    anchor,
                    reason,
                    input.source,
                    effects,
                )
                .await?;
            }
        }
    }
    Ok(None)
}

// Legacy policy and route mutations can supersede a reservation before the
// run-aware claim path is involved. Settle both rows under the same fence.
pub(super) async fn settle_superseded_runs(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<(), sqlx::Error> {
    for query in [
        "UPDATE schedule_runs r SET state='superseded', reason=d.reason, retry_at=NULL,
             terminal_at=d.updated_at, updated_at=d.updated_at
         FROM deliveries d WHERE (r.organization_id,r.workspace_id,r.id)=(d.organization_id,d.workspace_id,d.schedule_run_id)
             AND (r.organization_id,r.workspace_id)=($1,$2) AND r.state IN ('pending','running') AND d.state='superseded'",
        "UPDATE trigger_runs r SET state='superseded', reason=d.reason, retry_at=NULL,
             terminal_at=d.updated_at, updated_at=d.updated_at, live_event_id=NULL
         FROM deliveries d WHERE (r.organization_id,r.workspace_id,r.id)=(d.organization_id,d.workspace_id,d.trigger_run_id)
             AND (r.organization_id,r.workspace_id)=($1,$2) AND r.state IN ('pending','running') AND d.state='superseded'",
    ] {
        sqlx::query(query).bind(scope.organization_id).bind(scope.workspace_id).execute(&mut *db).await?;
    }
    Ok(())
}

pub(super) async fn anchor(
    tx: &mut Transaction<'_, Postgres>,
    key: store::Key,
    d: &store::Delivery,
) -> super::lifecycle::Result<Option<store::AnchorState>> {
    let s = key.scope;
    if d.state == "claimed" {
        return Ok(Some(store::AnchorState {
            project: d.project_id,
            dm_owner: None,
        }));
    }
    // Once schedules complete their configuration at firing, before an executor can claim.
    let current: bool = if let Some(run) = d.schedule_run_id {
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM schedule_runs r JOIN schedules s
            ON (s.organization_id,s.workspace_id,s.id)=(r.organization_id,r.workspace_id,r.schedule_id)
            WHERE (r.organization_id,r.workspace_id,r.id)=($1,$2,$3) AND r.state='pending'
              AND r.selected_agent_id=$4 AND s.state NOT IN ('paused','deleted') AND s.revision=r.schedule_revision)")
            .bind(s.organization_id).bind(s.workspace_id).bind(run).bind(d.target_agent_id).fetch_one(&mut **tx).await?
    } else {
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM trigger_runs r JOIN event_triggers t
            ON (t.organization_id,t.workspace_id,t.id)=(r.organization_id,r.workspace_id,r.trigger_id)
            WHERE (r.organization_id,r.workspace_id,r.id)=($1,$2,$3) AND r.state='pending'
              AND r.selected_agent_id=$4 AND t.state='active' AND t.revision=r.trigger_revision
              AND (t.board_id IS NULL OR EXISTS (SELECT 1 FROM boards b
                  WHERE (b.organization_id,b.workspace_id,b.id)=(t.organization_id,t.workspace_id,t.board_id) AND b.archived_at IS NULL))
              AND (t.to_column_id IS NULL OR EXISTS (SELECT 1 FROM columns c
                  WHERE (c.organization_id,c.workspace_id,c.board_id,c.id)=(t.organization_id,t.workspace_id,t.board_id,t.to_column_id)
                    AND c.archived_at IS NULL)))")
            .bind(s.organization_id).bind(s.workspace_id).bind(d.trigger_run_id).bind(d.target_agent_id).fetch_one(&mut **tx).await?
    };
    if !current {
        return Ok(None);
    }
    Ok(sqlx::query_as("SELECT COALESCE(c.project_id,b.project_id,w.default_project_id) AS project,NULL::uuid AS dm_owner
        FROM workspaces w
        LEFT JOIN cards c ON (c.organization_id,c.workspace_id,c.id)=(w.organization_id,w.id,$3)
        LEFT JOIN boards b ON (b.organization_id,b.workspace_id,b.id)=(w.organization_id,w.id,COALESCE(c.board_id,$4))
        WHERE (w.organization_id,w.id)=($1,$2) AND w.status='active'
            AND ($3::uuid IS NULL OR (c.id IS NOT NULL AND c.archived_at IS NULL))
            AND (COALESCE(c.board_id,$4) IS NULL OR (b.id IS NOT NULL AND b.archived_at IS NULL))")
        .bind(s.organization_id).bind(s.workspace_id).bind(d.card_id).bind(d.board_id)
        .fetch_optional(&mut **tx).await?)
}

pub(super) async fn mark_running(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    d: &store::Delivery,
    now: OffsetDateTime,
) -> Result<(), sqlx::Error> {
    let (query, run) = if let Some(id) = d.schedule_run_id {
        (
            "UPDATE schedule_runs SET state='running', updated_at=$4, retry_at=NULL
           WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND state='pending'",
            id,
        )
    } else if let Some(id) = d.trigger_run_id {
        (
            "UPDATE trigger_runs SET state='running', updated_at=$4, retry_at=NULL
           WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND state='pending'",
            id,
        )
    } else {
        return Ok(());
    };
    sqlx::query(query)
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(run)
        .bind(now)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub(super) async fn recipients(
    auth: &crate::auth::AuthService,
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    d: &store::Delivery,
) -> super::lifecycle::Result<Vec<Uuid>> {
    if !run_visible(tx, scope, d).await? {
        return Ok(Vec::new());
    }
    let account = if let Some(principal) = d.authorizer_principal_id {
        member_account(tx, scope, principal).await?
    } else {
        d.authorizer_account_id
    };
    Ok(crate::automation::runner::notice_recipients(
        tx,
        auth.authority().authorizer(),
        scope,
        account,
    )
    .await?)
}

async fn run_visible(
    tx: &mut PgConnection,
    scope: WorkspaceScope,
    d: &store::Delivery,
) -> Result<bool, sqlx::Error> {
    crate::automation::Anchor {
        board: d.board_id,
        card: d.card_id,
        column: None,
    }
    .visible(tx, scope)
    .await
}

pub(super) fn run_anchor(d: &store::Delivery) -> (&'static str, Uuid) {
    d.schedule_run_id.map_or_else(
        || ("trigger_run", d.trigger_run_id.expect("automation run")),
        |id| ("schedule_run", id),
    )
}

pub(super) async fn settle(
    auth: &crate::auth::AuthService,
    tx: &mut Transaction<'_, Postgres>,
    key: store::Key,
    d: &store::Delivery,
    state: &str,
    reason: &str,
) -> super::lifecycle::Result<crate::kanban::DeliveryEffects> {
    use crate::{
        automation::Revision,
        inbox::{self, NotificationCategory, NotificationInput},
    };
    let s = key.scope;
    let failed = state == "failed";
    let (kind, run) = run_anchor(d);
    let now = store::now(tx).await?;
    let paused: Option<Revision> = if d.schedule_run_id.is_some() {
        let (schedule, revision): (Uuid, i64) = sqlx::query_as(
            "UPDATE schedule_runs SET state=$4, reason=$5, terminal_at=$6, updated_at=$6, retry_at=NULL
             WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND terminal_at IS NULL
             RETURNING schedule_id,schedule_revision",
        ).bind(s.organization_id).bind(s.workspace_id).bind(run).bind(state).bind(reason).bind(now)
            .fetch_one(&mut **tx).await?;
        if state == "superseded" {
            // A business skip closes this run without changing a recurring failure streak.
            return Ok(crate::kanban::DeliveryEffects::default());
        }
        let paused: Option<bool> = sqlx::query_scalar(
            "UPDATE schedules SET consecutive_failures=CASE WHEN $5 THEN consecutive_failures+1 ELSE 0 END,
                state=CASE WHEN $5 AND consecutive_failures+1>=failure_limit THEN 'paused' ELSE state END,
                next_run_at=CASE WHEN $5 AND consecutive_failures+1>=failure_limit THEN NULL ELSE next_run_at END,
                retry_at=CASE WHEN $5 AND consecutive_failures+1>=failure_limit THEN NULL ELSE retry_at END,
                updated_at=$6
             WHERE (organization_id,workspace_id,id,revision)=($1,$2,$3,$4) AND state='active' AND kind<>'once'
             RETURNING state='paused'",
        ).bind(s.organization_id).bind(s.workspace_id).bind(schedule).bind(revision).bind(failed).bind(now)
            .fetch_optional(&mut **tx).await?;
        (paused == Some(true)).then_some(Revision {
            id: schedule,
            revision,
        })
    } else {
        sqlx::query("UPDATE trigger_runs SET state=$4, reason=$5, terminal_at=$6, updated_at=$6, retry_at=NULL, live_event_id=NULL
             WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND terminal_at IS NULL")
            .bind(s.organization_id).bind(s.workspace_id).bind(run).bind(state).bind(reason).bind(now)
            .execute(&mut **tx).await?;
        None
    };
    if !failed {
        return Ok(crate::kanban::DeliveryEffects::default());
    }
    let mut recipients = recipients(auth, tx, s, d).await?;
    let notice = |account, (anchor_kind, anchor_id): (&str, Uuid), source: &str, reason: &str| {
        NotificationInput {
            id: Uuid::new_v4(),
            scope: s,
            recipient_account_id: account,
            category: NotificationCategory::System,
            reason: reason.into(),
            anchor_kind: anchor_kind.into(),
            anchor_id,
            source_kind: source.into(),
            source_id: run,
            gate_id: None,
            message_id: None,
            comment_id: None,
            title: None,
            body: None,
            created_at: Some(now),
        }
    };
    let mut notices: Vec<_> = recipients
        .iter()
        .map(|&account| notice(account, (kind, run), "automation_failure", reason))
        .collect();
    if let Some(revision) = paused {
        crate::automation::audit_circuit_pause(tx, s, revision, run).await?;
        if run_visible(tx, s, d).await? {
            let admins = crate::automation::runner::notice_recipients(
                tx,
                auth.authority().authorizer(),
                s,
                None,
            )
            .await?;
            notices.extend(admins.iter().map(|&account| {
                notice(
                    account,
                    ("schedule", revision.id),
                    "schedule_circuit_pause",
                    "schedule_paused",
                )
            }));
            recipients.extend(admins);
        }
    }
    let batch = inbox::record_batch(tx, s, notices).await?;
    Ok((
        recipients.into_iter().collect(),
        crate::events::ReplayEffects::with_wake(batch.next_wake_at),
    ))
}
