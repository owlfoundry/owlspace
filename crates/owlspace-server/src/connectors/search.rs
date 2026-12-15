//! Deterministic tool search and whole-entry pagination.

use std::{cmp::Reverse, collections::BTreeSet};

use serde::Deserialize;
use serde_json::{Value, json};
use unicase::UniCase;

use super::{Error, ToolRow, scope_from_db};

const PAGE_BYTES: usize = 32_768;
const AUTO_BYTES: usize = 8192;
const DESCRIPTION_CHARS: usize = 256;

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Detail {
    #[default]
    Auto,
    Summary,
    Full,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct PageOptions {
    pub detail: Detail,
    pub offset: usize,
    pub limit: Option<usize>,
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

fn parameter_text(schema: &Value) -> (String, String) {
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

fn keyword_rank(tokens: &BTreeSet<String>, row: &ToolRow) -> (usize, [usize; 10]) {
    if tokens.is_empty() {
        return (0, [0; 10]);
    }
    let (names, descriptions) = parameter_text(&row.input_schema);
    let fields = [
        row.tool.as_str(),
        &row.description,
        &row.connector,
        &names,
        &descriptions,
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

fn entry(row: &ToolRow, full: bool) -> Value {
    let scope = scope_from_db(&row.scope);
    let mut entry = json!({"scope": scope, "connector": row.connector, "tool": row.tool,
        "description": if full { row.description.clone() } else { description(&row.description) }});
    if full {
        entry["input_schema"] = row.input_schema.clone();
        if let Some(annotations) = &row.annotations {
            entry["annotations"] = annotations.clone();
        }
        if let Some(instructions) = &row.server_instructions {
            entry["server_instructions"] = json!(instructions);
        }
    }
    entry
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

pub(crate) fn page(rows: Vec<ToolRow>, query: &str, options: PageOptions) -> Result<Value, Error> {
    let limit = options.limit.unwrap_or(50);
    if !(1..=50).contains(&limit) {
        return Err(Error::Invalid("limit must be between 1 and 50"));
    }
    let query = query.trim();
    let tokens = words(query);
    let folded_query = fold(query);
    let mut ranked = rows
        .into_iter()
        .filter_map(|row| {
            let exact = !query.is_empty() && fold(&row.tool) == folded_query;
            let (coverage, buckets) = keyword_rank(&tokens, &row);
            (query.is_empty() || exact || coverage > 0)
                .then_some((Reverse((exact, coverage, buckets)), row))
        })
        .collect::<Vec<_>>();
    if !query.is_empty() && tokens.is_empty() && ranked.is_empty() {
        return Err(Error::Invalid(
            "supply operation keywords or an exact tool name; use an empty query to browse",
        ));
    }
    ranked.sort_unstable_by(|(a, left), (b, right)| {
        a.cmp(b).then_with(|| {
            (scope_from_db(&left.scope), &left.connector, &left.tool).cmp(&(
                scope_from_db(&right.scope),
                &right.connector,
                &right.tool,
            ))
        })
    });
    let total = ranked.len();
    let full = match options.detail {
        Detail::Summary => false,
        Detail::Full => true,
        Detail::Auto => {
            if options.offset == 0
                && let [(Reverse((true, _, _)), row)] = ranked.as_slice()
                && row.schema_bytes <= i32::try_from(AUTO_BYTES).expect("constant fits i32")
            {
                let response = envelope(true, total, None, vec![entry(row, true)]);
                if bytes(&response) <= AUTO_BYTES {
                    return Ok(response);
                }
            }
            false
        }
    };
    let next_offset = |count| {
        let offset = options.offset.saturating_add(count);
        (offset < total).then_some(offset)
    };
    let mut response = envelope(full, total, next_offset(0), Vec::new());
    for (_, row) in ranked.iter().skip(options.offset).take(limit) {
        let items = response["items"].as_array_mut().expect("page items");
        items.push(entry(row, full));
        let count = items.len();
        response["next_offset"] = json!(next_offset(count));
        if bytes(&response) > PAGE_BYTES {
            if count == 1 {
                return Err(Error::Invalid(
                    "the complete tool entry exceeds the discovery response budget; request summary detail or reduce the upstream definition",
                ));
            }
            response["items"].as_array_mut().expect("page items").pop();
            response["next_offset"] = json!(next_offset(count - 1));
            break;
        }
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, description: &str, schema: Value) -> ToolRow {
        ToolRow {
            scope: "workspace".into(),
            connector: "source".into(),
            tool: name.into(),
            description: description.into(),
            schema_bytes: i32::try_from(bytes(&schema)).unwrap(),
            input_schema: schema,
            annotations: None,
            server_instructions: Some("Follow source instructions".into()),
        }
    }

    #[test]
    fn search_ranks_exact_names_then_coverage_then_field() {
        let dataset = || {
            vec![
                row("getHTTPServer", "HTTP", json!({})),
                row("get_http", "Server", json!({})),
                row(
                    "secondary",
                    "",
                    json!({"$defs":{"a":{"items":{"properties":{"HTTPServer":{"description":"Look up zebra"}}}}}}),
                ),
            ]
        };
        let result = page(dataset(), "HTTP server", PageOptions::default()).unwrap();
        assert_eq!(result["items"][0]["tool"], "getHTTPServer");
        assert_eq!(result["items"][1]["tool"], "get_http");
        assert_eq!(result["items"][2]["tool"], "secondary");
        let result = page(dataset(), "GET_HTTP", PageOptions::default()).unwrap();
        assert_eq!(result["items"][0]["tool"], "get_http");
        assert_eq!(
            page(dataset(), "zebra", PageOptions::default()).unwrap()["total"],
            1
        );
        assert_eq!(
            page(dataset(), "GETHTTPSERVER", PageOptions::default()).unwrap()["detail"],
            "full"
        );
    }

    #[test]
    fn discovery_budgets_are_utf8_bytes_and_entries_are_atomic() {
        let schema = json!({"properties":{"text":{"description":"界".repeat(5000)}}});
        let result = page(
            vec![row("large", "界".repeat(400).as_str(), schema.clone())],
            "large",
            PageOptions::default(),
        )
        .unwrap();
        assert_eq!(result["detail"], "summary");
        assert_eq!(
            result["items"][0]["description"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            DESCRIPTION_CHARS
        );
        let result = page(
            (0..3)
                .map(|i| row(&format!("entry-{i}"), "", schema.clone()))
                .collect(),
            "",
            PageOptions {
                detail: Detail::Full,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(result["next_offset"], 2);
        assert_eq!(result["items"][1]["input_schema"], schema);
        assert!(bytes(&result) <= PAGE_BYTES);
    }
}
