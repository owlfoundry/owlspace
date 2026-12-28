//! Shared wire schemas for the optional `hosted_pages` API capability.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

pub const CAPABILITY: &str = "hosted_pages";
pub const MAX_UNPUBLISH_BATCH: usize = 50;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PageKind {
    Markdown,
    Website,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PageVisibility {
    Public,
    Private,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub enum PageTtlPreset {
    #[serde(rename = "1d")]
    OneDay,
    #[serde(rename = "7d")]
    SevenDays,
    #[serde(rename = "30d")]
    ThirtyDays,
    #[serde(rename = "90d")]
    NinetyDays,
    #[serde(rename = "never")]
    Never,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PageStatus {
    Active,
    Projecting,
    Suspended,
    Expired,
    Deleted,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub struct PageSummary {
    pub page_id: Uuid,
    pub slug: String,
    pub url: String,
    pub source_space_path: String,
    pub kind: PageKind,
    pub visibility: PageVisibility,
    pub spa_fallback: bool,
    pub ttl_preset: PageTtlPreset,
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub expires_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub first_published_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub last_published_at: OffsetDateTime,
    pub total_bytes: i64,
    pub file_count: u32,
    pub revision: i64,
    pub status: PageStatus,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub struct PageTtlOption {
    pub preset: PageTtlPreset,
    pub seconds: Option<i64>,
    pub allowed: bool,
    pub badge: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub struct PageQuotaBucket {
    pub current: u64,
    pub limit: u64,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub struct PageCounts {
    pub public: PageQuotaBucket,
    pub private: PageQuotaBucket,
    pub publishes_last_hour: PageQuotaBucket,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub struct PageCanPublish {
    pub public: bool,
    pub private: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub struct PageLimits {
    pub ttl_options: Vec<PageTtlOption>,
    pub counts: PageCounts,
    pub max_page_files: u32,
    pub max_file_size_bytes: i64,
    pub can_publish: PageCanPublish,
    /// An optional same-origin management link.
    pub manage_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub struct PagesListResponse {
    pub items: Vec<PageSummary>,
    pub next_cursor: Option<String>,
    pub limits: PageLimits,
}

/// Secrets disclosed only in the response that wins the initial set or rotation.
#[derive(Deserialize, Serialize, ToSchema)]
pub struct GeneratedPageAccess {
    pub passphrase: String,
    pub share_url: String,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PagePublishRequest {
    pub organization_id: Uuid,
    pub workspace_id: Uuid,
    pub request_key: String,
    pub source_space_path: String,
    /// Exact source manifest for a staged directory. Omit to resolve the source path at the server.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(min_items = 1, max_items = 1000)]
    pub source_space_paths: Option<Vec<String>>,
    /// Lowercase SHA-256 of the compact JSON source path and version pairs, sorted by path.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(pattern = "^[0-9a-f]{64}$")]
    pub expected_manifest_digest: Option<String>,
    pub kind: PageKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    pub visibility: PageVisibility,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(write_only)]
    pub password: Option<String>,
    #[serde(default)]
    pub rotate_password: bool,
    pub ttl_preset: PageTtlPreset,
    #[serde(default)]
    pub spa_fallback: bool,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct PagePublishResumeRequest {
    pub organization_id: Uuid,
    pub workspace_id: Uuid,
    pub request_key: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PagePublishStatus {
    Published,
    Processing,
    Projecting,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct PagePublishResponse {
    pub status: PagePublishStatus,
    pub page: Option<PageSummary>,
    pub request_key: String,
    pub generated_access: Option<GeneratedPageAccess>,
    pub staged_files: Option<u32>,
    pub total_files: Option<u32>,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PageConfigureRequest {
    pub organization_id: Uuid,
    pub workspace_id: Uuid,
    pub request_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visibility: Option<PageVisibility>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(write_only)]
    pub password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotate_password: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ttl_preset: Option<PageTtlPreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spa_fallback: Option<bool>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PageConfigureStatus {
    Updated,
    Projecting,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct PageConfigureResponse {
    pub status: PageConfigureStatus,
    pub page: PageSummary,
    pub generated_access: Option<GeneratedPageAccess>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct PageUnpublishRequest {
    pub organization_id: Uuid,
    pub workspace_id: Uuid,
    #[schema(min_items = 1, max_items = 50)]
    pub page_ids: Vec<Uuid>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct PageUnpublishResponse {
    pub unpublished_ids: Vec<Uuid>,
    pub already_inactive_ids: Vec<Uuid>,
    pub pending_projection_ids: Vec<Uuid>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    #[test]
    fn publish_manifest_digest_is_optional_and_retained_on_the_wire() {
        let mut old = json!({
            "organization_id": Uuid::nil(),
            "workspace_id": Uuid::nil(),
            "request_key": "publication",
            "source_space_path": "space://workspace/index.html",
            "kind": "website",
            "visibility": "private",
            "ttl_preset": "7d",
        });
        let request: PagePublishRequest = from_value(old.clone()).unwrap();
        assert!(request.expected_manifest_digest.is_none());
        assert!(
            to_value(request)
                .unwrap()
                .get("expected_manifest_digest")
                .is_none()
        );

        let digest = "a".repeat(64);
        old["expected_manifest_digest"] = json!(digest);
        let request: PagePublishRequest = from_value(old.clone()).unwrap();
        assert_eq!(
            request.expected_manifest_digest.as_deref(),
            Some(digest.as_str())
        );
        old["expected_manifest_dgiest"] = json!(digest);
        assert!(from_value::<PagePublishRequest>(old).is_err());
    }

    #[test]
    fn configure_rejects_publish_only_fields() {
        let mut settings = json!({
            "organization_id": Uuid::nil(),
            "workspace_id": Uuid::nil(),
            "request_key": "settings",
            "rotate_password": true,
        });
        assert!(from_value::<PageConfigureRequest>(settings.clone()).is_ok());
        settings["slug"] = json!("page-slug");
        assert!(from_value::<PageConfigureRequest>(settings).is_err());
    }
}
