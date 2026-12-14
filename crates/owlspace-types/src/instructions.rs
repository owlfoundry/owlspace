//! Itemized Instruction wire contracts.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::memory::MemoryScope;

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct InstructionItem {
    pub id: Uuid,
    pub scope: MemoryScope,
    pub title: String,
    pub body: String,
    pub enabled: bool,
    pub position: i32,
    pub revision: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct InstructionItemList {
    pub items: Vec<InstructionItem>,
    pub total_chars: usize,
    pub max_items: usize,
    pub max_item_chars: usize,
    pub max_total_chars: usize,
    pub rendered: String,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateInstructionItem {
    pub title: String,
    pub body: String,
    pub enabled: Option<bool>,
    pub position: Option<i32>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateInstructionItem {
    pub title: Option<String>,
    pub body: Option<String>,
    pub enabled: Option<bool>,
    pub position: Option<i32>,
    pub expected_revision: i64,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteInstructionItemQuery {
    pub expected_revision: i64,
}
