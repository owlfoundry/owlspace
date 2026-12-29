//! Browser adapters for the Workspace replay log and the native Inbox.

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use owlspace_types::{
    HumanPresence, InboxNoticesResponse, InboxResponse, InboxSection, InboxSectionsResponse,
    NotificationCategory, NotificationIdsRequest, NotificationPreferences,
    NotificationPreferencesPatch, PushSubscriptionReceipt, PushSubscriptionRequest,
    PushSubscriptionsResponse, WorkspaceEventsResponse, WorkspaceHuman, WorkspaceHumanRoster,
};
use ring::hmac;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{
    AuthError, AuthService, BearerSurface, BrowserMutation, Caller, Result, VerifiedSession,
    files::{Credential, Surface},
};
use crate::{
    authority::{
        WorkspaceAction, WorkspaceAdmission, WorkspaceScope, lock_accounts, lock_workspace,
    },
    channels::Reader,
    config::SecretValue,
    events, inbox,
    jobs::JobRunner,
    notifications::push,
    presence,
};

#[derive(Clone)]
pub(crate) struct Feed {
    pub(super) cursor: CursorCodec,
    pub(super) jobs: JobRunner,
}

pub(super) fn routes() -> Router<AuthService> {
    Router::new()
        .route(
            "/organizations/{org}/workspaces/{workspace}/members",
            get(human_roster),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/events",
            get(replay),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/inbox/sections",
            get(list_inbox_sections),
        )
        .merge(inbox_routes(Surface::Browser))
        .route(
            "/notification-preferences",
            get(preferences).patch(update_preferences),
        )
        .route(
            "/push-subscriptions",
            get(push_subscriptions)
                .put(put_push_subscription)
                .delete(delete_push_subscription),
        )
}

fn inbox_routes(surface: Surface) -> Router<AuthService> {
    Router::new()
        .route(
            "/organizations/{org}/workspaces/{workspace}/inbox",
            get(list_inbox),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/inbox/notices",
            get(list_inbox_notices),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/inbox/read",
            post(mark_read),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/inbox/done",
            post(mark_done),
        )
        .route(
            "/organizations/{org}/workspaces/{workspace}/inbox/reopen",
            post(reopen),
        )
        .layer(Extension(surface))
}

pub(super) fn machine_routes() -> Router<AuthService> {
    Router::new().nest(Surface::Machine.base(), inbox_routes(Surface::Machine))
}

fn inbox_caller(credential: &Credential) -> Caller<'_> {
    match credential {
        Credential::Browser(session) => Caller::Session(session),
        Credential::Bearer(bearer, surface) => Caller::Delegated(bearer, *surface),
    }
}

// Bind the cursor with associated data instead of exposing identity or filter details in it.
// JSON tuple ordering is fixed and length-delimited; selectors from one endpoint cannot cross over.
pub(super) fn binding(
    scope: WorkspaceScope,
    account_id: Uuid,
    admission: WorkspaceAdmission,
    purpose: &impl Serialize,
) -> Result<Vec<u8>> {
    serde_json::to_vec(&(
        scope.organization_id,
        scope.workspace_id,
        account_id,
        admission.principal_id,
        admission.org_role,
        admission.workspace_role,
        admission.default_access,
        admission.active,
        purpose,
    ))
    .map_err(|_| AuthError::Internal)
}

impl Feed {
    pub(crate) fn new(secret: &SecretValue, jobs: JobRunner) -> Self {
        Self {
            cursor: CursorCodec::new(secret, b"owlspace/browser-feed-cursors/v1", 512),
            jobs,
        }
    }

    /// Issue a cursor in the same read transaction as the resource projection.
    pub(super) async fn snapshot_cursor(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        account: Uuid,
        admission: WorkspaceAdmission,
        resource_kind: Option<&str>,
    ) -> Result<String> {
        let (_, last_seq) = events::head(tx, scope).await?;
        self.sign(
            &binding(
                scope,
                account,
                admission,
                &("replay", resource_kind, None::<&str>),
            )?,
            last_seq,
        )
    }

