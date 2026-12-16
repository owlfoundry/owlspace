//! Shared wire contracts for discussion reads.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct BodyProjection {
    /// An exact UTF-8 prefix of at most 8,192 bytes.
    pub body: String,
    /// Byte length of the full UTF-8 body.
    pub body_bytes: usize,
    pub body_truncated: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct DetailQuery {
    pub expected_revision: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BodyFragment {
    pub id: Uuid,
    pub revision: i64,
    pub body: String,
    pub body_bytes: usize,
    pub byte_offset: usize,
    pub next_byte_offset: Option<usize>,
}
