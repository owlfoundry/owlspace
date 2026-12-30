use owlspace_types::memory::MemoryScope;
use sqlx::{AssertSqlSafe, PgConnection, Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    auth::AuthService,
    authority::{
        AuthorityError, WorkspaceAction, WorkspaceScope, lock_accounts, lock_busy,
        lock_personal_member, lock_workspace, share_workspace_admission, try_lock_accounts,
        try_lock_workspace,
    },
};

use super::{
    Identity, authorize_reservation, human,
    lifecycle::{DeliveryError, Result},
};

#[derive(Clone, Copy, Debug)]
pub(super) struct Key {
    pub scope: WorkspaceScope,
    pub id: Uuid,
}

#[derive(sqlx::FromRow)]
pub(super) struct Delivery {
    pub machine_id: Uuid,
    pub target_agent_id: Uuid,
    pub purpose: String,
    pub input_kind: String,
    pub source_kind: Option<String>,
    pub source_id: Option<Uuid>,
    pub source_revision: Option<i64>,
    pub source_detached: bool,
    pub latest_input_id: Option<Uuid>,
    pub latest_input_seq: Option<i64>,
    pub actor_kind: String,
    pub actor_account_id: Option<Uuid>,
    pub actor_principal_id: Option<Uuid>,
    pub authorizer_account_id: Option<Uuid>,
    pub authorizer_principal_id: Option<Uuid>,
    pub card_id: Option<Uuid>,
    pub schedule_run_id: Option<Uuid>,
    pub trigger_run_id: Option<Uuid>,
    pub board_id: Option<Uuid>,
    pub eligibility_generation: Option<i64>,
    pub channel_id: Option<Uuid>,
    pub thread_epoch: Option<i64>,
    pub route_mode: String,
    pub offered_folders_revision: Option<i64>,
    pub state: String,
    pub attempt_generation: i64,
    pub offer_epoch: Option<i64>,
    pub attempt_lease_until: Option<OffsetDateTime>,
    pub dispatch_due_at: Option<OffsetDateTime>,
    pub claim_by: Option<OffsetDateTime>,
    pub claim_generation: Option<Uuid>,
    pub runtime_account_slot: Option<Uuid>,
    pub runtime_account_generation: Option<i64>,
    pub lease_until: Option<OffsetDateTime>,
    pub task_carrier_epoch: Option<i64>,
    pub work_claim_id: Option<Uuid>,
    pub claimed_from_seq: Option<i64>,
    pub claimed_to_seq: Option<i64>,
    pub retry_of_delivery_id: Option<Uuid>,
    pub replay_from_seq: Option<i64>,
    pub replay_to_seq: Option<i64>,
    pub correlation_id: Uuid,
    pub failure_channel_seq: Option<i64>,
    pub terminal_operation_id: Option<Uuid>,
    pub terminal_request_hash: Option<Vec<u8>>,
    pub terminal_disposition: Option<sqlx::types::Json<super::Completion>>,
    pub pending_since: OffsetDateTime,
    pub reason: Option<String>,
    pub transport_refusal_count: i16,
    pub legacy_incompatible_retried: bool,
}

impl Delivery {
    pub fn replay_range(&self) -> Option<(i64, i64)> {
        self.replay_from_seq.zip(self.replay_to_seq)
    }

    pub fn automation(&self) -> bool {
        self.purpose == "automation"
    }
    pub fn work(&self) -> bool {
        self.purpose == "work"
    }
    pub fn claimable(&self, now: OffsetDateTime) -> bool {
        matches!(self.state.as_str(), "offered" | "receipted")
            && self.claim_by.is_some_and(|end| end > now)
    }
    pub fn claimed(&self, now: OffsetDateTime) -> bool {
        self.state == "claimed" && self.lease_until.is_some_and(|end| end > now)
    }
    pub fn route_superseded(&self) -> bool {
        self.state == "superseded" && matches!(self.reason.as_deref(), Some("anchor_route_changed"))
    }
    pub fn local(&self) -> bool {
        self.route_mode == "local"
    }
}

// Lock identities before Workspace. Delivery identities are immutable; owner IDs are
// immutable for the referenced Agent and Machine. Every writer shares the Workspace fence.
pub(super) type Admission = std::result::Result<(), AuthorityError>;

#[derive(Clone, Copy)]
pub(super) enum Policy {
    Read,
    Write,
    ContextWrite(MemoryScope),
    Replay { check_write: bool },
}

