use std::collections::BTreeSet;

use serde_json::{Value, json};
use sqlx::AssertSqlSafe;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::authority::{Authorizer, WorkspaceScope};

use super::{
    Actor, Category, KanbanError, Location, Operation, Result, Revision, boards::Column,
    links::CardReference, workflow::LIVE_DEPENDENTS,
};

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Card {
    pub id: Uuid,
    pub board_id: Uuid,
    pub column_id: Uuid,
    pub project_id: Option<Uuid>,
    pub category: Category,
    pub card_number: i64,
    pub title: String,
    pub description: String,
    pub position: i64,
    pub revision: i64,
    pub eligibility_generation: i64,
    pub execution_agent_id: Option<Uuid>,
    pub execution_authorizer_account_id: Option<Uuid>,
    pub execution_authorizer_principal_id: Option<Uuid>,
    pub priority: Priority,
    pub parent_card_id: Option<Uuid>,
    pub milestone_id: Option<Uuid>,
    pub label_ids: Vec<Uuid>,
    pub completed_at: Option<OffsetDateTime>,
    pub archived_at: Option<OffsetDateTime>,
    pub updated_at: OffsetDateTime,
    pub sub_cards_total: i64,
    pub sub_cards_done: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum Priority {
    #[default]
    None,
    Low,
    Medium,
    High,
    Urgent,
}

impl Priority {
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Urgent => "urgent",
        }
    }
}

#[derive(Debug, Default)]
pub struct CardOrganization {
    pub priority: Priority,
    pub parent_card_id: Option<Uuid>,
    pub milestone_id: Option<Uuid>,
    pub label_ids: Vec<Uuid>,
}

#[derive(Debug, Default)]
pub struct CardUpdate {
    pub title: Option<String>,
    pub description: Option<String>,
    pub project_id: Option<Option<Uuid>>,
    pub priority: Option<Priority>,
    pub parent_card_id: Option<Option<Uuid>>,
    pub milestone_id: Option<Option<Uuid>>,
    pub label_ids: Option<Vec<Uuid>>,
}

impl From<CardFields> for CardUpdate {
    fn from(fields: CardFields) -> Self {
        Self {
            title: Some(fields.title),
            description: Some(fields.description),
            project_id: Some(fields.project_id),
            ..Self::default()
        }
    }
}

#[derive(Debug)]
pub struct CardFields {
    pub title: String,
    pub description: String,
    pub project_id: Option<Uuid>,
}

pub struct NewCard {
    pub location: Location,
    pub position: i64,
    pub fields: CardFields,
    pub organization: CardOrganization,
    pub source_channel_id: Option<Uuid>,
    pub source_message_id: Option<Uuid>,
}

pub struct CardChange {
    pub card: Revision,
    /// Agent operations acting on a work claim supply its current fence. Ordinary
    /// colleague operations, including opening and resolving gates, use revision alone.
    pub run_fence: Option<Uuid>,
    pub action: CardAction,
}

pub enum CardAction {
    Update(CardUpdate),
    Move {
        from: Location,
        to: Location,
        position: i64,
    },
    Archive,
    Reopen,
    Assign(Assignment),
    ReplaceAssignees {
        principal_ids: Vec<Uuid>,
        execution: Selection,
    },
    /// Agents identify themselves through their credential; humans select the claimant.
    Claim {
        agent_id: Option<Uuid>,
    },
    AddPrerequisite(Uuid),
    RemovePrerequisite(CardReference),
    OpenGate {
        reason: String,
    },
    ResolveGate {
        expected_gate: Option<Uuid>,
        destination: Category,
        note: Option<String>,
    },
}

#[derive(Debug, Default)]
pub enum Selection {
    #[default]
    Keep,
    Select(Uuid),
    Clear,
}

#[derive(Debug, Default)]
pub struct Assignment {
    pub add: Vec<Uuid>,
    pub remove: Vec<Uuid>,
    pub execution: Selection,
}

#[derive(sqlx::FromRow)]
pub(super) struct RelabeledCard {
    #[sqlx(flatten)]
    pub(super) card: Card,
    pub(super) previous_position: i64,
}

enum ArchiveReason {
    Manual,
    Auto {
        completed_at: OffsetDateTime,
        threshold_days: i32,
    },
}

