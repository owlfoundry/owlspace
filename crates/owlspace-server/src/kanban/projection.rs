//! Kanban read projections shared by the HTTP and MCP adapters.

use std::collections::{BTreeMap, HashMap};

use owlspace_types::kanban as dto;
use serde::{Deserialize, Deserializer, de::value::StrDeserializer};
use sqlx::{AssertSqlSafe, PgConnection};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    auth::{AuthError, dispatch::task_dto},
    authority::WorkspaceScope,
    dispatch,
};

use super::{self as kanban, KanbanError, Result, links::CardReference, views::ViewQuery};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CardQuery {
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
    pub(crate) fn parse(self) -> Result<Option<ViewQuery>> {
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

pub(crate) fn parse_card_id(value: &str) -> Result<CardReference> {
    if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
        return match value.parse::<i64>() {
            Ok(number) if number > 0 => Ok(CardReference::Number(number)),
            _ => Err(KanbanError::Invalid("invalid Card number")),
        };
    }
    if value.len() == 36 && [8, 13, 18, 23].iter().all(|&n| value.as_bytes()[n] == b'-') {
        return Uuid::parse_str(value)
            .map(CardReference::Id)
            .map_err(|_| KanbanError::Invalid("invalid Card identifier"));
    }
    Err(KanbanError::Invalid("invalid Card identifier"))
}

pub(crate) async fn board_rows(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    board: Option<Uuid>,
    page: Option<(Option<Uuid>, i64)>,
) -> Result<Vec<dto::Board>> {
    let rows = sqlx::query_as("SELECT id,revision,name,instructions,assigned_agent_attention,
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

pub(super) async fn populate_card_list_summaries(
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

pub(super) fn link_source(source: &str) -> Result<dto::CardLinkSource> {
    match source {
        "explicit" => Ok(dto::CardLinkSource::Explicit),
        "body_ref" => Ok(dto::CardLinkSource::BodyRef),
        _ => Err(AuthError::Internal.into()),
    }
}

pub(crate) fn timestamp(at: OffsetDateTime) -> Result<String> {
    Ok(crate::feed::timestamp(at)?)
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
        },
    })
}

pub(crate) const fn category_dto(category: kanban::Category) -> dto::ColumnCategory {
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
