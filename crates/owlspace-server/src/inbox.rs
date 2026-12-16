//! Durable native Inbox primitives.
//!
//! HTTP adapters own browser proof and workspace authorization. This module owns the
//! transactional notification invariants shared by HTTP, scheduled producers, and tests.

use std::collections::{HashMap, HashSet, hash_map::Entry};

use owlspace_types::{
    InboxGroup, InboxNotice, NotificationPreferences, NotificationPreferencesPatch,
};
use sqlx::{AssertSqlSafe, PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    channels::Reader,
    notifications::push::{self, Anchor},
};

use crate::authority::{
    AuthorityError, WorkspaceScope, lock_workspace, visible_workspace_resource,
};

pub use owlspace_types::NotificationCategory;

pub(crate) fn category_name(category: NotificationCategory) -> &'static str {
    match category {
        NotificationCategory::NeedsAction => "needs_action",
        NotificationCategory::Mention => "mention",
        NotificationCategory::System => "system",
        NotificationCategory::Update => "update",
    }
}

pub(crate) const fn urgency(category: NotificationCategory) -> u8 {
    match category {
        NotificationCategory::NeedsAction => 4,
        NotificationCategory::Mention => 3,
        NotificationCategory::System => 2,
        NotificationCategory::Update => 1,
    }
}

#[derive(Debug, Clone)]
pub struct NotificationInput {
    pub id: Uuid,
    pub scope: WorkspaceScope,
    pub recipient_account_id: Uuid,
    pub category: NotificationCategory,
    pub reason: String,
    pub anchor_kind: String,
    pub anchor_id: Uuid,
    pub source_kind: String,
    pub source_id: Uuid,
    pub gate_id: Option<Uuid>,
    pub message_id: Option<Uuid>,
    pub comment_id: Option<Uuid>,
    pub title: Option<String>,
    pub body: Option<String>,
    pub created_at: Option<OffsetDateTime>,
}

/// Record a notice within the source transaction. Use [`record_batch`] when multiple
/// reasons compete for the same recipient. A retry preserves the existing notice.
///
/// # Errors
/// Returns an error for a missing Workspace or failed database write.
pub async fn record(
    tx: &mut Transaction<'_, Postgres>,
    input: NotificationInput,
) -> Result<Uuid, AuthorityError> {
    let ids = record_batch(tx, input.scope, [input]).await?;
    Ok(ids.ids[0])
}

#[derive(Eq, Hash, PartialEq)]
enum NoticeSource {
    Automatic(String, Uuid),
    Gate(Uuid),
}

/// Record the notices for a Workspace mutation. Choose the strongest applicable reason
/// per source and recipient before writing, keeping the first candidate on ties. Returns
/// one notice ID per unique key in the order the key first appeared.
///
/// # Errors
/// Rejects inputs in other Workspaces and reports a failed database write.
pub async fn record_batch(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    inputs: impl IntoIterator<Item = NotificationInput>,
) -> Result<RecordedBatch, AuthorityError> {
    record_batch_with_resolutions(tx, scope, inputs, &[]).await
}

/// Notice IDs and the deadline to publish after the caller commits.
pub struct RecordedBatch {
    /// One ID per unique source and recipient, in first-occurrence order.
    pub ids: Vec<Uuid>,
    /// Immediate deadline when the batch enqueues or escalates Web Push work.
    pub next_wake_at: Option<OffsetDateTime>,
}

