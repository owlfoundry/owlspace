//! Workspace and Personal Memory wire contracts.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemoryScope {
    Organization,
    Workspace,
    Personal,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MemoryFileSummary {
    pub file_id: Uuid,
    pub path: String,
    pub description: String,
    pub byte_len: i32,
    pub revision: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MemoryFileList {
    pub items: Vec<MemoryFileSummary>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct MemoryFile {
    #[serde(flatten)]
    pub summary: MemoryFileSummary,
    pub content: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PutMemoryFile {
    pub path: String,
    pub content: String,
    /// Supply both preconditions to replace an existing file, or neither to create one.
    pub expected_file_id: Option<Uuid>,
    pub expected_revision: Option<i64>,
    #[serde(default)]
    pub create_only: bool,
}
