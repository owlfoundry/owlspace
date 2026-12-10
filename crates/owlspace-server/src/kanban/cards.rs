use serde_json::{Value, json};
use sqlx::AssertSqlSafe;
use uuid::Uuid;

use super::{
    Category, KanbanError, Location, Operation, Result, Revision, boards::Column,
    links::CardReference,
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
    Update(CardFields),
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

impl Operation<'_, '_> {
    pub(super) async fn create_card(&mut self, new: NewCard) -> Result<Card> {
        let NewCard {
            location,
            position,
            fields,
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
        let number: i64 = sqlx::query_scalar(
            "UPDATE workspaces SET last_card_number=last_card_number+1
            WHERE (organization_id,id)=($1,$2) RETURNING last_card_number",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .fetch_one(&mut **self.tx)
        .await?;
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO cards (organization_id,workspace_id,id,board_id,column_id,project_id,card_number,title,description,position)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(id).bind(column.board_id).bind(column.id)
            .bind(fields.project_id).bind(number).bind(fields.title.trim()).bind(&fields.description).bind(position)
            .execute(&mut **self.tx).await?;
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
        let mut footprint = self.adjacent_cards(expected.id).await?;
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
            CardAction::Archive => self.archive_card(&mut card).await?,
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

    async fn update_card(&mut self, card: &mut Card, fields: CardFields) -> Result<()> {
        check_title(&fields.title)?;
        self.project(fields.project_id).await?;
        let mut fields_changed = serde_json::Map::new();
        if card.title != fields.title.trim() {
            fields_changed.insert("title".into(), json!({"changed": true}));
            card.title = fields.title.trim().into();
        }
        if card.description != fields.description {
            fields_changed.insert("description".into(), json!({"changed": true}));
            card.description = fields.description;
        }
        if card.project_id != fields.project_id {
            fields_changed.insert(
                "project_id".into(),
                json!({"from": card.project_id, "to": fields.project_id}),
            );
            card.project_id = fields.project_id;
        }
        if !fields_changed.is_empty() {
            self.save_card(card, false).await?;
            self.activity(card, "updated", Value::Object(fields_changed))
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

    async fn archive_card(&mut self, card: &mut Card) -> Result<()> {
        if self.has_live_dependents(card.id).await? {
            return Err(KanbanError::Invalid(
                "Card remains a prerequisite of non-terminal work",
            ));
        }
        card.revision = sqlx::query_scalar("UPDATE cards SET archived_at=clock_timestamp(),updated_at=clock_timestamp(),revision=revision+1
            WHERE (organization_id,workspace_id,id)=($1,$2,$3) RETURNING revision")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card.id).fetch_one(&mut **self.tx).await?;
        self.bump_column(card.board_id, card.column_id).await?;
        let mut summary = json!({"archived": true});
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
        (card.revision, card.eligibility_generation) = sqlx::query_as("UPDATE cards
            SET board_id=$4,column_id=$5,project_id=$6,title=$7,description=$8,position=$9,execution_agent_id=$10,
                execution_authorizer_account_id=$11,execution_authorizer_principal_id=$12,
                revision=revision+1,eligibility_generation=eligibility_generation+$13,updated_at=clock_timestamp()
            WHERE (organization_id,workspace_id,id)=($1,$2,$3) RETURNING revision, eligibility_generation")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(card.id)
            .bind(card.board_id).bind(card.column_id).bind(card.project_id).bind(&card.title).bind(&card.description).bind(card.position)
            .bind(card.execution_agent_id).bind(card.execution_authorizer_account_id).bind(card.execution_authorizer_principal_id)
            .bind(i64::from(rotate)).fetch_one(&mut **self.tx).await?;
        Ok(())
    }

    pub(super) async fn next_position(&mut self, target: Column) -> Result<i64> {
        let max: i64 = sqlx::query_scalar("SELECT COALESCE(max(position),0) FROM cards
            WHERE (organization_id,workspace_id,board_id,column_id)=($1,$2,$3,$4) AND archived_at IS NULL")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(target.board_id).bind(target.id)
            .fetch_one(&mut **self.tx).await?;
        if let Some(next) = max.checked_add(1) {
            return Ok(next);
        }
        // The Workspace lock serializes the relabeling with other moves and appends.
        let relabeled: Vec<RelabeledCard> = sqlx::query_as("WITH ranked AS (
            SELECT id, position AS previous_position, row_number() OVER (ORDER BY position,id) AS position FROM cards
            WHERE (organization_id,workspace_id,board_id,column_id)=($1,$2,$3,$4) AND archived_at IS NULL
        ), changed AS (
            UPDATE cards c SET position=r.position,revision=c.revision+1,updated_at=clock_timestamp()
            FROM ranked r WHERE (c.organization_id,c.workspace_id,c.id)=($1,$2,r.id)
              AND c.position<>r.position
            RETURNING c.*, r.previous_position, $5::text AS category
        ) SELECT * FROM changed ORDER BY position")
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
        card.board_id = target.board_id;
        card.column_id = target.id;
        card.category = target.category;
        card.position = position;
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

fn check_title(title: &str) -> Result<()> {
    if title.trim().is_empty() {
        return Err(KanbanError::Invalid("Card title is empty"));
    }
    Ok(())
}

pub(crate) async fn find_card(
    db: &mut sqlx::PgConnection,
    scope: crate::authority::WorkspaceScope,
    reference: CardReference,
) -> Result<Card> {
    find_card_for_write(db, scope, reference, false).await
}

pub(super) async fn find_card_for_write(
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

pub(crate) async fn board_cards(
    db: &mut sqlx::PgConnection,
    scope: crate::authority::WorkspaceScope,
    board: Uuid,
) -> Result<Vec<Card>> {
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        "{CARD_SELECT} AND {LIVE_CARD} AND c.board_id = $3 ORDER BY k.position,k.id,c.position,c.id"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(board)
    .fetch_all(db)
    .await?)
}

macro_rules! card_joins {
    () => { "JOIN columns k ON (k.organization_id,k.workspace_id,k.board_id,k.id) = (c.organization_id,c.workspace_id,c.board_id,c.column_id)
    JOIN boards b ON (b.organization_id,b.workspace_id,b.id) = (c.organization_id,c.workspace_id,c.board_id)" };
}
pub(crate) const CARD_JOINS: &str = card_joins!();
const CARD_SELECT: &str = concat!("SELECT c.id,c.board_id,c.column_id,c.project_id,k.category,c.card_number,c.title,c.description,
    c.position,c.revision,c.eligibility_generation,c.execution_agent_id,c.execution_authorizer_account_id,c.execution_authorizer_principal_id
    FROM cards c ", card_joins!(), " WHERE (c.organization_id,c.workspace_id)=($1,$2)");
pub(crate) const LIVE_CARD: &str =
    "b.archived_at IS NULL AND c.archived_at IS NULL AND k.archived_at IS NULL";
