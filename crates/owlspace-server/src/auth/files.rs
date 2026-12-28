//! Browser and Machine HTTP adapters for Space Files and storage accounting.

use std::{io, path::PathBuf, sync::Arc, time::Duration};

use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State},
    http::{HeaderValue, Method, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::TryStreamExt as _;
use owlspace_types::files::{
    ChatFileUsage, CreateSpaceFileUpload, FileBytes, FileUsageResponse,
    MAX_SPACE_FILE_DOWNLOAD_BATCH, MAX_SPACE_FILE_MANIFEST, OrganizationSpaceFileDrives,
    OrganizationUsageResponse, PersonalFileUsage, PromoteSpaceFile, ResourceUsage,
    SPACE_FILE_MULTI_DOWNLOAD_MAX_BYTES, SetPersonalFileQuota, SpaceFileConflict, SpaceFileDetails,
    SpaceFileDownload, SpaceFileDownloadBatch, SpaceFileDownloadBatchRequest, SpaceFileManifest,
    SpaceFileManifestRequest, SpaceFilePath, SpaceFileScope, SpaceFileUploadIntent,
    SpaceFileUploadTarget, SpaceFileVersion, SpaceFilesResponse, StorageUsage, WorkspaceFileUsage,
    WorkspaceUsageResponse,
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use ring::hmac;
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

use super::{
    AuthError, AuthService, BearerSurface, BrowserMutation, VerifiedSession,
    feed::{self, Feed},
    fleet::{agents::AGENT_PREFIX, http::bearer},
};
use crate::{
    authority::{AuthorityLimits, OrgAction, WorkspaceAction, WorkspaceScope},
    config::SecretValue,
    files::{
        self, CopySource, FileCaller, FileError, FileLimits, FileNamespace, FileRequestScope,
        PathLookup, SpaceFiles, SpacePath, SpaceVersion, Upload, UploadIntent, VersionRef,
        WorkspaceUsage, canonical_relative_path,
        chat::Promotion,
        store::{
            DOWNLOAD_TYPE, DownloadOptions, DownloadTarget, ObjectStore, StoreError, UploadTarget,
            open_local,
        },
    },
};

const BROWSER: &str = "/api/browser";
const MACHINE: &str = "/api/machine";
const WORKSPACE: &str = "/organizations/{org}/workspaces/{workspace}";
const SPACE_FILE: &str = "space_file";
pub(crate) const DOWNLOAD_TTL: Duration = Duration::from_secs(60);
const PAGE_SIZE: u32 = 100;

type Result<T> = std::result::Result<T, FileError>;

#[derive(Clone, Copy)]
pub(super) enum Surface {
    Browser,
    Machine,
}

impl Surface {
    pub(super) const fn base(self) -> &'static str {
        match self {
            Self::Browser => BROWSER,
            Self::Machine => MACHINE,
        }
    }
}

pub(super) fn routes(
    surface: Surface,
    files: Option<&SpaceFiles>,
    signer: &DownloadSigner,
) -> Router<AuthService> {
    let mut workspace = Router::new().route("/usage", get(workspace_usage));
    let mut organizations = Router::new()
        .route("/usage", get(organization_usage))
        .route("/space-files/personal-usage", get(personal_usage))
        .route(
            "/file-quotas/default-personal",
            put(set_default_personal_quota),
        )
        .route(
            "/members/{account}/personal-file-quota",
            put(set_member_personal_quota),
        );
    if let Some(files) = files {
        let mut paths = Router::new()
            .route("/space-files", get(list))
            .route("/space-files/by-path", get(by_path))
            .route(
                "/space-files/manifest",
                post(resolve_manifest).layer(super::http::CONTENT_JSON_LIMIT),
            )
            .route("/space-files/download-batch", post(download_batch))
            .route("/space-files/{path_id}", get(details).delete(remove))
            .route("/space-files/{path_id}/staging", delete(remove_staging))
            .route("/space-files/{path_id}/versions/{version_id}", get(version))
            .route(
                "/space-files/{path_id}/versions/{version_id}/download",
                post(download),
            )
            .route(
                "/space-files/{path_id}/versions/{version_id}/promote",
                post(promote),
            )
            .route("/space-files/upload-intents", post(create_upload))
            .route(
                "/space-files/upload-intents/{intent_id}",
                delete(cancel_upload),
            )
            .route(
                "/space-files/upload-intents/{intent_id}/publish",
                post(publish),
            );
        if matches!(files.object_store(), ObjectStore::Local(_)) {
            paths = paths.route(
                "/space-files/upload-intents/{intent_id}/content",
                put(upload_content).layer(DefaultBodyLimit::disable()),
            );
        }
        let paths = paths
            .layer(Extension(files.clone()))
            .layer(Extension(signer.clone()));
        if matches!(surface, Surface::Browser) {
            organizations = organizations.merge(paths.clone());
        }
        workspace = workspace.merge(paths);
    }
    let routes = Router::new().nest(WORKSPACE, workspace.layer(Extension(surface)));
    match surface {
        Surface::Browser => routes.nest(
            "/organizations/{org}",
            organizations.layer(Extension(surface)),
        ),
        Surface::Machine => Router::new().nest(MACHINE, routes),
    }
}

pub(super) fn local_downloads(files: &SpaceFiles, signer: DownloadSigner) -> Router<AuthService> {
    match files.object_store() {
        ObjectStore::Local(root) => Router::new()
            .route("/downloads/{token}", get(local_download))
            .layer(Extension(root.clone()))
            .layer(Extension(signer)),
        ObjectStore::S3(_) => Router::new(),
    }
}

pub(super) enum Credential {
    Browser(VerifiedSession),
    Bearer(String, BearerSurface),
}

impl Credential {
    pub(super) fn caller<'a>(&'a self, auth: &'a AuthService) -> FileCaller<'a> {
        match self {
            Self::Browser(session) => FileCaller::Session(auth, session),
            Self::Bearer(bearer, _) if bearer.starts_with(AGENT_PREFIX) => {
                FileCaller::Agent(auth, bearer)
            }
            Self::Bearer(bearer, surface) => FileCaller::Delegated(auth, bearer, *surface),
        }
    }

    pub(super) fn actor(&self) -> crate::auth::Caller<'_> {
        match self {
            Self::Browser(session) => crate::auth::Caller::Session(session),
            Self::Bearer(bearer, _) if bearer.starts_with(AGENT_PREFIX) => {
                crate::auth::Caller::Agent(bearer)
            }
            Self::Bearer(bearer, surface) => crate::auth::Caller::Delegated(bearer, *surface),
        }
    }

    pub(super) const fn surface(&self) -> Surface {
        match self {
            Self::Browser(_) => Surface::Browser,
            Self::Bearer(..) => Surface::Machine,
        }
    }
}

