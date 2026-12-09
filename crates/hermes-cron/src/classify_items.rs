//! Classify candidate items by urgency; emit only the urgent ones.
//! Port of `cron/scripts/classify_items.py` @ a6d60ed (MIT, © Nous Research).
//!
//! The proactive-monitor pattern: a fetch step produces a JSON list, one
//! auxiliary `monitor` call scores the batch, and only items at or above the
//! threshold are printed. Empty stdout is the cron `[SILENT]` path; a
//! classifier failure is an error, never swallowed.
//!
//! Divergences (RULES §2):
//! - `agent.auxiliary_client.call_llm` is injected as `classify`; this crate
//!   never fakes a model response. Argparse and stdin/file reading belong to
//!   the CLI lane; this module owns item, prompt, score, and output behavior.
//! - Python id/title/score stringification of composite values is rendered as
//!   compact JSON here; scalars (the upstream contract's useful case) match.
//! - Non-dict entries in an `items` array are skipped instead of raising.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};
use thiserror::Error;

/// `--threshold` default (`classify_items.py:116`).
pub const DEFAULT_THRESHOLD: i64 = 7;

const ID_KEYS: [&str; 5] = ["id", "guid", "message_id", "url", "link"];
const VIEW_KEYS: [&str; 8] = [
    "title", "subject", "summary", "text", "body", "from", "sender", "url",
];
const PROMPT_SUFFIX: &str =
    "\nReturn the JSON array of scores now (one object per item, same order).";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Text,
    Json,
}

impl OutputFormat {
    /// `--format` choices; anything else is an argparse error at the CLI edge.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "text" => Some(Self::Text),
            "json" => Some(Self::Json),
            _ => None,
        }
    }
}

#[derive(Debug, Error)]
pub enum ClassifyError {
    #[error("classify_items: input is not valid JSON: {0}")]
    InvalidJson(String),
    #[error("classify_items: expected a JSON list or {{items: [...]}}")]
    InvalidShape,
    #[error("classify_items: classifier call failed: {0}")]
    Classifier(String),
}

impl ClassifyError {
    /// Script exit code: 2 for bad input, 4 for a broken classifier. Upstream
    /// code 3 is a Python import failure with no Rust analog.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::InvalidJson(_) | Self::InvalidShape => 2,
            Self::Classifier(_) => 4,
        }
    }
}

/// `_load_items`: stdin/file JSON text → item objects.
pub fn load_items(input: &str) -> Result<Vec<Map<String, Value>>, ClassifyError> {
    let raw = input.trim();
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let data: Value =
        serde_json::from_str(raw).map_err(|e| ClassifyError::InvalidJson(e.to_string()))?;
    match data {
        Value::Object(object) => {
            let wrapped = match object.get("items") {
                Some(Value::Array(items)) => Some(items.clone()),
                _ => None,
            };
            if let Some(items) = wrapped {
                return Ok(objects(items));
            }
            Ok(vec![object])
        }
        Value::Array(items) => Ok(objects(items)),
        _ => Err(ClassifyError::InvalidShape),
    }
}

fn objects(items: Vec<Value>) -> Vec<Map<String, Value>> {
    items
        .into_iter()
        .filter_map(|item| match item {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .collect()
}

/// `_item_id`: first truthy `id`/`guid`/`message_id`/`url`/`link`, else
/// `item-{index}`.
pub fn item_id(item: &Map<String, Value>, index: usize) -> String {
    first_truthy(item, &ID_KEYS)
        .map(python_str)
        .unwrap_or_else(|| format!("item-{index}"))
}

/// `_build_prompt`: criteria header plus a compact view of salient fields.
pub fn build_prompt(items: &[Map<String, Value>], criteria: &str) -> String {
    let mut lines = vec![
        format!("USER IMPORTANCE CRITERIA:\n{criteria}\n"),
        "ITEMS:".to_owned(),
    ];
    for (i, item) in items.iter().enumerate() {
        let view: Map<String, Value> = VIEW_KEYS
            .iter()
            .filter_map(|key| {
                item.get(*key)
                    .map(|value| ((*key).to_owned(), value.clone()))
            })
            .collect();
        let view = if view.is_empty() { item.clone() } else { view };
        let rendered = python_json(&Value::Object(view));
        let truncated: String = rendered.chars().take(1200).collect();
        lines.push(format!("[{i}] {truncated}"));
    }
    lines.push(PROMPT_SUFFIX.to_owned());
    lines.join("\n")
}

/// `_parse_scores`: tolerate markdown fences and a trailing `...[..]...`
/// fragment; unparseable or out-of-range scores are dropped.
pub fn parse_scores(content: &str, n_items: usize) -> BTreeMap<usize, Value> {
    let mut text = content.trim();
    if text.starts_with("```") {
        text = text.trim_matches('`');
        if let Some((_, rest)) = text.split_once('\n') {
            text = rest;
        }
    }
    let parsed = match serde_json::from_str::<Value>(text) {
        Ok(value) => value,
        Err(_) => {
            let start = text.find('[');
            let end = text.rfind(']');
            match (start, end) {
                (Some(start), Some(end)) if end > start => {
                    match serde_json::from_str::<Value>(&text[start..=end]) {
                        Ok(value) => value,
                        Err(_) => {
                            eprintln!("classify_items: could not parse classifier output");
                            return BTreeMap::new();
                        }
                    }
                }
                _ => {
                    eprintln!("classify_items: classifier returned no JSON array");
                    return BTreeMap::new();
                }
            }
        }
    };
    let Value::Array(arr) = parsed else {
        return BTreeMap::new();
    };
    let mut scores = BTreeMap::new();
    for obj in arr {
        let Value::Object(map) = obj else {
            continue;
        };
        let Some(index) = map.get("index").and_then(python_int) else {
            continue;
        };
        if index >= 0 && (index as usize) < n_items {
            scores.insert(index as usize, Value::Object(map));
        }
    }
    scores
}

/// Apply the threshold: one row per item with an integer score at or above it.
pub fn surfaced<'a>(
    items: &'a [Map<String, Value>],
    scores: &'a BTreeMap<usize, Value>,
    threshold: i64,
) -> Vec<(usize, &'a Map<String, Value>, &'a Value)> {
    items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let score = scores.get(&i)?;
            let value = score.get("score").and_then(python_int)?;
            (value >= threshold).then_some((i, item, score))
        })
        .collect()
}

