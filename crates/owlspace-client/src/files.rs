use std::{
    fmt,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

use owlspace_types::{
    channels::{CreateMessageUpload, MessageUploadTarget},
    files::{
        CreateSpaceFileUpload, PromoteSpaceFile, SpaceFileDetails, SpaceFileDownload,
        SpaceFilePath, SpaceFileScope, SpaceFileUploadIntent, SpaceFileUploadTarget,
        SpaceFileVersion, SpaceFilesResponse, WorkspaceUsageResponse,
    },
    kanban::CreateCommentUpload,
};
use reqwest::{Body, Method, header::CONTENT_LENGTH};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
};
use tokio_util::io::ReaderStream;
use url::Url;
use uuid::Uuid;

use crate::{
    ClientError, WorkspaceClient,
    error::Surface,
    kanban::card_segment,
    transport::{empty, endpoint, is_safe_http, send},
};

#[derive(Clone, Debug, Default, Serialize)]
pub struct SpaceFileList<'a> {
    pub prefix: Option<&'a str>,
    pub after: Option<&'a str>,
}

/// The drive selected within this client's Workspace credential entry point.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct SpaceFileSelection {
    #[serde(skip_serializing_if = "is_workspace")]
    pub scope: SpaceFileScope,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery_id: Option<Uuid>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // Serde skip predicate.
fn is_workspace(scope: &SpaceFileScope) -> bool {
    *scope == SpaceFileScope::Workspace
}

impl SpaceFileSelection {
    fn expected_query(self) -> Option<String> {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        if !is_workspace(&self.scope) {
            query.append_pair("scope", self.scope.as_str());
        }
        if let Some(delivery) = self.delivery_id {
            query.append_pair("delivery_id", &delivery.to_string());
        }
        let query = query.finish();
        (!query.is_empty()).then_some(query)
    }
}

/// Caller-controlled upload preconditions. Size and SHA-256 come from the streamed local file.
pub struct SpaceFileUpload<'a> {
    pub path: &'a str,
    pub expected_revision: i64,
    pub operation_id: &'a str,
    pub content_type: &'a str,
}

/// Caller-controlled Chat File intent and its owner revision or thread fence.
pub struct ChatFileUpload<'a> {
    pub target: ChatUploadTarget<'a>,
    pub idempotency_key: &'a str,
    pub operation_id: &'a str,
    pub content_type: &'a str,
}

pub enum ChatUploadTarget<'a> {
    Comment {
        card: &'a str,
        comment_id: Option<Uuid>,
        expected_revision: i64,
    },
    Message {
        channel: Uuid,
        target: MessageUploadTarget,
    },
}

/// Reference to consume in a subsequent message or comment write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UploadedAttachment {
    pub intent_id: Uuid,
}

/// Upload intent whose transfer URL is omitted from diagnostics.
#[derive(Deserialize)]
#[serde(transparent)]
pub struct UploadIntent(SpaceFileUploadIntent);

impl UploadIntent {
    #[must_use]
    pub fn id(&self) -> Uuid {
        self.0.intent_id
    }

    #[must_use]
    pub fn expires_at(&self) -> &str {
        &self.0.expires_at
    }
}

impl fmt::Debug for UploadIntent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UploadIntent")
            .field("id", &self.id())
            .finish_non_exhaustive()
    }
}

/// A short-lived cookieless GET capability. Its URL is omitted from diagnostics.
#[derive(Deserialize)]
#[serde(transparent)]
pub struct DownloadCapability(SpaceFileDownload);

impl DownloadCapability {
    #[must_use]
    pub fn expires_at(&self) -> &str {
        &self.0.expires_at
    }
}

impl fmt::Debug for DownloadCapability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DownloadCapability").finish_non_exhaustive()
    }
}

struct FileHash {
    size: i64,
    sha256: String,
}

