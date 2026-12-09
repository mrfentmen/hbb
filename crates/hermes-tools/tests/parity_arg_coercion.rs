//! Parity tests for `tools/arg_coercion.py` @ a6d60ed.
//!
//! Oracle: `tests/agent/test_tool_arg_coercion.py` (all classes). Tier: `unit`.
//! The registry is not mutated here: schema-taking entry points are
//! exercised directly, plus unknown-tool passthrough for the
//! registry-backed `coerce_tool_args`.

use serde_json::{json, Value};

use hermes_tools::arg_coercion::{
    coerce_boolean, coerce_number, coerce_tool_args, coerce_tool_args_with_schema, coerce_value,
    normalize_json_strings_for_schema, schema_accepts_kind, schema_accepts_kind_with_root,
    schema_allows_null,
};

fn tool_schema(properties: Value) -> Value {
    json!({
        "name": "test_tool",
        "description": "test",
        "parameters": {"type": "object", "properties": properties},
    })
}

fn coerce(props: Value, args: Value) -> Value {
    let schema = tool_schema(props);
    coerce_tool_args_with_schema("test_tool", &schema, args)
}

// ── low-level number/boolean/value helpers ─────────────────────────────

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
fn oracle_float_parses_when_allowed() {
    let out = coerce_number("3.14", false);
    assert!((out.as_f64().unwrap() - 3.14).abs() < f64::EPSILON);
}

#[test]
fn oracle_true_lowercase() {
    assert_eq!(coerce_boolean("true"), json!(true));
}

#[test]
fn oracle_true_case_insensitive() {
    assert_eq!(coerce_boolean("TRUE"), json!(true));
    assert_eq!(coerce_boolean(" False "), json!(false));
}

#[test]
fn oracle_one_zero_not_boolean() {
    assert_eq!(coerce_boolean("1"), json!("1"));
    assert_eq!(coerce_boolean("0"), json!("0"));
}

#[test]
fn oracle_value_integer_type() {
    assert_eq!(coerce_value("5", &json!("integer"), &json!({})), json!(5));
}

#[test]
fn oracle_value_array_parsed_from_json_string() {
    assert_eq!(
        coerce_value("[\"a\", \"b\"]", &json!("array"), &json!({})),
        json!(["a", "b"])
    );
    assert_eq!(
        coerce_value("[1, 2, 3]", &json!("array"), &json!({})),
        json!([1, 2, 3])
    );
}

#[test]
fn oracle_value_union_tries_each_branch() {
    assert_eq!(
        coerce_value("5", &json!(["integer", "null"]), &json!({})),
        json!(5)
    );
    assert_eq!(
        coerce_value("nope", &json!(["integer", "boolean"]), &json!({})),
        json!("nope")
    );
}

#[test]
fn oracle_value_nullable_string_becomes_null() {
    let schema = json!({"type": "string", "nullable": true});
    assert_eq!(coerce_value("null", &json!("string"), &schema), Value::Null);
    assert_eq!(
        coerce_value("NULL", &json!("integer"), &json!({"type": ["integer", "null"]})),
        Value::Null
    );
}

// ── schema_allows_null ─────────────────────────────────────────────────

#[test]
fn oracle_allows_null_shapes() {
    assert!(schema_allows_null(&json!({"type": "null"})));
    assert!(schema_allows_null(&json!({"type": ["string", "null"]})));
    assert!(schema_allows_null(&json!({"type": "string", "nullable": true})));
    assert!(schema_allows_null(&json!({"anyOf": [{"type": "string"}, {"type": "null"}]})));
    assert!(schema_allows_null(&json!({"oneOf": [{"type": "null"}]})));
    assert!(!schema_allows_null(&json!({"type": "string"})));
    assert!(!schema_allows_null(&json!(null)));
    assert!(!schema_allows_null(&json!("array")));
}

// ── full coerce_tool_args ──────────────────────────────────────────────

#[test]
fn oracle_coerces_integer_arg() {
    let out = coerce(json!({"limit": {"type": "integer"}}), json!({"limit": "10"}));
    assert_eq!(out["limit"], json!(10));
    assert!(out["limit"].is_i64());
}

#[test]
fn oracle_leaves_already_correct_types() {
    let out = coerce(json!({"limit": {"type": "integer"}}), json!({"limit": 10}));
    assert_eq!(out["limit"], json!(10));
}