    pub(super) fn sign(&self, binding: &[u8], position: impl Serialize) -> Result<String> {
        self.cursor.sign(binding, position)
    }

    fn finish_page<T>(
        &self,
        binding: &[u8],
        mut rows: Vec<(T, inbox::Position)>,
        limit: i64,
    ) -> Result<(Vec<T>, Option<String>)> {
        let next_cursor = if rows.len() == usize::try_from(limit + 1).expect("page is bounded") {
            rows.pop();
            rows.last()
                .map(|(_, position)| self.sign(binding, position))
                .transpose()?
        } else {
            None
        };
        Ok((rows.into_iter().map(|(row, _)| row).collect(), next_cursor))
    }

    pub(super) fn verify<T: DeserializeOwned>(&self, binding: &[u8], cursor: &str) -> Result<T> {
        self.cursor.verify(binding, cursor)
    }
}

#[derive(Clone)]
pub(crate) struct CursorCodec {
    key: Arc<hmac::Key>,
    max_encoded: usize,
}

impl CursorCodec {
    pub(crate) fn new(secret: &SecretValue, domain: &[u8], max_encoded: usize) -> Self {
        let root = hmac::Key::new(hmac::HMAC_SHA256, secret.expose().as_bytes());
        let key = hmac::sign(&root, domain);
        Self {
            key: Arc::new(hmac::Key::new(hmac::HMAC_SHA256, key.as_ref())),
            max_encoded,
        }
    }

    pub(crate) fn sign(&self, binding: &[u8], position: impl Serialize) -> Result<String> {
        let mut bytes = serde_json::to_vec(&position).map_err(|_| AuthError::Internal)?;
        let mut mac = hmac::Context::with_key(&self.key);
        mac.update(binding);
        mac.update(&bytes);
        bytes.extend_from_slice(mac.sign().as_ref());
        Ok(URL_SAFE_NO_PAD.encode(bytes))
    }

    pub(crate) fn verify<T: DeserializeOwned>(&self, binding: &[u8], cursor: &str) -> Result<T> {
        if cursor.len() > self.max_encoded {
            return Err(AuthError::InvalidCursor);
        }
        let bytes = URL_SAFE_NO_PAD
            .decode(cursor)
            .map_err(|_| AuthError::InvalidCursor)?;
        let payload_len = bytes
            .len()
            .checked_sub(32)
            .ok_or(AuthError::InvalidCursor)?;
        let (payload, tag) = bytes.split_at(payload_len);
        let message = [binding, payload].concat();
        hmac::verify(&self.key, &message, tag).map_err(|_| AuthError::InvalidCursor)?;
        serde_json::from_slice(payload).map_err(|_| AuthError::InvalidCursor)
    }
}

#[derive(Deserialize)]
struct FeedPath {
    org: Uuid,
    workspace: Uuid,
}

impl FeedPath {
    const fn scope(self) -> WorkspaceScope {
        WorkspaceScope {
            organization_id: self.org,
            workspace_id: self.workspace,
        }
    }
}

pub(super) async fn read<'a>(
    service: &'a AuthService,
    session: &VerifiedSession,
    scope: WorkspaceScope,
) -> Result<(Transaction<'a, Postgres>, WorkspaceAdmission)> {
    read_action(service, session, scope, WorkspaceAction::Read).await
}

pub(super) async fn snapshot<T: Serialize>(
    tx: Transaction<'_, Postgres>,
    cursor: Option<String>,
    body: T,
) -> Result<Response> {
    tx.commit().await?;
    let mut response = Json(body).into_response();
    if let Some(cursor) = cursor {
        response.headers_mut().insert(
            "x-owlspace-replay-cursor",
            HeaderValue::from_str(&cursor).map_err(|_| AuthError::Internal)?,
        );
    }
    Ok(response)
}

