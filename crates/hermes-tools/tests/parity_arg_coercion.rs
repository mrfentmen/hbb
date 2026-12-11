//! Parity tests for `tools/arg_coercion.py` @ a6d60ed.
//!
//! Oracle: `tests/agent/test_tool_arg_coercion.py` (all cases). Tier: `unit`.
//!
//! Mocked-schema cases use [`coerce_args_for_parameters`] directly (the Rust
//! seam for upstream's `patch(registry.get_schema)`); global-registry cases
//! register synthetic tools with unique names then call [`coerce_tool_args`].

use std::sync::Arc;

use hermes_tools::arg_coercion::{
    coerce_args_for_parameters, coerce_boolean, coerce_number, coerce_tool_args, coerce_value,
    normalize_json_strings_for_schema, resolve_local_schema_ref, schema_accepts_kind,
    schema_allows_null, unrename_tool_args,
};
use hermes_tools::registry::{ToolHandler, ToolResult};
use serde_json::{json, Value};

fn parameters(properties: Value) -> Value {
    json!({"type": "object", "properties": properties})
}

fn coerce_with_props(properties: Value, args: Value) -> Value {
    let params = parameters(properties);
    coerce_args_for_parameters(args, &params)
}

struct OkHandler;
impl ToolHandler for OkHandler {
    fn call(&self, _: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        ToolResult::Text("{}".to_string())
    }
}

fn register_global(name: &str, properties: Value) {
    let schema = json!({
        "name": name,
        "description": "test",
        "parameters": {"type": "object", "properties": properties},
    });
    hermes_tools::registry::registry()
        .register(
            name,
            "ac_test",
            schema,
            Arc::new(OkHandler),
            None,
            None,
            vec![],
            None,
            None,
            None,
            None,
            None,
            false,
        )
        .expect("register");
}

// ── _coerce_number ─────────────────────────────────────────────────────────

#[test]
fn oracle_integer_string() {
    assert_eq!(coerce_number("42", false), json!(42));
    assert!(coerce_number("42", false).is_i64());
}

#[test]
fn oracle_negative_integer() {
    assert_eq!(coerce_number("-7", false), json!(-7));
}

#[test]
fn oracle_integer_only_rejects_float() {
    let out = coerce_number("3.14", true);
    assert_eq!(out, json!("3.14"));
    assert!(out.is_string());
}

#[test]
fn oracle_number_float_and_rejects() {
    assert_eq!(coerce_number("2.25", false), json!(2.25));
    assert_eq!(coerce_number("oops", false), json!("oops"));
    // inf/nan are not JSON-serializable: original kept.
    assert_eq!(coerce_number("inf", false), json!("inf"));
    assert_eq!(coerce_number("nan", false), json!("nan"));
}

// ── _coerce_boolean ────────────────────────────────────────────────────────

#[test]
fn oracle_true_lowercase() {
    assert_eq!(coerce_boolean("true"), json!(true));
    assert_eq!(coerce_boolean("TRUE"), json!(true));
    assert_eq!(coerce_boolean("False"), json!(false));
}

#[test]
fn oracle_one_zero_not_coerced() {
    assert_eq!(coerce_boolean("1"), json!("1"));
    assert_eq!(coerce_boolean("0"), json!("0"));
}

// ── _coerce_value ──────────────────────────────────────────────────────────

#[test]
fn oracle_value_integer_type() {
    assert_eq!(
        coerce_value(json!("5"), &json!("integer"), None),
        json!(5)
    );
}

#[test]
fn oracle_value_array_parsed_from_json_string() {
    assert_eq!(
        coerce_value(json!("[\"a\", \"b\"]"), &json!("array"), None),
        json!(["a", "b"])
    );
    assert_eq!(
        coerce_value(json!("[1, 2, 3]"), &json!("array"), None),
        json!([1, 2, 3])
    );
}

