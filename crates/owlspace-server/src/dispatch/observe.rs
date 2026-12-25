use std::{collections::BTreeSet, future::Future, pin::Pin};

use sqlx::{AssertSqlSafe, Postgres, Transaction};
use uuid::Uuid;

use crate::{
    authority::{Authorizer, WorkspaceScope},
    channels::{self, Change, ChannelDelta, ChannelObserver, Kind, Participant},
    kanban::{self, WorkflowChanges, WorkflowObserver},
};

use super::{
    Anchor, DispatchObserver, Identity, Initiator, Input, ObserverEffects, Reservation, guard,
};

impl WorkflowObserver for DispatchObserver {
    fn before_commit<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        changes: WorkflowChanges<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<ObserverEffects, kanban::KanbanError>> + Send + 'a>>
    {
        Box::pin(self.workflow(tx, changes))
    }
}

impl ChannelObserver for DispatchObserver {
    fn before_commit<'a>(
        &'a self,
        tx: &'a mut Transaction<'_, Postgres>,
        delta: ChannelDelta<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<ObserverEffects, channels::ChannelError>> + Send + 'a>>
    {
        Box::pin(self.channel(tx, delta))
    }
}

#[derive(sqlx::FromRow)]
struct CardAnchor {
    board_id: Uuid,
    revision: i64,
    category: String,
    archived: bool,
    project_id: Option<Uuid>,
    eligibility_generation: i64,
    execution_agent_id: Option<Uuid>,
    execution_authorizer_account_id: Option<Uuid>,
    execution_authorizer_principal_id: Option<Uuid>,
    ambient: bool,
    ready: bool,
}

impl CardAnchor {
    async fn load(
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        id: Uuid,
    ) -> Result<Self, sqlx::Error> {
        let prerequisites = kanban::UNSATISFIED_PREREQUISITES;
        let query = format!("SELECT c.board_id, c.revision, k.category, (c.archived_at IS NOT NULL OR b.archived_at IS NOT NULL) AS archived,
            COALESCE(c.project_id,b.project_id,w.default_project_id) AS project_id, c.eligibility_generation,
            c.execution_agent_id, c.execution_authorizer_account_id, c.execution_authorizer_principal_id,
            b.assigned_agent_attention='all' AS ambient,
            k.category='ready' AND NOT EXISTS ({prerequisites} AND (d.organization_id,d.workspace_id,d.card_id)=($1,$2,$3)) AS ready
            FROM cards c JOIN boards b ON (b.organization_id,b.workspace_id,b.id)=(c.organization_id,c.workspace_id,c.board_id)
            JOIN workspaces w ON (w.organization_id,w.id)=(c.organization_id,c.workspace_id)
            JOIN columns k ON (k.organization_id,k.workspace_id,k.board_id,k.id)=(c.organization_id,c.workspace_id,c.board_id,c.column_id)
            WHERE (c.organization_id,c.workspace_id,c.id)=($1,$2,$3)");
        sqlx::query_as(AssertSqlSafe(query))
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(id)
            .fetch_one(&mut **tx)
            .await
    }

    fn anchor(&self, id: Uuid, input: Input) -> Anchor {
        Anchor::Card {
            id,
            board: self.board_id,
            generation: (input == Input::Work).then_some(self.eligibility_generation),
        }
    }

    fn authorizer(&self) -> Identity {
        Identity {
            account: self.execution_authorizer_account_id,
            principal: self.execution_authorizer_principal_id,
        }
    }
}

impl DispatchObserver {
    async fn workflow(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        changes: WorkflowChanges<'_>,
    ) -> Result<ObserverEffects, kanban::KanbanError> {
        let mut effects = ObserverEffects::default();
        let scope = changes.scope;
        if matches!(changes.actor, Initiator::Human { .. }) {
            reset_card_actions(tx, &changes).await?;
        }
        if let Some(actor) = changes.actor.agent() {
            let mut candidates: Vec<_> = changes
                .eligible
                .iter()
                .filter(|item| item.execution_agent_id.is_some())
                .map(|item| item.card_id)
                .collect();
            candidates.extend(
                changes
                    .agent_mentions
                    .iter()
                    .filter(|mention| mention.agent_id != actor)
                    .map(|mention| mention.card_id),
            );
            if changes.substantive_input.is_some() {
                candidates.extend(changes.direct_card);
            }
            guard::lock_cards(tx, scope, &candidates).await?;
        }
        for event in changes.events {
            if event.event_type == "board.updated" {
                guard::clear_disabled(tx, scope, Some(event.resource_id), None).await?;
                if super::route::supersede_routes(
                    tx,
                    scope,
                    super::RouteChange::Board(event.resource_id),
                )
                .await?
                {
                    effects.wake(
                        sqlx::query_scalar("SELECT clock_timestamp()")
                            .fetch_one(&mut **tx)
                            .await?,
                    );
                }
            }
        }
        let card_ids: BTreeSet<_> = changes
            .events
            .iter()
            .filter(|e| e.resource_kind == "card")
            .map(|e| e.resource_id)
            .collect();
        for id in card_ids {
            let card = CardAnchor::load(tx, scope, id).await?;
            if supersede_card_changes(tx, &changes, id, &card).await? {
                effects.wake(
                    sqlx::query_scalar("SELECT clock_timestamp()")
                        .fetch_one(&mut **tx)
                        .await?,
                );
            }
            if card.archived {
                continue;
            }
            if card.ready
                && let Some(target) = card.execution_agent_id
                && let Some(eligible) = changes
                    .eligible
                    .iter()
                    .find(|e| e.card_id == id && e.generation == card.eligibility_generation)
            {
                self.reserve(
                    tx,
                    changes.authorizer,
                    scope,
                    Reservation {
                        anchor: card.anchor(id, Input::Work),
                        input: Input::Work,
                        target,
                        source_kind: Some("card_eligibility"),
                        source_id: Some(id),
                        source_revision: Some(card.eligibility_generation),
                        latest_id: None,
                        latest_seq: None,
                        actor: changes.actor,
                        authorizer: card.authorizer(),
                        correlation: changes.source_id,
                        causation: Some(eligible.event_id),
                        project: card.project_id,
                    },
                    &mut effects,
                )
                .await?;
            }
            self.card_attention(tx, &changes, &card, id, &mut effects)
                .await?;
        }
        Ok(effects)
    }

