//! Durable admission for work and attention. Transport drains committed reservations separately.

pub(crate) mod automation;
pub(crate) mod context;
pub use context::DeliveryInstructionsProvider;
mod drain;
mod guard;
mod input;
mod lifecycle;
mod managed;
mod status;
mod store;
mod tool_caller;
pub use drain::DrainWorker;
pub(crate) use drain::run;
pub(crate) use input::ChannelMessage;
pub use input::{AutomationInput, CardInput, ChannelInput, DeliveryInput, SourceInput};
pub use lifecycle::{
    AttemptFence, AttentionBlocker, BusinessSkipReason, CarrierFence, Claim, ClaimFence,
    Completion, CompletionOutcome, DeliveryError, Dispatch, HeldClaim, Reconciliation, Refusal,
    TransportDisposition,
};
pub(crate) use lifecycle::{RunAnchor, RunNotifier};
pub use managed::*;
pub use status::{AgentPresence, TaskObservation, TaskStatus};
pub(crate) use status::{
    MentionAnchor, MentionOutcomes, binding_presence, busy_agents, card_tasks, channel_activities,
    intervention_reason, mention_deliveries, mention_outcomes, resolve_presence, retryable_reason,
};
pub use tool_caller::ManagedToolCaller;
pub(crate) use tool_caller::ToolAccess;
mod observe;
mod policy;
mod retry;
mod route;
pub(crate) use route::{RouteChange, supersede_routes};

pub(crate) use guard::policy as effective_guard;
pub use guard::{
    EffectiveGuard, GuardOverrides, RateLimit, RatePolicy, Threshold, ThresholdSource,
};
pub use policy::{DispatchPolicies, PolicyError};

use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    authority::{
        AuthorityError, Authorizer, DispatchAction, HumanCaller, WorkspaceAction, WorkspaceScope,
    },
    inbox::NotificationInput,
};

pub(crate) const MANAGED_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

pub(crate) static PRODUCTION: DispatchObserver = DispatchObserver::new(RatePolicy::DEFAULT);

#[derive(Default)]
pub struct ObserverEffects {
    pub notices: Vec<NotificationInput>,
    pub next_wake_at: Option<OffsetDateTime>,
}

impl ObserverEffects {
    pub(crate) fn committed(wake: Option<OffsetDateTime>) {
        if let Some(wake) = wake {
            crate::jobs::record_committed_wake(wake);
        }
    }

    pub(crate) fn wake(&mut self, time: OffsetDateTime) {
        self.next_wake_at = Some(self.next_wake_at.map_or(time, |prior| prior.min(time)));
    }
}

pub struct DispatchObserver {
    rates: RatePolicy,
}

