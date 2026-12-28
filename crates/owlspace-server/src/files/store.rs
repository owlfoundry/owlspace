//! Payload I/O. Callers reserve a fresh key in PostgreSQL before copying bytes to it.

use std::{
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures_util::{Stream, StreamExt as _};
use reqwest::{Client, Url, header};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
};
use uuid::Uuid;

pub(super) const MAX_SIGNED_TTL: Duration = Duration::from_mins(15);
pub(super) const COPY_TIMEOUT: Duration = Duration::from_secs(180);
const OBJECT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const DOWNLOAD_TYPE: &str = "application/octet-stream";
const CHECKSUM: &str = "x-amz-checksum-sha256";

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("invalid payload store configuration")]
    Configuration,
    #[error("upload body could not be read")]
    UploadBody(#[source] io::Error),
    #[error("invalid payload key")]
    Key,
    #[error("payload size or SHA-256 verification failed")]
    Verification,
    #[error("object-store request failed with status {0}")]
    Status(reqwest::StatusCode),
    #[error("object-store copy did not return a success result")]
    Copy,
    #[error("payload operation timed out")]
    Timeout,
    #[error("object-store transport failed")]
    Http(#[source] reqwest::Error),
    #[error("local payload I/O failed")]
    Io(#[from] io::Error),
}

impl From<reqwest::Error> for StoreError {
    fn from(error: reqwest::Error) -> Self {
        Self::Http(error.without_url())
    }
}

/// An owned payload store handle. S3 credentials stay in the service process.
#[derive(Clone)]
pub enum ObjectStore {
    Local(PathBuf),
    S3(Arc<S3Store>),
}

pub struct S3Store {
    bucket: Bucket,
    host: Option<String>,
    credentials: Credentials,
    client: Client,
}

/// Local uploads use the authorized Core upload transport; S3 uploads bypass Core.
#[derive(Clone)]
pub enum UploadTarget {
    Local,
    S3 {
        url: Url,
        content_length: i64,
        checksum_sha256: String,
    },
}

pub enum DownloadTarget {
    Local { storage_key: String, ttl: Duration },
    S3(Url),
}

#[derive(Clone, Copy)]
pub struct DownloadOptions<'a> {
    pub ttl: Duration,
    pub content_disposition: &'a str,
    pub preview: Option<Preview<'a>>,
}

/// An inline request can only be honored on a separate configured download origin.
#[derive(Clone, Copy)]
pub struct Preview<'a> {
    pub app_origin: &'a Url,
    pub content_type: &'a str,
}

#[derive(Debug)]
pub struct VerifiedBlob {
    pub storage_key: String,
    pub size_bytes: i64,
    pub sha256: String,
}

#[derive(Clone, Copy)]
pub(crate) enum DownloadOriginPolicy {
    Deployment,
    Embedded,
}

/// Session cookies are host-only; a port or path on the app hostname is not isolation.
pub(crate) fn validate_download_origin(
    endpoint: &Url,
    app_origin: &str,
    policy: DownloadOriginPolicy,
) -> Result<(), StoreError> {
    use url::Host;

    let app = Url::parse(app_origin).map_err(|_| StoreError::Configuration)?;
    let app_host = app.host_str().ok_or(StoreError::Configuration)?;
    let storage_host = endpoint.host_str().ok_or(StoreError::Configuration)?;
    if !matches!(app.scheme(), "http" | "https")
        || !matches!(endpoint.scheme(), "http" | "https")
        || !isolated_host(storage_host, app_host)
    {
        return Err(StoreError::Configuration);
    }
    if app.scheme() == "http" {
        return Ok(());
    }

    let loopback = match endpoint.host().ok_or(StoreError::Configuration)? {
        Host::Domain(domain) => {
            let domain = domain.trim_end_matches('.');
            domain == "localhost" || domain.ends_with(".localhost")
        }
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => {
            ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|ip| ip.is_loopback())
        }
    };
    match policy {
        DownloadOriginPolicy::Deployment if !loopback && endpoint.scheme() == "https" => Ok(()),
        // Programmatic builders can use in-process mock stores with an HTTPS app origin.
        DownloadOriginPolicy::Embedded if loopback || endpoint.scheme() == "https" => Ok(()),
        _ => Err(StoreError::Configuration),
    }
}

impl ObjectStore {
    pub(super) const fn is_local(&self) -> bool {
        matches!(self, Self::Local(_))
    }

