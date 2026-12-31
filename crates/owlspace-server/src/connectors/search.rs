//! Deterministic tool search and whole-entry pagination.

use std::{
    cmp::Reverse,
    collections::{BTreeSet, BinaryHeap, HashMap},
    convert::identity,
};

use futures_util::TryStreamExt;
use owlspace_types::connectors::ConnectorScope;
use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use unicase::UniCase;
use uuid::Uuid;

use super::{
    Directory, Error, scope_from_db,
    store::{ScoringRow, ToolFilter, ToolHead, ToolPayload},
};

pub(crate) const PAGE_BYTES: usize = 128 * 1024;
const AUTO_BYTES: usize = 16 * 1024;
const DESCRIPTION_CHARS: usize = 512;
pub(crate) const PAGE_LIMIT: usize = 50;
const SINGLE_PASS_RANKS: usize = 1024;

#[derive(Clone, Copy, Default, Deserialize, JsonSchema)]
#[schemars(crate = "schemars")]
#[serde(rename_all = "snake_case")]
pub(crate) enum Detail {
    #[default]
    Auto,
    Summary,
    Full,
}

#[derive(Clone, Copy)]
pub(crate) struct PageOptions {
    pub detail: Detail,
    pub offset: usize,
    pub limit: usize,
}

impl Default for PageOptions {
    fn default() -> Self {
        Self {
            detail: Detail::Auto,
            offset: 0,
            limit: PAGE_LIMIT,
        }
    }
}

fn fold(text: &str) -> String {
    UniCase::new(text).to_folded_case()
}

fn words(text: &str) -> BTreeSet<String> {
    let mut split = String::with_capacity(text.len());
    let mut previous: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_uppercase()
            && previous.is_some_and(|p| {
                p.is_ascii_lowercase()
                    || p.is_ascii_digit()
                    || (p.is_ascii_uppercase()
                        && chars.peek().is_some_and(char::is_ascii_lowercase))
            })
        {
            split.push(' ');
        }
        split.push(c);
        previous = Some(c);
    }
    fold(&split)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(super) fn parameter_text(schema: &Value) -> (String, String) {
    let mut names = Vec::new();
    let mut descriptions = Vec::new();
    let mut pending = vec![schema];
    while let Some(node) = pending.pop() {
        if let Some(description) = node.get("description").and_then(Value::as_str) {
            descriptions.push(description);
        }
        for key in [
            "properties",
            "patternProperties",
            "$defs",
            "definitions",
            "dependentSchemas",
        ] {
            if let Some(children) = node.get(key).and_then(Value::as_object) {
                if key == "properties" {
                    names.extend(children.keys().map(String::as_str));
                }
                pending.extend(children.values().filter(|child| child.is_object()));
            }
        }
        for key in [
            "items",
            "additionalItems",
            "additionalProperties",
            "contains",
            "propertyNames",
            "unevaluatedItems",
            "unevaluatedProperties",
            "not",
            "if",
            "then",
            "else",
            "allOf",
            "anyOf",
            "oneOf",
            "prefixItems",
        ] {
            match node.get(key) {
                Some(child @ Value::Object(_)) => pending.push(child),
                Some(Value::Array(children)) => {
                    pending.extend(children.iter().filter(|child| child.is_object()));
                }
                _ => (),
            }
        }
    }
    (names.join(" "), descriptions.join(" "))
}

fn keyword_rank(tokens: &BTreeSet<String>, row: &ScoringRow) -> (usize, [usize; 10]) {
    if tokens.is_empty() {
        return (0, [0; 10]);
    }
    let fields = [
        row.tool.as_str(),
        &row.description,
        &row.connector,
        &row.parameter_names,
        &row.parameter_descriptions,
    ];
    let fields = fields.map(|field| (fold(field), words(field)));
    let mut counts = [0; 10];
    for token in tokens {
        if let Some(bucket) = fields.iter().position(|(_, words)| words.contains(token)) {
            counts[bucket] += 1;
        } else if let Some(bucket) = fields.iter().position(|(folded, _)| folded.contains(token)) {
            counts[bucket + fields.len()] += 1;
        }
    }
    (counts.iter().sum(), counts)
}

pub(crate) fn description(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((cut, _)) = collapsed.char_indices().nth(DESCRIPTION_CHARS) {
        let (ellipsis_at, _) = collapsed[..cut]
            .char_indices()
            .next_back()
            .expect("description has characters");
        format!("{}…", &collapsed[..ellipsis_at])
    } else {
        collapsed
    }
}