/// Snapshot before applying gate resolutions that are part of the same source mutation.
pub(crate) async fn record_batch_with_resolutions(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    inputs: impl IntoIterator<Item = NotificationInput>,
    resolved_gates: &[Uuid],
) -> Result<RecordedBatch, AuthorityError> {
    let mut winners: Vec<NotificationInput> = Vec::new();
    let mut indices = HashMap::new();
    for input in inputs {
        if input.scope != scope {
            return Err(AuthorityError::Invalid(
                "notification outside source Workspace",
            ));
        }
        let source = input.gate_id.map_or_else(
            || NoticeSource::Automatic(input.source_kind.clone(), input.source_id),
            NoticeSource::Gate,
        );
        match indices.entry((source, input.recipient_account_id)) {
            Entry::Vacant(entry) => {
                entry.insert(winners.len());
                winners.push(input);
            }
            Entry::Occupied(entry) => {
                let winner = &mut winners[*entry.get()];
                if urgency(input.category) > urgency(winner.category) {
                    *winner = input;
                }
            }
        }
    }
    if !winners.is_empty() || !resolved_gates.is_empty() {
        lock_workspace(tx, scope).await?;
    }
    let anchors: Vec<_> = winners
        .iter()
        .map(|input| Anchor {
            account: input.recipient_account_id,
            kind: &input.anchor_kind,
            id: input.anchor_id,
        })
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut before = HashMap::new();
    for row in push::unread_batch(tx, scope, &anchors).await? {
        let urgency = row
            .category
            .as_deref()
            .map(push::parse_category)
            .transpose()?
            .map_or(0, urgency);
        before.insert((row.account, row.kind, row.id), urgency);
    }
    resolve_gates_locked(tx, scope, resolved_gates).await?;
    let mut ids = vec![Uuid::nil(); winners.len()];
    for gate in [false, true] {
        let rows: Vec<_> = winners
            .iter()
            .filter(|winner| winner.gate_id.is_some() == gate)
            .collect();
        for (id, account, kind, source_id, gate_id) in insert_batch(tx, scope, &rows, gate).await? {
            let source = gate_id.map_or_else(
                || NoticeSource::Automatic(kind, source_id),
                NoticeSource::Gate,
            );
            ids[indices[&(source, account)]] = id;
        }
    }
    // A separate statement is required: an ordinary SELECT in the UPSERT's statement
    // would still read the pre-mutation snapshot instead of the newly recorded notices.
    let mut intents = Vec::new();
    let after = if before.is_empty() {
        Vec::new()
    } else {
        push::unread_batch(tx, scope, &anchors).await?
    };
    for row in &after {
        if let Some(previous) = before.get(&(row.account, row.kind.clone(), row.id))
            && let Some(category) = row
                .category
                .as_deref()
                .map(push::parse_category)
                .transpose()?
            && urgency(category) > *previous
            && row.push_allowed
        {
            intents.push((
                Anchor {
                    account: row.account,
                    kind: &row.kind,
                    id: row.id,
                },
                category,
            ));
        }
    }
    let next_wake_at = push::enqueue_batch(tx, scope, &intents).await?;
    Ok(RecordedBatch { ids, next_wake_at })
}

type SourceNotice = (Uuid, Uuid, String, Uuid, Option<Uuid>);

async fn insert_batch(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    rows: &[&NotificationInput],
    gate: bool,
) -> Result<Vec<SourceNotice>, sqlx::Error> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let key = if gate {
        "gate_id"
    } else {
        "source_kind,source_id"
    };
    let predicate = if gate {
        "gate_id IS NOT NULL"
    } else {
        "gate_id IS NULL"
    };
    sqlx::query_as(AssertSqlSafe(format!(
        "INSERT INTO notifications
            (organization_id,workspace_id,id,recipient_account_id,category,reason,anchor_kind,anchor_id,
             source_kind,source_id,gate_id,message_id,comment_id,title,body,created_at)
         SELECT $1,$2,i.id,i.account,i.category,i.reason,i.anchor_kind,i.anchor_id,
             i.source_kind,i.source_id,i.gate_id,i.message_id,i.comment_id,i.title,i.body,COALESCE(i.created_at,statement_timestamp())
         FROM unnest($3::uuid[],$4::uuid[],$5::text[],$6::text[],$7::text[],$8::uuid[],
                    $9::text[],$10::uuid[],$11::uuid[],$12::uuid[],$13::uuid[],$14::text[],$15::text[],$16::timestamptz[])
             i(id,account,category,reason,anchor_kind,anchor_id,source_kind,source_id,gate_id,message_id,comment_id,title,body,created_at)
         ON CONFLICT (organization_id,workspace_id,{key},recipient_account_id) WHERE {predicate}
         DO UPDATE SET id=notifications.id RETURNING id,recipient_account_id,source_kind,source_id,gate_id"
    )))
    .bind(scope.organization_id).bind(scope.workspace_id)
    .bind(rows.iter().map(|r| r.id).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.recipient_account_id).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| category_name(r.category)).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.reason.as_str()).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.anchor_kind.as_str()).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.anchor_id).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.source_kind.as_str()).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.source_id).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.gate_id).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.message_id).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.comment_id).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.title.as_deref()).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.body.as_deref()).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.created_at).collect::<Vec<_>>())
    .fetch_all(db).await
}