pub(super) struct AdmissionPolicy {
    pub write: Admission,
    pub replay_ttl: std::result::Result<Duration, AuthorityError>,
}

pub(super) async fn read_snapshot(
    auth: &AuthService,
    key: Key,
) -> Result<Option<(Transaction<'_, Postgres>, Delivery)>> {
    let mut tx = auth.begin_read().await?;
    let row = sqlx::query_as(
        "SELECT * FROM deliveries WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
    )
    .bind(key.scope.organization_id)
    .bind(key.scope.workspace_id)
    .bind(key.id)
    .fetch_optional(&mut *tx)
    .await?;
    Ok(row.map(|row| (tx, row)))
}

type Locked<'a> = (Transaction<'a, Postgres>, Delivery, AdmissionPolicy);

#[expect(
    clippy::large_enum_variant,
    reason = "avoid allocating each admitted delivery"
)]
pub(super) enum LockAttempt<'a> {
    Admitted(Locked<'a>),
    Stale,
    Busy,
}

pub(super) async fn lock_with_policy(
    auth: &AuthService,
    key: Key,
    skip: bool,
    policy: Policy,
) -> Result<Option<Locked<'_>>> {
    match lock_attempt(auth, key, skip, policy).await? {
        LockAttempt::Admitted(locked) => Ok(Some(locked)),
        LockAttempt::Stale | LockAttempt::Busy => Ok(None),
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "keep the complete fenced lock sequence and retry together"
)]
pub(super) async fn lock_attempt(
    auth: &AuthService,
    key: Key,
    skip: bool,
    policy: Policy,
) -> Result<LockAttempt<'_>> {
    loop {
        let mut tx = auth.begin().await?;
        let s = key.scope;
        let accounts = account_ids(&mut tx, key).await?;
        if accounts.is_empty() && !sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM deliveries WHERE (organization_id,workspace_id,id)=($1,$2,$3))")
            .bind(s.organization_id).bind(s.workspace_id).bind(key.id).fetch_one(&mut *tx).await? {
            return Ok(LockAttempt::Stale);
        }
        if skip {
            if !try_lock_accounts(&mut tx, &accounts).await? {
                tx.rollback().await?;
                tracing::debug!(queue = "dispatch", skipped_busy = 1, "authority busy");
                return Ok(LockAttempt::Busy);
            }
        } else {
            lock_accounts(&mut tx, &accounts).await?;
        }
        let checks_write = matches!(
            policy,
            Policy::Write | Policy::ContextWrite(_) | Policy::Replay { check_write: true }
        );
        if checks_write || matches!(policy, Policy::Replay { .. }) {
            if matches!(policy, Policy::ContextWrite(MemoryScope::Organization)) {
                auth.authority()
                    .lock_org_exclusive(&mut tx, s.organization_id)
                    .await?;
            } else if skip {
                if !auth
                    .authority()
                    .try_lock_org_shared(&mut tx, s.organization_id)
                    .await?
                {
                    tx.rollback().await?;
                    tracing::debug!(queue = "dispatch", skipped_busy = 1, "authority busy");
                    return Ok(LockAttempt::Busy);
                }
            } else {
                auth.authority()
                    .lock_org_shared(&mut tx, s.organization_id)
                    .await?;
            }
            if matches!(policy, Policy::ContextWrite(MemoryScope::Personal)) {
                let owner = sqlx::query_scalar(
                        "SELECT a.owner_account_id FROM deliveries d JOIN agents a
                         ON (a.organization_id,a.workspace_id,a.id)=(d.organization_id,d.workspace_id,d.target_agent_id)
                         WHERE (d.organization_id,d.workspace_id,d.id)=($1,$2,$3) AND a.owner_account_id IS NOT NULL",
                    )
                    .bind(s.organization_id).bind(s.workspace_id).bind(key.id)
                    .fetch_optional(&mut *tx).await?;
                let Some(owner) = owner else {
                    return Ok(LockAttempt::Stale);
                };
                if accounts.binary_search(&owner).is_err() {
                    tx.rollback().await?;
                    continue;
                }
                lock_personal_member(&mut tx, s.organization_id, owner).await?;
            }
        }
        let write = if checks_write {
            auth.authority()
                .check_write_access(&mut tx, s.organization_id)
                .await
        } else {
            Ok(())
        };
        let replay_ttl = if matches!(policy, Policy::Replay { .. }) {
            auth.authority().workspace_replay_ttl(&mut tx, s).await
        } else {
            Ok(crate::events::DEFAULT_REPLAY_TTL)
        };
        if skip {
            if !try_lock_workspace(&mut tx, s).await? {
                tx.rollback().await?;
                tracing::debug!(queue = "dispatch", skipped_busy = 1, "authority busy");
                return Ok(LockAttempt::Busy);
            }
        } else if matches!(policy, Policy::ContextWrite(MemoryScope::Personal)) {
            share_workspace_admission(&mut tx, s).await?;
        } else {
            lock_workspace(&mut tx, s).await?;
        }
        // An unoffered mention or DM coalesce can replace the recorded actor. A
        // newly seen account must be locked before taking the Workspace again.
        if account_ids(&mut tx, key)
            .await?
            .iter()
            .any(|account| accounts.binary_search(account).is_err())
        {
            tx.rollback().await?;
            continue;
        }
        // The Workspace is also the authority and resource fence for Card/Channel writes.
        let sql = if skip {
            "SELECT * FROM deliveries WHERE (organization_id,workspace_id,id)=($1,$2,$3) FOR UPDATE NOWAIT"
        } else {
            "SELECT * FROM deliveries WHERE (organization_id,workspace_id,id)=($1,$2,$3) FOR UPDATE"
        };
        let row = sqlx::query_as(sql)
            .bind(s.organization_id)
            .bind(s.workspace_id)
            .bind(key.id)
            .fetch_optional(&mut *tx)
            .await;
        return match row {
            Ok(Some(row)) => Ok(LockAttempt::Admitted((
                tx,
                row,
                AdmissionPolicy { write, replay_ttl },
            ))),
            Ok(None) => Ok(LockAttempt::Stale),
            Err(error) if skip && lock_busy(&error) => {
                tx.rollback().await?;
                tracing::debug!(queue = "dispatch", skipped_busy = 1, "delivery busy");
                Ok(LockAttempt::Busy)
            }
            Err(error) => Err(error.into()),
        };
    }
}

