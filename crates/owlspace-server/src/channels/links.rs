use std::collections::BTreeMap;

use sqlx::{AssertSqlSafe, PgConnection};
use uuid::Uuid;

use crate::{
    authority::WorkspaceScope,
    discussion::{LINK_FIXED_BYTES, MAX_LINKED_CARDS},
    kanban::{
        Category,
        links::{CardLinkScope, CardReference, scan_card_references},
        resolve_discussion_cards,
    },
};

use super::{ChannelError, Content, Message, Reader, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum LinkSource {
    Explicit,
    BodyRef,
    CreatedFromMessage,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct LinkedCard {
    pub card_id: Uuid,
    pub card_number: i64,
    pub title: String,
    pub column_category: Category,
    pub board_id: Uuid,
    pub archived: bool,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct LinkLocation {
    pub card_id: Uuid,
    pub source: LinkSource,
}

#[derive(Debug, sqlx::FromRow)]
pub struct LinkedDiscussion {
    pub channel_id: Uuid,
    pub message_id: Uuid,
    pub channel_name: Option<String>,
    pub snippet: String,
    pub created_from_message: bool,
}

pub(super) async fn store(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    message: &Message,
    content: &Content,
    link_scope: Option<CardLinkScope<'_>>,
    card_read: bool,
) -> Result<()> {
    let explicit = content.card_ids.is_some() || content.card_numbers.is_some();
    sqlx::query("DELETE FROM channel_message_card_links WHERE (organization_id,workspace_id,channel_id,message_id) = ($1,$2,$3,$4)
        AND (source = 'body_ref' OR ($5 AND source = 'explicit'))")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(message.channel_id).bind(message.id).bind(explicit)
        .execute(&mut *db).await?;
    let ids = content
        .card_ids
        .as_deref()
        .unwrap_or_default()
        .iter()
        .copied()
        .map(CardReference::Id);
    let numbers = content
        .card_numbers
        .as_deref()
        .unwrap_or_default()
        .iter()
        .copied()
        .map(CardReference::Number);
    if !card_read && (ids.len() != 0 || numbers.len() != 0) {
        return Err(ChannelError::NotFound);
    }
    if !card_read {
        return Ok(());
    }
    let no_origin = url::Url::parse("about:blank").expect("valid static URL");
    let link_scope = link_scope.unwrap_or(CardLinkScope {
        origin: &no_origin,
        base_path: "",
        organization: None,
        workspace: "",
    });
    let refs = ids.chain(numbers).collect();
    let explicit_targets = resolve_discussion_cards(db, scope, refs, true)
        .await?
        .ok_or(ChannelError::NotFound)?;
    let body_targets = resolve_discussion_cards(
        db,
        scope,
        scan_card_references(&message.body, link_scope),
        false,
    )
    .await?
    .unwrap_or_default();
    if explicit_targets.len().max(body_targets.len()) > usize::try_from(MAX_LINKED_CARDS).unwrap() {
        return Err(ChannelError::Invalid("too many linked Cards"));
    }
    insert(
        db,
        scope,
        message.channel_id,
        message.id,
        &explicit_targets,
        LinkSource::Explicit,
    )
    .await?;
    insert(
        db,
        scope,
        message.channel_id,
        message.id,
        &body_targets,
        LinkSource::BodyRef,
    )
    .await?;
    if !within_limit(db, scope, message.channel_id, message.id).await? {
        return Err(ChannelError::Invalid("too many linked Cards"));
    }
    Ok(())
}

pub(crate) async fn insert(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    message: Uuid,
    cards: &[Uuid],
    source: LinkSource,
) -> std::result::Result<(), sqlx::Error> {
    if cards.is_empty() {
        return Ok(());
    }
    sqlx::query("INSERT INTO channel_message_card_links (organization_id,workspace_id,channel_id,message_id,card_id,source)
        SELECT $1,$2,$3,$4,target,$6 FROM unnest($5::uuid[]) AS target")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).bind(message).bind(cards).bind(source)
        .execute(db).await?;
    Ok(())
}

/// Both discussion writes and Card creation hold the same Workspace write fence.
pub(crate) async fn within_limit(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    message: Uuid,
) -> std::result::Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COUNT(DISTINCT card_id) <= $5 FROM channel_message_card_links
        WHERE (organization_id,workspace_id,channel_id,message_id)=($1,$2,$3,$4)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(channel)
    .bind(message)
    .bind(MAX_LINKED_CARDS)
    .fetch_one(db)
    .await
}

/// Estimate the linked-card wire floor without returning any title payloads.
pub(crate) async fn card_bytes(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    ids: &[Uuid],
) -> std::result::Result<BTreeMap<Uuid, usize>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let rows: Vec<(Uuid, i64)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT message_id,SUM(bytes) FROM (
            SELECT DISTINCT l.message_id,c.id,octet_length(to_json(c.title)::text)+$5::integer AS bytes
            FROM channel_message_card_links l
            JOIN cards c ON (c.organization_id,c.workspace_id,c.id)=(l.organization_id,l.workspace_id,l.card_id)
            {} WHERE (l.organization_id,l.workspace_id,l.channel_id)=($1,$2,$3) AND l.message_id=ANY($4)
            AND b.archived_at IS NULL AND k.archived_at IS NULL
        ) AS cards GROUP BY message_id",
        crate::kanban::CARD_JOINS
    )))
    .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).bind(ids)
    .bind(i32::try_from(LINK_FIXED_BYTES).unwrap()).fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(|(id, size)| (id, usize::try_from(size).unwrap()))
        .collect())
}

