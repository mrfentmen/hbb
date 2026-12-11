//! Tool-argument type coercion: repair string-typed model values against JSON Schema.
//!
//! PARITY: tools/arg_coercion.py @ a6d60ed (240 LOC, ported 1:1).
//!
//! Models emit `"42"` for integers, `"true"` for booleans, JSON-encoded
//! strings for arrays/objects (also nested inside containers), and bare
//! scalars where an array is expected (wrapped in a one-element list).
//! Coercion is schema-guided and conservative: originals are kept whenever
//! a repair is not unambiguous.
//!
//! Logger name is kept as `model_tools`: messages were always emitted under
//! that name and log-based tooling filters on it.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python uses object identity (`is not`) to detect a successful repair;
//!   Rust compares values (`!=`). The observable behavior matches because
//!   every failure path returns the original string content.
//! - Python returns the same container object when normalization is a no-op;
//!   Rust returns an equal value (ownership makes identity unobservable).

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use crate::registry::registry;

/// Coerce string-typed args to their JSON-Schema types; originals kept on failure.
pub fn coerce_tool_args(tool_name: &str, args: Value) -> Value {
    let Value::Object(map) = &args else {
        return args;
    };
    if map.is_empty() {
        return args;
    }
    let Some(schema) = registry().get_schema(tool_name) else {
        return args;
    };
    let Some(parameters) = schema.get("parameters") else {
        return args;
    };
    // `properties` missing, non-object, or empty: nothing to coerce against.
    let is_empty_props = match parameters.get("properties") {
        Some(Value::Object(props)) => props.is_empty(),
        _ => true,
    };
    if is_empty_props {
        return args;
    }
    coerce_args_for_parameters(args, parameters)
}

/// Core loop over an explicit `parameters` schema object.
///
/// Test seam for mocked schemas (upstream patches `registry.get_schema`);
/// [`coerce_tool_args`] looks the schema up then delegates here.
pub fn coerce_args_for_parameters(args: Value, parameters: &Value) -> Value {
    let Value::Object(args_map) = &args else {
        return args;
    };
    if args_map.is_empty() {
        return args;
    }
    if !parameters.is_object() {
        return args;
    };
    let is_empty_props = match parameters.get("properties") {
        Some(Value::Object(props)) => props.is_empty(),
        _ => true,
    };
    if is_empty_props {
        return args;
    }

    // The model saw the SANITIZED schema; map keys back to wire names first.
    // Never break dispatch: fall back to the original args on any shape issue
    // (upstream try/except around the import/call).
    let mut working = unrename_tool_args(parameters, &args, parameters);

    let Some(props) = parameters.get("properties").and_then(Value::as_object)
    else {
        return working;
    };
    // Borrow working mutably for the loop.
    let Value::Object(working_map) = &mut working else {
        return working;
    };
    // Snapshot keys: coercion inserts/replaces entries while iterating.
    let keys: Vec<String> = working_map.keys().cloned().collect();
    for key in keys {
        let Some(raw_prop) = props.get(&key) else {
            continue;
        };
        let prop_schema = resolve_local_schema_ref(raw_prop, parameters);
        let expected = prop_schema.get("type").cloned().unwrap_or(Value::Null);
        let value = working_map.get(&key).cloned().unwrap_or(Value::Null);
        let is_container = value.is_array();

        // Bare non-list value for an exact `type: array` schema. Strings go
        // through coercion first so a JSON-encoded array parses and a nullable
        // "null" becomes Null (not ["null"]). Null itself is preserved.
        if expected.as_str() == Some("array") && !value.is_null() && !is_container {
            if let Value::String(_) = &value {
                let coerced = coerce_value(value.clone(), &expected, Some(&prop_schema));
                if coerced != value {
                    working_map.insert(key.clone(), coerced);
                    continue;
                }
                if let Value::String(s) = &value {
                    if s.trim_start().starts_with('[') {
                        log::warn!(target: "model_tools", "coerce_tool_args: {key} looks like a JSON array string but could not be parsed — falling back to single-element list.");
                    }
                }
                working_map.insert(key.clone(), Value::Array(vec![value]));
                log::info!(target: "model_tools", "coerce_tool_args: wrapped bare string in list for {key}.");
                continue;
            }
            working_map.insert(key.clone(), Value::Array(vec![value]));
            log::info!(target: "model_tools", "coerce_tool_args: wrapped bare value in list for {key}.");
            continue;
        }

        if !value.is_string() {
            // Native container: still normalize JSON-encoded elements/sub-fields.
            if (expected.as_str() == Some("array") && is_container)
                || (expected.as_str() == Some("object") && value.is_object())
            {
                let normalized =
                    normalize_json_strings_for_schema(value, &prop_schema, parameters);
                working_map.insert(key, normalized);
            }
            continue;
        }
        let expected_missing = matches!(expected, Value::Null);
        if expected_missing && !schema_allows_null(Some(&prop_schema)) {
            continue;
        }
        // `expected` missing (Null sentinel): coercion still applies the
        // nullable-"null" rule, otherwise returns the original.
        let coerced = coerce_value(value.clone(), &expected, Some(&prop_schema));
        if coerced != value {
            let is_coerced_container = coerced.is_array() || coerced.is_object();
            working_map.insert(key.clone(), coerced.clone());
            if is_coerced_container {
                let normalized =
                    normalize_json_strings_for_schema(coerced, &prop_schema, parameters);
                working_map.insert(key, normalized);
            }
        }
    }
    working
}

