//! Tool-argument type coercion: repair string-typed values the model emitted
//! against a tool's JSON Schema.
//!
//! PARITY: tools/arg_coercion.py @ a6d60ed (whole module, ported 1:1).
//!
//! Models emit "42" for integers, "true" for booleans, JSON-encoded strings
//! for arrays/objects (also nested inside containers), and bare scalars
//! where an array is expected (wrapped in a one-element list). Coercion is
//! schema-guided and conservative: originals are kept whenever a repair is
//! not unambiguous.
//!
//! DOCUMENTED DIVERGENCES:
//! - Log emission uses the `log` crate with `target = "model_tools"` so the
//!   upstream logger name (`logging.getLogger("model_tools")`) survives for
//!   log-based tooling that filters on it.
//! - Python preserves object identity for no-op normalizations (`is`
//!   checks); here equality is the observable contract and clones are
//!   returned. Values compare equal in every case identity held.
//! - Key un-renaming is done by the local `unrename_args` (ref-aware, as
//!   upstream `unrename_tool_args` is) rather than the crate's
//!   `schema_sanitizer::unrename_tool_args`, which does not follow local
//!   `$ref`s into `$defs`. With no `$ref`s present both agree.
//! - `float()` accepts underscores (`"1_0"`) and arbitrary-precision ints;
//!   this port parses via `f64`, so those fall back to the original string.
//!   Huge integral floats outside `i64`/`u64` range are also left as-is.
//! - The registry entry point looks up `crate::registry::registry()`; the
//!   pure `coerce_tool_args_with_schema` takes the tool schema directly and
//!   is the seam tests use (no global-registry mutation).
//!
//! Secrets: schemas and args may carry credential-shaped strings. Nothing
//! here logs argument values — only structural facts (bare-wrap events,
//! JSON shapes, type names).

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::schema_sanitizer::sanitize_property_key;

/// Coerce string-typed args to their JSON-Schema types; originals kept on failure.
///
/// Looks the tool schema up in the global registry. Unknown tools (or tools
/// without a `parameters.properties` map) return `args` unchanged.
pub fn coerce_tool_args(tool_name: &str, args: Value) -> Value {
    match crate::registry::registry().get_schema(tool_name) {
        Some(schema) => coerce_tool_args_with_schema(tool_name, &schema, args),
        None => args,
    }
}

/// Pure coercion entry point: `tool_schema` is the registry tool schema
/// (the object holding `parameters`), `tool_name` is used for log lines only.
pub fn coerce_tool_args_with_schema(tool_name: &str, tool_schema: &Value, args: Value) -> Value {
    let Value::Object(arg_map) = &args else {
        return args;
    };
    if arg_map.is_empty() {
        return args;
    }
    let Some(parameters) = tool_schema.get("parameters").and_then(|v| v.as_object()) else {
        return args;
    };
    let Some(properties) = parameters.get("properties").and_then(|v| v.as_object()) else {
        return args;
    };
    let params_value = Value::Object(parameters.clone());
    let Value::Object(mut out) =
        unrename_args(&params_value, &args, Some(&params_value))
    else {
        return args;
    };

    for key in out.keys().cloned().collect::<Vec<_>>() {
        let Some(prop_schema) = properties.get(&key) else {
            continue;
        };
        let resolved = resolve_local_schema_ref(prop_schema, &params_value);
        let expected = resolved
            .get("type")
            .cloned()
            .unwrap_or(Value::Null);
        let value = out[&key].clone();
        let is_container = value.is_array();

        // Bare non-list value for an array schema. Strings go through
        // coercion first so a JSON-encoded array is parsed and a nullable
        // "null" becomes None (not ["null"]). Null itself is preserved: the
        // tool's own default handling decides between "omit" and "empty list".
        if expected.as_str() == Some("array") && !value.is_null() && !is_container {
            if let Value::String(s) = &value {
                let coerced = coerce_value(s, &expected, &resolved);
                if coerced != value {
                    out.insert(key.clone(), coerced);
                    continue;
                }
                if s.trim().starts_with('[') {
                    log::warn!(
                        target: "model_tools",
                        "coerce_tool_args: {tool_name}.{key} looks like a JSON array string \
                         but could not be parsed — model may have emitted a \
                         JSON-encoded string instead of a native array. \
                         Falling back to single-element list."
                    );
                }
                out.insert(key.clone(), Value::Array(vec![value]));
                log::info!(
                    target: "model_tools",
                    "coerce_tool_args: wrapped bare string in list for {tool_name}.{key}"
                );
                continue;
            }
            out.insert(key.clone(), Value::Array(vec![value.clone()]));
            log::info!(
                target: "model_tools",
                "coerce_tool_args: wrapped bare {} in list for {tool_name}.{key}",
                json_type_name(&value),
            );
            continue;
        }

        if !value.is_string() {
            // Native container: still normalize JSON-encoded elements/sub-fields.
            if (expected.as_str() == Some("array") && is_container)
                || (expected.as_str() == Some("object") && value.is_object())
            {
                let normalized =
                    normalize_json_strings_for_schema(&value, &resolved, Some(&params_value));
                out.insert(key.clone(), normalized);
            }
            continue;
        }
        let Value::String(s) = &value else {
            continue;
        };
        if expected.is_null() && !schema_allows_null(prop_schema) {
            continue;
        }
        let coerced = coerce_value(s, &expected, &resolved);
        if coerced != value {
            let mut coerced = coerced;
            if coerced.is_array() || coerced.is_object() {
                coerced =
                    normalize_json_strings_for_schema(&coerced, &resolved, Some(&params_value));
            }
            out.insert(key.clone(), coerced);
        }
    }

    Value::Object(out)
}