pub(crate) async fn hydrate(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    messages: &mut [Message],
) -> Result<()> {
    #[derive(sqlx::FromRow)]
    struct Row {
        message_id: Uuid,
        #[sqlx(flatten)]
        card: LinkedCard,
        source: LinkSource,
    }
    let mut rows: BTreeMap<Uuid, Vec<Row>> = BTreeMap::new();
    let ids: Vec<_> = messages
        .iter()
        .filter(|m| m.deleted_at.is_none())
        .map(|m| m.id)
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    let visible: Vec<Row> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT l.message_id,c.id AS card_id,c.card_number,c.title,k.category AS column_category,c.board_id,
             c.archived_at IS NOT NULL AS archived,l.source
         FROM channel_message_card_links l
         JOIN cards c ON (c.organization_id,c.workspace_id,c.id) = (l.organization_id,l.workspace_id,l.card_id)
         {} WHERE (l.organization_id,l.workspace_id,l.channel_id) = ($1,$2,$3) AND l.message_id = ANY($4)
              AND b.archived_at IS NULL AND k.archived_at IS NULL ORDER BY l.message_id,c.card_number,l.source",
        crate::kanban::CARD_JOINS
    )))
    .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).bind(ids).fetch_all(db).await?;
    for row in visible {
        rows.entry(row.message_id).or_default().push(row);
    }
    for message in messages {
        for row in rows.remove(&message.id).unwrap_or_default() {
            message.link_locations.push(LinkLocation {
                card_id: row.card.card_id,
                source: row.source,
            });
            if message
                .linked_cards
                .last()
                .is_none_or(|card| card.card_id != row.card.card_id)
            {
                message.linked_cards.push(row.card);
            }
        }
    }
    Ok(())
}

pub(crate) async fn discussions(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    card: Uuid,
    reader: Reader,
) -> std::result::Result<Vec<LinkedDiscussion>, sqlx::Error> {
    let visible = Reader::scoped_sql("ch", "$4", "$5", 6);
    sqlx::query_as(AssertSqlSafe(format!(
        "SELECT ch.id AS channel_id,m.id AS message_id,ch.name AS channel_name,left(m.body, 200) AS snippet,
            bool_or(l.source = 'created_from_message') AS created_from_message
         FROM channel_message_card_links l
         JOIN channels ch ON (ch.organization_id,ch.workspace_id,ch.id) = (l.organization_id,l.workspace_id,l.channel_id)
         JOIN channel_messages m ON (m.organization_id,m.workspace_id,m.channel_id,m.id) = (l.organization_id,l.workspace_id,l.channel_id,l.message_id)
         WHERE (l.organization_id,l.workspace_id,l.card_id) = ($1,$2,$3) AND m.deleted_at IS NULL AND {visible}
           AND (NOT $6::bool OR ch.kind <> 'dm' OR m.thread_epoch=ch.thread_epoch)
         GROUP BY ch.id,m.id,ch.name,m.body,m.created_at ORDER BY m.created_at,m.id"
    )))
    .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(reader.id).bind(reader.kind).bind(reader.managed).bind(reader.discussion.map(|(channel, _)| channel)).bind(reader.discussion.map(|(_, epoch)| epoch)).fetch_all(db).await
}

pub(crate) async fn readable_source(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    message: Uuid,
    reader: Reader,
) -> std::result::Result<bool, sqlx::Error> {
    let visible = Reader::scoped_sql("ch", "$5", "$6", 7);
    sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT EXISTS (SELECT 1 FROM channel_messages m JOIN channels ch
         ON (ch.organization_id,ch.workspace_id,ch.id) = (m.organization_id,m.workspace_id,m.channel_id)
         WHERE (m.organization_id,m.workspace_id,m.channel_id,m.id) = ($1,$2,$3,$4)
             AND m.entry_kind = 'message' AND m.deleted_at IS NULL AND {visible}
             AND (NOT $7::bool OR ch.kind <> 'dm' OR m.thread_epoch=ch.thread_epoch))"
    )))
    .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).bind(message).bind(reader.id).bind(reader.kind).bind(reader.managed).bind(reader.discussion.map(|(channel, _)| channel)).bind(reader.discussion.map(|(_, epoch)| epoch)).fetch_one(db).await
}