/// `_render_text`: `## [score/10] title` blocks with optional URL and reason.
pub fn render_text(rows: &[(usize, &Map<String, Value>, &Value)]) -> String {
    rows.iter()
        .map(|(i, item, score)| {
            let title = first_truthy(item, &["title", "subject", "summary"])
                .map(python_str)
                .unwrap_or_else(|| item_id(item, *i));
            let mut block = format!(
                "## [{}/10] {title}",
                score
                    .get("score")
                    .map(python_str)
                    .unwrap_or_else(|| "None".to_owned())
            );
            if let Some(url) = first_truthy(item, &["url", "link"]) {
                block = format!("{block}\n{}", python_str(url));
            }
            if let Some(reason) = score.get("reason").filter(|value| is_truthy(value)) {
                block = format!("{block}\n_{}_", python_str(reason));
            }
            block
        })
        .collect::<Vec<String>>()
        .join("\n\n")
}

/// `--format json`: id/score/reason/item rows, pretty-printed with 2 spaces.
pub fn render_json(rows: &[(usize, &Map<String, Value>, &Value)]) -> String {
    let out: Vec<Value> = rows
        .iter()
        .map(|(i, item, score)| {
            json!({
                "id": item_id(item, *i),
                "score": score.get("score").cloned().unwrap_or(Value::Null),
                "reason": score.get("reason").cloned().unwrap_or_else(|| json!("")),
                "item": *item,
            })
        })
        .collect();
    serde_json::to_string_pretty(&Value::Array(out)).expect("serde_json values serialize")
}

/// `main`: load, prompt, score, surface, render. Empty input or no surfaced
/// items yields empty stdout (the cron `[SILENT]` path).
pub fn classify<F, E>(
    input: &str,
    criteria: &str,
    threshold: i64,
    format: OutputFormat,
    classifier: F,
) -> Result<String, ClassifyError>
where
    F: FnOnce(&str) -> Result<String, E>,
    E: std::fmt::Display,
{
    let items = load_items(input)?;
    if items.is_empty() {
        return Ok(String::new());
    }
    let prompt = build_prompt(&items, criteria);
    let content = classifier(&prompt).map_err(|e| ClassifyError::Classifier(e.to_string()))?;
    let scores = parse_scores(&content, items.len());
    let rows = surfaced(&items, &scores, threshold);
    if rows.is_empty() {
        return Ok(String::new());
    }
    let body = match format {
        OutputFormat::Text => render_text(&rows),
        OutputFormat::Json => render_json(&rows),
    };
    Ok(format!("{body}\n"))
}

fn first_truthy<'a>(item: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter()
        .find_map(|key| item.get(*key).filter(|value| is_truthy(value)))
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => match number.as_f64() {
            Some(value) => value != 0.0,
            None => true,
        },
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Python `isinstance(value, int)`; JSON floats are excluded, booleans are not.
fn python_int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::Bool(flag) => Some(i64::from(*flag)),
        _ => None,
    }
}

fn python_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => {
            if *flag {
                "True".to_owned()
            } else {
                "False".to_owned()
            }
        }
        Value::Null => "None".to_owned(),
        _ => python_json(value),
    }
}

/// `json.dumps(..., ensure_ascii=False)`: separators include a space after
/// `,` and `:`; serde_json handles string escaping and unicode.
fn python_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(key, value)| format!("{}: {}", python_string(key), python_json(value)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(python_json).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::String(text) => python_string(text),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_owned(),
    }
}

fn python_string(text: &str) -> String {
    serde_json::to_string(text).expect("string serialization cannot fail")
}
