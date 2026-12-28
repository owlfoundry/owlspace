use owlspace_types::{cloud_agents::CloudAgentBinding, fleet::DeliveryPurpose};
use serde_json::Value;
use sqlx::{AssertSqlSafe, PgConnection, PgPool, Row as _, postgres::PgRow, types::Json};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    authority::WorkspaceScope,
    context_observations::{Claim as ObservationClaim, Observation},
    dispatch::{AttemptFence, ClaimFence, DeliveryError, ExecutionTarget, Offer},
    jobs::JobError,
};

use super::{A13nRunSkills, PendingApprovals, RemoteContextRef, RemoteRunHandle};

const ACTIVE: &str = "state NOT IN ('succeeded','failed','superseded','stopped')";
const OWNED: &str = "(organization_id,workspace_id,delivery_id,attempt_generation,worker_lease_token)=($1,$2,$3,$4,$5)
    AND worker_lease_until>clock_timestamp()";

#[derive(sqlx::FromRow)]
pub(super) struct Run {
    pub organization_id: Uuid,
    pub workspace_id: Uuid,
    pub delivery_id: Uuid,
    pub attempt_generation: i64,
    pub machine_id: Uuid,
    pub agent_id: Uuid,
    pub binding_revision: i64,
    pub claim_generation: Option<Uuid>,
    pub terminal_operation_id: Option<Uuid>,
    pub submission_key: String,
    pub worker_lease_token: Uuid,
    pub state: String,
    pub offer_json: Json<Offer>,
    pub binding_json: Json<CloudAgentBinding>,
    pub auto_approve: bool,
    pub context_binding_id: Option<Uuid>,
    pub submit_input: Option<Json<Value>>,
    pub a13n_skill_override: Option<Json<A13nRunSkills>>,
    pub remote_session_id: Option<String>,
    pub remote_thread_id: Option<String>,
    pub remote_run_id: Option<String>,
    pub remote_entry_id: Option<String>,
    pub stop_requested_at: Option<OffsetDateTime>,
    pub stop_confirmed_at: Option<OffsetDateTime>,
    pub last_observed_at: Option<OffsetDateTime>,
    pub last_error: Option<String>,
    pub external_operation: Option<String>,
    pub context_create_started_at: Option<OffsetDateTime>,
    pub turn_submit_started_at: Option<OffsetDateTime>,
    pub approval_ids: Option<Json<PendingApprovals>>,
    pub stop_attempts: i32,
}

impl Run {
    pub fn attempt(&self) -> AttemptFence {
        AttemptFence {
            workspace: WorkspaceScope {
                organization_id: self.organization_id,
                workspace_id: self.workspace_id,
            },
            delivery_id: self.delivery_id,
            attempt_generation: self.attempt_generation,
        }
    }

    pub fn target(&self) -> ExecutionTarget {
        ExecutionTarget {
            workspace: self.attempt().workspace,
            machine_id: self.machine_id,
            agent_id: self.agent_id,
        }
    }

    pub fn handle(&self) -> Option<RemoteRunHandle> {
        Some(RemoteRunHandle {
            context_ref: remote_context(
                self.remote_session_id.clone(),
                self.remote_thread_id.clone(),
            )?,
            run_ref: self.remote_run_id.clone(),
            entry_ref: self.remote_entry_id.clone(),
        })
    }

    pub fn set_context(&mut self, context: RemoteContextRef) {
        (self.remote_session_id, self.remote_thread_id) = match context {
            RemoteContextRef::Session(id) => (Some(id), None),
            RemoteContextRef::Thread(id) => (None, Some(id)),
        };
    }
}