#[test]
fn oracle_value_union_and_null() {
    // Union tries each branch in order.
    assert_eq!(
        coerce_value(json!("42"), &json!(["integer", "string"]), None),
        json!(42)
    );
    // Nullable "null" becomes Null when the schema allows it.
    let nullable = json!({"type": ["string", "null"]});
    assert_eq!(
        coerce_value(json!("null"), &json!("string"), Some(&nullable)),
        Value::Null
    );
    // Without null permission the string survives.
    assert_eq!(
        coerce_value(
            json!("null"),
            &json!("string"),
            Some(&json!({"type": "string"}))
        ),
        json!("null")
    );
}

// ── coerce_tool_args via parameters (mocked registry) ─────────────────────

#[test]
fn oracle_coerces_integer_arg() {
    let out = coerce_with_props(json!({"limit": {"type": "integer"}}), json!({"limit": "10"}));
    assert_eq!(out["limit"], json!(10));
    assert!(out["limit"].is_i64());
}

#[test]
fn oracle_leaves_already_correct_types() {
    let out = coerce_with_props(json!({"limit": {"type": "integer"}}), json!({"limit": 10}));
    assert_eq!(out["limit"], json!(10));
}

#[test]
fn oracle_empty_args() {
    let params = parameters(json!({"limit": {"type": "integer"}}));
    assert_eq!(
        coerce_args_for_parameters(json!({}), &params),
        json!({})
    );
    // Global path with no registration needed: empty returns early.
    assert_eq!(coerce_tool_args("ac_never_registered_empty", json!({})), json!({}));
}

#[test]
fn oracle_unknown_keys_pass_through() {
    let out = coerce_with_props(
        json!({"limit": {"type": "integer"}}),
        json!({"limit": "10", "extra": "keep"}),
    );
    assert_eq!(out["limit"], json!(10));
    assert_eq!(out["extra"], json!("keep"));
}

#[test]
fn oracle_missing_properties_returns_original() {
    // No properties map: nothing to coerce against.
    let params = json!({"type": "object"});
    let args = json!({"limit": "10"});
    assert_eq!(coerce_args_for_parameters(args.clone(), &params), args);
}

#[test]
fn oracle_non_object_args_returned() {
    let params = parameters(json!({"limit": {"type": "integer"}}));
    assert_eq!(
        coerce_args_for_parameters(json!([1, 2]), &params),
        json!([1, 2])
    );
    assert_eq!(
        coerce_args_for_parameters(Value::Null, &params),
        Value::Null
    );
}

// ── global registry path ───────────────────────────────────────────────────

#[test]
fn oracle_global_coerces_integer_and_bool() {
    register_global(
        "ac_global_num_bool",
        json!({"score": {"type": "number"}, "done": {"type": "boolean"}}),
    );
    let out = coerce_tool_args(
        "ac_global_num_bool",
        json!({"score": "2.25", "done": "true"}),
    );
    assert_eq!(out["score"], json!(2.25));
    assert_eq!(out["done"], json!(true));
}

#[test]
fn oracle_global_unknown_tool_returns_original() {
    let args = json!({"limit": "10"});
    assert_eq!(
        coerce_tool_args("ac_no_such_tool_xyz_123", args.clone()),
        args
    );
}

#[test]
fn oracle_read_like_schema_offsets() {
    // Mirrors upstream `test_real_read_file_schema` shape (offset/limit ints).
    register_global(
        "ac_global_read_like",
        json!({
            "path": {"type": "string"},
            "offset": {"type": "integer"},
            "limit": {"type": "integer"},
        }),
    );
    let out = coerce_tool_args(
        "ac_global_read_like",
        json!({"path": "foo.py", "offset": "10", "limit": "100"}),
    );
    assert_eq!(out["path"], json!("foo.py"));
    assert_eq!(out["offset"], json!(10));
    assert!(out["offset"].is_i64());
    assert_eq!(out["limit"], json!(100));
    assert!(out["limit"].is_i64());
}