/// True when *schema* permits JSON type *kind* via `type` or any
/// anyOf/oneOf/allOf branch. `root` defaults to `schema`.
pub fn schema_accepts_kind(schema: &Value, kind: &str) -> bool {
    schema_accepts_kind_with_root(schema, kind, schema)
}

/// [`schema_accepts_kind`] with an explicit document root for `$ref`s.
pub fn schema_accepts_kind_with_root(schema: &Value, kind: &str, root: &Value) -> bool {
    accepts_inner(schema, kind, root, &HashSet::new(), 0)
}

fn accepts_inner(
    schema: &Value,
    kind: &str,
    root: &Value,
    seen: &HashSet<String>,
    depth: usize,
) -> bool {
    if depth > 128 || !schema.is_object() {
        return false;
    }
    let mut seen = seen.clone();
    let resolved = resolve_ref_inner(schema, root, &mut seen);
    let Some(obj) = resolved.as_object() else {
        return false;
    };
    match obj.get("type") {
        Some(Value::String(t)) if t == kind => return true,
        Some(Value::Array(types))
            if types.iter().any(|t| t.as_str() == Some(kind)) =>
        {
            return true;
        }
        _ => {}
    }
    for union_key in ["anyOf", "oneOf", "allOf"] {
        if let Some(Value::Array(branches)) = obj.get(union_key) {
            for branch in branches {
                if accepts_inner(branch, kind, root, &seen, depth + 1) {
                    return true;
                }
            }
        }
    }
    false
}