    async fn card_attention(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        changes: &WorkflowChanges<'_>,
        card: &CardAnchor,
        id: Uuid,
        effects: &mut ObserverEffects,
    ) -> Result<(), kanban::KanbanError> {
        let scope = changes.scope;
        for mention in changes
            .agent_mentions
            .iter()
            .filter(|m| m.card_id == id && Some(m.agent_id) != changes.actor.agent())
        {
            self.reserve(
                tx,
                changes.authorizer,
                scope,
                Reservation {
                    anchor: card.anchor(id, Input::Mention),
                    input: Input::Mention,
                    target: mention.agent_id,
                    source_kind: Some("card_comment"),
                    source_id: Some(mention.comment_id),
                    source_revision: Some(mention.comment_revision),
                    latest_id: Some(mention.comment_id),
                    latest_seq: Some(card.revision),
                    actor: changes.actor,
                    authorizer: changes.actor.authority(),
                    correlation: changes.source_id,
                    causation: Some(mention.event_id),
                    project: card.project_id,
                },
                effects,
            )
            .await?;
        }
        if changes.direct_card == Some(id)
            && card.ambient
            && matches!(card.category.as_str(), "active" | "review")
            && let Some((input_id, event_id)) = changes.substantive_input
            && let Some(target) = card
                .execution_agent_id
                .filter(|t| Some(*t) != changes.actor.agent())
            && !changes
                .agent_mentions
                .iter()
                .any(|m| m.card_id == id && m.agent_id == target)
        {
            self.reserve(
                tx,
                changes.authorizer,
                scope,
                Reservation {
                    anchor: card.anchor(id, Input::Ambient),
                    input: Input::Ambient,
                    target,
                    source_kind: Some("card_feedback"),
                    source_id: Some(event_id),
                    source_revision: None,
                    latest_id: Some(input_id),
                    latest_seq: Some(card.revision),
                    actor: changes.actor,
                    authorizer: changes.actor.authority(),
                    correlation: changes.source_id,
                    causation: Some(event_id),
                    project: card.project_id,
                },
                effects,
            )
            .await?;
        }
        Ok(())
    }

