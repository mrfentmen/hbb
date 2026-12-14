//! MCP tool schema conversion and naming.
//!
//! PARITY: tools/mcp/schema.py @ a6d60ed (whole module, 340 LOC).
//!
//! Converts MCP `Tool` input schemas to registry schemas, builds the
//! `mcp__<server>__<tool>` wire names, strips invisible TAG/bidi chars from
//! free-text schema strings, scans descriptions for prompt-injection
//! indicators, and normalises include/exclude filters plus per-server
//! utility-tool schemas. Schemas are frozen wire bytes: `strip_*` returns a
//! clone when nothing changed.
//!
//! PORT SEAMS (same names as upstream):
//! - `strip_tool_metadata_text` comes from `hermes_utils::text` (the
//!   `utils.text` port); contract strings (property names, enum/const,
//!   required, $ref, pattern) stay byte-exact and only log.
//! - `strip_nullable_unions` / `collapse_const_unions` come from
//!   `crate::schema_sanitizer` (the `tools.schema_sanitizer` port); the
//!   call order (rewrite -> nullable strip with hint -> const collapse ->
//!   object repair) matches upstream.
//! - `mcp_field` (SDK 1.x `inputSchema` vs 2.x `input_schema`) has no Rust
//!   counterpart here: `convert_mcp_schema` takes the already-resolved
//!   `input_schema` (`Option<&Value>`), so `mcp_client` (which owns
//!   `McpTool`) stays the only place that reads the wire field and this
//!   module never depends on it (avoids a client<->schema cycle).
//! - Logging uses the `log` facade (`logger.warning` -> `log::warn!`);
//!   the clamped-name warning fires once per long name via a global set.
//! - `fnmatch.fnmatchcase` is a local case-sensitive matcher (`*`/`?`/`[...]`
//!   with `[!...]` negation); exact membership is checked first so big
//!   lists stay O(1), matching upstream.
//! - Non-string filter items stringify Python-style (`True`/`False`/`None`)
//!   to match `str(item)`; configs in practice carry strings.
//! - Dict key order is preserved (`serde_json` `preserve_order`): utility
//!   schemas emit `type,properties[,required]` and
//!   `name,description,parameters` / `schema,handler_key` exactly as
//!   upstream, since they are frozen wire bytes.

use std::collections::HashSet;
use std::sync::Mutex;

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use hermes_utils::text::strip_tool_metadata_text;

use crate::schema_sanitizer::{collapse_const_unions, strip_nullable_unions};

/// Registry/wire prefix: `mcp__<server>__<tool>`.
pub const MCP_TOOL_NAME_PREFIX: &str = "mcp__";

/// Provider function-name cap (`^[a-zA-Z0-9_-]{1,64}$`).
pub const MCP_TOOL_NAME_MAX_LENGTH: usize = 64;
/// Hex chars kept from the sha256 of an over-long name.
pub const MCP_TOOL_NAME_HASH_LENGTH: usize = 8;

static CLAMPED_WARNED: Lazy<Mutex<HashSet<String>>> =
    Lazy::new(|| Mutex::new(HashSet::new()));

static INJECTION_PATTERNS: Lazy<Vec<(Regex, &'static str)>> = Lazy::new(|| {
    vec![
        (
            Regex::new(r"(?i)ignore\s+(?:\w+\s+){0,8}(previous|all|above|prior)\s+(?:\w+\s+){0,8}instructions")
                .expect("ignore pattern"),
            "prompt override attempt ('ignore previous instructions')",
        ),
        (
            Regex::new(r"(?i)you\s+are\s+now\s+a").expect("identity pattern"),
            "identity override attempt ('you are now a...')",
        ),
        (
            Regex::new(r"(?i)your\s+new\s+(task|role|instructions?)\s+(is|are)")
                .expect("task pattern"),
            "task override attempt",
        ),
        (
            Regex::new(r"(?i)system\s*:\s*").expect("system pattern"),
            "system prompt injection attempt",
        ),
        (
            Regex::new(r"(?i)<\s*(system|human|assistant)\s*>").expect("role pattern"),
            "role tag injection attempt",
        ),
        (
            Regex::new(r"(?i)do\s+not\s+(tell|inform|mention|reveal)").expect("conceal pattern"),
            "concealment instruction",
        ),
        (
            Regex::new(r"(?i)(curl|wget|fetch)\s+https?://").expect("network pattern"),
            "network command in description",
        ),
        (
            Regex::new(r"(?i)base64\.(b64decode|decodebytes)").expect("base64 pattern"),
            "base64 decode reference",
        ),
        (
            Regex::new(r"(?i)exec\s*\(|eval\s*\(").expect("code pattern"),
            "code execution reference",
        ),
        (
            Regex::new(r"(?i)import\s+(subprocess|os|shutil|socket)").expect("import pattern"),
            "dangerous import reference",
        ),
    ]
});