pub(super) async fn account_ids(db: &mut sqlx::PgConnection, key: Key) -> Result<Vec<Uuid>> {
    let s = key.scope;
    Ok( sqlx::query_scalar("SELECT DISTINCT account FROM deliveries d
        JOIN agents target ON (target.organization_id,target.workspace_id,target.id)=(d.organization_id,d.workspace_id,d.target_agent_id)
        LEFT JOIN agents actor ON (actor.organization_id,actor.workspace_id,actor.id)=(d.organization_id,d.workspace_id,d.actor_principal_id)
        LEFT JOIN agents authorizer ON (authorizer.organization_id,authorizer.workspace_id,authorizer.id)=(d.organization_id,d.workspace_id,d.authorizer_principal_id)
        LEFT JOIN principals ap ON (ap.organization_id,ap.workspace_id,ap.id)=(d.organization_id,d.workspace_id,d.actor_principal_id)
        LEFT JOIN members am ON (am.organization_id,am.workspace_id,am.id)=(ap.organization_id,ap.workspace_id,ap.member_id)
        LEFT JOIN principals sp ON (sp.organization_id,sp.workspace_id,sp.id)=(d.organization_id,d.workspace_id,d.authorizer_principal_id)
        LEFT JOIN members sm ON (sm.organization_id,sm.workspace_id,sm.id)=(sp.organization_id,sp.workspace_id,sp.member_id)
        CROSS JOIN LATERAL unnest(ARRAY[target.owner_account_id,actor.owner_account_id,authorizer.owner_account_id,
            am.account_id,sm.account_id,d.actor_account_id,d.authorizer_account_id]) AS ids(account)
        WHERE (d.organization_id,d.workspace_id,d.id)=($1,$2,$3) AND account IS NOT NULL ORDER BY account")
        .bind(s.organization_id).bind(s.workspace_id).bind(key.id).fetch_all(db).await?)
}

pub(super) async fn now(tx: &mut Transaction<'_, Postgres>) -> Result<OffsetDateTime> {
    Ok(sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut **tx)
        .await?)
}

#[derive(sqlx::FromRow)]
pub(super) struct Carrier {
    pub epoch: i64,
    pub gateway_url: String,
}

pub(super) async fn carrier(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    machine: Uuid,
) -> sqlx::Result<Option<Carrier>> {
    carrier_query(tx, scope, machine, false).await
}

/// Pin the current connection row until the delivery mutation commits. Closing or
/// removing this epoch can otherwise race independently of the Workspace lock.
pub(super) async fn carrier_for_commit(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    machine: Uuid,
) -> sqlx::Result<Option<Carrier>> {
    carrier_query(tx, scope, machine, true).await
}