// The counts cover direct, non-archived children across all Boards, independent of filters.
macro_rules! card_relationships {
    () => {
        "ARRAY(SELECT l.label_id FROM card_labels l
            WHERE (l.organization_id,l.workspace_id,l.card_id)=(c.organization_id,c.workspace_id,c.id)
            ORDER BY l.label_id) AS label_ids, counts.sub_cards_total, counts.sub_cards_done"
    };
}
macro_rules! child_counts {
    () => {
        "CROSS JOIN LATERAL (
            SELECT count(*) AS sub_cards_total,
                   count(*) FILTER (WHERE child_column.category IN ('done','cancelled')) AS sub_cards_done
            FROM cards child JOIN columns child_column
              ON (child_column.organization_id,child_column.workspace_id,child_column.board_id,child_column.id)
               = (child.organization_id,child.workspace_id,child.board_id,child.column_id)
            WHERE (child.organization_id,child.workspace_id,child.parent_card_id)=(c.organization_id,c.workspace_id,c.id)
              AND child.archived_at IS NULL
        ) counts"
    };
}

impl Operation<'_, '_> {
    pub(super) async fn create_card(&mut self, new: NewCard) -> Result<Card> {
        let NewCard {
            location,
            position,
            fields,
            organization,
            source_channel_id,
            source_message_id,
        } = new;
        let source = source_channel_id.zip(source_message_id);
        check_title(&fields.title)?;
        self.project(fields.project_id).await?;
        self.lock_resources(&[location.board.id], &[]).await?;
        self.board_revision(location.board).await?;
        let column = self.checked_column(location).await?;
        if column.category != Category::Backlog {
            return Err(KanbanError::Invalid("new Cards start in backlog"));
        }
        let id = Uuid::new_v4();
        self.validate_parent(id, organization.parent_card_id)
            .await?;
        self.validate_milestone(organization.milestone_id).await?;
        let labels = organization.label_ids.into_iter().collect::<BTreeSet<_>>();
        let labels: Vec<_> = labels.into_iter().collect();
        self.validate_labels(&labels).await?;
        let number: i64 = sqlx::query_scalar(
            "UPDATE workspaces SET last_card_number=last_card_number+1
            WHERE (organization_id,id)=($1,$2) RETURNING last_card_number",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .fetch_one(&mut **self.tx)
        .await?;
        sqlx::query("INSERT INTO cards (organization_id,workspace_id,id,board_id,column_id,project_id,card_number,title,description,position,
            priority,parent_card_id,milestone_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(id).bind(column.board_id).bind(column.id)
            .bind(fields.project_id).bind(number).bind(fields.title.trim()).bind(&fields.description).bind(position)
            .bind(organization.priority).bind(organization.parent_card_id).bind(organization.milestone_id)
            .execute(&mut **self.tx).await?;
        self.change_labels(id, &labels, &[]).await?;
        if let Some((channel, message)) = source {
            crate::channels::links::insert(
                self.tx,
                self.scope,
                channel,
                message,
                &[id],
                crate::channels::LinkSource::CreatedFromMessage,
            )
            .await?;
            if !crate::channels::links::within_limit(self.tx, self.scope, channel, message).await? {
                return Err(KanbanError::Invalid("too many linked Cards"));
            }
        }
        self.bump_column(column.board_id, column.id).await?;
        let card = self.card(id).await?;
        if let Some(account) = self.actor.human {
            self.subscribe(id, account).await?;
        }
        self.activity(
            &card,
            "created",
            json!({"card_number": number, "board_id": column.board_id, "column_id": column.id}),
        )
        .await?;
        Ok(card)
    }

    pub(super) async fn change_card(
        &mut self,
        change: CardChange,
    ) -> Result<(Card, Option<Uuid>, Option<Uuid>)> {
        let CardChange {
            card: expected,
            run_fence,
            action,
        } = change;
        let boards = if let CardAction::Move { from, to, .. } = &action {
            vec![from.board.id, to.board.id]
        } else {
            Vec::new()
        };
        let mut footprint = match &action {
            CardAction::Move { to, .. } => self.move_dependents(expected.id, *to).await?,
            _ => self.adjacent_cards(expected.id).await?,
        };
        footprint.push(expected.id);
        if let CardAction::AddPrerequisite(id) = &action {
            footprint.push(*id);
        }
        self.lock_resources(&boards, &footprint).await?;
        let mut card = self.card(expected.id).await?;
        expected.check(card.revision)?;
        if let Some(fence) = run_fence {
            self.check_fence(card.id, fence).await?;
        }
        let mut claim = None;
        let mut gate = None;
        match action {
            CardAction::Update(fields) => self.update_card(&mut card, fields).await?,
            CardAction::Move { from, to, position } => {
                self.move_card(&mut card, from, to, position).await?;
            }
            CardAction::Archive => self.archive_card(&mut card, ArchiveReason::Manual).await?,
            CardAction::Reopen => self.reopen_card(&mut card).await?,
            CardAction::Assign(assignment) => self.assign_card(&mut card, assignment).await?,
            CardAction::ReplaceAssignees {
                principal_ids,
                execution,
            } => {
                let current = self.assignee_ids(card.id).await?;
                let desired: std::collections::BTreeSet<_> = principal_ids.into_iter().collect();
                let assignment = Assignment {
                    add: desired.difference(&current).copied().collect(),
                    remove: current.difference(&desired).copied().collect(),
                    execution,
                };
                self.assign_card(&mut card, assignment).await?;
            }

            CardAction::Claim { agent_id } => {
                claim = Some(self.claim_card(&mut card, agent_id).await?);
            }
            CardAction::AddPrerequisite(id) => self.change_dependency(&mut card, id, true).await?,
            CardAction::RemovePrerequisite(reference) => {
                let id = self.dependency_target(card.id, reference).await?;
                self.change_dependency(&mut card, id, false).await?;
            }
            CardAction::OpenGate { reason } => {
                gate = Some(self.open_gate(&mut card, &reason).await?);
            }
            CardAction::ResolveGate {
                expected_gate,
                destination,
                note,
            } => {
                self.resolve_gate(&mut card, expected_gate, destination, note.as_deref())
                    .await?;
            }
        }
        Ok((card, claim, gate))
    }

    async fn update_card(&mut self, card: &mut Card, fields: CardUpdate) -> Result<()> {
        let mut diff = serde_json::Map::new();
        if let Some(title) = fields.title {
            check_title(&title)?;
            if card.title != title.trim() {
                diff.insert("title".into(), json!({"changed": true}));
                card.title = title.trim().into();
            }
        }
        if let Some(description) = fields
            .description
            .filter(|value| *value != card.description)
        {
            diff.insert("description".into(), json!({"changed": true}));
            card.description = description;
        }
        if let Some(project) = fields.project_id.filter(|value| *value != card.project_id) {
            self.project(project).await?;
            diff.insert(
                "project_id".into(),
                json!({"from": card.project_id, "to": project}),
            );
            card.project_id = project;
            self.card_route_changed = true;
        }
        if let Some(priority) = fields.priority.filter(|value| *value != card.priority) {
            diff.insert(
                "priority".into(),
                json!({"from": card.priority, "to": priority}),
            );
            card.priority = priority;
        }
        if let Some(parent) = fields
            .parent_card_id
            .filter(|value| *value != card.parent_card_id)
        {
            self.validate_parent(card.id, parent).await?;
            diff.insert(
                "parent_card_id".into(),
                json!({"from": card.parent_card_id, "to": parent}),
            );
            card.parent_card_id = parent;
        }
        if let Some(milestone) = fields
            .milestone_id
            .filter(|value| *value != card.milestone_id)
        {
            self.validate_milestone(milestone).await?;
            diff.insert(
                "milestone_id".into(),
                json!({"from": card.milestone_id, "to": milestone}),
            );
            card.milestone_id = milestone;
        }
        if let Some(labels) = fields.label_ids {
            let wanted: BTreeSet<_> = labels.into_iter().collect();
            let current: BTreeSet<_> = card.label_ids.iter().copied().collect();
            if wanted != current {
                let added: Vec<_> = wanted.difference(&current).copied().collect();
                let removed: Vec<_> = current.difference(&wanted).copied().collect();
                self.validate_labels(&added).await?;
                self.change_labels(card.id, &added, &removed).await?;
                diff.insert(
                    "label_ids".into(),
                    json!({"added": added, "removed": removed}),
                );
                card.label_ids = wanted.into_iter().collect();
            }
        }
        if !diff.is_empty() {
            self.save_card(card, false).await?;
            self.activity(card, "updated", Value::Object(diff)).await?;
        }
        Ok(())
    }

    // The Workspace lock serializes hierarchy changes. Only the first link has to be
    // live: an archived ancestor still participates in cycle detection.
    async fn validate_parent(&mut self, card: Uuid, parent: Option<Uuid>) -> Result<()> {
        let Some(parent) = parent else { return Ok(()) };
        if card == parent {
            return Err(KanbanError::Invalid("a Card cannot be its own parent"));
        }
        let (found, cycle): (bool, bool) = sqlx::query_as(AssertSqlSafe(format!(
            "WITH RECURSIVE ancestors AS (
                SELECT c.id, c.parent_card_id FROM cards c {CARD_JOINS}
                WHERE (c.organization_id,c.workspace_id,c.id)=($1,$2,$3) AND {LIVE_CARD}
                UNION
                SELECT c.id,c.parent_card_id FROM ancestors a JOIN cards c
                ON (c.organization_id,c.workspace_id,c.id)=($1,$2,a.parent_card_id)
             ) SELECT EXISTS (SELECT 1 FROM ancestors), EXISTS (SELECT 1 FROM ancestors WHERE id=$4)"
        )))
        .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(parent).bind(card)
        .fetch_one(&mut **self.tx).await?;
        if !found {
            return Err(KanbanError::NotFound);
        }
        if cycle {
            return Err(KanbanError::Invalid("Card parent would create a cycle"));
        }
        Ok(())
    }

    async fn validate_milestone(&mut self, milestone: Option<Uuid>) -> Result<()> {
        if let Some(id) = milestone {
            sqlx::query_scalar::<_, Uuid>(
                "SELECT id FROM milestones
                WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND archived_at IS NULL",
            )
            .bind(self.scope.organization_id)
            .bind(self.scope.workspace_id)
            .bind(id)
            .fetch_optional(&mut **self.tx)
            .await?
            .ok_or(KanbanError::NotFound)?;
        }
        Ok(())
    }

    async fn validate_labels(&mut self, added: &[Uuid]) -> Result<()> {
        if !added.is_empty() {
            let available: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM labels
                WHERE (organization_id,workspace_id)=($1,$2) AND id=ANY($3) AND archived_at IS NULL")
                .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(added)
                .fetch_all(&mut **self.tx).await?;
            if available.len() != added.len() {
                return Err(KanbanError::NotFound);
            }
        }
        Ok(())
    }

    async fn change_labels(&mut self, card: Uuid, added: &[Uuid], removed: &[Uuid]) -> Result<()> {
        if !removed.is_empty() {
            sqlx::query("DELETE FROM card_labels WHERE (organization_id,workspace_id,card_id)=($1,$2,$3) AND label_id=ANY($4)")
                .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card).bind(removed)
                .execute(&mut **self.tx).await?;
        }
        if !added.is_empty() {
            sqlx::query(
                "INSERT INTO card_labels (organization_id,workspace_id,card_id,label_id)
                SELECT $1,$2,$3,id FROM unnest($4::uuid[]) AS ids(id)",
            )
            .bind(self.scope.organization_id)
            .bind(self.scope.workspace_id)
            .bind(card)
            .bind(added)
            .execute(&mut **self.tx)
            .await?;
        }
        Ok(())
    }

