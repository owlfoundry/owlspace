//! Authorize downloads and issue short-lived links for local or S3 payloads.

use std::{io, path::PathBuf, sync::Arc, time::Duration};

use axum::{
    Extension, Router,
    body::Body,
    extract::Path,
    http::{HeaderValue, Method, header},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use owlspace_types::files::{SpaceFileDownload, SpaceFileScope};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use ring::hmac;
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService},
    config::SecretValue,
};

use super::{
    FileCaller, FileError, FileNamespace, FileRequestScope, PathLookup, Result, SpaceFiles,
    VersionRef,
    store::{DOWNLOAD_TYPE, DownloadOptions, DownloadTarget, ObjectStore, StoreError, open_local},
};

pub(crate) const DOWNLOAD_TTL: Duration = Duration::from_secs(60);

pub(crate) fn local_downloads(files: &SpaceFiles, signer: DownloadSigner) -> Router<AuthService> {
    match files.object_store() {
        ObjectStore::Local(root) => Router::new()
            .route("/downloads/{token}", get(local_download))
            .layer(Extension(root.clone()))
            .layer(Extension(signer)),
        ObjectStore::S3(_) => Router::new(),
    }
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
        super::managed_read_namespace(&mut tx, caller, workspace.workspace_id, scope, delivery_id)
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
    let version = super::version_by_ref(&mut tx, scope, reference).await?;
    let path = PathLookup::Id(reference.path_id)
        .find(&mut tx, scope)
        .await?;
    tx.commit().await?;
    auth.state.limiter.check("file_download", reader, 120)?;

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

pub(super) fn sign_space_download(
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

    fn issue(&self, claims: &DownloadClaims) -> crate::auth::Result<String> {
        let mut bytes = serde_json::to_vec(claims).map_err(|_| AuthError::Internal)?;
        let signature = hmac::sign(&self.0, &bytes);
        bytes.extend_from_slice(signature.as_ref());
        Ok(URL_SAFE_NO_PAD.encode(bytes))
    }

    fn verify(&self, token: &str, now: OffsetDateTime) -> crate::auth::Result<DownloadClaims> {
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

pub(super) fn timestamp(value: OffsetDateTime) -> crate::auth::Result<String> {
    value.format(&Rfc3339).map_err(|_| AuthError::Internal)
}

pub(super) fn header_value(value: &str) -> crate::auth::Result<HeaderValue> {
    HeaderValue::from_str(value).map_err(|_| AuthError::Internal)
}