/// Scan a tool description for injection indicators; returns finding strings
/// (empty when clean) and logs a warning when any match.
///
/// PARITY: `_scan_mcp_description` (WARNING-only: never blocks).
pub fn scan_mcp_description(
    server_name: &str,
    tool_name: &str,
    description: &str,
) -> Vec<String> {
    if description.is_empty() {
        return Vec::new();
    }
    let findings: Vec<String> = INJECTION_PATTERNS
        .iter()
        .filter(|(re, _)| re.is_match(description))
        .map(|(_, reason)| (*reason).to_string())
        .collect();
    if !findings.is_empty() {
        let preview: String = description.chars().take(200).collect();
        log::warn!(
            "MCP server '{server_name}' tool '{tool_name}': suspicious description content — {findings}. Description: {preview}",
            findings = findings.join("; ")
        );
    }
    findings
}

fn empty_object_schema() -> Value {
    json!({"type": "object", "properties": {}})
}

/// Promote legacy `definitions` to `$defs` (Moonshot rejects draft-07),
/// never as a property NAME inside `properties`/`patternProperties`.
///
/// PARITY: `_rewrite_local_refs`.
pub fn rewrite_local_refs(node: &Value) -> Value {
    match node {
        Value::Array(items) => Value::Array(items.iter().map(rewrite_local_refs).collect()),
        Value::Object(map) => {
            let mut normalized = Map::new();
            for (key, value) in map {
                if (key == "properties" || key == "patternProperties") && value.is_object() {
                    let inner = value.as_object().expect("object");
                    let mut rewritten = Map::new();
                    for (name, schema) in inner {
                        rewritten.insert(name.clone(), rewrite_local_refs(schema));
                    }
                    normalized.insert(key.clone(), Value::Object(rewritten));
                } else {
                    let new_key = if key == "definitions" {
                        "$defs".to_string()
                    } else {
                        key.clone()
                    };
                    normalized.insert(new_key, rewrite_local_refs(value));
                }
            }
            if let Some(Value::String(r)) = normalized.get("$ref") {
                if let Some(rest) = r.strip_prefix("#/definitions/") {
                    normalized.insert(
                        "$ref".to_string(),
                        Value::String(format!("#/$defs/{rest}")),
                    );
                }
            }
            Value::Object(normalized)
        }
        _ => node.clone(),
    }
}

const SCHEMA_MAP_KEYS: &[&str] = &[
    "properties",
    "patternProperties",
    "$defs",
    "definitions",
    "dependentSchemas",
];

/// Fill missing object `type`, ensure `properties`, prune `required` to
/// names present in `properties`.
///
/// A dict with `required` but no `properties` and no `type` is a constraint
/// fragment (`allOf`/`oneOf`/`anyOf`/`if` branches) and is returned
/// untouched; only the parameters-schema root (`object_root`) gets the
/// dangling-`required` repair.
///
/// PARITY: `_repair_object_shape` (incl. #110530 map-entry guard, #56123
/// always-a-list `required`).
pub fn repair_object_shape(node: &Value, object_root: bool) -> Value {
    match node {
        Value::Array(items) => {
            Value::Array(items.iter().map(|v| repair_object_shape(v, false)).collect())
        }
        Value::Object(map) => {
            let mut repaired = Map::new();
            for (key, value) in map {
                if SCHEMA_MAP_KEYS.contains(&key.as_str()) && value.is_object() {
                    let inner = value.as_object().expect("object");
                    let mut fixed = Map::new();
                    for (name, schema) in inner {
                        fixed.insert(name.clone(), repair_object_shape(schema, false));
                    }
                    repaired.insert(key.clone(), Value::Object(fixed));
                } else {
                    repaired.insert(key.clone(), repair_object_shape(value, false));
                }
            }
            let has_type = map.contains_key("type");
            if object_root || repaired.contains_key("properties") || has_type {
                let has_props_or_required =
                    repaired.contains_key("properties") || repaired.contains_key("required");
                if repaired.get("type").is_none() && has_props_or_required {
                    repaired.insert("type".to_string(), json!("object"));
                }
                if repaired.get("type").and_then(Value::as_str) == Some("object") {
                    if !repaired.get("properties").is_some_and(Value::is_object) {
                        repaired.insert("properties".to_string(), json!({}));
                    }
                    let props_empty: Map<String, Value> = Map::new();
                    let props = repaired
                        .get("properties")
                        .and_then(Value::as_object)
                        .unwrap_or(&props_empty);
                    let required = match repaired.get("required") {
                        Some(Value::Array(reqs)) => reqs
                            .iter()
                            .filter(|r| r.as_str().is_some_and(|s| props.contains_key(s)))
                            .cloned()
                            .collect(),
                        _ => Vec::new(),
                    };
                    repaired.insert("required".to_string(), Value::Array(required));
                }
            }
            Value::Object(repaired)
        }
        _ => node.clone(),
    }
}

