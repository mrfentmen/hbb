//! Strict pre-execution argument validation (O22 tasks 21-30; O2F/O2L
//! schema edges 102, 151-154, 157-158, 212-214, 216-217, 219-220; O2A
//! edge tests 101, 103, 106).
//!
//! The base `model_tools::coerce_tool_args` is lenient by design (it
//! coerces). This module is the strict gate: validate a call against a
//! JSON Schema subset before anything executes, with typed errors.
//! Supported: object schemas with stable property order, required
//! fields, string/integer/number/boolean/array/object/null types,
//! type unions (`"type": [...]`), `anyOf`/`oneOf` unions, nested
//! objects and arrays, enum values, additionalProperties, numeric
//! minimum/maximum, string minLength/maxLength/pattern, and schema
//! depth/size caps.
//!
//! Pre-execution wiring (task 23): `enabled::dispatch_enabled`
//! (`enabled.rs`) calls `validate_args` before `registry.dispatch`, so an
//! invalid call returns `InvalidArgs` and the handler never runs. Pinned by
//! `enabled::tests::invalid_args_never_execute` (missing-required and
//! forbidden-field calls fail with run count zero); not duplicated here.
//!
//! Parity notes (upstream oracle = pinned Hermes Agent, commit a6d60ed):
//! - The upstream pre-execution gate (`tools/arg_validation.py`) checks
//!   argument NAMES only — missing required, unknown extra
//!   (`check_tool_args`, arg_validation.py:100) — and registration
//!   validates nothing but the dict-ness of `parameters`
//!   (`tools/registry.py:793-798`). Unknown and unenforced keywords are
//!   therefore IGNORED here, never rejected (task 151, upstream parity).
//!   Keywords this subset does not enforce (`allOf`, `patternProperties`,
//!   `not`, `if`/`then`/`else`, `minItems`, `format`, `default`, ...)
//!   do not constrain validation.
//! - Two intentional seams where this gate is stricter than upstream,
//!   both safe-side: `$ref` is rejected (task 152) because the gate
//!   cannot dereference — upstream resolves document-local refs at
//!   coercion time instead
//!   (`tools/schema_sanitizer.py::resolve_local_schema_ref`, line 67)
//!   and treats a `$ref` root as an open schema that skips name checks
//!   (arg_validation.py:23,33), so silence here would under-validate;
//!   and the depth/size caps (tasks 212/213) bound hostile schemas,
//!   where upstream has no caps (a too-deep schema dies as an untyped
//!   `RecursionError`, not a typed refusal).
//! - Defaults are never applied by the validator (tasks 102/158): the
//!   entry point returns `Result<(), _>` and cannot touch args; upstream
//!   likewise preserves model args untouched and leaves default handling
//!   to each tool (`tools/arg_coercion.py:50-51`).
//! - An explicit null is a present value, distinct from a missing key
//!   (task 157): required checks are presence checks
//!   (`arg_validation.py:52,57` use `key not in args`), and upstream
//!   coercion preserves nulls (`arg_coercion.py:50-51`).
//! - Schemas are inert data (task 216): `pattern` compiles to the
//!   backtrack-free `regex` crate, so a catastrophic-backtracking-looking
//!   pattern is a linear-time match, not code execution. Patterns that
//!   fail to compile are ignored, matching upstream's tolerance.
//!
//! Limits and error taxonomy (task 220)
//!
//! - Caps: schema nesting depth (MAX_SCHEMA_DEPTH, 128 — the same limit
//!   serde_json applies when parsing, so nothing that arrived as JSON text
//!   is falsely rejected) and serialized schema size (MAX_SCHEMA_BYTES,
//!   256 KiB). Both are enforced up front in `validate_args`, depth before
//!   size, so the serializer never walks an unbounded schema and the
//!   validator's own recursion is depth-bounded before either cap fires.
//! - Enforced: required-as-presence (an explicit null is a present value,
//!   task 157), the seven JSON types singly or as unions, `anyOf`/`oneOf`,
//!   nested objects and arrays, enum membership, `additionalProperties`
//!   (with and without a `properties` map), numeric minimum/maximum, and
//!   string minLength/maxLength (code points) plus `pattern` (unanchored;
//!   patterns that fail to compile are ignored, not errors).
//! - Not enforced (upstream parity, task 151): unknown keywords —
//!   `allOf`, `patternProperties`, `not`, `if`/`then`/`else`, `minItems`,
//!   `format`, `default`, `examples`, ... — are ignored. `$ref` is the one
//!   rejected keyword (task 152; the stricter-than-upstream seam is
//!   documented in the parity notes above).
//! - Error shape: every failure is `ToolError::InvalidArgs` carrying a
//!   single-line message; the first failure wins. Argument-condition
//!   messages are `{path} <condition>` (`$`, `$.field`, `$[i].field`);
//!   schema-condition messages name the schema problem (unsupported type,
//!   `$ref`, depth/size caps). The defensive `schema is not serializable`
//!   message is unreachable for a `serde_json::Value` (no non-string keys,
//!   no non-finite numbers); it exists for totality.
//! - Golden pin: `golden_validation_error_snapshots` pins one exact message
//!   per error site. These strings are observable surface (dispatch
//!   surfaces them as `InvalidArgs`); changing one is a format break, not
//!   a refactor.
//!
//! Redaction (task 219): messages carry structural data only — field paths
//! (property names, array indexes) and schema-authored constraint scalars
//! (type names, numeric bounds, the `pattern` source, a malformed `type`
//! value). Argument values are never quoted: an enum, type, or pattern
//! failure names the path and what was expected, never what arrived.
//! `examples`/`default` content is not read at all, so it cannot reach an
//! error. Pinned by `errors_never_embed_argument_values` and
//! `schema_examples_stay_out_of_error_messages`.