#[test]
fn oracle_wraps_bare_string_in_list() {
    let out = coerce_with_props(
        json!({"urls": {"type": "array", "items": {"type": "string"}}}),
        json!({"urls": "https://a.com"}),
    );
    assert_eq!(out["urls"], json!(["https://a.com"]));
}

#[test]
fn oracle_wraps_bare_scalar_in_list() {
    let out = coerce_with_props(
        json!({"ids": {"type": "array", "items": {"type": "integer"}}}),
        json!({"ids": 7}),
    );
    assert_eq!(out["ids"], json!([7]));
}

#[test]
fn oracle_parses_json_array_string() {
    let out = coerce_with_props(
        json!({"tags": {"type": "array", "items": {"type": "string"}}}),
        json!({"tags": "[\"a\", \"b\"]"}),
    );
    assert_eq!(out["tags"], json!(["a", "b"]));
}

#[test]
fn oracle_nullable_null_not_wrapped() {
    // Nullable "null" becomes Null, not ["null"].
    let out = coerce_with_props(
        json!({"mode": {"type": ["string", "null"]}}),
        json!({"mode": "null"}),
    );
    assert_eq!(out["mode"], Value::Null);
    // Null itself is preserved (tool default handling decides omit vs empty).
    let out = coerce_with_props(
        json!({"tags": {"type": "array", "items": {"type": "string"}}}}),
        json!({"tags": Value::Null}),
    );
    assert_eq!(out["tags"], Value::Null);
}

// ── _schema_accepts_kind ───────────────────────────────────────────────────

#[test]
fn oracle_accepts_plain_type() {
    let array = json!({"type": "array"});
    assert!(schema_accepts_kind(&array, "array", &array));
    let object = json!({"type": "object"});
    assert!(schema_accepts_kind(&object, "object", &object));
    let string = json!({"type": "string"});
    assert!(!schema_accepts_kind(&string, "array", &string));
}

#[test]
fn oracle_accepts_non_dict() {
    assert!(!schema_accepts_kind(&Value::Null, "array", &Value::Null));
    assert!(!schema_accepts_kind(&json!("array"), "array", &json!("array")));
}

#[test]
fn oracle_accepts_union_and_list_type() {
    let union = json!({"anyOf": [{"type": "string"}, {"type": "array"}]});
    assert!(schema_accepts_kind(&union, "array", &union));
    assert!(!schema_accepts_kind(&union, "object", &union));
    let list_type = json!({"type": ["string", "array"]});
    assert!(schema_accepts_kind(&list_type, "array", &list_type));
}

#[test]
fn oracle_recursive_union_refs_keep_noncyclic_alternatives() {
    for union_key in ["anyOf", "oneOf", "allOf"] {
        let mut root = json!({"$defs": {"Node": {}}});
        root["$defs"]["Node"][union_key] =
            json!([{"$ref": "#/$defs/Node"}, {"type": "object"}]);
        let node = root["$defs"]["Node"].clone();
        assert!(!schema_accepts_kind(&node, "array", &root));
        let schema = json!({"type": "array", "items": {"$ref": "#/$defs/Node"}});
        let out = normalize_json_strings_for_schema(
            json!(["{\"street\": \"Alpha Ave\"}"]),
            &schema,
            &root,
        );
        assert_eq!(out, json!([{"street": "Alpha Ave"}]));
    }
}

// ── _normalize_json_strings_for_schema ─────────────────────────────────────

#[test]
fn oracle_parses_json_string_array_when_schema_expects_array() {
    let schema = json!({"type": "array", "items": {"type": "string"}});
    let out = normalize_json_strings_for_schema(
        json!("[\"git status\", \"bun test\"]"),
        &schema,
        &schema,
    );
    assert_eq!(out, json!(["git status", "bun test"]));
}

#[test]
fn oracle_native_list_noop_equal() {
    // Python pins identity (`is`); Rust pins equality (ownership).
    let schema = json!({"type": "array", "items": {"type": "object", "properties": {}}});
    let value = json!([{"id": "1"}]);
    let out = normalize_json_strings_for_schema(value.clone(), &schema, &schema);
    assert_eq!(out, value);
}

