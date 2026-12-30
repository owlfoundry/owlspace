use axum::{Json, Router, http::StatusCode, response::Response, routing::get};
use time::{Date, format_description::well_known::Iso8601};

use super::{
    ApiJson, ApiQuery, AuthService, Context, Kanban, KanbanError, Result, Surface, WorkspaceAction,
    dto, required_id, snapshot,
};
use crate::kanban::projection::timestamp;
use crate::kanban::{self, DefinitionChange, DefinitionMutation, Revision, organization};

pub(super) fn routes(surface: Surface) -> Router<AuthService> {
    let policy = get(auto_archive_policy);
    let policy = match surface {
        Surface::Browser => policy.put(set_auto_archive_policy),
        Surface::Machine => policy,
    };
    Router::new()
        .route("/milestones", get(milestones).post(create_milestone))
        .route(
            "/milestones/{id}",
            get(milestone)
                .patch(update_milestone)
                .delete(archive_milestone),
        )
        .route("/labels", get(labels).post(create_label))
        .route(
            "/labels/{id}",
            get(label).patch(update_label).delete(archive_label),
        )
        .route("/auto-archive-policy", policy)
}

async fn milestones(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let rows = organization::milestones(&mut tx, ctx.scope).await?;
    snapshot(
        tx,
        cursor,
        rows.into_iter()
            .map(milestone_dto)
            .collect::<Result<Vec<_>>>()?,
    )
    .await
}

async fn milestone(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let row = organization::milestone(&mut tx, ctx.scope, required_id(ctx.path.id)?).await?;
    snapshot(tx, cursor, milestone_dto(row)?).await
}

async fn create_milestone(
    ctx: Context,
    ApiJson(body): ApiJson<dto::MilestoneFields>,
) -> Result<(StatusCode, Json<dto::DefinitionMutation<dto::Milestone>>)> {
    let row = change_milestone(&ctx, DefinitionChange::Create(milestone_fields(body)?)).await?;
    Ok((StatusCode::CREATED, row))
}

async fn update_milestone(
    ctx: Context,
    ApiQuery(query): ApiQuery<dto::ExpectedRevision>,
    ApiJson(body): ApiJson<dto::MilestoneFields>,
) -> Result<Json<dto::DefinitionMutation<dto::Milestone>>> {
    change_milestone(
        &ctx,
        DefinitionChange::Update(revision(&ctx, &query)?, milestone_fields(body)?),
    )
    .await
}

async fn archive_milestone(
    ctx: Context,
    ApiQuery(query): ApiQuery<dto::ExpectedRevision>,
) -> Result<Json<dto::DefinitionMutation<dto::Milestone>>> {
    change_milestone(&ctx, DefinitionChange::Archive(revision(&ctx, &query)?)).await
}

async fn change_milestone(
    ctx: &Context,
    change: DefinitionChange<kanban::MilestoneFields>,
) -> Result<Json<dto::DefinitionMutation<dto::Milestone>>> {
    let row = Kanban::new(&ctx.auth)
        .change_milestone(ctx.scope, ctx.caller(), change)
        .await?;
    Ok(Json(mutation_dto(row, milestone_dto)?))
}

async fn labels(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let rows = organization::labels(&mut tx, ctx.scope).await?;
    snapshot(
        tx,
        cursor,
        rows.into_iter()
            .map(label_dto)
            .collect::<Result<Vec<_>>>()?,
    )
    .await
}

async fn label(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let row = organization::label(&mut tx, ctx.scope, required_id(ctx.path.id)?).await?;
    snapshot(tx, cursor, label_dto(row)?).await
}

async fn create_label(
    ctx: Context,
    ApiJson(body): ApiJson<dto::LabelFields>,
) -> Result<(StatusCode, Json<dto::DefinitionMutation<dto::Label>>)> {
    let row = change_label(&ctx, DefinitionChange::Create(label_fields(body))).await?;
    Ok((StatusCode::CREATED, row))
}

