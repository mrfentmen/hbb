//! `tool_search` bridge envelope: the model-visible `tool_search` /
//! `tool_describe` / `tool_call` surface.
//!
//! PARITY: `tools/tool_search.py` @ a6d60ed is a 34-LOC generated shim that
//! forwards to `tools.deferral` (bridge names from
//! `tools/tool_search_catalog.py`). The real behavior therefore lives in
//! `tools/deferral.py`; this module ports its registry-free envelope surface:
//! the bridge names, the bridge predicate, the description clip, the token
//! estimate, and the `tool_call` argument normalizer with its batch error.
//! Catalog search (BM25), bridge dispatch, deferred-arg validation, and
//! `resolve_underlying_call` need the registry/config/connector seams and
//! stay a future `deferral` port.

use serde_json::Value;

/// Model-visible search tool: finds deferred tools by keyword query.
pub const TOOL_SEARCH_NAME: &str = "tool_search";
/// Model-visible describe tool: loads schemas for searched tool names.
pub const TOOL_DESCRIBE_NAME: &str = "tool_describe";
/// Model-visible invoke tool: calls deferred tools by exact name.
pub const TOOL_CALL_NAME: &str = "tool_call";

/// The three bridge names, in upstream `BRIDGE_TOOL_NAMES` build order.
pub const BRIDGE_TOOL_NAMES: [&str; 3] = [TOOL_SEARCH_NAME, TOOL_DESCRIBE_NAME, TOOL_CALL_NAME];

/// Chars-per-token rule of thumb (`tool_search_catalog.CHARS_PER_TOKEN`);
/// 4.0 slightly underestimates, so fewer false activations.
pub const CHARS_PER_TOKEN: f64 = 4.0;

/// Description clip cap (`deferral._clip_description`): 500 keeps 9 in 10
/// vendor connector descriptions whole.
pub const DESCRIPTION_CLIP_CAP: usize = 500;

/// Echo cap (`deferral._ECHO_ARGS_MAX_CHARS`): batch-error payloads longer
/// than this collapse to `{...}` so the correction stays readable.
pub const ECHO_ARGS_MAX_CHARS: usize = 1500;

/// Per-call query cap (`deferral._MAX_QUERIES_PER_CALL`): the connector
/// search route answers 7 use cases per request and 502s on 8+.
pub const MAX_QUERIES_PER_CALL: usize = 7;

/// Per-call describe cap (`deferral._MAX_DESCRIBE_NAMES_PER_CALL`).
pub const MAX_DESCRIBE_NAMES_PER_CALL: usize = 10;

/// True for the three bridge names (`deferral.is_bridge_tool`).
pub fn is_bridge_tool(name: &str) -> bool {
    BRIDGE_TOOL_NAMES.contains(&name)
}

/// Cap a record description, marking the cut so it reads as deliberate
/// (`deferral._clip_description`): a bare slice ends mid-word and looks like
/// corruption; the ellipsis says `tool_describe` has the rest.
pub fn clip_description(text: &str) -> String {
    if text.chars().count() <= DESCRIPTION_CLIP_CAP {
        return text.to_string();
    }
    let head: String = text.chars().take(DESCRIPTION_CLIP_CAP).collect();
    format!("{head}…")
}

/// Token cost via the chars/4 rule (`deferral.estimate_tokens_from_schemas`);
/// order-of-magnitude precision suffices for the listing budget.
pub fn estimate_tokens_from_schemas(tool_defs: &[Value]) -> u64 {
    let chars: usize = tool_defs
        .iter()
        .map(|td| {
            serde_json::to_string(td)
                .unwrap_or_else(|_| td.to_string())
                .len()
        })
        .sum();
    (chars as f64 / CHARS_PER_TOKEN).ceil() as u64
}

/// One normalized `tool_call` invocation
/// (`deferral.normalize_tool_call_entries` entries).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCallEntry {
    pub name: String,
    pub arguments: Value,
}