    /// Configure an S3-compatible path-style endpoint and its pre-existing private bucket.
    pub fn s3(
        endpoint: Url,
        bucket: String,
        region: String,
        key: String,
        secret: String,
    ) -> Result<Self, StoreError> {
        let host = endpoint.host_str().map(str::to_owned);
        let bucket = Bucket::new(endpoint, UrlStyle::Path, bucket, region)
            .map_err(|_| StoreError::Configuration)?;
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(OBJECT_REQUEST_TIMEOUT)
            .build()?;
        Ok(Self::S3(Arc::new(S3Store {
            bucket,
            host,
            credentials: Credentials::new(key, secret),
            client,
        })))
    }

    /// Sign only the authorized staging key, digest, length, and remaining lifetime.
    pub fn stage_upload(
        &self,
        key: &str,
        size: i64,
        digest: &str,
        ttl: Duration,
    ) -> Result<UploadTarget, StoreError> {
        validate_key(key)?;
        let checksum_sha256 = checksum(digest)?;
        if size < 0 {
            return Err(StoreError::Verification);
        }
        match self {
            Self::Local(_) => Ok(UploadTarget::Local),
            Self::S3(s3) => {
                let mut action = s3.bucket.put_object(Some(&s3.credentials), key);
                action
                    .headers_mut()
                    .insert("content-length", size.to_string());
                action
                    .headers_mut()
                    .insert(CHECKSUM, checksum_sha256.as_str());
                Ok(UploadTarget::S3 {
                    url: action.sign(ttl.min(MAX_SIGNED_TTL)),
                    content_length: size,
                    checksum_sha256,
                })
            }
        }
    }

    /// Copy to a fresh key and verify the copy. Success never relies on an `ETag`.
    pub async fn seal_copy(
        &self,
        stage: &str,
        candidate: &str,
        size: i64,
        digest: &str,
    ) -> Result<VerifiedBlob, StoreError> {
        self.seal_copy_guarded(stage, candidate, size, digest, None)
            .await
    }

    pub(super) async fn seal_copy_guarded(
        &self,
        stage: &str,
        candidate: &str,
        size: i64,
        digest: &str,
        writers: Option<CopyWriters>,
    ) -> Result<VerifiedBlob, StoreError> {
        validate_key(stage)?;
        validate_key(candidate)?;
        let expected = checksum(digest)?;
        if stage == candidate || candidate.starts_with("stage-") || size < 0 {
            return Err(StoreError::Verification);
        }
        match self {
            Self::Local(root) => {
                let (root, stage, candidate, digest) = (
                    root.clone(),
                    stage.to_owned(),
                    candidate.to_owned(),
                    digest.to_owned(),
                );
                wait_local_copy(COPY_TIMEOUT, writers, move || {
                    local_copy(&root, &stage, &candidate, size, &digest)
                })
                .await?;
            }
            Self::S3(s3) => {
                tokio::time::timeout(COPY_TIMEOUT, s3.copy(stage, candidate, size, &expected))
                    .await
                    .map_err(|_| StoreError::Timeout)??;
            }
        }
        Ok(VerifiedBlob {
            storage_key: candidate.to_owned(),
            size_bytes: size,
            sha256: digest.to_owned(),
        })
    }

    pub(crate) fn supports_preview(&self, app_origin: &Url, content_type: &str) -> bool {
        inline_media(content_type)
            && matches!(self, Self::S3(s3) if s3.host.as_deref().zip(app_origin.host_str())
                .is_some_and(|(storage, app)| isolated_host(storage, app)))
    }

    /// Sign a short-lived GET after Core authorizes the current reference.
    pub fn issue_download(
        &self,
        key: &str,
        options: DownloadOptions<'_>,
    ) -> Result<DownloadTarget, StoreError> {
        validate_key(key)?;
        let ttl = options.ttl.min(MAX_SIGNED_TTL);
        Ok(match self {
            Self::Local(_) => DownloadTarget::Local {
                storage_key: key.to_owned(),
                ttl,
            },
            Self::S3(s3) => {
                let mut action = s3.bucket.get_object(Some(&s3.credentials), key);
                let (disposition, content_type) = options
                    .preview
                    .filter(|preview| {
                        self.supports_preview(preview.app_origin, preview.content_type)
                    })
                    .map_or((options.content_disposition, DOWNLOAD_TYPE), |preview| {
                        ("inline", preview.content_type)
                    });
                action
                    .query_mut()
                    .insert("response-content-disposition", disposition);
                action
                    .query_mut()
                    .insert("response-content-type", content_type);
                action
                    .query_mut()
                    .insert("response-cache-control", "no-store");
                DownloadTarget::S3(action.sign(ttl))
            }
        })
    }