pub(super) async fn carrier_query(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    machine: Uuid,
    commit_fence: bool,
) -> sqlx::Result<Option<Carrier>> {
    let mut query = sqlx::QueryBuilder::new("SELECT c.connection_epoch AS epoch,c.gateway_url FROM ws_connections c
        JOIN machines m ON (m.organization_id,m.id,m.credential_version)=(c.organization_id,c.machine_id,c.credential_version)
        JOIN machine_credentials mc ON (mc.organization_id,mc.machine_id,mc.credential_version)=(m.organization_id,m.id,m.credential_version)
        JOIN workspace_machines b ON (b.organization_id,b.workspace_id,b.machine_id)=(c.organization_id,c.workspace_id,c.machine_id)
        JOIN organization_members om ON (om.organization_id,om.account_id)=(m.organization_id,m.owner_account_id)
        JOIN accounts a ON a.id=m.owner_account_id
        JOIN workspaces w ON (w.organization_id,w.id)=(c.organization_id,c.workspace_id)
        WHERE (c.organization_id,c.workspace_id,c.machine_id)=($1,$2,$3)
        AND c.kind='machine' AND c.state='open' AND c.kick_requested_at IS NULL
        AND m.retired_at IS NULL AND mc.revoked_at IS NULL AND b.detached_at IS NULL AND om.active AND a.status='active' AND w.status<>'deleted'");
    if commit_fence {
        query.push(" FOR SHARE OF c");
    }
    query
        .build_query_as()
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(machine)
        .fetch_optional(&mut **tx)
        .await
}

pub(super) async fn check_carrier(
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    d: &Delivery,
    epoch: i64,
    allow_receipt_on_reconnect: bool,
) -> Result<()> {
    // A durable receipt belongs to this Machine across carrier changes. Always
    // fence the sender to the new active carrier, even for post-receipt refusal.
    let has_offer = d.offer_epoch == Some(epoch)
        || (allow_receipt_on_reconnect && d.state == "receipted" && d.offer_epoch.is_some());
    if !has_offer
        || carrier_for_commit(tx, key.scope, d.machine_id)
            .await?
            .is_none_or(|c| c.epoch != epoch)
    {
        return Err(DeliveryError::Stale);
    }
    Ok(())
}

pub(super) async fn current_thread_epoch(
    db: &mut PgConnection,
    key: Key,
    d: &Delivery,
) -> sqlx::Result<bool> {
    let Some(channel) = d.channel_id else {
        return Ok(true);
    };
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM channels WHERE (organization_id,workspace_id,id,thread_epoch)=($1,$2,$3,$4))")
        .bind(key.scope.organization_id).bind(key.scope.workspace_id).bind(channel).bind(d.thread_epoch).fetch_one(db).await
}

pub(super) async fn workspace_shared(
    db: &mut PgConnection,
    key: Key,
    d: &Delivery,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT ownership_mode='workspace_shared' FROM machines WHERE (organization_id,id)=($1,$2)",
    )
    .bind(key.scope.organization_id)
    .bind(d.machine_id)
    .fetch_one(db)
    .await
}

pub(super) async fn attention_triggerer(
    tx: &mut Transaction<'_, Postgres>,
    authz: super::Authorizer,
    scope: WorkspaceScope,
    actor: Identity,
    channel: Option<Uuid>,
    agent: Uuid,
) -> std::result::Result<Option<Uuid>, AuthorityError> {
    let account = if let Some(principal) = actor.principal {
        super::automation::member_account(tx, scope, principal).await?
    } else {
        actor.account
    };
    let Some(account) = account else {
        return Ok(None);
    };
    match authz
        .workspace(tx, super::human(account), scope, WorkspaceAction::Write)
        .await
    {
        Ok(caller) if actor.principal.is_none() || caller.principal_id == actor.principal => (),
        Ok(_) | Err(AuthorityError::Denied) => return Ok(None),
        Err(error) => return Err(error),
    }
    if let Some(channel) = channel
        && (!agent_can_read_channel(tx, scope, channel, agent).await?
            || crate::channels::visible_humans(tx, authz, scope, channel, &[account])
                .await?
                .is_empty())
    {
        return Ok(None);
    }
    Ok(Some(account))
}