fn entry(row: &ToolHead, full: bool) -> Value {
    let description = if full {
        row.description.clone()
    } else {
        description(&row.description)
    };
    json!({"scope": scope_from_db(&row.scope), "connector": row.connector,
        "tool": row.tool, "description": description})
}

fn add_payload(entry: &mut Value, payload: ToolPayload, instructions: Option<&String>) {
    entry["input_schema"] = payload.input_schema;
    if let Some(annotations) = payload.annotations_json {
        entry["annotations"] = annotations;
    }
    if let Some(instructions) = instructions {
        entry["server_instructions"] = json!(instructions);
    }
}

pub(crate) fn unavailable(field: &'static str, call: bool) -> Value {
    let mut response = json!({ "status": "unavailable", "code": "tool_unavailable", "field": field,
        "message": if field == "connector" { "Connector unavailable in this Workspace or delivery." } else { "Tool unavailable in this connector catalog." } });
    if call {
        response["executed"] = json!(false);
    } else {
        response["items"] = json!([]);
        response["total"] = json!(0);
        response["next_offset"] = Value::Null;
    }
    response
}

fn envelope(full: bool, total: usize, next: Option<usize>, items: Vec<Value>) -> Value {
    let mut response = json!({"status": "ok", "detail": if full { "full" } else { "summary" }, "total": total, "next_offset": next});
    response["items"] = Value::Array(items);
    response
}

fn bytes(value: &Value) -> usize {
    serde_json::to_vec(value)
        .expect("JSON Value serializes")
        .len()
}

type Score = Reverse<(bool, usize, [usize; 10])>;