async fn hash_file(file: &mut File) -> Result<FileHash, ClientError> {
    let mut hasher = Sha256::new();
    let mut size = 0i64;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let bytes = file.read(&mut buffer).await?;
        if bytes == 0 {
            break;
        }
        size = size
            .checked_add(i64::try_from(bytes).map_err(|_| ClientError::FileIntegrity)?)
            .ok_or(ClientError::FileIntegrity)?;
        hasher.update(&buffer[..bytes]);
    }
    Ok(FileHash {
        size,
        sha256: hex::encode(hasher.finalize()),
    })
}

struct UploadSource {
    file: File,
    hash: FileHash,
}

impl UploadSource {
    async fn open(path: &Path) -> Result<Self, ClientError> {
        if !tokio::fs::metadata(path).await?.is_file() {
            return Err(ClientError::FileIo(ErrorKind::InvalidInput));
        }
        let mut file = File::open(path).await?;
        let hash = hash_file(&mut file).await?;
        file.rewind().await?;
        Ok(Self { file, hash })
    }
}

impl<C> WorkspaceClient<C> {
    /// # Errors
    /// Returns a request or protocol failure. Reconcile uncertain writes before retrying.
    pub async fn list_space_files(
        &self,
        query: &SpaceFileList<'_>,
    ) -> Result<SpaceFilesResponse, ClientError> {
        self.list_space_files_scoped(SpaceFileSelection::default(), query)
            .await
    }

    endpoint!(
        list_space_files_scoped(
            selection: SpaceFileSelection,
            query: &SpaceFileList<'_>,
        ) -> SpaceFilesResponse,
        General,
        json,
        GET,
        "/space-files",
        query(query),
        query(&selection)
    );
    /// # Errors
    /// Returns a request or protocol failure. Reconcile uncertain writes before retrying.
    pub async fn get_space_file_by_path(
        &self,
        path: &str,
    ) -> Result<SpaceFileDetails, ClientError> {
        self.get_space_file_by_path_scoped(SpaceFileSelection::default(), path)
            .await
    }

    endpoint!(
        get_space_file_by_path_scoped(
            selection: SpaceFileSelection,
            path: &str,
        ) -> SpaceFileDetails,
        General,
        json,
        GET,
        "/space-files/by-path",
        query(&[("path", path)]),
        query(&selection)
    );
    /// # Errors
    /// Returns a request or protocol failure. Reconcile uncertain writes before retrying.
    pub async fn get_space_file(&self, path_id: Uuid) -> Result<SpaceFileDetails, ClientError> {
        self.get_space_file_scoped(SpaceFileSelection::default(), path_id)
            .await
    }

    endpoint!(
        get_space_file_scoped(selection: SpaceFileSelection, path_id: Uuid) -> SpaceFileDetails,
        General,
        json,
        GET,
        format!("/space-files/{path_id}"),
        query(&selection)
    );
    /// # Errors
    /// Returns a request or protocol failure. Reconcile uncertain writes before retrying.
    pub async fn get_space_file_version(
        &self,
        path_id: Uuid,
        version_id: Uuid,
    ) -> Result<SpaceFileVersion, ClientError> {
        self.get_space_file_version_scoped(SpaceFileSelection::default(), path_id, version_id)
            .await
    }

    endpoint!(
        get_space_file_version_scoped(
            selection: SpaceFileSelection,
            path_id: Uuid,
            version_id: Uuid,
        ) -> SpaceFileVersion,
        General,
        json,
        GET,
        format!("/space-files/{path_id}/versions/{version_id}"),
        query(&selection)
    );
    /// # Errors
    /// Returns a request or protocol failure. Reconcile uncertain writes before retrying.
    pub async fn delete_space_file(
        &self,
        path_id: Uuid,
        expected_revision: i64,
    ) -> Result<SpaceFilePath, ClientError> {
        self.delete_space_file_scoped(SpaceFileSelection::default(), path_id, expected_revision)
            .await
    }