pub(super) fn timestamp(at: time::OffsetDateTime) -> Result<String> {
    at.format(&time::format_description::well_known::Rfc3339)
        .map_err(|_| AuthError::Internal)
}

pub(super) async fn read_action<'a>(
    service: &'a AuthService,
    session: &VerifiedSession,
    scope: WorkspaceScope,
    action: WorkspaceAction,
) -> Result<(Transaction<'a, Postgres>, WorkspaceAdmission)> {
    let mut tx = service.begin_read().await?;
    let caller = service.recheck_caller(&mut tx, session).await?;
    let admission = service
        .authority
        .authorizer()
        .workspace_admission(&mut tx, caller, scope)
        .await?;
    admission.authorize(caller.account_id, action)?;
    Ok((tx, admission))
}

async fn personal_admission(
    service: &AuthService,
    tx: &mut Transaction<'_, Postgres>,
    caller: Caller<'_>,
    scope: WorkspaceScope,
) -> Result<(Uuid, WorkspaceAdmission)> {
    let human = match caller {
        Caller::Session(session) => service.recheck_caller(tx, session).await?,
        Caller::Delegated(bearer, surface) => crate::authority::HumanCaller {
            account_id: service
                .delegated_identity(tx, bearer, surface, scope, WorkspaceAction::Read)
                .await?
                .account_id,
        },
        _ => return Err(AuthError::Unauthorized),
    };
    let admission = service
        .authority()
        .authorizer()
        .workspace_admission(tx, human, scope)
        .await?;
    admission.authorize(human.account_id, WorkspaceAction::Read)?;
    Ok((human.account_id, admission))
}

fn personal_credential(caller: Caller<'_>) -> Result<(&'static str, [u8; 32])> {
    match caller {
        Caller::Session(session) => Ok(("browser", super::hash(session.session_id().as_bytes()))),
        Caller::Delegated(bearer, surface) => Ok((
            match surface {
                BearerSurface::Machine => "machine",
                BearerSurface::Mcp => "mcp",
            },
            super::hash(bearer.as_bytes()),
        )),
        _ => Err(AuthError::Unauthorized),
    }
}

#[derive(Deserialize)]
struct ReplayQuery {
    cursor: Option<String>,
    since_seq: Option<i64>,
    resource_kind: Option<String>,
    event_type: Option<String>,
    limit: Option<u16>,
}

pub(super) fn page_limit(limit: Option<u16>) -> Result<i64> {
    match limit {
        None => Ok(50),
        Some(limit @ 1..=100) => Ok(i64::from(limit)),
        _ => Err(AuthError::Invalid),
    }
}

fn selector(value: Option<&str>) -> Result<Option<&str>> {
    let value = value.map(str::trim);
    if value.is_some_and(|value| value.is_empty() || value.len() > 128) {
        return Err(AuthError::Invalid);
    }
    Ok(value)
}

