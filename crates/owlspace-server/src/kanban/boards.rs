use serde_json::json;
use uuid::Uuid;

use crate::authority::{AuthorityError, HumanCaller, WorkspaceAction};

use super::{Category, KanbanError, Location, Operation, Result, Revision};

#[derive(Clone, Copy, Debug, Default, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum AssignedAgentAttention {
    #[default]
    OnlyMention,
    All,
}

#[derive(Debug, Default)]
pub struct BoardFields {
    pub name: String,
    pub project_id: Option<Uuid>,
    pub instructions: String,
    pub attention: AssignedAgentAttention,
    pub loop_guard_warning: Option<i32>,
    pub loop_guard_hard_stop: Option<i32>,
    /// Omitted preserves the override on update; explicit null inherits.
    pub auto_archive_completed_days_override: Option<Option<i32>>,
}

pub struct BoardChange {
    pub board: Revision,
    pub fields: BoardFields,
}

#[derive(Debug)]
pub struct ColumnFields {
    pub name: String,
    pub instructions: String,
    pub position: i64,
    pub make_default: bool,
}

pub enum ColumnChange {
    Add {
        board: Revision,
        category: Category,
        fields: ColumnFields,
    },
    Update {
        location: Location,
        fields: ColumnFields,
    },
    Retire {
        location: Location,
        migration: Option<Retirement>,
    },
}

pub struct Retirement {
    pub destination: Revision,
    pub cards: Vec<Revision>,
}

#[derive(Clone, Copy, sqlx::FromRow)]
pub(super) struct Column {
    pub id: Uuid,
    pub board_id: Uuid,
    pub category: Category,
    revision: i64,
    is_default_for_category: bool,
}

impl Operation<'_, '_> {
    pub(super) async fn create_board(&mut self, fields: BoardFields) -> Result<(Uuid, i64)> {
        let id = Uuid::new_v4();
        self.project(fields.project_id).await?;
        check_board(&fields)?;
        let auto_archive = fields.auto_archive_completed_days_override.flatten();
        if fields.loop_guard_warning.is_some()
            || fields.loop_guard_hard_stop.is_some()
            || auto_archive.is_some()
        {
            self.require_policy_admin().await?;
        }
        sqlx::query(
            "INSERT INTO boards (organization_id,workspace_id,id,project_id,name,instructions,
            assigned_agent_attention,loop_guard_warning_override,loop_guard_hard_stop_override,auto_archive_completed_days_override)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(id)
        .bind(fields.project_id)
        .bind(fields.name.trim())
        .bind(&fields.instructions)
        .bind(fields.attention)
        .bind(fields.loop_guard_warning)
        .bind(fields.loop_guard_hard_stop)
        .bind(auto_archive)
        .execute(&mut **self.tx)
        .await?;
        for (position, (category, name)) in (0_i64..).zip([
            (Category::Backlog, "Backlog"),
            (Category::Ready, "Ready"),
            (Category::Active, "Active"),
            (Category::Review, "Review"),
            (Category::Blocked, "Blocked"),
            (Category::Done, "Done"),
            (Category::Cancelled, "Cancelled"),
        ]) {
            self.insert_column(
                id,
                category,
                &ColumnFields {
                    name: name.into(),
                    instructions: String::new(),
                    position,
                    make_default: true,
                },
            )
            .await?;
        }
        self.event("board", id, 1, "board.created", json!({}));
        Ok((id, 1))
    }