use regex::Regex;
use serde_json::Value;

use crate::tool::ToolError;

/// Maximum schema nesting depth (task 212). Matches serde_json's default
/// deserialization recursion limit, so no schema that arrived as JSON text
/// can be falsely rejected; deeper, programmatically built (hostile)
/// schemas are refused before the validator's recursion can overflow.
const MAX_SCHEMA_DEPTH: usize = 128;

/// Maximum serialized schema size in bytes (task 213). Tool schemas are
/// small; this bounds hostile inputs without rejecting realistic
/// third-party (e.g. MCP) schemas.
const MAX_SCHEMA_BYTES: usize = 256 * 1024;

/// Validate `args` against a JSON Schema object. Returns Ok on success.
/// Defaults are never applied and `args` is never mutated (task 158).
pub fn validate_args(schema: &Value, args: &Value) -> Result<(), ToolError> {
    // Depth first: the scan itself is depth-bounded, so the serializer in
    // the size check below never recurses into an unbounded schema.
    scan_schema(schema, "$", 0)?;
    let bytes = serde_json::to_vec(schema)
        .map_err(|e| invalid(format!("schema is not serializable: {e}")))?;
    if bytes.len() > MAX_SCHEMA_BYTES {
        return Err(invalid(format!(
            "schema size {} bytes exceeds maximum of {MAX_SCHEMA_BYTES}",
            bytes.len()
        )));
    }
    validate_at(schema, args, "$")
}

fn invalid(msg: String) -> ToolError {
    ToolError::InvalidArgs(msg)
}

