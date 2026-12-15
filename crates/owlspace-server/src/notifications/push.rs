//! Session-bound Web Push subscriptions and transactional Inbox delivery intents.

use owlspace_types::{NotificationPreferences, PushSubscriptionRequest};
use sqlx::{AssertSqlSafe, PgConnection};
use time::OffsetDateTime;
use uuid::Uuid;

use super::vapid;
use crate::{
    authority::{
        AuthorityError, Authorizer, WorkspaceAction, WorkspaceScope, human_reader_sql,
        visible_workspace_resource, workspace_authority_sql,
    },
    channels::Reader,
    inbox::{self, NotificationCategory},
    outbound::OutboundUrl,
};

pub(crate) struct SubscriptionInput {
    pub endpoint: OutboundUrl,
    pub point: [u8; 65],
    pub auth: [u8; 16],
}

impl SubscriptionInput {
    pub(crate) fn parse(input: &PushSubscriptionRequest) -> Result<Self, crate::auth::AuthError> {
        use crate::auth::AuthError::Invalid;
        let endpoint = OutboundUrl::parse(&input.endpoint).map_err(|_| Invalid)?;
        let point = vapid::decode(&input.keys.p256dh).map_err(|_| Invalid)?;
        let auth = vapid::decode(&input.keys.auth).map_err(|_| Invalid)?;
        vapid::validate_subscriber(&point).map_err(|_| Invalid)?;
        Ok(Self {
            endpoint,
            point,
            auth,
        })
    }
}

pub(crate) async fn endpoint_owner(
    db: &mut PgConnection,
    target: &OutboundUrl,
) -> sqlx::Result<Option<Uuid>> {
    sqlx::query_scalar("SELECT account_id FROM push_subscriptions WHERE endpoint = $1")
        .bind(target.as_str())
        .fetch_optional(db)
        .await
}

/// Serialize concurrent PUTs after acquiring all observed account locks.
pub(crate) async fn lock_endpoint(db: &mut PgConnection, target: &OutboundUrl) -> sqlx::Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 667927208473667236))")
        .bind(target.as_str())
        .execute(db)
        .await?;
    Ok(())
}

pub(crate) async fn replace(
    db: &mut PgConnection,
    account: Uuid,
    session: Uuid,
    input: &SubscriptionInput,
) -> sqlx::Result<Uuid> {
    type ExistingBinding = (Uuid, Uuid, Uuid, Vec<u8>, Vec<u8>);
    let endpoint = input.endpoint.as_str();
    let existing: Option<ExistingBinding> = sqlx::query_as(
        "SELECT id, account_id, session_id, p256dh, auth_secret FROM push_subscriptions WHERE endpoint = $1 FOR UPDATE",
    ).bind(endpoint).fetch_optional(&mut *db).await?;
    if let Some((id, old_account, old_session, point, auth)) = existing {
        if old_account == account
            && old_session == session
            && point == input.point
            && auth == input.auth
        {
            return Ok(id);
        }
        sqlx::query("DELETE FROM push_subscriptions WHERE account_id = $1 AND id = $2")
            .bind(old_account)
            .bind(id)
            .execute(&mut *db)
            .await?;
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO push_subscriptions (id, account_id, session_id, endpoint, p256dh, auth_secret) VALUES ($1,$2,$3,$4,$5,$6)")
        .bind(id).bind(account).bind(session).bind(endpoint).bind(input.point.as_slice()).bind(input.auth.as_slice())
        .execute(db).await?;
    Ok(id)
}

pub(crate) async fn remove_session(
    db: &mut PgConnection,
    account: Uuid,
    session: Option<Uuid>,
) -> sqlx::Result<()> {
    // Match enqueue's lock order before deleting bindings and cascading deliveries.
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM push_subscriptions WHERE account_id = $1 AND ($2::uuid IS NULL OR session_id = $2)
         ORDER BY id FOR UPDATE",
    )
    .bind(account)
    .bind(session)
    .fetch_all(&mut *db)
    .await?;
    if !ids.is_empty() {
        sqlx::query("DELETE FROM push_subscriptions WHERE id = ANY($1)")
            .bind(&ids)
            .execute(db)
            .await?;
    }
    Ok(())
}

