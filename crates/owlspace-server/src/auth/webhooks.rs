//! Browser-only management for Organization defaults and Workspace webhooks.

use axum::{
    Extension, Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::get,
};
use owlspace_types::webhooks::{
    CreateOutboundWebhook, OutboundWebhook, OutboundWebhooksResponse, SetWebhookInheritance,
    UpdateOutboundWebhook, WebhookDeliveriesResponse, WebhookDelivery, WebhookInheritance,
};
use serde::Deserialize;
use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{AuthError, AuthService, BrowserMutation, Result, VerifiedSession, extract::ApiQuery};
use crate::feed::{self, Feed};
use crate::{
    authority::{
        AuthorityError, AuthorityLimits, DefaultAccess, HumanCaller, OrgAction, OrgRole,
        WorkspaceAction, WorkspaceRole, WorkspaceScope, lock_workspace,
    },
    notifications::{vapid::decode, webhooks::EVENT_TYPES},
    outbound::OutboundUrl,
};

pub(super) fn routes() -> Router<AuthService> {
    let mut router = Router::new().route(
        "/organizations/{org}/workspaces/{workspace}/webhook-inheritance",
        get(inheritance).put(set_inheritance),
    );
    for scope in [
        "/organizations/{org}",
        "/organizations/{org}/workspaces/{workspace}",
    ] {
        router = router
            .route(&format!("{scope}/webhooks"), get(list).post(create))
            .route(
                &format!("{scope}/webhooks/{{webhook}}"),
                get(read).patch(update).delete(delete),
            )
            .route(
                &format!("{scope}/webhooks/{{webhook}}/deliveries"),
                get(deliveries),
            );
    }
    router
}

#[derive(Clone, Copy, Deserialize)]
struct Scope {
    org: Uuid,
    workspace: Option<Uuid>,
}

impl Scope {
    fn workspace(self) -> Option<WorkspaceScope> {
        self.workspace.map(|workspace_id| WorkspaceScope {
            organization_id: self.org,
            workspace_id,
        })
    }
}

#[derive(Deserialize)]
struct HookPath {
    org: Uuid,
    workspace: Option<Uuid>,
    webhook: Uuid,
}

impl HookPath {
    const fn scope(&self) -> Scope {
        Scope {
            org: self.org,
            workspace: self.workspace,
        }
    }
}

// Bind a page to the current authority inputs, not merely to a valid account session.
#[derive(serde::Serialize)]
enum Grant {
    Organization(OrgRole),
    Workspace(
        OrgRole,
        Option<WorkspaceRole>,
        Option<Uuid>,
        DefaultAccess,
        bool,
    ),
}

async fn grant(
    auth: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    caller: HumanCaller,
    scope: Scope,
) -> Result<Grant> {
    let authorizer = auth.authority().authorizer();
    if let Some(ws) = scope.workspace() {
        let a = authorizer.workspace_admission(tx, caller, ws).await?;
        a.authorize(caller.account_id, WorkspaceAction::ManagePolicy)?;
        Ok(Grant::Workspace(
            a.org_role,
            a.workspace_role,
            a.principal_id,
            a.default_access,
            a.active,
        ))
    } else {
        let a = authorizer
            .organization(tx, caller, scope.org, OrgAction::ManageWorkspaces)
            .await?;
        Ok(Grant::Organization(a.organization_role))
    }
}

async fn read_scope<'a>(
    auth: &'a AuthService,
    session: &VerifiedSession,
    scope: Scope,
) -> Result<(Transaction<'a, Postgres>, Grant)> {
    let mut tx = auth.begin_read().await?;
    let caller = auth.recheck_caller(&mut tx, session).await?;
    let grant = grant(auth, &mut tx, caller, scope).await?;
    Ok((tx, grant))
}

#[derive(Clone, Copy)]
enum WriteMode {
    Create,
    Edit,
    Delete,
}