#[test]
fn oracle_empty_args() {
    assert_eq!(coerce(json!({"limit": {"type": "integer"}}), json!({})), json!({}));
}

#[test]
fn oracle_non_object_args_pass_through() {
    let schema = tool_schema(json!({"limit": {"type": "integer"}}));
    assert_eq!(
        coerce_tool_args_with_schema("test_tool", &schema, json!([1, 2])),
        json!([1, 2])
    );
}

#[test]
fn oracle_unknown_tool_returns_args_unchanged() {
    let args = json!({"limit": "10"});
    assert_eq!(
        coerce_tool_args("no_such_tool_xyz_abc", args.clone()),
        args
    );
}

#[test]
fn oracle_schema_without_properties_returns_args_unchanged() {
    let schema = json!({"name": "t", "parameters": {"type": "object"}});
    let args = json!({"limit": "10"});
    assert_eq!(
        coerce_tool_args_with_schema("t", &schema, args.clone()),
        args
    );
}

#[test]
fn oracle_read_file_style_offsets() {
    let out = coerce(
        json!({
            "path": {"type": "string"},
            "offset": {"type": "integer"},
            "limit": {"type": "integer"},
        }),
        json!({"path": "foo.py", "offset": "10", "limit": "100"}),
    );
    assert_eq!(out["path"], json!("foo.py"));
    assert_eq!(out["offset"], json!(10));
    assert_eq!(out["limit"], json!(100));
}

#[test]
fn oracle_unknown_arg_keys_preserved() {
    let out = coerce(
        json!({"limit": {"type": "integer"}}),
        json!({"limit": "3", "extra": "kept"}),
    );
    assert_eq!(out, json!({"limit": 3, "extra": "kept"}));
}

#[test]
fn oracle_typeless_string_without_null_left_alone() {
    let out = coerce(json!({"note": {}}), json!({"note": "true"}));
    assert_eq!(out, json!({"note": "true"}));
}

#[test]
fn oracle_bare_scalar_wrapped_for_array_schema() {
    let out = coerce(
        json!({"tags": {"type": "array", "items": {"type": "string"}}}),
        json!({"tags": "solo"}),
    );
    assert_eq!(out["tags"], json!(["solo"]));
}

#[test]
fn oracle_bare_number_wrapped_for_array_schema() {
    let out = coerce(
        json!({"ids": {"type": "array", "items": {"type": "integer"}}}),
        json!({"ids": 7}),
    );
    assert_eq!(out["ids"], json!([7]));
}

#[test]
fn oracle_json_array_string_parsed_for_array_schema() {
    let out = coerce(
        json!({"ids": {"type": "array", "items": {"type": "integer"}}}),
        json!({"ids": "[1, 2]"}),
    );
    assert_eq!(out["ids"], json!([1, 2]));
}

#[test]
fn oracle_null_preserved_for_array_schema() {
    let out = coerce(
        json!({"ids": {"type": "array", "items": {"type": "integer"}}}),
        json!({"ids": Value::Null}),
    );
    assert!(out["ids"].is_null());
}

#[test]
fn oracle_nullable_null_string_becomes_null_not_list() {
    let out = coerce(
        json!({"ids": {"type": ["array", "null"], "items": {"type": "integer"}}}),
        json!({"ids": "null"}),
    );
    assert!(out["ids"].is_null());
}

#[test]
fn oracle_object_string_parsed() {
    let out = coerce(
        json!({"cfg": {"type": "object"}}),
        json!({"cfg": "{\"a\": 1}"}),
    );
    assert_eq!(out["cfg"], json!({"a": 1}));
}

#[test]
fn oracle_boolean_and_number_strings() {
    let out = coerce(
        json!({"v": {"type": "boolean"}, "n": {"type": "number"}, "i": {"type": "integer"}}}),
        json!({"v": "true", "n": "2.5", "i": "4"}),
    );
    assert_eq!(out, json!({"v": true, "n": 2.5, "i": 4}));
}

// ── schema_accepts_kind ────────────────────────────────────────────────

#[test]
fn oracle_accepts_kind_plain_type() {
    assert!(schema_accepts_kind(&json!({"type": "array"}), "array"));
    assert!(schema_accepts_kind(&json!({"type": "object"}), "object"));
    assert!(!schema_accepts_kind(&json!({"type": "string"}), "array"));
}

