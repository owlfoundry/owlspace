use std::collections::BTreeSet;

use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    authority::{AuthorityError, HumanCaller, WorkspaceAction},
    dispatch::ObserverEffects,
    events::{self, WorkspaceEventInput},
    inbox::{self, NotificationCategory, NotificationInput},
};

use super::{Card, Eligibility, KanbanError, Operation, Result, WorkflowChanges, WorkflowObserver};

#[derive(sqlx::FromRow)]
pub(super) struct MovedCard {
    pub id: Uuid,
    pub revision: i64,
    pub parent_card_id: Option<Uuid>,
}

impl Operation<'_, '_> {
    pub(super) fn event(
        &mut self,
        kind: &str,
        id: Uuid,
        revision: impl Into<Option<i64>>,
        event: &str,
        payload: Value,
    ) -> Uuid {
        let first = self.events.is_empty();
        let event_id = if first { self.source } else { Uuid::new_v4() };
        let occurred_at = OffsetDateTime::now_utc();
        self.events.push(WorkspaceEventInput {
            event_id,
            event_type: event.into(),
            resource_kind: kind.into(),
            resource_id: id,
            resource_revision: revision.into(),
            actor_kind: self.actor.kind().into(),
            actor_id: self.actor.principal.or(self.actor.account),
            audit_event_id: None,
            correlation_id: Some(self.source),
            causation_id: (!first).then_some(self.source),
            payload,
            occurred_at,
        });
        event_id
    }