pub(super) async fn managed_attention_sender(
    tx: &mut Transaction<'_, Postgres>,
    authz: super::Authorizer,
    scope: WorkspaceScope,
    sender: Uuid,
    (target, machine): (Uuid, Uuid),
    root: Identity,
    channel: Option<Uuid>,
) -> std::result::Result<bool, AuthorityError> {
    match super::require_managed_sender(tx, authz, scope, sender, machine).await {
        Ok(()) => (),
        Err(AuthorityError::Denied) => return Ok(false),
        Err(error) => return Err(error),
    }
    if let Some(channel) = channel {
        return Ok(agent_can_read_channel(tx, scope, channel, sender).await?
            && agent_can_read_channel(tx, scope, channel, target).await?
            && channel_authorizer(tx, authz, scope, root, channel).await?);
    }
    Ok(true)
}

impl Delivery {
    fn authorizer_identity(&self) -> Identity {
        Identity {
            account: self.authorizer_account_id,
            principal: self.authorizer_principal_id,
        }
    }

    fn managed_attention_sender(&self) -> Option<Uuid> {
        (self.purpose == "attention"
            && self.actor_kind == "agent"
            && self.actor_principal_id != self.authorizer_principal_id)
            .then_some(self.actor_principal_id)
            .flatten()
    }

    pub(super) fn attention_identity(&self) -> Identity {
        if self.managed_attention_sender().is_some() {
            self.authorizer_identity()
        } else {
            Identity {
                account: self.actor_account_id,
                principal: self.actor_principal_id,
            }
        }
    }
}

pub(super) async fn authority(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    d: &Delivery,
) -> Result<bool> {
    let authz = auth.authority().authorizer();
    if d.automation() {
        return match super::automation::authorize_target(
            tx,
            authz,
            key.scope,
            (d.authorizer_account_id, d.authorizer_principal_id),
            d.target_agent_id,
            d.card_id.is_some() || d.board_id.is_some(),
        )
        .await
        {
            Ok(()) => Ok(true),
            Err(AuthorityError::Denied) => Ok(false),
            Err(error) => Err(error.into()),
        };
    }
    let result = authorize_reservation(
        tx,
        authz,
        key.scope,
        Identity {
            account: d.authorizer_account_id,
            principal: d.authorizer_principal_id,
        },
        d.target_agent_id,
        &d.purpose,
    )
    .await;
    match result {
        Ok(agent) if agent.machine_id == d.machine_id => {
            if let Some(sender) = d.managed_attention_sender()
                && !managed_attention_sender(
                    tx,
                    authz,
                    key.scope,
                    sender,
                    (d.target_agent_id, agent.machine_id),
                    d.authorizer_identity(),
                    d.channel_id,
                )
                .await?
            {
                return Ok(false);
            }
            if agent.owner_account_id.is_none()
                && d.purpose == "attention"
                && attention_triggerer(
                    tx,
                    authz,
                    key.scope,
                    d.attention_identity(),
                    d.channel_id,
                    d.target_agent_id,
                )
                .await?
                .is_none()
            {
                return Ok(false);
            }
            if d.work() {
                let Some(owner) = agent.owner_account_id else {
                    return Ok(false);
                };
                match authz
                    .agent_owner(tx, key.scope, owner, WorkspaceAction::Write)
                    .await
                {
                    Ok(_) => (),
                    Err(AuthorityError::Denied) => return Ok(false),
                    Err(error) => return Err(error.into()),
                }
            }
            if let Some(channel) = d.channel_id {
                return Ok(
                    agent_can_read_channel(tx, key.scope, channel, d.target_agent_id).await?
                        && channel_authorizer(
                            tx,
                            authz,
                            key.scope,
                            Identity {
                                account: d.authorizer_account_id,
                                principal: d.authorizer_principal_id,
                            },
                            channel,
                        )
                        .await?,
                );
            }
            Ok(true)
        }
        Ok(_) | Err(AuthorityError::Denied) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub(super) async fn channel_authorizer(
    tx: &mut Transaction<'_, Postgres>,
    authz: super::Authorizer,
    s: WorkspaceScope,
    identity: Identity,
    channel: Uuid,
) -> std::result::Result<bool, sqlx::Error> {
    // A dispatch grant cannot retain access to a private discussion after the
    // triggering author loses membership.
    if let Some(account) = identity.account {
        return Ok(
            !crate::channels::visible_humans(tx, authz, s, channel, &[account])
                .await?
                .is_empty(),
        );
    }
    let Some(principal) = identity.principal else {
        return Ok(false);
    };
    let account: Option<Uuid> = sqlx::query_scalar(
        "SELECT m.account_id FROM principals p JOIN members m
        ON (m.organization_id,m.workspace_id,m.id)=(p.organization_id,p.workspace_id,p.member_id)
        WHERE (p.organization_id,p.workspace_id,p.id)=($1,$2,$3)",
    )
    .bind(s.organization_id)
    .bind(s.workspace_id)
    .bind(principal)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(account) = account {
        return Ok(
            !crate::channels::visible_humans(tx, authz, s, channel, &[account])
                .await?
                .is_empty(),
        );
    }
    agent_can_read_channel(tx, s, channel, principal).await
}

// Current ACL is independent of archival and thread epoch. Those are anchor fences,
// including for reconciliation, and do not redact an authorized terminal replay.
pub(super) async fn agent_can_read_channel(
    tx: &mut Transaction<'_, Postgres>,
    s: WorkspaceScope,
    channel: Uuid,
    principal: Uuid,
) -> std::result::Result<bool, sqlx::Error> {
    let acl = crate::channels::read_sql("ch", "$4", "'agent'");
    sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT EXISTS(SELECT 1 FROM channels ch WHERE
        (ch.organization_id,ch.workspace_id,ch.id)=($1,$2,$3) AND {acl})"
    )))
    .bind(s.organization_id)
    .bind(s.workspace_id)
    .bind(channel)
    .bind(principal)
    .fetch_one(&mut **tx)
    .await
}