    /// Read an immutable object up to `limit` bytes. A larger payload yields `Ok(None)`.
    /// The trusted caller authorizes and pins the version before accessing its opaque key.
    ///
    /// # Errors
    /// Rejects invalid keys and storage, transport, or timeout errors.
    pub async fn read_bounded(
        &self,
        key: &str,
        limit: usize,
    ) -> Result<Option<Vec<u8>>, StoreError> {
        validate_key(key)?;
        tokio::time::timeout(OBJECT_REQUEST_TIMEOUT, async {
            let mut bytes = Vec::new();
            match self {
                Self::Local(root) => {
                    open_local(root, key)
                        .await?
                        .take((limit as u64).saturating_add(1))
                        .read_to_end(&mut bytes)
                        .await?;
                }
                Self::S3(s3) => {
                    let action = s3.bucket.get_object(Some(&s3.credentials), key);
                    let response = s3
                        .client
                        .get(action.sign(OBJECT_REQUEST_TIMEOUT))
                        .send()
                        .await?;
                    require_success(&response)?;
                    let mut stream = response.bytes_stream();
                    while let Some(chunk) = stream.next().await {
                        let chunk = chunk?;
                        if chunk.len() > limit - bytes.len() {
                            return Ok(None);
                        }
                        bytes.extend_from_slice(&chunk);
                    }
                }
            }
            Ok((bytes.len() <= limit).then_some(bytes))
        })
        .await
        .map_err(|_| StoreError::Timeout)?
    }

    /// Delete one opaque key. A missing object is already collected.
    pub async fn delete(&self, key: &str) -> Result<(), StoreError> {
        validate_key(key)?;
        match self {
            Self::Local(root) => {
                if key.starts_with("stage-") {
                    // Remove temp link sources before the final stage name. A late link cannot
                    // recreate the stage after the deletion pass has finished.
                    match fs::remove_dir_all(local_stage_dir(root, key)).await {
                        Ok(()) => (),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                        Err(error) => return Err(error.into()),
                    }
                }
                remove_local(root, key).await?;
                remove_local(root, &format!(".{key}.copy")).await
            }
            Self::S3(s3) => {
                let action = s3.bucket.delete_object(Some(&s3.credentials), key);
                let response = s3
                    .client
                    .delete(action.sign(OBJECT_REQUEST_TIMEOUT))
                    .send()
                    .await?;
                if response.status() == reqwest::StatusCode::NOT_FOUND {
                    return Ok(());
                }
                require_success(&response)
            }
        }
    }
}

fn inline_media(content_type: &str) -> bool {
    matches!(
        content_type,
        "image/png"
            | "image/jpeg"
            | "image/gif"
            | "image/webp"
            | "image/avif"
            | "audio/mpeg"
            | "audio/ogg"
            | "audio/wav"
            | "audio/webm"
            | "audio/mp4"
            | "video/mp4"
            | "video/webm"
            | "video/ogg"
    )
}

pub(crate) async fn open_local(root: &Path, key: &str) -> Result<fs::File, StoreError> {
    validate_key(key)?;
    Ok(fs::File::open(root.join(key)).await?)
}

fn local_stage_dir(root: &Path, key: &str) -> PathBuf {
    root.join(format!(".{key}.upload"))
}

#[derive(Clone, Default)]
pub(super) struct LocalWriters(std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>);

pub(super) struct LocalWriter {
    writers: LocalWriters,
    key: String,
}

pub(super) type CopyWriters = (Option<LocalWriter>, LocalWriter);

impl LocalWriters {
    pub(super) fn try_claim(&self, key: &str) -> Option<LocalWriter> {
        self.0
            .lock()
            .expect("local payload writers")
            .insert(key.to_owned())
            .then(|| LocalWriter {
                writers: self.clone(),
                key: key.to_owned(),
            })
    }
}

impl Drop for LocalWriter {
    fn drop(&mut self) {
        self.writers
            .0
            .lock()
            .expect("local payload writers")
            .remove(&self.key);
    }
}

