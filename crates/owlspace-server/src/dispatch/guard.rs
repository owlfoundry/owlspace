use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    authority::{Authorizer, WorkspaceAction, WorkspaceScope},
    inbox::{NotificationCategory, NotificationInput},
};

use super::{Anchor, ObserverEffects, human};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct GuardOverrides {
    pub warning: Option<i32>,
    pub hard_stop: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum ThresholdSource {
    System,
    Organization,
    Workspace,
    Anchor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Threshold {
    pub value: i32,
    pub source: ThresholdSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectiveGuard {
    pub warning: Threshold,
    pub hard_stop: Threshold,
}

pub(crate) async fn policy(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    board: Option<Uuid>,
    channel: Option<Uuid>,
) -> Result<EffectiveGuard, sqlx::Error> {
    // The Workspace lock protects local policy and anchors. Organization values are
    // a plain READ COMMITTED snapshot; upgrading this join to a row lock is not safe.
    let (warning, warning_source, hard_stop, hard_stop_source) = sqlx::query_as(
        "WITH tiers AS (
            SELECT o.loop_guard_warning_override ow, o.loop_guard_hard_stop_override oh,
                w.loop_guard_warning_override ww, w.loop_guard_hard_stop_override wh,
                COALESCE(b.loop_guard_warning_override, c.loop_guard_warning_override) aw,
                COALESCE(b.loop_guard_hard_stop_override, c.loop_guard_hard_stop_override) ah
            FROM workspaces w JOIN organizations o ON o.id=w.organization_id
            LEFT JOIN boards b ON (b.organization_id,b.workspace_id,b.id)=($1,$2,$3)
            LEFT JOIN channels c ON (c.organization_id,c.workspace_id,c.id)=($1,$2,$4)
            WHERE (w.organization_id,w.id)=($1,$2)
        ) SELECT COALESCE(aw,ww,ow,15), CASE WHEN aw IS NOT NULL THEN 'anchor' WHEN ww IS NOT NULL THEN 'workspace'
                WHEN ow IS NOT NULL THEN 'organization' ELSE 'system' END,
            COALESCE(ah,wh,oh,30), CASE WHEN ah IS NOT NULL THEN 'anchor' WHEN wh IS NOT NULL THEN 'workspace'
                WHEN oh IS NOT NULL THEN 'organization' ELSE 'system' END FROM tiers",
    )
    .bind(scope.organization_id).bind(scope.workspace_id).bind(board).bind(channel).fetch_one(&mut **tx).await?;
    Ok(EffectiveGuard {
        warning: Threshold {
            value: warning,
            source: warning_source,
        },
        hard_stop: Threshold {
            value: hard_stop,
            source: hard_stop_source,
        },
    })
}

#[derive(Clone, Copy, Debug)]
pub struct RateLimit {
    pub window_seconds: u32,
    pub burst: u32,
    /// Additional hold after a saturated window.
    pub cooldown_seconds: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct RatePolicy {
    pub workspace: RateLimit,
    pub agent: RateLimit,
}

impl RatePolicy {
    pub const DEFAULT: Self = Self {
        workspace: RateLimit {
            window_seconds: 60,
            burst: 120,
            cooldown_seconds: 15,
        },
        agent: RateLimit {
            window_seconds: 60,
            burst: 40,
            cooldown_seconds: 5,
        },
    };
}

impl Default for RatePolicy {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(sqlx::FromRow)]
pub(super) struct Counter {
    id: Uuid,
    consecutive: i64,
    paused: bool,
    warning_emitted: bool,
}

// Applied by policy mutations before releasing the Workspace fence. A disabled Hard
// Stop clears the pause without discarding the streak or re-emitting its warning.
pub(super) async fn clear_disabled(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    board: Option<Uuid>,
    channel: Option<Uuid>,
) -> Result<(), sqlx::Error> {
    sqlx::query("WITH disabled AS (
        SELECT g.id FROM guard_counters g JOIN workspaces w ON (w.organization_id,w.id)=(g.organization_id,g.workspace_id)
        JOIN organizations o ON o.id=w.organization_id
        LEFT JOIN cards c ON (c.organization_id,c.workspace_id,c.id)=(g.organization_id,g.workspace_id,g.card_id)
        LEFT JOIN boards b ON (b.organization_id,b.workspace_id,b.id)=(c.organization_id,c.workspace_id,c.board_id)
        LEFT JOIN channels ch ON (ch.organization_id,ch.workspace_id,ch.id)=(g.organization_id,g.workspace_id,g.channel_id)
        WHERE (g.organization_id,g.workspace_id)=($1,$2) AND g.paused
            AND ($3::uuid IS NULL OR b.id=$3) AND ($4::uuid IS NULL OR ch.id=$4)
            AND COALESCE(b.loop_guard_hard_stop_override, ch.loop_guard_hard_stop_override,
                w.loop_guard_hard_stop_override,o.loop_guard_hard_stop_override,30)=0
    ) UPDATE guard_counters g SET paused=false,updated_at=clock_timestamp() FROM disabled
        WHERE (g.organization_id,g.workspace_id,g.id)=($1,$2,disabled.id)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(board).bind(channel).execute(&mut **tx).await?;
    Ok(())
}

pub(super) async fn reset(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    card: Option<Uuid>,
    channel: Option<Uuid>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE guard_counters SET consecutive=0, paused=false, warning_emitted=false, updated_at=clock_timestamp()
        WHERE (organization_id,workspace_id)=($1,$2) AND (card_id=$3 OR channel_id=$4)
        AND (consecutive<>0 OR paused OR warning_emitted)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(channel).execute(&mut **tx).await?;
    Ok(())
}

// A Card mutation can supersede and reserve on more than one anchor. Acquire every
// potentially needed counter before its first delivery write; counters are then reused
// in admission, with a fresh count for each candidate.
pub(super) async fn lock_cards(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    cards: &[Uuid],
) -> Result<(), sqlx::Error> {
    if !cards.is_empty() {
        sqlx::query(
            "INSERT INTO guard_counters (organization_id,workspace_id,id,card_id)
            SELECT organization_id,workspace_id,gen_random_uuid(),id FROM cards
            WHERE (organization_id,workspace_id)=($1,$2) AND id=ANY($3) AND archived_at IS NULL
            ORDER BY id ON CONFLICT DO NOTHING",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(cards)
        .execute(&mut **tx)
        .await?;
        sqlx::query(
            "SELECT id FROM guard_counters WHERE (organization_id,workspace_id)=($1,$2)
            AND card_id=ANY($3) ORDER BY card_id FOR UPDATE",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(cards)
        .fetch_all(&mut **tx)
        .await?;
    }
    Ok(())
}

pub(super) async fn prepare(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    anchor: Anchor,
) -> Result<(EffectiveGuard, Option<Counter>), sqlx::Error> {
    let (card, board, channel) = anchor.ids();
    let policy = policy(tx, scope, board, channel).await?;
    // Channel inserts select only public/private rows. In particular a DM never has a counter.
    sqlx::query("INSERT INTO guard_counters (organization_id,workspace_id,id,card_id,channel_id)
        SELECT $1,$2,$3,$4,$5 WHERE $4 IS NOT NULL OR EXISTS (
            SELECT 1 FROM channels WHERE (organization_id,workspace_id,id)=($1,$2,$5) AND kind IN ('public','private'))
        ON CONFLICT DO NOTHING").bind(scope.organization_id).bind(scope.workspace_id).bind(Uuid::new_v4())
        .bind(card).bind(channel).execute(&mut **tx).await?;
    let mut counter: Option<Counter> = sqlx::query_as(
        "SELECT id,consecutive,paused,warning_emitted FROM guard_counters
        WHERE (organization_id,workspace_id)=($1,$2) AND (card_id=$3 OR channel_id=$4) FOR UPDATE",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(card)
    .bind(channel)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(current) = &mut counter
        && current.paused
        && policy.hard_stop.value == 0
    {
        sqlx::query(
            "UPDATE guard_counters SET paused=false, updated_at=clock_timestamp()
            WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(current.id)
        .execute(&mut **tx)
        .await?;
        current.paused = false;
    }
    Ok((policy, counter))
}

impl Counter {
    pub(super) const fn paused(&self) -> bool {
        self.paused
    }

    pub(super) async fn admit(
        self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        policy: EffectiveGuard,
    ) -> Result<[(bool, &'static str); 2], sqlx::Error> {
        let consecutive = self.consecutive.saturating_add(1);
        let warning = !self.warning_emitted
            && policy.warning.value > 0
            && consecutive >= i64::from(policy.warning.value);
        let stop = policy.hard_stop.value > 0 && consecutive >= i64::from(policy.hard_stop.value);
        sqlx::query("UPDATE guard_counters SET consecutive=$4,paused=$5,warning_emitted=$6,updated_at=clock_timestamp()
            WHERE (organization_id,workspace_id,id)=($1,$2,$3)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(self.id).bind(consecutive).bind(stop)
            .bind(self.warning_emitted || warning).execute(&mut **tx).await?;
        Ok([
            (warning, "loop_guard_warning"),
            (stop, "loop_guard_hard_stop"),
        ])
    }
}

pub(super) async fn rate_denial(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    agent: Uuid,
    now: OffsetDateTime,
    rates: RatePolicy,
) -> Result<Option<(&'static str, Uuid)>, sqlx::Error> {
    for (target, limit, reason) in [
        (None, rates.workspace, "workspace_wakeup_rate"),
        (Some(agent), rates.agent, "agent_wakeup_rate"),
    ] {
        if limit.burst == 0 || limit.window_seconds == 0 {
            continue;
        }
        let window = time::Duration::seconds(i64::from(limit.window_seconds));
        let cutoff = now - window - time::Duration::seconds(i64::from(limit.cooldown_seconds));
        let burst = i64::from(limit.burst);
        let recent: Option<(OffsetDateTime, OffsetDateTime)> = if let Some(target) = target {
            sqlx::query_as("SELECT min(reserved_at),max(reserved_at) FROM (
                SELECT reserved_at FROM deliveries WHERE (organization_id,workspace_id,target_agent_id)=($1,$2,$3)
                AND reserved_at>$4 ORDER BY reserved_at DESC LIMIT $5
            ) recent HAVING count(*)=$5")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(target).bind(cutoff).bind(burst).fetch_optional(&mut **tx).await?
        } else {
            sqlx::query_as(
                "SELECT min(reserved_at),max(reserved_at) FROM (
                SELECT reserved_at FROM deliveries WHERE (organization_id,workspace_id)=($1,$2)
                AND reserved_at>$3 ORDER BY reserved_at DESC LIMIT $4
            ) recent HAVING count(*)=$4",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(cutoff)
            .bind(burst)
            .fetch_optional(&mut **tx)
            .await?
        };
        if let Some((crossing, last)) = recent
            && last - crossing < window
        {
            let digest = Sha256::new()
                .chain_update(reason)
                .chain_update(target.unwrap_or(Uuid::nil()).as_bytes())
                .chain_update(crossing.unix_timestamp_nanos().to_be_bytes())
                .finalize();
            let mut bytes = [0; 16];
            bytes.copy_from_slice(&digest[..16]);
            return Ok(Some((reason, Uuid::from_bytes(bytes))));
        }
    }
    Ok(None)
}

pub(super) async fn notice(
    tx: &mut Transaction<'_, Postgres>,
    authorizer: Authorizer,
    scope: WorkspaceScope,
    anchor: Anchor,
    reason: &'static str,
    source: Uuid,
    effects: &mut ObserverEffects,
) -> Result<(), crate::authority::AuthorityError> {
    let (kind, id, candidates) = match anchor {
        Anchor::Card { id, .. } => ("card", id, sqlx::query_scalar::<_, Uuid>("SELECT m.account_id FROM card_assignees a
            JOIN principals p ON (p.organization_id,p.workspace_id,p.id)=(a.organization_id,a.workspace_id,a.principal_id)
            JOIN members m ON (m.organization_id,m.workspace_id,m.id)=(p.organization_id,p.workspace_id,p.member_id)
            WHERE (a.organization_id,a.workspace_id,a.card_id)=($1,$2,$3)
            UNION SELECT account_id FROM members WHERE (organization_id,workspace_id)=($1,$2) AND role='admin' AND active
            UNION SELECT account_id FROM organization_members WHERE organization_id=$1 AND role IN ('owner','admin') AND active")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_all(&mut **tx).await?),
        Anchor::Channel { id, .. } => ("channel", id, sqlx::query_scalar::<_, Uuid>("WITH targets AS (
            SELECT dm_user_account_id,kind FROM channels WHERE (organization_id,workspace_id,id)=($1,$2,$3)
        ) SELECT dm_user_account_id FROM targets WHERE kind='dm'
            UNION SELECT account_id FROM channel_members WHERE (organization_id,workspace_id,channel_id)=($1,$2,$3)
                AND role='manager' AND account_id IS NOT NULL
            UNION SELECT account_id FROM members WHERE (organization_id,workspace_id)=($1,$2) AND role='admin' AND active
                AND EXISTS (SELECT 1 FROM targets WHERE kind<>'dm')
            UNION SELECT account_id FROM organization_members WHERE organization_id=$1 AND role IN ('owner','admin') AND active
                AND EXISTS (SELECT 1 FROM targets WHERE kind<>'dm')")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(id).fetch_all(&mut **tx).await?),
    };
    let (candidates, action) = if kind == "channel" {
        (
            crate::channels::visible_humans(tx, authorizer, scope, id, &candidates).await?,
            WorkspaceAction::Write,
        )
    } else {
        (candidates, WorkspaceAction::Read)
    };
    let mut accounts = Vec::new();
    for account in candidates {
        match authorizer
            .workspace(tx, human(account), scope, action)
            .await
        {
            Ok(_) => accounts.push(account),
            Err(crate::authority::AuthorityError::Denied) => (),
            Err(error) => return Err(error),
        }
    }
    effects.notices.extend(
        accounts
            .into_iter()
            .map(|recipient_account_id| NotificationInput {
                id: Uuid::new_v4(),
                scope,
                recipient_account_id,
                category: NotificationCategory::System,
                reason: reason.into(),
                anchor_kind: kind.into(),
                anchor_id: id,
                source_kind: reason.into(),
                source_id: source,
                gate_id: None,
                message_id: None,
                comment_id: None,
                title: None,
                body: None,
                created_at: None,
            }),
    );
    Ok(())
}