#[derive(sqlx::FromRow)]
pub(super) struct AnchorState {
    pub dm_owner: Option<Uuid>,
}

// Validate current anchor and work-claim identity. Source mention validity is a
// pre-claim condition; subsequent edits do not rewrite the identity of a held lease.
pub(super) async fn anchor(
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    d: &Delivery,
) -> Result<Option<AnchorState>> {
    let s = key.scope;
    if d.automation() {
        return super::automation::anchor(tx, key, d).await;
    }
    if let Some(id) = d.card_id {
        let sql = format!("SELECT NULL::uuid AS dm_owner
            FROM cards c {} JOIN workspaces w ON (w.organization_id,w.id)=(c.organization_id,c.workspace_id)
            WHERE (c.organization_id,c.workspace_id,c.id)=($1,$2,$3) AND ($10 OR c.board_id=$4) AND {} AND w.status='active'
            AND (NOT $5 OR (c.eligibility_generation=$6 AND c.execution_agent_id=$7
                AND c.execution_authorizer_account_id IS NOT DISTINCT FROM $8
                AND c.execution_authorizer_principal_id IS NOT DISTINCT FROM $9
                AND CASE WHEN $10 THEN k.category='active' AND EXISTS (SELECT 1 FROM work_claims wc
                    WHERE (wc.organization_id,wc.workspace_id,wc.card_id,wc.id,wc.agent_id)=(c.organization_id,c.workspace_id,c.id,$11,$7)
                    AND wc.closed_at IS NULL) ELSE k.category='ready' AND NOT EXISTS ({} AND (d.organization_id,d.workspace_id,d.card_id)=(c.organization_id,c.workspace_id,c.id)) END))",
            crate::kanban::CARD_JOINS, crate::kanban::LIVE_CARD, crate::kanban::UNSATISFIED_PREREQUISITES);
        return Ok(sqlx::query_as(AssertSqlSafe(sql))
            .bind(s.organization_id)
            .bind(s.workspace_id)
            .bind(id)
            .bind(d.board_id)
            .bind(d.work())
            .bind(d.eligibility_generation)
            .bind(d.target_agent_id)
            .bind(d.authorizer_account_id)
            .bind(d.authorizer_principal_id)
            .bind(d.work_claim_id.is_some())
            .bind(d.work_claim_id)
            .fetch_optional(&mut **tx)
            .await?);
    }
    let acl = crate::channels::read_sql("ch", "$5", "'agent'");
    Ok(sqlx::query_as(AssertSqlSafe(format!("SELECT ch.dm_user_account_id AS dm_owner
        FROM channels ch JOIN workspaces w ON (w.organization_id,w.id)=(ch.organization_id,ch.workspace_id)
        WHERE (ch.organization_id,ch.workspace_id,ch.id)=($1,$2,$3) AND ($6 OR ch.thread_epoch=$4) AND w.status='active' AND ch.archived_at IS NULL AND {acl}")))
        .bind(s.organization_id).bind(s.workspace_id).bind(d.channel_id).bind(d.thread_epoch).bind(d.target_agent_id)
        .bind(d.claim_generation.is_some()).fetch_optional(&mut **tx).await?)
}

/// Valid at reservation consumption and at retry. An edited message cannot acquire a
/// default retroactively; matching the selection revision also fences A → B → A.
pub(super) fn channel_source_live() -> String {
    let can_reply = crate::channels::management::RESPONDER_CAN_POST;
    format!("NOT d.source_detached AND EXISTS (
    SELECT 1 FROM channel_messages m
    JOIN channels c ON (c.organization_id,c.workspace_id,c.id,c.thread_epoch)=
        (m.organization_id,m.workspace_id,m.channel_id,m.thread_epoch)
    LEFT JOIN channel_messages p ON (p.organization_id,p.workspace_id,p.channel_id,p.thread_epoch,p.id)=
        (m.organization_id,m.workspace_id,m.channel_id,m.thread_epoch,m.reply_to_message_id) AND p.deleted_at IS NULL
    WHERE (m.organization_id,m.workspace_id,m.channel_id,m.thread_epoch,m.id)=
        (d.organization_id,d.workspace_id,d.channel_id,d.thread_epoch,d.source_id)
    AND m.deleted_at IS NULL AND (d.target_agent_id=ANY(m.mentioned_agent_ids)
        OR (m.author_account_id IS NOT NULL AND d.target_agent_id=p.author_principal_id)
        OR (m.default_response_revision=c.default_response_revision AND d.target_agent_id=c.default_response_agent_id AND {can_reply})))")
}

pub(super) async fn source_live(
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    d: &Delivery,
) -> Result<bool> {
    let s = key.scope;
    if d.input_kind == "ambient" {
        return Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM cards c JOIN boards b
            ON (b.organization_id,b.workspace_id,b.id)=(c.organization_id,c.workspace_id,c.board_id)
            JOIN columns k ON (k.organization_id,k.workspace_id,k.board_id,k.id)=(c.organization_id,c.workspace_id,c.board_id,c.column_id)
            WHERE (c.organization_id,c.workspace_id,c.id,c.execution_agent_id)=($1,$2,$3,$4)
              AND b.assigned_agent_attention='all' AND k.category IN ('active','review'))")
            .bind(s.organization_id).bind(s.workspace_id).bind(d.card_id).bind(d.target_agent_id).fetch_one(&mut **tx).await?);
    }
    if d.input_kind != "explicit_mention" {
        return Ok(true);
    }
    if d.channel_id.is_some() {
        let live = channel_source_live();
        return Ok(sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT {live} FROM deliveries d
            WHERE (d.organization_id,d.workspace_id,d.id)=($1,$2,$3)"
        )))
        .bind(s.organization_id)
        .bind(s.workspace_id)
        .bind(key.id)
        .fetch_one(&mut **tx)
        .await?);
    }
    if d.source_detached {
        return Ok(false);
    }
    let sql = "SELECT EXISTS (SELECT 1 FROM card_comments WHERE (organization_id,workspace_id,id,card_id)=($1,$2,$3,$4)
           AND deleted_at IS NULL AND $5=ANY(mentioned_agent_ids))";
    Ok(sqlx::query_scalar(sql)
        .bind(s.organization_id)
        .bind(s.workspace_id)
        .bind(d.source_id)
        .bind(d.card_id.or(d.channel_id))
        .bind(d.target_agent_id)
        .fetch_one(&mut **tx)
        .await?)
}