    endpoint!(
        delete_space_file_scoped(
            selection: SpaceFileSelection,
            path_id: Uuid,
            expected_revision: i64,
        ) -> SpaceFilePath,
        General,
        json,
        DELETE,
        format!("/space-files/{path_id}"),
        query(&[("expected_revision", expected_revision)]),
        query(&selection)
    );
    endpoint!(
        promote_space_file(
            selection: SpaceFileSelection,
            path_id: Uuid,
            version_id: Uuid,
            request: &PromoteSpaceFile,
        ) -> SpaceFileVersion,
        General,
        json,
        POST,
        format!("/space-files/{path_id}/versions/{version_id}/promote"),
        query(&selection),
        json(request)
    );
    endpoint!(workspace_usage() -> WorkspaceUsageResponse, General, json, GET, "/usage");
    /// # Errors
    /// Returns a request or protocol failure. Reconcile uncertain writes before retrying.
    pub async fn issue_space_file_download(
        &self,
        path_id: Uuid,
        version_id: Uuid,
    ) -> Result<DownloadCapability, ClientError> {
        self.issue_space_file_download_scoped(SpaceFileSelection::default(), path_id, version_id)
            .await
    }

    endpoint!(
        issue_space_file_download_scoped(
            selection: SpaceFileSelection,
            path_id: Uuid,
            version_id: Uuid,
        ) -> DownloadCapability,
        General,
        json,
        POST,
        format!("/space-files/{path_id}/versions/{version_id}/download"),
        query(&selection)
    );
    /// # Errors
    /// Returns a request or protocol failure. Reconcile uncertain writes before retrying.
    pub async fn create_space_file_upload(
        &self,
        request: &CreateSpaceFileUpload,
    ) -> Result<UploadIntent, ClientError> {
        self.create_space_file_upload_scoped(SpaceFileSelection::default(), request)
            .await
    }

    endpoint!(
        create_space_file_upload_scoped(
            selection: SpaceFileSelection,
            request: &CreateSpaceFileUpload,
        ) -> UploadIntent,
        General,
        json,
        POST,
        "/space-files/upload-intents",
        json(request),
        query(&selection)
    );
    /// # Errors
    /// Returns a request or protocol failure. Reconcile uncertain writes before retrying.
    pub async fn cancel_space_file_upload(&self, intent_id: Uuid) -> Result<(), ClientError> {
        self.cancel_space_file_upload_scoped(SpaceFileSelection::default(), intent_id)
            .await
    }

    endpoint!(
        cancel_space_file_upload_scoped(selection: SpaceFileSelection, intent_id: Uuid) -> (),
        General,
        empty,
        DELETE,
        format!("/space-files/upload-intents/{intent_id}"),
        query(&selection)
    );
    /// # Errors
    /// Returns a request or protocol failure. Reconcile uncertain writes before retrying.
    pub async fn publish_space_file_upload(
        &self,
        intent_id: Uuid,
    ) -> Result<SpaceFileVersion, ClientError> {
        self.publish_space_file_upload_scoped(SpaceFileSelection::default(), intent_id)
            .await
    }

    endpoint!(
        publish_space_file_upload_scoped(
            selection: SpaceFileSelection,
            intent_id: Uuid,
        ) -> SpaceFileVersion,
        General,
        json,
        POST,
        format!("/space-files/upload-intents/{intent_id}/publish"),
        query(&selection)
    );
    endpoint!(
        create_message_upload(
            channel: Uuid,
            key: &str,
            request: &CreateMessageUpload,
        ) -> UploadIntent,
        General,
        json,
        POST,
        format!("/channels/{channel}/messages/upload-intents"),
        header("Idempotency-Key", key),
        json(request)
    );
    endpoint!(
        cancel_message_upload(channel: Uuid, intent_id: Uuid) -> (),
        General,
        empty,
        DELETE,
        format!("/channels/{channel}/messages/upload-intents/{intent_id}")
    );
    endpoint!(
        cancel_comment_upload(card: &str, intent_id: Uuid) -> (),
        Kanban,
        empty,
        DELETE,
        format!(
            "/cards/{}/comments/upload-intents/{intent_id}",
            card_segment(card)?
        )
    );