/// Request extension inserted by Core for its own in-process tool invocation.
/// Never derived from an HTTP header or request body.
#[derive(Clone)]
pub(crate) struct McpBearer(pub(crate) crate::config::SecretValue);

impl FromRequestParts<AuthService> for Credential {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, auth: &AuthService) -> super::Result<Self> {
        if let Some(bearer) = parts.extensions.get::<McpBearer>() {
            return Ok(Self::Bearer(
                bearer.0.expose().to_owned(),
                BearerSurface::Mcp,
            ));
        }
        match parts
            .extensions
            .get::<Surface>()
            .ok_or(AuthError::Internal)?
        {
            Surface::Browser if matches!(parts.method, Method::GET | Method::HEAD) => Ok(
                Self::Browser(VerifiedSession::from_request_parts(parts, auth).await?),
            ),
            Surface::Browser => Ok(Self::Browser(
                BrowserMutation::from_request_parts(parts, auth).await?.0,
            )),
            Surface::Machine => Ok(Self::Bearer(
                bearer(&parts.headers)?.to_owned(),
                BearerSurface::Machine,
            )),
        }
    }
}

#[derive(Deserialize)]
struct ScopePath {
    org: Uuid,
    workspace: Option<Uuid>,
    path_id: Option<Uuid>,
    version_id: Option<Uuid>,
    intent_id: Option<Uuid>,
}

impl ScopePath {
    fn request(&self, query: ScopedQuery) -> Result<FileRequestScope> {
        let scope = match (self.workspace, query.scope) {
            (Some(_), scope) => scope.unwrap_or_default(),
            (None, Some(scope @ (SpaceFileScope::Organization | SpaceFileScope::Personal))) => {
                scope
            }
            _ => {
                return Err(FileError::Invalid(
                    "Organization route requires organization or personal scope",
                ));
            }
        };
        Ok(FileRequestScope {
            organization_id: self.org,
            scope,
            entry_workspace_id: self.workspace,
            delivery_id: query.delivery_id,
        })
    }

    fn path_id(&self) -> Result<Uuid> {
        self.path_id.ok_or(FileError::NotFound)
    }

    fn reference(&self) -> Result<VersionRef> {
        Ok(VersionRef {
            path_id: self.path_id()?,
            version_id: self.version_id.ok_or(FileError::NotFound)?,
        })
    }

    fn intent(&self) -> Result<Uuid> {
        self.intent_id.ok_or(FileError::NotFound)
    }
}

#[derive(Clone, Copy, Deserialize)]
struct ScopedQuery {
    scope: Option<SpaceFileScope>,
    delivery_id: Option<Uuid>,
}

impl ScopedQuery {
    fn suffix(self) -> String {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        if let Some(scope) = self.scope {
            query.append_pair("scope", scope.as_str());
        }
        if let Some(delivery) = self.delivery_id {
            query.append_pair("delivery_id", &delivery.to_string());
        }
        let query = query.finish();
        if query.is_empty() {
            query
        } else {
            format!("?{query}")
        }
    }
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(flatten)]
    scoped: ScopedQuery,
    prefix: Option<String>,
    after: Option<String>,
}

fn canonical_prefix(prefix: &str) -> Result<String> {
    if prefix.is_empty() {
        return Ok(String::new());
    }
    if let Some(parent) = prefix.strip_suffix('/') {
        return Ok(format!("{}/", canonical_relative_path(parent)?));
    }
    if let Ok(full_path) = canonical_relative_path(prefix) {
        return Ok(full_path);
    }
    // The last component may be incomplete (for example, `report.`).
    let complete = canonical_relative_path(&format!("{prefix}x"))?;
    Ok(complete[..complete.len() - 1].to_owned())
}