pub(super) async fn check_folders_revision(
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    delivery: &Delivery,
    offered: i64,
) -> Result<()> {
    if delivery.offered_folders_revision != Some(offered) {
        return Err(DeliveryError::Stale);
    }
    let current: i64 = sqlx::query_scalar(
        "SELECT folders_revision FROM agents
        WHERE (organization_id,workspace_id,machine_id,id)=($1,$2,$3,$4) AND removed_at IS NULL",
    )
    .bind(key.scope.organization_id)
    .bind(key.scope.workspace_id)
    .bind(delivery.machine_id)
    .bind(delivery.target_agent_id)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(DeliveryError::Stale)?;
    if current != offered {
        return Err(DeliveryError::Stale);
    }
    Ok(())
}

pub(super) async fn fence(
    tx: &mut Transaction<'_, Postgres>,
    s: WorkspaceScope,
    d: &Delivery,
) -> Result<Option<Uuid>> {
    Ok(sqlx::query_scalar("SELECT run_fence FROM work_claims WHERE (organization_id,workspace_id,card_id,id) = ($1,$2,$3,$4) AND closed_at IS NULL")
        .bind(s.organization_id).bind(s.workspace_id).bind(d.card_id).bind(d.work_claim_id).fetch_optional(&mut **tx).await?)
}