impl DispatchObserver {
    #[must_use]
    pub const fn new(rates: RatePolicy) -> Self {
        Self { rates }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Initiator {
    Human {
        account: Uuid,
        principal: Option<Uuid>,
    },
    Agent(Uuid),
    Managed {
        agent: Uuid,
        authorizer: (Option<Uuid>, Option<Uuid>),
    },
    System,
}

impl Initiator {
    pub(crate) fn fields(self) -> (&'static str, Option<Uuid>, Option<Uuid>) {
        match self {
            Self::Human { account, principal } => {
                ("member", principal.is_none().then_some(account), principal)
            }
            Self::Agent(principal)
            | Self::Managed {
                agent: principal, ..
            } => ("agent", None, Some(principal)),
            Self::System => ("system", None, None),
        }
    }

    pub(crate) fn authority(self) -> Identity {
        let (account, principal) = if let Self::Managed { authorizer, .. } = self {
            authorizer
        } else {
            let (_, account, principal) = self.fields();
            (account, principal)
        };
        Identity { account, principal }
    }

    fn agent(self) -> Option<Uuid> {
        match self {
            Self::Agent(id) | Self::Managed { agent: id, .. } => Some(id),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Identity {
    pub(crate) account: Option<Uuid>,
    pub(crate) principal: Option<Uuid>,
}

#[derive(Clone, Copy)]
enum Anchor {
    Card {
        id: Uuid,
        board: Uuid,
        generation: Option<i64>,
    },
    Channel {
        id: Uuid,
        epoch: i64,
    },
}

impl Anchor {
    const fn ids(self) -> (Option<Uuid>, Option<Uuid>, Option<Uuid>) {
        match self {
            Self::Card { id, board, .. } => (Some(id), Some(board), None),
            Self::Channel { id, .. } => (None, None, Some(id)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Input {
    Work,
    Mention,
    Ambient,
    Dm,
}

impl Input {
    const fn purpose(self) -> &'static str {
        if matches!(self, Self::Work) {
            "work"
        } else {
            "attention"
        }
    }
    const fn name(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Mention => "explicit_mention",
            Self::Ambient => "ambient",
            Self::Dm => "dm",
        }
    }
}

#[derive(sqlx::FromRow)]
struct Agent {
    machine_id: Uuid,
    owner_account_id: Option<Uuid>,
    permissions: Vec<String>,
    delivery_purposes: Vec<String>,
    managed: bool,
}

impl Agent {
    fn has(&self, permission: &str) -> bool {
        self.permissions.iter().any(|p| p == permission)
    }

    async fn load(
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        id: Uuid,
    ) -> Result<Option<Self>, sqlx::Error> {
        sqlx::query_as("SELECT a.machine_id, a.owner_account_id, a.permissions, a.delivery_purposes,
            m.kind='managed_service' AS managed FROM agents a
            JOIN workspace_machines b ON (b.organization_id,b.workspace_id,b.machine_id)=(a.organization_id,a.workspace_id,a.machine_id)
            JOIN machines m ON (m.organization_id,m.id)=(a.organization_id,a.machine_id)
            WHERE (a.organization_id,a.workspace_id,a.id)=($1,$2,$3) AND a.removed_at IS NULL AND a.disabled_at IS NULL AND b.detached_at IS NULL
            AND (a.ownership_mode='workspace_shared' OR EXISTS (SELECT 1 FROM agent_credentials c WHERE
                (c.organization_id,c.workspace_id,c.agent_id,c.credential_version)=(a.organization_id,a.workspace_id,a.id,a.credential_version)
                AND c.revoked_at IS NULL))")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_optional(&mut **tx).await
    }
}

struct Reservation<'a> {
    anchor: Anchor,
    input: Input,
    target: Uuid,
    source_kind: Option<&'a str>,
    source_id: Option<Uuid>,
    source_revision: Option<i64>,
    latest_id: Option<Uuid>,
    latest_seq: Option<i64>,
    actor: Initiator,
    authorizer: Identity,
    correlation: Uuid,
    causation: Option<Uuid>,
    project: Option<Uuid>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReservationResult {
    Reserved(Uuid),
    Existing(Uuid),
    Suppressed,
}

impl DispatchObserver {
    #[expect(
        clippy::too_many_lines,
        reason = "Admission, guard accounting, and reservation share one transaction"
    )]
    async fn reserve(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        authz: Authorizer,
        scope: WorkspaceScope,
        input: Reservation<'_>,
        effects: &mut ObserverEffects,
    ) -> Result<ReservationResult, AuthorityError> {
        let target = match authorize_reservation(
            tx,
            authz,
            scope,
            input.authorizer,
            input.target,
            input.input.purpose(),
        )
        .await
        {
            Ok(target) => target,
            Err(AuthorityError::Denied) => return Ok(ReservationResult::Suppressed),
            Err(error) => return Err(error),
        };
        if input.input.purpose() == "attention" {
            let channel = input.anchor.ids().2;
            if let Initiator::Managed { agent, .. } = input.actor
                && !store::managed_attention_sender(
                    tx,
                    authz,
                    scope,
                    agent,
                    (input.target, target.machine_id),
                    input.authorizer,
                    channel,
                )
                .await?
            {
                return Ok(ReservationResult::Suppressed);
            }
            if target.owner_account_id.is_none()
                && store::attention_triggerer(
                    tx,
                    authz,
                    scope,
                    input.actor.authority(),
                    channel,
                    input.target,
                )
                .await?
                .is_none()
            {
                return Ok(ReservationResult::Suppressed);
            }
        }
        let (card, generation) = match input.anchor {
            Anchor::Card { id, generation, .. } => (Some(id), generation),
            Anchor::Channel { .. } => (None, None),
        };
        let same_source = sqlx::query_scalar("SELECT id FROM deliveries WHERE (organization_id,workspace_id,purpose,source_kind,source_id,target_agent_id)
            =($1,$2,$3,$4,$5,$6) AND source_revision IS NOT DISTINCT FROM $7 AND retry_of_delivery_id IS NULL")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(input.input.purpose()).bind(input.source_kind)
            .bind(input.source_id).bind(input.target).bind(input.source_revision).fetch_optional(&mut **tx).await?;
        if let Some(id) = same_source {
            return Ok(ReservationResult::Existing(id));
        }
        if input.input == Input::Work {
            let live = sqlx::query_scalar("SELECT id FROM deliveries WHERE (organization_id,workspace_id,card_id,eligibility_generation)=($1,$2,$3,$4)
                AND purpose='work' AND state IN ('pending','offered','receipted','claimed')")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(generation).fetch_optional(&mut **tx).await?;
            if let Some(id) = live {
                return Ok(ReservationResult::Existing(id));
            }
        }
        let (policy, counter) = if input.actor.agent().is_some() && input.input != Input::Dm {
            let (policy, counter) = guard::prepare(tx, scope, input.anchor).await?;
            (Some(policy), counter)
        } else {
            (None, None)
        };
        if matches!(input.input, Input::Ambient | Input::Dm)
            && let Some((id, updated_at)) = coalesce(tx, scope, &input).await?
        {
            effects.wake(updated_at);
            return Ok(ReservationResult::Existing(id));
        }
        if counter.as_ref().is_some_and(guard::Counter::paused) {
            return Ok(ReservationResult::Suppressed);
        }
        let now: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(&mut **tx)
            .await?;
        if let Some((reason, source)) =
            guard::rate_denial(tx, scope, input.target, now, self.rates).await?
        {
            guard::notice(tx, authz, scope, input.anchor, reason, source, effects).await?;
            return Ok(ReservationResult::Suppressed);
        }
        let route = reservation_route(tx, scope, &target, input.project).await?;
        let id = insert_reservation(tx, scope, &input, &target, route, now, None).await?;
        if let (Some(policy), Some(counter)) = (policy, counter) {
            for (emit, reason) in counter.admit(tx, scope, policy).await? {
                if emit {
                    guard::notice(tx, authz, scope, input.anchor, reason, id, effects).await?;
                }
            }
        }
        effects.wake(now);
        Ok(ReservationResult::Reserved(id))
    }
}

async fn coalesce(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    input: &Reservation<'_>,
) -> Result<Option<(Uuid, OffsetDateTime)>, sqlx::Error> {
    let (card, _, channel) = input.anchor.ids();
    let epoch = match input.anchor {
        Anchor::Channel { epoch, .. } => Some(epoch),
        Anchor::Card { .. } => None,
    };
    let (kind, actor_account, actor_principal) = input.actor.fields();
    // Only the newest input and its authority can change. The first reservation's
    // dedup identity, frozen route, and admission time remain stable.
    sqlx::query_as("UPDATE deliveries SET latest_input_id=$7,latest_input_seq=$8,
                actor_kind=$10,actor_account_id=$11,actor_principal_id=$12,
                authorizer_account_id=$13,authorizer_principal_id=$14,correlation_id=$15,causation_id=$16,status_dirty_generation=status_dirty_generation+1,
                status_dirty_at=clock_timestamp(),updated_at=clock_timestamp()
                WHERE (organization_id,workspace_id,id)=($1,$2,(
                    SELECT id FROM deliveries WHERE (organization_id,workspace_id,target_agent_id,input_kind)=($1,$2,$3,$4)
                      AND retry_of_delivery_id IS NULL
                      AND (card_id=$5 OR (channel_id=$6 AND thread_epoch=$9))
                      AND ((state='pending' AND (attempt_generation=0 OR ($4='dm' AND first_offered_at IS NULL)))
                           OR ($4='dm' AND state='parked'))
                    ORDER BY reserved_at,id LIMIT 1
                )) RETURNING id,updated_at")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(input.target).bind(input.input.name())
                .bind(card).bind(channel).bind(input.latest_id).bind(input.latest_seq).bind(epoch)
                .bind(kind).bind(actor_account).bind(actor_principal).bind(input.authorizer.account).bind(input.authorizer.principal)
                .bind(input.correlation).bind(input.causation).fetch_optional(&mut **tx).await
}

async fn reservation_route(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    target: &Agent,
    project: Option<Uuid>,
) -> Result<(&'static str, Option<Uuid>), sqlx::Error> {
    if target.managed {
        return Ok(("managed", None));
    }
    let project = route::project_for_machine(tx, scope, target.machine_id, project).await?;
    Ok((
        if project.is_some() {
            "project"
        } else {
            "greenfield"
        },
        project,
    ))
}

struct RetryReservation {
    parent: Uuid,
    range: Option<(i64, i64)>,
    account: Option<owlspace_types::dispatch::DeliveryAccountPin>,
}

async fn insert_reservation(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    input: &Reservation<'_>,
    target: &Agent,
    (route, project): (&str, Option<Uuid>),
    now: OffsetDateTime,
    retry: Option<RetryReservation>,
) -> Result<Uuid, sqlx::Error> {
    let (card, board, channel) = input.anchor.ids();
    let (generation, epoch) = match input.anchor {
        Anchor::Card { generation, .. } => (generation, None),
        Anchor::Channel { epoch, .. } => (None, Some(epoch)),
    };
    let (kind, actor_account, actor_principal) = input.actor.fields();
    let id = Uuid::new_v4();
    let parent = retry.as_ref().map(|retry| retry.parent);
    let (from, to) = retry.as_ref().and_then(|retry| retry.range).unzip();
    let pin = retry.and_then(|retry| retry.account);
    sqlx::query("INSERT INTO deliveries (organization_id, workspace_id, id, machine_id, target_agent_id, purpose,
            input_kind, source_kind, source_id, source_revision, latest_input_id, latest_input_seq, actor_kind, actor_account_id,
            actor_principal_id, authorizer_account_id, authorizer_principal_id, correlation_id, causation_id,
            card_id, board_id, eligibility_generation, channel_id, thread_epoch, route_mode, project_id, state, retry_at, reserved_at, updated_at, pending_since,
            retry_of_delivery_id,replay_from_seq,replay_to_seq,runtime_account_slot,runtime_account_generation,status_dirty_generation,status_dirty_at)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25,$26,'pending',$27,$27,$27,$27,
                $28,$29,$30,$31,$32,1,clock_timestamp())")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(target.machine_id).bind(input.target)
            .bind(input.input.purpose()).bind(input.input.name()).bind(input.source_kind).bind(input.source_id).bind(input.source_revision)
            .bind(input.latest_id).bind(input.latest_seq).bind(kind).bind(actor_account).bind(actor_principal)
            .bind(input.authorizer.account).bind(input.authorizer.principal).bind(input.correlation).bind(input.causation)
            .bind(card).bind(board).bind(generation).bind(channel).bind(epoch).bind(route).bind(project).bind(now)
            .bind(parent).bind(from).bind(to)
            .bind(pin.as_ref().and_then(|pin| pin.slot_id)).bind(pin.map(|pin| pin.generation))
            .execute(&mut **tx).await?;
    Ok(id)
}

pub(crate) async fn require_work_target(
    tx: &mut Transaction<'_, Postgres>,
    authz: Authorizer,
    scope: WorkspaceScope,
    initiator: Initiator,
    agent: Uuid,
) -> Result<(), AuthorityError> {
    authorize_reservation(tx, authz, scope, initiator.authority(), agent, "work").await?;
    Ok(())
}

pub(crate) async fn require_managed_work_target(
    tx: &mut Transaction<'_, Postgres>,
    authz: Authorizer,
    scope: WorkspaceScope,
    access: ToolAccess,
    target: Uuid,
) -> Result<(), AuthorityError> {
    let (account, principal) = access.authorizer;
    let target = authorize_reservation(
        tx,
        authz,
        scope,
        Identity { account, principal },
        target,
        "work",
    )
    .await?;
    require_managed_sender(tx, authz, scope, access.agent, target.machine_id).await
}

pub(crate) async fn require_managed_attention_target(
    tx: &mut Transaction<'_, Postgres>,
    authz: Authorizer,
    scope: WorkspaceScope,
    access: ToolAccess,
    target: Uuid,
) -> Result<(), AuthorityError> {
    let (account, principal) = access.authorizer;
    let target = authorize_reservation(
        tx,
        authz,
        scope,
        Identity { account, principal },
        target,
        "attention",
    )
    .await?;
    require_managed_sender(tx, authz, scope, access.agent, target.machine_id).await
}

pub(crate) async fn managed_directory_dispatch(
    tx: &mut Transaction<'_, Postgres>,
    authz: Authorizer,
    scope: WorkspaceScope,
    access: ToolAccess,
    id: Uuid,
) -> Result<bool, AuthorityError> {
    let Some(target) = Agent::load(tx, scope, id).await? else {
        return Ok(false);
    };
    let result = async {
        let (account, principal) = access.authorizer;
        authorized_dispatch(
            tx,
            authz,
            scope,
            Identity { account, principal },
            &target,
            id,
        )
        .await?;
        require_managed_sender(tx, authz, scope, access.agent, target.machine_id).await
    }
    .await;
    match result {
        Ok(()) => Ok(true),
        Err(AuthorityError::Denied) => Ok(false),
        Err(error) => Err(error),
    }
}

async fn require_managed_sender(
    tx: &mut Transaction<'_, Postgres>,
    authz: Authorizer,
    scope: WorkspaceScope,
    sender: Uuid,
    machine: Uuid,
) -> Result<(), AuthorityError> {
    let actor = Agent::load(tx, scope, sender)
        .await?
        .ok_or(AuthorityError::Denied)?;
    if actor.owner_account_id.is_some()
        || !actor.has("dispatch")
        || !actor.has("write")
        || !actor.has("read")
    {
        return Err(AuthorityError::Denied);
    }
    authz
        .check_dispatch_group(tx, scope, Some(sender), machine)
        .await
}

async fn authorize_reservation(
    tx: &mut Transaction<'_, Postgres>,
    authz: Authorizer,
    scope: WorkspaceScope,
    identity: Identity,
    agent: Uuid,
    purpose: &str,
) -> Result<Agent, AuthorityError> {
    let target = Agent::load(tx, scope, agent)
        .await?
        .ok_or(AuthorityError::Denied)?;
    if !target.has("read")
        || (purpose == "work" && !target.has("write"))
        || !target.delivery_purposes.iter().any(|p| p == purpose)
    {
        return Err(AuthorityError::Denied);
    }
    authz
        .agent_ceiling(tx, scope, target.owner_account_id, WorkspaceAction::Read)
        .await?;
    authorized_dispatch(tx, authz, scope, identity, &target, agent).await?;
    Ok(target)
}

pub(crate) fn human(account_id: Uuid) -> HumanCaller {
    HumanCaller { account_id }
}

async fn authorized_dispatch(
    tx: &mut Transaction<'_, Postgres>,
    authz: Authorizer,
    scope: WorkspaceScope,
    identity: Identity,
    target: &Agent,
    agent: Uuid,
) -> Result<(), AuthorityError> {
    let account = if let Some(account) = identity.account {
        account
    } else if let Some(principal) = identity.principal {
        if let Some(actor) = Agent::load(tx, scope, principal).await? {
            if !actor.has("dispatch") || !actor.has("write") || !actor.has("read") {
                return Err(AuthorityError::Denied);
            }
            authz
                .check_dispatch_group(tx, scope, Some(principal), target.machine_id)
                .await?;
            actor.owner_account_id.ok_or(AuthorityError::Denied)?
        } else {
            sqlx::query_scalar("SELECT m.account_id FROM principals p JOIN members m
                ON (m.organization_id,m.workspace_id,m.id)=(p.organization_id,p.workspace_id,p.member_id)
                WHERE (p.organization_id,p.workspace_id,p.id)=($1,$2,$3) AND m.active")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(principal).fetch_optional(&mut **tx).await?
                .ok_or(AuthorityError::Denied)?
        }
    } else {
        return Err(AuthorityError::Denied);
    };
    authz
        .workspace(tx, human(account), scope, WorkspaceAction::Read)
        .await?;
    authz
        .dispatch_locked(
            tx,
            human(account),
            scope,
            DispatchAction {
                machine_id: target.machine_id,
                agent_id: Some(agent),
            },
        )
        .await?;
    Ok(())
}

pub(crate) async fn supersede_revoked(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    agents: &[Uuid],
) -> Result<(), sqlx::Error> {
    let stopped = sqlx::query_scalar("UPDATE deliveries SET state='superseded',reason='agent_revoked',retry_at=NULL,claim_by=NULL,
        attempt_lease_until=NULL,lease_until=NULL,task_status='superseded',task_observed_at=clock_timestamp(),
        status_dirty_generation=status_dirty_generation+1,status_dirty_at=clock_timestamp(),updated_at=clock_timestamp()
        WHERE (organization_id,workspace_id)=($1,$2) AND (target_agent_id=ANY($3) OR authorizer_principal_id=ANY($3))
        AND state IN ('pending','offered','receipted','claimed','parked') RETURNING id")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(agents).fetch_all(&mut *db).await?;
    if !stopped.is_empty() {
        crate::cloud_agents::stop_deliveries(db, scope, &stopped).await?;
        automation::settle_superseded_runs(db, scope).await?;
    }
    unpark(db, scope).await?;
    Ok(())
}

/// Recheck affected live reservations under the same Workspace fence as a policy revocation.
/// Match by account or Machine when the governing change has a narrower footprint.
pub(crate) async fn supersede_unauthorized(
    tx: &mut Transaction<'_, Postgres>,
    authz: Authorizer,
    scope: WorkspaceScope,
    account: Option<Uuid>,
    machine: Option<Uuid>,
) -> Result<bool, AuthorityError> {
    #[derive(sqlx::FromRow)]
    struct Admission {
        id: Uuid,
        target_agent_id: Uuid,
        authorizer_account_id: Option<Uuid>,
        authorizer_principal_id: Option<Uuid>,
        purpose: String,
        anchored: bool,
    }
    let candidates: Vec<Admission> = sqlx::query_as("SELECT d.id,d.target_agent_id,d.authorizer_account_id,d.authorizer_principal_id,d.purpose,
        (d.card_id IS NOT NULL OR d.board_id IS NOT NULL) AS anchored
        FROM deliveries d JOIN agents a ON (a.organization_id,a.workspace_id,a.id)=(d.organization_id,d.workspace_id,d.target_agent_id)
        LEFT JOIN agents actor ON (actor.organization_id,actor.workspace_id,actor.id)=(d.organization_id,d.workspace_id,d.authorizer_principal_id)
        LEFT JOIN principals p ON (p.organization_id,p.workspace_id,p.id)=(d.organization_id,d.workspace_id,d.authorizer_principal_id)
        LEFT JOIN members m ON (m.organization_id,m.workspace_id,m.id)=(p.organization_id,p.workspace_id,p.member_id)
        WHERE (d.organization_id,d.workspace_id)=($1,$2) AND d.state IN ('pending','offered','receipted','claimed','parked')
        AND ($3::uuid IS NULL OR $3 IN (a.owner_account_id,actor.owner_account_id,m.account_id,d.authorizer_account_id))
        AND ($4::uuid IS NULL OR d.machine_id=$4)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(account).bind(machine).fetch_all(&mut **tx).await?;
    let mut revoked = Vec::new();
    for d in candidates {
        let identity = Identity {
            account: d.authorizer_account_id,
            principal: d.authorizer_principal_id,
        };
        let admitted = if d.purpose == "automation" {
            automation::authorize_target(
                tx,
                authz,
                scope,
                (identity.account, identity.principal),
                d.target_agent_id,
                d.anchored,
            )
            .await
        } else {
            authorize_reservation(tx, authz, scope, identity, d.target_agent_id, &d.purpose)
                .await
                .map(|_| ())
        };
        match admitted {
            Ok(()) => (),
            Err(AuthorityError::Denied) => revoked.push(d.id),
            Err(error) => return Err(error),
        }
    }
    if !revoked.is_empty() {
        sqlx::query("UPDATE deliveries SET state='superseded',reason='dispatch_revoked',retry_at=NULL,claim_by=NULL,
            attempt_lease_until=NULL,lease_until=NULL,task_status='superseded',task_observed_at=clock_timestamp(),
        status_dirty_generation=status_dirty_generation+1,status_dirty_at=clock_timestamp(),updated_at=clock_timestamp()
            WHERE (organization_id,workspace_id)=($1,$2) AND id=ANY($3)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(&revoked).execute(&mut **tx).await?;
        crate::cloud_agents::stop_deliveries(tx, scope, &revoked).await?;
        automation::settle_superseded_runs(tx, scope).await?;
        unpark(tx, scope).await?;
        return Ok(true);
    }
    Ok(false)
}

// Called under the Workspace fence after transitions that can close an attention
// lease. A superseded dependent is excluded even when its old blocker just settled.
async fn unpark(db: &mut PgConnection, scope: WorkspaceScope) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE deliveries p SET state='pending',retry_at=clock_timestamp(),pending_since=clock_timestamp(),first_offered_at=NULL,
        parked_blocker_delivery_id=NULL,parked_blocker_claim_generation=NULL,status_dirty_generation=p.status_dirty_generation+1,
        status_dirty_at=clock_timestamp(),updated_at=clock_timestamp()
        FROM deliveries b WHERE (p.organization_id,p.workspace_id) = ($1,$2) AND p.state='parked'
        AND (b.organization_id,b.workspace_id,b.id)=(p.organization_id,p.workspace_id,p.parked_blocker_delivery_id)
        AND (b.state<>'claimed' OR b.claim_generation IS DISTINCT FROM p.parked_blocker_claim_generation)")
        .bind(scope.organization_id).bind(scope.workspace_id).execute(db).await?;
    Ok(())
}

// A reopened carrier is new execution evidence. Wake only deliveries that can
// use it, leaving acknowledged, claimed, and parked work undisturbed.
pub(crate) async fn wake_carrier(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    machine: Uuid,
) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query("UPDATE deliveries SET retry_at=clock_timestamp()
        WHERE (organization_id,workspace_id,machine_id)=($1,$2,$3) AND state IN ('pending','offered')
        AND attempt_lease_until IS NULL")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(machine).execute(db).await?.rows_affected()>0)
}