/// Normalize `tool_call` arguments into a calls list.
///
/// Accepts the advertised batch shape `{"calls": [{"name", "arguments"}]}`
/// and, tolerantly, the legacy single shape `{"name": ..., "arguments": ...}`
/// (one call is a batch of one). Each entry's `arguments` is coerced to an
/// object (JSON strings parsed, missing/null/blank → `{}`). Returns the
/// entries or the exact upstream rejection string.
pub fn normalize_tool_call_entries(args: &Value) -> Result<Vec<ToolCallEntry>, String> {
    let raw_calls: Vec<Value> = match args.get("calls") {
        None => {
            // Legacy single shape.
            let name = entry_name(args.get("name")).trim().to_string();
            if name.is_empty() {
                return Err(
                    "tool_call requires 'calls' (an array of {name, arguments})".to_string(),
                );
            }
            vec![single_entry(args)]
        }
        Some(Value::String(s)) => {
            // The model emitted the batch envelope itself as a JSON string.
            let parsed: Value = serde_json::from_str(s)
                .map_err(|e| format!("tool_call 'calls' is not valid JSON: {e}"))?;
            coerce_calls_value(&parsed)?
        }
        Some(other) => coerce_calls_value(other)?,
    };
    if raw_calls.is_empty() {
        return Err("tool_call 'calls' must be a non-empty array of {name, arguments}".to_string());
    }

    let mut entries = Vec::with_capacity(raw_calls.len());
    for (position, raw) in raw_calls.iter().enumerate() {
        let entry = raw.as_object().ok_or_else(|| {
            format!("tool_call calls[{position}] must be an object with 'name' and 'arguments'")
        })?;
        let name = entry_name(entry.get("name")).trim().to_string();
        if name.is_empty() {
            return Err(format!("tool_call calls[{position}] requires a 'name'"));
        }
        if is_bridge_tool(&name) {
            return Err(format!(
                "tool_call cannot invoke '{name}' (it is itself a bridge tool)"
            ));
        }
        let arguments = match entry.get("arguments") {
            None | Some(Value::Null) => Value::Object(Default::default()),
            Some(Value::String(s)) if s.trim().is_empty() => {
                // "" is how some OpenAI-compatible gateways spell "no
                // arguments" for a parameterless tool; a missing required
                // param still surfaces via schema validation, not a parse error.
                Value::Object(Default::default())
            }
            Some(Value::String(s)) => serde_json::from_str(s).map_err(|e| {
                format!("tool_call calls[{position}].arguments is not valid JSON: {e}")
            })?,
            Some(v) if v.is_object() => v.clone(),
            Some(_) => {
                return Err(format!(
                    "tool_call calls[{position}].arguments must be an object"
                ));
            }
        };
        entries.push(ToolCallEntry { name, arguments });
    }
    Ok(entries)
}

/// `str(raw.get("name") or "")`: strings pass through, numbers and
/// booleans stringify as Python would, everything else is no name.
fn entry_name(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        _ => String::new(),
    }
}

/// Wrap one legacy single-shape args object as a one-item calls list.
fn single_entry(args: &Value) -> Value {
    Value::Object({
        let mut map = serde_json::Map::new();
        map.insert(
            "name".to_string(),
            args.get("name").cloned().unwrap_or(Value::Null),
        );
        map.insert(
            "arguments".to_string(),
            args.get("arguments").cloned().unwrap_or(Value::Null),
        );
        map
    })
}

/// Coerce a parsed `calls` value: a bare object is one call, an array is the
/// batch; anything else (or an empty array, checked by the caller) is rejected.
fn coerce_calls_value(raw_calls: &Value) -> Result<Vec<Value>, String> {
    match raw_calls {
        Value::Array(items) => Ok(items.clone()),
        Value::Object(_) => Ok(vec![raw_calls.clone()]),
        _ => Err("tool_call 'calls' must be a non-empty array of {name, arguments}".to_string()),
    }
}

/// Rejection for a multi-entry batch naming a local tool
/// (`deferral.local_batch_error`). Restates the valid shape with the caller's
/// OWN first entry: small models re-send an identical batch when told only
/// the constraint, and the echoed payload is what gets them unstuck.
pub fn local_batch_error(entries: &[ToolCallEntry]) -> String {
    let first = &entries[0];
    let dumped = serde_json::to_string(&first.arguments).unwrap_or_else(|_| "{}".to_string());
    let echoed = if dumped.len() > ECHO_ARGS_MAX_CHARS {
        "{...}".to_string()
    } else {
        dumped
    };
    let name = serde_json::to_string(&first.name).unwrap_or_else(|_| "\"\"".to_string());
    let retry = format!("{{\"calls\":[{{\"name\":{name},\"arguments\":{echoed}}}]}}");
    let remaining = if entries.len() > 1 {
        format!(
            " then issue the remaining {} call(s) as separate tool_call invocations",
            entries.len() - 1
        )
    } else {
        String::new()
    };
    format!(
        "tool_call takes exactly one entry for local tools; you sent {}. \
         Retry with only: {retry}{remaining}. Only connectors__ names may be batched together.",
        entries.len()
    )
}