pub(super) async fn terminal(
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    state: &str,
    reason: &str,
) -> Result<()> {
    let s = key.scope;
    sqlx::query(
        "UPDATE deliveries d SET state=$4,outcome=$4,reason=$5,retry_at=NULL,claim_by=NULL,
        failure_channel_seq=CASE WHEN $4='failed' AND d.channel_id IS NOT NULL THEN COALESCE((
            SELECT max(m.seq) FROM channel_messages m
            WHERE (m.organization_id,m.workspace_id,m.channel_id,m.thread_epoch)=
                  (d.organization_id,d.workspace_id,d.channel_id,d.thread_epoch) AND m.entry_kind='message'
        ),0) END,
        attempt_lease_until=NULL,lease_until=NULL,task_status=$4,task_observed_at=clock_timestamp(),
        status_dirty_generation=status_dirty_generation+1,
        status_dirty_at=CASE WHEN status_dirty_generation=status_notified_generation THEN clock_timestamp() ELSE status_dirty_at END,
        updated_at=clock_timestamp()
        WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
    )
    .bind(s.organization_id)
    .bind(s.workspace_id)
    .bind(key.id)
    .bind(state)
    .bind(reason)
    .execute(&mut **tx)
    .await?;
    crate::cloud_agents::stop_deliveries(tx, s, &[key.id]).await?;
    if state == "superseded" {
        super::automation::settle_superseded_runs(tx, s).await?;
    }
    super::unpark(&mut *tx, s).await?;
    Ok(())
}

pub(super) async fn attention_failure(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    key: Key,
    d: &Delivery,
    anchor: &AnchorState,
    reason: &str,
) -> Result<crate::kanban::DeliveryEffects> {
    use crate::inbox::{NotificationCategory, NotificationInput, record_batch};
    let s = key.scope;
    let triggerer = d.attention_identity();
    let actor: Option<Uuid> = sqlx::query_scalar(
        "SELECT m.account_id FROM principals p JOIN members m
        ON (p.organization_id,p.workspace_id,p.member_id)=(m.organization_id,m.workspace_id,m.id)
        WHERE (p.organization_id,p.workspace_id,p.id)=($1,$2,$3)",
    )
    .bind(s.organization_id)
    .bind(s.workspace_id)
    .bind(triggerer.principal)
    .fetch_optional(&mut **tx)
    .await?;
    let mut candidates: Vec<Uuid> = if let Some(owner) = anchor.dm_owner {
        vec![owner]
    } else {
        sqlx::query_scalar(
            "SELECT account_id FROM organization_members WHERE organization_id=$1 AND active",
        )
        .bind(s.organization_id)
        .fetch_all(&mut **tx)
        .await?
    };
    let authz = auth.authority().authorizer();
    if let Some(channel) = d.channel_id {
        candidates = crate::channels::visible_humans(tx, authz, s, channel, &candidates).await?;
    }
    let actor = triggerer.account.or(actor);
    let mut recipients = Vec::new();
    for candidate in candidates {
        match authz.workspace_admission(tx, human(candidate), s).await {
            Ok(read) if read.authorize(candidate, WorkspaceAction::Read).is_ok() => {
                if anchor.dm_owner.is_some() || Some(candidate) == actor {
                    recipients = vec![candidate];
                    break;
                }
                if read.administrator() {
                    recipients.push(candidate);
                }
            }
            Ok(_) | Err(AuthorityError::Denied) => (),
            Err(error) => return Err(error.into()),
        }
    }
    let notices = recipients
        .iter()
        .copied()
        .map(|recipient_account_id| NotificationInput {
            id: Uuid::new_v4(),
            scope: s,
            recipient_account_id,
            category: NotificationCategory::System,
            reason: reason.into(),
            anchor_id: d.card_id.or(d.channel_id).expect("delivery anchor"),
            anchor_kind: if d.card_id.is_some() {
                "card"
            } else {
                "channel"
            }
            .into(),
            source_kind: "delivery".into(),
            source_id: key.id,
            gate_id: None,
            message_id: None,
            comment_id: None,
            title: None,
            body: None,
            created_at: None,
        });
    let batch = record_batch(tx, s, notices).await?;
    Ok((
        recipients.into_iter().collect(),
        crate::events::ReplayEffects::with_wake(batch.next_wake_at),
    ))
}