#[derive(Eq, PartialEq, Hash)]
pub(crate) struct Anchor<'a> {
    pub account: Uuid,
    pub kind: &'a str,
    pub id: Uuid,
}

pub(crate) async fn visible_unread_category(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    anchor: &Anchor<'_>,
    authorizer: Option<Authorizer>,
    category: Option<NotificationCategory>,
) -> Result<Option<NotificationCategory>, AuthorityError> {
    let admission =
        match Authorizer::notification_admission(db, anchor.account, scope, authorizer).await {
            Ok(admission) => admission,
            Err(AuthorityError::Denied | AuthorityError::OrganizationSuspended) => return Ok(None),
            Err(error) => return Err(error),
        };
    if admission
        .authorize(anchor.account, WorkspaceAction::Read)
        .is_err()
    {
        return Ok(None);
    }
    let reader = Reader::human(anchor.account, admission);
    let visible = visible_workspace_resource("n.anchor_kind", "n.anchor_id", "$3", "$6");
    let sql = format!("SELECT category FROM notifications n
        WHERE (organization_id, workspace_id, recipient_account_id, anchor_kind, anchor_id) = ($1,$2,$3,$4,$5)
            AND read_at IS NULL AND archived_at IS NULL AND resolved_at IS NULL AND {visible}
            AND ($7::text IS NULL OR category = $7)
        ORDER BY CASE category WHEN 'needs_action' THEN 4 WHEN 'mention' THEN 3 WHEN 'system' THEN 2 ELSE 1 END DESC
        LIMIT 1");
    let category: Option<String> = sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(anchor.account)
        .bind(anchor.kind)
        .bind(anchor.id)
        .bind(reader.kind)
        .bind(category.map(inbox::category_name))
        .fetch_optional(db)
        .await?;
    category.as_deref().map(parse_category).transpose()
}

pub(crate) fn parse_category(name: &str) -> Result<NotificationCategory, AuthorityError> {
    match name {
        "needs_action" => Ok(NotificationCategory::NeedsAction),
        "mention" => Ok(NotificationCategory::Mention),
        "system" => Ok(NotificationCategory::System),
        "update" => Ok(NotificationCategory::Update),
        _ => Err(AuthorityError::Invalid("unknown notification category")),
    }
}

pub(crate) fn allows(
    preferences: &NotificationPreferences,
    category: NotificationCategory,
) -> bool {
    match category {
        NotificationCategory::NeedsAction => preferences.push_needs_action,
        NotificationCategory::Mention => preferences.push_mention,
        NotificationCategory::System => preferences.push_system,
        NotificationCategory::Update => preferences.push_update,
    }
}

#[derive(sqlx::FromRow)]
pub(crate) struct Unread {
    pub account: Uuid,
    pub kind: String,
    pub id: Uuid,
    pub category: Option<String>,
    pub push_allowed: bool,
}

pub(crate) async fn unread_batch(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    anchors: &[Anchor<'_>],
) -> sqlx::Result<Vec<Unread>> {
    const FACTS: &str = workspace_authority_sql!(@select
        "ANY(ARRAY(SELECT DISTINCT account FROM candidates))", "(o.kind='fixed')",
        ", a.id AS account_id", " AND (w.organization_id,w.id)=($1,$2)"
    );
    if anchors.is_empty() {
        return Ok(Vec::new());
    }
    let reader = human_reader_sql("facts");
    let visible =
        visible_workspace_resource("n.anchor_kind", "n.anchor_id", "k.account", "reader.kind");
    sqlx::query_as(AssertSqlSafe(format!(
        "WITH candidates AS MATERIALIZED (
            SELECT k.* FROM unnest($3::uuid[],$4::text[],$5::uuid[]) k(account,kind,id)
            WHERE EXISTS (SELECT 1 FROM push_subscriptions s WHERE s.account_id=k.account)
         ), readers AS (
            SELECT facts.account_id,{reader} AS kind FROM ({FACTS}) facts
         ) SELECT k.account,k.kind,k.id,unread.category,
            CASE unread.category WHEN 'needs_action' THEN COALESCE(p.push_needs_action,true)
              WHEN 'mention' THEN COALESCE(p.push_mention,true)
              WHEN 'system' THEN COALESCE(p.push_system,false)
              WHEN 'update' THEN COALESCE(p.push_update,false) ELSE false END AS push_allowed
           FROM candidates k LEFT JOIN readers reader ON reader.account_id=k.account
           LEFT JOIN notification_preferences p ON p.account_id=k.account
           LEFT JOIN LATERAL (
               SELECT n.category FROM notifications n
               WHERE (n.organization_id,n.workspace_id,n.recipient_account_id,n.anchor_kind,n.anchor_id)=($1,$2,k.account,k.kind,k.id)
                 AND n.read_at IS NULL AND n.archived_at IS NULL AND n.resolved_at IS NULL
                 AND reader.kind IS NOT NULL AND {visible}
               ORDER BY CASE n.category WHEN 'needs_action' THEN 4 WHEN 'mention' THEN 3 WHEN 'system' THEN 2 ELSE 1 END DESC
               LIMIT 1
           ) unread ON true"
    )))
    .bind(scope.organization_id).bind(scope.workspace_id)
    .bind(anchors.iter().map(|a| a.account).collect::<Vec<_>>())
    .bind(anchors.iter().map(|a| a.kind).collect::<Vec<_>>())
    .bind(anchors.iter().map(|a| a.id).collect::<Vec<_>>())
    .fetch_all(db).await
}

#[cfg(test)]
pub(crate) async fn enqueue(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    anchor: &Anchor<'_>,
    category: NotificationCategory,
) -> sqlx::Result<Option<OffsetDateTime>> {
    let anchor = Anchor {
        account: anchor.account,
        kind: anchor.kind,
        id: anchor.id,
    };
    enqueue_batch(db, scope, &[(anchor, category)]).await
}

pub(crate) async fn enqueue_batch(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    entries: &[(Anchor<'_>, NotificationCategory)],
) -> sqlx::Result<Option<OffsetDateTime>> {
    if entries.is_empty() {
        return Ok(None);
    }
    // Match binding deletion order across the entire fan-out. Active attempts keep
    // their token and lease; a pending attempt can be made due immediately.
    sqlx::query_scalar("WITH entries AS MATERIALIZED (
            SELECT * FROM unnest($3::uuid[],$4::text[],$5::uuid[],$6::text[]) k(account,kind,id,category)
        ), bindings AS MATERIALIZED (
            SELECT s.account_id,s.id FROM push_subscriptions s
            WHERE s.account_id IN (SELECT e.account FROM entries e) ORDER BY s.id FOR KEY SHARE OF s
        ), queued AS (
            INSERT INTO notification_deliveries
                (id, kind, state, organization_id, workspace_id, account_id, subscription_id,
                 anchor_kind, anchor_id, category, wanted_generation, retry_at)
            SELECT gen_random_uuid(),'push','pending',$1,$2,b.account_id,b.id,e.kind,e.id,e.category,1,statement_timestamp()
            FROM bindings b JOIN entries e ON e.account=b.account_id ORDER BY b.id,e.kind,e.id
            ON CONFLICT (account_id, subscription_id, organization_id, workspace_id, anchor_kind, anchor_id)
                WHERE kind = 'push' AND state IN ('pending', 'sending')
            DO UPDATE SET category = EXCLUDED.category,
                wanted_generation = notification_deliveries.wanted_generation + 1,
                retry_at = CASE WHEN notification_deliveries.state = 'pending' THEN EXCLUDED.retry_at END
            RETURNING id
        ) SELECT CASE WHEN EXISTS (SELECT 1 FROM queued) THEN statement_timestamp() END")
    .bind(scope.organization_id).bind(scope.workspace_id)
    .bind(entries.iter().map(|(a, _)| a.account).collect::<Vec<_>>())
    .bind(entries.iter().map(|(a, _)| a.kind).collect::<Vec<_>>())
    .bind(entries.iter().map(|(a, _)| a.id).collect::<Vec<_>>())
    .bind(entries.iter().map(|(_, category)| inbox::category_name(*category)).collect::<Vec<_>>())
    .fetch_one(db).await
}
