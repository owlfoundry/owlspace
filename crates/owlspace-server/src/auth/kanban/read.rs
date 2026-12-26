use std::collections::{BTreeMap, HashMap};

use axum::response::Response;
use owlspace_types::discussion::DetailQuery;
use sqlx::{AssertSqlSafe, PgConnection};
use time::OffsetDateTime;

use super::{
    ApiQuery, Context, Result, Surface, Uuid, WorkspaceAction, WorkspaceScope, dto, required_id,
    snapshot,
    views::{CardDetailQuery, CardQuery},
};
use crate::{
    auth::{
        AuthError,
        dispatch::{effective_guard, task_dto},
    },
    discussion::{LIST_BYTES, page_prefix},
    dispatch,
    kanban::{self, KanbanError, links::CardReference},
};

pub(super) async fn resolve_card(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card: CardReference,
) -> Result<Uuid> {
    Ok(kanban::find_card(db, scope, card).await?.id)
}

pub(crate) async fn board_rows(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    board: Option<Uuid>,
    page: Option<(Option<Uuid>, i64)>,
) -> Result<Vec<dto::Board>> {
    let rows = sqlx::query_as("SELECT id,revision,name,project_id,instructions,assigned_agent_attention,
        loop_guard_warning_override,loop_guard_hard_stop_override,auto_archive_completed_days_override FROM boards
        WHERE (organization_id,workspace_id)=($1,$2) AND archived_at IS NULL AND ($3::uuid IS NULL OR id=$3)
        AND ($4::uuid IS NULL OR id > $4)
        ORDER BY CASE WHEN $5::bigint IS NOT NULL THEN id END, created_at,id LIMIT $5")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(board)
        .bind(page.and_then(|(after, _)| after)).bind(page.map(|(_, limit)| limit))
        .fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                id,
                revision,
                name,
                project_id,
                instructions,
                attention,
                loop_guard_warning_override,
                loop_guard_hard_stop_override,
                auto_archive_completed_days_override,
            )| dto::Board {
                id,
                revision,
                effective_loop_guard: None,
                fields: dto::BoardFields {
                    name,
                    project_id,
                    instructions,
                    assigned_agent_attention: match attention {
                        kanban::AssignedAgentAttention::OnlyMention => {
                            dto::AssignedAgentAttention::OnlyMention
                        }
                        kanban::AssignedAgentAttention::All => dto::AssignedAgentAttention::All,
                    },
                    loop_guard_warning_override,
                    loop_guard_hard_stop_override,
                    auto_archive_completed_days_override: Some(
                        auto_archive_completed_days_override,
                    ),
                },
            },
        )
        .collect())
}

pub(super) async fn boards(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let boards = board_rows(&mut tx, ctx.scope, None, None).await?;
    snapshot(tx, cursor, boards).await
}

pub(super) async fn board(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let mut board = board_rows(&mut tx, ctx.scope, Some(required_id(ctx.path.board)?), None)
        .await?
        .pop()
        .ok_or(KanbanError::NotFound)?;
    let policy = dispatch::effective_guard(&mut tx, ctx.scope, Some(board.id), None).await?;
    board.effective_loop_guard = Some(effective_guard(
        policy,
        owlspace_types::dispatch::LoopGuardSource::Board,
    ));
    snapshot(tx, cursor, board).await
}

pub(super) async fn columns(ctx: Context) -> Result<Response> {
    let board = required_id(ctx.path.board)?;
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    kanban::views::require_board(&mut tx, ctx.scope, board).await?;
    let columns = column_rows(&mut tx, ctx.scope, board, None).await?;
    snapshot(tx, cursor, columns).await
}

pub(crate) async fn column_rows(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    board: Uuid,
    page: Option<(Option<(i64, Uuid)>, i64)>,
) -> Result<Vec<dto::Column>> {
    let after = page.and_then(|(after, _)| after);
    let rows = sqlx::query_as("SELECT id,revision,category,name,instructions,position,is_default_for_category FROM columns
        WHERE (organization_id,workspace_id,board_id)=($1,$2,$3) AND archived_at IS NULL
        AND ($4::bigint IS NULL OR (position,id) > ($4,$5)) ORDER BY position,id LIMIT $6")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(board)
        .bind(after.map(|(position, _)| position)).bind(after.map(|(_, id)| id))
        .bind(page.map(|(_, limit)| limit)).fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, revision, category, name, instructions, position, is_default_for_category)| {
                dto::Column {
                    id,
                    board_id: board,
                    revision,
                    category: category_dto(category),
                    name,
                    instructions,
                    position,
                    is_default_for_category,
                }
            },
        )
        .collect())
}