#[test]
fn oracle_non_dict_schema_returns_value() {
    assert_eq!(
        normalize_json_strings_for_schema(json!("x"), &Value::Null, &Value::Null),
        json!("x")
    );
}

#[test]
fn oracle_string_subfield_with_json_content_preserved() {
    let params = json!({
        "type": "object",
        "properties": {
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "content": {"type": "string"},
                    },
                },
            },
        },
    });
    let out = coerce_args_for_parameters(
        json!({"items": [{"id": "1", "content": "{\"not\": \"parsed\"}"}]}),
        &params,
    );
    assert_eq!(out["items"][0]["content"], json!("{\"not\": \"parsed\"}"));
}

// ── nested $ref cases ──────────────────────────────────────────────────────

fn array_of_objects_params() -> Value {
    json!({
        "type": "object",
        "properties": {
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "content": {"type": "string"},
                    },
                },
            },
        },
    })
}

#[test]
fn oracle_array_elements_as_json_strings_are_parsed() {
    let params = array_of_objects_params();
    let out = coerce_args_for_parameters(
        json!({"items": ["{\"id\": \"1\", \"content\": \"x\"}"]}),
        &params,
    );
    assert_eq!(out["items"], json!([{"id": "1", "content": "x"}]));
}

#[test]
fn oracle_object_arg_referenced_via_defs_is_parsed() {
    let params = json!({
        "type": "object",
        "$defs": {
            "Address": {
                "type": "object",
                "properties": {
                    "street": {"type": "string"},
                    "zip": {"type": "string"},
                },
            },
        },
        "properties": {"address": {"$ref": "#/$defs/Address"}},
    });
    let out = coerce_args_for_parameters(
        json!({"address": "{\"street\": \"Alpha Ave\", \"zip\": \"A-001\"}"}),
        &params,
    );
    assert_eq!(
        out["address"],
        json!({"street": "Alpha Ave", "zip": "A-001"})
    );
}

#[test]
fn oracle_scalar_args_behind_a_ref_are_coerced() {
    let params = json!({
        "type": "object",
        "$defs": {"Count": {"type": "integer"}, "Flag": {"type": "boolean"}},
        "properties": {
            "count": {"$ref": "#/$defs/Count"},
            "verbose": {"$ref": "#/$defs/Flag", "description": "a keyword beside $ref"},
        },
    });
    let out = coerce_args_for_parameters(
        json!({"count": "5", "verbose": "true"}),
        &params,
    );
    assert_eq!(out, json!({"count": 5, "verbose": true}));
}

#[test]
fn oracle_ref_paths_through_arrays_and_percent_escapes_resolve() {
    let params = json!({
        "type": "object",
        "$defs": {"My Type": {"type": "integer"}},
        "properties": {
            "limit": {"anyOf": [{"type": "integer"}, {"type": "null"}]},
            "offset": {"$ref": "#/properties/limit/anyOf/0"},
            "page": {"$ref": "#/$defs/My%20Type"},
        },
    });
    let out = coerce_args_for_parameters(json!({"offset": "7", "page": "3"}), &params);
    assert_eq!(out, json!({"offset": 7, "page": 3}));
}

#[test]
fn oracle_malformed_pointer_escape_is_left_unresolved() {
    let params = json!({
        "type": "object",
        "$defs": {"a~2b": {"type": "integer"}},
        "properties": {"count": {"$ref": "#/$defs/a~2b"}},
    });
    assert_eq!(
        coerce_args_for_parameters(json!({"count": "5"}), &params),
        json!({"count": "5"})
    );
}