/// Publish an account-scoped invalidation after its notification transaction commits.
/// Delivery is best effort; a later refetch reads the same durable Inbox.
pub async fn hint(jobs: &crate::jobs::JobRunner, scope: WorkspaceScope, recipient: Uuid) {
    if let Err(error) = jobs.push_inbox_hint(scope, recipient).await {
        tracing::warn!(%error, "could not publish Inbox invalidation");
    }
}

/// Resolve one blocking gate without changing read/archive state or sibling notices.
///
/// # Errors
/// Returns an error for a missing Workspace or failed database write.
pub async fn resolve_gate(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    gate_id: Uuid,
) -> Result<u64, AuthorityError> {
    lock_workspace(tx, scope).await?;
    Ok(resolve_gates_locked(tx, scope, &[gate_id]).await?)
}

async fn resolve_gates_locked(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    gates: &[Uuid],
) -> sqlx::Result<u64> {
    if gates.is_empty() {
        return Ok(0);
    }
    Ok(sqlx::query(
        "UPDATE notifications SET resolved_at=statement_timestamp()
         WHERE (organization_id,workspace_id)=($1,$2) AND gate_id=ANY($3) AND resolved_at IS NULL",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(gates)
    .execute(db)
    .await?
    .rows_affected())
}

/// Mark only the concrete observed IDs belonging to the authenticated account and Workspace.
pub(crate) async fn mark_read(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    account_id: Uuid,
    notification_ids: &[Uuid],
) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query(
        "UPDATE notifications
         SET read_at = COALESCE(read_at, clock_timestamp())
         WHERE organization_id = $1 AND workspace_id = $2 AND recipient_account_id = $3
           AND id = ANY($4::uuid[]) AND read_at IS NULL",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(account_id)
    .bind(notification_ids)
    .execute(&mut **tx)
    .await?
    .rows_affected())
}

/// Archive only the concrete observed IDs. A later source mutation creates or updates its own row.
pub(crate) async fn mark_done(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    account_id: Uuid,
    notification_ids: &[Uuid],
) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query(
        "UPDATE notifications
         SET archived_at = COALESCE(archived_at, clock_timestamp())
         WHERE organization_id = $1 AND workspace_id = $2 AND recipient_account_id = $3
           AND id = ANY($4::uuid[]) AND archived_at IS NULL",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(account_id)
    .bind(notification_ids)
    .execute(&mut **tx)
    .await?
    .rows_affected())
}

pub(crate) async fn reopen(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    account_id: Uuid,
    notification_ids: &[Uuid],
) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query(
        "UPDATE notifications SET archived_at = NULL
         WHERE organization_id = $1 AND workspace_id = $2 AND recipient_account_id = $3
           AND id = ANY($4::uuid[]) AND archived_at IS NOT NULL",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(account_id)
    .bind(notification_ids)
    .execute(&mut **tx)
    .await?
    .rows_affected())
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct Position {
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub id: Uuid,
}

const PREVIEW_SIZE: usize = 5;

#[derive(Clone, Copy)]
pub(crate) struct Filter {
    pub category: Option<NotificationCategory>,
    pub done: bool,
}

