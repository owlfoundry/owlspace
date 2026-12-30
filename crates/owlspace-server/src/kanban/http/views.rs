use axum::{
    Json, Router,
    http::StatusCode,
    response::Response,
    routing::{get, put},
};
use serde::Deserialize;

use super::organization::{mutation_dto, revision};
use super::{
    ApiJson, ApiQuery, AuthService, Context, Kanban, Result, Surface, Uuid, WorkspaceAction, dto,
    required_id, snapshot,
};
use crate::kanban::projection::timestamp;
use crate::kanban::views::{DefaultChange, DefaultOwner, SavedView, ViewChange};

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