pub(crate) async fn record_intent(
    db: &mut PgConnection,
    attempt: AttemptFence,
    offer: &Offer,
) -> sqlx::Result<bool> {
    Ok(sqlx::query_scalar::<_, i32>("INSERT INTO cloud_delivery_runs
        (organization_id,workspace_id,delivery_id,attempt_generation,machine_id,agent_id,binding_revision,
         submission_key,state,next_poll_at,offer_json,binding_json,auto_approve,terminal_operation_id)
        SELECT b.organization_id,b.workspace_id,$5,$6,b.machine_id,b.agent_id,b.binding_revision,
         $7,'pending_claim',statement_timestamp(),$8,b.binding_json,b.auto_approve,$9
        FROM cloud_agent_bindings b JOIN cloud_service_connections c USING (organization_id,machine_id)
        WHERE (b.organization_id,b.workspace_id,b.machine_id,b.agent_id)=($1,$2,$3,$4)
          AND b.verified_at IS NOT NULL AND c.disconnected_at IS NULL
        ON CONFLICT (organization_id,workspace_id,delivery_id,attempt_generation) DO UPDATE
            SET submission_key=cloud_delivery_runs.submission_key
        RETURNING 1")
        .bind(attempt.workspace.organization_id).bind(attempt.workspace.workspace_id)
        .bind(offer.machine_id).bind(offer.target_agent_id).bind(attempt.delivery_id).bind(attempt.attempt_generation)
        .bind(format!("{}:{}", attempt.delivery_id, attempt.attempt_generation)).bind(Json(offer)).bind(Uuid::new_v4())
        .fetch_optional(db).await?.is_some())
}

pub(crate) async fn fence_pending_claim(
    db: &mut PgConnection,
    attempt: AttemptFence,
    worker: Uuid,
) -> sqlx::Result<bool> {
    Ok(pending_claim_allowed(db, attempt, worker).await? == Some(true))
}

async fn pending_claim_allowed(
    db: &mut PgConnection,
    attempt: AttemptFence,
    worker: Uuid,
) -> sqlx::Result<Option<bool>> {
    sqlx::query_scalar(AssertSqlSafe(format!("SELECT stop_requested_at IS NULL AND EXISTS (
            SELECT 1 FROM cloud_agent_bindings b WHERE
              (b.organization_id,b.workspace_id,b.agent_id,b.machine_id,b.binding_revision)=
              (cloud_delivery_runs.organization_id,cloud_delivery_runs.workspace_id,cloud_delivery_runs.agent_id,
               cloud_delivery_runs.machine_id,cloud_delivery_runs.binding_revision) AND b.verified_at IS NOT NULL
        ) FROM cloud_delivery_runs WHERE {OWNED} AND state='pending_claim' FOR UPDATE")))
        .bind(attempt.workspace.organization_id).bind(attempt.workspace.workspace_id).bind(attempt.delivery_id)
        .bind(attempt.attempt_generation).bind(worker).fetch_optional(db).await
}

/// Acquire the runtime row behind the Workspace and delivery fences. Keep it locked until
/// the Core heartbeat or settlement commits, so a successor cannot invalidate this effect.
pub(crate) async fn fence_worker_mutation(
    db: &mut PgConnection,
    fence: ClaimFence,
    worker: Uuid,
    settling: bool,
) -> sqlx::Result<bool> {
    let attempt = fence.attempt;
    Ok(sqlx::query_scalar::<_, i32>(AssertSqlSafe(format!(
        "SELECT 1 FROM cloud_delivery_runs
        WHERE {OWNED} AND claim_generation=$6 AND CASE WHEN $7
            THEN state IN ('settling_success','settling_failure')
            ELSE state IN ('running','approving') AND stop_requested_at IS NULL END
        FOR UPDATE"
    )))
    .bind(attempt.workspace.organization_id)
    .bind(attempt.workspace.workspace_id)
    .bind(attempt.delivery_id)
    .bind(attempt.attempt_generation)
    .bind(worker)
    .bind(fence.claim_generation)
    .bind(settling)
    .fetch_optional(db)
    .await?
    .is_some())
}

pub(super) async fn enabled(pool: &PgPool, target: ExecutionTarget) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM cloud_agent_bindings b JOIN agents a
        ON (a.organization_id,a.workspace_id,a.machine_id,a.id)=(b.organization_id,b.workspace_id,b.machine_id,b.agent_id)
        WHERE (b.organization_id,b.workspace_id,b.machine_id,b.agent_id)=($1,$2,$3,$4)
        AND b.verified_at IS NOT NULL AND cardinality(a.delivery_purposes)>0)")
        .bind(target.workspace.organization_id).bind(target.workspace.workspace_id)
        .bind(target.machine_id).bind(target.agent_id).fetch_one(pool).await
}

// Cover 20s of optional Skill preparation, one 45s provider operation, and receipt persistence.
pub(super) async fn take(pool: &PgPool, batch: u32) -> sqlx::Result<Vec<PgRow>> {
    sqlx::query(AssertSqlSafe(format!("WITH due AS (
        SELECT organization_id,workspace_id,delivery_id,attempt_generation FROM cloud_delivery_runs
        WHERE {ACTIVE} AND offer_json IS NOT NULL AND
              GREATEST(next_poll_at,worker_lease_until)<=statement_timestamp()
        ORDER BY GREATEST(next_poll_at,worker_lease_until), delivery_id
        LIMIT $1 FOR UPDATE SKIP LOCKED
    ) UPDATE cloud_delivery_runs r SET next_poll_at=NULL,
        worker_lease_until=statement_timestamp()+interval '90 seconds',worker_lease_token=gen_random_uuid()
        FROM due WHERE (r.organization_id,r.workspace_id,r.delivery_id,r.attempt_generation)=
        (due.organization_id,due.workspace_id,due.delivery_id,due.attempt_generation)
        RETURNING r.organization_id,r.workspace_id,r.delivery_id,r.attempt_generation,r.machine_id,r.agent_id,
          r.binding_revision,r.claim_generation,r.terminal_operation_id,r.submission_key,r.worker_lease_token,
          r.state,r.offer_json,r.binding_json,r.auto_approve,r.context_binding_id,r.a13n_skill_override,
          r.remote_session_id,r.remote_thread_id,r.remote_run_id,r.remote_entry_id,r.stop_requested_at,
          r.stop_confirmed_at,r.last_observed_at,r.last_error,r.external_operation,r.context_create_started_at,
          r.turn_submit_started_at,r.approval_ids,r.stop_attempts,
          CASE WHEN r.state='submitting' AND r.external_operation='submit' THEN r.submit_input END AS submit_input")))
        .bind(i64::from(batch)).fetch_all(pool).await
}

#[derive(sqlx::FromRow)]
pub(super) struct WakeDeadlines {
    pub now: OffsetDateTime,
    pub head: Option<OffsetDateTime>,
    pub future: Option<OffsetDateTime>,
}

pub(super) async fn wake_deadlines(pool: &PgPool) -> sqlx::Result<WakeDeadlines> {
    sqlx::query_as(AssertSqlSafe(format!(
        "SELECT statement_timestamp() AS now,
            (SELECT min(GREATEST(next_poll_at,worker_lease_until)) FROM cloud_delivery_runs
                WHERE {ACTIVE} AND offer_json IS NOT NULL) AS head,
            (SELECT min(GREATEST(next_poll_at,worker_lease_until)) FROM cloud_delivery_runs
                WHERE {ACTIVE} AND offer_json IS NOT NULL
                AND GREATEST(next_poll_at,worker_lease_until)>statement_timestamp()) AS future"
    )))
    .fetch_one(pool)
    .await
}

/// Release the failed attempt with backoff. A newer worker or terminal transition owns its own wake.
pub(super) async fn back_off_error(pool: &PgPool, row: &PgRow) -> sqlx::Result<()> {
    let organization: Uuid = row.try_get("organization_id")?;
    let workspace: Uuid = row.try_get("workspace_id")?;
    let delivery: Uuid = row.try_get("delivery_id")?;
    let generation: i64 = row.try_get("attempt_generation")?;
    let token: Uuid = row.try_get("worker_lease_token")?;
    sqlx::query(AssertSqlSafe(format!("UPDATE cloud_delivery_runs SET
        next_poll_at=least(next_poll_at, statement_timestamp() + (CASE reconcile_error_count
            WHEN 0 THEN 30 WHEN 1 THEN 60 WHEN 2 THEN 180 WHEN 3 THEN 300 ELSE 900 END) * interval '1 second'),
        reconcile_error_count=least(reconcile_error_count+1,5), worker_lease_until=NULL, worker_lease_token=NULL
        WHERE {OWNED} AND {ACTIVE}")))
        .bind(organization).bind(workspace).bind(delivery).bind(generation)
        .bind(token).execute(pool).await?;
    Ok(())
}

/// Fence runtime writes and return any cancellation that raced the worker read.
async fn lock(db: &mut PgConnection, run: &Run) -> sqlx::Result<Option<Option<OffsetDateTime>>> {
    sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT stop_requested_at FROM cloud_delivery_runs
        WHERE {OWNED} FOR UPDATE"
    )))
    .bind(run.organization_id)
    .bind(run.workspace_id)
    .bind(run.delivery_id)
    .bind(run.attempt_generation)
    .bind(run.worker_lease_token)
    .fetch_optional(db)
    .await
}

pub(super) async fn refresh_stop(pool: &PgPool, run: &mut Run) -> sqlx::Result<bool> {
    let stop: Option<Option<OffsetDateTime>> = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT stop_requested_at FROM cloud_delivery_runs WHERE {OWNED}"
    )))
    .bind(run.organization_id)
    .bind(run.workspace_id)
    .bind(run.delivery_id)
    .bind(run.attempt_generation)
    .bind(run.worker_lease_token)
    .fetch_optional(pool)
    .await?;
    let Some(stop) = stop else { return Ok(false) };
    run.stop_requested_at = run.stop_requested_at.or(stop);
    Ok(true)
}

