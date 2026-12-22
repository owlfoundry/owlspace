use axum::{
    Extension, Json,
    extract::{Query, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
};
use url::Url;

use super::{
    ApiJson, Context, Result, Uuid, WorkspaceAction, dto, idempotency_key, parse_card_id,
    read::card_dto, required_id,
};
use crate::{
    auth::AuthError,
    files::{SpaceFiles, VersionRef},
    kanban::{
        self, ArtifactChange, Caller, CardAction, CardChange, ColumnChange, Command, Committed,
        Kanban, KanbanError, Location, Revision, links::CardReference,
    },
};

pub(super) async fn dispatch_card(
    ctx: Context,
    headers: HeaderMap,
    ApiJson(body): ApiJson<owlspace_types::dispatch::DispatchCard>,
) -> Result<Json<owlspace_types::dispatch::DispatchCardReceipt>> {
    let id = ctx.resolve(ctx.card_ref()?, WorkspaceAction::Read).await?;
    let receipt = Kanban::new(&ctx.auth)
        .dispatch_card(
            ctx.scope,
            ctx.caller(),
            revision(id, body.expected_revision),
            body.target_agent_id,
            idempotency_key(&headers)?,
        )
        .await?;
    Ok(Json(owlspace_types::dispatch::DispatchCardReceipt {
        delivery_id: receipt.delivery_id,
    }))
}

pub(super) async fn resume_guard(
    ctx: Context,
    headers: HeaderMap,
) -> std::result::Result<StatusCode, crate::dispatch::PolicyError> {
    use crate::auth::dispatch::{human_caller, resume_key};
    let caller = human_caller(ctx.http_credential()?)?;
    let id = ctx.resolve(ctx.card_ref()?, WorkspaceAction::Read).await?;
    crate::dispatch::DispatchPolicies::new(&ctx.auth)
        .resume_card_guard(caller, ctx.scope, id, &resume_key(&headers)?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn create_board(
    ctx: Context,
    ApiJson(body): ApiJson<dto::BoardFields>,
) -> Result<(StatusCode, Json<dto::ResourceRevision>)> {
    let committed = ctx.apply(Command::CreateBoard(board_fields(body))).await?;
    Ok((StatusCode::CREATED, revision_dto(&committed)))
}

pub(super) async fn update_board(
    ctx: Context,
    ApiJson(body): ApiJson<dto::UpdateBoard>,
) -> Result<Json<dto::BoardMutation>> {
    let board = revision(required_id(ctx.path.board)?, body.expected_revision);
    let committed = ctx
        .apply(Command::Board(kanban::BoardChange {
            board,
            fields: board_fields(body.fields),
        }))
        .await?;
    let policy = committed.effective_loop_guard.ok_or(AuthError::Internal)?;
    Ok(Json(dto::BoardMutation {
        revision: revision_dto(&committed).0,
        effective_loop_guard: crate::auth::dispatch::effective_guard(
            policy,
            owlspace_types::dispatch::LoopGuardSource::Board,
        ),
    }))
}

pub(super) async fn create_column(
    ctx: Context,
    Json(body): Json<dto::CreateColumn>,
) -> Result<(StatusCode, Json<dto::ColumnMutation>)> {
    let board = revision(required_id(ctx.path.board)?, body.expected_board_revision);
    let committed = ctx
        .apply(Command::Column(ColumnChange::Add {
            board,
            category: category(body.category),
            fields: column_fields(body.fields),
        }))
        .await?;
    Ok((StatusCode::CREATED, column_mutation(&committed)))
}

pub(super) async fn update_column(
    ctx: Context,
    Json(body): Json<dto::UpdateColumn>,
) -> Result<Json<dto::ColumnMutation>> {
    let location = location(
        required_id(ctx.path.board)?,
        required_id(ctx.path.column)?,
        &body.revisions,
    );
    let committed = ctx
        .apply(Command::Column(ColumnChange::Update {
            location,
            fields: column_fields(body.fields),
        }))
        .await?;
    Ok(column_mutation(&committed))
}

pub(super) async fn retire_column(
    ctx: Context,
    Json(body): Json<dto::RetireColumn>,
) -> Result<Json<dto::ColumnMutation>> {
    let location = location(
        required_id(ctx.path.board)?,
        required_id(ctx.path.column)?,
        &body.revisions,
    );
    let migration = body.migration.map(|migration| kanban::Retirement {
        destination: revision(migration.destination.id, migration.destination.revision),
        cards: migration
            .cards
            .into_iter()
            .map(|r| revision(r.id, r.revision))
            .collect(),
    });
    let committed = ctx
        .apply(Command::Column(ColumnChange::Retire {
            location,
            migration,
        }))
        .await?;
    Ok(column_mutation(&committed))
}

pub(super) async fn create_card(
    ctx: Context,
    ApiJson(body): ApiJson<dto::CreateCard>,
) -> Result<(StatusCode, Json<dto::CardMutation>)> {
    let location = location(
        required_id(ctx.path.board)?,
        body.column_id,
        &body.revisions,
    );
    let committed = ctx
        .apply(Command::CreateCard(kanban::NewCard {
            source_channel_id: body.source_channel_id,
            source_message_id: body.source_message_id,
            location,
            position: body.position,
            fields: card_fields(body.fields),
            organization: kanban::CardOrganization {
                priority: body.priority.into(),
                parent_card_id: body.parent_card_id,
                milestone_id: body.milestone_id,
                label_ids: body.label_ids,
            },
        }))
        .await?;
    if let Some(channel) = body.source_channel_id {
        crate::auth::channels::hint(&ctx.feed, &ctx.auth, ctx.scope, channel).await;
    }
    Ok((StatusCode::CREATED, Json(committed_card(committed)?)))
}

pub(super) async fn update_card(
    ctx: Context,
    ApiJson(body): ApiJson<dto::UpdateCard>,
) -> Result<Json<dto::CardMutation>> {
    let (action, revision) = match body {
        dto::UpdateCard::Update { revision, fields } => (
            CardAction::Update(kanban::CardUpdate {
                title: fields.title,
                description: fields.description,
                project_id: fields.project_id,
                priority: fields.priority.map(Into::into),
                parent_card_id: fields.parent_card_id,
                milestone_id: fields.milestone_id,
                label_ids: fields.label_ids,
            }),
            revision,
        ),
        dto::UpdateCard::Archive { expected_revision } => {
            (CardAction::Archive, unfenced(expected_revision))
        }
        dto::UpdateCard::Reopen { expected_revision } => {
            (CardAction::Reopen, unfenced(expected_revision))
        }
    };
    card_command(&ctx, revision, action).await
}

pub(super) async fn move_card(
    ctx: Context,
    Json(body): Json<dto::MoveCard>,
) -> Result<Json<dto::CardMutation>> {
    card_command(
        &ctx,
        body.revision,
        CardAction::Move {
            from: location(
                body.from.board_id,
                body.from.column_id,
                &body.from.revisions,
            ),
            to: location(body.to.board_id, body.to.column_id, &body.to.revisions),
            position: body.position,
        },
    )
    .await
}

pub(super) async fn claim_card(
    ctx: Context,
    Json(body): Json<dto::ClaimCard>,
) -> Result<Json<dto::CardClaim>> {
    let committed = apply_card(
        &ctx,
        unfenced(body.expected_revision),
        CardAction::Claim {
            agent_id: body.agent_id,
        },
    )
    .await?;
    let run_fence = committed.run_fence.ok_or(AuthError::Internal)?;
    Ok(Json(dto::CardClaim {
        card: committed_card(committed)?,
        run_fence,
    }))
}

pub(super) async fn replace_assignees(
    ctx: Context,
    Json(body): Json<dto::ReplaceAssignees>,
) -> Result<Json<dto::CardMutation>> {
    let execution = match body.execution {
        dto::ExecutionSelection::Keep => kanban::Selection::Keep,
        dto::ExecutionSelection::Select { agent_id } => kanban::Selection::Select(agent_id),
        dto::ExecutionSelection::Clear => kanban::Selection::Clear,
    };
    card_command(
        &ctx,
        body.revision,
        CardAction::ReplaceAssignees {
            principal_ids: body.principal_ids,
            execution,
        },
    )
    .await
}

pub(super) async fn add_dependency(
    ctx: Context,
    Json(body): Json<dto::ExpectedRevision>,
) -> Result<Json<dto::CardMutation>> {
    dependency(&ctx, body.expected_revision, true).await
}

pub(super) async fn remove_dependency(
    ctx: Context,
    Query(body): Query<dto::ExpectedRevision>,
) -> Result<Json<dto::CardMutation>> {
    dependency(&ctx, body.expected_revision, false).await
}

async fn dependency(
    ctx: &Context,
    expected_revision: i64,
    add: bool,
) -> Result<Json<dto::CardMutation>> {
    let prerequisite = parse_card_id(
        ctx.path
            .prerequisite
            .as_deref()
            .ok_or(KanbanError::NotFound)?,
    )?;
    let action = if add {
        CardAction::AddPrerequisite(ctx.resolve(prerequisite, WorkspaceAction::Write).await?)
    } else {
        CardAction::RemovePrerequisite(prerequisite)
    };
    card_command(ctx, unfenced(expected_revision), action).await
}

pub(super) async fn open_gate(
    ctx: Context,
    Json(body): Json<dto::OpenBlockingGate>,
) -> Result<(StatusCode, Json<dto::OpenedBlockingGate>)> {
    let committed = apply_card(
        &ctx,
        unfenced(body.expected_revision),
        CardAction::OpenGate {
            reason: body.reason,
        },
    )
    .await?;
    let gate_id = committed.gate_id.ok_or(AuthError::Internal)?;
    Ok((
        StatusCode::CREATED,
        Json(dto::OpenedBlockingGate {
            card: committed_card(committed)?,
            gate_id,
        }),
    ))
}

pub(super) async fn resolve_gate(
    ctx: Context,
    Json(body): Json<dto::ResolveBlockingGate>,
) -> Result<Json<dto::CardMutation>> {
    card_command(
        &ctx,
        unfenced(body.expected_revision),
        CardAction::ResolveGate {
            expected_gate: Some(required_id(ctx.path.gate)?),
            destination: category(body.destination),
            note: body.note,
        },
    )
    .await
}

pub(super) async fn create_artifact(
    ctx: Context,
    files: Option<Extension<SpaceFiles>>,
    Json(body): Json<dto::CreateArtifact>,
) -> Result<(StatusCode, Json<dto::ArtifactMutation>)> {
    let target = match body.target {
        dto::ArtifactTarget::SpaceFile {
            path_id,
            version_id,
        } => kanban::ArtifactTarget::Version(VersionRef {
            path_id,
            version_id,
        }),
        dto::ArtifactTarget::Https { url } => kanban::ArtifactTarget::Https(
            Url::parse(&url).map_err(|_| KanbanError::Invalid("invalid artifact URL"))?,
        ),
    };
    let result = artifact(
        &ctx,
        files.as_deref(),
        body.expected_revision,
        ArtifactChange::Add {
            title: &body.title,
            target,
        },
    )
    .await?;
    Ok((StatusCode::CREATED, result))
}

pub(super) async fn remove_artifact(
    ctx: Context,
    files: Option<Extension<SpaceFiles>>,
    Query(body): Query<dto::ExpectedRevision>,
) -> Result<Json<dto::ArtifactMutation>> {
    artifact(
        &ctx,
        files.as_deref(),
        body.expected_revision,
        ArtifactChange::Remove(required_id(ctx.path.artifact)?),
    )
    .await
}

async fn artifact(
    ctx: &Context,
    files: Option<&SpaceFiles>,
    expected_revision: i64,
    change: ArtifactChange<'_>,
) -> Result<Json<dto::ArtifactMutation>> {
    let committed = Kanban::new(&ctx.auth)
        .write_artifact(
            files,
            ctx.scope,
            ctx.caller(),
            ctx.card_ref()?,
            expected_revision,
            change,
        )
        .await?;
    committed.hint(&ctx.feed.jobs).await;
    Ok(Json(dto::ArtifactMutation {
        artifact_id: committed.id,
        card_revision: committed.revision,
    }))
}

pub(super) async fn follow(
    ctx: Context,
    Json(body): Json<dto::CardFollow>,
) -> Result<Json<dto::CardFollow>> {
    let card = ctx.resolve(ctx.card_ref()?, WorkspaceAction::Read).await?;
    let value = match body.state {
        dto::FollowState::Following => kanban::Follow::Following,
        dto::FollowState::Unfollowed => kanban::Follow::Unfollowed,
    };
    Kanban::new(&ctx.auth)
        .set_follow_as(ctx.scope, ctx.caller(), card, value)
        .await?;
    Ok(Json(body))
}

pub(super) async fn notify(
    ctx: Context,
    headers: HeaderMap,
    body: std::result::Result<Json<dto::NotifyRequest>, JsonRejection>,
) -> std::result::Result<Json<dto::NotifyResponse>, axum::response::Response> {
    use crate::dispatch::{RunAnchor, RunNotifier};
    use axum::response::IntoResponse;
    let Caller::Agent(bearer) = ctx.caller() else {
        return Err(AuthError::Unauthorized.into_response());
    };
    let Json(body) =
        body.map_err(|_| KanbanError::Invalid("invalid notify request").into_response())?;
    let key = idempotency_key(&headers).map_err(IntoResponse::into_response)?;
    let (anchor, fence, summary, title, needs_attention) = match body {
        dto::NotifyRequest::Card(body) => {
            let reference = match body.card_id {
                dto::CardIdentifier::Text(id) => {
                    parse_card_id(&id).map_err(IntoResponse::into_response)?
                }
                dto::CardIdentifier::Number(id) if id > 0 => CardReference::Number(id),
                dto::CardIdentifier::Number(_) => {
                    return Err(KanbanError::Invalid("invalid Card number").into_response());
                }
            };
            let card = ctx
                .resolve(reference, WorkspaceAction::Write)
                .await
                .map_err(IntoResponse::into_response)?;
            let committed = Kanban::new(&ctx.auth)
                .notify(
                    ctx.scope,
                    bearer,
                    card,
                    kanban::Notify {
                        title: body.title.as_deref(),
                        body: &body.summary,
                        idempotency_key: key,
                    },
                    kanban::NotifyLimit::default(),
                )
                .await
                .map_err(IntoResponse::into_response)?;
            ctx.auth
                .inbox_hints(ctx.scope, committed.hint_recipients)
                .await;
            return Ok(Json(dto::NotifyResponse { id: committed.id }));
        }
        dto::NotifyRequest::ScheduleRun(body) => (
            RunAnchor::Schedule(body.schedule_run_id),
            body.fence,
            body.summary,
            body.title,
            body.needs_attention,
        ),
        dto::NotifyRequest::TriggerRun(body) => (
            RunAnchor::Trigger(body.trigger_run_id),
            body.fence,
            body.summary,
            body.title,
            body.needs_attention,
        ),
    };
    let id = ctx
        .feed
        .jobs
        .dispatch()
        .notify_agent_run(
            ctx.scope,
            RunNotifier::Machine(bearer),
            anchor,
            fence,
            kanban::Notify {
                title: title.as_deref(),
                body: &summary,
                idempotency_key: key,
            },
            needs_attention,
        )
        .await
        .map_err(IntoResponse::into_response)?;
    Ok(Json(dto::NotifyResponse { id }))
}

async fn card_command(
    ctx: &Context,
    expected: dto::CardRevision,
    action: CardAction,
) -> Result<Json<dto::CardMutation>> {
    Ok(Json(committed_card(
        apply_card(ctx, expected, action).await?,
    )?))
}

async fn apply_card(
    ctx: &Context,
    expected: dto::CardRevision,
    action: CardAction,
) -> Result<Committed> {
    let id = ctx.resolve(ctx.card_ref()?, WorkspaceAction::Write).await?;
    ctx.apply(Command::Card(CardChange {
        card: revision(id, expected.expected_revision),
        run_fence: expected.run_fence,
        action,
    }))
    .await
}

pub(super) const fn revision(id: Uuid, expected: i64) -> Revision {
    Revision { id, expected }
}

fn column_mutation(committed: &Committed) -> Json<dto::ColumnMutation> {
    Json(dto::ColumnMutation {
        column_id: committed.id,
        board_revision: committed.revision,
    })
}

pub(super) fn revision_dto(committed: &Committed) -> Json<dto::ResourceRevision> {
    Json(dto::ResourceRevision {
        id: committed.id,
        revision: committed.revision,
    })
}

pub(crate) fn committed_card(committed: Committed) -> Result<dto::CardMutation> {
    if let Some(card) = committed.card {
        return Ok(dto::CardMutation::Card(Box::new(card_dto(card)?)));
    }
    Ok(dto::CardMutation::Receipt(dto::CardWriteReceipt {
        id: committed.id,
        card_number: committed.card_number.ok_or(AuthError::Internal)?,
        revision: committed.revision,
    }))
}

const fn unfenced(expected_revision: i64) -> dto::CardRevision {
    dto::CardRevision {
        expected_revision,
        run_fence: None,
    }
}

pub(crate) const fn location(
    board: Uuid,
    column: Uuid,
    revisions: &dto::ColumnRevisions,
) -> Location {
    Location {
        board: revision(board, revisions.expected_board_revision),
        column: revision(column, revisions.expected_column_revision),
    }
}

fn board_fields(body: dto::BoardFields) -> kanban::BoardFields {
    kanban::BoardFields {
        name: body.name,
        project_id: body.project_id,
        instructions: body.instructions,
        attention: match body.assigned_agent_attention {
            dto::AssignedAgentAttention::All => kanban::AssignedAgentAttention::All,
            dto::AssignedAgentAttention::OnlyMention => kanban::AssignedAgentAttention::OnlyMention,
        },
        loop_guard_warning: body.loop_guard_warning_override,
        loop_guard_hard_stop: body.loop_guard_hard_stop_override,
        auto_archive_completed_days_override: body.auto_archive_completed_days_override,
    }
}

fn column_fields(body: dto::ColumnFields) -> kanban::ColumnFields {
    kanban::ColumnFields {
        name: body.name,
        instructions: body.instructions,
        position: body.position,
        make_default: body.make_default,
    }
}

pub(crate) fn card_fields(body: dto::CardFields) -> kanban::CardFields {
    kanban::CardFields {
        title: body.title,
        description: body.description,
        project_id: body.project_id,
    }
}

pub(crate) const fn category(category: dto::ColumnCategory) -> kanban::Category {
    match category {
        dto::ColumnCategory::Backlog => kanban::Category::Backlog,
        dto::ColumnCategory::Ready => kanban::Category::Ready,
        dto::ColumnCategory::Active => kanban::Category::Active,
        dto::ColumnCategory::Review => kanban::Category::Review,
        dto::ColumnCategory::Blocked => kanban::Category::Blocked,
        dto::ColumnCategory::Done => kanban::Category::Done,
        dto::ColumnCategory::Cancelled => kanban::Category::Cancelled,
    }
}