/// Pre-pass over the schema tree: enforce the nesting-depth cap (task 212)
/// and refuse `$ref` anywhere (task 152). The walk stops at the depth cap,
/// so a hostile schema cannot overflow the stack before the cap fires.
fn scan_schema(schema: &Value, path: &str, depth: usize) -> Result<(), ToolError> {
    if depth > MAX_SCHEMA_DEPTH {
        return Err(invalid(format!(
            "{path} exceeds maximum schema nesting depth of {MAX_SCHEMA_DEPTH}"
        )));
    }
    match schema {
        Value::Object(map) => {
            if map.contains_key("$ref") {
                return Err(invalid(format!(
                    "{path} contains unsupported keyword: $ref (dereferencing is not supported)"
                )));
            }
            for (key, sub) in map {
                scan_schema(sub, &format!("{path}.{key}"), depth + 1)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for (i, sub) in items.iter().enumerate() {
                scan_schema(sub, &format!("{path}[{i}]"), depth + 1)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn validate_at(schema: &Value, args: &Value, path: &str) -> Result<(), ToolError> {
    let Some(obj) = schema.as_object() else {
        return Err(invalid(format!("schema at {path} is not an object")));
    };
    let type_spec = obj.get("type");
    // Untyped nodes keep the object default only when they carry object
    // keywords; bare nodes (e.g. enum-only subschemas) are unconstrained.
    let object_default = type_spec.is_none()
        && (obj.contains_key("properties")
            || obj.contains_key("required")
            || obj.contains_key("additionalProperties"));
    // anyOf/oneOf branches carry their own structure; an explicit `type`
    // beside a union still applies (JSON Schema intersection semantics).
    let any_of = obj.get("anyOf").and_then(Value::as_array);
    let one_of = obj.get("oneOf").and_then(Value::as_array);
    let union = any_of.is_some() || one_of.is_some();
    if !union {
        check_type(type_spec, object_default, args, path)?;
    } else if type_spec.is_some() {
        check_type(type_spec, false, args, path)?;
    }
    if let Some(branches) = any_of {
        if !branches.iter().any(|b| validate_at(b, args, path).is_ok()) {
            return Err(invalid(format!("{path} does not match any anyOf branch")));
        }
    }
    if let Some(branches) = one_of {
        let matched = branches
            .iter()
            .filter(|b| validate_at(b, args, path).is_ok())
            .count();
        if matched != 1 {
            return Err(invalid(format!(
                "{path} must match exactly one oneOf branch (matched {matched})"
            )));
        }
    }
    if object_default || admits("object", type_spec) {
        if let Some(args_obj) = args.as_object() {
            let props = obj.get("properties").and_then(Value::as_object);
            let required: Vec<&str> = obj
                .get("required")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            for name in &required {
                if !args_obj.contains_key(*name) {
                    // Presence check only (task 157): an explicit null is a
                    // present value — it is type-checked like any other below.
                    return Err(invalid(format!("{path} missing required field: {name}")));
                }
            }
            let allow_extra = obj
                .get("additionalProperties")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if let Some(props) = props {
                for (key, val) in args_obj {
                    match props.get(key) {
                        Some(sub) => validate_at(sub, val, &format!("{path}.{key}"))?,
                        None if !allow_extra => {
                            return Err(invalid(format!("{path} forbids field: {key}")));
                        }
                        None => {}
                    }
                }
            } else if !allow_extra {
                for (key, _) in args_obj {
                    if !required.contains(&key.as_str()) {
                        return Err(invalid(format!("{path} forbids field: {key}")));
                    }
                }
            }
        }
    }
    if admits("array", type_spec) {
        if let (Some(items), Some(arr)) = (obj.get("items"), args.as_array()) {
            for (i, item) in arr.iter().enumerate() {
                validate_at(items, item, &format!("{path}[{i}]"))?;
            }
        }
    }
    if let Some(allowed) = obj.get("enum").and_then(Value::as_array) {
        if !allowed.contains(args) {
            return Err(invalid(format!("{path} value not in enum")));
        }
    }
    if let Some(n) = args.as_f64() {
        if let Some(min) = obj.get("minimum").and_then(Value::as_f64) {
            if n < min {
                return Err(invalid(format!("{path} must be >= {min}")));
            }
        }
        if let Some(max) = obj.get("maximum").and_then(Value::as_f64) {
            if n > max {
                return Err(invalid(format!("{path} must be <= {max}")));
            }
        }
    }
    if let Some(s) = args.as_str() {
        if let Some(min) = obj.get("minLength").and_then(Value::as_u64) {
            // JSON Schema measures string length in Unicode code points.
            if (s.chars().count() as u64) < min {
                return Err(invalid(format!("{path} must be at least {min} characters")));
            }
        }
        if let Some(max) = obj.get("maxLength").and_then(Value::as_u64) {
            if (s.chars().count() as u64) > max {
                return Err(invalid(format!("{path} must be at most {max} characters")));
            }
        }
        if let Some(pattern) = obj.get("pattern").and_then(Value::as_str) {
            // The regex crate is backtrack-free, so even a
            // catastrophic-backtracking-looking pattern is a linear-time
            // match (task 216: data, not code execution). Patterns that do
            // not compile are ignored, matching upstream's tolerance.
            if let Ok(re) = Regex::new(pattern) {
                if !re.is_match(s) {
                    return Err(invalid(format!("{path} does not match pattern: {pattern}")));
                }
            }
        }
    }
    Ok(())
}

/// Whether the node's `type` keyword admits *name* (a string type, a type
/// array, or — at the call site — the untyped object default).
fn admits(name: &str, type_spec: Option<&Value>) -> bool {
    match type_spec {
        Some(Value::String(s)) => s == name,
        Some(Value::Array(types)) => types.iter().any(|t| t.as_str() == Some(name)),
        _ => false,
    }
}

fn known_type(name: &str) -> bool {
    matches!(
        name,
        "string" | "integer" | "number" | "boolean" | "array" | "object" | "null"
    )
}

fn type_matches(name: &str, args: &Value) -> bool {
    match name {
        "string" => args.is_string(),
        "integer" => args.as_i64().is_some(),
        "number" => args.is_number(),
        "boolean" => args.is_boolean(),
        "array" => args.is_array(),
        "object" => args.is_object(),
        "null" => args.is_null(),
        _ => false,
    }
}

fn type_display(type_spec: Option<&Value>) -> String {
    match type_spec {
        None => "object".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(types)) => types
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("|"),
        Some(other) => other.to_string(),
    }
}

fn check_type(
    type_spec: Option<&Value>,
    object_default: bool,
    args: &Value,
    path: &str,
) -> Result<(), ToolError> {
    let ok = match type_spec {
        // Untyped node: object default when the node has object keywords,
        // unconstrained otherwise (task 102: enum-only subschemas).
        None => !object_default || args.is_object(),
        Some(Value::String(name)) => {
            if !known_type(name) {
                return Err(invalid(format!("{path} has unsupported type: {name}")));
            }
            type_matches(name, args)
        }
        Some(Value::Array(types)) => {
            // Type union, e.g. ["string", "null"] (task 214).
            let names: Vec<&str> = types.iter().filter_map(Value::as_str).collect();
            if names.is_empty() {
                return Err(invalid(format!(
                    "{path} has unsupported type: {}",
                    Value::Array(types.clone())
                )));
            }
            for name in &names {
                if !known_type(name) {
                    return Err(invalid(format!("{path} has unsupported type: {name}")));
                }
            }
            names.iter().any(|name| type_matches(name, args))
        }
        Some(other) => {
            return Err(invalid(format!("{path} has unsupported type: {other}")));
        }
    };
    if ok {
        Ok(())
    } else {
        Err(invalid(format!(
            "{path} must be {}",
            type_display(type_spec)
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string"},
                "count": {"type": "integer"},
                "mode": {"type": "string", "enum": ["r", "w"]},
                "opts": {
                    "type": "object",
                    "properties": {"deep": {"type": "boolean"}},
                    "required": ["deep"],
                    "additionalProperties": false
                },
                "tags": {"type": "array", "items": {"type": "string"}}
            },
            "required": ["path"],
            "additionalProperties": false
        })
    }

    #[test]
    fn accepts_valid_nested_call() {
        let args = json!({"path": "a", "opts": {"deep": true}, "tags": ["x"]});
        assert!(validate_args(&schema(), &args).is_ok());
    }

    #[test]
    fn rejects_missing_required() {
        let err = validate_args(&schema(), &json!({})).unwrap_err();
        assert!(matches!(err, ToolError::InvalidArgs(_)));
    }

    #[test]
    fn rejects_wrong_types_and_enum() {
        assert!(validate_args(&schema(), &json!({"path": 1})).is_err());
        assert!(validate_args(&schema(), &json!({"path": "a", "mode": "x"})).is_err());
        assert!(validate_args(&schema(), &json!({"path": "a", "opts": {}})).is_err());
        assert!(validate_args(&schema(), &json!({"path": "a", "tags": [1]})).is_err());
    }

    // Task 101: nested arrays (array-of-array, array-of-object) validate
    // recursively and a failure names the typed field path — index segments
    // plus the expected type.
    #[test]
    fn nested_arrays_report_typed_field_path() {
        let matrix = json!({
            "type": "array",
            "items": {"type": "array", "items": {"type": "integer"}}
        });
        assert!(validate_args(&matrix, &json!([[1, 2], [3]])).is_ok());
        let err = validate_args(&matrix, &json!([[1, 2], [3, "x"]])).unwrap_err();
        assert!(matches!(err, ToolError::InvalidArgs(m) if m == "$[1][1] must be integer"));

        let rows = json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": {"name": {"type": "string"}},
                "required": ["name"]
            }
        });
        assert!(validate_args(&rows, &json!([{"name": "a"}])).is_ok());
        let err = validate_args(&rows, &json!([{"name": 1}])).unwrap_err();
        assert!(matches!(err, ToolError::InvalidArgs(m) if m == "$[0].name must be string"));
    }

    #[test]
    fn rejects_additional_where_forbidden() {
        assert!(validate_args(&schema(), &json!({"path": "a", "zzz": 1})).is_err());
    }

    // Task 103: additionalProperties:false also holds inside nested objects
    // and in schemas with no `properties` map at all.
    #[test]
    fn rejects_nested_and_schemaless_additional() {
        let err = validate_args(
            &schema(),
            &json!({"path": "a", "opts": {"deep": true, "extra": 1}}),
        )
        .unwrap_err();
        assert!(matches!(err, ToolError::InvalidArgs(m) if m == "$.opts forbids field: extra"));

        let no_props = json!({"type": "object", "additionalProperties": false});
        assert!(validate_args(&no_props, &json!({})).is_ok());
        assert!(validate_args(&no_props, &json!({"x": 1})).is_err());
    }

    #[test]
    fn rejects_malformed_schema() {
        assert!(validate_args(&json!([]), &json!({})).is_err());
        assert!(validate_args(
            &json!({"type": "object", "properties": {"x": {"type": "weird"}}}),
            &json!({"x": 1})
        )
        .is_err());
    }

    #[test]
    fn schema_serialization_is_byte_stable() {
        // O22-21: the bytes validation reads must be stable across runs —
        // serde_json maps keep insertion order (preserve_order), so two
        // serializations of the same schema are byte-identical
        // (no HashMap order leaks into validation).
        let first = serde_json::to_vec(&schema()).expect("serialize");
        let second = serde_json::to_vec(&schema()).expect("serialize");
        assert_eq!(first, second);
        let back: Value = serde_json::from_slice(&first).expect("parse");
        assert_eq!(serde_json::to_vec(&back).expect("reserialize"), first);
    }

    // Task 106: beyond byte stability, property keys must keep insertion
    // order (serde_json preserve_order) — a HashMap-backed map would
    // reorder these across runs and fail this check.
    #[test]
    fn schema_property_order_is_stable() {
        let text = serde_json::to_string(&schema()).expect("serialize");
        let mut last = 0;
        for key in ["path", "count", "mode", "opts", "tags"] {
            let at = text.find(&format!("\"{key}\":")).expect("key present");
            assert!(at > last, "property {key} out of insertion order");
            last = at;
        }
    }

    // Task 151 (upstream parity): unknown and unenforced keywords are
    // tolerated, never rejected — upstream registration validates nothing
    // but the dict-ness of `parameters` (registry.py:793-798).
    #[test]
    fn unknown_keywords_are_tolerated() {
        let schema = json!({
            "type": "object",
            "properties": {
                "p": {"type": "string", "format": "uri", "title": "P",
                      "examples": ["a"], "minItems": 3, "x-custom": true}
            },
            "required": ["p"]
        });
        assert!(validate_args(&schema, &json!({"p": "a"})).is_ok());
    }

    // Task 152: a $ref schema is refused with a typed error, not silently
    // accepted — this gate cannot dereference (upstream resolves
    // document-local refs at coercion time, schema_sanitizer.py:67).
    #[test]
    fn rejects_ref() {
        let root = json!({"$ref": "#/definitions/a"});
        let err = validate_args(&root, &json!({})).unwrap_err();
        assert!(matches!(err, ToolError::InvalidArgs(m) if m.contains("$ref")));
        let nested = json!({"type": "object", "properties": {"a": {"$ref": "#/definitions/a"}}});
        assert!(validate_args(&nested, &json!({"a": 1})).is_err());
        let in_items = json!({"type": "array", "items": {"$ref": "#/x"}});
        assert!(validate_args(&in_items, &json!(["v"])).is_err());
        let in_union = json!({"type": "object", "properties": {
            "v": {"anyOf": [{"$ref": "#/x"}, {"type": "string"}]}
        }});
        assert!(validate_args(&in_union, &json!({"v": "s"})).is_err());
    }

    // Task 102: enum values are validated; the schema default is not
    // consulted when the field is omitted.
    #[test]
    fn validates_enum_with_default() {
        let schema = json!({
            "type": "object",
            "properties": {"m": {"enum": ["a", "b"], "default": "a"}}
        });
        assert!(validate_args(&schema, &json!({"m": "b"})).is_ok());
        let err = validate_args(&schema, &json!({"m": "z"})).unwrap_err();
        assert!(matches!(err, ToolError::InvalidArgs(m) if m.contains("not in enum")));
        assert!(validate_args(&schema, &json!({})).is_ok());
    }

    // Task 153: integer (and number) minimum/maximum bounds are enforced.
    #[test]
    fn validates_integer_min_max() {
        let schema = json!({
            "type": "object",
            "properties": {"n": {"type": "integer", "minimum": 1, "maximum": 10}}
        });
        assert!(validate_args(&schema, &json!({"n": 1})).is_ok());
        assert!(validate_args(&schema, &json!({"n": 10})).is_ok());
        assert!(validate_args(&schema, &json!({"n": 0})).is_err());
        assert!(validate_args(&schema, &json!({"n": 11})).is_err());
        let num = json!({
            "type": "object",
            "properties": {"x": {"type": "number", "minimum": 0.5}}
        });
        assert!(validate_args(&num, &json!({"x": 0.5})).is_ok());
        assert!(validate_args(&num, &json!({"x": 0.4})).is_err());
    }

    // Task 154: string minLength/maxLength (code points) and unanchored
    // pattern matching are enforced; uncompilable patterns are ignored.
    #[test]
    fn validates_string_length_and_pattern() {
        let schema = json!({
            "type": "object",
            "properties": {
                "s": {"type": "string", "minLength": 2, "maxLength": 4, "pattern": "^[a-z]+$"}
            }
        });
        assert!(validate_args(&schema, &json!({"s": "abc"})).is_ok());
        assert!(validate_args(&schema, &json!({"s": "a"})).is_err());
        assert!(validate_args(&schema, &json!({"s": "abcde"})).is_err());
        assert!(validate_args(&schema, &json!({"s": "AB1"})).is_err());
        // JSON Schema patterns are unanchored searches.
        let unanchored = json!({
            "type": "object",
            "properties": {"s": {"type": "string", "pattern": "b"}}
        });
        assert!(validate_args(&unanchored, &json!({"s": "abc"})).is_ok());
        // Length counts code points, not bytes.
        let unicode = json!({
            "type": "object",
            "properties": {"s": {"type": "string", "minLength": 3}}
        });
        assert!(validate_args(&unicode, &json!({"s": "héé"})).is_ok());
        // A pattern that fails to compile is ignored (upstream tolerance).
        let uncompilable = json!({
            "type": "object",
            "properties": {"s": {"type": "string", "pattern": "["}}
        });
        assert!(validate_args(&uncompilable, &json!({"s": "anything"})).is_ok());
    }

    // Task 157: an explicit null is a present value failing its type check;
    // an absent key is a missing-field failure. Null passes only where the
    // schema admits it (type union or null-typed branch).
    #[test]
    fn distinguishes_null_from_missing() {
        let schema = json!({
            "type": "object",
            "properties": {"s": {"type": "string"}},
            "required": ["s"]
        });
        let missing = validate_args(&schema, &json!({})).unwrap_err().to_string();
        let null_value = validate_args(&schema, &json!({"s": null}))
            .unwrap_err()
            .to_string();
        assert!(missing.contains("missing required field"));
        assert!(null_value.contains("must be string"));
        // Optional: absent is fine, explicit null is a type failure.
        let optional = json!({"type": "object", "properties": {"s": {"type": "string"}}});
        assert!(validate_args(&optional, &json!({})).is_ok());
        assert!(validate_args(&optional, &json!({"s": null})).is_err());
        // Schemas that admit null accept an explicit null value.
        let nullable = json!({
            "type": "object",
            "properties": {
                "a": {"type": ["string", "null"]},
                "b": {"anyOf": [{"type": "string"}, {"type": "null"}]}
            }
        });
        assert!(validate_args(&nullable, &json!({"a": null, "b": null})).is_ok());
        assert!(validate_args(&nullable, &json!({"a": "x", "b": "y"})).is_ok());
    }

    // Tasks 102 + 158: the validator never applies schema defaults. A
    // required field with a default is still missing when omitted, and the
    // entry point returns Result<(), _> so args cannot be mutated.
    #[test]
    fn never_applies_defaults() {
        let schema = json!({
            "type": "object",
            "properties": {
                "mode": {"type": "string", "enum": ["r", "w"], "default": "r"},
                "n": {"type": "integer", "default": 1}
            },
            "required": ["mode"]
        });
        let err = validate_args(&schema, &json!({})).unwrap_err();
        assert!(
            matches!(err, ToolError::InvalidArgs(m) if m.contains("missing required field: mode"))
        );
        // A provided value equal to the default still validates.
        assert!(validate_args(&schema, &json!({"mode": "r"})).is_ok());
        assert!(validate_args(&schema, &json!({"mode": "w", "n": 2})).is_ok());
    }

    // Task 214: anyOf matches any branch, oneOf exactly one; type unions
    // ("type": [...]) are supported; branch constraints apply.
    #[test]
    fn validates_anyof_oneof_unions() {
        let any = json!({
            "type": "object",
            "properties": {
                "v": {"anyOf": [{"type": "string"}, {"type": "integer", "minimum": 1}]}
            }
        });
        assert!(validate_args(&any, &json!({"v": "s"})).is_ok());
        assert!(validate_args(&any, &json!({"v": 2})).is_ok());
        assert!(validate_args(&any, &json!({"v": 0})).is_err());
        assert!(validate_args(&any, &json!({"v": true})).is_err());
        let one = json!({
            "type": "object",
            "properties": {
                "v": {"oneOf": [{"type": "integer"}, {"type": "integer", "minimum": 0}]}
            }
        });
        assert!(validate_args(&one, &json!({"v": -1})).is_ok());
        let err = validate_args(&one, &json!({"v": 1})).unwrap_err();
        assert!(matches!(err, ToolError::InvalidArgs(m) if m.contains("exactly one oneOf branch")));
    }

    // Task 212: nesting beyond the cap is a typed error, not a stack
    // overflow. The cap matches serde_json's parse limit, so any schema
    // that arrived as JSON text still validates.
    #[test]
    fn caps_recursion_depth() {
        fn nested_schema(depth: usize) -> Value {
            let mut v = json!({"type": "string"});
            for _ in 0..depth {
                let mut props = serde_json::Map::new();
                props.insert("x".to_string(), v);
                let mut o = serde_json::Map::new();
                o.insert("type".to_string(), json!("object"));
                o.insert("properties".to_string(), Value::Object(props));
                v = Value::Object(o);
            }
            v
        }
        fn nested_args(depth: usize) -> Value {
            let mut v = json!("leaf");
            for _ in 0..depth {
                let mut o = serde_json::Map::new();
                o.insert("x".to_string(), v);
                v = Value::Object(o);
            }
            v
        }
        assert!(validate_args(&nested_schema(60), &nested_args(60)).is_ok());
        let err = validate_args(&nested_schema(100), &nested_args(100)).unwrap_err();
        assert!(
            matches!(err, ToolError::InvalidArgs(m) if m.contains("maximum schema nesting depth"))
        );
    }

    // Task 213: a schema over the byte cap is refused before validation.
    #[test]
    fn caps_schema_size() {
        let at_cap = json!({
            "type": "object",
            "description": "x".repeat(MAX_SCHEMA_BYTES - 100)
        });
        assert!(validate_args(&at_cap, &json!({})).is_ok());
        let over = json!({
            "type": "object",
            "description": "x".repeat(MAX_SCHEMA_BYTES + 1)
        });
        let err = validate_args(&over, &json!({})).unwrap_err();
        assert!(matches!(err, ToolError::InvalidArgs(m) if m.contains("exceeds maximum")));
    }

    // Task 216: schemas are inert data. A catastrophic-backtracking-looking
    // pattern is a linear-time match for the backtrack-free engine (not code
    // execution), and executable-looking unknown keywords are never
    // interpreted — upstream treats schemas as inert dicts too
    // (registry.py:793-798).
    #[test]
    fn schema_stays_inert_data() {
        let redos = json!({
            "type": "object",
            "properties": {"s": {"type": "string", "pattern": "(a+)+$"}}
        });
        assert!(validate_args(&redos, &json!({"s": "aaa"})).is_ok());
        assert!(validate_args(&redos, &json!({"s": "aaab"})).is_err());
        let scary = json!({
            "type": "object",
            "properties": {
                "x": {"type": "string", "exec": "rm -rf /", "eval": "process.exit(1)"}
            }
        });
        assert!(validate_args(&scary, &json!({"x": "safe"})).is_ok());
    }

    // Task 217: golden snapshots of validation errors — one exact message
    // per error site. The strings are observable surface (dispatch reports
    // them as `InvalidArgs`); any change here is a breaking format change,
    // not a refactor. All names match the inner message (ToolError's
    // Display adds the `invalid arguments: ` prefix).
    #[test]
    fn golden_validation_error_snapshots() {
        let bounds = json!({
            "type": "object",
            "properties": {"n": {"type": "integer", "minimum": 1, "maximum": 10}}
        });
        let lengths = json!({
            "type": "object",
            "properties": {"s": {"type": "string", "minLength": 2, "maxLength": 4,
                                 "pattern": "^[a-z]+$"}}
        });
        let mut cases: Vec<(Value, Value, String)> = vec![
            // Non-object schema root.
            (
                json!([]),
                json!({}),
                "schema at $ is not an object".to_string(),
            ),
            // $ref refused anywhere (task 152).
            (
                json!({"$ref": "#/definitions/a"}),
                json!({}),
                "$ contains unsupported keyword: $ref (dereferencing is not supported)".to_string(),
            ),
            // Missing required is a presence check (task 157).
            (
                schema(),
                json!({}),
                "$ missing required field: path".to_string(),
            ),
            // Scalar type and union type display (task 214).
            (
                schema(),
                json!({"path": 1}),
                "$.path must be string".to_string(),
            ),
            (
                json!({"type": "object", "properties": {"v": {"type": ["string", "null"]}}}),
                json!({"v": 1}),
                "$.v must be string|null".to_string(),
            ),
            (
                schema(),
                json!({"path": "a", "mode": "x"}),
                "$.mode value not in enum".to_string(),
            ),
            (
                schema(),
                json!({"path": "a", "zzz": 1}),
                "$ forbids field: zzz".to_string(),
            ),
            (
                schema(),
                json!({"path": "a", "tags": ["x", 1]}),
                "$.tags[1] must be string".to_string(),
            ),
            (
                bounds.clone(),
                json!({"n": 0}),
                "$.n must be >= 1".to_string(),
            ),
            (bounds, json!({"n": 11}), "$.n must be <= 10".to_string()),
            (
                lengths.clone(),
                json!({"s": "a"}),
                "$.s must be at least 2 characters".to_string(),
            ),
            (
                lengths.clone(),
                json!({"s": "abcde"}),
                "$.s must be at most 4 characters".to_string(),
            ),
            (
                lengths,
                json!({"s": "AB1"}),
                "$.s does not match pattern: ^[a-z]+$".to_string(),
            ),
            // Union failures: anyOf none, oneOf count.
            (
                json!({"type": "object", "properties": {
                    "v": {"anyOf": [{"type": "string"}, {"type": "integer", "minimum": 1}]}
                }}),
                json!({"v": true}),
                "$.v does not match any anyOf branch".to_string(),
            ),
            (
                json!({"type": "object", "properties": {
                    "v": {"oneOf": [{"type": "integer"}, {"type": "integer", "minimum": 0}]}
                }}),
                json!({"v": 1}),
                "$.v must match exactly one oneOf branch (matched 2)".to_string(),
            ),
            // Malformed schema: unknown type name, non-string type value,
            // empty type array.
            (
                json!({"type": "object", "properties": {"x": {"type": "weird"}}}),
                json!({"x": 1}),
                "$.x has unsupported type: weird".to_string(),
            ),
            (
                json!({"type": "object", "properties": {"x": {"type": 5}}}),
                json!({"x": 1}),
                "$.x has unsupported type: 5".to_string(),
            ),
            (
                json!({"type": "object", "properties": {"x": {"type": []}}}),
                json!({"x": 1}),
                "$.x has unsupported type: []".to_string(),
            ),
        ];
        // Depth cap (task 212): the 130th nesting level is the first beyond
        // the cap, and the error names its full path.
        let mut deep = json!({"type": "string"});
        for _ in 0..129 {
            deep = json!({ "a": deep });
        }
        cases.push((
            deep,
            json!({}),
            format!(
                "$.a{} exceeds maximum schema nesting depth of {MAX_SCHEMA_DEPTH}",
                ".a".repeat(128)
            ),
        ));
        // Size cap (task 213): the message carries the actual byte count and
        // the fixed cap constant.
        let over = json!({
            "type": "object",
            "description": "x".repeat(MAX_SCHEMA_BYTES + 1)
        });
        let over_bytes = serde_json::to_vec(&over).expect("serialize");
        cases.push((
            over,
            json!({}),
            format!(
                "schema size {} bytes exceeds maximum of {MAX_SCHEMA_BYTES}",
                over_bytes.len()
            ),
        ));
        for (case_schema, case_args, expected) in &cases {
            let ToolError::InvalidArgs(msg) = validate_args(case_schema, case_args).unwrap_err()
            else {
                panic!("expected a typed InvalidArgs error");
            };
            assert_eq!(msg, *expected, "golden error message drifted");
        }
    }

    // Task 219: argument values are checked, never quoted. A rejected call
    // names the path and the expectation; the value that arrived (secret or
    // not) must not appear in the message.
    #[test]
    fn errors_never_embed_argument_values() {
        let secret = "sk-EXAMPLE-VALUE-NOT-REAL";
        let s = json!({
            "type": "object",
            "properties": {
                "m": {"type": "string", "enum": ["r", "w"]},
                "n": {"type": "integer"},
                "s": {"type": "string", "pattern": "^[a-z]+$"},
                "o": {"type": "object", "additionalProperties": false}
            },
            "additionalProperties": false
        });
        let calls = vec![
            json!({"m": secret}),             // enum miss
            json!({"n": secret}),             // type miss
            json!({"s": secret}),             // pattern miss
            json!({"o": {"token": secret}}),  // nested forbid (key is named, value is not)
            json!({"m": 1, "extra": secret}), // root forbid
        ];
        for args in &calls {
            let ToolError::InvalidArgs(msg) = validate_args(&s, args).unwrap_err() else {
                panic!("expected a typed InvalidArgs error");
            };
            assert!(!msg.contains(secret), "argument value leaked: {msg}");
        }
    }

    // Task 219: `examples` (and `default`) are unknown keywords — tolerated
    // (task 151) but never read — so their content cannot reach an error.
    #[test]
    fn schema_examples_stay_out_of_error_messages() {
        let secret = "EXAMPLE-SECRET-FROM-SCHEMA-EXAMPLES";
        let enum_schema = json!({
            "type": "object",
            "properties": {
                "k": {"type": "string", "enum": ["a"], "examples": [secret],
                      "default": secret}
            },
            "required": ["k"]
        });
        for args in [json!({}), json!({"k": 1}), json!({"k": "b"})] {
            let ToolError::InvalidArgs(msg) = validate_args(&enum_schema, &args).unwrap_err()
            else {
                panic!("expected a typed InvalidArgs error");
            };
            assert!(!msg.contains(secret), "schema example leaked: {msg}");
        }
        // The pattern-failure message quotes the pattern (schema-authored
        // constraint) but still not the example content.
        let pattern_schema = json!({
            "type": "object",
            "properties": {"k": {"type": "string", "pattern": "^[a-z]+$",
                                 "examples": [secret]}}
        });
        let ToolError::InvalidArgs(msg) =
            validate_args(&pattern_schema, &json!({"k": "NOT-MATCHING"})).unwrap_err()
        else {
            panic!("expected a typed InvalidArgs error");
        };
        assert_eq!(msg, "$.k does not match pattern: ^[a-z]+$");
        assert!(!msg.contains(secret));
    }
}