    async fn project_activity_events(
        &mut self,
        card: &Card,
        operation: &str,
        summary: &Value,
    ) -> Result<Uuid> {
        let mut payload =
            json!({"card_id": card.id, "board_id": card.board_id, "revision": card.revision});
        if let Some(location) = summary.get("location") {
            self.cross_board |= location["from"]["board_id"] != location["to"]["board_id"];
            payload["from_category"] = location["from"]["category"].clone();
            payload["to_category"] = location["to"]["category"].clone();
            payload["from_column_id"] = location["from"]["column_id"].clone();
            payload["to_column_id"] = location["to"]["column_id"].clone();
        }
        if let Some(comment_id) = summary.get("comment_id") {
            payload["comment_id"] = comment_id.clone();
        }
        if operation == "prerequisite_reopened" {
            payload["prerequisite_id"] = summary["prerequisite_id"].clone();
        }
        if operation == "updated" {
            payload["content_changed"] =
                json!(summary.get("title").is_some() || summary.get("description").is_some());
            if let Some(parent) = summary.get("parent_card_id") {
                payload["parent_card_id"] = parent.clone();
            }
        } else if let Some(parent) = card.parent_card_id
            && (matches!(operation, "created" | "archived") || summary.get("location").is_some())
        {
            payload["parent_card_id"] = json!(parent);
        }
        if let Some(parent) = payload.get("parent_card_id")
            && !self.cross_board
        {
            // Parent counts include children on other Boards. Reparenting can change
            // the derived counts of both the old and the new parent.
            let parents = if parent.is_object() {
                [Some(&parent["from"]), Some(&parent["to"])]
            } else {
                [Some(parent), None]
            };
            let parents: Vec<Uuid> = parents
                .into_iter()
                .flatten()
                .filter_map(|id| Uuid::parse_str(id.as_str()?).ok())
                .collect();
            if !parents.is_empty() {
                self.cross_board = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM cards
                    WHERE (organization_id,workspace_id)=($1,$2) AND id=ANY($3) AND board_id<>$4)",
                )
                .bind(self.scope.organization_id)
                .bind(self.scope.workspace_id)
                .bind(&parents)
                .bind(card.board_id)
                .fetch_one(&mut **self.tx)
                .await?;
            }
        }
        let move_projection =
            (operation != "moved" && summary.get("location").is_some()).then(|| payload.clone());
        let event_operation = if operation == "comment_attachment_deleted" {
            "comment_updated"
        } else {
            operation
        };
        let event = self.event(
            "card",
            card.id,
            card.revision,
            &format!("card.{event_operation}"),
            payload,
        );
        if let Some(payload) = move_projection {
            self.event("card", card.id, card.revision, "card.moved", payload);
        }
        Ok(event)
    }

    /// Column retirement moves Cards within one Board and does not change eligibility.
    pub(super) async fn retired_column_activity(
        &mut self,
        from: super::boards::Column,
        to: super::boards::Column,
        rows: &[MovedCard],
    ) -> Result<()> {
        let parents: Vec<_> = rows.iter().filter_map(|row| row.parent_card_id).collect();
        if !self.cross_board && !parents.is_empty() {
            self.cross_board = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM cards
                WHERE (organization_id,workspace_id)=($1,$2) AND id=ANY($3) AND board_id<>$4)",
            )
            .bind(self.scope.organization_id)
            .bind(self.scope.workspace_id)
            .bind(parents)
            .bind(to.board_id)
            .fetch_one(&mut **self.tx)
            .await?;
        }
        let summary = json!({"location": {
            "from": {"column_id": from.id, "category": from.category.name()},
            "to": {"column_id": to.id, "category": to.category.name()}
        }});
        let mut ids = Vec::with_capacity(rows.len());
        let mut revisions = Vec::with_capacity(rows.len());
        let mut events = Vec::with_capacity(rows.len());
        for row in rows {
            let mut payload = json!({"card_id": row.id, "board_id": to.board_id, "revision": row.revision,
                "from_category": from.category.name(), "to_category": to.category.name(),
                "from_column_id": from.id, "to_column_id": to.id});
            if let Some(parent) = row.parent_card_id {
                payload["parent_card_id"] = json!(parent);
            }
            ids.push(row.id);
            revisions.push(row.revision);
            events.push(self.event("card", row.id, row.revision, "card.moved", payload));
        }
        sqlx::query("INSERT INTO card_activity
            (organization_id,workspace_id,card_id,id,actor_account_id,actor_principal_id,principal_kind,
             card_revision,operation,summary,event_id)
            SELECT $1,$2,m.id,$3,$4,$5,$6,m.revision,'moved',$7,m.event
            FROM unnest($8::uuid[],$9::bigint[],$10::uuid[]) m(id,revision,event)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(self.source)
            .bind(self.actor.account).bind(self.actor.principal).bind(self.actor.kind()).bind(summary)
            .bind(ids).bind(revisions).bind(events).execute(&mut **self.tx).await?;
        Ok(())
    }

    pub(super) async fn activity(
        &mut self,
        card: &Card,
        operation: &str,
        summary: Value,
    ) -> Result<Uuid> {
        let event = self
            .project_activity_events(card, operation, &summary)
            .await?;
        if matches!(
            operation,
            "commented"
                | "comment_updated"
                | "comment_deleted"
                | "comment_attachment_deleted"
                | "artifact_added"
                | "artifact_updated"
                | "artifact_removed"
        ) {
            self.direct_card = Some(card.id);
        }
        let substantive = match operation {
            "comment_updated" => {
                summary["body_changed"] == true
                    || summary["attachments_added"].as_u64().is_some_and(|n| n > 0)
            }
            "updated" => summary.get("title").is_some() || summary.get("description").is_some(),
            "commented"
            | "artifact_added"
            | "artifact_updated"
            | "artifact_removed"
            | "comment_attachment_deleted" => true,
            _ => false,
        };
        if substantive {
            let input = summary
                .get("comment_id")
                .or_else(|| summary.get("artifact_id"))
                .and_then(Value::as_str)
                .and_then(|id| Uuid::parse_str(id).ok())
                .unwrap_or(event);
            self.substantive_input = Some((input, event));
        }
        sqlx::query(
            "INSERT INTO card_activity
            (organization_id, workspace_id, card_id, id, actor_account_id, actor_principal_id,
             principal_kind, card_revision, operation, summary, event_id)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(card.id)
        .bind(self.source)
        .bind(self.actor.account)
        .bind(self.actor.principal)
        .bind(self.actor.kind())
        .bind(card.revision)
        .bind(operation)
        .bind(summary)
        .bind(event)
        .execute(&mut **self.tx)
        .await?;
        Ok(event)
    }

    pub(super) async fn became_eligible(&mut self, card: &Card) -> Result<()> {
        let any_assignee = card.execution_agent_id.is_some()
            || sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (
            SELECT 1 FROM card_assignees WHERE (organization_id,workspace_id,card_id)=($1,$2,$3))",
            )
            .bind(self.scope.organization_id)
            .bind(self.scope.workspace_id)
            .bind(card.id)
            .fetch_one(&mut **self.tx)
            .await?;
        let event = if any_assignee {
            "card.eligible"
        } else {
            "card.ready_unassigned"
        };
        let event_id = self.event("card", card.id, card.revision, event,
            json!({"card_id": card.id, "board_id": card.board_id, "eligibility_generation": card.eligibility_generation}));
        self.eligible.push(Eligibility {
            card_id: card.id,
            generation: card.eligibility_generation,
            execution_agent_id: card.execution_agent_id,
            event_id,
        });
        Ok(())
    }

    pub(super) async fn subscribe(&mut self, card: Uuid, account: Uuid) -> Result<()> {
        sqlx::query("INSERT INTO card_subscriptions (organization_id, workspace_id, card_id, account_id, state)
            VALUES ($1,$2,$3,$4,'following') ON CONFLICT DO NOTHING")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card).bind(account)
            .execute(&mut **self.tx).await?;
        Ok(())
    }

    fn notice(
        &mut self,
        card: Uuid,
        recipient: Uuid,
        reason: &str,
        source_id: Uuid,
        gate: Option<Uuid>,
        comment_id: Option<Uuid>,
    ) {
        self.notices.push(NotificationInput {
            id: Uuid::new_v4(),
            scope: self.scope,
            recipient_account_id: recipient,
            category: if gate.is_some() {
                NotificationCategory::NeedsAction
            } else {
                NotificationCategory::Update
            },
            reason: reason.into(),
            anchor_kind: "card".into(),
            anchor_id: card,
            source_kind: "card".into(),
            source_id,
            gate_id: gate,
            message_id: None,
            comment_id,
            title: None,
            body: None,
            created_at: None,
        });
    }

    pub(super) async fn followers(
        &mut self,
        card: Uuid,
        reason: &str,
        source_id: Uuid,
        comment_id: Option<Uuid>,
    ) -> Result<()> {
        let followers: Vec<Uuid> = sqlx::query_scalar("SELECT account_id FROM card_subscriptions
            WHERE (organization_id, workspace_id, card_id) = ($1,$2,$3) AND state = 'following' ORDER BY account_id")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card).fetch_all(&mut **self.tx).await?;
        for recipient in followers {
            if self.permits(recipient, WorkspaceAction::Read).await? {
                self.notice(card, recipient, reason, source_id, None, comment_id);
            }
        }
        Ok(())
    }

    pub(super) async fn gate_notices(&mut self, card: Uuid, gate: Uuid) -> Result<()> {
        let assignees: Vec<Uuid> = sqlx::query_scalar("SELECT m.account_id FROM card_assignees a
            JOIN principals p ON (p.organization_id,p.workspace_id,p.id) = (a.organization_id,a.workspace_id,a.principal_id)
            JOIN members m ON (m.organization_id,m.workspace_id,m.id) = (p.organization_id,p.workspace_id,p.member_id)
            WHERE (a.organization_id,a.workspace_id,a.card_id) = ($1,$2,$3) ORDER BY m.account_id")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card).fetch_all(&mut **self.tx).await?;
        let mut recipients = BTreeSet::new();
        let mut has_writer = false;
        for account in assignees {
            if self.permits(account, WorkspaceAction::Read).await? {
                recipients.insert(account);
                has_writer |= self.permits(account, WorkspaceAction::Write).await?;
            }
        }
        if !has_writer {
            for account in self.admins().await? {
                recipients.insert(account);
                has_writer = true;
            }
        }
        if !has_writer {
            return Err(KanbanError::Invalid(
                "blocking gate has no authorized human resolver",
            ));
        }
        for recipient in recipients {
            self.notice(
                card,
                recipient,
                "blocking_gate_opened",
                self.source,
                Some(gate),
                None,
            );
        }
        Ok(())
    }

    pub(super) async fn admins(&mut self) -> Result<BTreeSet<Uuid>> {
        let candidates: Vec<Uuid> = sqlx::query_scalar("SELECT account_id FROM organization_members
            WHERE organization_id = $1 AND active AND role IN ('owner','admin') UNION
            SELECT account_id FROM members WHERE (organization_id,workspace_id) = ($1,$2) AND active AND role = 'admin'
            ORDER BY account_id")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).fetch_all(&mut **self.tx).await?;
        let mut admins = BTreeSet::new();
        for account in candidates {
            if self.permits(account, WorkspaceAction::ManagePolicy).await?
                && self.permits(account, WorkspaceAction::Write).await?
                && self.permits(account, WorkspaceAction::Read).await?
            {
                admins.insert(account);
            }
        }
        Ok(admins)
    }

    pub(super) async fn permits(
        &mut self,
        account_id: Uuid,
        action: WorkspaceAction,
    ) -> Result<bool> {
        match self
            .authz
            .workspace(self.tx, HumanCaller { account_id }, self.scope, action)
            .await
        {
            Ok(_) => Ok(true),
            Err(AuthorityError::Denied) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) async fn flush(
        mut self,
        observer: Option<&dyn WorkflowObserver>,
    ) -> Result<(BTreeSet<Uuid>, events::ReplayEffects)> {
        for row in std::mem::take(&mut self.relabeled_cards) {
            self.activity(
                &row.card,
                "updated",
                json!({"position": {
                    "from": row.previous_position, "to": row.card.position,
                }}),
            )
            .await?;
        }
        let mut effects = if let Some(observer) = observer.filter(|_| !self.events.is_empty()) {
            observer
                .before_commit(
                    self.tx,
                    WorkflowChanges {
                        scope: self.scope,
                        source_id: self.source,
                        events: &self.events,
                        eligible: &self.eligible,
                        agent_mentions: &self.agent_mentions,
                        actor: self.actor.initiator(),
                        authorizer: self.authz,
                        direct_card: self.direct_card,
                        substantive_input: self.substantive_input,
                        card_route_changed: self.card_route_changed,
                    },
                )
                .await?
        } else {
            ObserverEffects::default()
        };
        if let Some(wake) = crate::automation::match_events::record(
            self.tx,
            self.scope,
            self.actor.initiator(),
            &self.events,
        )
        .await?
        {
            effects.wake(wake);
        }
        self.notices.append(&mut effects.notices);
        let mut recipients = BTreeSet::new();
        let resolved = std::mem::take(&mut self.resolved);
        for &gate in &resolved {
            let changed: Vec<Uuid> = sqlx::query_scalar("SELECT recipient_account_id FROM notifications
                WHERE (organization_id, workspace_id, gate_id) = ($1,$2,$3) AND resolved_at IS NULL")
                .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(gate).fetch_all(&mut **self.tx).await?;
            for account in changed {
                if self.permits(account, WorkspaceAction::Read).await? {
                    recipients.insert(account);
                }
            }
        }
        recipients.extend(
            self.notices
                .iter()
                .map(|notice| notice.recipient_account_id),
        );
        let recorded =
            inbox::record_batch_with_resolutions(self.tx, self.scope, self.notices, &resolved)
                .await?;
        if let Some(wake) = recorded.next_wake_at {
            effects.wake(wake);
        }
        let mut replay = events::ReplayEffects::default();
        replay.next_wake_at = effects.next_wake_at;
        let mut boards = Vec::with_capacity(self.events.len());
        let mut batch = Vec::with_capacity(self.events.len());
        for event in self.events {
            let board = if self.cross_board {
                None
            } else if event.resource_kind == "board" {
                Some(event.resource_id)
            } else {
                let field = if event.event_type.starts_with("saved_view") {
                    "anchor"
                } else {
                    "board_id"
                };
                event.payload[field]
                    .as_str()
                    .and_then(|id| Uuid::parse_str(id).ok())
            };
            let expires_at = event.occurred_at + self.replay_ttl;
            boards.push(board);
            batch.push((event, expires_at));
        }
        if !batch.is_empty() {
            let (last, wake) = events::append_batch_with_wake(self.tx, self.scope, &batch).await?;
            for (board, seq) in boards.into_iter().rev().zip((1..=last).rev()) {
                replay.record(board, (seq, wake));
            }
        }
        Ok((recipients, replay))
    }
}