/// Recursively parse JSON-encoded strings where the schema expects
/// array/object.
///
/// Schema-guided: a string is only parsed when its schema position expects
/// a container, so legitimate JSON-looking `type: string` fields survive.
pub fn normalize_json_strings_for_schema(
    value: &Value,
    schema: &Value,
    root_schema: Option<&Value>,
) -> Value {
    if !schema.is_object() {
        return value.clone();
    }
    let root = root_schema.unwrap_or(schema);
    let resolved = resolve_local_schema_ref(schema, root);

    if let Value::String(s) = value {
        let trimmed = s.trim();
        let expects_array = schema_accepts_kind_with_root(&resolved, "array", root);
        let expects_object = schema_accepts_kind_with_root(&resolved, "object", root);
        if (expects_array && trimmed.starts_with('['))
            || (expects_object && trimmed.starts_with('{'))
        {
            match serde_json::from_str::<Value>(trimmed) {
                Err(_) => return value.clone(),
                Ok(parsed) => {
                    let ok = matches!(&parsed, Value::Array(_) if expects_array)
                        || matches!(&parsed, Value::Object(_) if expects_object);
                    if !ok {
                        return value.clone();
                    }
                    return normalize_json_strings_for_schema(&parsed, &resolved, Some(root));
                }
            }
        } else {
            return value.clone();
        }
    }

    if let Value::Array(items) = value {
        let Some(items_schema) = resolved.get("items").filter(|v| v.is_object()) else {
            return value.clone();
        };
        let out: Vec<Value> = items
            .iter()
            .map(|item| normalize_json_strings_for_schema(item, items_schema, Some(root)))
            .collect();
        return Value::Array(out);
    }

    if let Value::Object(map) = value {
        let Some(props) = resolved.get("properties").and_then(Value::as_object) else {
            return value.clone();
        };
        let mut out = map.clone();
        for (k, prop_schema) in props {
            if let Some(v) = map.get(k) {
                if prop_schema.is_object() {
                    out.insert(
                        k.clone(),
                        normalize_json_strings_for_schema(v, prop_schema, Some(root)),
                    );
                }
            }
        }
        return Value::Object(out);
    }

    value.clone()
}

/// Coerce string *value* to *expected_type* (a `type` field: string, union
/// list, or missing); original string on failure.
pub fn coerce_value(value: &str, expected_type: &Value, schema: &Value) -> Value {
    let original = Value::String(value.to_string());
    if schema_allows_null(schema) && value.trim().eq_ignore_ascii_case("null") {
        return Value::Null;
    }
    if let Value::Array(types) = expected_type {
        for t in types {
            let coerced = coerce_value(value, t, schema);
            if coerced != original {
                return coerced;
            }
        }
        return original;
    }
    match expected_type.as_str() {
        Some("integer") => coerce_number(value, true),
        Some("number") => coerce_number(value, false),
        Some("boolean") => coerce_boolean(value),
        Some("array") => coerce_json(value, true),
        Some("object") => coerce_json(value, false),
        Some("null") => {
            if value.trim().eq_ignore_ascii_case("null") {
                Value::Null
            } else {
                original
            }
        }
        _ => original,
    }
}

/// True when a JSON Schema fragment explicitly permits null.
pub fn schema_allows_null(schema: &Value) -> bool {
    let Some(obj) = schema.as_object() else {
        return false;
    };
    match obj.get("type") {
        Some(Value::String(t)) if t == "null" => return true,
        Some(Value::Array(types))
            if types.iter().any(|t| t.as_str() == Some("null")) =>
        {
            return true;
        }
        _ => {}
    }
    if obj.get("nullable") == Some(&Value::Bool(true)) {
        return true;
    }
    for union_key in ["anyOf", "oneOf"] {
        if let Some(Value::Array(variants)) = obj.get(union_key) {
            if variants.iter().any(|v| {
                v.as_object()
                    .and_then(|o| o.get("type"))
                    .and_then(Value::as_str)
                    == Some("null")
            }) {
                return true;
            }
        }
    }
    false
}

/// Parse *value* as a number; original string on failure, NaN/inf, or
/// decimals when `integer_only`.
pub fn coerce_number(value: &str, integer_only: bool) -> Value {
    let original = Value::String(value.to_string());
    let parsed: f64 = match value.trim().parse() {
        Ok(f) => f,
        Err(_) => return original,
    };
    if !parsed.is_finite() {
        return original; // not JSON-serializable
    }
    if parsed.fract() == 0.0 {
        if parsed >= i64::MIN as f64 && parsed <= i64::MAX as f64 {
            return Value::from(parsed as i64);
        }
        if parsed >= 0.0 && parsed <= u64::MAX as f64 {
            return Value::from(parsed as u64);
        }
        return original;
    }
    if integer_only {
        return original;
    }
    match serde_json::Number::from_f64(parsed) {
        Some(n) => Value::Number(n),
        None => original,
    }
}

/// Parse "true"/"false" (case-insensitive); original string otherwise.
pub fn coerce_boolean(value: &str) -> Value {
    match value.trim().to_lowercase().as_str() {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => Value::String(value.to_string()),
    }
}