/// True when *schema* permits JSON type *kind* via `type` or any
/// anyOf/oneOf/allOf branch.
pub fn schema_accepts_kind(schema: &Value, kind: &str, root_schema: &Value) -> bool {
    let seen: HashSet<String> = HashSet::new();
    accepts_inner(schema, kind, root_schema, &seen)
}

fn accepts_inner(
    schema: &Value,
    kind: &str,
    root: &Value,
    seen: &HashSet<String>,
) -> bool {
    let Value::Object(_) = schema else {
        return false;
    };
    let fingerprint = serde_json::to_string(schema).unwrap_or_default();
    if seen.contains(&fingerprint) {
        return false;
    }
    let mut here = seen.clone();
    here.insert(fingerprint);
    let resolved = resolve_local_schema_ref(schema, root);
    let Value::Object(map) = &resolved else {
        return false;
    };
    match map.get("type") {
        Some(Value::String(s)) if s == kind => return true,
        Some(Value::Array(arr)) if arr.iter().any(|v| v.as_str() == Some(kind)) => return true,
        _ => {}
    }
    for union_key in ["anyOf", "oneOf", "allOf"] {
        if let Some(Value::Array(branches)) = map.get(union_key) {
            for branch in branches {
                if accepts_inner(branch, kind, root, &here) {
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
/// Schema-guided: a string is only parsed when its schema position expects a
/// container, so legitimate JSON-looking `type: string` fields survive.
pub fn normalize_json_strings_for_schema(
    value: Value,
    schema: &Value,
    root_schema: &Value,
) -> Value {
    let Value::Object(_) = schema else {
        return value;
    };
    let resolved = resolve_local_schema_ref(schema, root_schema);
    let Value::Object(resolved_map) = &resolved else {
        return value;
    };

    let mut current = value;
    if let Value::String(s) = &current {
        let trimmed = s.trim();
        let expects_array = schema_accepts_kind(&resolved, "array", root_schema);
        let expects_object = schema_accepts_kind(&resolved, "object", root_schema);
        if !((expects_array && trimmed.starts_with('['))
            || (expects_object && trimmed.starts_with('{')))
        {
            return current;
        }
        match serde_json::from_str::<Value>(trimmed) {
            Ok(parsed) => {
                let ok = (parsed.is_array() && expects_array)
                    || (parsed.is_object() && expects_object);
                if !ok {
                    return current;
                }
                current = parsed;
            }
            Err(_) => return current,
        }
    }

    if let Value::Array(items) = &current {
        let Some(items_schema) = resolved_map.get("items") else {
            return current;
        };
        if !items_schema.is_object() {
            return current;
        }
        let mut out = Vec::with_capacity(items.len());
        let mut changed = false;
        for item in items {
            let next = normalize_json_strings_for_schema(item.clone(), items_schema, root_schema);
            if next != *item {
                changed = true;
            }
            out.push(next);
        }
        if changed {
            return Value::Array(out);
        }
        return current;
    }

    if let Value::Object(map) = &current {
        let Some(props) = resolved_map.get("properties").and_then(Value::as_object) else {
            return current;
        };
        let mut out = Map::new();
        let mut changed = false;
        for (k, v) in map {
            if let Some(prop_schema) = props.get(k) {
                if prop_schema.is_object() {
                    let next =
                        normalize_json_strings_for_schema(v.clone(), prop_schema, root_schema);
                    if next != *v {
                        changed = true;
                    }
                    out.insert(k.clone(), next);
                    continue;
                }
            }
            out.insert(k.clone(), v.clone());
        }
        if changed {
            return Value::Object(out);
        }
        return current;
    }

    current
}

/// Coerce string *value* to *expected_type* (str or union list); original on failure.
pub fn coerce_value(value: Value, expected_type: &Value, schema: Option<&Value>) -> Value {
    let Value::String(s) = &value else {
        return value;
    };
    if schema_allows_null(schema) && s.trim().to_lowercase() == "null" {
        return Value::Null;
    }
    if let Value::Array(types) = expected_type {
        for member in types {
            let attempt = coerce_value(value.clone(), member, schema);
            if attempt != value {
                return attempt;
            }
        }
        return value;
    }
    if let Value::String(kind) = expected_type {
        match kind.as_str() {
            "integer" => return coerce_number(s, true),
            "number" => return coerce_number(s, false),
            "boolean" => return coerce_boolean(s),
            "array" => return coerce_json_str(s, true),
            "object" => return coerce_json_str(s, false),
            "null" => {
                if s.trim().to_lowercase() == "null" {
                    return Value::Null;
                }
                return value;
            }
            _ => return value,
        }
    }
    value
}

/// True when a JSON Schema fragment explicitly permits null.
pub fn schema_allows_null(schema: Option<&Value>) -> bool {
    let Some(map) = schema.and_then(Value::as_object) else {
        return false;
    };
    match map.get("type") {
        Some(Value::String(s)) if s == "null" => return true,
        Some(Value::Array(arr)) if arr.iter().any(|v| v.as_str() == Some("null")) => {
            return true;
        }
        _ => {}
    }
    if map.get("nullable").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    for union_key in ["anyOf", "oneOf"] {
        if let Some(Value::Array(variants)) = map.get(union_key) {
            for variant in variants {
                if variant.get("type").and_then(Value::as_str) == Some("null") {
                    return true;
                }
            }
        }
    }
    false
}

/// Parse *value* as JSON when the schema expects array/object; original string on mismatch.
fn coerce_json_str(value: &str, expect_array: bool) -> Value {
    match serde_json::from_str::<Value>(value) {
        Ok(parsed) => {
            let ok = (expect_array && parsed.is_array())
                || (!expect_array && parsed.is_object());
            if ok {
                log::debug!(target: "model_tools", "coerce_tool_args: coerced string via json.loads");
                return parsed;
            }
            let got = json_type_name(&parsed);
            let want = if expect_array { "list" } else { "dict" };
            log::warn!(target: "model_tools", "coerce_tool_args: JSON-parsed value is {got}, expected {want} — skipping coercion");
            Value::String(value.to_string())
        }
        Err(e) => {
            let want = if expect_array { "list" } else { "dict" };
            log::warn!(target: "model_tools", "coerce_tool_args: failed to parse string as JSON for expected type {want}: {e}");
            Value::String(value.to_string())
        }
    }
}

fn json_type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_i64() || n.is_u64() => "int",
        Value::Number(_) => "float",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// Parse *value* as a number; original string on failure, inf/nan, or decimals when integer_only.
pub fn coerce_number(value: &str, integer_only: bool) -> Value {
    let parsed: f64 = match value.parse() {
        Ok(f) => f,
        Err(_) => return Value::String(value.to_string()),
    };
    if !parsed.is_finite() {
        return Value::String(value.to_string());
    }
    if parsed == parsed.trunc() {
        return serde_json::json!(parsed as i64);
    }
    if integer_only {
        return Value::String(value.to_string());
    }
    serde_json::json!(parsed)
}

/// Parse "true"/"false" (case-insensitive); original string otherwise.
pub fn coerce_boolean(value: &str) -> Value {
    match value.trim().to_lowercase().as_str() {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => Value::String(value.to_string()),
    }
}

/// Follow a document-local `$ref` in *schema* against *root_schema*, for
/// dispatch-time decisions (argument coercion, key unrenaming). Remote,
/// malformed or dangling refs come back unchanged; sibling keywords are kept,
/// and the referenced schema wins where they conflict.
pub fn resolve_local_schema_ref(schema: &Value, root_schema: &Value) -> Value {
    let mut seen: HashSet<String> = HashSet::new();
    resolve_inner(schema, root_schema, &mut seen)
}

fn resolve_inner(schema: &Value, root: &Value, seen: &mut HashSet<String>) -> Value {
    let Value::Object(map) = schema else {
        return schema.clone();
    };
    if !root.is_object() {
        return schema.clone();
    }
    let Some(Value::String(ref_str)) = map.get("$ref") else {
        return schema.clone();
    };
    if !ref_str.starts_with('#') {
        return schema.clone();
    }
    let pointer = percent_decode(&ref_str[1..]);
    if !pointer.is_empty() && !pointer.starts_with('/') {
        return schema.clone();
    }
    if !seen.insert(ref_str.clone()) {
        return schema.clone();
    }
    let mut target: &Value = root;
    if !pointer.is_empty() {
        for raw in pointer.split('/').skip(1) {
            if has_bad_escape(raw) {
                return schema.clone();
            }
            let token = raw.replace("~1", "/").replace("~0", "~");
            match target {
                Value::Object(m) => {
                    if let Some(next) = m.get(&token) {
                        target = next;
                    } else {
                        return schema.clone();
                    }
                }
                Value::Array(arr) => {
                    if let Some(idx) = parse_pointer_index(&token) {
                        if idx < arr.len() {
                            target = &arr[idx];
                        } else {
                            return schema.clone();
                        }
                    } else {
                        return schema.clone();
                    }
                }
                _ => return schema.clone(),
            }
        }
    }
    if !target.is_object() {
        return schema.clone();
    }
    let resolved = resolve_inner(target, root, seen);
    let Value::Object(resolved_map) = &resolved else {
        return resolved;
    };
    if map.len() == 1 {
        return resolved;
    }
    let mut combined = resolved_map.clone();
    for (k, v) in map {
        if k == "$ref" {
            continue;
        }
        combined.entry(k.clone()).or_insert(v.clone());
    }
    Value::Object(combined)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn has_bad_escape(token: &str) -> bool {
    let chars: Vec<char> = token.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '~' {
            if i + 1 >= chars.len() {
                return true;
            }
            if chars[i + 1] != '0' && chars[i + 1] != '1' {
                return true;
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    false
}

fn parse_pointer_index(token: &str) -> Option<usize> {
    if token == "0" {
        return Some(0);
    }
    if token.len() > 1 && token.starts_with('0') {
        return None;
    }
    if token.is_empty() || !token.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    token.parse::<usize>().ok()
}

fn prop_key_re(key: &str) -> bool {
    if key.is_empty() || key.chars().count() > 64 {
        return false;
    }
    key.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn sanitize_property_key(key: &str) -> String {
    let replaced: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    if replaced.is_empty() {
        "param".to_string()
    } else {
        replaced
    }
}

fn rename_property_keys(props: &Map<String, Value>) -> HashMap<String, String> {
    let mut renames: HashMap<String, String> = HashMap::new();
    let mut taken: Vec<String> = props.keys().filter(|k| prop_key_re(k)).cloned().collect();
    for key in props.keys() {
        if prop_key_re(key) {
            continue;
        }
        let base = sanitize_property_key(key);
        let mut candidate = base.clone();
        let mut i = 2;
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

/// Map sanitized keys in model-emitted args back to wire names.
/// `params_schema` is the ORIGINAL registry schema; recurses into objects
/// and array items, following local `$ref`s. Unknown keys pass through.
pub fn unrename_tool_args(params_schema: &Value, args: &Value, root_schema: &Value) -> Value {
    let root = if root_schema.is_object() {
        root_schema
    } else {
        params_schema
    };
    let resolved_params = resolve_local_schema_ref(params_schema, root);
    let Value::Object(resolved_map) = &resolved_params else {
        return args.clone();
    };
    let Some(props) = resolved_map.get("properties").and_then(Value::as_object) else {
        return args.clone();
    };
    let Value::Object(args_map) = args else {
        return args.clone();
    };
    let reverse: HashMap<String, String> = rename_property_keys(props)
        .iter()
        .map(|(k, v)| (v.clone(), k.clone()))
        .collect();
    let mut out = Map::new();
    for (key, value) in args_map {
        let orig = reverse.get(key).cloned().unwrap_or_else(|| key.clone());
        let sub_resolved: Option<Value> = match props.get(&orig) {
            Some(p) if p.is_object() => Some(resolve_local_schema_ref(p, root)),
            _ => None,
        };
        let new_value = match (&value, &sub_resolved) {
            (Value::Object(_), Some(sub)) if sub.is_object() => {
                let empty = sub.as_object().map(|m| m.is_empty()).unwrap_or(true);
                if empty {
                    value.clone()
                } else {
                    unrename_tool_args(sub, value, root)
                }
            }
            (Value::Array(items), Some(sub)) => {
                if let Some(items_schema) = sub.get("items") {
                    if items_schema.is_object() {
                        Value::Array(
                            items
                                .iter()
                                .map(|it| {
                                    if it.is_object() {
                                        unrename_tool_args(items_schema, it, root)
                                    } else {
                                        it.clone()
                                    }
                                })
                                .collect(),
                        )
                    } else {
                        value.clone()
                    }
                } else {
                    value.clone()
                }
            }
            _ => value.clone(),
        };
        out.insert(orig, new_value);
    }
    Value::Object(out)
}