fn matching_sql(caller_kind: &str) -> String {
    let visible = visible_workspace_resource("n.anchor_kind", "n.anchor_id", "$3", caller_kind);
    format!("SELECT id, category, reason, anchor_kind, anchor_id, source_kind, source_id,
                    gate_id, message_id, comment_id, resolved_at, title, body, created_at, read_at, archived_at
             FROM notifications n WHERE (organization_id, workspace_id, recipient_account_id) = ($1, $2, $3)
               AND {visible} AND ($4::text IS NULL OR category = $4)
               AND (archived_at IS NOT NULL) = $5 AND ($5 OR resolved_at IS NULL)")
}

#[derive(sqlx::FromRow)]
struct GroupRow {
    anchor_kind: String,
    anchor_id: Uuid,
    latest: OffsetDateTime,
    latest_id: Uuid,
    category: sqlx::types::Json<NotificationCategory>,
    notices: sqlx::types::Json<Vec<InboxNotice>>,
}

pub(crate) async fn groups(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    reader: Reader,
    filter: Filter,
    position: Option<Position>,
    limit: i64,
) -> Result<Vec<(InboxGroup, Position)>, sqlx::Error> {
    // Find group ordering and urgency across all matching rows, then read just the preview
    // for each selected anchor. Inlining the common predicate keeps the anchor index usable.
    let matching = matching_sql("$10");
    let sql = format!(
        "WITH matching AS NOT MATERIALIZED ({matching}), latest AS (
             SELECT DISTINCT ON (anchor_kind, anchor_id) anchor_kind, anchor_id,
                    created_at AS latest, id AS latest_id,
                    first_value(category) OVER (PARTITION BY anchor_kind, anchor_id ORDER BY
                        CASE category WHEN 'needs_action' THEN 4 WHEN 'mention' THEN 3
                                      WHEN 'system' THEN 2 ELSE 1 END DESC) AS strongest
             FROM matching ORDER BY anchor_kind, anchor_id, created_at DESC, id DESC
         ), page AS (
             SELECT * FROM latest WHERE $6::timestamptz IS NULL OR (latest, latest_id) < ($6, $7)
             ORDER BY latest DESC, latest_id DESC LIMIT $8
         )
         SELECT p.anchor_kind, p.anchor_id, p.latest, p.latest_id,
                to_jsonb(p.strongest) AS category, preview.notices
         FROM page p CROSS JOIN LATERAL (
             SELECT jsonb_agg(to_jsonb(n) ORDER BY n.created_at DESC, n.id DESC) AS notices
             FROM (SELECT * FROM matching
                   WHERE (anchor_kind, anchor_id) = (p.anchor_kind, p.anchor_id)
                   ORDER BY created_at DESC, id DESC LIMIT $9) n
         ) preview
         ORDER BY p.latest DESC, p.latest_id DESC"
    );
    let rows = sqlx::query_as::<_, GroupRow>(AssertSqlSafe(sql))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(reader.id)
        .bind(filter.category.map(category_name))
        .bind(filter.done)
        .bind(position.map(|p| p.created_at))
        .bind(position.map(|p| p.id))
        .bind(limit)
        .bind(i64::try_from(PREVIEW_SIZE + 1).expect("preview is bounded"))
        .bind(reader.kind)
        .fetch_all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let mut notices = row.notices.0;
            let has_more_notices = notices.len() > PREVIEW_SIZE;
            notices.truncate(PREVIEW_SIZE);
            let group = InboxGroup {
                anchor_kind: row.anchor_kind,
                anchor_id: row.anchor_id,
                category: row.category.0,
                done: filter.done,
                notices,
                has_more_notices,
            };
            (
                group,
                Position {
                    created_at: row.latest,
                    id: row.latest_id,
                },
            )
        })
        .collect())
}

#[derive(sqlx::FromRow)]
struct NoticeRow {
    id: Uuid,
    created_at: OffsetDateTime,
    notice: sqlx::types::Json<InboxNotice>,
}

