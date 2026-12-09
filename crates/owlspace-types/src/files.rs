//! Wire types for permanent Workspace files and storage accounting.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SpaceFilePath {
    pub path_id: Uuid,
    pub canonical_path: String,
    pub revision: i64,
    pub current_version_id: Option<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SpaceFileVersion {
    pub path_id: Uuid,
    pub version_id: Uuid,
    pub size_bytes: i64,
    pub sha256: String,
    pub content_type: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SpaceFileDetails {
    #[serde(flatten)]
    pub path: SpaceFilePath,
    pub current_version: Option<SpaceFileVersion>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SpaceFilesResponse {
    pub paths: Vec<SpaceFilePath>,
    /// Pass this path as `after` to request the next page.
    pub next_after: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CreateSpaceFileUpload {
    /// Canonical Workspace-relative path, without URI or percent escaping.
    pub path: String,
    /// Use zero for a new path. Recreating a tombstone requires its current revision.
    pub expected_revision: i64,
    pub operation_id: String,
    pub declared_size_bytes: i64,
    /// Lowercase, hex-encoded SHA-256 of the exact payload.
    pub sha256: String,
    pub content_type: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SpaceFileUploadIntent {
    pub intent_id: Uuid,
    /// RFC 3339 expiry.
    #[schema(format = DateTime)]
    pub expires_at: String,
    pub upload: SpaceFileUploadTarget,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SpaceFileUploadTarget {
    /// Upload the raw payload with PUT and the original API credential.
    Local { url: String },
    /// Upload the raw payload with PUT, supplying the signed length and checksum.
    S3 {
        url: String,
        content_length: i64,
        /// Base64 SHA-256 for `x-amz-checksum-sha256`.
        checksum_sha256: String,
    },
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SpaceFileDownload {
    /// Short-lived cookieless GET capability. Treat as a secret.
    pub url: String,
    /// RFC 3339 expiry.
    #[schema(format = DateTime)]
    pub expires_at: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct FileUsageResponse {
    pub space_files_bytes: i64,
    pub space_files_reserved_bytes: i64,
    /// Bytes charged to attachments visible to the caller.
    pub chat_files_bytes: i64,
    /// Bytes reserved by upload intents visible to the caller.
    pub chat_files_reserved_bytes: i64,
    pub limits: FileUsageLimits,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct FileUsageLimits {
    pub space_files_workspace_bytes: Option<i64>,
    pub space_files_organization_bytes: Option<i64>,
    pub max_file_size_bytes: i64,
    pub chat_files_pool_bytes: i64,
    pub max_chat_file_size_bytes: i64,
    pub chat_attachment_cap: usize,
    pub chat_retention_seconds: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum SpaceFileConflict {
    QuotaExceeded {
        scope: String,
        metric: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        current: Option<i64>,
        limit: i64,
    },
    RevisionConflict {
        current_revision: i64,
    },
    IntentUnavailable,
    OperationConflict,
    PayloadUnavailable,
}