/// `json.loads` *value* when the schema expects array/object; original
/// string on parse error or type mismatch.
fn coerce_json(value: &str, expect_array: bool) -> Value {
    let original = Value::String(value.to_string());
    let kind = if expect_array { "list" } else { "dict" };
    match serde_json::from_str::<Value>(value) {
        Err(e) => {
            log::warn!(
                target: "model_tools",
                "coerce_tool_args: failed to parse string as JSON for expected type {kind}: {e}"
            );
            original
        }
        Ok(parsed) => {
            let ok = if expect_array {
                parsed.is_array()
            } else {
                parsed.is_object()
            };
            if ok {
                log::debug!(
                    target: "model_tools",
                    "coerce_tool_args: coerced string to {kind} via json.loads"
                );
                parsed
            } else {
                log::warn!(
                    target: "model_tools",
                    "coerce_tool_args: JSON-parsed value is {}, expected {kind} — skipping coercion",
                    json_type_name(&parsed),
                );
                original
            }
        }
    }
}

/// Follow a document-local `$ref` in *schema* against *root*.
///
/// Remote, malformed or dangling refs come back unchanged; sibling keywords
/// are kept, and the referenced schema wins where they conflict.
fn resolve_local_schema_ref(schema: &Value, root: &Value) -> Value {
    resolve_ref_inner(schema, root, &mut HashSet::new())
}

fn resolve_ref_inner(schema: &Value, root: &Value, seen: &mut HashSet<String>) -> Value {
    if !schema.is_object() || !root.is_object() {
        return schema.clone();
    }
    let Some(obj) = schema.as_object() else {
        return schema.clone();
    };
    let Some(path) = obj.get("$ref").and_then(Value::as_str) else {
        return schema.clone();
    };
    if !path.starts_with('#') {
        return schema.clone();
    }
    // A $ref is a URI reference: percent-decode the fragment, then read it
    // as a JSON Pointer.
    let pointer = percent_decode(&path[1..]);
    if !pointer.is_empty() && !pointer.starts_with('/') {
        return schema.clone(); // a plain-name anchor such as "#Address"
    }
    if !seen.insert(path.to_string()) {
        return schema.clone();
    }

    let mut target: &Value = root;
    for raw_token in pointer.split('/').skip(1) {
        if has_bad_pointer_escape(raw_token) {
            return schema.clone();
        }
        let token = raw_token.replace("~1", "/").replace("~0", "~");
        if let Some(map) = target.as_object() {
            match map.get(&token) {
                Some(next) => target = next,
                None => return schema.clone(),
            }
        } else if let Some(arr) = target.as_array() {
            if !is_pointer_index(&token) {
                return schema.clone();
            }
            match token.parse::<usize>().ok().and_then(|i| arr.get(i)) {
                Some(next) => target = next,
                None => return schema.clone(),
            }
        } else {
            return schema.clone();
        }
    }
    if !target.is_object() {
        return schema.clone();
    }

    let resolved = resolve_ref_inner(target, root, seen);
    if !resolved.is_object() {
        return resolved;
    }
    if obj.len() == 1 {
        return resolved; // no siblings
    }
    let mut combined = resolved.as_object().cloned().unwrap_or_default();
    for (k, v) in obj {
        if k == "$ref" {
            continue;
        }
        combined.entry(k.clone()).or_insert_with(|| v.clone());
    }
    Value::Object(combined)
}