async fn write_scope<'a>(
    auth: &'a AuthService,
    session: &VerifiedSession,
    scope: Scope,
    mode: WriteMode,
) -> Result<(
    Transaction<'a, Postgres>,
    std::result::Result<Option<AuthorityLimits>, AuthorityError>,
)> {
    let mut tx = auth.begin().await?;
    let caller = auth.fence_session(&mut tx, session).await?;
    let authority = auth.authority();
    authority.lock_org_exclusive(&mut tx, scope.org).await?;
    let admission = if matches!(mode, WriteMode::Delete) {
        Ok(None)
    } else {
        match authority.check_write_access(&mut tx, scope.org).await {
            Ok(()) if matches!(mode, WriteMode::Create) => {
                authority.limits(&mut tx, scope.org).await.map(Some)
            }
            result => result.map(|()| None),
        }
    };
    if let Some(ws) = scope.workspace() {
        lock_workspace(&mut tx, ws).await?;
    }
    grant(auth, &mut tx, caller, scope).await?;
    Ok((tx, admission))
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    organization_id: Uuid,
    workspace_id: Option<Uuid>,
    target_workspace_ids: Option<Vec<Uuid>>,
    url: String,
    enabled: bool,
    event_types: Vec<String>,
    revision: i64,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

impl TryFrom<Row> for OutboundWebhook {
    type Error = AuthError;

    fn try_from(row: Row) -> Result<Self> {
        Ok(Self {
            id: row.id,
            organization_id: row.organization_id,
            workspace_id: row.workspace_id,
            target_workspace_ids: row.target_workspace_ids,
            url: row.url,
            enabled: row.enabled,
            event_types: row.event_types,
            revision: row.revision,
            created_at: feed::timestamp(row.created_at)?,
            updated_at: feed::timestamp(row.updated_at)?,
        })
    }
}

async fn registration(db: &mut PgConnection, path: &HookPath) -> Result<Row> {
    sqlx::query_as("SELECT id, organization_id, workspace_id, target_workspace_ids, url, enabled, event_types, revision, created_at, updated_at
        FROM outbound_webhooks WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2 AND id = $3")
        .bind(path.org).bind(path.workspace).bind(path.webhook).fetch_optional(db).await?
        .ok_or(AuthError::NotFound)
}

fn validate_events(mut events: Vec<String>) -> Result<Vec<String>> {
    if events.is_empty()
        || events.len() > EVENT_TYPES.len()
        || events
            .iter()
            .any(|event| !EVENT_TYPES.contains(&event.as_str()))
    {
        return Err(AuthError::Invalid);
    }
    events.sort_unstable();
    if events.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(AuthError::Invalid);
    }
    Ok(events)
}

fn wrap(auth: &AuthService, scope: Scope, hook: Uuid, secret: &str) -> Result<[u8; 61]> {
    let key = auth
        .state
        .webhook_key
        .as_ref()
        .ok_or(AuthError::WebhooksUnconfigured)?;
    let secret = decode::<32>(secret).map_err(|_| AuthError::Invalid)?;
    key.seal(hook, scope.org, scope.workspace, secret)
        .map_err(|_| AuthError::Internal)
}

async fn list(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(scope): Path<Scope>,
) -> Result<Json<OutboundWebhooksResponse>> {
    let (mut tx, _) = read_scope(&auth, &session, scope).await?;
    let rows: Vec<Row> = sqlx::query_as("SELECT id, organization_id, workspace_id, target_workspace_ids, url, enabled, event_types, revision, created_at, updated_at
        FROM outbound_webhooks WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2 ORDER BY created_at, id")
        .bind(scope.org).bind(scope.workspace).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(OutboundWebhooksResponse {
        webhooks: rows
            .into_iter()
            .map(OutboundWebhook::try_from)
            .collect::<Result<_>>()?,
        event_types: EVENT_TYPES.iter().map(ToString::to_string).collect(),
    }))
}

async fn validate_targets(
    tx: &mut PgConnection,
    scope: Scope,
    targets: Option<Vec<Uuid>>,
) -> Result<Option<Vec<Uuid>>> {
    let Some(mut targets) = targets else {
        return Ok(None);
    };
    targets.sort_unstable();
    if scope.workspace.is_some()
        || targets.is_empty()
        || targets.windows(2).any(|ids| ids[0] == ids[1])
    {
        return Err(AuthError::Invalid);
    }
    let locked: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM workspaces WHERE organization_id = $1 AND id = ANY($2)
            AND status <> 'deleted' ORDER BY id FOR UPDATE",
    )
    .bind(scope.org)
    .bind(&targets)
    .fetch_all(tx)
    .await?;
    if locked != targets {
        return Err(AuthError::Invalid);
    }
    Ok(Some(targets))
}