    /// Hash a local file, reserve an intent, stream the bytes and publish the version.
    /// # Errors
    /// Returns I/O, integrity or request failures. Reconcile uncertain writes before retrying.
    pub async fn upload_space_file(
        &self,
        path: &Path,
        options: &SpaceFileUpload<'_>,
    ) -> Result<SpaceFileVersion, ClientError> {
        self.upload_space_file_scoped(SpaceFileSelection::default(), path, options)
            .await
    }

    /// Hash, stage and publish a local file into the selected drive.
    /// # Errors
    /// Returns I/O, integrity or request failures. Reconcile uncertain writes before retrying.
    pub async fn upload_space_file_scoped(
        &self,
        selection: SpaceFileSelection,
        path: &Path,
        options: &SpaceFileUpload<'_>,
    ) -> Result<SpaceFileVersion, ClientError> {
        let source = UploadSource::open(path).await?;
        let intent = self
            .create_space_file_upload_scoped(
                selection,
                &CreateSpaceFileUpload {
                    path: options.path.into(),
                    expected_revision: options.expected_revision,
                    operation_id: options.operation_id.into(),
                    declared_size_bytes: source.hash.size,
                    sha256: source.hash.sha256.clone(),
                    content_type: options.content_type.into(),
                },
            )
            .await?;
        self.put_upload(
            &intent,
            &format!("/space-files/upload-intents/{}/content", intent.id()),
            selection.expected_query().as_deref(),
            source,
        )
        .await?;
        self.publish_space_file_upload_scoped(selection, intent.id())
            .await
    }

    /// Stage bytes for a message or comment. The later write consumes the returned intent ID.
    /// # Errors
    /// Returns I/O, integrity or request failures. Reconcile uncertain writes before retrying.
    pub async fn upload_chat_file(
        &self,
        path: &Path,
        options: &ChatFileUpload<'_>,
    ) -> Result<UploadedAttachment, ClientError> {
        let source = UploadSource::open(path).await?;
        let (intent, prefix) = match options.target {
            ChatUploadTarget::Comment {
                card,
                comment_id,
                expected_revision,
            } => {
                let card = card_segment(card)?;
                // Core emits the canonical UUID in its local target, including when entered by number.
                let card_id = match Uuid::parse_str(card) {
                    Ok(id) => id,
                    Err(_) => self.get_card(card, None).await?.card.id,
                };
                let intent = self
                    .create_comment_upload(
                        &card_id.to_string(),
                        options.idempotency_key,
                        &CreateCommentUpload {
                            expected_revision,
                            comment_id,
                            operation_id: options.operation_id.into(),
                            content_type: options.content_type.into(),
                            declared_size_bytes: source.hash.size,
                            sha256: source.hash.sha256.clone(),
                        },
                    )
                    .await?;
                (intent, format!("/cards/{card_id}/comments"))
            }
            ChatUploadTarget::Message { channel, target } => {
                let intent = self
                    .create_message_upload(
                        channel,
                        options.idempotency_key,
                        &CreateMessageUpload {
                            target,
                            operation_id: options.operation_id.into(),
                            content_type: options.content_type.into(),
                            declared_size_bytes: source.hash.size,
                            sha256: source.hash.sha256.clone(),
                        },
                    )
                    .await?;
                (intent, format!("/channels/{channel}/messages"))
            }
        };
        self.put_upload(
            &intent,
            &format!("{prefix}/upload-intents/{}/content", intent.id()),
            None,
            source,
        )
        .await?;
        Ok(UploadedAttachment {
            intent_id: intent.id(),
        })
    }