/// Map sanitized keys in model-emitted args back to wire names.
/// `params_schema` is the ORIGINAL registry schema; recurses into
/// objects/array items, following local `$ref`s; unknown keys pass through.
fn unrename_args(params_schema: &Value, args: &Value, root_schema: Option<&Value>) -> Value {
    let root = root_schema.unwrap_or(params_schema);
    let resolved = resolve_local_schema_ref(params_schema, root);
    let Some(props) = resolved.get("properties").and_then(Value::as_object) else {
        return args.clone();
    };
    let Value::Object(arg_map) = args else {
        return args.clone();
    };
    let reverse: HashMap<String, String> = rename_property_keys(props)
        .into_iter()
        .map(|(k, v)| (v, k))
        .collect();
    let mut out = serde_json::Map::new();
    for (key, value) in arg_map {
        let orig = reverse.get(key).cloned().unwrap_or_else(|| key.clone());
        let sub = match props.get(&orig) {
            Some(p) if p.is_object() => resolve_local_schema_ref(p, root),
            _ => Value::Null,
        };
        let new_value = if value.is_object() && sub.is_object() {
            unrename_args(&sub, value, Some(root))
        } else if let (Value::Array(items), Some(items_schema)) =
            (value, sub.get("items").filter(|v| v.is_object()))
        {
            Value::Array(
                items
                    .iter()
                    .map(|item| {
                        if item.is_object() {
                            unrename_args(items_schema, item, Some(root))
                        } else {
                            item.clone()
                        }
                    })
                    .collect(),
            )
        } else {
            value.clone()
        };
        out.insert(orig, new_value);
    }
    Value::Object(out)
}

/// `{original_key: conforming_key}` for one properties dict (identity
/// entries omitted; collisions get numeric suffixes). Mirrors the
/// sanitizer's rename table so the dispatch-time reverse map agrees with
/// the model-visible schema.
fn rename_property_keys(props: &serde_json::Map<String, Value>) -> HashMap<String, String> {
    let mut renames: HashMap<String, String> = HashMap::new();
    let mut taken: Vec<String> = props
        .keys()
        .filter(|k| prop_key_re(k))
        .cloned()
        .collect();
    for key in props.keys() {
        if prop_key_re(key) {
            continue;
        }
        let base = sanitize_property_key(key);
        let mut candidate = base.clone();
        let mut i = 2u32;
        while taken.contains(&candidate) {
            let suffix = format!("_{i}");
            let limit = 64usize.saturating_sub(suffix.chars().count());
            let prefix: String = base.chars().take(limit).collect();
            candidate = format!("{prefix}{suffix}");
            i += 1;
        }
        taken.push(candidate.clone());
        renames.insert(key.clone(), candidate);
    }
    renames
}

/// `[a-zA-Z0-9_.-]{1,64}` — the provider-compat key pattern.
fn prop_key_re(key: &str) -> bool {
    if key.is_empty() || key.chars().count() > 64 {
        return false;
    }
    key.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Percent-decode a `$ref` fragment (invalid `%` sequences stay literal;
/// bytes decode as UTF-8 with replacement, as `urllib.parse.unquote`).
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let (Some(&h), Some(&l)) = (bytes.get(i + 1), bytes.get(i + 2)) {
                if let (Some(hv), Some(lv)) = (hex_val(h), hex_val(l)) {
                    out.push(hv << 4 | lv);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// RFC 6901: an array index is "0" or a number without leading zeros.
fn is_pointer_index(token: &str) -> bool {
    if token == "0" {
        return true;
    }
    !token.is_empty()
        && token.len() <= 19
        && token.as_bytes()[0] != b'0'
        && token.bytes().all(|b| b.is_ascii_digit())
}

/// RFC 6901: `~` escapes only `~0` and `~1`.
fn has_bad_pointer_escape(token: &str) -> bool {
    let bytes = token.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'~' {
            match bytes.get(i + 1) {
                Some(b'0') | Some(b'1') => i += 2,
                _ => return true,
            }
        } else {
            i += 1;
        }
    }
    false
}

/// Python `type(value).__name__` for log lines.
fn json_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_i64() || n.is_u64() => "int",
        Value::Number(_) => "float",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn number_integer_string() {
        assert_eq!(coerce_number("42", false), json!(42));
    }

    #[test]
    fn number_float_when_allowed() {
        let out = coerce_number("3.14", false);
        assert!((out.as_f64().unwrap() - 3.14).abs() < f64::EPSILON);
    }

    #[test]
    fn number_integer_only_rejects_float() {
        assert_eq!(coerce_number("3.14", true), json!("3.14"));
    }

    #[test]
    fn number_garbage_preserved() {
        assert_eq!(coerce_number("abc", false), json!("abc"));
        assert_eq!(coerce_number("nan", false), json!("nan"));
        assert_eq!(coerce_number("inf", false), json!("inf"));
    }
}