    async fn channel(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        delta: ChannelDelta<'_>,
    ) -> Result<ObserverEffects, channels::ChannelError> {
        let mut effects = ObserverEffects::default();
        let scope = delta.scope;
        let channel = delta.channel;
        detach_prior_targets(tx, &delta).await?;
        if channel.kind == Kind::HumanDm || delta.viewer {
            return Ok(effects);
        }
        if matches!(delta.change, Change::Reset | Change::Channel) {
            guard::clear_disabled(tx, scope, None, Some(channel.id)).await?;
            supersede_channel(tx, scope, channel, delta.authorizer, &mut effects).await?;
        }
        let actor = match delta.actor {
            Participant::Human(account) => Initiator::Human {
                account,
                principal: None,
            },
            Participant::Agent(id) => {
                delta
                    .managed_authorizer
                    .map_or(Initiator::Agent(id), |authorizer| Initiator::Managed {
                        agent: id,
                        authorizer,
                    })
            }
        };
        if matches!(actor, Initiator::Human { .. })
            && delta.change == Change::Appended
            && matches!(channel.kind, Kind::Public | Kind::Private)
        {
            guard::reset(tx, scope, None, Some(channel.id)).await?;
        }
        let Some(message) = delta.message.filter(|m| {
            m.thread_epoch == channel.thread_epoch
                && channel.archived_at.is_none()
                && delta.can_read
        }) else {
            return Ok(effects);
        };
        let (input, targets) = match (channel.kind, delta.change, actor) {
            (Kind::Dm, Change::Appended, Initiator::Human { .. }) => {
                (Input::Dm, channel.dm_agent_id.into_iter().collect())
            }
            (Kind::Public | Kind::Private, Change::Appended | Change::Edited, _) => {
                (Input::Mention, delta.new_agent_mentions.to_vec())
            }
            _ => return Ok(effects),
        };
        if targets.is_empty() {
            return Ok(effects);
        }
        let project = super::route::channel_project(tx, scope, channel.project_id).await?;
        let anchor = Anchor::Channel {
            id: channel.id,
            epoch: channel.thread_epoch,
        };
        for target in targets.into_iter().filter(|t| Some(*t) != actor.agent()) {
            if channel.kind == Kind::Private {
                let member: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM channel_members
                    WHERE (organization_id,workspace_id,channel_id,agent_id)=($1,$2,$3,$4))",
                )
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(channel.id)
                .bind(target)
                .fetch_one(&mut **tx)
                .await?;
                if !member {
                    continue;
                }
            }
            self.reserve(
                tx,
                delta.authorizer,
                scope,
                Reservation {
                    anchor,
                    input,
                    target,
                    source_kind: Some("channel_message"),
                    source_id: Some(message.id),
                    source_revision: Some(message.revision),
                    latest_id: Some(message.id),
                    latest_seq: Some(message.seq),
                    actor,
                    authorizer: actor.authority(),
                    correlation: delta.source_id,
                    causation: None,
                    project,
                },
                &mut effects,
            )
            .await?;
        }
        Ok(effects)
    }

    pub(crate) async fn explicit_work(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        authz: Authorizer,
        scope: WorkspaceScope,
        card_id: Uuid,
        actor: Initiator,
        source: Uuid,
    ) -> Result<(super::ReservationResult, ObserverEffects), kanban::KanbanError> {
        let card = CardAnchor::load(tx, scope, card_id).await?;
        let Some(target) = card
            .execution_agent_id
            .filter(|_| card.ready && !card.archived)
        else {
            return Err(kanban::KanbanError::Invalid(
                "dispatch requires a ready eligible Card with an execution Agent",
            ));
        };
        if matches!(actor, Initiator::Human { .. }) {
            guard::reset(tx, scope, Some(card_id), None).await?;
        }
        if actor.agent().is_some() {
            guard::lock_cards(tx, scope, &[card_id]).await?;
        }
        supersede_card(tx, scope, card_id, &card, false).await?;
        super::route::supersede_routes(tx, scope, super::RouteChange::Card(card_id)).await?;
        let mut effects = ObserverEffects::default();
        let result = self
            .reserve(
                tx,
                authz,
                scope,
                Reservation {
                    anchor: card.anchor(card_id, Input::Work),
                    input: Input::Work,
                    target,
                    source_kind: Some("card_dispatch"),
                    source_id: Some(source),
                    source_revision: None,
                    latest_id: None,
                    latest_seq: None,
                    actor,
                    authorizer: card.authorizer(),
                    correlation: source,
                    causation: None,
                    project: card.project_id,
                },
                &mut effects,
            )
            .await?;
        Ok((result, effects))
    }
}