    async fn put_upload(
        &self,
        intent: &UploadIntent,
        tail: &str,
        expected_query: Option<&str>,
        source: UploadSource,
    ) -> Result<(), ClientError> {
        let size = source.hash.size;
        let stream = ReaderStream::new(
            source
                .file
                .take(u64::try_from(size).map_err(|_| ClientError::FileIntegrity)?),
        );
        let body = Body::wrap_stream(stream);
        let request = match &intent.0.upload {
            SpaceFileUploadTarget::Local { url } => {
                let url = self.transfer_url(url, true)?;
                if url.origin() != self.base.origin.origin()
                    || url.path() != self.path(tail)
                    || url.query() != expected_query
                {
                    return Err(ClientError::InvalidTransferUrl);
                }
                self.authorize(self.base.http.put(url))
                    .header(CONTENT_LENGTH, size)
            }
            SpaceFileUploadTarget::S3 {
                url,
                content_length,
                checksum_sha256,
            } => {
                if *content_length != size {
                    return Err(ClientError::FileIntegrity);
                }
                let url = self.transfer_url(url, false)?;
                self.base
                    .http
                    .put(url)
                    .header(CONTENT_LENGTH, *content_length)
                    .header("x-amz-checksum-sha256", checksum_sha256)
            }
        };
        empty(request.body(body), Surface::General).await
    }

    fn transfer_url(&self, target: &str, relative_allowed: bool) -> Result<Url, ClientError> {
        let url = if relative_allowed
            && target.starts_with('/')
            && !target.starts_with("//")
            && !target.starts_with("/\\")
        {
            self.base.origin.join(target)
        } else {
            Url::parse(target)
        }
        .map_err(|_| ClientError::InvalidTransferUrl)?;
        if !is_safe_http(&url)
            || url.fragment().is_some()
            || (url.scheme() == "http" && self.base.origin.scheme() != "http")
        {
            return Err(ClientError::InvalidTransferUrl);
        }
        Ok(url)
    }

    /// Pull an immutable Space File version, replacing different content only with `force`.
    /// # Errors
    /// Returns transfer, I/O, integrity or destination conflicts.
    pub async fn pull_space_file(
        &self,
        version: &SpaceFileVersion,
        target: &Path,
        force: bool,
    ) -> Result<(), ClientError> {
        self.pull_space_file_scoped(SpaceFileSelection::default(), version, target, force)
            .await
    }

    /// Pull a version from the selected drive, preserving different local bytes unless forced.
    /// # Errors
    /// Returns transfer, I/O, integrity or destination conflicts.
    pub async fn pull_space_file_scoped(
        &self,
        selection: SpaceFileSelection,
        version: &SpaceFileVersion,
        target: &Path,
        force: bool,
    ) -> Result<(), ClientError> {
        let target = absolute_download_target(target)?;
        verify_download_parent(&target).await?;
        if existing_target(&target, version.size_bytes, &version.sha256, force).await? {
            return Ok(());
        }
        let download = self
            .issue_space_file_download_scoped(selection, version.path_id, version.version_id)
            .await?;
        self.pull_download(
            &download,
            version.size_bytes,
            &version.sha256,
            &target,
            force,
        )
        .await
    }

    /// Stream a download capability and verify its expected size and SHA-256.
    /// # Errors
    /// Returns transfer, I/O, integrity or destination conflicts.
    pub async fn pull_download(
        &self,
        download: &DownloadCapability,
        size: i64,
        sha256: &str,
        target: &Path,
        force: bool,
    ) -> Result<(), ClientError> {
        self.pull_download_verified(download, size, Some(sha256), target, force)
            .await
    }