    pub(super) async fn change_board(&mut self, change: BoardChange) -> Result<(Uuid, i64)> {
        let BoardChange { board, fields } = change;
        self.project(fields.project_id).await?;
        self.lock_resources(&[board.id], &[]).await?;
        self.board_revision(board).await?;
        check_board(&fields)?;
        let (warning, hard_stop, previous): (Option<i32>, Option<i32>, Option<i32>) = sqlx::query_as(
            "SELECT loop_guard_warning_override,loop_guard_hard_stop_override,auto_archive_completed_days_override
            FROM boards WHERE (organization_id,workspace_id,id)=($1,$2,$3)",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(board.id)
        .fetch_one(&mut **self.tx)
        .await?;
        let auto_archive = fields
            .auto_archive_completed_days_override
            .unwrap_or(previous);
        if (warning, hard_stop, previous)
            != (
                fields.loop_guard_warning,
                fields.loop_guard_hard_stop,
                auto_archive,
            )
        {
            self.require_policy_admin().await?;
        }
        let revision = sqlx::query_scalar("UPDATE boards SET project_id=$4,name=$5,instructions=$6,
            assigned_agent_attention=$7,loop_guard_warning_override=$8,loop_guard_hard_stop_override=$9,
            auto_archive_completed_days_override=$10,revision=revision+1,updated_at=clock_timestamp() WHERE (organization_id,workspace_id,id)=($1,$2,$3) RETURNING revision")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(board.id).bind(fields.project_id)
            .bind(fields.name.trim()).bind(&fields.instructions).bind(fields.attention)
            .bind(fields.loop_guard_warning).bind(fields.loop_guard_hard_stop).bind(auto_archive).fetch_one(&mut **self.tx).await?;
        self.event("board", board.id, revision, "board.updated", json!({}));
        Ok((board.id, revision))
    }

    pub(super) async fn require_policy_admin(&mut self) -> Result<()> {
        let account_id = self.actor.human.ok_or(AuthorityError::Denied)?;
        self.authz
            .workspace(
                self.tx,
                HumanCaller { account_id },
                self.scope,
                WorkspaceAction::ManagePolicy,
            )
            .await?;
        Ok(())
    }

    pub(super) async fn change_column(&mut self, change: ColumnChange) -> Result<(Uuid, i64)> {
        let board = match &change {
            ColumnChange::Add { board, .. } => *board,
            ColumnChange::Update { location, .. } | ColumnChange::Retire { location, .. } => {
                location.board
            }
        };
        let card_ids = if let ColumnChange::Retire { location, .. } = &change {
            sqlx::query_scalar("SELECT id FROM cards WHERE (organization_id,workspace_id,board_id,column_id)=($1,$2,$3,$4)
                AND archived_at IS NULL ORDER BY position,id")
                .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(board.id).bind(location.column.id)
                .fetch_all(&mut **self.tx).await?
        } else {
            Vec::new()
        };
        self.lock_resources(&[board.id], &card_ids).await?;
        self.board_revision(board).await?;
        let revision = sqlx::query_scalar(
            "UPDATE boards SET revision=revision+1,updated_at=clock_timestamp()
            WHERE (organization_id,workspace_id,id)=($1,$2,$3) RETURNING revision",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(board.id)
        .fetch_one(&mut **self.tx)
        .await?;
        let id = match change {
            ColumnChange::Add {
                category, fields, ..
            } => {
                check_column(&fields)?;
                if fields.make_default {
                    self.clear_default(board.id, category, None).await?;
                }
                let id = self.insert_column(board.id, category, &fields).await?;
                self.event(
                    "board",
                    board.id,
                    revision,
                    "board.column_added",
                    json!({"column_id": id}),
                );
                id
            }
            ColumnChange::Update { location, fields } => {
                let column = self.checked_column(location).await?;
                check_column(&fields)?;
                if fields.make_default {
                    self.clear_default(board.id, column.category, Some(column.id))
                        .await?;
                }
                sqlx::query(
                    "UPDATE columns SET name=$5,instructions=$6,position=$7,
                    is_default_for_category=(is_default_for_category OR $8),revision=revision+1
                    WHERE (organization_id,workspace_id,board_id,id)=($1,$2,$3,$4)",
                )
                .bind(self.scope.organization_id)
                .bind(self.scope.workspace_id)
                .bind(board.id)
                .bind(column.id)
                .bind(fields.name.trim())
                .bind(&fields.instructions)
                .bind(fields.position)
                .bind(fields.make_default)
                .execute(&mut **self.tx)
                .await?;
                self.event(
                    "board",
                    board.id,
                    revision,
                    "board.column_updated",
                    json!({"column_id": column.id}),
                );
                column.id
            }
            ColumnChange::Retire {
                location,
                migration,
            } => {
                let column = self.checked_column(location).await?;
                self.event(
                    "board",
                    board.id,
                    revision,
                    "board.column_retired",
                    json!({"column_id": column.id}),
                );
                self.retire_column(column, migration, &card_ids).await?;
                column.id
            }
        };
        Ok((id, revision))
    }

    async fn retire_column(
        &mut self,
        column: Column,
        migration: Option<Retirement>,
        ids: &[Uuid],
    ) -> Result<()> {
        let target = if let Some(migration) = migration {
            let target = self
                .column(column.board_id, migration.destination.id)
                .await?;
            migration.destination.check(target.revision)?;
            if target.id == column.id || target.category != column.category {
                return Err(KanbanError::Invalid(
                    "retirement destination must be another Column in the same category",
                ));
            }
            let expected: std::collections::BTreeMap<_, _> =
                migration.cards.into_iter().map(|r| (r.id, r)).collect();
            if expected.len() != ids.len() || ids.iter().any(|id| !expected.contains_key(id)) {
                return Err(KanbanError::Invalid(
                    "retirement requires revision fences for all live Cards in the Column",
                ));
            }
            self.move_retired_cards(column, target, ids, &expected)
                .await?;
            Some(target)
        } else {
            if column.is_default_for_category || !ids.is_empty() {
                return Err(KanbanError::Invalid(
                    "retiring a default or occupied Column requires a migration destination",
                ));
            }
            None
        };
        sqlx::query("UPDATE columns SET archived_at=clock_timestamp(),is_default_for_category=false,revision=revision+1
            WHERE (organization_id,workspace_id,board_id,id)=($1,$2,$3,$4)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(column.board_id).bind(column.id)
            .execute(&mut **self.tx).await?;
        crate::automation::column_retired(self.tx, self.scope, column.board_id, column.id).await?;
        if let Some(target) = target.filter(|_| !ids.is_empty() || column.is_default_for_category) {
            sqlx::query("UPDATE columns SET is_default_for_category=(is_default_for_category OR $5),revision=revision+1
                WHERE (organization_id,workspace_id,board_id,id)=($1,$2,$3,$4)")
                .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(target.board_id).bind(target.id)
                .bind(column.is_default_for_category).execute(&mut **self.tx).await?;
        }
        Ok(())
    }

    async fn move_retired_cards(
        &mut self,
        column: Column,
        target: Column,
        ids: &[Uuid],
        expected: &std::collections::BTreeMap<Uuid, Revision>,
    ) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let current: std::collections::BTreeMap<Uuid, i64> = sqlx::query_as::<_, (Uuid, i64)>(
            "SELECT id,revision FROM cards WHERE (organization_id,workspace_id)=($1,$2) AND id=ANY($3)",
        ).bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(ids)
         .fetch_all(&mut **self.tx).await?.into_iter().collect();
        for id in ids {
            expected[id].check(*current.get(id).ok_or(KanbanError::NotFound)?)?;
        }
        let first = self.reserve_positions(target, ids.len()).await?;
        let changed: Vec<super::activity::MovedCard> = sqlx::query_as(
            "WITH moved AS (
                UPDATE cards c SET column_id=$4,position=$5+(source.ordinality-1),
                    revision=c.revision+1,updated_at=statement_timestamp()
                FROM unnest($3::uuid[]) WITH ORDINALITY AS source(id,ordinality)
                WHERE (c.organization_id,c.workspace_id,c.id)=($1,$2,source.id)
                RETURNING c.id,c.revision,c.parent_card_id,c.position
             ) SELECT id,revision,parent_card_id FROM moved ORDER BY position",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(ids)
        .bind(target.id)
        .bind(first)
        .fetch_all(&mut **self.tx)
        .await?;
        self.retired_column_activity(column, target, &changed).await
    }

    async fn insert_column(
        &mut self,
        board: Uuid,
        category: Category,
        fields: &ColumnFields,
    ) -> Result<Uuid> {
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO columns (organization_id,workspace_id,board_id,id,name,instructions,category,position,is_default_for_category)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(board).bind(id)
            .bind(fields.name.trim()).bind(&fields.instructions).bind(category).bind(fields.position).bind(fields.make_default)
            .execute(&mut **self.tx).await?;
        Ok(id)
    }

    async fn clear_default(
        &mut self,
        board: Uuid,
        category: Category,
        except: Option<Uuid>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE columns SET is_default_for_category=false,revision=revision+1
            WHERE (organization_id,workspace_id,board_id,category)=($1,$2,$3,$4)
            AND is_default_for_category AND id IS DISTINCT FROM $5",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(board)
        .bind(category)
        .bind(except)
        .execute(&mut **self.tx)
        .await?;
        Ok(())
    }

    pub(super) async fn checked_column(&mut self, location: Location) -> Result<Column> {
        let column = self.column(location.board.id, location.column.id).await?;
        location.column.check(column.revision)?;
        Ok(column)
    }

    pub(super) async fn column(&mut self, board: Uuid, id: Uuid) -> Result<Column> {
        sqlx::query_as(
            "SELECT id,board_id,category,revision,is_default_for_category FROM columns
            WHERE (organization_id,workspace_id,board_id,id)=($1,$2,$3,$4) AND archived_at IS NULL",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(board)
        .bind(id)
        .fetch_optional(&mut **self.tx)
        .await?
        .ok_or(KanbanError::NotFound)
    }

    pub(super) async fn default_column(
        &mut self,
        board: Uuid,
        category: Category,
    ) -> Result<Column> {
        sqlx::query_as("SELECT id,board_id,category,revision,is_default_for_category FROM columns
            WHERE (organization_id,workspace_id,board_id,category)=($1,$2,$3,$4) AND is_default_for_category")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(board).bind(category)
            .fetch_optional(&mut **self.tx).await?.ok_or(KanbanError::NotFound)
    }

    pub(super) async fn board_revision(&mut self, board: Revision) -> Result<()> {
        let current = sqlx::query_scalar(
            "SELECT revision FROM boards
            WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND archived_at IS NULL",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(board.id)
        .fetch_optional(&mut **self.tx)
        .await?
        .ok_or(KanbanError::NotFound)?;
        board.check(current)
    }

    pub(super) async fn project(&mut self, project: Option<Uuid>) -> Result<()> {
        if let Some(id) = project {
            let found: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM workspace_projects
                WHERE (organization_id,workspace_id,id)=($1,$2,$3))",
            )
            .bind(self.scope.organization_id)
            .bind(self.scope.workspace_id)
            .bind(id)
            .fetch_one(&mut **self.tx)
            .await?;
            if !found {
                return Err(KanbanError::NotFound);
            }
        }
        Ok(())
    }

    // Discover the affected Boards after the Workspace lock makes the topology stable.
    // Lock sorted Boards, Columns, and Cards before checking their revisions or the live claim.
    pub(super) async fn lock_resources(&mut self, boards: &[Uuid], cards: &[Uuid]) -> Result<()> {
        let mut board_ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT DISTINCT board_id FROM cards
            WHERE (organization_id,workspace_id)=($1,$2) AND id=ANY($3)",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(cards)
        .fetch_all(&mut **self.tx)
        .await?;
        board_ids.extend_from_slice(boards);
        sqlx::query("SELECT id FROM boards WHERE (organization_id,workspace_id)=($1,$2) AND id=ANY($3) ORDER BY id FOR UPDATE")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(&board_ids).fetch_all(&mut **self.tx).await?;
        sqlx::query("SELECT id FROM columns WHERE (organization_id,workspace_id)=($1,$2) AND board_id=ANY($3)
            ORDER BY board_id,id FOR UPDATE")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(&board_ids).fetch_all(&mut **self.tx).await?;
        sqlx::query("SELECT id FROM cards WHERE (organization_id,workspace_id)=($1,$2) AND id=ANY($3) ORDER BY id FOR UPDATE")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(cards).fetch_all(&mut **self.tx).await?;
        Ok(())
    }
}

fn check_board(fields: &BoardFields) -> Result<()> {
    check_name(&fields.name, &fields.instructions)?;
    if fields.loop_guard_warning.is_some_and(|v| v < 0)
        || fields.loop_guard_hard_stop.is_some_and(|v| v < 0)
    {
        return Err(KanbanError::Invalid(
            "Loop Guard overrides must be nonnegative",
        ));
    }
    if fields
        .auto_archive_completed_days_override
        .flatten()
        .is_some_and(|days| !(0..=super::cards::MAX_AUTO_ARCHIVE_DAYS).contains(&days))
    {
        return Err(KanbanError::Invalid(
            "Board auto-archive override must be between 0 and 3650",
        ));
    }
    Ok(())
}

fn check_column(fields: &ColumnFields) -> Result<()> {
    check_name(&fields.name, &fields.instructions)
}

fn check_name(name: &str, instructions: &str) -> Result<()> {
    if !(1..=128).contains(&name.trim().chars().count())
        || instructions.chars().count() > owlspace_types::fleet::MAX_INSTRUCTION_CHARS
    {
        return Err(KanbanError::Invalid("invalid name or instructions"));
    }
    Ok(())
}