async fn create(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(scope): Path<Scope>,
    body: std::result::Result<Json<CreateOutboundWebhook>, JsonRejection>,
) -> Result<(StatusCode, Json<OutboundWebhook>)> {
    let (mut tx, admission) = write_scope(&auth, &session, scope, WriteMode::Create).await?;
    let limits = admission?.expect("create checks quota policy");
    // Keep parser and key validation errors redacted, including unknown input fields.
    let Json(body) = body.map_err(|_| AuthError::Invalid)?;
    let id = Uuid::new_v4();
    let envelope = wrap(&auth, scope, id, &body.signing_secret)?;
    let events = validate_events(body.event_types)?;
    let url = OutboundUrl::parse(&body.url).map_err(|_| AuthError::Invalid)?;
    let targets = validate_targets(&mut tx, scope, body.target_workspace_ids).await?;
    if let Some(limit) = limits.max_webhooks_per_namespace {
        let count = if let Some(workspace) = scope.workspace {
            sqlx::query_scalar("SELECT count(*) FROM outbound_webhooks WHERE organization_id = $1 AND workspace_id = $2")
                .bind(scope.org).bind(workspace)
        } else {
            sqlx::query_scalar("SELECT count(*) FROM outbound_webhooks WHERE organization_id = $1 AND workspace_id IS NULL")
                .bind(scope.org)
        };
        let current: i64 = count.fetch_one(&mut *tx).await?;
        if current >= limit {
            let kind = if scope.workspace.is_some() {
                "workspace"
            } else {
                "organization"
            };
            let error = limits.namespace_rejection(
                scope.org,
                kind,
                "max_webhooks_per_namespace",
                limit,
                Some(current),
            );
            return Err(auth
                .rollback_authority_error(tx, scope.workspace, error.into())
                .await);
        }
    }
    let row: Row = sqlx::query_as("INSERT INTO outbound_webhooks (id, organization_id, workspace_id, url, signing_secret_envelope, enabled, event_types, target_workspace_ids)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id, organization_id, workspace_id, target_workspace_ids, url, enabled, event_types, revision, created_at, updated_at")
        .bind(id).bind(scope.org).bind(scope.workspace).bind(url.as_str()).bind(envelope.as_slice()).bind(body.enabled).bind(events).bind(targets)
        .fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(row.try_into()?)))
}

async fn read(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(path): Path<HookPath>,
) -> Result<Json<OutboundWebhook>> {
    let (mut tx, _) = read_scope(&auth, &session, path.scope()).await?;
    let row = registration(&mut tx, &path).await?;
    tx.commit().await?;
    Ok(Json(row.try_into()?))
}

async fn update(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<HookPath>,
    body: std::result::Result<Json<UpdateOutboundWebhook>, JsonRejection>,
) -> Result<Json<OutboundWebhook>> {
    let (mut tx, admission) = write_scope(&auth, &session, path.scope(), WriteMode::Edit).await?;
    let current = registration(&mut tx, &path).await?;
    admission?;
    let Json(body) = body.map_err(|_| AuthError::Invalid)?;
    if current.revision != body.expected_revision {
        return Err(AuthError::Conflict);
    }
    let events = body.event_types.map(validate_events).transpose()?;
    let envelope = body
        .signing_secret
        .as_deref()
        .map(|secret| wrap(&auth, path.scope(), path.webhook, secret))
        .transpose()?;
    let replace_targets = body.target_workspace_ids.is_some();
    let targets =
        validate_targets(&mut tx, path.scope(), body.target_workspace_ids.flatten()).await?;
    let row: Row = sqlx::query_as("UPDATE outbound_webhooks SET enabled = COALESCE($4, enabled), event_types = COALESCE($5, event_types),
        target_workspace_ids = CASE WHEN $7 THEN $8 ELSE target_workspace_ids END,
        signing_secret_envelope = COALESCE($6, signing_secret_envelope), revision = revision + 1, updated_at = clock_timestamp()
        WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2 AND id = $3
        RETURNING id, organization_id, workspace_id, target_workspace_ids, url, enabled, event_types, revision, created_at, updated_at")
        .bind(path.org).bind(path.workspace).bind(path.webhook).bind(body.enabled).bind(events).bind(envelope.as_ref().map(<[u8; 61]>::as_slice)).bind(replace_targets).bind(targets)
        .fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(row.try_into()?))
}

#[derive(Deserialize)]
struct DeleteQuery {
    expected_revision: i64,
}