pub(super) async fn cards(ctx: Context, ApiQuery(query): ApiQuery<CardQuery>) -> Result<Response> {
    let query = query.parse()?;
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let rows = kanban::Kanban::new(&ctx.auth)
        .query_cards(&mut tx, ctx.scope, ctx.caller(), ctx.path.board, query)
        .await?;
    let mut cards = cards_with_tasks(&mut tx, ctx.scope, rows).await?;
    if matches!(ctx.surface(), Surface::Browser) {
        populate_card_list_summaries(&mut tx, ctx.scope, &mut cards).await?;
    }
    snapshot(tx, cursor, cards).await
}

async fn populate_card_list_summaries(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    cards: &mut [dto::Card],
) -> Result<()> {
    if cards.is_empty() {
        return Ok(());
    }
    // Independent aggregates avoid multiplying comments by assignees or prerequisites.
    let rows: Vec<(Uuid, Vec<Uuid>, bool, bool, i64)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT ids.id,
            ARRAY(SELECT a.principal_id FROM card_assignees a
              WHERE (a.organization_id,a.workspace_id,a.card_id)=($1,$2,ids.id)
              ORDER BY a.principal_id),
            EXISTS (SELECT 1 FROM blocking_gates g
              WHERE (g.organization_id,g.workspace_id,g.card_id)=($1,$2,ids.id)
              AND g.resolved_at IS NULL),
            EXISTS ({} AND (d.organization_id,d.workspace_id,d.card_id)=($1,$2,ids.id)),
            (SELECT count(*) FROM card_comments c
              WHERE (c.organization_id,c.workspace_id,c.card_id)=($1,$2,ids.id)
              AND c.deleted_at IS NULL)
         FROM unnest($3::uuid[]) AS ids(id)",
        kanban::UNSATISFIED_PREREQUISITES,
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(cards.iter().map(|card| card.id).collect::<Vec<_>>())
    .fetch_all(db)
    .await?;
    let mut by_id: HashMap<_, _> = rows
        .into_iter()
        .map(
            |(id, assignee_principal_ids, has_open_gate, dependency_blocked, comment_count)| {
                (
                    id,
                    dto::CardListSummary {
                        assignee_principal_ids,
                        has_open_gate,
                        dependency_blocked,
                        comment_count,
                    },
                )
            },
        )
        .collect();
    for card in cards {
        card.summary = by_id.remove(&card.id);
    }
    Ok(())
}

pub(crate) async fn cards_with_tasks(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    rows: Vec<kanban::Card>,
) -> Result<Vec<dto::Card>> {
    let ids: Vec<_> = rows.iter().map(|card| card.id).collect();
    let mut tasks: HashMap<_, _> = dispatch::card_tasks(db, scope, &ids)
        .await?
        .into_iter()
        .collect();
    rows.into_iter()
        .map(|row| {
            let mut card = card_dto(row)?;
            card.task_status = tasks.remove(&card.id).map(task_dto);
            Ok(card)
        })
        .collect()
}

pub(super) async fn card(
    ctx: Context,
    ApiQuery(query): ApiQuery<CardDetailQuery>,
) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let card = card_snapshot(
        &ctx.auth,
        &mut tx,
        ctx.scope,
        ctx.caller(),
        ctx.card_ref()?,
        query.include_archived,
    )
    .await?;
    snapshot(tx, cursor, card).await
}