pub(crate) async fn notices(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    reader: Reader,
    filter: Filter,
    anchor: (&str, Uuid),
    position: Option<Position>,
    limit: i64,
) -> Result<Vec<(InboxNotice, Position)>, sqlx::Error> {
    let matching = matching_sql("$11");
    let sql = format!(
        "SELECT n.id, n.created_at, to_jsonb(n) AS notice FROM ({matching}) n
         WHERE (anchor_kind, anchor_id) = ($6, $7)
           AND ($8::timestamptz IS NULL OR (created_at, id) < ($8, $9))
         ORDER BY created_at DESC, id DESC LIMIT $10"
    );
    let rows = sqlx::query_as::<_, NoticeRow>(AssertSqlSafe(sql))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(reader.id)
        .bind(filter.category.map(category_name))
        .bind(filter.done)
        .bind(anchor.0)
        .bind(anchor.1)
        .bind(position.map(|p| p.created_at))
        .bind(position.map(|p| p.id))
        .bind(limit)
        .bind(reader.kind)
        .fetch_all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            (
                row.notice.0,
                Position {
                    created_at: row.created_at,
                    id: row.id,
                },
            )
        })
        .collect())
}

pub(crate) async fn unread_count(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    reader: Reader,
) -> Result<u64, sqlx::Error> {
    let visible = visible_workspace_resource("n.anchor_kind", "n.anchor_id", "$3", "$4");
    let count: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT count(DISTINCT (anchor_kind, anchor_id)) FROM notifications n
         WHERE (organization_id, workspace_id, recipient_account_id) = ($1, $2, $3)
           AND {visible} AND archived_at IS NULL AND read_at IS NULL AND resolved_at IS NULL"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(reader.id)
    .bind(reader.kind)
    .fetch_one(db)
    .await?;
    Ok(count.cast_unsigned())
}

pub(crate) async fn visible_ids(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    reader: Reader,
    ids: &[Uuid],
) -> Result<Vec<Uuid>, sqlx::Error> {
    let visible = visible_workspace_resource("n.anchor_kind", "n.anchor_id", "$3", "$5");
    sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT id FROM notifications n
         WHERE (organization_id, workspace_id, recipient_account_id) = ($1, $2, $3)
           AND {visible} AND id = ANY($4::uuid[])"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(reader.id)
    .bind(ids)
    .bind(reader.kind)
    .fetch_all(db)
    .await
}

pub(crate) async fn preferences(
    db: &mut PgConnection,
    account: Uuid,
) -> Result<NotificationPreferences, sqlx::Error> {
    let sqlx::types::Json(preferences) = sqlx::query_scalar(
        "SELECT to_jsonb(p) FROM notification_preferences p WHERE p.account_id = $1",
    )
    .bind(account)
    .fetch_optional(db)
    .await?
    .unwrap_or_default();
    Ok(preferences)
}

pub(crate) async fn update_preferences(
    db: &mut PgConnection,
    account: Uuid,
    patch: NotificationPreferencesPatch,
) -> Result<NotificationPreferences, sqlx::Error> {
    let result: sqlx::types::Json<NotificationPreferences> = sqlx::query_scalar(
        "INSERT INTO notification_preferences AS p
            (account_id, push_needs_action, push_mention, push_system, push_update, appear_offline)
         VALUES ($1, COALESCE($2, true), COALESCE($3, true), COALESCE($4, false), COALESCE($5, false), COALESCE($6, false))
         ON CONFLICT (account_id) DO UPDATE SET
            push_needs_action = COALESCE($2, p.push_needs_action),
            push_mention = COALESCE($3, p.push_mention),
            push_system = COALESCE($4, p.push_system),
            push_update = COALESCE($5, p.push_update),
            appear_offline = COALESCE($6, p.appear_offline)
         RETURNING to_jsonb(p)"
    )
    .bind(account)
    .bind(patch.push_needs_action)
    .bind(patch.push_mention)
    .bind(patch.push_system)
    .bind(patch.push_update)
    .bind(patch.appear_offline)
    .fetch_one(db)
    .await?;
    Ok(result.0)
}