async fn delete(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(path): Path<HookPath>,
    ApiQuery(query): ApiQuery<DeleteQuery>,
) -> Result<StatusCode> {
    let (mut tx, _) = write_scope(&auth, &session, path.scope(), WriteMode::Delete).await?;
    if registration(&mut tx, &path).await?.revision != query.expected_revision {
        return Err(AuthError::Conflict);
    }
    sqlx::query("DELETE FROM outbound_webhooks WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2 AND id = $3")
        .bind(path.org).bind(path.workspace).bind(path.webhook).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct DeliveryQuery {
    cursor: Option<String>,
    limit: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct HistoryRow {
    id: Uuid,
    event_id: Uuid,
    event_type: String,
    state: String,
    attempt_count: i16,
    last_http_status: Option<i16>,
    outcome_code: Option<String>,
    created_at: OffsetDateTime,
    finished_at: Option<OffsetDateTime>,
}

impl TryFrom<HistoryRow> for WebhookDelivery {
    type Error = AuthError;

    fn try_from(row: HistoryRow) -> Result<Self> {
        Ok(Self {
            id: row.id,
            event_id: row.event_id,
            event_type: row.event_type,
            state: row.state,
            attempt_count: row.attempt_count,
            last_http_status: row.last_http_status,
            outcome_code: row.outcome_code,
            created_at: feed::timestamp(row.created_at)?,
            finished_at: row.finished_at.map(feed::timestamp).transpose()?,
        })
    }
}

async fn deliveries(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(path): Path<HookPath>,
    Extension(signer): Extension<Feed>,
    ApiQuery(query): ApiQuery<DeliveryQuery>,
) -> Result<Json<WebhookDeliveriesResponse>> {
    let (mut tx, grant) = read_scope(&auth, &session, path.scope()).await?;
    registration(&mut tx, &path).await?;
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(AuthError::Invalid);
    }
    let binding = serde_json::to_vec(&(
        "webhook-deliveries",
        session.account_id(),
        path.org,
        path.workspace,
        path.webhook,
        grant,
    ))
    .map_err(|_| AuthError::Internal)?;
    let position: Option<(OffsetDateTime, Uuid)> = query
        .cursor
        .as_deref()
        .map(|cursor| signer.verify(&binding, cursor))
        .transpose()?;
    let (at, id) = position.unzip();
    let mut rows: Vec<HistoryRow> = sqlx::query_as(
        "SELECT id, event_id, event_type, state, attempt_count,
            last_http_status, outcome_code, created_at, finished_at
        FROM notification_deliveries WHERE kind = 'webhook' AND webhook_id = $1
          AND ($2::timestamptz IS NULL OR (created_at, id) < ($2, $3))
        ORDER BY created_at DESC, id DESC LIMIT $4",
    )
    .bind(path.webhook)
    .bind(at)
    .bind(id)
    .bind(limit + 1)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let next_cursor = if rows.len() == usize::try_from(limit + 1).expect("page is bounded") {
        rows.pop();
        rows.last()
            .map(|row| signer.sign(&binding, (row.created_at, row.id)))
            .transpose()?
    } else {
        None
    };
    Ok(Json(WebhookDeliveriesResponse {
        deliveries: rows
            .into_iter()
            .map(WebhookDelivery::try_from)
            .collect::<Result<_>>()?,
        next_cursor,
    }))
}

async fn inheritance(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(scope): Path<Scope>,
) -> Result<Json<WebhookInheritance>> {
    let (mut tx, _) = read_scope(&auth, &session, scope).await?;
    let inherit_org_webhooks = sqlx::query_scalar(
        "SELECT inherit_org_webhooks FROM workspaces WHERE (organization_id, id) = ($1,$2)",
    )
    .bind(scope.org)
    .bind(scope.workspace)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(WebhookInheritance {
        inherit_org_webhooks,
    }))
}

async fn set_inheritance(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(scope): Path<Scope>,
    Json(body): Json<SetWebhookInheritance>,
) -> Result<Json<WebhookInheritance>> {
    let (mut tx, admission) = write_scope(&auth, &session, scope, WriteMode::Edit).await?;
    admission?;
    let inherit_org_webhooks = sqlx::query_scalar("UPDATE workspaces SET inherit_org_webhooks = $4
        WHERE (organization_id, id, inherit_org_webhooks) = ($1,$2,$3) RETURNING inherit_org_webhooks")
        .bind(scope.org).bind(scope.workspace).bind(body.expected).bind(body.inherit_org_webhooks)
        .fetch_optional(&mut *tx).await?.ok_or(AuthError::Conflict)?;
    tx.commit().await?;
    Ok(Json(WebhookInheritance {
        inherit_org_webhooks,
    }))
}