pub(super) struct ScopeKey {
    pub kind: &'static str,
    pub id: Uuid,
    pub epoch: i64,
}

pub(super) enum Context {
    Lost,
    Busy,
    CardWorkActive,
    Ready(Uuid, Option<RemoteContextRef>, bool),
}

pub(super) async fn reserve_context(
    pool: &PgPool,
    run: &mut Run,
    key: ScopeKey,
) -> Result<Context, JobError> {
    let mut tx = pool.begin().await?;
    // Core also admits and settles claims under this Workspace fence. Take it
    // before any run/context lock so the Work-priority check is authoritative.
    if key.kind == "card" {
        crate::authority::lock_workspace(&mut tx, run.attempt().workspace)
            .await
            .map_err(DeliveryError::from)?;
    }
    let Some(stop_requested) = lock(&mut tx, run).await? else {
        return Ok(Context::Lost);
    };
    run.stop_requested_at = run.stop_requested_at.or(stop_requested);
    if key.kind == "card" && run.context_binding_id.is_none() && run.stop_requested_at.is_none() {
        match run.offer_json.purpose {
            DeliveryPurpose::Attention if live_card_work(&mut tx, run, key.id, false).await? => {
                return Ok(Context::CardWorkActive);
            }
            DeliveryPurpose::Work if live_card_work(&mut tx, run, key.id, true).await? => {
                isolate_card_attention(&mut tx, run, key.id).await?;
            }
            _ => {}
        }
    }
    let id = if let Some(id) = run.context_binding_id {
        id
    } else {
        let candidate: Option<Uuid> = sqlx::query_scalar("SELECT id FROM cloud_context_bindings
            WHERE (organization_id,workspace_id,scope_kind,scope_id,agent_id,thread_epoch,machine_id,binding_revision)
                 =($1,$2,$3,$4,$5,$6,$7,$8) AND isolated_at IS NULL FOR UPDATE")
            .bind(run.organization_id).bind(run.workspace_id).bind(key.kind).bind(key.id)
            .bind(run.agent_id).bind(key.epoch).bind(run.machine_id).bind(run.binding_revision)
            .fetch_optional(&mut *tx).await?;
        if let Some(id) = candidate {
            id
        } else {
            let inserted = sqlx::query_scalar::<_, Uuid>("INSERT INTO cloud_context_bindings
                (organization_id,workspace_id,scope_kind,scope_id,agent_id,thread_epoch,machine_id,binding_revision)
                VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT DO NOTHING RETURNING id")
                .bind(run.organization_id).bind(run.workspace_id).bind(key.kind).bind(key.id)
                .bind(run.agent_id).bind(key.epoch).bind(run.machine_id).bind(run.binding_revision)
                .fetch_optional(&mut *tx).await?;
            let Some(id) = inserted else {
                return Ok(Context::Busy);
            };
            id
        }
    };
    let busy: bool = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM cloud_delivery_runs
        WHERE (organization_id,workspace_id,context_binding_id)=($1,$2,$3) AND {ACTIVE}
          AND (delivery_id,attempt_generation)<>($4,$5))"
    )))
    .bind(run.organization_id)
    .bind(run.workspace_id)
    .bind(id)
    .bind(run.delivery_id)
    .bind(run.attempt_generation)
    .fetch_one(&mut *tx)
    .await?;
    if busy {
        return Ok(Context::Busy);
    }
    let (session, thread, mounted): (Option<String>, Option<String>, bool) = sqlx::query_as(
        "SELECT remote_session_id,remote_thread_id,native_skills_mounted
        FROM cloud_context_bindings WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
    )
    .bind(run.organization_id)
    .bind(run.workspace_id)
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    let updated = sqlx::query(AssertSqlSafe(format!(
        "UPDATE cloud_delivery_runs SET context_binding_id=$6 WHERE {OWNED}"
    )))
    .bind(run.organization_id)
    .bind(run.workspace_id)
    .bind(run.delivery_id)
    .bind(run.attempt_generation)
    .bind(run.worker_lease_token)
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        != 0;
    if !updated {
        return Ok(Context::Lost);
    }
    tx.commit().await?;
    run.context_binding_id = Some(id);
    Ok(Context::Ready(id, remote_context(session, thread), mounted))
}