#[test]
fn oracle_sanitized_keys_behind_a_ref_map_back_to_wire_names() {
    let params = json!({
        "type": "object",
        "$defs": {"Person": {"type": "object", "properties": {"first name": {"type": "string"}}}},
        "properties": {"person": {"$ref": "#/$defs/Person"}},
    });
    let out = coerce_args_for_parameters(
        json!({"person": {"first_name": "Ada"}}),
        &params,
    );
    assert_eq!(out, json!({"person": {"first name": "Ada"}}));
}

#[test]
fn oracle_array_item_referenced_via_defs_is_parsed() {
    let params = json!({
        "type": "object",
        "$defs": {"Address": {"type": "object", "properties": {"street": {"type": "string"}}}},
        "properties": {"addresses": {"type": "array", "items": {"$ref": "#/$defs/Address"}}},
    });
    let out = coerce_args_for_parameters(
        json!({"addresses": ["{\"street\": \"Alpha Ave\"}"]}),
        &params,
    );
    assert_eq!(out["addresses"], json!([{"street": "Alpha Ave"}]));
}

#[test]
fn oracle_external_and_cyclic_refs_are_preserved() {
    for (r, definitions) in [
        ("https://example.com/address.json", json!({})),
        ("#/$defs/Address", json!({"Address": {"$ref": "#/$defs/Address"}})),
    ] {
        let params = json!({
            "type": "object",
            "$defs": definitions,
            "properties": {"address": {"$ref": r}},
        });
        let raw = "{\"street\": \"Alpha Ave\"}";
        let out = coerce_args_for_parameters(json!({"address": raw}), &params);
        assert_eq!(out["address"], json!(raw));
    }
}

#[test]
fn oracle_todo_like_schema_element_strings() {
    // Mirrors upstream `test_real_todo_schema_element_strings` shape.
    let params = json!({
        "type": "object",
        "properties": {
            "todos": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "content": {"type": "string"},
                        "status": {"type": "string"},
                    },
                },
            },
        },
    });
    let out = coerce_args_for_parameters(
        json!({"todos": ["{\"id\": \"1\", \"content\": \"x\", \"status\": \"pending\"}"]}),
        &params,
    );
    assert_eq!(
        out["todos"][0],
        json!({"id": "1", "content": "x", "status": "pending"})
    );
}

// ── resolve_local_schema_ref edges ─────────────────────────────────────────

#[test]
fn oracle_resolve_percent_and_sibling_wins() {
    let root = json!({"$defs": {"My Type": {"type": "integer"}}});
    let schema = json!({"$ref": "#/$defs/My%20Type"});
    assert_eq!(
        resolve_local_schema_ref(&schema, &root),
        json!({"type": "integer"})
    );
    // Sibling keywords are kept; the referenced schema wins on conflict.
    let with_sibling = json!({"$ref": "#/$defs/My%20Type", "description": "keep"});
    assert_eq!(
        resolve_local_schema_ref(&with_sibling, &root),
        json!({"type": "integer", "description": "keep"})
    );
    // Remote refs come back unchanged.
    let remote = json!({"$ref": "https://example.com/a.json"});
    assert_eq!(resolve_local_schema_ref(&remote, &root), remote);
}

#[test]
fn oracle_allows_null_edges() {
    assert!(schema_allows_null(Some(&json!({"type": "null"}))));
    assert!(schema_allows_null(Some(&json!({"type": ["string", "null"]}))));
    assert!(schema_allows_null(Some(&json!({"nullable": true}))));
    assert!(schema_allows_null(Some(
        &json!({"anyOf": [{"type": "string"}, {"type": "null"}]})
    )));
    assert!(!schema_allows_null(Some(&json!({"type": "string"}))));
    assert!(!schema_allows_null(None));
}

#[test]
fn oracle_unrename_maps_sanitized_keys() {
    let params = json!({
        "type": "object",
        "properties": {"first name": {"type": "string"}, "ok": {"type": "string"}},
    });
    let out = unrename_tool_args(&params, &json!({"first_name": "Ada", "ok": "b"}), &params);
    assert_eq!(out, json!({"first name": "Ada", "ok": "b"}));
}