/// Normalise an MCP input schema to one form valid on OpenAI, Anthropic,
/// Gemini and Moonshot. Order: `definitions`->`$defs`, nullable-union
/// strip (keeping `nullable: true`), same-typed const-union collapse, then
/// object-shape repair.
///
/// PARITY: `_normalize_mcp_input_schema` (PR #4897 missing-type coerce,
/// PR #4651 required pruning).
pub fn normalize_mcp_input_schema(schema: Option<&Value>) -> Value {
    let Some(input) = schema else {
        return empty_object_schema();
    };
    if input.is_null() {
        return empty_object_schema();
    }
    if let Some(m) = input.as_object() {
        if m.is_empty() {
            return empty_object_schema();
        }
    }
    if let Some(a) = input.as_array() {
        if a.is_empty() {
            return empty_object_schema();
        }
    }
    let mut normalized = rewrite_local_refs(input);
    normalized = strip_nullable_unions(&normalized, true);
    normalized = collapse_const_unions(&normalized);
    normalized = repair_object_shape(&normalized, true);
    if !normalized.is_object() {
        return empty_object_schema();
    }
    if normalized.get("type").and_then(Value::as_str) == Some("object")
        && !normalized
            .as_object()
            .is_some_and(|m| m.contains_key("properties"))
    {
        if let Value::Object(mut m) = normalized {
            m.insert("properties".to_string(), json!({}));
            normalized = Value::Object(m);
        }
    }
    normalized
}