async fn list(
    State(auth): State<AuthService>,
    feed: Option<Extension<Feed>>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<ListQuery>,
) -> Result<Response> {
    let prefix = query.prefix.as_deref().map(canonical_prefix).transpose()?;
    let after = query
        .after
        .as_deref()
        .map(canonical_relative_path)
        .transpose()?;
    let request = path.request(query.scoped)?;
    let (mut tx, scope, cursor) =
        if let (Credential::Browser(session), SpaceFileScope::Workspace) = (&cred, request.scope) {
            let scope = request.entry()?;
            let Extension(feed) = feed.ok_or(AuthError::Internal)?;
            let (mut tx, admission) =
                feed::read_action(&auth, session, scope, WorkspaceAction::FileRead).await?;
            let cursor = feed
                .snapshot_cursor(
                    &mut tx,
                    scope,
                    session.account_id(),
                    admission,
                    Some(SPACE_FILE),
                )
                .await?;
            (tx, scope.into(), Some(cursor))
        } else {
            let mut tx = auth.begin_read().await?;
            let (scope, _, _) = files
                .authorize_read(&mut tx, cred.caller(&auth), request)
                .await?;
            (tx, scope, None)
        };
    let mut paths = files::list_active_paths(
        &mut tx,
        scope,
        prefix.as_deref(),
        after.as_deref(),
        PAGE_SIZE + 1,
    )
    .await?;
    tx.commit().await?;
    let next_after = if paths.len() > PAGE_SIZE as usize {
        paths.pop();
        paths.last().map(|path| path.canonical_path.clone())
    } else {
        None
    };
    let mut response = Json(SpaceFilesResponse {
        paths: paths.into_iter().map(path_dto).collect(),
        next_after,
    })
    .into_response();
    if let Some(cursor) = cursor {
        response
            .headers_mut()
            .insert("x-owlspace-replay-cursor", header_value(&cursor)?);
    }
    Ok(response)
}

#[derive(Deserialize)]
struct CanonicalQuery {
    #[serde(flatten)]
    scoped: ScopedQuery,
    path: String,
}

async fn by_path(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<CanonicalQuery>,
) -> Result<Json<SpaceFileDetails>> {
    let request = path.request(query.scoped)?;
    let canonical = files::canonical_input(request, &query.path)?;
    lookup(
        &auth,
        &files,
        &cred,
        request,
        PathLookup::Canonical(&canonical),
    )
    .await
}

async fn details(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<ScopedQuery>,
) -> Result<Json<SpaceFileDetails>> {
    lookup(
        &auth,
        &files,
        &cred,
        path.request(query)?,
        PathLookup::Id(path.path_id()?),
    )
    .await
}

async fn lookup(
    auth: &AuthService,
    files: &SpaceFiles,
    cred: &Credential,
    request: FileRequestScope,
    lookup: PathLookup<'_>,
) -> Result<Json<SpaceFileDetails>> {
    let mut tx = auth.begin_read().await?;
    let (scope, _, _) = files
        .authorize_read(&mut tx, cred.caller(auth), request)
        .await?;
    let path = lookup.find(&mut tx, scope).await?;
    let current_version = if let Some(version_id) = path.current_version_id {
        let reference = VersionRef {
            path_id: path.path_id,
            version_id,
        };
        Some(version_dto(
            files::version_by_ref(&mut tx, scope, reference).await?,
        ))
    } else {
        None
    };
    tx.commit().await?;
    Ok(Json(SpaceFileDetails {
        path: path_dto(path),
        current_version,
    }))
}

#[derive(Deserialize)]
struct DeleteQuery {
    #[serde(flatten)]
    scoped: ScopedQuery,
    expected_revision: i64,
}

async fn remove(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<DeleteQuery>,
) -> Result<Json<SpaceFilePath>> {
    let path = files
        .delete_at(
            cred.caller(&auth),
            path.request(query.scoped)?,
            PathLookup::Id(path.path_id()?),
            query.expected_revision,
            false,
        )
        .await?;
    Ok(Json(path_dto(path)))
}

async fn remove_staging(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<DeleteQuery>,
) -> Result<Json<SpaceFilePath>> {
    let path = files
        .delete_at(
            cred.caller(&auth),
            path.request(query.scoped)?,
            PathLookup::Id(path.path_id()?),
            query.expected_revision,
            true,
        )
        .await?;
    Ok(Json(path_dto(path)))
}

async fn resolve_manifest(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<ScopedQuery>,
    Json(input): Json<SpaceFileManifestRequest>,
) -> Result<Json<SpaceFileManifest>> {
    if !(1..=MAX_SPACE_FILE_MANIFEST).contains(&input.paths.len()) {
        return Err(FileError::Invalid("Space File manifest length"));
    }
    let paths = input
        .paths
        .iter()
        .map(|path| canonical_relative_path(path))
        .collect::<Result<Vec<_>>>()?;
    let mut tx = auth.begin_read().await?;
    let (scope, _, _) = files
        .authorize_read(&mut tx, cred.caller(&auth), path.request(query)?)
        .await?;
    let items = files::resolve_manifest(&mut tx, scope, &paths).await?;
    tx.commit().await?;
    Ok(Json(SpaceFileManifest { items }))
}

async fn version(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<ScopedQuery>,
) -> Result<Json<SpaceFileVersion>> {
    Ok(Json(version_dto(
        files
            .get_version(cred.caller(&auth), path.request(query)?, path.reference()?)
            .await?,
    )))
}

async fn create_upload(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<ScopedQuery>,
    Json(input): Json<CreateSpaceFileUpload>,
) -> Result<(StatusCode, Json<SpaceFileUploadIntent>)> {
    let intent = files
        .create_relative_upload(
            cred.caller(&auth),
            path.request(query)?,
            &input.path,
            input.expected_revision,
            Upload {
                operation_id: &input.operation_id,
                content_type: &input.content_type,
                size_bytes: input.declared_size_bytes,
                sha256: &input.sha256,
            },
        )
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(upload_intent_dto(intent, |id| {
            let workspace = path
                .workspace
                .map_or_else(String::new, |id| format!("/workspaces/{id}"));
            format!(
                "{}/organizations/{}{workspace}/space-files/upload-intents/{id}/content{}",
                cred.surface().base(),
                path.org,
                query.suffix()
            )
        })?),
    ))
}

