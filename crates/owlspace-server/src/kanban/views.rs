use owlspace_types::kanban::{
    AssigneeMode, CreateSavedView, DependencyState, MilestoneMode, SavedViewDefaultSource,
    SavedViewDefinition, SavedViewDisplay, SavedViewFilters, SavedViewVisibility, SubCardsMode,
    UpdateSavedView, ViewSort,
};
use serde_json::json;
use sqlx::{PgConnection, Postgres, QueryBuilder, Transaction, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::authority::{AuthorityError, WorkspaceAction, WorkspaceScope};

use super::{
    Caller, Card, Category, DefinitionMutation, Kanban, KanbanError, Operation, Priority, Result,
    Revision,
    cards::{CARD_PROJECTION, LIVE_CARD},
    workflow::UNSATISFIED_PREREQUISITES,
};

#[derive(sqlx::FromRow)]
pub(crate) struct SavedView {
    pub id: Uuid,
    pub board_id: Option<Uuid>,
    pub name: String,
    pub owner_account_id: Option<Uuid>,
    pub created_by_account_id: Option<Uuid>,
    pub created_by_agent_id: Option<Uuid>,
    pub definition: Json<SavedViewDefinition>,
    pub revision: i64,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

pub(crate) enum ViewChange {
    Create(CreateSavedView),
    Update(Uuid, UpdateSavedView),
    Delete(Revision),
}

pub(crate) enum ViewQuery {
    Default,
    Saved(Uuid),
    Inline(SavedViewDefinition),
}

#[derive(Clone, Copy)]
pub(crate) enum DefaultOwner {
    Personal,
    Workspace,
}

impl Kanban<'_> {
    pub(crate) async fn saved_views(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
    ) -> Result<Vec<SavedView>> {
        let actor = self
            .resolve_actor(tx, scope, caller, WorkspaceAction::Read)
            .await?;
        Ok(sqlx::query_as(
            "SELECT * FROM saved_views
            WHERE (organization_id,workspace_id)=($1,$2)
              AND (owner_account_id IS NULL OR owner_account_id=$3) ORDER BY id",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(actor.human)
        .fetch_all(&mut **tx)
        .await?)
    }

    pub(crate) async fn saved_view(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        id: Uuid,
    ) -> Result<SavedView> {
        let actor = self
            .resolve_actor(tx, scope, caller, WorkspaceAction::Read)
            .await?;
        visible_view(tx, scope, id, actor.human).await
    }

    pub(crate) async fn change_view(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        change: ViewChange,
    ) -> Result<DefinitionMutation<SavedView>> {
        let mut tx = self.auth.begin().await?;
        let replay_ttl = self
            .auth
            .authority()
            .workspace_replay_ttl(&mut tx, scope)
            .await?;
        // A Browser reader can mutate their own personal views. Machine writers
        // can operate on shared views without a read grant.
        let browser = matches!(caller, Caller::Session(_));
        let initial = if browser {
            WorkspaceAction::Read
        } else {
            WorkspaceAction::Write
        };
        let check_org_write = !matches!(&change, ViewChange::Delete(_));
        let actor = self
            .authorize_locked(
                &mut tx,
                scope,
                caller,
                initial,
                None,
                check_org_write.into(),
            )
            .await?;
        let (row, event) = match change {
            ViewChange::Create(body) => {
                let owner = if body.visibility == SavedViewVisibility::Personal {
                    if !browser {
                        return Err(AuthorityError::Denied.into());
                    }
                    actor.human
                } else {
                    self.resolve_actor(&mut tx, scope, caller, WorkspaceAction::Write)
                        .await?;
                    None
                };
                validate_fields(&body.name, &body.definition)?;
                if let Some(board) = body.board_id {
                    require_board(&mut tx, scope, board).await?;
                }
                let row = sqlx::query_as("INSERT INTO saved_views
                    (organization_id,workspace_id,id,board_id,owner_account_id,created_by_account_id,created_by_agent_id,name,definition)
                    VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING *")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(Uuid::new_v4())
                    .bind(body.board_id).bind(owner).bind(actor.human).bind(actor.agent())
                    .bind(body.name.trim()).bind(Json(body.definition)).fetch_one(&mut *tx).await?;
                (row, "saved_view.created")
            }
            ViewChange::Update(id, body) => {
                let row = visible_view(&mut tx, scope, id, actor.human).await?;
                self.authorize_view_change(&mut tx, scope, caller, &row)
                    .await?;
                Revision {
                    id,
                    expected: body.expected_revision,
                }
                .check(row.revision)?;
                validate_fields(&body.name, &body.definition)?;
                let row = sqlx::query_as("UPDATE saved_views SET name=$4,definition=$5,
                    revision=revision+1,updated_at=clock_timestamp() WHERE (organization_id,workspace_id,id)=($1,$2,$3) RETURNING *")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(id)
                    .bind(body.name.trim()).bind(Json(body.definition)).fetch_one(&mut *tx).await?;
                (row, "saved_view.updated")
            }
            ViewChange::Delete(expected) => {
                let mut row = visible_view(&mut tx, scope, expected.id, actor.human).await?;
                self.authorize_view_change(&mut tx, scope, caller, &row)
                    .await?;
                if row.owner_account_id.is_none()
                    && (row.created_by_account_id, row.created_by_agent_id)
                        != (actor.human, actor.agent())
                {
                    if !browser {
                        return Err(AuthorityError::Denied.into());
                    }
                    self.resolve_actor(&mut tx, scope, caller, WorkspaceAction::ManagePolicy)
                        .await?;
                }
                expected.check(row.revision)?;
                row.revision += 1;
                row.updated_at = sqlx::query_scalar("DELETE FROM saved_views WHERE (organization_id,workspace_id,id)=($1,$2,$3) RETURNING clock_timestamp()")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(row.id).fetch_one(&mut *tx).await?;
                (row, "saved_view.deleted")
            }
        };
        let read = browser || self.can_read(&mut tx, scope, caller).await?;
        let (id, revision) = (row.id, row.revision);
        let replay = if row.owner_account_id.is_none() {
            let mut op = self
                .operation(&mut tx, scope, actor)
                .with_replay_ttl(replay_ttl);
            op.view_event("saved_view", event, id, row.board_id, revision);
            op.flush(self.observer).await?.1
        } else {
            crate::events::ReplayEffects::default()
        };
        tx.commit().await?;
        replay.committed(scope);
        Ok(DefinitionMutation::new(read, row, id, revision))
    }

    async fn authorize_view_change(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        row: &SavedView,
    ) -> Result<()> {
        if row.owner_account_id.is_none() {
            self.resolve_actor(tx, scope, caller, WorkspaceAction::Write)
                .await?;
        } else if !matches!(caller, Caller::Session(_)) {
            return Err(AuthorityError::Denied.into());
        }
        Ok(())
    }

    pub(crate) async fn saved_default(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        board: Option<Uuid>,
    ) -> Result<ResolvedDefault> {
        let actor = self
            .resolve_actor(tx, scope, caller, WorkspaceAction::Read)
            .await?;
        if let Some(board) = board {
            require_board(tx, scope, board).await?;
        }
        resolve_default(tx, scope, board, actor.human).await
    }

    pub(crate) async fn change_view_default(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        change: DefaultChange,
    ) -> Result<()> {
        let DefaultChange {
            owner,
            board,
            target,
            expected,
        } = change;
        if !matches!(caller, Caller::Session(_)) {
            return Err(AuthorityError::Denied.into());
        }
        let mut tx = self.auth.begin().await?;
        let replay_ttl = self
            .auth
            .authority()
            .workspace_replay_ttl(&mut tx, scope)
            .await?;
        let action = match owner {
            DefaultOwner::Personal => WorkspaceAction::Read,
            DefaultOwner::Workspace => WorkspaceAction::ManagePolicy,
        };
        let actor = self
            .authorize_locked(
                &mut tx,
                scope,
                caller,
                action,
                None,
                target.is_some().into(),
            )
            .await?;
        let account = match owner {
            DefaultOwner::Personal => actor.human,
            DefaultOwner::Workspace => None,
        };
        if let Some(board) = board {
            require_board(&mut tx, scope, board).await?;
        }
        let current: Option<(Uuid, i64)> = sqlx::query_as("SELECT v.id,v.revision
            FROM saved_view_defaults d JOIN saved_views v
              ON (v.organization_id,v.workspace_id,v.id)=(d.organization_id,d.workspace_id,d.view_id)
            WHERE (d.organization_id,d.workspace_id)=($1,$2)
              AND d.board_id IS NOT DISTINCT FROM $3 AND d.account_id IS NOT DISTINCT FROM $4")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(board).bind(account)
            .fetch_optional(&mut *tx).await?;
        let current_id = current.map(|(id, _)| id);
        if expected.is_some_and(|expected| expected != current_id) {
            return Err(KanbanError::ViewDefaultConflict {
                current: current_id,
            });
        }
        let mut replay = crate::events::ReplayEffects::default();
        if target != current_id {
            let (id, revision, event) = if let Some(id) = target {
                let view = visible_view(&mut tx, scope, id, account).await?;
                if view.board_id != board {
                    return Err(KanbanError::NotFound);
                }
                sqlx::query("INSERT INTO saved_view_defaults (organization_id,workspace_id,id,board_id,account_id,view_id)
                    VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT (organization_id,workspace_id,board_id,account_id)
                    DO UPDATE SET view_id=EXCLUDED.view_id")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(Uuid::new_v4())
                    .bind(board).bind(account).bind(id).execute(&mut *tx).await?;
                (id, view.revision, "saved_view_default.set")
            } else {
                let (id, revision) = current.ok_or(KanbanError::NotFound)?;
                sqlx::query(
                    "DELETE FROM saved_view_defaults WHERE (organization_id,workspace_id)=($1,$2)
                    AND board_id IS NOT DISTINCT FROM $3 AND account_id IS NOT DISTINCT FROM $4",
                )
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(board)
                .bind(account)
                .execute(&mut *tx)
                .await?;
                (id, revision, "saved_view_default.cleared")
            };
            if matches!(owner, DefaultOwner::Workspace) {
                let mut op = self
                    .operation(&mut tx, scope, actor)
                    .with_replay_ttl(replay_ttl);
                op.view_event("saved_view_default", event, id, board, revision);
                replay = op.flush(self.observer).await?.1;
            }
        }
        tx.commit().await?;
        replay.committed(scope);
        Ok(())
    }

    pub(crate) async fn query_cards(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        mut board: Option<Uuid>,
        query: Option<ViewQuery>,
    ) -> Result<Vec<Card>> {
        let actor = self
            .resolve_actor(tx, scope, caller, WorkspaceAction::Read)
            .await?;
        let definition = match query {
            None => None,
            Some(ViewQuery::Default) => Some(
                resolve_default(tx, scope, board, actor.human)
                    .await?
                    .definition,
            ),
            Some(ViewQuery::Inline(definition)) => Some(definition),
            Some(ViewQuery::Saved(id)) => {
                let view = visible_view(tx, scope, id, actor.human).await?;
                if let Some(anchor) = view.board_id {
                    if board.is_some_and(|request| request != anchor) {
                        return Err(KanbanError::NotFound);
                    }
                    board = Some(anchor);
                }
                Some(view.definition.0)
            }
        };
        if let Some(board) = board {
            require_board(tx, scope, board).await?;
        }
        fetch_cards(tx, scope, board, definition.as_ref(), actor.principal).await
    }
}

pub(crate) struct DefaultChange {
    pub owner: DefaultOwner,
    pub board: Option<Uuid>,
    pub target: Option<Uuid>,
    // Omitted bypasses CAS; null expects no stored default.
    #[allow(clippy::option_option)]
    pub expected: Option<Option<Uuid>>,
}

pub(crate) struct ResolvedDefault {
    pub source: SavedViewDefaultSource,
    pub view_id: Option<Uuid>,
    pub definition: SavedViewDefinition,
}

async fn resolve_default(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    board: Option<Uuid>,
    account: Option<Uuid>,
) -> Result<ResolvedDefault> {
    let row: Option<(Uuid, bool, Json<SavedViewDefinition>)> = sqlx::query_as(
        "SELECT v.id, d.account_id IS NOT NULL, v.definition
        FROM saved_view_defaults d JOIN saved_views v
          ON (v.organization_id,v.workspace_id,v.id)=(d.organization_id,d.workspace_id,d.view_id)
        WHERE (d.organization_id,d.workspace_id)=($1,$2)
          AND d.board_id IS NOT DISTINCT FROM $3 AND (d.account_id IS NULL OR d.account_id=$4)
        ORDER BY d.account_id NULLS LAST LIMIT 1",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(board)
    .bind(account)
    .fetch_optional(db)
    .await?;
    Ok(match row {
        Some((id, personal, Json(definition))) => ResolvedDefault {
            source: if personal {
                SavedViewDefaultSource::Personal
            } else {
                SavedViewDefaultSource::Workspace
            },
            view_id: Some(id),
            definition,
        },
        None => ResolvedDefault {
            source: SavedViewDefaultSource::Builtin,
            view_id: None,
            definition: SavedViewDefinition {
                filters: SavedViewFilters {
                    completed_within_days: Some(14),
                    ..SavedViewFilters::default()
                },
                display: SavedViewDisplay {
                    sub_cards_mode: SubCardsMode::CollapseUnderParent,
                    ..SavedViewDisplay::default()
                },
            },
        },
    })
}

async fn visible_view(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    id: Uuid,
    account: Option<Uuid>,
) -> Result<SavedView> {
    sqlx::query_as(
        "SELECT * FROM saved_views WHERE (organization_id,workspace_id,id)=($1,$2,$3)
        AND (owner_account_id IS NULL OR owner_account_id=$4)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(id)
    .bind(account)
    .fetch_optional(db)
    .await?
    .ok_or(KanbanError::NotFound)
}

pub(crate) async fn require_board(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    board: Uuid,
) -> Result<()> {
    sqlx::query_scalar::<_, Uuid>("SELECT id FROM boards WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND archived_at IS NULL")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(board)
        .fetch_optional(db).await?.ok_or(KanbanError::NotFound)?;
    Ok(())
}

fn validate_fields(name: &str, definition: &SavedViewDefinition) -> Result<()> {
    if !(1..=128).contains(&name.trim().chars().count()) {
        return Err(KanbanError::Invalid(
            "Saved View name must contain 1 to 128 characters",
        ));
    }
    validate_filters(&definition.filters)
}

fn validate_filters(filters: &SavedViewFilters) -> Result<()> {
    if (filters.milestone_mode == MilestoneMode::Ids) == filters.milestone_ids.is_empty() {
        return Err(KanbanError::Invalid(
            "milestone_ids requires milestone_mode=ids and a non-empty list",
        ));
    }
    if (filters.assignee_mode == AssigneeMode::Ids) == filters.assignee_ids.is_empty() {
        return Err(KanbanError::Invalid(
            "assignee_ids requires assignee_mode=ids and a non-empty list",
        ));
    }
    if filters.completed_within_days.is_some_and(|days| days <= 0) {
        return Err(KanbanError::Invalid(
            "completed_within_days must be positive",
        ));
    }
    Ok(())
}

impl Operation<'_, '_> {
    fn view_event(
        &mut self,
        kind: &str,
        event: &str,
        id: Uuid,
        anchor: Option<Uuid>,
        revision: i64,
    ) {
        self.event(
            "workspace",
            self.scope.workspace_id,
            None,
            event,
            json!({"kind": kind, "id": id, "anchor": anchor, "revision": revision}),
        );
    }
}

async fn fetch_cards(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    board: Option<Uuid>,
    definition: Option<&SavedViewDefinition>,
    principal: Option<Uuid>,
) -> Result<Vec<Card>> {
    let mut query = QueryBuilder::<Postgres>::new(CARD_PROJECTION);
    query
        .push(" WHERE c.organization_id=")
        .push_bind(scope.organization_id)
        .push(" AND c.workspace_id=")
        .push_bind(scope.workspace_id);
    if let Some(board) = board {
        query.push(" AND c.board_id=").push_bind(board);
    }
    query.push(" AND (").push(LIVE_CARD);
    if definition.is_some_and(|view| view.filters.include_archived) {
        query.push(" OR c.archived_at IS NOT NULL");
    }
    query.push(")");
    let sort = if let Some(definition) = definition {
        validate_filters(&definition.filters)?;
        if definition.filters.assignee_mode == AssigneeMode::Me && principal.is_none() {
            return Ok(Vec::new());
        }
        apply_filters(&mut query, &definition.filters, principal);
        if definition.display.sub_cards_mode == SubCardsMode::HideSubCards {
            query.push(" AND c.parent_card_id IS NULL");
        }
        match definition.display.sort_by {
            ViewSort::Position => "c.position,c.id",
            ViewSort::Priority => {
                "CASE c.priority WHEN 'urgent' THEN 4 WHEN 'high' THEN 3 WHEN 'medium' THEN 2 WHEN 'low' THEN 1 ELSE 0 END DESC,c.id"
            }
            ViewSort::UpdatedAt => "c.updated_at DESC,c.id",
            ViewSort::CardNumber => "c.card_number,c.id",
        }
    } else {
        "c.board_id,k.position,k.id,c.position,c.id"
    };
    query.push(" ORDER BY ").push(sort);
    Ok(query.build_query_as().fetch_all(db).await?)
}

fn apply_filters(
    query: &mut QueryBuilder<Postgres>,
    filters: &SavedViewFilters,
    principal: Option<Uuid>,
) {
    if let Some(categories) = &filters.categories {
        let names: Vec<_> = categories
            .iter()
            .map(|&value| Category::from(value).name())
            .collect();
        query
            .push(" AND k.category=ANY(")
            .push_bind(names)
            .push(")");
    }
    if let Some(priorities) = &filters.priorities {
        let names: Vec<_> = priorities
            .iter()
            .map(|&value| Priority::from(value).name())
            .collect();
        query
            .push(" AND c.priority=ANY(")
            .push_bind(names)
            .push(")");
    }
    if let Some(labels) = &filters.label_ids {
        query.push(" AND EXISTS (SELECT 1 FROM card_labels l WHERE (l.organization_id,l.workspace_id,l.card_id)=(c.organization_id,c.workspace_id,c.id) AND l.label_id=ANY(")
            .push_bind(labels).push("))");
    }
    match filters.milestone_mode {
        MilestoneMode::Any => (),
        MilestoneMode::None => {
            query.push(" AND c.milestone_id IS NULL");
        }
        MilestoneMode::Ids => {
            query
                .push(" AND c.milestone_id=ANY(")
                .push_bind(&filters.milestone_ids)
                .push(")");
        }
        MilestoneMode::Active => {
            query.push(" AND EXISTS (SELECT 1 FROM milestones m
            WHERE (m.organization_id,m.workspace_id,m.id)=(c.organization_id,c.workspace_id,c.milestone_id)
              AND m.archived_at IS NULL AND m.status='active')");
        }
    }
    let assignees = "SELECT 1 FROM card_assignees a WHERE (a.organization_id,a.workspace_id,a.card_id)=(c.organization_id,c.workspace_id,c.id)";
    match filters.assignee_mode {
        AssigneeMode::Any => (),
        AssigneeMode::None => {
            query.push(" AND NOT EXISTS (").push(assignees).push(")");
        }
        AssigneeMode::Ids => {
            query
                .push(" AND EXISTS (")
                .push(assignees)
                .push(" AND a.principal_id=ANY(")
                .push_bind(&filters.assignee_ids)
                .push("))");
        }
        AssigneeMode::Me => {
            query
                .push(" AND EXISTS (")
                .push(assignees)
                .push(" AND a.principal_id=")
                .push_bind(principal)
                .push(")");
        }
    }
    if let Some(open) = filters.has_open_gate {
        query.push(if open {
            " AND EXISTS ("
        } else {
            " AND NOT EXISTS ("
        });
        query.push("SELECT 1 FROM blocking_gates g WHERE (g.organization_id,g.workspace_id,g.card_id)=(c.organization_id,c.workspace_id,c.id) AND g.resolved_at IS NULL)");
    }
    if filters.dependency_state != DependencyState::Any {
        query.push(if filters.dependency_state == DependencyState::Blocked { " AND EXISTS (" } else { " AND NOT EXISTS (" })
            .push(UNSATISFIED_PREREQUISITES)
            .push(" AND (d.organization_id,d.workspace_id,d.card_id)=(c.organization_id,c.workspace_id,c.id))");
    }
    if let Some(days) = filters.completed_within_days {
        query.push(" AND (k.category NOT IN ('done','cancelled') OR (transaction_timestamp() - c.completed_at) <= make_interval(days => ")
            .push_bind(days).push("))");
    }
}