async fn live_card_work(
    db: &mut PgConnection,
    run: &Run,
    card: Uuid,
    own: bool,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM deliveries WHERE
        (organization_id,workspace_id,card_id,target_agent_id)=($1,$2,$3,$4)
        AND purpose='work' AND state='claimed' AND lease_until>clock_timestamp()
        AND (NOT $5 OR (id,attempt_generation,claim_generation)=($6,$7,$8)))",
    )
    .bind(run.organization_id)
    .bind(run.workspace_id)
    .bind(card)
    .bind(run.agent_id)
    .bind(own)
    .bind(run.delivery_id)
    .bind(run.attempt_generation)
    .bind(run.claim_generation)
    .fetch_one(db)
    .await
}

/// An independent Attention turn cannot block later Work. Keep its exact context
/// for stop recovery while allowing the new Work claim to reserve a fresh instance.
async fn isolate_card_attention(db: &mut PgConnection, run: &Run, card: Uuid) -> sqlx::Result<()> {
    // Lock the prior run before its context, matching the order used by save().
    let prior: Option<(Uuid, i64, Uuid)> = sqlx::query_as(AssertSqlSafe(format!("SELECT r.delivery_id,r.attempt_generation,c.id
        FROM cloud_delivery_runs r JOIN cloud_context_bindings c ON
            (c.organization_id,c.workspace_id,c.id)=(r.organization_id,r.workspace_id,r.context_binding_id)
        WHERE (c.organization_id,c.workspace_id,c.scope_kind,c.scope_id,c.agent_id,c.machine_id,c.binding_revision)
            =($1,$2,'card',$3,$4,$5,$6) AND c.isolated_at IS NULL AND {ACTIVE}
            AND r.offer_json->>'purpose'='attention' FOR UPDATE OF r")))
        .bind(run.organization_id).bind(run.workspace_id).bind(card).bind(run.agent_id)
        .bind(run.machine_id).bind(run.binding_revision).fetch_optional(&mut *db).await?;
    if let Some((delivery, attempt, context)) = prior {
        sqlx::query("UPDATE cloud_delivery_runs SET stop_requested_at=COALESCE(stop_requested_at,statement_timestamp()),
            next_poll_at=LEAST(next_poll_at,statement_timestamp())
            WHERE (organization_id,workspace_id,delivery_id,attempt_generation)=($1,$2,$3,$4)")
            .bind(run.organization_id).bind(run.workspace_id).bind(delivery).bind(attempt).execute(&mut *db).await?;
        sqlx::query("UPDATE cloud_context_bindings SET isolated_at=statement_timestamp(),updated_at=statement_timestamp()
            WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND isolated_at IS NULL")
            .bind(run.organization_id).bind(run.workspace_id).bind(context).execute(db).await?;
    }
    Ok(())
}

/// Record that an empty-context create can cross the network, before calling the driver.
pub(super) async fn start_context_create(
    pool: &PgPool,
    run: &Run,
    native_skills_mounted: bool,
) -> sqlx::Result<bool> {
    Ok(sqlx::query(AssertSqlSafe(format!(
        "WITH started AS (
            UPDATE cloud_delivery_runs
            SET context_create_started_at=statement_timestamp() WHERE {OWNED}
            AND state='submitting' AND external_operation='create'
            AND stop_requested_at IS NULL AND context_create_started_at IS NULL
            RETURNING organization_id, workspace_id, context_binding_id
        )
        UPDATE cloud_context_bindings c SET native_skills_mounted=$6 FROM started s
        WHERE (c.organization_id,c.workspace_id,c.id)=(s.organization_id,s.workspace_id,s.context_binding_id)"
    )))
    .bind(run.organization_id)
    .bind(run.workspace_id)
    .bind(run.delivery_id)
    .bind(run.attempt_generation)
    .bind(run.worker_lease_token)
    .bind(native_skills_mounted)
    .execute(pool)
    .await?
    .rows_affected()
        != 0)
}

/// Authorize one fresh turn submission under the current worker lease, before external I/O.
pub(super) async fn start_turn_submit(pool: &PgPool, run: &Run) -> sqlx::Result<bool> {
    Ok(sqlx::query(AssertSqlSafe(format!(
        "UPDATE cloud_delivery_runs
        SET turn_submit_started_at=statement_timestamp(),a13n_skill_override=$6 WHERE {OWNED}
        AND state='submitting' AND external_operation='submit'
        AND stop_requested_at IS NULL AND turn_submit_started_at IS NULL"
    )))
    .bind(run.organization_id)
    .bind(run.workspace_id)
    .bind(run.delivery_id)
    .bind(run.attempt_generation)
    .bind(run.worker_lease_token)
    .bind(&run.a13n_skill_override)
    .execute(pool)
    .await?
    .rows_affected()
        != 0)
}

fn remote_context(session: Option<String>, thread: Option<String>) -> Option<RemoteContextRef> {
    session
        .map(RemoteContextRef::Session)
        .or_else(|| thread.map(RemoteContextRef::Thread))
}

/// Publish the exact provider handle and its logical context atomically, after external I/O.
pub(super) async fn publish_context(db: &mut PgConnection, run: &Run) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE cloud_context_bindings SET remote_session_id=$4,remote_thread_id=$5,
        updated_at=statement_timestamp() WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
    )
    .bind(run.organization_id)
    .bind(run.workspace_id)
    .bind(run.context_binding_id)
    .bind(&run.remote_session_id)
    .bind(&run.remote_thread_id)
    .execute(db)
    .await?;
    Ok(())
}

pub(super) async fn save(
    pool: &PgPool,
    run: &Run,
    delay: Duration,
    publish: bool,
    isolate: bool,
) -> sqlx::Result<bool> {
    let mut tx = pool.begin().await?;
    // Lock the run before touching the context; the same order reserves a context.
    if lock(&mut tx, run).await?.is_none() {
        return Ok(false);
    }

    let updated = update_run(&mut tx, run, delay, None).await?;
    if updated && publish {
        publish_context(&mut tx, run).await?;
    }
    if updated && isolate {
        sqlx::query("UPDATE cloud_context_bindings SET isolated_at=statement_timestamp(),updated_at=statement_timestamp()
            WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND isolated_at IS NULL")
            .bind(run.organization_id).bind(run.workspace_id).bind(run.context_binding_id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(updated)
}

pub(super) enum InputStage {
    Stored,
    WorkerLost,
    Invalidated,
    ClaimStale,
    ObservationLimit,
}

/// Publish fitted input and its observations together under the delivery and worker fences.
pub(super) async fn stage_input(
    pool: &PgPool,
    run: &Run,
    generation: Uuid,
    observed: &[Observation],
) -> sqlx::Result<InputStage> {
    let mut tx = pool.begin().await?;
    let claim = ObservationClaim {
        scope: run.attempt().workspace,
        delivery: run.delivery_id,
        generation,
    };
    if !claim.lock_active(&mut tx).await? {
        return Ok(InputStage::ClaimStale);
    }
    match pending_claim_allowed(&mut tx, run.attempt(), run.worker_lease_token).await? {
        None => return Ok(InputStage::WorkerLost),
        Some(false) => return Ok(InputStage::Invalidated),
        Some(true) => (),
    }
    let input = run
        .submit_input
        .as_ref()
        .ok_or(sqlx::Error::InvalidArgument(
            "staging a cloud turn requires fitted input".into(),
        ))?;
    if !update_run(&mut tx, run, Duration::ZERO, Some(input)).await? {
        return Ok(InputStage::WorkerLost);
    }
    if !claim.record(&mut tx, observed).await? {
        return Ok(InputStage::ObservationLimit);
    }
    tx.commit().await?;
    Ok(InputStage::Stored)
}

async fn update_run(
    db: &mut PgConnection,
    run: &Run,
    delay: Duration,
    input: Option<&Json<Value>>,
) -> sqlx::Result<bool> {
    // Omit the wide column entirely from ordinary saves. Only stage publishes it;
    // only terminal transition can discard the exact retry input.
    let input_update = if input.is_some() {
        ", submit_input=$20"
    } else if matches!(
        run.state.as_str(),
        "succeeded" | "failed" | "superseded" | "stopped"
    ) {
        ", submit_input=NULL"
    } else {
        ""
    };
    let mut query = sqlx::query(AssertSqlSafe(format!("UPDATE cloud_delivery_runs SET
        state=$6, claim_generation=$7, remote_session_id=$8, remote_thread_id=$9,
        remote_run_id=$10,remote_entry_id=$11,stop_requested_at=COALESCE(stop_requested_at,$12),
        stop_confirmed_at=$13,last_observed_at=$14,last_error=$15,external_operation=$16,approval_ids=$17,
        stop_attempts=$18, next_poll_at=CASE WHEN $6 IN ('succeeded','failed','superseded','stopped') THEN NULL
          ELSE LEAST(next_poll_at,statement_timestamp()+$19*interval '1 second') END,
        worker_lease_until=NULL,worker_lease_token=NULL,reconcile_error_count=0,updated_at=statement_timestamp(){input_update}
        WHERE {OWNED}")))
        .bind(run.organization_id).bind(run.workspace_id).bind(run.delivery_id).bind(run.attempt_generation)
        .bind(run.worker_lease_token).bind(&run.state).bind(run.claim_generation)
        .bind(&run.remote_session_id).bind(&run.remote_thread_id).bind(&run.remote_run_id).bind(&run.remote_entry_id)
        .bind(run.stop_requested_at).bind(run.stop_confirmed_at).bind(run.last_observed_at).bind(&run.last_error)
        .bind(&run.external_operation).bind(&run.approval_ids).bind(run.stop_attempts).bind(delay.as_seconds_f64());
    if let Some(input) = input {
        query = query.bind(input);
    }
    Ok(query.execute(db).await?.rows_affected() != 0)
}

pub(super) async fn core_terminal(pool: &PgPool, run: &Run) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar(
        "SELECT state FROM deliveries WHERE
        (organization_id,workspace_id,id,attempt_generation)=($1,$2,$3,$4)",
    )
    .bind(run.organization_id)
    .bind(run.workspace_id)
    .bind(run.delivery_id)
    .bind(run.attempt_generation)
    .fetch_optional(pool)
    .await
}

/// Recheck live claim, binding, and Channel epoch immediately before first input.
pub(super) async fn fence_submission(pool: &PgPool, run: &mut Run) -> sqlx::Result<bool> {
    let result: Option<(Option<OffsetDateTime>, bool)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT stop_requested_at, EXISTS (SELECT 1 FROM deliveries d JOIN cloud_agent_bindings b
            ON (b.organization_id,b.workspace_id,b.machine_id,b.agent_id)=
               (d.organization_id,d.workspace_id,d.machine_id,d.target_agent_id)
            WHERE (d.organization_id,d.workspace_id,d.id,d.attempt_generation,d.claim_generation)=($1,$2,$3,$4,$6)
             AND d.state='claimed' AND d.lease_until>clock_timestamp()
             AND b.binding_revision=$7 AND b.verified_at IS NOT NULL
             AND (d.purpose<>'attention' OR d.card_id IS NULL OR NOT EXISTS (SELECT 1 FROM deliveries work
                WHERE (work.organization_id,work.workspace_id,work.card_id,work.target_agent_id)=
                    (d.organization_id,d.workspace_id,d.card_id,d.target_agent_id)
                  AND work.purpose='work' AND work.state='claimed' AND work.lease_until>clock_timestamp()))
             AND (d.channel_id IS NULL OR EXISTS (SELECT 1 FROM channels c
                WHERE (c.organization_id,c.workspace_id,c.id,c.thread_epoch)=($1,$2,d.channel_id,d.thread_epoch)
                  AND c.archived_at IS NULL)))
        FROM cloud_delivery_runs WHERE {OWNED}"
    )))
    .bind(run.organization_id).bind(run.workspace_id).bind(run.delivery_id).bind(run.attempt_generation)
    .bind(run.worker_lease_token).bind(run.claim_generation).bind(run.binding_revision)
    .fetch_optional(pool).await?;
    let Some((stop, live)) = result else {
        return Ok(false);
    };
    run.stop_requested_at = run
        .stop_requested_at
        .or(stop)
        .or_else(|| (!live).then(OffsetDateTime::now_utc));
    Ok(true)
}