#[test]
fn oracle_accepts_kind_type_union_list() {
    assert!(schema_accepts_kind(&json!({"type": ["string", "array"]}), "array"));
    assert!(!schema_accepts_kind(&json!({"type": ["string", "null"]}), "array"));
}

#[test]
fn oracle_accepts_kind_non_dict() {
    assert!(!schema_accepts_kind(&json!(null), "array"));
    assert!(!schema_accepts_kind(&json!("array"), "array"));
}

#[test]
fn oracle_accepts_kind_recursive_union_keeps_alternatives() {
    // A recursive union must not hide its non-cyclic alternatives.
    for union_key in ["anyOf", "oneOf", "allOf"] {
        let node = json!({union_key: [{"$ref": "#/$defs/Node"}, {"type": "object"}]});
        let root = json!({"$defs": {"Node": node}});
        let node = root["$defs"]["Node"].clone();
        assert!(!schema_accepts_kind_with_root(&node, "array", &root));
        assert!(schema_accepts_kind_with_root(&node, "object", &root));
        let schema = json!({"type": "array", "items": {"$ref": "#/$defs/Node"}});
        let out = normalize_json_strings_for_schema(
            &json!("[\"{\\\"street\\\": \\\"Alpha Ave\\\"}\"]"),
            &schema,
            Some(&root),
        );
        assert_eq!(out, json!([{"street": "Alpha Ave"}]));
    }
}

// ── normalize_json_strings_for_schema ──────────────────────────────────

#[test]
fn oracle_normalize_parses_array_string() {
    let schema = json!({"type": "array", "items": {"type": "string"}});
    let out = normalize_json_strings_for_schema(&json!("[\"git status\", \"bun test\"]"), &schema, None);
    assert_eq!(out, json!(["git status", "bun test"]));
}

#[test]
fn oracle_normalize_native_list_preserved() {
    let schema = json!({"type": "array", "items": {"type": "object", "properties": {}}});
    let value = json!([{"id": "1"}]);
    assert_eq!(
        normalize_json_strings_for_schema(&value, &schema, None),
        value
    );
}

#[test]
fn oracle_normalize_non_dict_schema() {
    assert_eq!(
        normalize_json_strings_for_schema(&json!("x"), &json!(null), None),
        json!("x")
    );
}

#[test]
fn oracle_normalize_string_field_with_json_content_preserved() {
    // A string-typed field whose value looks like JSON must NOT be parsed.
    let schema = json!({
        "type": "array",
        "items": {
            "type": "object",
            "properties": {
                "id": {"type": "string"},
                "content": {"type": "string"},
            },
        },
    });
    let value = json!([{"id": "1", "content": "{\"not\": \"parsed\"}"}]);
    let out = normalize_json_strings_for_schema(&value, &schema, None);
    assert_eq!(out[0]["content"], json!("{\"not\": \"parsed\"}"));
}

#[test]
fn oracle_normalize_mismatched_parse_kept() {
    // Parses to an object but the schema expects an array: keep original.
    let schema = json!({"type": "array", "items": {"type": "string"}});
    let out = normalize_json_strings_for_schema(&json!("{\"a\": 1}"), &schema, None);
    assert_eq!(out, json!("{\"a\": 1}"));
}

// ── nested coercion through the registry schema ────────────────────────

fn array_of_objects_schema() -> Value {
    tool_schema(json!({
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
    }))
}

#[test]
fn oracle_array_elements_as_json_strings_parsed() {
    let schema = array_of_objects_schema();
    let out = coerce_tool_args_with_schema(
        "test_tool",
        &schema,
        json!({"items": ["{\"id\": \"1\", \"content\": \"x\"}"]}),
    );
    assert_eq!(out["items"], json!([{"id": "1", "content": "x"}]));
}

#[test]
fn oracle_object_arg_via_defs_ref_parsed() {
    let schema = json!({
        "name": "test_tool",
        "description": "test",
        "parameters": {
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
        },
    });
    let out = coerce_tool_args_with_schema(
        "test_tool",
        &schema,
        json!({"address": "{\"street\": \"Alpha Ave\", \"zip\": \"A-001\"}"}),
    );
    assert_eq!(
        out["address"],
        json!({"street": "Alpha Ave", "zip": "A-001"})
    );
}

