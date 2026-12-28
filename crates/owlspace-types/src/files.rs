//! Wire types for permanent Space Files and storage accounting.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpaceFileScope {
    Organization,
    #[default]
    Workspace,
    Personal,
}

impl SpaceFileScope {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Organization => "organization",
            Self::Workspace => "workspace",
            Self::Personal => "personal",
        }
    }
}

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

pub const MAX_SPACE_FILE_MANIFEST: usize = 1000;
pub const MAX_SPACE_FILE_DOWNLOAD_BATCH: usize = 16;
pub const SPACE_FILE_MULTI_DOWNLOAD_MAX_BYTES: i64 = 16 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SpaceFileManifestRequest {
    /// Exact namespace-relative paths. Missing paths are omitted; tombstones retain their revision.
    #[schema(min_items = 1, max_items = 1000)]
    pub paths: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SpaceFileManifest {
    pub items: Vec<SpaceFileDetails>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SpaceFileDownloadBatchRequest {
    #[schema(min_items = 1, max_items = 16)]
    pub files: Vec<SpaceFileVersionRef>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SpaceFileVersionRef {
    pub path_id: Uuid,
    pub version_id: Uuid,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SpaceFileDownloadBatch {
    /// In request order. The entire batch is authorized before any URL is issued.
    pub downloads: Vec<SpaceFileDownload>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CreateSpaceFileUpload {
    /// Canonical namespace-relative path, without URI or percent escaping.
    pub path: String,
    /// Use zero for a new path. Recreating a tombstone requires its current revision.
    pub expected_revision: i64,
    pub operation_id: String,
    pub declared_size_bytes: i64,
    /// Lowercase, hex-encoded SHA-256 of the exact payload.
    pub sha256: String,
    pub content_type: String,
}

/// Copy a readable immutable version into a revision-fenced destination path.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PromoteSpaceFile {
    pub path: String,
    pub expected_revision: i64,
    pub operation_id: String,
    #[serde(default)]
    pub target_scope: SpaceFileScope,
    pub target_workspace_id: Option<Uuid>,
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
pub struct StorageUsage {
    pub used: i64,
    pub reserved: i64,
    pub limit: Option<i64>,
    pub max_file_size_bytes: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ChatFileUsage {
    /// Bytes charged to attachments visible to the caller at the requested scope.
    pub used: i64,
    /// Bytes reserved by the caller's visible, live upload intents.
    pub reserved: i64,
    /// Organization-wide capacity of each of the live and staging pools.
    pub limit: i64,
    pub max_file_size_bytes: i64,
    pub attachment_cap: usize,
    pub retention_seconds: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct FileUsageResponse {
    pub space_files: StorageUsage,
    pub chat_files: ChatFileUsage,
    pub replay_retention_days: u32,
    pub audit_retention_days: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manage_url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ResourceUsage {
    pub used: i64,
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct WorkspaceUsageResponse {
    #[serde(flatten)]
    pub files: FileUsageResponse,
    pub machines: i64,
    pub agents: i64,
    pub schedules: ResourceUsage,
    pub event_triggers: ResourceUsage,
    pub min_schedule_interval_seconds: u64,
    pub automation_run_retention_days: u32,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct OrganizationSpaceFileDrives {
    pub organization: StorageUsage,
    pub workspace: FileBytes,
    pub personal: FileBytes,
    /// Other storage charged to the Organization pool by its deployment.
    pub external_bytes: i64,
    pub default_personal_file_quota_bytes: Option<i64>,
    pub workspaces: Vec<WorkspaceFileUsage>,
    pub members: Vec<PersonalFileUsage>,
    pub next_workspace_after: Option<Uuid>,
    pub next_member_after: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct FileBytes {
    pub used: i64,
    pub reserved: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct WorkspaceFileUsage {
    pub workspace_id: Uuid,
    #[serde(flatten)]
    pub usage: StorageUsage,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PersonalFileUsage {
    pub account_id: Uuid,
    #[serde(flatten)]
    pub usage: StorageUsage,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SetPersonalFileQuota {
    /// Null inherits the enclosing policy. Zero prevents positive growth.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[schema(required = true, minimum = 0)]
    pub quota_bytes: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct OrganizationUsageResponse {
    #[serde(flatten)]
    pub files: FileUsageResponse,
    pub space_file_drives: OrganizationSpaceFileDrives,
    pub seats: ResourceUsage,
    pub workspaces: ResourceUsage,
    pub machines: ResourceUsage,
    pub agents: ResourceUsage,
    pub schedules: i64,
    pub event_triggers: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum SpaceFileConflict {
    QuotaExceeded(crate::auth::QuotaExceeded),
    RevisionConflict { current_revision: i64 },
    IntentUnavailable,
    FileReferenced,
    OperationConflict,
    PayloadUnavailable,
}