    async fn move_card(
        &mut self,
        card: &mut Card,
        from: Location,
        to: Location,
        position: i64,
    ) -> Result<()> {
        if (card.board_id, card.column_id) != (from.board.id, from.column.id) {
            return Err(KanbanError::Invalid(
                "Card is no longer in the source Column",
            ));
        }
        self.board_revision(from.board).await?;
        self.checked_column(from).await?;
        self.board_revision(to.board).await?;
        let target = self.checked_column(to).await?;
        self.move_workflow(card, target, position).await
    }

    async fn reopen_card(&mut self, card: &mut Card) -> Result<()> {
        if !card.category.terminal() {
            return Err(KanbanError::Invalid("only terminal Cards can reopen"));
        }
        let target = self
            .default_column(card.board_id, Category::Backlog)
            .await?;
        let position = self.next_position(target).await?;
        self.move_workflow(card, target, position).await
    }

    async fn archive_card(&mut self, card: &mut Card, reason: ArchiveReason) -> Result<()> {
        if self.has_live_dependents(card.id).await? {
            return Err(KanbanError::Invalid(
                "Card remains a prerequisite of non-terminal work",
            ));
        }
        (card.revision, card.archived_at, card.updated_at) = sqlx::query_as("UPDATE cards SET archived_at=clock_timestamp(),updated_at=clock_timestamp(),revision=revision+1
            WHERE (organization_id,workspace_id,id)=($1,$2,$3) RETURNING revision, archived_at, updated_at")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card.id).fetch_one(&mut **self.tx).await?;
        crate::automation::card_archived(self.tx, self.scope, card.id, card.updated_at).await?;
        self.bump_column(card.board_id, card.column_id).await?;
        let mut summary = match reason {
            ArchiveReason::Manual => json!({"archived": true}),
            ArchiveReason::Auto {
                completed_at,
                threshold_days,
            } => {
                json!({"archived": true, "reason": "auto_archive", "completed_at": completed_at.format(&time::format_description::well_known::Rfc3339)
                    .map_err(|_| KanbanError::Invalid("invalid completion timestamp"))?, "threshold_days": threshold_days})
            }
        };
        if card.category == Category::Active {
            summary["closed_claim_id"] = json!(self.close_claim(card.id, "card_archived").await?);
        }
        if card.category == Category::Blocked {
            summary["gate_id"] = json!(self.close_gate(card.id, None, None).await?);
        }
        self.activity(card, "archived", summary).await?;
        Ok(())
    }

    pub(super) async fn card(&mut self, id: Uuid) -> Result<Card> {
        find_card(self.tx, self.scope, super::links::CardReference::Id(id)).await
    }

    pub(super) async fn save_card(&mut self, card: &mut Card, rotate: bool) -> Result<()> {
        (card.revision, card.eligibility_generation, card.updated_at) = sqlx::query_as("UPDATE cards
            SET board_id=$4,column_id=$5,project_id=$6,title=$7,description=$8,position=$9,execution_agent_id=$10,
                execution_authorizer_account_id=$11,execution_authorizer_principal_id=$12,
                revision=revision+1,eligibility_generation=eligibility_generation+$13,updated_at=clock_timestamp(),
                priority=$14,parent_card_id=$15,milestone_id=$16,completed_at=$17
            WHERE (organization_id,workspace_id,id)=($1,$2,$3) RETURNING revision, eligibility_generation, updated_at")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card.id)
            .bind(card.board_id).bind(card.column_id).bind(card.project_id).bind(&card.title).bind(&card.description).bind(card.position)
            .bind(card.execution_agent_id).bind(card.execution_authorizer_account_id).bind(card.execution_authorizer_principal_id)
            .bind(i64::from(rotate)).bind(card.priority).bind(card.parent_card_id).bind(card.milestone_id)
            .bind(card.completed_at).fetch_one(&mut **self.tx).await?;
        Ok(())
    }

    pub(super) async fn next_position(&mut self, target: Column) -> Result<i64> {
        self.reserve_positions(target, 1).await
    }

    pub(super) async fn reserve_positions(&mut self, target: Column, count: usize) -> Result<i64> {
        let count =
            i64::try_from(count).map_err(|_| KanbanError::Invalid("too many Cards to position"))?;
        let max: i64 = sqlx::query_scalar("SELECT COALESCE(max(position),0) FROM cards
            WHERE (organization_id,workspace_id,board_id,column_id)=($1,$2,$3,$4) AND archived_at IS NULL")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(target.board_id).bind(target.id)
            .fetch_one(&mut **self.tx).await?;
        if max.checked_add(count).is_some() {
            return Ok(max + 1);
        }
        // The Workspace lock serializes the relabeling with other moves and appends.
        let relabeled: Vec<RelabeledCard> = sqlx::query_as(concat!("WITH ranked AS (
            SELECT id, position AS previous_position, row_number() OVER (ORDER BY position,id) AS position FROM cards
            WHERE (organization_id,workspace_id,board_id,column_id)=($1,$2,$3,$4) AND archived_at IS NULL
        ), changed AS (
            UPDATE cards c SET position=r.position,revision=c.revision+1,updated_at=clock_timestamp()
            FROM ranked r WHERE (c.organization_id,c.workspace_id,c.id)=($1,$2,r.id)
              AND c.position<>r.position
            RETURNING c.*, r.previous_position, $5::text AS category
        ) SELECT c.*, ", card_relationships!(), " FROM changed c ", child_counts!(), " ORDER BY position"))
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(target.board_id).bind(target.id)
            .bind(target.category).fetch_all(&mut **self.tx).await?;
        // The saturated last Card is always relabeled. Publish its and the other repairs after the primary event.
        let next = relabeled.last().map_or(1, |row| row.card.position + 1);
        self.relabeled_cards.extend(relabeled);
        Ok(next)
    }

    pub(super) async fn bump_column(&mut self, board: Uuid, column: Uuid) -> Result<()> {
        sqlx::query("UPDATE columns SET revision=revision+1 WHERE (organization_id,workspace_id,board_id,id)=($1,$2,$3,$4)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(board).bind(column).execute(&mut **self.tx).await?;
        Ok(())
    }

    pub(super) async fn move_to(
        &mut self,
        card: &mut Card,
        target: Column,
        position: i64,
        rotate: bool,
    ) -> Result<Value> {
        let from = (card.board_id, card.column_id, card.category, card.position);
        self.card_route_changed |= from.0 != target.board_id;
        card.board_id = target.board_id;
        card.column_id = target.id;
        card.category = target.category;
        card.position = position;
        if !from.2.terminal() && target.category.terminal() && card.completed_at.is_none() {
            card.completed_at = Some(
                sqlx::query_scalar("SELECT clock_timestamp()")
                    .fetch_one(&mut **self.tx)
                    .await?,
            );
        } else if from.2.terminal() && target.category == Category::Backlog {
            card.completed_at = None;
        }
        self.save_card(card, rotate).await?;
        self.bump_column(from.0, from.1).await?;
        if (from.0, from.1) != (target.board_id, target.id) {
            self.bump_column(target.board_id, target.id).await?;
        }
        Ok(
            json!({"from": {"board_id": from.0, "column_id": from.1, "category": from.2.name(), "position": from.3},
            "to": {"board_id": target.board_id, "column_id": target.id, "category": target.category.name(), "position": position}}),
        )
    }
}

pub(super) const MAX_AUTO_ARCHIVE_DAYS: i32 = 3650;

pub(crate) fn auto_archive_predicate(cutoff: &str) -> String {
    format!(
        "w.status='active' AND {LIVE_CARD} AND k.category IN ('done','cancelled')
        AND c.completed_at IS NOT NULL AND {ARCHIVE_THRESHOLD}>0
        AND c.completed_at <= {cutoff}::timestamptz
        AND EXTRACT(EPOCH FROM {cutoff}::timestamptz) - EXTRACT(EPOCH FROM c.completed_at) >= {ARCHIVE_THRESHOLD} * 86400
        AND NOT {LIVE_DEPENDENTS}"
    )
}

pub(crate) const ARCHIVE_THRESHOLD: &str =
    "COALESCE(b.auto_archive_completed_days_override,w.auto_archive_completed_days)";
pub(crate) const ARCHIVE_WORKSPACE_JOIN: &str =
    "JOIN workspaces w ON (w.organization_id,w.id)=(c.organization_id,c.workspace_id)";

// Called only after maintenance has admitted the Organization and locked the Workspace.
pub(crate) async fn auto_archive_card(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    scope: WorkspaceScope,
    id: Uuid,
    authorizer: Authorizer,
    replay_ttl: time::Duration,
    cutoff: time::OffsetDateTime,
) -> Result<Option<crate::events::ReplayEffects>> {
    let mut op = Operation::new(tx, scope, Actor::SYSTEM, authorizer).with_replay_ttl(replay_ttl);
    op.lock_resources(&[], &[id]).await?;
    let eligible = auto_archive_predicate("$4");
    let Some((completed_at, threshold_days)) = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT c.completed_at,{ARCHIVE_THRESHOLD} FROM cards c {CARD_JOINS} {ARCHIVE_WORKSPACE_JOIN}
         WHERE (c.organization_id,c.workspace_id,c.id)=($1,$2,$3) AND {eligible}"
    )))
        .bind(scope.organization_id).bind(scope.workspace_id).bind(id).bind(cutoff).fetch_optional(&mut **op.tx).await?
    else { return Ok(None) };
    let mut card = op.card(id).await?;
    op.archive_card(
        &mut card,
        ArchiveReason::Auto {
            completed_at,
            threshold_days,
        },
    )
    .await?;
    Ok(Some(op.flush(Some(&crate::dispatch::PRODUCTION)).await?.1))
}

fn check_title(title: &str) -> Result<()> {
    let title = title.trim();
    if title.is_empty() {
        return Err(KanbanError::Invalid("Card title is empty"));
    }
    if title.chars().count() > 512 {
        return Err(KanbanError::Invalid("Card title exceeds 512 characters"));
    }
    Ok(())
}

pub(crate) async fn find_card(
    db: &mut sqlx::PgConnection,
    scope: crate::authority::WorkspaceScope,
    reference: CardReference,
) -> Result<Card> {
    find_card_with_archived(db, scope, reference, false).await
}

pub(crate) async fn find_card_with_archived(
    db: &mut sqlx::PgConnection,
    scope: crate::authority::WorkspaceScope,
    reference: CardReference,
    allow_archived: bool,
) -> Result<Card> {
    let (id, number) = reference.lookup();
    sqlx::query_as(AssertSqlSafe(format!(
        "{CARD_SELECT} AND (c.id = $3 OR c.card_number = $4)
        AND ({LIVE_CARD} OR ($5 AND c.archived_at IS NOT NULL))"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(id)
    .bind(number)
    .bind(allow_archived)
    .fetch_optional(db)
    .await?
    .ok_or(KanbanError::NotFound)
}

pub(crate) async fn card_page(
    db: &mut sqlx::PgConnection,
    scope: crate::authority::WorkspaceScope,
    board: Option<Uuid>,
    after: i64,
    limit: i64,
) -> Result<Vec<Card>> {
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        "{CARD_SELECT} AND ($3::uuid IS NULL OR c.board_id = $3)
         AND c.card_number > $4 AND {LIVE_CARD} ORDER BY c.card_number LIMIT $5"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(board)
    .bind(after)
    .bind(limit)
    .fetch_all(db)
    .await?)
}

/// Resolve a discussion's reference batch after the caller has passed `CardRead`.
/// An explicit set is all-or-nothing; in Markdown, unresolved references remain plain text.
pub(crate) async fn resolve_discussion_cards(
    db: &mut sqlx::PgConnection,
    scope: crate::authority::WorkspaceScope,
    refs: std::collections::BTreeSet<CardReference>,
    require_all: bool,
) -> std::result::Result<Option<Vec<Uuid>>, sqlx::Error> {
    if refs.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let mut ids = Vec::new();
    let mut numbers = Vec::new();
    for reference in refs {
        match reference {
            CardReference::Id(id) => ids.push(id),
            CardReference::Number(number) => numbers.push(number),
        }
    }
    let targets: Vec<(Uuid, i64)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT c.id,c.card_number FROM cards c {CARD_JOINS}
         WHERE (c.organization_id,c.workspace_id) = ($1,$2) AND (c.id = ANY($3) OR c.card_number = ANY($4)) AND {LIVE_CARD}"
    ))).bind(scope.organization_id).bind(scope.workspace_id).bind(&ids).bind(&numbers).fetch_all(db).await?;
    if require_all
        && (ids.iter().any(|id| !targets.iter().any(|row| row.0 == *id))
            || numbers
                .iter()
                .any(|num| !targets.iter().any(|row| row.1 == *num)))
    {
        return Ok(None);
    }
    Ok(Some(targets.into_iter().map(|row| row.0).collect()))
}

macro_rules! card_joins {
    () => { "JOIN columns k ON (k.organization_id,k.workspace_id,k.board_id,k.id) = (c.organization_id,c.workspace_id,c.board_id,c.column_id)
    JOIN boards b ON (b.organization_id,b.workspace_id,b.id) = (c.organization_id,c.workspace_id,c.board_id)" };
}
pub(crate) const CARD_JOINS: &str = card_joins!();
macro_rules! card_projection {
    () => { concat!("SELECT c.id,c.board_id,c.column_id,c.project_id,k.category,c.card_number,c.title,c.description,
        c.position,c.revision,c.eligibility_generation,c.execution_agent_id,c.execution_authorizer_account_id,c.execution_authorizer_principal_id,
        c.priority,c.parent_card_id,c.milestone_id,c.completed_at,c.archived_at,c.updated_at, ", card_relationships!(),
        " FROM cards c ", card_joins!(), " ", child_counts!()) };
}
pub(super) const CARD_PROJECTION: &str = card_projection!();
const CARD_SELECT: &str = concat!(
    card_projection!(),
    " WHERE (c.organization_id,c.workspace_id)=($1,$2)"
);
pub(crate) const LIVE_CARD: &str =
    "b.archived_at IS NULL AND c.archived_at IS NULL AND k.archived_at IS NULL";