pub(crate) async fn card_snapshot(
    auth: &crate::auth::AuthService,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    scope: WorkspaceScope,
    caller: kanban::Caller<'_>,
    card_ref: CardReference,
    include_archived: bool,
) -> Result<dto::CardSnapshot> {
    let row = kanban::find_card_with_archived(tx, scope, card_ref, include_archived).await?;
    let assignee_principal_ids = sqlx::query_scalar(
        "SELECT principal_id FROM card_assignees WHERE
        (organization_id,workspace_id,card_id)=($1,$2,$3) ORDER BY principal_id",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(row.id)
    .fetch_all(&mut **tx)
    .await?;
    let prerequisite_ids = sqlx::query_scalar(
        "SELECT prerequisite_id FROM card_dependencies WHERE
        (organization_id,workspace_id,card_id)=($1,$2,$3) ORDER BY prerequisite_id",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(row.id)
    .fetch_all(&mut **tx)
    .await?;
    let gate = blocking_gate(tx, scope, row.id).await?;
    let mut linked = BTreeMap::new();
    for link in kanban::comment_link_rows(tx, scope, row.id).await? {
        if link.target_card_id == row.id {
            linked
                .entry(link.comment_id)
                .or_insert_with(|| dto::LinkedComment {
                    comment_id: link.comment_id,
                    card_id: link.from_card_id,
                    sources: Vec::new(),
                })
                .sources
                .push(link_source(&link.source)?);
        }
    }
    let reader = kanban::Kanban::new(auth)
        .discussion_reader(tx, scope, caller)
        .await?;
    let linked_discussions: Vec<_> = crate::channels::links::discussions(tx, scope, row.id, reader)
        .await?
        .into_iter()
        .map(|link| owlspace_types::channels::LinkedDiscussion {
            message: owlspace_types::channels::ChannelMessageRef {
                channel_id: link.channel_id,
                message_id: link.message_id,
            },
            channel_name: link.channel_name,
            snippet: link.snippet,
            created_from_message: link.created_from_message,
        })
        .collect();
    let source_channel_message = linked_discussions
        .iter()
        .find(|link| link.created_from_message)
        .map(|link| owlspace_types::channels::ChannelMessageRef {
            channel_id: link.message.channel_id,
            message_id: link.message.message_id,
        });
    let mut card = card_dto(row)?;
    card.task_status = dispatch::card_tasks(tx, scope, &[card.id])
        .await?
        .pop()
        .map(|(_, task)| task_dto(task));
    let paused = sqlx::query_scalar(
        "SELECT paused FROM guard_counters WHERE (organization_id, workspace_id, card_id) = ($1, $2, $3)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(card.id)
    .fetch_optional(&mut **tx)
    .await?
    .unwrap_or(false);
    Ok(dto::CardSnapshot {
        card,
        loop_guard_paused: Some(paused),
        assignee_principal_ids,
        prerequisite_ids,
        blocking_gate: gate,
        linked_comments: linked.into_values().collect(),
        linked_discussions,
        source_channel_message,
    })
}

async fn blocking_gate(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card: Uuid,
) -> Result<Option<dto::BlockingGate>> {
    let row = sqlx::query_as(
        "SELECT g.id,g.reason,g.system_opened,COALESCE(g.opener_account_id,m.account_id),g.opener_principal_id
        FROM blocking_gates g LEFT JOIN principals p
          ON (p.organization_id,p.workspace_id,p.id)=(g.organization_id,g.workspace_id,g.opener_principal_id) AND p.kind='member'
        LEFT JOIN members m ON (m.organization_id,m.workspace_id,m.id)=(p.organization_id,p.workspace_id,p.member_id)
        WHERE (g.organization_id,g.workspace_id,g.card_id)=($1,$2,$3) AND g.resolved_at IS NULL",
    )
    .bind(scope.organization_id).bind(scope.workspace_id).bind(card).fetch_optional(db).await?;
    Ok(row.map(
        |(id, reason, system_opened, opened_by_account_id, opened_by_principal_id)| {
            dto::BlockingGate {
                id,
                reason,
                system_opened,
                opened_by_account_id,
                opened_by_principal_id,
            }
        },
    ))
}

pub(super) async fn artifacts(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let card = resolve_card(&mut tx, ctx.scope, ctx.card_ref()?).await?;
    let artifacts = kanban::artifact_rows(&mut tx, ctx.scope, card)
        .await?
        .into_iter()
        .map(|row| {
            let target = match (row.path_id, row.version_id, row.url) {
                (Some(path_id), Some(version_id), None) => dto::ArtifactTarget::SpaceFile {
                    path_id,
                    version_id,
                },
                (None, None, Some(url)) => dto::ArtifactTarget::Https { url },
                _ => return Err(KanbanError::from(AuthError::Internal)),
            };
            Ok(dto::Artifact {
                id: row.id,
                title: row.title,
                target,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    snapshot(tx, cursor, artifacts).await
}

fn comment_cursor(at: OffsetDateTime, id: Uuid) -> String {
    format!("{}:{id}", at.unix_timestamp_nanos())
}

fn parse_comment_cursor(cursor: &str) -> Option<(OffsetDateTime, Uuid)> {
    let (at, id) = cursor.split_once(':')?;
    Some((
        OffsetDateTime::from_unix_timestamp_nanos(at.parse().ok()?).ok()?,
        id.parse().ok()?,
    ))
}

pub(super) async fn comments(
    ctx: Context,
    ApiQuery(query): ApiQuery<dto::CommentListQuery>,
) -> Result<Response> {
    let (mut tx, replay) = ctx.read(WorkspaceAction::Read).await?;
    let card = resolve_card(&mut tx, ctx.scope, ctx.card_ref()?).await?;
    let limit = kanban::comment_page_limit(query.limit.unwrap_or(50))?;
    let after = query
        .cursor
        .as_deref()
        .map(|cursor| {
            parse_comment_cursor(cursor).ok_or(KanbanError::Invalid("invalid comment cursor"))
        })
        .transpose()?;
    let mut rows =
        kanban::comment_rows(&mut tx, ctx.scope, card, after, i64::from(limit) + 1).await?;
    let limit = usize::from(limit);
    let keys: Vec<_> = rows.iter().take(limit).map(|row| row.row.id).collect();
    let bytes = kanban::comment_card_bytes(&mut tx, ctx.scope, card, &keys).await?;
    let count = crate::discussion::byte_prefix(
        rows.iter().take(limit).map(|row| {
            row.body.mention_bytes() + bytes.get(&row.row.id).copied().unwrap_or_default()
        }),
        LIST_BYTES,
    );
    let truncated = count == 0 && !rows.is_empty();
    let count = count + usize::from(truncated);
    let has_more = count < rows.len();
    rows.truncate(count);
    let cursors: Vec<_> = rows
        .iter()
        .map(|row| comment_cursor(row.row.created_at, row.row.id))
        .collect();
    let mut linked = if truncated {
        rows[0].row.mentioned_account_ids.clear();
        rows[0].row.mentioned_agent_ids.clear();
        BTreeMap::new()
    } else {
        linked_comments(&mut tx, ctx.scope, card, &keys[..count]).await?
    };
    let mentions = if matches!(ctx.surface(), crate::auth::files::Surface::Browser) {
        let sources = rows
            .iter()
            .filter_map(|entry| {
                (entry.row.deleted_at.is_none() && !entry.row.mentioned_agent_ids.is_empty())
                    .then_some(entry.row.id)
            })
            .collect::<Vec<_>>();
        Some(
            dispatch::mention_outcomes(
                &mut tx,
                ctx.scope,
                dispatch::MentionAnchor::Card(card),
                &sources,
            )
            .await?,
        )
    } else {
        None
    };
    let mut page = dto::CommentPage {
        items: Vec::new(),
        next_cursor: None,
    };
    let base = serde_json::to_vec(&page)
        .map_err(|_| AuthError::Internal)?
        .len();
    let lengths: HashMap<_, _> = keys
        .into_iter()
        .zip(cursors.iter().map(String::len))
        .collect();
    page.items = rows
        .into_iter()
        .map(|row| {
            let id = row.row.id;
            let mut metadata = comment_metadata(row.row, linked.remove(&id).unwrap_or_default())?;
            if let Some(mentions) = &mentions
                && metadata.deleted_at.is_none()
                && !truncated
            {
                metadata.mention_deliveries =
                    dispatch::mention_deliveries(mentions, id, &metadata.mentioned_agent_ids);
            }
            Ok(dto::CommentSummary {
                metadata_truncated: truncated,
                metadata,
                projection: row.body.into(),
            })
        })
        .collect::<Result<_>>()?;
    let page = fit_comment_page(page, &cursors, &lengths, has_more, base)?;
    snapshot(tx, replay, page).await
}

fn fit_comment_page(
    mut page: dto::CommentPage,
    cursors: &[String],
    lengths: &HashMap<Uuid, usize>,
    has_more: bool,
    base: usize,
) -> Result<dto::CommentPage> {
    let envelope = |next: Option<&dto::CommentSummary>| {
        next.map_or(base, |row| base - 4 + 2 + lengths[&row.metadata.id])
    };
    let mut count = page_prefix(&page.items, has_more, LIST_BYTES, envelope)
        .map_err(|_| AuthError::Internal)?;
    if count == 0
        && let Some(row) = page.items.first_mut()
    {
        // Preserve the row and its body projection if its relationships cannot fit even alone.
        row.metadata_truncated = true;
        row.metadata.mentioned_account_ids.clear();
        row.metadata.mentioned_agent_ids.clear();
        row.metadata.linked_cards.clear();
        row.metadata.mention_deliveries.clear();
        count = page_prefix(&page.items, has_more, LIST_BYTES, envelope)
            .map_err(|_| AuthError::Internal)?;
        if count == 0 {
            return Err(AuthError::Internal.into());
        }
    }
    if has_more || count < page.items.len() {
        page.next_cursor = Some(cursors[count - 1].clone());
        page.items.truncate(count);
    }
    Ok(page)
}

pub(super) async fn comment(
    ctx: Context,
    ApiQuery(query): ApiQuery<DetailQuery>,
) -> Result<Response> {
    let (mut tx, replay) = ctx.read(WorkspaceAction::Read).await?;
    let card = resolve_card(&mut tx, ctx.scope, ctx.card_ref()?).await?;
    let id = required_id(ctx.path.comment)?;
    let mut row =
        kanban::comment_detail(&mut tx, ctx.scope, card, id, query.expected_revision).await?;
    let mut linked = linked_comments(&mut tx, ctx.scope, card, &[id]).await?;
    let body = std::mem::take(&mut row.body);
    let mut metadata = comment_metadata(row, linked.remove(&id).unwrap_or_default())?;
    if matches!(ctx.surface(), crate::auth::files::Surface::Browser)
        && !metadata.mentioned_agent_ids.is_empty()
    {
        let outcomes = dispatch::mention_outcomes(
            &mut tx,
            ctx.scope,
            dispatch::MentionAnchor::Card(card),
            &[id],
        )
        .await?;
        metadata.mention_deliveries =
            dispatch::mention_deliveries(&outcomes, id, &metadata.mentioned_agent_ids);
    }
    snapshot(tx, replay, dto::Comment { metadata, body }).await
}

async fn linked_comments(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card: Uuid,
    ids: &[Uuid],
) -> Result<BTreeMap<Uuid, BTreeMap<Uuid, dto::LinkedCard>>> {
    let mut linked = BTreeMap::<_, BTreeMap<_, _>>::new();
    for link in kanban::comment_links(db, scope, card, Some(ids)).await? {
        linked
            .entry(link.comment_id)
            .or_default()
            .entry(link.target_card_id)
            .or_insert_with(|| dto::LinkedCard {
                card_id: link.target_card_id,
                card_number: link.target_card_number,
                title: link.target_card_title,
                column_category: category_dto(link.target_category),
                board_id: link.target_board_id,
                archived: link.target_archived,
                sources: Vec::new(),
            })
            .sources
            .push(link_source(&link.source)?);
    }
    Ok(linked)
}

fn comment_metadata(
    row: kanban::Comment,
    linked: BTreeMap<Uuid, dto::LinkedCard>,
) -> Result<dto::CommentMetadata> {
    Ok(dto::CommentMetadata {
        id: row.id,
        card_id: row.card_id,
        author_account_id: row.author_account_id,
        author_principal_id: row.author_principal_id,
        edited_by_account_id: row.edited_by_account_id,
        edited_by_principal_id: row.edited_by_principal_id,
        revision: row.revision,
        mentioned_account_ids: row.mentioned_account_ids,
        mentioned_agent_ids: row.mentioned_agent_ids,
        mention_deliveries: Vec::new(),
        linked_cards: linked.into_values().collect(),
        created_at: timestamp(row.created_at)?,
        edited_at: row.edited_at.map(timestamp).transpose()?,
        deleted_at: row.deleted_at.map(timestamp).transpose()?,
    })
}

fn link_source(source: &str) -> Result<dto::CardLinkSource> {
    match source {
        "explicit" => Ok(dto::CardLinkSource::Explicit),
        "body_ref" => Ok(dto::CardLinkSource::BodyRef),
        _ => Err(AuthError::Internal.into()),
    }
}

pub(super) async fn activity(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let card = resolve_card(&mut tx, ctx.scope, ctx.card_ref()?).await?;
    let rows = sqlx::query_as(
        "SELECT id,actor_account_id,actor_principal_id,principal_kind,card_revision,
        operation,summary,schedule_run_id,event_id,created_at FROM card_activity
        WHERE (organization_id,workspace_id,card_id)=($1,$2,$3) ORDER BY created_at,id",
    )
    .bind(ctx.scope.organization_id)
    .bind(ctx.scope.workspace_id)
    .bind(card)
    .fetch_all(&mut *tx)
    .await?;
    let rows = rows
        .into_iter()
        .map(
            |(
                id,
                actor_account_id,
                actor_principal_id,
                principal_kind,
                card_revision,
                operation,
                summary,
                schedule_run_id,
                event_id,
                created_at,
            )| {
                Ok(dto::CardActivity {
                    id,
                    actor_account_id,
                    actor_principal_id,
                    principal_kind,
                    card_revision,
                    operation,
                    summary,
                    schedule_run_id,
                    event_id,
                    created_at: timestamp(created_at)?,
                })
            },
        )
        .collect::<Result<Vec<_>>>()?;
    snapshot(tx, cursor, rows).await
}

pub(super) async fn follow(ctx: Context) -> Result<Response> {
    let (mut tx, cursor) = ctx.read(WorkspaceAction::Read).await?;
    let account = match ctx.caller() {
        crate::auth::Caller::Session(session) => session.account_id(),
        crate::auth::Caller::Delegated(bearer, surface) => {
            ctx.auth
                .delegated_identity(&mut tx, bearer, surface, ctx.scope, WorkspaceAction::Read)
                .await?
                .account_id
        }
        _ => return Err(AuthError::Unauthorized.into()),
    };
    let card = resolve_card(&mut tx, ctx.scope, ctx.card_ref()?).await?;
    let following: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM card_subscriptions WHERE
        (organization_id,workspace_id,card_id,account_id)=($1,$2,$3,$4) AND state='following')",
    )
    .bind(ctx.scope.organization_id)
    .bind(ctx.scope.workspace_id)
    .bind(card)
    .bind(account)
    .fetch_one(&mut *tx)
    .await?;
    let state = if following {
        dto::FollowState::Following
    } else {
        dto::FollowState::Unfollowed
    };
    snapshot(tx, cursor, dto::CardFollow { state }).await
}

pub(in crate::auth) fn timestamp(at: OffsetDateTime) -> Result<String> {
    Ok(crate::auth::feed::timestamp(at)?)
}

pub(crate) fn card_dto(card: kanban::Card) -> Result<dto::Card> {
    Ok(dto::Card {
        id: card.id,
        card_number: card.card_number,
        task_status: None,
        summary: None,
        board_id: card.board_id,
        column_id: card.column_id,
        category: category_dto(card.category),
        position: card.position,
        revision: card.revision,
        eligibility_generation: card.eligibility_generation,
        execution_agent_id: card.execution_agent_id,
        priority: card.priority.into(),
        parent_card_id: card.parent_card_id,
        milestone_id: card.milestone_id,
        label_ids: card.label_ids,
        completed_at: card.completed_at.map(timestamp).transpose()?,
        archived_at: card.archived_at.map(timestamp).transpose()?,
        updated_at: timestamp(card.updated_at)?,
        sub_cards_total: card.sub_cards_total,
        sub_cards_done: card.sub_cards_done,
        fields: dto::CardFields {
            title: card.title,
            description: card.description,
            project_id: card.project_id,
        },
    })
}

pub(in crate::auth) const fn category_dto(category: kanban::Category) -> dto::ColumnCategory {
    match category {
        kanban::Category::Backlog => dto::ColumnCategory::Backlog,
        kanban::Category::Ready => dto::ColumnCategory::Ready,
        kanban::Category::Active => dto::ColumnCategory::Active,
        kanban::Category::Review => dto::ColumnCategory::Review,
        kanban::Category::Blocked => dto::ColumnCategory::Blocked,
        kanban::Category::Done => dto::ColumnCategory::Done,
        kanban::Category::Cancelled => dto::ColumnCategory::Cancelled,
    }
}