/// Unique temp files share a staging-key directory so GC can recover after a process dies.
pub(super) struct LocalStage(PathBuf);

impl LocalStage {
    pub(super) fn create(root: &Path, key: &str) -> Result<(Self, fs::File), StoreError> {
        validate_key(key)?;
        let dir = local_stage_dir(root, key);
        std::fs::create_dir_all(&dir)?;
        let temp = dir.join(Uuid::new_v4().to_string());
        let output = std::fs::File::create_new(&temp)?;
        Ok((Self(temp), fs::File::from_std(output)))
    }

    pub(super) async fn install(self, root: &Path, key: &str) -> Result<(), StoreError> {
        validate_key(key)?;
        std::fs::hard_link(&self.0, root.join(key))?;
        sync_dir(root).await
    }
}

impl Drop for LocalStage {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(super) async fn stream_upload(
    mut output: fs::File,
    mut body: impl Stream<Item = io::Result<impl AsRef<[u8]>>> + Unpin,
    size: i64,
    digest: &str,
) -> Result<(), StoreError> {
    let mut remaining = size;
    let mut hash = Sha256::new();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(StoreError::UploadBody)?;
        let chunk = chunk.as_ref();
        remaining -= i64::try_from(chunk.len()).map_err(|_| StoreError::Verification)?;
        if remaining < 0 {
            return Err(StoreError::Verification);
        }
        hash.update(chunk);
        output.write_all(chunk).await?;
    }
    if remaining != 0 || hex::encode(hash.finalize()) != digest {
        return Err(StoreError::Verification);
    }
    output.sync_all().await?;
    Ok(())
}

impl S3Store {
    async fn copy(
        &self,
        stage: &str,
        candidate: &str,
        size: i64,
        expected: &str,
    ) -> Result<(), StoreError> {
        let source = format!("/{}/{stage}", self.bucket.name());
        let mut action = self.bucket.put_object(Some(&self.credentials), candidate);
        action
            .headers_mut()
            .insert("x-amz-copy-source", source.as_str());
        action
            .headers_mut()
            .insert("x-amz-metadata-directive", "REPLACE");
        action.headers_mut().insert("content-type", DOWNLOAD_TYPE);
        // Preserve the source checksum. R2 does not support requesting an algorithm on CopyObject.
        let mut response = self
            .client
            .put(action.sign(COPY_TIMEOUT))
            .timeout(COPY_TIMEOUT)
            .header("x-amz-copy-source", source)
            .header("x-amz-metadata-directive", "REPLACE")
            .header(header::CONTENT_TYPE, DOWNLOAD_TYPE)
            .send()
            .await?;
        require_success(&response)?;
        // CopyObject can report errors inside a 200 response. Require the success envelope.
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if body.len() + chunk.len() > 16 * 1024 {
                return Err(StoreError::Copy);
            }
            body.extend_from_slice(&chunk);
        }
        let body = std::str::from_utf8(&body)
            .map_err(|_| StoreError::Copy)?
            .trim();
        let body = if body.starts_with("<?xml ") {
            body.split_once("?>").ok_or(StoreError::Copy)?.1.trim()
        } else {
            body
        };
        if !(body.starts_with("<CopyObjectResult>") || body.starts_with("<CopyObjectResult "))
            || !body.ends_with("</CopyObjectResult>")
            || body.contains("<Error")
        {
            return Err(StoreError::Copy);
        }

        let mut head = self.bucket.head_object(Some(&self.credentials), candidate);
        head.headers_mut().insert("x-amz-checksum-mode", "ENABLED");
        let response = self
            .client
            .head(head.sign(COPY_TIMEOUT))
            .header("x-amz-checksum-mode", "ENABLED")
            .send()
            .await?;
        require_success(&response)?;
        let headers = response.headers();
        let actual_length = headers
            .get(header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse().ok());
        let actual_digest = headers.get(CHECKSUM).and_then(|value| value.to_str().ok());
        if actual_length == Some(size) && actual_digest == Some(expected) {
            Ok(())
        } else {
            Err(StoreError::Verification)
        }
    }
}

fn require_success(response: &reqwest::Response) -> Result<(), StoreError> {
    if response.status().is_success() {
        Ok(())
    } else {
        Err(StoreError::Status(response.status()))
    }
}

async fn remove_local(root: &Path, key: &str) -> Result<(), StoreError> {
    match fs::remove_file(root.join(key)).await {
        Ok(()) => (),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.into()),
    }
    // Retry the directory sync even when an earlier attempt already unlinked the file.
    sync_dir(root).await
}

