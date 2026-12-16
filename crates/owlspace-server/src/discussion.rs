//! Shared byte limits for discussion reads.

use owlspace_types::discussion::{BodyFragment, BodyProjection};
use serde::Serialize;
use uuid::Uuid;

pub(crate) const LIST_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const MAX_LINKED_CARDS: i64 = 768;
const FRAGMENT_BYTES: usize = 128 * 1024;

/// The stored payload fits the discussion write budget before JSON escaping.
/// A UUID occupies 39 bytes with JSON quotes and its array separator.
pub(crate) fn payload_fits(body: &str, accounts: usize, agents: usize) -> bool {
    body.len() + 39 * (accounts + agents) <= LIST_BYTES
}

/// A lower bound on serialized linked-card bytes: the two UUID values alone
/// occupy over 64 bytes, even before keys and provenance.
pub(crate) const LINK_FIXED_BYTES: i64 = 64;

/// Two UUID arrays have at most two fewer commas than the UUID count.
pub(crate) const MENTION_BYTES_FLOOR: &str =
    "GREATEST(39 * (cardinality(mentioned_account_ids) + cardinality(mentioned_agent_ids)) - 2, 0)";

pub(crate) fn byte_prefix(sizes: impl IntoIterator<Item = usize>, budget: usize) -> usize {
    let mut used = 0;
    sizes
        .into_iter()
        .take_while(|size| {
            used += size;
            used <= budget
        })
        .count()
}

#[derive(sqlx::FromRow)]
pub(crate) struct ProjectedBody {
    body_prefix: Vec<u8>,
    body_bytes: i32,
    mention_bytes: i32,
}

impl ProjectedBody {
    pub(crate) fn mention_bytes(&self) -> usize {
        usize::try_from(self.mention_bytes).expect("nonnegative mention length")
    }
}

impl From<ProjectedBody> for BodyProjection {
    fn from(row: ProjectedBody) -> Self {
        // SQL cuts bytes from valid UTF-8. Only the last scalar can be incomplete.
        let mut bytes = row.body_prefix;
        if let Err(error) = std::str::from_utf8(&bytes) {
            bytes.truncate(error.valid_up_to());
        }
        let body = String::from_utf8(bytes).expect("UTF-8 prefix");
        let body_bytes = usize::try_from(row.body_bytes).expect("nonnegative UTF-8 length");
        Self {
            body_truncated: body.len() < body_bytes,
            body,
            body_bytes,
        }
    }
}

/// `envelope_bytes` counts the page with an empty array and the actual continuation.
/// A spare candidate tells the caller whether to advertise the current row as a cursor.
pub(crate) fn page_prefix<T: Serialize>(
    rows: &[T],
    has_more: bool,
    budget: usize,
    envelope_bytes: impl Fn(Option<&T>) -> usize,
) -> Result<usize, serde_json::Error> {
    let mut entries = 0;
    let mut count = 0;
    for (index, row) in rows.iter().enumerate() {
        entries += serde_json::to_vec(row)?.len() + usize::from(index != 0);
        let next = (has_more || index + 1 < rows.len()).then_some(row);
        if entries + envelope_bytes(next) > budget {
            break;
        }
        count += 1;
    }
    Ok(count)
}

pub(crate) fn fragment(id: Uuid, revision: i64, body: &str, start: usize) -> Option<BodyFragment> {
    if !body.is_char_boundary(start) {
        return None;
    }
    let end = body.floor_char_boundary((start + FRAGMENT_BYTES).min(body.len()));
    Some(BodyFragment {
        id,
        revision,
        body: body[start..end].to_owned(),
        body_bytes: body.len(),
        byte_offset: start,
        next_byte_offset: (end < body.len()).then_some(end),
    })
}