async fn reset_card_actions(
    tx: &mut Transaction<'_, Postgres>,
    changes: &WorkflowChanges<'_>,
) -> Result<(), sqlx::Error> {
    let scope = changes.scope;
    let directly_moved = changes
        .events
        .iter()
        .filter(|event| event.event_type == "card.moved")
        .map(|event| event.resource_id);
    for card in changes
        .direct_card
        .into_iter()
        .chain(directly_moved)
        .collect::<BTreeSet<_>>()
    {
        guard::reset(tx, scope, Some(card), None).await?;
    }
    Ok(())
}

async fn supersede_card_changes(
    tx: &mut Transaction<'_, Postgres>,
    changes: &WorkflowChanges<'_>,
    id: Uuid,
    card: &CardAnchor,
) -> Result<bool, sqlx::Error> {
    let completed_by_agent = changes.actor.agent().filter(|_| {
        changes.events.iter().any(|e| {
            e.resource_id == id
                && e.event_type == "card.moved"
                && e.payload["from_category"] == "active"
                && matches!(e.payload["to_category"].as_str(), Some("review" | "done"))
        })
    });
    let exited_active = changes.events.iter().any(|e| {
        e.resource_id == id
            && e.event_type == "card.moved"
            && e.payload["from_category"] == "active"
            && e.payload["to_category"] != "active"
    });
    let settled = if let Some(agent) = completed_by_agent {
        let stopped = sqlx::query_scalar(
            "UPDATE deliveries SET state='succeeded',outcome='succeeded',reason='workflow_completed',retry_at=NULL,claim_by=NULL,
            attempt_lease_until=NULL,lease_until=NULL,task_status='succeeded',task_observed_at=clock_timestamp(),
            status_dirty_generation=status_dirty_generation+(card_id IS NOT NULL)::int,status_dirty_at=clock_timestamp(),updated_at=clock_timestamp()
            WHERE (organization_id,workspace_id,card_id,target_agent_id)=($1,$2,$3,$4)
            AND purpose='work' AND state='claimed' AND lease_until>clock_timestamp() RETURNING id",
        )
        .bind(changes.scope.organization_id)
        .bind(changes.scope.workspace_id)
        .bind(id)
        .bind(agent)
        .fetch_all(&mut **tx)
        .await?;
        crate::cloud_agents::stop_deliveries(tx, changes.scope, &stopped).await?;
        !stopped.is_empty()
    } else {
        false
    };
    let superseded = supersede_card(tx, changes.scope, id, card, exited_active).await?;
    let route = changes.card_route_changed
        && changes.direct_card == Some(id)
        && super::route::supersede_routes(tx, changes.scope, super::RouteChange::Card(id)).await?;
    Ok(settled || superseded || route)
}

