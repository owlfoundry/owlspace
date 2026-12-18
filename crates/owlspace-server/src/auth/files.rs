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
    ChatFileUsage, CreateSpaceFileUpload, FileUsageResponse, OrganizationUsageResponse,
    ResourceUsage, SpaceFileConflict, SpaceFileDetails, SpaceFileDownload, SpaceFilePath,
    SpaceFileUploadIntent, SpaceFileUploadTarget, SpaceFileVersion, SpaceFilesResponse,
    StorageUsage, WorkspaceUsageResponse,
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
        self, FileCaller, FileError, FileLimits, PathLookup, SpaceFiles, SpacePath, SpaceVersion,
        Upload, UploadIntent, VersionRef, WorkspaceUsage, canonical_relative_path,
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
    if let Some(files) = files {
        let mut paths = Router::new()
            .route("/space-files", get(list))
            .route("/space-files/by-path", get(by_path))
            .route("/space-files/{path_id}", get(details).delete(remove))
            .route("/space-files/{path_id}/versions/{version_id}", get(version))
            .route(
                "/space-files/{path_id}/versions/{version_id}/download",
                post(download),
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
        workspace = workspace.merge(
            paths
                .layer(Extension(files.clone()))
                .layer(Extension(signer.clone())),
        );
    }
    let routes = Router::new().nest(WORKSPACE, workspace.layer(Extension(surface)));
    match surface {
        Surface::Browser => routes.route("/organizations/{org}/usage", get(organization_usage)),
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
    workspace: Uuid,
    path_id: Option<Uuid>,
    version_id: Option<Uuid>,
    intent_id: Option<Uuid>,
}

impl ScopePath {
    const fn scope(&self) -> WorkspaceScope {
        WorkspaceScope {
            organization_id: self.org,
            workspace_id: self.workspace,
        }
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

#[derive(Deserialize)]
struct ListQuery {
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
    let scope = path.scope();
    let (mut tx, cursor) = if let Credential::Browser(session) = &cred {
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
        (tx, Some(cursor))
    } else {
        let mut tx = auth.begin_read().await?;
        cred.caller(&auth)
            .authorize(&auth.authority, &mut tx, scope, WorkspaceAction::FileRead)
            .await?;
        (tx, None)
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
    path: String,
}

async fn by_path(
    State(auth): State<AuthService>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Query(query): Query<CanonicalQuery>,
) -> Result<Json<SpaceFileDetails>> {
    let canonical = canonical_relative_path(&query.path)?;
    lookup(
        &auth,
        &cred,
        path.scope(),
        PathLookup::Canonical(&canonical),
    )
    .await
}

async fn details(
    State(auth): State<AuthService>,
    cred: Credential,
    Path(path): Path<ScopePath>,
) -> Result<Json<SpaceFileDetails>> {
    lookup(&auth, &cred, path.scope(), PathLookup::Id(path.path_id()?)).await
}

async fn lookup(
    auth: &AuthService,
    cred: &Credential,
    scope: WorkspaceScope,
    lookup: PathLookup<'_>,
) -> Result<Json<SpaceFileDetails>> {
    let mut tx = auth.begin_read().await?;
    cred.caller(auth)
        .authorize(&auth.authority, &mut tx, scope, WorkspaceAction::FileRead)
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
            path.scope(),
            PathLookup::Id(path.path_id()?),
            query.expected_revision,
        )
        .await?;
    Ok(Json(path_dto(path)))
}

async fn version(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
) -> Result<Json<SpaceFileVersion>> {
    Ok(Json(version_dto(
        files
            .get_version(cred.caller(&auth), path.scope(), path.reference()?)
            .await?,
    )))
}

async fn create_upload(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
    Json(input): Json<CreateSpaceFileUpload>,
) -> Result<(StatusCode, Json<SpaceFileUploadIntent>)> {
    let intent = files
        .create_relative_upload(
            cred.caller(&auth),
            path.scope(),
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
            format!(
                "{}/organizations/{}/workspaces/{}/space-files/upload-intents/{id}/content",
                cred.surface().base(),
                path.org,
                path.workspace,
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
    body: Body,
) -> Result<StatusCode> {
    let stream = body.into_data_stream().map_err(io::Error::other);
    files
        .stage_upload(
            cred.caller(&auth),
            path.scope(),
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
) -> Result<StatusCode> {
    files
        .cancel_upload_intent(cred.caller(&auth), path.scope(), path.intent()?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn publish(
    State(auth): State<AuthService>,
    Extension(files): Extension<SpaceFiles>,
    cred: Credential,
    Path(path): Path<ScopePath>,
) -> Result<Json<SpaceFileVersion>> {
    Ok(Json(version_dto(
        files
            .publish_upload_intent(cred.caller(&auth), path.scope(), path.intent()?)
            .await?,
    )))
}

async fn workspace_usage(
    State(auth): State<AuthService>,
    cred: Credential,
    Path(path): Path<ScopePath>,
) -> Result<Json<WorkspaceUsageResponse>> {
    let scope = path.scope();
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
        JOIN machine_credentials c ON (c.organization_id, c.machine_id, c.credential_version) = (m.organization_id, m.id, m.credential_version)
        WHERE (b.organization_id, b.workspace_id) = ($1, $2) AND b.detached_at IS NULL AND c.revoked_at IS NULL),
        (SELECT count(*) FROM agents WHERE (organization_id, workspace_id) = ($1, $2) AND removed_at IS NULL)")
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

async fn organization_usage(
    State(auth): State<AuthService>,
    session: VerifiedSession,
    Path(org): Path<Uuid>,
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
    tx.commit().await?;
    Ok(Json(OrganizationUsageResponse {
        files: usage_dto(
            usage,
            limits,
            &authority,
            limits.space_files_organization_bytes,
        ),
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
) -> Result<Json<SpaceFileDownload>> {
    Ok(Json(
        space_download(
            &auth,
            &files,
            &signer,
            cred.caller(&auth),
            path.scope(),
            path.reference()?,
        )
        .await?,
    ))
}

pub(crate) async fn space_download(
    auth: &AuthService,
    files: &SpaceFiles,
    signer: &DownloadSigner,
    caller: FileCaller<'_>,
    scope: WorkspaceScope,
    reference: VersionRef,
) -> Result<SpaceFileDownload> {
    let mut tx = auth.begin_read().await?;
    let (account, _) = caller
        .authorize(&auth.authority, &mut tx, scope, WorkspaceAction::FileRead)
        .await?;
    let version = files::version_by_ref(&mut tx, scope, reference).await?;
    let path = PathLookup::Id(reference.path_id)
        .find(&mut tx, scope)
        .await?;
    tx.commit().await?;
    auth.limiter.check("file_download", account, 120)?;

    let disposition = attachment(&path.canonical_path);
    let now = OffsetDateTime::now_utc();
    let target = files.object_store().issue_download(
        &version.storage_key,
        DownloadOptions {
            ttl: DOWNLOAD_TTL,
            content_disposition: &disposition,
            preview: None,
        },
    )?;
    let download = signer.response(
        target,
        scope,
        version.version_id,
        disposition,
        now,
        DOWNLOAD_TTL,
    )?;
    auth.publish_usage(crate::UsageEvent::Egress {
        scope,
        pool: crate::StoragePool::SpaceFiles,
        bytes: version.size_bytes,
    })
    .await;
    Ok(download)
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
    workspace: Uuid,
    version: Uuid,
    storage_key: String,
    disposition: String,
    exp: i64,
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
        scope: WorkspaceScope,
        id: Uuid,
        disposition: String,
        now: OffsetDateTime,
        ttl: Duration,
    ) -> Result<SpaceFileDownload> {
        let (url, expires_at) = match target {
            DownloadTarget::Local { storage_key, ttl } => {
                let expires_at = OffsetDateTime::from_unix_timestamp((now + ttl).unix_timestamp())
                    .map_err(|_| AuthError::Internal)?;
                let token = self.issue(&DownloadClaims {
                    org: scope.organization_id,
                    workspace: scope.workspace_id,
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
            Self::Revision { current } => SpaceFileConflict::RevisionConflict {
                current_revision: current,
            },
            Self::ChatThreadEpoch { current } => return super::channels::epoch_conflict(current),
            quota @ Self::Quota { .. } => {
                return super::quota_response(quota.quota_details().expect("quota details"));
            }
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