fn score(row: &ScoringRow, query: &str, tokens: &BTreeSet<String>) -> Option<Score> {
    let exact = fold(&row.tool) == query;
    let (coverage, buckets) = keyword_rank(tokens, row);
    (exact || coverage > 0).then_some(Reverse((exact, coverage, buckets)))
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct RankedTool {
    score: Score,
    scope: ConnectorScope,
    connector: String,
    tool: String,
    connector_id: Uuid,
}

impl RankedTool {
    fn new(row: ScoringRow, score: Score) -> Self {
        Self {
            score,
            scope: scope_from_db(&row.scope),
            connector: row.connector,
            tool: row.tool,
            connector_id: row.connector_id,
        }
    }
}

fn keep_rank<K: Ord>(heap: &mut BinaryHeap<K>, keep: usize, rank: K) {
    if heap.len() < keep {
        heap.push(rank);
    } else if let Some(mut last) = heap.peek_mut()
        && rank < *last
    {
        *last = rank;
    }
}

fn connector_ids(heads: &[ToolHead]) -> Vec<Uuid> {
    heads
        .iter()
        .map(|row| row.connector_id)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

// Count exactly the UTF-8 JSON bytes added by each full field without loading its value.
fn entry_bytes(row: &ToolHead, full: bool, instructions: &HashMap<Uuid, i32>) -> usize {
    let mut base = bytes(&entry(row, full));
    if full {
        let schema = usize::try_from(row.schema_bytes).expect("nonnegative schema size");
        let annotations =
            usize::try_from(row.annotation_bytes).expect("nonnegative annotation size");
        base += r#","input_schema":"#.len() + schema;
        if annotations > 0 {
            base += r#","annotations":"#.len() + annotations;
        }
        if let Some(&size) = instructions.get(&row.connector_id) {
            base += r#","server_instructions":"#.len()
                + usize::try_from(size).expect("nonnegative instructions size");
        }
    }
    base
}

const OVERSIZED: Error = Error::Invalid(
    "the complete tool entry exceeds the discovery response budget; request summary detail or reduce the upstream definition",
);

pub(crate) fn next_offset(total: usize, offset: usize, count: usize) -> Option<usize> {
    let next = offset.saturating_add(count);
    (next < total).then_some(next)
}

fn fitting_prefix(
    heads: &[ToolHead],
    full: bool,
    total: usize,
    offset: usize,
    instructions: &HashMap<Uuid, i32>,
    budget: usize,
) -> usize {
    let mut size = 0;
    for (index, row) in heads.iter().enumerate() {
        size += entry_bytes(row, full, instructions) + usize::from(index > 0);
        if size
            + bytes(&envelope(
                full,
                total,
                next_offset(total, offset, index + 1),
                Vec::new(),
            ))
            > budget
        {
            return index;
        }
    }
    heads.len()
}

pub(crate) fn page_limit(limit: Option<usize>) -> Result<usize, Error> {
    let limit = limit.unwrap_or(PAGE_LIMIT);
    if !(1..=PAGE_LIMIT).contains(&limit) {
        return Err(Error::Invalid("limit must be between 1 and 50"));
    }
    Ok(limit)
}

impl Directory {
    pub(crate) async fn tool_page(
        self,
        tx: &mut Transaction<'_, Postgres>,
        filter: ToolFilter<'_>,
        query: &str,
        options: PageOptions,
    ) -> Result<Value, Error> {
        let limit = options.limit;
        let query = query.trim();
        let (total, heads, auto_full) = if query.is_empty() {
            let (total, heads) = self.browse_heads(tx, filter, options.offset, limit).await?;
            (total, heads, false)
        } else {
            let (total, ranked) = self
                .rank_page(tx, filter, query, options.offset, limit)
                .await?;
            let auto_full = options.offset == 0
                && total == 1
                && ranked
                    .first()
                    .is_some_and(|rank| matches!(rank.score, Reverse((true, ..))));
            let (ids, names) = ranked
                .iter()
                .map(|rank| (rank.connector_id, rank.tool.as_str()))
                .unzip();
            let heads = self.ranked_tool_heads(tx, ids, names).await?;
            (total, heads, auto_full)
        };

        let auto = matches!(options.detail, Detail::Auto) && auto_full;
        if (matches!(options.detail, Detail::Full) || auto)
            && !heads.is_empty()
            && let Some(response) = self
                .full_page(tx, &heads, total, options.offset, auto)
                .await?
        {
            return Ok(response);
        }
        let full = matches!(options.detail, Detail::Full);
        let count = fitting_prefix(
            &heads,
            full,
            total,
            options.offset,
            &HashMap::new(),
            PAGE_BYTES,
        );
        if count == 0 && !heads.is_empty() {
            return Err(OVERSIZED);
        }
        Ok(envelope(
            full,
            total,
            next_offset(total, options.offset, count),
            heads[..count].iter().map(|row| entry(row, full)).collect(),
        ))
    }

    async fn rank_page(
        self,
        tx: &mut Transaction<'_, Postgres>,
        filter: ToolFilter<'_>,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<(usize, Vec<RankedTool>), Error> {
        let tokens = words(query);
        let query = fold(query);
        let end = offset.saturating_add(limit);
        let shallow = end <= SINGLE_PASS_RANKS;
        // Count before using a deep offset to size a heap.
        let keep = if shallow { end } else { 0 };
        let (total, prefix) = self
            .scan_ranks(tx, filter, &query, &tokens, keep, identity)
            .await?;
        if tokens.is_empty() && total == 0 {
            return Err(Error::Invalid(
                "supply operation keywords or an exact tool name; use an empty query to browse",
            ));
        }
        if offset >= total {
            return Ok((total, Vec::new()));
        }
        let ranks = if shallow {
            prefix.into_sorted_vec().into_iter().skip(offset).collect()
        } else if total - offset < end.min(total) {
            // Work from the closer end of the ranking without changing the public offset.
            self.scan_ranks(tx, filter, &query, &tokens, total - offset, Reverse)
                .await?
                .1
                .into_sorted_vec()
                .into_iter()
                .rev()
                .take(limit)
                .map(|Reverse(rank)| rank)
                .collect()
        } else {
            self.scan_ranks(tx, filter, &query, &tokens, end, identity)
                .await?
                .1
                .into_sorted_vec()
                .into_iter()
                .skip(offset)
                .collect()
        };
        Ok((total, ranks))
    }

    async fn scan_ranks<K: Ord>(
        self,
        tx: &mut Transaction<'_, Postgres>,
        filter: ToolFilter<'_>,
        query: &str,
        tokens: &BTreeSet<String>,
        keep: usize,
        order: impl Fn(RankedTool) -> K,
    ) -> Result<(usize, BinaryHeap<K>), Error> {
        let mut total = 0;
        let mut ranks = BinaryHeap::new();
        let mut candidates = self.scoring_rows(tx, filter);
        while let Some(row) = candidates.try_next().await? {
            if let Some(score) = score(&row, query, tokens) {
                total += 1;
                if keep != 0 {
                    keep_rank(&mut ranks, keep, order(RankedTool::new(row, score)));
                }
            }
        }
        Ok((total, ranks))
    }

    async fn full_page(
        self,
        tx: &mut Transaction<'_, Postgres>,
        heads: &[ToolHead],
        total: usize,
        offset: usize,
        auto: bool,
    ) -> Result<Option<Value>, Error> {
        let sizes = self.instruction_sizes(tx, &connector_ids(heads)).await?;
        let budget = if auto { AUTO_BYTES } else { PAGE_BYTES };
        let count = fitting_prefix(heads, true, total, offset, &sizes, budget);
        let heads = &heads[..count];
        if !heads.is_empty() {
            let mut payloads = self.tool_payloads(tx, heads).await?;
            let instructions = self.instructions(tx, &connector_ids(heads)).await?;
            let mut items = Vec::with_capacity(count);
            for row in heads {
                let mut item = entry(row, true);
                let payload = payloads
                    .remove(&(row.connector_id, row.tool.clone()))
                    .ok_or(Error::NotFound)?;
                add_payload(&mut item, payload, instructions.get(&row.connector_id));
                items.push(item);
            }
            let mut response =
                envelope(true, total, next_offset(total, offset, items.len()), items);
            // Check the actual wire bytes after JSONB decoding as well.
            while bytes(&response) > budget {
                let items = response["items"].as_array_mut().expect("page items");
                items.pop();
                if items.is_empty() {
                    return if auto { Ok(None) } else { Err(OVERSIZED) };
                }
                response["next_offset"] = json!(next_offset(total, offset, items.len()));
            }
            return Ok(Some(response));
        }
        if auto { Ok(None) } else { Err(OVERSIZED) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(tool: &str, description: &str, schema: &Value) -> ScoringRow {
        let (parameter_names, parameter_descriptions) = parameter_text(schema);
        ScoringRow {
            connector_id: Uuid::nil(),
            scope: "workspace".into(),
            connector: "source".into(),
            tool: tool.into(),
            description: description.into(),
            parameter_names,
            parameter_descriptions,
        }
    }

    fn head(tool: &str, description: &str, schema: &Value) -> ToolHead {
        ToolHead {
            connector_id: Uuid::nil(),
            scope: "workspace".into(),
            connector: "source".into(),
            tool: tool.into(),
            description: description.into(),
            schema_bytes: i32::try_from(bytes(schema)).unwrap(),
            annotation_bytes: 0,
        }
    }

    #[test]
    fn search_ranks_exact_names_then_coverage_then_field() {
        let dataset = || {
            [
                row("getHTTPServer", "HTTP", &json!({})),
                row("get_http", "Server", &json!({})),
                row(
                    "secondary",
                    "",
                    &json!({"$defs":{"a":{"items":{"properties":{"HTTPServer":{"description":"Look up zebra"}}}}}}),
                ),
            ]
        };
        let rank = |query: &str| {
            let mut ranks = BinaryHeap::new();
            for row in dataset() {
                if let Some(score) = score(&row, &fold(query), &words(query)) {
                    keep_rank(&mut ranks, 3, RankedTool::new(row, score));
                }
            }
            ranks
                .into_sorted_vec()
                .into_iter()
                .map(|row| row.tool)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            rank("HTTP server"),
            ["getHTTPServer", "get_http", "secondary"]
        );
        assert_eq!(rank("GET_HTTP")[0], "get_http");
        assert_eq!(rank("zebra"), ["secondary"]);
    }

    #[test]
    fn discovery_budgets_are_utf8_bytes_and_entries_are_atomic() {
        let schema = json!({"properties":{"text":{"description":"界".repeat(6000)}}});
        let large = head("large", &"界".repeat(600), &schema);
        let annotation = json!({"title": "Read \"界\""});
        let instruction = "Use \"界\"".to_owned();
        let instructions = HashMap::from([(
            Uuid::nil(),
            i32::try_from(bytes(&json!(instruction))).unwrap(),
        )]);
        let heads: Vec<_> = (0..3)
            .map(|i| {
                let mut head = head(&format!("entry-{i}"), "", &schema);
                head.annotation_bytes = i32::try_from(bytes(&annotation)).unwrap();
                head
            })
            .collect();
        let items = heads[..2]
            .iter()
            .map(|head| {
                let mut item = entry(head, true);
                item["input_schema"] = schema.clone();
                item["annotations"] = annotation.clone();
                item["server_instructions"] = json!(instruction);
                item
            })
            .collect();
        let wire_bytes = bytes(&envelope(true, 3, Some(2), items));
        assert_eq!(
            fitting_prefix(&heads, true, 3, 0, &instructions, wire_bytes),
            2
        );
        assert_eq!(
            fitting_prefix(&heads, true, 3, 0, &instructions, wire_bytes - 1),
            1
        );
        assert_eq!(
            fitting_prefix(&heads, true, 3, 0, &instructions, PAGE_BYTES),
            3
        );
        assert_eq!(
            fitting_prefix(
                std::slice::from_ref(&large),
                true,
                1,
                0,
                &instructions,
                AUTO_BYTES
            ),
            0
        );
        assert_eq!(
            entry(&large, false)["description"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            DESCRIPTION_CHARS
        );
    }
}