async fn supersede_card(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    id: Uuid,
    card: &CardAnchor,
    exited_active: bool,
) -> Result<bool, sqlx::Error> {
    let stopped=sqlx::query_scalar("UPDATE deliveries SET state='superseded',reason=CASE WHEN board_id<>$5 AND NOT $4 THEN 'anchor_route_changed' ELSE 'card_changed' END,retry_at=NULL,claim_by=NULL,
        attempt_lease_until=NULL,lease_until=NULL,task_status='superseded',task_observed_at=clock_timestamp(),
        status_dirty_generation=status_dirty_generation+(card_id IS NOT NULL)::int,status_dirty_at=clock_timestamp(),updated_at=clock_timestamp()
        WHERE (organization_id,workspace_id,card_id)=($1,$2,$3) AND state IN ('pending','offered','receipted','claimed','parked')
        AND ((purpose='automation' AND $4 AND state<>'claimed') OR (purpose<>'automation' AND ($4 OR (board_id<>$5 AND NOT (purpose='work' AND state='claimed')))) OR (purpose='work' AND ($6 OR eligibility_generation<>$7 OR target_agent_id IS DISTINCT FROM $8
            OR (state='claimed' AND $9<>'active') OR (state<>'claimed' AND NOT $10)))
            OR (input_kind='ambient' AND (target_agent_id IS DISTINCT FROM $8 OR (state<>'claimed' AND $9 NOT IN ('active','review'))))) RETURNING id")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(card.archived).bind(card.board_id)
        .bind(exited_active).bind(card.eligibility_generation).bind(card.execution_agent_id).bind(&card.category).bind(card.ready)
        .fetch_all(&mut **tx).await?;
    let changed = !stopped.is_empty();
    if changed {
        crate::cloud_agents::stop_deliveries(tx, scope, &stopped).await?;
        super::automation::settle_superseded_runs(tx, scope).await?;
    }
    Ok(changed)
}

pub(crate) async fn detach_comment_mentions(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    card: Uuid,
    comment: Uuid,
    removed: &[Uuid],
) -> Result<(), sqlx::Error> {
    if !removed.is_empty() {
        sqlx::query(
            "UPDATE deliveries SET source_detached=true
            WHERE (organization_id,workspace_id,card_id,source_id)=($1,$2,$3,$4)
              AND source_kind='card_comment' AND input_kind='explicit_mention'
              AND target_agent_id=ANY($5) AND state<>'claimed' AND NOT source_detached",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(card)
        .bind(comment)
        .bind(removed)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn detach_prior_targets(
    tx: &mut Transaction<'_, Postgres>,
    delta: &ChannelDelta<'_>,
) -> Result<(), sqlx::Error> {
    let scope = delta.scope;
    let channel = delta.channel;
    if delta.change == Change::Edited
        && !delta.new_agent_mentions.is_empty()
        && let Some(message) = delta.message
    {
        // These are additions, not continuous targets. Invalidate the earlier intent
        // even if dispatch admission for the new intent is denied.
        sqlx::query(
            "UPDATE deliveries SET source_detached=true WHERE
                (organization_id,workspace_id,channel_id,source_id)=($1,$2,$3,$4)
                AND target_agent_id=ANY($5) AND NOT source_detached",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(channel.id)
        .bind(message.id)
        .bind(delta.new_agent_mentions)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn supersede_channel(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    channel: &channels::Channel,
    authz: super::Authorizer,
    effects: &mut ObserverEffects,
) -> Result<(), channels::ChannelError> {
    let mut revoked = Vec::new();
    if channel.kind == Kind::Private && channel.archived_at.is_none() {
        let candidates: Vec<(Uuid, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
            "SELECT d.id,d.authorizer_account_id,d.authorizer_principal_id FROM deliveries d
             WHERE (d.organization_id,d.workspace_id,d.channel_id)=($1,$2,$3)
             AND (d.state IN ('pending','offered','receipted','parked') OR
                  (d.state='claimed' AND EXISTS (SELECT 1 FROM cloud_service_connections c
                    WHERE (c.organization_id,c.machine_id)=(d.organization_id,d.machine_id))))",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(channel.id)
        .fetch_all(&mut **tx)
        .await?;
        for (id, account, principal) in candidates {
            if !super::store::channel_authorizer(
                tx,
                authz,
                scope,
                Identity { account, principal },
                channel.id,
            )
            .await?
            {
                revoked.push(id);
            }
        }
    }
    let stopped = sqlx::query_scalar("UPDATE deliveries d SET state='superseded',reason='channel_changed',retry_at=NULL,claim_by=NULL,
                attempt_lease_until=NULL,lease_until=NULL,task_status='superseded',task_observed_at=clock_timestamp(),
        status_dirty_generation=status_dirty_generation+1,status_dirty_at=clock_timestamp(),updated_at=clock_timestamp()
                WHERE (d.organization_id,d.workspace_id,d.channel_id)=($1,$2,$3)
                AND d.state IN ('pending','offered','receipted','claimed','parked')
                AND ((d.thread_epoch<>$4 AND d.state<>'claimed') OR $5 OR d.id=ANY($7) OR ($6 AND NOT EXISTS (SELECT 1 FROM channel_members m
                    WHERE (m.organization_id,m.workspace_id,m.channel_id,m.agent_id)=(d.organization_id,d.workspace_id,d.channel_id,d.target_agent_id)))) RETURNING d.id")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(channel.id).bind(channel.thread_epoch)
                .bind(channel.archived_at.is_some()).bind(channel.kind == Kind::Private).bind(revoked).fetch_all(&mut **tx).await?;
    crate::cloud_agents::stop_deliveries(tx, scope, &stopped).await?;
    super::unpark(tx, scope).await?;
    let rerouted =
        super::route::supersede_routes(tx, scope, super::RouteChange::Channel(channel.id)).await?;
    if !stopped.is_empty() || rerouted {
        effects.wake(
            sqlx::query_scalar("SELECT clock_timestamp()")
                .fetch_one(&mut **tx)
                .await?,
        );
    }
    Ok(())
}