async fn update_label(
    ctx: Context,
    ApiQuery(query): ApiQuery<dto::ExpectedRevision>,
    ApiJson(body): ApiJson<dto::LabelFields>,
) -> Result<Json<dto::DefinitionMutation<dto::Label>>> {
    change_label(
        &ctx,
        DefinitionChange::Update(revision(&ctx, &query)?, label_fields(body)),
    )
    .await
}

async fn archive_label(
    ctx: Context,
    ApiQuery(query): ApiQuery<dto::ExpectedRevision>,
) -> Result<Json<dto::DefinitionMutation<dto::Label>>> {
    change_label(&ctx, DefinitionChange::Archive(revision(&ctx, &query)?)).await
}

async fn change_label(
    ctx: &Context,
    change: DefinitionChange<kanban::LabelFields>,
) -> Result<Json<dto::DefinitionMutation<dto::Label>>> {
    let row = Kanban::new(&ctx.auth)
        .change_label(ctx.scope, ctx.caller(), change)
        .await?;
    Ok(Json(mutation_dto(row, label_dto)?))
}

async fn auto_archive_policy(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let days = organization::auto_archive_days(&mut tx, ctx.scope).await?;
    snapshot(tx, cursor, dto::AutoArchivePolicy { days }).await
}

async fn set_auto_archive_policy(
    ctx: Context,
    ApiJson(body): ApiJson<dto::SetAutoArchivePolicy>,
) -> Result<Json<dto::AutoArchivePolicy>> {
    let days = Kanban::new(&ctx.auth)
        .set_auto_archive_policy(ctx.scope, ctx.caller(), body.expected_days, body.days)
        .await?;
    Ok(Json(dto::AutoArchivePolicy { days }))
}

pub(super) fn revision(ctx: &Context, query: &dto::ExpectedRevision) -> Result<Revision> {
    Ok(Revision {
        id: required_id(ctx.path.id)?,
        expected: query.expected_revision,
    })
}

pub(super) fn mutation_dto<T, D>(
    mutation: DefinitionMutation<T>,
    convert: impl FnOnce(T) -> Result<D>,
) -> Result<dto::DefinitionMutation<D>> {
    Ok(match mutation {
        DefinitionMutation::Definition(row) => dto::DefinitionMutation::Definition(convert(row)?),
        DefinitionMutation::Receipt(row) => {
            dto::DefinitionMutation::Receipt(dto::DefinitionReceipt {
                id: row.id,
                revision: row.revision,
            })
        }
    })
}

fn milestone_fields(body: dto::MilestoneFields) -> Result<kanban::MilestoneFields> {
    Ok(kanban::MilestoneFields {
        name: body.name,
        description: body.description,
        status: body.status.into(),
        target_date: body
            .target_date
            .as_deref()
            .map(|date| Date::parse(date, &Iso8601::DEFAULT))
            .transpose()
            .map_err(|_| KanbanError::Invalid("target_date must be an ISO calendar date"))?,
    })
}

fn label_fields(body: dto::LabelFields) -> kanban::LabelFields {
    kanban::LabelFields {
        name: body.name,
        color: body.color,
        description: body.description,
    }
}

fn milestone_dto(row: kanban::Milestone) -> Result<dto::Milestone> {
    Ok(dto::Milestone {
        id: row.id,
        fields: dto::MilestoneFields {
            name: row.name,
            description: row.description,
            status: row.status.into(),
            target_date: row.target_date.map(|date| date.to_string()),
        },
        completed_at: row.completed_at.map(timestamp).transpose()?,
        archived_at: row.archived_at.map(timestamp).transpose()?,
        revision: row.revision,
        created_at: timestamp(row.created_at)?,
        updated_at: timestamp(row.updated_at)?,
    })
}

fn label_dto(row: kanban::Label) -> Result<dto::Label> {
    Ok(dto::Label {
        id: row.id,
        fields: dto::LabelFields {
            name: row.name,
            color: row.color,
            description: row.description,
        },
        archived_at: row.archived_at.map(timestamp).transpose()?,
        revision: row.revision,
        created_at: timestamp(row.created_at)?,
        updated_at: timestamp(row.updated_at)?,
    })
}