#[test]
fn oracle_scalar_args_behind_ref_coerced() {
    let schema = json!({
        "name": "test_tool",
        "description": "test",
        "parameters": {
            "type": "object",
            "$defs": {"Count": {"type": "integer"}, "Flag": {"type": "boolean"}},
            "properties": {
                "count": {"$ref": "#/$defs/Count"},
                "verbose": {"$ref": "#/$defs/Flag", "description": "a keyword beside $ref"},
            },
        },
    });
    let out = coerce_tool_args_with_schema(
        "test_tool",
        &schema,
        json!({"count": "5", "verbose": "true"}),
    );
    assert_eq!(out, json!({"count": 5, "verbose": true}));
}

#[test]
fn oracle_ref_paths_through_arrays_and_percent_escapes() {
    let schema = json!({
        "name": "test_tool",
        "description": "test",
        "parameters": {
            "type": "object",
            "$defs": {"My Type": {"type": "integer"}},
            "properties": {
                "limit": {"anyOf": [{"type": "integer"}, {"type": "null"}]},
                "offset": {"$ref": "#/properties/limit/anyOf/0"},
                "page": {"$ref": "#/$defs/My%20Type"},
            },
        },
    });
    let out = coerce_tool_args_with_schema(
        "test_tool",
        &schema,
        json!({"offset": "7", "page": "3"}),
    );
    assert_eq!(out, json!({"offset": 7, "page": 3}));
}

#[test]
fn oracle_malformed_pointer_escape_left_unresolved() {
    let schema = json!({
        "name": "test_tool",
        "description": "test",
        "parameters": {
            "type": "object",
            "$defs": {"a~2b": {"type": "integer"}},
            "properties": {"count": {"$ref": "#/$defs/a~2b"}},
        },
    });
    let out = coerce_tool_args_with_schema("test_tool", &schema, json!({"count": "5"}));
    assert_eq!(out, json!({"count": "5"}));
}

#[test]
fn oracle_sanitized_keys_behind_ref_map_to_wire_names() {
    let schema = json!({
        "name": "test_tool",
        "description": "test",
        "parameters": {
            "type": "object",
            "$defs": {"Person": {"type": "object", "properties": {"first name": {"type": "string"}}}},
            "properties": {"person": {"$ref": "#/$defs/Person"}},
        },
    });
    let out = coerce_tool_args_with_schema(
        "test_tool",
        &schema,
        json!({"person": {"first_name": "Ada"}}),
    );
    assert_eq!(out, json!({"person": {"first name": "Ada"}}));
}

#[test]
fn oracle_array_item_via_defs_ref_parsed() {
    let schema = json!({
        "name": "test_tool",
        "description": "test",
        "parameters": {
            "type": "object",
            "$defs": {
                "Address": {
                    "type": "object",
                    "properties": {"street": {"type": "string"}},
                },
            },
            "properties": {
                "addresses": {"type": "array", "items": {"$ref": "#/$defs/Address"}},
            },
        },
    });
    let out = coerce_tool_args_with_schema(
        "test_tool",
        &schema,
        json!({"addresses": ["{\"street\": \"Alpha Ave\"}"]}),
    );
    assert_eq!(out["addresses"], json!([{"street": "Alpha Ave"}]));
}

#[test]
fn oracle_external_and_cyclic_refs_preserved() {
    for (path, definitions) in [
        ("https://example.com/address.json", json!({})),
        ("#/$defs/Address", json!({"Address": {"$ref": "#/$defs/Address"}})),
    ] {
        let schema = json!({
            "name": "test_tool",
            "description": "test",
            "parameters": {
                "type": "object",
                "$defs": definitions,
                "properties": {"address": {"$ref": path}},
            },
        });
        let raw = "{\"street\": \"Alpha Ave\"}";
        let out = coerce_tool_args_with_schema("test_tool", &schema, json!({"address": raw}));
        assert_eq!(out["address"], json!(raw));
    }
}

#[test]
fn oracle_todo_style_element_strings_parsed() {
    let schema = tool_schema(json!({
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
    }));
    let element = "{\"id\": \"1\", \"content\": \"x\", \"status\": \"pending\"}";
    let out =
        coerce_tool_args_with_schema("test_tool", &schema, json!({"todos": [element]}));
    assert_eq!(
        out["todos"][0],
        json!({"id": "1", "content": "x", "status": "pending"})
    );
}