async fn replay(
    State(service): State<AuthService>,
    Extension(feed): Extension<Feed>,
    session: VerifiedSession,
    Path(path): Path<FeedPath>,
    Query(query): Query<ReplayQuery>,
) -> Result<Json<WorkspaceEventsResponse>> {
    let limit = page_limit(query.limit)?;
    let kind = selector(query.resource_kind.as_deref())?;
    let event_type = selector(query.event_type.as_deref())?;
    let scope = path.scope();
    let (mut tx, admission) = read(&service, &session, scope).await?;
    let binding = binding(
        scope,
        session.account_id(),
        admission,
        &("replay", kind, event_type),
    )?;
    let (pruned_before, last) = events::head(&mut tx, scope).await?;
    let after = match (query.cursor, query.since_seq) {
        (Some(cursor), None) => feed.verify(&binding, &cursor)?,
        (None, seq) => seq.unwrap_or(pruned_before),
        _ => return Err(AuthError::Invalid),
    };
    if !(0..=last).contains(&after) {
        return Err(AuthError::Invalid);
    }
    if after < pruned_before {
        return Err(AuthError::CursorExpired);
    }
    let rows = events::scan(
        &mut tx,
        scope,
        after,
        limit,
        Reader::human(session.account_id(), admission),
    )
    .await?;
    let next = rows.last().map_or(after, |row| row.seq);
    let events = rows
        .into_iter()
        .filter_map(|row| row.project(kind, event_type))
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| AuthError::Internal)?;
    tx.commit().await?;
    Ok(Json(WorkspaceEventsResponse {
        events,
        pruned_before_seq: pruned_before.cast_unsigned(),
        last_seq: last.cast_unsigned(),
        next_cursor: feed.sign(&binding, next)?,
        snapshot_cursor: feed.sign(&binding, last)?,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InboxQuery {
    category: Option<NotificationCategory>,
    #[serde(default)]
    done: bool,
    cursor: Option<String>,
    limit: Option<u16>,
}

async fn list_inbox(
    State(service): State<AuthService>,
    Extension(feed): Extension<Feed>,
    credential: Credential,
    Path(path): Path<FeedPath>,
    Query(query): Query<InboxQuery>,
) -> Result<Json<InboxResponse>> {
    Ok(Json(
        read_inbox(
            &service,
            &feed,
            inbox_caller(&credential),
            path.scope(),
            query,
        )
        .await?,
    ))
}

pub(crate) async fn read_inbox(
    service: &AuthService,
    feed: &Feed,
    caller: Caller<'_>,
    scope: WorkspaceScope,
    query: InboxQuery,
) -> Result<InboxResponse> {
    let limit = page_limit(query.limit)?;
    let mut tx = service.begin_read().await?;
    let (account, admission) = personal_admission(service, &mut tx, caller, scope).await?;
    let credential = personal_credential(caller)?;
    let binding = binding(
        scope,
        account,
        admission,
        &("inbox", query.category, query.done, credential),
    )?;
    let position = query
        .cursor
        .as_deref()
        .map(|cursor| feed.verify(&binding, cursor))
        .transpose()?;
    let reader = Reader::human(account, admission);
    let groups = inbox::groups(
        &mut tx,
        scope,
        reader,
        inbox::Filter {
            category: query.category,
            done: query.done,
        },
        position,
        limit + 1,
    )
    .await?;
    let (groups, next_cursor) = feed.finish_page(&binding, groups, limit)?;
    let unread_group_count = inbox::unread_count(&mut tx, scope, reader).await?;
    tx.commit().await?;
    Ok(InboxResponse {
        groups,
        next_cursor,
        unread_group_count,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InboxSectionsQuery {
    category: Option<NotificationCategory>,
    cursor: Option<String>,
    limit: Option<u16>,
    #[serde(default)]
    unread_only: bool,
}

async fn list_inbox_sections(
    State(service): State<AuthService>,
    Extension(feed): Extension<Feed>,
    session: VerifiedSession,
    Path(path): Path<FeedPath>,
    Query(query): Query<InboxSectionsQuery>,
) -> Result<Json<InboxSectionsResponse>> {
    let scope = path.scope();
    let limit = query
        .limit
        .map(|limit| page_limit(Some(limit)))
        .transpose()?;
    let caller = Caller::Session(&session);
    let mut tx = service.begin_read().await?;
    let (account, admission) = personal_admission(&service, &mut tx, caller, scope).await?;
    let credential = personal_credential(caller)?;
    let section_binding = |category| {
        binding(
            scope,
            account,
            admission,
            &("inbox-sections", category, query.unread_only, credential),
        )
    };
    let position = if let Some(cursor) = &query.cursor {
        let category = query.category.ok_or(AuthError::Invalid)?;
        Some(feed.verify(&section_binding(category)?, cursor)?)
    } else {
        None
    };
    let pages = inbox::sections(
        &mut tx,
        scope,
        Reader::human(account, admission),
        inbox::SectionFilter {
            category: query.category,
            unread_only: query.unread_only,
            position,
            limit,
        },
    )
    .await?;
    tx.commit().await?;
    let unread_group_count = pages
        .first()
        .map_or(0, |page| page.unread_group_count.cast_unsigned());
    let sections = pages
        .into_iter()
        .map(|page| {
            let category = page.category.0;
            let (groups, next_cursor) =
                feed.finish_page(&section_binding(category)?, page.groups.0, page.page_limit)?;
            Ok(InboxSection {
                category,
                total_groups: page.total_groups.cast_unsigned(),
                unread_groups: page.unread_groups.cast_unsigned(),
                groups,
                next_cursor,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Json(InboxSectionsResponse {
        unread_group_count,
        sections,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InboxNoticesQuery {
    anchor_kind: String,
    anchor_id: Uuid,
    category: Option<NotificationCategory>,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    unread_only: bool,
    cursor: Option<String>,
    limit: Option<u16>,
}

async fn list_inbox_notices(
    State(service): State<AuthService>,
    Extension(feed): Extension<Feed>,
    credential: Credential,
    Path(path): Path<FeedPath>,
    Query(query): Query<InboxNoticesQuery>,
) -> Result<Json<InboxNoticesResponse>> {
    Ok(Json(
        read_inbox_notices(
            &service,
            &feed,
            inbox_caller(&credential),
            path.scope(),
            query,
        )
        .await?,
    ))
}

pub(crate) async fn read_inbox_notices(
    service: &AuthService,
    feed: &Feed,
    caller: Caller<'_>,
    scope: WorkspaceScope,
    query: InboxNoticesQuery,
) -> Result<InboxNoticesResponse> {
    let limit = page_limit(query.limit)?;
    let anchor = (
        selector(Some(&query.anchor_kind))?.ok_or(AuthError::Invalid)?,
        query.anchor_id,
    );
    let mut tx = service.begin_read().await?;
    let (account, admission) = personal_admission(service, &mut tx, caller, scope).await?;
    let credential = personal_credential(caller)?;
    let purpose = if query.unread_only {
        "inbox-notices-unread"
    } else {
        "inbox-notices"
    };
    let binding = binding(
        scope,
        account,
        admission,
        &(purpose, anchor, query.category, query.done, credential),
    )?;
    let position = query
        .cursor
        .as_deref()
        .map(|cursor| feed.verify(&binding, cursor))
        .transpose()?;
    let notices = inbox::notices(
        &mut tx,
        scope,
        Reader::human(account, admission),
        inbox::Filter {
            category: query.category,
            done: query.done,
        },
        anchor,
        inbox::NoticePage {
            position,
            limit: limit + 1,
            unread_only: query.unread_only,
        },
    )
    .await?;
    let (notices, next_cursor) = feed.finish_page(&binding, notices, limit)?;
    tx.commit().await?;
    Ok(InboxNoticesResponse {
        notices,
        next_cursor,
    })
}

#[derive(Clone, Copy)]
pub(crate) enum InboxAction {
    Read,
    Done,
    Reopen,
}

pub(crate) async fn update_inbox(
    service: &AuthService,
    feed: &Feed,
    caller: Caller<'_>,
    scope: WorkspaceScope,
    request: NotificationIdsRequest,
    action: InboxAction,
) -> Result<StatusCode> {
    if !(1..=100).contains(&request.notification_ids.len()) {
        return Err(AuthError::Invalid);
    }
    let mut tx = service.begin().await?;
    let (account, _) = personal_admission(service, &mut tx, caller, scope).await?;
    lock_accounts(&mut tx, &[account]).await?;
    lock_workspace(&mut tx, scope).await?;
    // Recheck this credential and its Workspace Read admission under the mutation fences.
    let (_, admission) = personal_admission(service, &mut tx, caller, scope).await?;
    let reader = Reader::human(account, admission);
    let ids = inbox::visible_ids(&mut tx, scope, reader, &request.notification_ids).await?;
    let changed = match action {
        InboxAction::Read => inbox::mark_read(&mut tx, scope, account, &ids).await?,
        InboxAction::Done => inbox::mark_done(&mut tx, scope, account, &ids).await?,
        InboxAction::Reopen => inbox::reopen(&mut tx, scope, account, &ids).await?,
    };
    tx.commit().await?;
    if changed != 0 {
        inbox::hint(&feed.jobs, scope, account).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn mark_read(
    State(service): State<AuthService>,
    Extension(feed): Extension<Feed>,
    credential: Credential,
    Path(path): Path<FeedPath>,
    Json(request): Json<NotificationIdsRequest>,
) -> Result<StatusCode> {
    update_inbox(
        &service,
        &feed,
        inbox_caller(&credential),
        path.scope(),
        request,
        InboxAction::Read,
    )
    .await
}

async fn mark_done(
    State(service): State<AuthService>,
    Extension(feed): Extension<Feed>,
    credential: Credential,
    Path(path): Path<FeedPath>,
    Json(request): Json<NotificationIdsRequest>,
) -> Result<StatusCode> {
    update_inbox(
        &service,
        &feed,
        inbox_caller(&credential),
        path.scope(),
        request,
        InboxAction::Done,
    )
    .await
}

async fn reopen(
    State(service): State<AuthService>,
    Extension(feed): Extension<Feed>,
    credential: Credential,
    Path(path): Path<FeedPath>,
    Json(request): Json<NotificationIdsRequest>,
) -> Result<StatusCode> {
    update_inbox(
        &service,
        &feed,
        inbox_caller(&credential),
        path.scope(),
        request,
        InboxAction::Reopen,
    )
    .await
}

#[derive(Deserialize)]
struct RosterQuery {
    cursor: Option<Uuid>,
    limit: Option<u32>,
}

async fn human_roster(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(path): Path<FeedPath>,
    super::extract::ApiQuery(query): super::extract::ApiQuery<RosterQuery>,
) -> Result<Json<WorkspaceHumanRoster>> {
    let scope = path.scope();
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(AuthError::Invalid);
    }
    let (mut tx, _) = read_action(&service, &session, scope, WorkspaceAction::Read).await?;
    let rows = roster_rows(&mut tx, scope, query.cursor, None, i64::from(limit) + 1).await?;
    tx.commit().await?;
    let has_more = rows.len() > limit as usize;
    let members: Vec<_> = rows.into_iter().take(limit as usize).collect();
    let next_cursor = members
        .last()
        .filter(|_| has_more)
        .map(|row| row.account_id);
    Ok(Json(WorkspaceHumanRoster {
        members,
        next_cursor,
    }))
}

type HumanRosterRow = (Uuid, String, bool, Option<Uuid>, Option<Vec<u8>>);

pub(super) async fn roster_rows(
    db: &mut sqlx::PgConnection,
    scope: WorkspaceScope,
    cursor: Option<Uuid>,
    query: Option<&str>,
    limit: i64,
) -> Result<Vec<WorkspaceHuman>> {
    let rows: Vec<HumanRosterRow> = sqlx::query_as(concat!(
        "SELECT a.id, a.display_name, ", presence::visible_sql!("$1", "$2", "a.id"),
        ", p.id, a.avatar_sha256 FROM organization_members om JOIN accounts a ON a.id = om.account_id
        LEFT JOIN members m ON (m.organization_id, m.workspace_id, m.account_id) = ($1, $2, a.id) AND m.active
        LEFT JOIN principals p ON (p.organization_id, p.workspace_id, p.member_id) = (m.organization_id, m.workspace_id, m.id)
        WHERE om.organization_id = $1 AND om.active AND a.status = 'active'
          AND (om.role IN ('owner', 'admin') OR m.id IS NOT NULL)
          AND ($3::uuid IS NULL OR a.id > $3)
          AND ($5::text IS NULL OR strpos(lower(a.display_name), lower($5)) > 0)
        ORDER BY a.id LIMIT $4"
    )).bind(scope.organization_id).bind(scope.workspace_id).bind(cursor).bind(limit).bind(query)
      .fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(
            |(account_id, display_name, online, principal_id, avatar_hash)| WorkspaceHuman {
                avatar_url: super::avatar::url(account_id, avatar_hash.as_deref()),
                account_id,
                principal_id,
                display_name,
                presence: if online {
                    HumanPresence::Online
                } else {
                    HumanPresence::Offline
                },
            },
        )
        .collect())
}

async fn preferences(
    State(service): State<AuthService>,
    session: VerifiedSession,
) -> Result<Json<NotificationPreferences>> {
    let mut tx = service.begin_read().await?;
    service.recheck_caller(&mut tx, &session).await?;
    let preferences = inbox::preferences(&mut tx, session.account_id()).await?;
    tx.commit().await?;
    Ok(Json(preferences))
}

async fn update_preferences(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Json(changes): Json<NotificationPreferencesPatch>,
) -> Result<Json<NotificationPreferences>> {
    let mut tx = service.begin().await?;
    service.fence_session(&mut tx, &session).await?;
    let account = session.account_id();
    let before = if changes.appear_offline.is_some() {
        // Open carriers can still receive roster hints in archived Workspaces.
        let keys = presence::account_keys(&mut tx, account, None, None, None, true).await?;
        presence::lock_workspaces(&mut tx, &keys).await?;
        let keys = presence::account_keys(&mut tx, account, None, None, None, true).await?;
        presence::Before::capture(&mut tx, keys).await?
    } else {
        presence::Before::default()
    };
    let preferences = inbox::update_preferences(&mut tx, account, changes).await?;
    before.changes(&mut tx).await?.commit(tx).await?;
    Ok(Json(preferences))
}

async fn push_subscriptions(
    State(service): State<AuthService>,
    session: VerifiedSession,
) -> Result<Json<PushSubscriptionsResponse>> {
    let mut tx = service.begin_read().await?;
    service.recheck_caller(&mut tx, &session).await?;
    let ids = sqlx::query_scalar(
        "SELECT id FROM push_subscriptions WHERE account_id = $1 AND session_id = $2 ORDER BY id",
    )
    .bind(session.account_id())
    .bind(session.id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(PushSubscriptionsResponse {
        subscriptions: ids
            .into_iter()
            .map(|id| PushSubscriptionReceipt { id })
            .collect(),
    }))
}

pub(crate) async fn put_push_subscription(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Json(request): Json<PushSubscriptionRequest>,
) -> Result<Json<PushSubscriptionReceipt>> {
    if !service.web_push_enabled {
        return Err(AuthError::NotFound);
    }
    let input = push::SubscriptionInput::parse(&request)?;
    let account = session.account_id();
    for _ in 0..4 {
        let mut tx = service.begin().await?;
        let observed = push::endpoint_owner(&mut tx, &input.endpoint).await?;
        lock_accounts(&mut tx, &[account, observed.unwrap_or(account)]).await?;
        let live = service.check_session(&mut tx, &session, false).await?;
        if live.push_enrollment_generation != session.push_enrollment_generation {
            return Err(AuthError::Conflict);
        }
        push::lock_endpoint(&mut tx, &input.endpoint).await?;
        let current = push::endpoint_owner(&mut tx, &input.endpoint).await?;
        if current.is_some_and(|owner| owner != account && Some(owner) != observed) {
            tx.rollback().await?;
            continue;
        }
        let id = push::replace(&mut tx, account, session.id, &input).await?;
        tx.commit().await?;
        return Ok(Json(PushSubscriptionReceipt { id }));
    }
    Err(AuthError::Conflict)
}

async fn delete_push_subscription(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Json(receipt): Json<PushSubscriptionReceipt>,
) -> Result<StatusCode> {
    let mut tx = service.begin().await?;
    service.fence_session(&mut tx, &session).await?;
    sqlx::query(
        "DELETE FROM push_subscriptions WHERE account_id = $1 AND session_id = $2 AND id = $3",
    )
    .bind(session.account_id())
    .bind(session.id)
    .bind(receipt.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