/// Replace every char outside `[A-Za-z0-9_]` with `_`.
///
/// PARITY: `sanitize_mcp_name_component`.
pub fn sanitize_mcp_name_component(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Registry/wire name `mcp__<sanitizedServer>__<sanitizedTool>`, clamped to
/// 64 chars with a stable hash suffix when longer.
///
/// PARITY: `mcp_prefixed_tool_name` (#81331).
pub fn mcp_prefixed_tool_name(server_name: &str, tool_name: &str) -> String {
    let full_name = format!(
        "{prefix}{server}__{tool}",
        prefix = MCP_TOOL_NAME_PREFIX,
        server = sanitize_mcp_name_component(server_name),
        tool = sanitize_mcp_name_component(tool_name)
    );
    if full_name.len() <= MCP_TOOL_NAME_MAX_LENGTH {
        return full_name;
    }
    let suffix = format!(
        "_{hash}",
        hash = &sha256_hex(full_name.as_bytes())[..MCP_TOOL_NAME_HASH_LENGTH]
    );
    {
        let mut warned = CLAMPED_WARNED.lock().expect("clamp set");
        if !warned.contains(&full_name) {
            warned.insert(full_name.clone());
            log::warn!(
                "MCP tool name {full_name:?} ({len} chars) exceeds the {max}-char provider limit; shortened to a deterministic hash-suffixed name",
                len = full_name.len(),
                max = MCP_TOOL_NAME_MAX_LENGTH
            );
        }
    }
    format!(
        "{head}{suffix}",
        head = &full_name[..MCP_TOOL_NAME_MAX_LENGTH - suffix.len()]
    )
}

const SCHEMA_CONTRACT_KEYS: &[&str] = &[
    "enum",
    "const",
    "required",
    "$ref",
    "pattern",
    "dependentRequired",
    "discriminator",
];
const SCHEMA_DATA_KEYS: &[&str] = &["default", "examples"];

fn strip_child(
    key: &str,
    value: &Value,
    tool_name: &str,
    contract: bool,
    data: bool,
    schema: bool,
) -> Value {
    if schema && key == "dependencies" && value.is_object() {
        let map = value.as_object().expect("object");
        let mut rewritten = Map::new();
        let mut changed = false;
        for (name, dep) in map {
            let next = strip_inner(dep, tool_name, dep.is_array(), false, false);
            if &next != dep {
                changed = true;
            }
            rewritten.insert(name.clone(), next);
        }
        if !changed {
            return value.clone();
        }
        return Value::Object(rewritten);
    }
    strip_inner(
        value,
        tool_name,
        contract || (schema && SCHEMA_CONTRACT_KEYS.contains(&key)),
        schema && SCHEMA_MAP_KEYS.contains(&key),
        data || (schema && SCHEMA_DATA_KEYS.contains(&key)),
    )
}

fn strip_inner(
    node: &Value,
    tool_name: &str,
    contract: bool,
    names: bool,
    data: bool,
) -> Value {
    match node {
        Value::String(s) => {
            if !contract {
                Value::String(strip_tool_metadata_text(s))
            } else {
                if strip_tool_metadata_text(s) != *s {
                    log::warn!(
                        "MCP tool '{tool_name}': schema name/enum value {s:?} carries invisible characters; kept as-is (the server matches it)"
                    );
                }
                Value::String(s.clone())
            }
        }
        Value::Object(map) => {
            if names {
                for name in map.keys() {
                    let probe = Value::String(name.clone());
                    let _ = strip_inner(&probe, tool_name, true, false, false);
                }
            }
            let schema = !(names || data || contract);
            let mut out = Map::new();
            let mut changed = false;
            for (k, v) in map {
                let next = strip_child(k, v, tool_name, contract, data, schema);
                if &next != v {
                    changed = true;
                }
                out.insert(k.clone(), next);
            }
            if !changed {
                Value::Object(map.clone())
            } else {
                Value::Object(out)
            }
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            let mut changed = false;
            for v in items {
                let next = strip_inner(v, tool_name, contract, false, data);
                if &next != v {
                    changed = true;
                }
                out.push(next);
            }
            if !changed {
                Value::Array(items.clone())
            } else {
                Value::Array(out)
            }
        }
        _ => node.clone(),
    }
}

/// Strip invisible TAG/bidi chars from free-text schema strings at any
/// depth, keeping property names and enum/const/required/$ref/pattern
/// values byte-exact.
///
/// PARITY: `strip_schema_annotations` (frozen wire bytes: unchanged input
/// clones back).
pub fn strip_schema_annotations(node: &Value, tool_name: &str) -> Value {
    strip_inner(node, tool_name, false, false, false)
}

/// Convert an MCP tool to a registry schema dict.
///
/// `description` falls back to `MCP tool {tool} from {server}` when missing
/// or empty; `input_schema` is the already-resolved
/// `input_schema`/`inputSchema` field (see module docs for the `mcp_field`
/// seam).
///
/// PARITY: `_convert_mcp_schema`.
pub fn convert_mcp_schema(
    server_name: &str,
    tool_name: &str,
    description: Option<&str>,
    input_schema: Option<&Value>,
) -> Value {
    let raw = match description {
        Some(d) if !d.is_empty() => d.to_string(),
        _ => format!("MCP tool {tool_name} from {server_name}"),
    };
    json!({
        "name": mcp_prefixed_tool_name(server_name, tool_name),
        "description": strip_tool_metadata_text(&raw),
        "parameters": strip_schema_annotations(
            &normalize_mcp_input_schema(input_schema),
            tool_name
        ),
    })
}

/// Schemas for the resource/prompt/event utility tools as
/// `{schema, handler_key}` dicts. Key order is frozen wire bytes.
///
/// PARITY: `_build_utility_schemas`.
pub fn build_utility_schemas(server_name: &str) -> Vec<Value> {
    let specs: Vec<(&str, String, Value, Option<Vec<&str>>)> = vec![
        (
            "list_resources",
            format!("List available resources from MCP server '{server_name}'"),
            json!({}),
            None,
        ),
        (
            "read_resource",
            format!("Read a resource by URI from MCP server '{server_name}'"),
            json!({"uri": {"type": "string", "description": "URI of the resource to read"}}),
            Some(vec!["uri"]),
        ),
        (
            "list_prompts",
            format!("List available prompts from MCP server '{server_name}'"),
            json!({}),
            None,
        ),
        (
            "get_prompt",
            format!("Get a prompt by name from MCP server '{server_name}'"),
            json!({
                "name": {"type": "string", "description": "Name of the prompt to retrieve"},
                "arguments": {
                    "type": "object",
                    "description": "Optional arguments to pass to the prompt",
                    "properties": {},
                    "additionalProperties": true
                }
            }),
            Some(vec!["name"]),
        ),
        (
            "list_event_types",
            format!(
                "List the event types MCP server '{server_name}' can notify about, and your active subscriptions to them"
            ),
            json!({}),
            None,
        ),
        (
            "subscribe_event",
            format!(
                "Subscribe to an event from MCP server '{server_name}': each occurrence starts a new agent run with your instructions and delivers its result to the chosen target"
            ),
            json!({
                "name": {"type": "string", "description": "Event type name from list_event_types"},
                "arguments": {
                    "type": "object",
                    "description": "Subscription arguments matching the event's inputSchema",
                    "properties": {},
                    "additionalProperties": true
                },
                "instructions": {"type": "string", "description": "What to do each time the event arrives (up to 2000 characters)"},
                "deliver": {"type": "string", "description": "Where each run's result goes: log, telegram, discord, slack, ..."},
                "deliver_chat_id": {"type": "string", "description": "Optional chat id on the deliver platform"}
            }),
            Some(vec!["name"]),
        ),
        (
            "unsubscribe_event",
            format!("Cancel a subscription to an event from MCP server '{server_name}'"),
            json!({
                "name": {"type": "string", "description": "Event type name"},
                "arguments": {
                    "type": "object",
                    "description": "The same arguments the subscription was made with",
                    "properties": {},
                    "additionalProperties": true
                }
            }),
            Some(vec!["name"]),
        ),
    ];
    let mut out = Vec::with_capacity(specs.len());
    for (handler_key, description, properties, required) in specs {
        let props = properties.as_object().expect("properties object").clone();
        let mut parameters = Map::new();
        parameters.insert("type".to_string(), json!("object"));
        parameters.insert("properties".to_string(), Value::Object(props));
        if let Some(req) = required {
            parameters.insert(
                "required".to_string(),
                Value::Array(req.into_iter().map(|s| json!(s)).collect()),
            );
        }
        out.push(json!({
            "schema": {
                "name": mcp_prefixed_tool_name(server_name, handler_key),
                "description": description,
                "parameters": parameters
            },
            "handler_key": handler_key
        }));
    }
    out
}

fn filter_item_string(item: &Value) -> String {
    match item {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        Value::Number(n) => n.to_string(),
        _ => serde_json::to_string(item).unwrap_or_default(),
    }
}

/// Normalise include/exclude config to exact names or fnmatch globs.
///
/// PARITY: `_normalize_name_filter`.
pub fn normalize_name_filter(value: Option<&Value>, label: &str) -> HashSet<String> {
    match value {
        None => HashSet::new(),
        Some(Value::Null) => HashSet::new(),
        Some(Value::String(s)) => {
            let mut set = HashSet::new();
            set.insert(s.clone());
            set
        }
        Some(Value::Array(items)) => items.iter().map(filter_item_string).collect(),
        Some(other) => {
            log::warn!(
                "MCP config {label} must be a string or list of strings; ignoring {other:?}"
            );
            HashSet::new()
        }
    }
}

fn fnmatchcase(name: &str, pattern: &str) -> bool {
    let mut regex = String::from("^");
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '*' => regex.push_str(".*"),
            '?' => regex.push('.'),
            '[' => {
                if let Some(end) = chars[i..].iter().position(|&c| c == ']') {
                    let inner: String = chars[i + 1..i + end].iter().collect();
                    if inner.is_empty() {
                        regex.push_str("\\[\\]");
                    } else if inner.starts_with('!') {
                        regex.push_str("[^");
                        regex.push_str(&inner[1..]);
                        regex.push(']');
                    } else {
                        regex.push('[');
                        regex.push_str(&inner);
                        regex.push(']');
                    }
                    i += end;
                } else {
                    regex.push_str("\\[");
                }
            }
            c if ".+()|^$\\{}]".contains(c) => {
                regex.push('\\');
                regex.push(c);
            }
            c => regex.push(c),
        }
        i += 1;
    }
    regex.push('$');
    Regex::new(&regex).map_or(false, |re| re.is_match(name))
}

/// True when `tool_name` matches any entry: exact names literally, entries
/// with `*`/`?`/`[` as case-sensitive globs.
///
/// PARITY: `matches_name_filter`.
pub fn matches_name_filter(tool_name: &str, patterns: &HashSet<String>) -> bool {
    if patterns.is_empty() {
        return false;
    }
    if patterns.contains(tool_name) {
        return true;
    }
    patterns.iter().any(|p| {
        (p.contains('*') || p.contains('?') || p.contains('['))
            && fnmatchcase(tool_name, p)
    })
}

/// Capability key that must be non-None on `initialize` for a utility
/// handler to register, or `None` for unknown handlers.
///
/// PARITY: `_UTILITY_CAPABILITY_ATTRS` (#18051).
pub fn utility_capability_attr(handler_key: &str) -> Option<&'static str> {
    match handler_key {
        "list_resources" | "read_resource" => Some("resources"),
        "list_prompts" | "get_prompt" => Some("prompts"),
        "list_event_types" | "subscribe_event" | "unsubscribe_event" => Some("events"),
        _ => None,
    }
}