pub(super) fn upload_intent_dto(
    intent: UploadIntent,
    local_url: impl FnOnce(Uuid) -> String,
) -> Result<SpaceFileUploadIntent> {
    let upload = match intent.target {
        UploadTarget::Local => SpaceFileUploadTarget::Local {
            url: local_url(intent.intent_id),
        },
        UploadTarget::S3 {
            url,
            content_length,
            checksum_sha256,
        } => SpaceFileUploadTarget::S3 {
            url: url.to_string(),
            content_length,
            checksum_sha256,
        },
    };
    Ok(SpaceFileUploadIntent {
        intent_id: intent.intent_id,
        expires_at: timestamp(intent.expires_at)?,
        upload,
    })
}

async fn upload_content(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<ScopedQuery>,
    body: Body,
) -> Result<StatusCode> {
    let stream = body.into_data_stream().map_err(io::Error::other);
    files
        .stage_upload(
            cred.caller(&auth),
            path.request(query)?,
            path.intent()?,
            Some(files::UploadOwner::SpaceFile),
            stream,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel_upload(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<ScopedQuery>,
) -> Result<StatusCode> {
    files
        .cancel_upload_intent(cred.caller(&auth), path.request(query)?, path.intent()?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn publish(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<ScopedQuery>,
) -> Result<Json<SpaceFileVersion>> {
    Ok(Json(version_dto(
        files
            .publish_upload_intent(cred.caller(&auth), path.request(query)?, path.intent()?)
            .await?,
    )))
}

async fn promote(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<ScopedQuery>,
    Json(input): Json<PromoteSpaceFile>,
) -> Result<Json<SpaceFileVersion>> {
    let source = path.request(query)?;
    let target = source.target(input.target_scope, input.target_workspace_id)?;
    let version = files
        .copy_to_space(
            cred.caller(&auth),
            CopySource::Space(source, path.reference()?),
            target,
            Promotion {
                uri: &input.path,
                expected_revision: input.expected_revision,
                operation_id: &input.operation_id,
            },
        )
        .await?;
    Ok(Json(version_dto(version)))
}

async fn workspace_usage(
    State(auth): State<AuthService>,
    cred: Credential,
    Path(path): Path<ScopePath>,
) -> Result<Json<WorkspaceUsageResponse>> {
    let scope = WorkspaceScope {
        organization_id: path.org,
        workspace_id: path.workspace.ok_or(FileError::NotFound)?,
    };
    let mut tx = auth.begin_read().await?;
    let (_, actor) = cred
        .caller(&auth)
        .authorize(&auth.authority, &mut tx, scope, WorkspaceAction::Read)
        .await?;
    let mut usage = files::workspace_usage(&mut tx, scope).await?;
    let limits = auth.authority.file_limits(&mut tx, path.org).await?;
    let authority = auth.authority.usage_limits(&mut tx, path.org).await?;
    let automation = auth.authority.automation_limits(&mut tx, scope).await?;
    (usage.chat_files_bytes, usage.chat_files_reserved_bytes) =
        crate::kanban::attachments::visible_chat_usage(
            &mut tx,
            auth.authority.authorizer(),
            scope.organization_id,
            Some(scope.workspace_id),
            actor,
            limits.chat_retention,
        )
        .await?;
    let (machines, agents): (i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM workspace_machines b
        JOIN machines m ON (m.organization_id, m.id) = (b.organization_id, b.machine_id)
        JOIN workspaces w ON (w.organization_id,w.id)=(b.organization_id,b.workspace_id)
        WHERE (b.organization_id, b.workspace_id) = ($1, $2) AND b.detached_at IS NULL AND w.status <> 'deleted'
          AND (m.ownership_mode = 'workspace_shared' OR EXISTS (
            SELECT 1 FROM machine_credentials c WHERE (c.organization_id, c.machine_id, c.credential_version) =
                 (m.organization_id, m.id, m.credential_version) AND c.revoked_at IS NULL) OR EXISTS (
            SELECT 1 FROM cloud_service_connections c WHERE (c.organization_id, c.machine_id) = (m.organization_id,m.id)
                AND c.disconnected_at IS NULL))),
        (SELECT count(*) FROM agents a JOIN workspaces w ON (w.organization_id,w.id)=(a.organization_id,a.workspace_id)
            WHERE (a.organization_id, a.workspace_id) = ($1, $2) AND a.removed_at IS NULL AND a.disabled_at IS NULL
              AND w.status <> 'deleted')")
        .bind(scope.organization_id).bind(scope.workspace_id).fetch_one(&mut *tx).await?;
    let (schedules, event_triggers) =
        automation_usage(&mut tx, scope.organization_id, Some(scope.workspace_id)).await?;
    tx.commit().await?;
    Ok(Json(WorkspaceUsageResponse {
        files: usage_dto(
            usage,
            limits,
            &authority,
            limits.space_files_workspace_bytes,
        ),
        machines,
        agents,
        schedules: ResourceUsage {
            used: schedules,
            limit: automation.max_active_schedules.map(i64::from),
        },
        event_triggers: ResourceUsage {
            used: event_triggers,
            limit: automation.max_active_event_triggers.map(i64::from),
        },
        min_schedule_interval_seconds: automation.min_schedule_interval_seconds,
        automation_run_retention_days: automation.automation_run_retention_days,
    }))
}

#[derive(Deserialize)]
struct UsageQuery {
    workspace_after: Option<Uuid>,
    member_after: Option<Uuid>,
    detail_limit: Option<u32>,
}

async fn organization_usage(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(org): Path<Uuid>,
    Query(query): Query<UsageQuery>,
) -> Result<Json<OrganizationUsageResponse>> {
    let mut tx = auth.begin_read().await?;
    let caller = auth.recheck_caller(&mut tx, &session).await?;
    auth.authority
        .authorizer()
        .organization(&mut tx, caller, org, OrgAction::ReadUsage)
        .await?;
    let limits = auth.authority.file_limits(&mut tx, org).await?;
    let authority = auth.authority.usage_limits(&mut tx, org).await?;
    let usage = files::organization_usage(
        &mut tx,
        auth.authority.authorizer(),
        org,
        files::FileActor::Account(caller.account_id),
        limits.chat_retention,
    )
    .await?;
    let (seats, workspaces): (i64, i64) = sqlx::query_as("SELECT
        (SELECT count(*) FROM organization_members WHERE organization_id = $1 AND active AND role <> 'viewer'),
        (SELECT count(*) FROM workspaces WHERE organization_id = $1 AND status <> 'deleted')")
        .bind(org).fetch_one(&mut *tx).await?;
    let machines = crate::authority::active_machines(&mut tx, org)
        .await
        .map_err(AuthError::from)?;
    let agents = crate::authority::active_agents(&mut tx, org)
        .await
        .map_err(AuthError::from)?;
    let (schedules, event_triggers) = automation_usage(&mut tx, org, None).await?;
    let space_file_drives = drive_usage(&mut tx, org, limits, usage, query).await?;
    tx.commit().await?;
    Ok(Json(OrganizationUsageResponse {
        files: usage_dto(
            usage,
            limits,
            &authority,
            limits.space_files_organization_bytes,
        ),
        space_file_drives,
        seats: ResourceUsage {
            used: seats,
            limit: authority.billable_seats,
        },
        workspaces: ResourceUsage {
            used: workspaces,
            limit: authority.workspaces,
        },
        machines: ResourceUsage {
            used: machines,
            limit: authority.max_machines,
        },
        agents: ResourceUsage {
            used: agents,
            limit: authority.max_agents,
        },
        schedules,
        event_triggers,
    }))
}

async fn drive_usage(
    db: &mut sqlx::PgConnection,
    org: Uuid,
    limits: FileLimits,
    totals: WorkspaceUsage,
    query: UsageQuery,
) -> Result<OrganizationSpaceFileDrives> {
    let limit = query.detail_limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(FileError::Invalid("usage detail limit"));
    }
    let (org_used, org_reserved, default): (i64, i64, Option<i64>) = sqlx::query_as(
        "SELECT u.org_drive_bytes,u.org_drive_reserved_bytes,o.default_personal_file_quota_bytes
         FROM organization_file_usage u JOIN organizations o ON o.id=u.organization_id WHERE o.id=$1",
    ).bind(org).fetch_one(&mut *db).await?;
    let (personal_used, personal_reserved): (i64,i64) = sqlx::query_as("SELECT coalesce(sum(personal_files_bytes),0)::bigint,
        coalesce(sum(personal_files_reserved_bytes),0)::bigint FROM organization_members WHERE organization_id=$1")
        .bind(org).fetch_one(&mut *db).await?;
    let mut workspaces: Vec<_> = sqlx::query_as::<_, (Uuid, i64, i64)>("SELECT w.id, coalesce(u.space_files_bytes,0), coalesce(u.space_files_reserved_bytes,0)
        FROM workspaces w LEFT JOIN workspace_usage u ON (u.organization_id,u.workspace_id)=(w.organization_id,w.id)
        WHERE w.organization_id=$1 AND w.status<>'deleted' AND ($2::uuid IS NULL OR w.id>$2) ORDER BY w.id LIMIT $3")
        .bind(org).bind(query.workspace_after).bind(i64::from(limit) + 1).fetch_all(&mut *db).await?
        .into_iter().map(|(workspace_id,used,reserved)| WorkspaceFileUsage { workspace_id, usage: storage_usage(used, reserved, limits.space_files_workspace_bytes, limits) }).collect();
    let mut members: Vec<_> = sqlx::query_as::<_, (Uuid, i64, i64, Option<i64>)>("SELECT account_id,personal_files_bytes,personal_files_reserved_bytes,personal_file_quota_bytes
        FROM organization_members WHERE organization_id=$1 AND active AND role<>'viewer' AND ($2::uuid IS NULL OR account_id>$2) ORDER BY account_id LIMIT $3")
        .bind(org).bind(query.member_after).bind(i64::from(limit) + 1).fetch_all(db).await?
        .into_iter().map(|(account_id,used,reserved,over)| PersonalFileUsage { account_id, usage: storage_usage(used, reserved, over.or(default), limits) }).collect();
    let next_workspace_after = page_after(&mut workspaces, limit, |row| row.workspace_id);
    let next_member_after = page_after(&mut members, limit, |row| row.account_id);
    Ok(OrganizationSpaceFileDrives {
        organization: storage_usage(
            org_used,
            org_reserved,
            limits.space_files_organization_bytes,
            limits,
        ),
        workspace: FileBytes {
            used: (totals.space_files_bytes - org_used)
                .saturating_sub(personal_used)
                .max(0),
            reserved: (totals.space_files_reserved_bytes - org_reserved)
                .saturating_sub(personal_reserved)
                .max(0),
        },
        personal: FileBytes {
            used: personal_used,
            reserved: personal_reserved,
        },
        external_bytes: limits.external_organization_bytes.max(0),
        default_personal_file_quota_bytes: default,
        workspaces,
        members,
        next_workspace_after,
        next_member_after,
    })
}

fn page_after<T>(rows: &mut Vec<T>, limit: u32, key: impl Fn(&T) -> Uuid) -> Option<Uuid> {
    if rows.len() <= limit as usize {
        return None;
    }
    rows.pop();
    rows.last().map(key)
}

fn storage_usage(used: i64, reserved: i64, limit: Option<i64>, limits: FileLimits) -> StorageUsage {
    StorageUsage {
        used,
        reserved,
        limit,
        max_file_size_bytes: limits.max_file_size_bytes,
    }
}

async fn personal_usage(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(org): Path<Uuid>,
) -> Result<Json<StorageUsage>> {
    let mut tx = auth.begin_read().await?;
    let caller = auth.recheck_caller(&mut tx, &session).await?;
    auth.authority
        .authorizer()
        .organization(&mut tx, caller, org, OrgAction::UsePersonalFiles)
        .await?;
    let limits = auth.authority.file_limits(&mut tx, org).await?;
    let (used, reserved, limit) = sqlx::query_as(
        "SELECT m.personal_files_bytes,m.personal_files_reserved_bytes,
        coalesce(m.personal_file_quota_bytes,o.default_personal_file_quota_bytes)
        FROM organization_members m JOIN organizations o ON o.id=m.organization_id
        WHERE (m.organization_id,m.account_id)=($1,$2)",
    )
    .bind(org)
    .bind(caller.account_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(storage_usage(used, reserved, limit, limits)))
}

async fn set_default_personal_quota(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(org): Path<Uuid>,
    Json(input): Json<SetPersonalFileQuota>,
) -> Result<StatusCode> {
    update_personal_quota(&auth, &session, org, None, input).await
}

async fn set_member_personal_quota(
    State(auth): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, account)): Path<(Uuid, Uuid)>,
    Json(input): Json<SetPersonalFileQuota>,
) -> Result<StatusCode> {
    update_personal_quota(&auth, &session, org, Some(account), input).await
}

async fn update_personal_quota(
    auth: &AuthService,
    session: &VerifiedSession,
    org: Uuid,
    owner: Option<Uuid>,
    input: SetPersonalFileQuota,
) -> Result<StatusCode> {
    if input.quota_bytes.is_some_and(|bytes| bytes < 0) {
        return Err(FileError::Invalid("personal file quota"));
    }
    let session = auth.verify_provider_session(session.clone()).await?;
    let mut tx = auth.begin().await?;
    let caller = auth.recheck_caller(&mut tx, &session).await?;
    crate::authority::lock_accounts(
        &mut tx,
        &[caller.account_id, owner.unwrap_or(caller.account_id)],
    )
    .await?;
    auth.authority.lock_org_exclusive(&mut tx, org).await?;
    let caller = auth.recheck_caller(&mut tx, &session).await?;
    auth.authority
        .authorizer()
        .organization(&mut tx, caller, org, OrgAction::ManageFileQuotas)
        .await?;
    if let Some(owner) = owner {
        let updated = sqlx::query(
            "UPDATE organization_members SET personal_file_quota_bytes=$3
            WHERE (organization_id,account_id)=($1,$2) AND active",
        )
        .bind(org)
        .bind(owner)
        .bind(input.quota_bytes)
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() != 1 {
            return Err(FileError::NotFound);
        }
    } else {
        sqlx::query("UPDATE organizations SET default_personal_file_quota_bytes=$2 WHERE id=$1")
            .bind(org)
            .bind(input.quota_bytes)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn automation_usage(
    db: &mut sqlx::PgConnection,
    org: Uuid,
    workspace: Option<Uuid>,
) -> Result<(i64, i64)> {
    Ok(sqlx::query_as("SELECT
        (SELECT count(*) FROM schedules s JOIN workspaces w ON (w.organization_id, w.id) = (s.organization_id, s.workspace_id)
         WHERE s.organization_id = $1 AND ($2::uuid IS NULL OR s.workspace_id = $2) AND s.state = 'active' AND w.status <> 'deleted'),
        (SELECT count(*) FROM event_triggers t JOIN workspaces w ON (w.organization_id, w.id) = (t.organization_id, t.workspace_id)
         WHERE t.organization_id = $1 AND ($2::uuid IS NULL OR t.workspace_id = $2) AND t.state = 'active' AND w.status <> 'deleted')")
        .bind(org).bind(workspace).fetch_one(db).await?)
}

async fn download(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    Extension(signer): Extension<DownloadSigner>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<ScopedQuery>,
) -> Result<Json<SpaceFileDownload>> {
    Ok(Json(
        space_download(
            &auth,
            &files,
            &signer,
            cred.caller(&auth),
            path.request(query)?,
            path.reference()?,
        )
        .await?,
    ))
}

async fn download_batch(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    Extension(signer): Extension<DownloadSigner>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<ScopedQuery>,
    Json(input): Json<SpaceFileDownloadBatchRequest>,
) -> Result<Json<SpaceFileDownloadBatch>> {
    let count = input.files.len();
    if !(1..=MAX_SPACE_FILE_DOWNLOAD_BATCH).contains(&count) {
        return Err(FileError::Invalid("Space File download batch length"));
    }
    let mut tx = auth.begin_read().await?;
    let (scope, actor) = files
        .authorize_download_batch(&mut tx, cred.caller(&auth), path.request(query)?)
        .await?;
    let versions = files::download_batch_versions(&mut tx, scope, &input.files).await?;
    tx.commit().await?;
    if count != 1
        && versions
            .iter()
            .any(|version| version.size_bytes > SPACE_FILE_MULTI_DOWNLOAD_MAX_BYTES)
    {
        return Err(FileError::Invalid(
            "Large Space Files require an individual ticket",
        ));
    }
    let bytes = versions
        .iter()
        .map(|version| version.size_bytes)
        .fold(0i64, i64::saturating_add);
    auth.limiter.space_download_batch(
        actor,
        u32::try_from(count).expect("bounded batch"),
        bytes,
    )?;
    let downloads = versions
        .into_iter()
        .map(|version| {
            sign_space_download(
                &files,
                &signer,
                scope,
                &version.canonical_path,
                version.version_id,
                &version.storage_key,
            )
        })
        .collect::<Result<_>>()?;
    auth.publish_usage(crate::UsageEvent::Egress {
        scope,
        pool: crate::StoragePool::SpaceFiles,
        bytes,
    })
    .await;
    Ok(Json(SpaceFileDownloadBatch { downloads }))
}

pub(crate) async fn space_download(
    auth: &AuthService,
    files: &SpaceFiles,
    signer: &DownloadSigner,
    caller: FileCaller<'_>,
    scope: impl Into<FileRequestScope> + Send,
    reference: VersionRef,
) -> Result<SpaceFileDownload> {
    let mut tx = auth.begin_read().await?;
    let (scope, account, _) = files.authorize_read(&mut tx, caller, scope.into()).await?;
    finish_space_download(auth, files, signer, tx, (scope, account), reference).await
}

pub(crate) async fn managed_space_download(
    auth: &AuthService,
    files: &SpaceFiles,
    signer: &DownloadSigner,
    caller: &crate::dispatch::ManagedToolCaller,
    scope: SpaceFileScope,
    delivery_id: Option<Uuid>,
    reference: VersionRef,
) -> Result<SpaceFileDownload> {
    let workspace = caller.scope();
    let mut tx = caller.begin_read(auth, workspace).await?;
    let reader =
        files::managed_read_namespace(&mut tx, caller, workspace.workspace_id, scope, delivery_id)
            .await?;
    finish_space_download(auth, files, signer, tx, reader, reference).await
}

async fn finish_space_download(
    auth: &AuthService,
    files: &SpaceFiles,
    signer: &DownloadSigner,
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    (scope, reader): (FileNamespace, Uuid),
    reference: VersionRef,
) -> Result<SpaceFileDownload> {
    let version = files::version_by_ref(&mut tx, scope, reference).await?;
    let path = PathLookup::Id(reference.path_id)
        .find(&mut tx, scope)
        .await?;
    tx.commit().await?;
    auth.limiter.check("file_download", reader, 120)?;

    let download = sign_space_download(
        files,
        signer,
        scope,
        &path.canonical_path,
        version.version_id,
        &version.storage_key,
    )?;
    auth.publish_usage(crate::UsageEvent::Egress {
        scope,
        pool: crate::StoragePool::SpaceFiles,
        bytes: version.size_bytes,
    })
    .await;
    Ok(download)
}

fn sign_space_download(
    files: &SpaceFiles,
    signer: &DownloadSigner,
    scope: FileNamespace,
    path: &str,
    version_id: Uuid,
    storage_key: &str,
) -> Result<SpaceFileDownload> {
    let disposition = attachment(path);
    let now = OffsetDateTime::now_utc();
    let target = files.object_store().issue_download(
        storage_key,
        DownloadOptions {
            ttl: DOWNLOAD_TTL,
            content_disposition: &disposition,
            preview: None,
        },
    )?;
    signer.response(target, scope, version_id, disposition, now, DOWNLOAD_TTL)
}

pub(crate) fn attachment(path: &str) -> String {
    let filename = path.rsplit('/').next().unwrap_or(path);
    let ascii: String = filename
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | ' ') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    format!(
        "attachment; filename=\"{ascii}\"; filename*=UTF-8''{}",
        utf8_percent_encode(filename, NON_ALPHANUMERIC)
    )
}

#[derive(Clone)]
pub(crate) struct DownloadSigner(Arc<hmac::Key>);

#[derive(Deserialize, Serialize)]
struct DownloadClaims {
    org: Uuid,
    workspace: Option<Uuid>,
    #[serde(default, skip_serializing_if = "is_workspace")]
    scope: SpaceFileScope,
    version: Uuid,
    storage_key: String,
    disposition: String,
    exp: i64,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // Serde skip predicate.
fn is_workspace(scope: &SpaceFileScope) -> bool {
    *scope == SpaceFileScope::Workspace
}

impl DownloadSigner {
    pub(crate) fn new(secret: &SecretValue) -> Self {
        let root = hmac::Key::new(hmac::HMAC_SHA256, secret.expose().as_bytes());
        let key = hmac::sign(&root, b"owlspace/file-download:v1:GET");
        Self(Arc::new(hmac::Key::new(hmac::HMAC_SHA256, key.as_ref())))
    }

    pub(crate) fn response(
        &self,
        target: DownloadTarget,
        scope: impl Into<FileNamespace>,
        id: Uuid,
        disposition: String,
        now: OffsetDateTime,
        ttl: Duration,
    ) -> Result<SpaceFileDownload> {
        let scope = scope.into();
        let (url, expires_at) = match target {
            DownloadTarget::Local { storage_key, ttl } => {
                let expires_at = OffsetDateTime::from_unix_timestamp((now + ttl).unix_timestamp())
                    .map_err(|_| AuthError::Internal)?;
                let token = self.issue(&DownloadClaims {
                    org: scope.organization_id,
                    workspace: scope.workspace_id(),
                    scope: scope.scope(),
                    version: id,
                    storage_key,
                    disposition,
                    exp: expires_at.unix_timestamp(),
                })?;
                (format!("/downloads/{token}"), expires_at)
            }
            DownloadTarget::S3(url) => (url.to_string(), now + ttl),
        };
        Ok(SpaceFileDownload {
            url,
            expires_at: timestamp(expires_at)?,
        })
    }

    fn issue(&self, claims: &DownloadClaims) -> super::Result<String> {
        let mut bytes = serde_json::to_vec(claims).map_err(|_| AuthError::Internal)?;
        let signature = hmac::sign(&self.0, &bytes);
        bytes.extend_from_slice(signature.as_ref());
        Ok(URL_SAFE_NO_PAD.encode(bytes))
    }

    fn verify(&self, token: &str, now: OffsetDateTime) -> super::Result<DownloadClaims> {
        if token.len() > 2300 {
            return Err(AuthError::Unauthorized);
        }
        let bytes = URL_SAFE_NO_PAD
            .decode(token)
            .map_err(|_| AuthError::Unauthorized)?;
        let len = bytes.len().checked_sub(32).ok_or(AuthError::Unauthorized)?;
        let (payload, signature) = bytes.split_at(len);
        hmac::verify(&self.0, payload, signature).map_err(|_| AuthError::Unauthorized)?;
        let claims: DownloadClaims =
            serde_json::from_slice(payload).map_err(|_| AuthError::Unauthorized)?;
        if claims.exp <= now.unix_timestamp() {
            return Err(AuthError::Unauthorized);
        }
        Ok(claims)
    }
}

async fn local_download(
    Extension(root): Extension<PathBuf>,
    Extension(signer): Extension<DownloadSigner>,
    Path(token): Path<String>,
    method: Method,
) -> Result<Response> {
    if method != Method::GET {
        return Err(FileError::NotFound);
    }
    let claims = signer.verify(&token, OffsetDateTime::now_utc())?;
    let file = open_local(&root, &claims.storage_key)
        .await
        .map_err(|error| match error {
            StoreError::Io(ref io) if io.kind() == io::ErrorKind::NotFound => FileError::NotFound,
            error => error.into(),
        })?;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static(DOWNLOAD_TYPE),
            ),
            (
                header::CONTENT_DISPOSITION,
                header_value(&claims.disposition)?,
            ),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
        ],
        Body::from_stream(ReaderStream::new(file)),
    )
        .into_response())
}

fn timestamp(value: OffsetDateTime) -> super::Result<String> {
    value.format(&Rfc3339).map_err(|_| AuthError::Internal)
}

fn header_value(value: &str) -> super::Result<HeaderValue> {
    HeaderValue::from_str(value).map_err(|_| AuthError::Internal)
}

fn path_dto(path: SpacePath) -> SpaceFilePath {
    SpaceFilePath {
        path_id: path.path_id,
        canonical_path: path.canonical_path,
        revision: path.revision,
        current_version_id: path.current_version_id,
    }
}

pub(crate) fn version_dto(version: SpaceVersion) -> SpaceFileVersion {
    SpaceFileVersion {
        path_id: version.path_id,
        version_id: version.version_id,
        size_bytes: version.size_bytes,
        sha256: version.sha256,
        content_type: version.content_type,
    }
}

fn usage_dto(
    usage: WorkspaceUsage,
    limits: FileLimits,
    authority: &AuthorityLimits,
    space_limit: Option<i64>,
) -> FileUsageResponse {
    FileUsageResponse {
        space_files: StorageUsage {
            used: usage.space_files_bytes,
            reserved: usage.space_files_reserved_bytes,
            limit: space_limit,
            max_file_size_bytes: limits.max_file_size_bytes,
        },
        chat_files: ChatFileUsage {
            used: usage.chat_files_bytes,
            reserved: usage.chat_files_reserved_bytes,
            limit: limits.chat_files_pool_bytes,
            max_file_size_bytes: limits.max_chat_file_size_bytes,
            attachment_cap: limits.chat_attachment_cap,
            retention_seconds: limits.chat_retention.map(time::Duration::whole_seconds),
        },
        replay_retention_days: authority.replay_retention_days,
        audit_retention_days: authority.audit_retention_days,
        manage_url: authority.manage_url.clone(),
    }
}

impl IntoResponse for FileError {
    fn into_response(self) -> Response {
        let conflict = match self {
            Self::Auth(error) => return error.into_response(),
            Self::Authority(error) => return AuthError::Authority(error).into_response(),
            Self::Invalid(_) | Self::Store(StoreError::UploadBody(_)) => {
                return AuthError::Invalid.into_response();
            }
            Self::NotFound => return AuthError::NotFound.into_response(),
            Self::DownloadBatchRateLimited { retry_after } => {
                let mut response = AuthError::RateLimited.into_response();
                response
                    .headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from(retry_after));
                return response;
            }
            Self::Revision { current } => SpaceFileConflict::RevisionConflict {
                current_revision: current,
            },
            Self::ChatThreadEpoch { current } => return super::channels::epoch_conflict(current),
            quota @ Self::Quota { .. } => {
                return super::quota_response(quota.quota_details().expect("quota details"));
            }
            Self::Referenced => SpaceFileConflict::FileReferenced,
            Self::IntentUnavailable => SpaceFileConflict::IntentUnavailable,
            Self::OperationConflict => SpaceFileConflict::OperationConflict,
            Self::Store(StoreError::Verification) => {
                return (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(serde_json::json!({ "code": "payload_verification_failed" })),
                )
                    .into_response();
            }
            Self::Store(StoreError::Status(reqwest::StatusCode::NOT_FOUND)) => {
                SpaceFileConflict::PayloadUnavailable
            }
            Self::Store(StoreError::Io(ref error)) if error.kind() == io::ErrorKind::NotFound => {
                SpaceFileConflict::PayloadUnavailable
            }
            error => {
                tracing::error!(%error, "Space Files HTTP operation failed");
                return AuthError::Internal.into_response();
            }
        };
        (StatusCode::CONFLICT, Json(conflict)).into_response()
    }
}