async fn sync_dir(root: &Path) -> Result<(), StoreError> {
    #[cfg(unix)]
    fs::File::open(root).await?.sync_all().await?;
    #[cfg(not(unix))]
    let _ = root;
    Ok(())
}

fn validate_key(key: &str) -> Result<(), StoreError> {
    let id_key = key.strip_prefix("stage-").unwrap_or(key);
    Uuid::parse_str(id_key)
        .ok()
        .filter(|id| id.to_string() == id_key)
        .map(|_| ())
        .ok_or(StoreError::Key)
}

fn checksum(digest: &str) -> Result<String, StoreError> {
    let mut bytes = [0; 32];
    hex::decode_to_slice(digest, &mut bytes).map_err(|_| StoreError::Verification)?;
    Ok(STANDARD.encode(bytes))
}

async fn wait_local_copy(
    timeout: Duration,
    writers: Option<CopyWriters>,
    copy: impl FnOnce() -> Result<(), StoreError> + Send + 'static,
) -> Result<(), StoreError> {
    // The caller can stop waiting, but GC must stay fenced until the disk worker exits.
    let worker = tokio::task::spawn_blocking(move || {
        let _writers = writers;
        copy()
    });
    tokio::time::timeout(timeout, worker)
        .await
        .map_err(|_| StoreError::Timeout)?
        .map_err(|_| StoreError::Timeout)?
}

fn local_copy(
    root: &Path,
    stage: &str,
    candidate: &str,
    size: i64,
    expected: &str,
) -> Result<(), StoreError> {
    let mut source = std::fs::File::open(root.join(stage))?;
    // Use the reserved candidate key for the temporary path too; GC can clean it after a crash.
    let temp = root.join(format!(".{candidate}.copy"));
    let mut output = std::fs::File::create_new(&temp)?;
    let result = (|| {
        let mut count = 0_i64;
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let read = source.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            count += i64::try_from(read).map_err(|_| StoreError::Verification)?;
            if count > size {
                return Err(StoreError::Verification);
            }
            hash.update(&buffer[..read]);
            output.write_all(&buffer[..read])?;
        }
        if count != size || hex::encode(hash.finalize()) != expected {
            return Err(StoreError::Verification);
        }
        output.sync_all()?;
        std::fs::hard_link(&temp, root.join(candidate))?;
        // File contents and the final directory entry must survive before SQL publication.
        #[cfg(unix)]
        std::fs::File::open(root)?.sync_all()?;
        Ok(())
    })();
    drop(output);
    let _ = std::fs::remove_file(temp);
    result
}

fn isolated_host(storage: &str, app: &str) -> bool {
    !storage
        .trim_end_matches('.')
        .eq_ignore_ascii_case(app.trim_end_matches('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn local_copy_timeout_keeps_writers_until_disk_completion() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().to_owned();
        let stage = format!("stage-{}", Uuid::new_v4());
        let candidate = Uuid::new_v4().to_string();
        std::fs::write(path.join(&stage), b"payload").unwrap();
        let writers = LocalWriters::default();
        let keys = (
            Some(writers.try_claim(&stage).unwrap()),
            writers.try_claim(&candidate).unwrap(),
        );
        let (release, delayed) = tokio::sync::oneshot::channel();
        let copy_stage = stage.clone();
        let copy_candidate = candidate.clone();
        let result = wait_local_copy(Duration::ZERO, Some(keys), move || {
            delayed.blocking_recv().unwrap();
            local_copy(
                &path,
                &copy_stage,
                &copy_candidate,
                7,
                &hex::encode(Sha256::digest(b"payload")),
            )
        })
        .await;
        assert!(matches!(result, Err(StoreError::Timeout)));
        assert!(writers.try_claim(&stage).is_none());
        assert!(writers.try_claim(&candidate).is_none());
        assert!(!root.path().join(&candidate).exists());

        release.send(()).unwrap();
        let _collector = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(guard) = writers.try_claim(&candidate) {
                    break guard;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the disk worker released the candidate guard");
        assert_eq!(
            std::fs::read(root.path().join(&candidate)).unwrap(),
            b"payload"
        );
        let store = ObjectStore::Local(root.path().to_owned());
        store.delete(&candidate).await.unwrap();
        assert!(!root.path().join(&candidate).exists());
    }
}
