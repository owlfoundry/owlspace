//! Organization, Workspace, and Personal Skill package contracts.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

pub const MAX_SKILL_FILES: usize = 256;
pub const MAX_SKILL_FILE_BYTES: usize = 512 * 1024;
pub const MAX_SKILL_PACKAGE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkillScope {
    Organization,
    Workspace,
    Personal,
}

impl SkillScope {
    #[must_use]
    pub const fn precedence(self) -> u8 {
        match self {
            Self::Organization => 0,
            Self::Workspace => 1,
            Self::Personal => 2,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Organization => "organization",
            Self::Workspace => "workspace",
            Self::Personal => "personal",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkillFilter {
    Organization,
    Workspace,
    Personal,
    #[default]
    All,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkillFileEncoding {
    #[default]
    Utf8,
    Base64,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct SkillFileInput {
    pub path: String,
    pub content: String,
    #[serde(default)]
    pub encoding: SkillFileEncoding,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct SkillFileContent {
    pub path: String,
    pub content: String,
    pub encoding: SkillFileEncoding,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct SkillSummary {
    pub id: Uuid,
    pub scope: SkillScope,
    pub slug: String,
    pub description: String,
    pub revision: i64,
    pub digest: String,
    pub total_bytes: i32,
    pub file_count: i32,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct SkillList {
    pub items: Vec<SkillSummary>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct SkillDetail {
    #[serde(flatten)]
    pub summary: SkillSummary,
    pub files: Vec<SkillFileContent>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct CreateSkill {
    pub scope: SkillScope,
    pub files: Vec<SkillFileInput>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct UpdateSkill {
    pub files: Vec<SkillFileInput>,
    pub expected_revision: Option<i64>,
}
