use axum::{
    Json, Router,
    http::StatusCode,
    response::Response,
    routing::{get, put},
};
use serde::{Deserialize, Deserializer, de::value::StrDeserializer};

use super::{
    ApiJson, ApiQuery, AuthService, Context, Kanban, KanbanError, Result, Surface, Uuid,
    WorkspaceAction, dto, required_id, snapshot,
};
use super::{
    organization::{mutation_dto, revision},
    read::timestamp,
};
use crate::kanban::views::{DefaultChange, DefaultOwner, SavedView, ViewChange, ViewQuery};

pub(super) fn routes(surface: Surface) -> Router<AuthService> {
    let routes = Router::new()
        .route("/saved-views", get(list_views).post(create))
        .route("/saved-views/{id}", get(view).patch(update).delete(delete))
        .route("/saved-view-defaults", get(effective_default));
    match surface {
        Surface::Browser => routes
            .route(
                "/saved-view-defaults/personal",
                put(set_personal_default).delete(clear_personal_default),
            )
            .route(
                "/saved-view-defaults/workspace",
                put(set_workspace_default).delete(clear_workspace_default),
            ),
        Surface::Machine => routes,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CardQuery {
    view_id: Option<String>,
    categories: Option<Csv<dto::ColumnCategory>>,
    priorities: Option<Csv<dto::Priority>>,
    label_ids: Option<Csv<Uuid>>,
    milestone_mode: Option<dto::MilestoneMode>,
    milestone_ids: Option<Csv<Uuid>>,
    assignee_mode: Option<dto::AssigneeMode>,
    assignee_ids: Option<Csv<Uuid>>,
    has_open_gate: Option<bool>,
    dependency_state: Option<dto::DependencyState>,
    include_archived: Option<bool>,
    completed_within_days: Option<i32>,
    layout: Option<dto::ViewLayout>,
    group_by: Option<dto::ViewGroup>,
    sort_by: Option<dto::ViewSort>,
    sub_cards_mode: Option<dto::SubCardsMode>,
}

impl CardQuery {
    pub(super) fn parse(self) -> Result<Option<ViewQuery>> {
        let inline = self.categories.is_some()
            || self.priorities.is_some()
            || self.label_ids.is_some()
            || self.milestone_mode.is_some()
            || self.milestone_ids.is_some()
            || self.assignee_mode.is_some()
            || self.assignee_ids.is_some()
            || self.has_open_gate.is_some()
            || self.dependency_state.is_some()
            || self.include_archived.is_some()
            || self.completed_within_days.is_some()
            || self.layout.is_some()
            || self.group_by.is_some()
            || self.sort_by.is_some()
            || self.sub_cards_mode.is_some();
        if let Some(id) = self.view_id {
            if inline {
                return Err(KanbanError::Invalid(
                    "view_id and inline view parameters are mutually exclusive",
                ));
            }
            if id == "default" {
                return Ok(Some(ViewQuery::Default));
            }
            return Ok(Some(ViewQuery::Saved(Uuid::parse_str(&id).map_err(
                |_| KanbanError::Invalid("view_id must be default or a UUID"),
            )?)));
        }
        Ok(inline.then(|| {
            ViewQuery::Inline(dto::SavedViewDefinition {
                filters: dto::SavedViewFilters {
                    categories: self.categories.map(|csv| csv.0),
                    priorities: self.priorities.map(|csv| csv.0),
                    label_ids: self.label_ids.map(|csv| csv.0),
                    milestone_mode: self.milestone_mode.unwrap_or_default(),
                    milestone_ids: self.milestone_ids.map_or_else(Vec::new, |csv| csv.0),
                    assignee_mode: self.assignee_mode.unwrap_or_default(),
                    assignee_ids: self.assignee_ids.map_or_else(Vec::new, |csv| csv.0),
                    has_open_gate: self.has_open_gate,
                    dependency_state: self.dependency_state.unwrap_or_default(),
                    include_archived: self.include_archived.unwrap_or_default(),
                    completed_within_days: self.completed_within_days,
                },
                display: dto::SavedViewDisplay {
                    layout: self.layout.unwrap_or_default(),
                    group_by: self.group_by.unwrap_or_default(),
                    sort_by: self.sort_by.unwrap_or_default(),
                    sub_cards_mode: self.sub_cards_mode.unwrap_or_default(),
                },
            })
        }))
    }
}

struct Csv<T>(Vec<T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Csv<T> {
    fn deserialize<D: Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(de)?;
        if text.is_empty() {
            return Ok(Self(Vec::new()));
        }
        text.split(',')
            .map(|part| T::deserialize(StrDeserializer::<D::Error>::new(part)))
            .collect::<std::result::Result<_, _>>()
            .map(Self)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CardDetailQuery {
    #[serde(default)]
    pub include_archived: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Anchor {
    board_id: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DefaultClear {
    board_id: Option<Uuid>,
    expected_view_id: Option<Uuid>,
}

async fn list_views(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let rows = Kanban::new(&ctx.auth)
        .saved_views(&mut tx, ctx.scope, ctx.caller())
        .await?;
    snapshot(
        tx,
        cursor,
        rows.into_iter().map(view_dto).collect::<Result<Vec<_>>>()?,
    )
    .await
}

async fn view(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let row = Kanban::new(&ctx.auth)
        .saved_view(&mut tx, ctx.scope, ctx.caller(), required_id(ctx.path.id)?)
        .await?;
    snapshot(tx, cursor, view_dto(row)?).await
}

async fn create(
    ctx: Context,
    ApiJson(body): ApiJson<dto::CreateSavedView>,
) -> Result<(StatusCode, Json<dto::DefinitionMutation<dto::SavedView>>)> {
    let row = change(&ctx, ViewChange::Create(body)).await?;
    Ok((StatusCode::CREATED, row))
}

async fn update(
    ctx: Context,
    ApiJson(body): ApiJson<dto::UpdateSavedView>,
) -> Result<Json<dto::DefinitionMutation<dto::SavedView>>> {
    change(&ctx, ViewChange::Update(required_id(ctx.path.id)?, body)).await
}

async fn delete(
    ctx: Context,
    ApiQuery(query): ApiQuery<dto::ExpectedRevision>,
) -> Result<Json<dto::DefinitionMutation<dto::SavedView>>> {
    change(&ctx, ViewChange::Delete(revision(&ctx, &query)?)).await
}

async fn change(
    ctx: &Context,
    change: ViewChange,
) -> Result<Json<dto::DefinitionMutation<dto::SavedView>>> {
    let row = Kanban::new(&ctx.auth)
        .change_view(ctx.scope, ctx.caller(), change)
        .await?;
    Ok(Json(mutation_dto(row, view_dto)?))
}

async fn effective_default(ctx: Context, ApiQuery(query): ApiQuery<Anchor>) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let resolved = Kanban::new(&ctx.auth)
        .saved_default(&mut tx, ctx.scope, ctx.caller(), query.board_id)
        .await?;
    snapshot(
        tx,
        cursor,
        dto::SavedViewDefault {
            board_id: query.board_id,
            source: resolved.source,
            view_id: resolved.view_id,
            definition: resolved.definition,
        },
    )
    .await
}

async fn set_personal_default(
    ctx: Context,
    ApiQuery(query): ApiQuery<Anchor>,
    ApiJson(body): ApiJson<dto::SetSavedViewDefault>,
) -> Result<StatusCode> {
    set_default(&ctx, DefaultOwner::Personal, query, body).await
}

async fn set_workspace_default(
    ctx: Context,
    ApiQuery(query): ApiQuery<Anchor>,
    ApiJson(body): ApiJson<dto::SetSavedViewDefault>,
) -> Result<StatusCode> {
    set_default(&ctx, DefaultOwner::Workspace, query, body).await
}

async fn clear_personal_default(
    ctx: Context,
    ApiQuery(query): ApiQuery<DefaultClear>,
) -> Result<StatusCode> {
    clear_default(&ctx, DefaultOwner::Personal, query).await
}

async fn clear_workspace_default(
    ctx: Context,
    ApiQuery(query): ApiQuery<DefaultClear>,
) -> Result<StatusCode> {
    clear_default(&ctx, DefaultOwner::Workspace, query).await
}

async fn set_default(
    ctx: &Context,
    owner: DefaultOwner,
    query: Anchor,
    body: dto::SetSavedViewDefault,
) -> Result<StatusCode> {
    change_default(
        ctx,
        DefaultChange {
            owner,
            board: query.board_id,
            target: Some(body.view_id),
            expected: body.expected_view_id,
        },
    )
    .await
}

async fn clear_default(
    ctx: &Context,
    owner: DefaultOwner,
    query: DefaultClear,
) -> Result<StatusCode> {
    change_default(
        ctx,
        DefaultChange {
            owner,
            board: query.board_id,
            target: None,
            expected: query.expected_view_id.map(Some),
        },
    )
    .await
}

async fn change_default(ctx: &Context, change: DefaultChange) -> Result<StatusCode> {
    Kanban::new(&ctx.auth)
        .change_view_default(ctx.scope, ctx.caller(), change)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn view_dto(row: SavedView) -> Result<dto::SavedView> {
    Ok(dto::SavedView {
        id: row.id,
        board_id: row.board_id,
        name: row.name,
        owner_account_id: row.owner_account_id,
        created_by_account_id: row.created_by_account_id,
        created_by_agent_id: row.created_by_agent_id,
        definition: row.definition.0,
        revision: row.revision,
        created_at: timestamp(row.created_at)?,
        updated_at: timestamp(row.updated_at)?,
    })
}