    /// Download a Chat File and verify its declared size and optional caller-supplied SHA-256.
    /// The capability is fetched without an OwlSpace Authorization header.
    /// # Errors
    /// Returns transfer, I/O, integrity or destination conflicts.
    pub async fn pull_download_verified(
        &self,
        download: &DownloadCapability,
        size: i64,
        sha256: Option<&str>,
        target: &Path,
        force: bool,
    ) -> Result<(), ClientError> {
        if size < 0
            || sha256.is_some_and(|hash| {
                hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        {
            return Err(ClientError::FileIntegrity);
        }
        let target = absolute_download_target(target)?;
        verify_download_parent(&target).await?;
        if let Some(sha256) = sha256
            && existing_target(&target, size, sha256, force).await?
        {
            return Ok(());
        }
        let body_url = self.transfer_url(&download.0.url, true)?;
        let (mut response, _) = send(
            self.base.http.request(Method::GET, body_url),
            Surface::General,
        )
        .await?;
        verify_download_parent(&target).await?;
        let parent = target.parent().ok_or(ClientError::UnsafeFilePath)?;
        let temp = tempfile::NamedTempFile::new_in(parent)?;
        let mut output = File::from_std(temp.reopen()?);
        let mut actual = 0i64;
        let mut hasher = Sha256::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| ClientError::Transport)? {
            actual = actual
                .checked_add(i64::try_from(chunk.len()).map_err(|_| ClientError::FileIntegrity)?)
                .ok_or(ClientError::FileIntegrity)?;
            if actual > size {
                return Err(ClientError::FileIntegrity);
            }
            hasher.update(&chunk);
            output.write_all(&chunk).await?;
        }
        let actual_hash = hex::encode(hasher.finalize());
        if actual != size || sha256.is_some_and(|hash| !actual_hash.eq_ignore_ascii_case(hash)) {
            return Err(ClientError::FileIntegrity);
        }
        output.sync_all().await?;
        drop(output);
        verify_download_parent(&target).await?;
        if existing_target(&target, size, &actual_hash, force).await? {
            return Ok(());
        }
        if force {
            temp.persist(&target)
                .map_err(|error| ClientError::from(error.error))?;
        } else if let Err(error) = temp.persist_noclobber(&target) {
            if error.error.kind() != ErrorKind::AlreadyExists {
                return Err(error.error.into());
            }
            if !existing_target(&target, size, &actual_hash, false).await? {
                return Err(ClientError::TargetExists);
            }
        }
        Ok(())
    }
}

async fn existing_target(
    target: &Path,
    size: i64,
    hash: &str,
    force: bool,
) -> Result<bool, ClientError> {
    match tokio::fs::symlink_metadata(target).await {
        Ok(metadata) if metadata.is_file() && !is_link(&metadata) => {
            if metadata.len() == u64::try_from(size).unwrap_or(u64::MAX) {
                let actual = hash_file(&mut File::open(target).await?).await?;
                if actual.size == size && actual.sha256.eq_ignore_ascii_case(hash) {
                    return Ok(true);
                }
            }
            if force {
                Ok(false)
            } else {
                Err(ClientError::TargetExists)
            }
        }
        Ok(_) => Err(ClientError::TargetExists),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn absolute_download_target(target: &Path) -> Result<PathBuf, ClientError> {
    if target.file_name().is_none() {
        return Err(ClientError::UnsafeFilePath);
    }
    if target.is_absolute() {
        Ok(target.to_owned())
    } else {
        Ok(std::env::current_dir()?.join(target))
    }
}

fn is_link(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    let reparse = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let reparse = false;
    reparse || metadata.file_type().is_symlink()
}

async fn verify_download_parent(target: &Path) -> Result<(), ClientError> {
    let parent = target.parent().ok_or(ClientError::UnsafeFilePath)?;
    let mut visited = PathBuf::new();
    for component in parent.components() {
        visited.push(component.as_os_str());
        match component {
            Component::Prefix(_) => continue,
            Component::RootDir | Component::Normal(_) => (),
            _ => return Err(ClientError::UnsafeFilePath),
        }
        let metadata = tokio::fs::symlink_metadata(&visited).await?;
        if !metadata.is_dir() || is_link(&metadata) {
            return Err(ClientError::UnsafeFilePath);
        }
    }
    Ok(())
}
