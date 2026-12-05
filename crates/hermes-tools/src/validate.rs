//! Strict pre-execution argument validation (O22 tasks 21-30).
//!
//! The base `model_tools::coerce_tool_args` is lenient by design (it
//! coerces). This module is the strict gate: validate a call against a
//! JSON Schema subset before anything executes, with typed errors.
//! Supported: object schemas with stable property order, required
//! fields, string/integer/number/boolean/array/object/null types,
//! nested objects and arrays, enum values, and additionalProperties.
//! The six M1 tool modules are wired in `lib.rs`; their schema snapshot
//! tests live in `tests/m1_schema_snapshots.rs`.

use serde_json::Value;

use crate::tool::ToolError;

/// Validate `args` against a JSON Schema object. Returns Ok on success.
pub fn validate_args(schema: &Value, args: &Value) -> Result<(), ToolError> {
    validate_at(schema, args, "$")
}

fn invalid(msg: String) -> ToolError {
    ToolError::InvalidArgs(msg)
}

fn validate_at(schema: &Value, args: &Value, path: &str) -> Result<(), ToolError> {
    let Some(obj) = schema.as_object() else {
        return Err(invalid(format!("schema at {path} is not an object")));
    };
    let type_name = obj.get("type").and_then(|t| t.as_str()).unwrap_or("object");
    check_type(type_name, args, path)?;
    if type_name == "object" {
        let props = obj.get("properties").and_then(|p| p.as_object());
        let required: Vec<&str> = obj
            .get("required")
            .and_then(|r| r.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default();
        let args_obj = args
            .as_object()
            .ok_or_else(|| invalid(format!("{path} must be an object")))?;
        for name in &required {
            if !args_obj.contains_key(*name) {
                return Err(invalid(format!("{path} missing required field: {name}")));
            }
        }
        let allow_extra = obj
            .get("additionalProperties")
            .and_then(|v| v.as_bool())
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
    if type_name == "array" {
        if let (Some(items), Some(arr)) = (obj.get("items"), args.as_array()) {
            for (i, item) in arr.iter().enumerate() {
                validate_at(items, item, &format!("{path}[{i}]"))?;
            }
        }
    }
    if let Some(allowed) = obj.get("enum").and_then(|e| e.as_array()) {
        if !allowed.contains(args) {
            return Err(invalid(format!("{path} value not in enum")));
        }
    }
    Ok(())
}

fn check_type(type_name: &str, args: &Value, path: &str) -> Result<(), ToolError> {
    let ok = match type_name {
        "string" => args.is_string(),
        "integer" => args.as_i64().is_some(),
        "number" => args.is_number(),
        "boolean" => args.is_boolean(),
        "array" => args.is_array(),
        "object" => args.is_object(),
        "null" => args.is_null(),
        other => return Err(invalid(format!("{path} has unsupported type: {other}"))),
    };
    if ok {
        Ok(())
    } else {
        Err(invalid(format!("{path} must be {type_name}")))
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

    #[test]
    fn rejects_additional_where_forbidden() {
        assert!(validate_args(&schema(), &json!({"path": "a", "zzz": 1})).is_err());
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
}
