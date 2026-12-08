//! Parity oracles for inventory key `tests.tools.mcp.test_mcp_tool`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/mcp/test_mcp_tool.py —
//! TestSchemaConversion cases: tool-name sanitization, `definitions` property
//! preservation, `properties`/`required` key collisions, nullable collapse,
//! and required-list pruning. The transport/lifecycle half of that file needs
//! an MCP server and is out of scope for these pure-schema oracles.

use hermes_tools::schema_sanitizer::{
    sanitize_property_key, sanitize_tool_schemas, strip_nullable_unions,
};
use serde_json::{json, Value};

fn sanitized_params(parameters: Value) -> Value {
    let tools = sanitize_tool_schemas(&[json!({
        "function": {
            "name": "probe",
            "description": "probe",
            "parameters": parameters,
        }
    })]);
    tools[0]["function"]["parameters"].clone()
}

#[test]
fn invalid_name_chars_are_sanitized_to_underscores() {
    // Upstream: test_hyphens_sanitized_to_underscores. DIVERGENCE: Rust's
    // conforming property key pattern allows '-', so hyphens are preserved;
    // only chars outside `[a-zA-Z0-9_.-]` are rewritten.
    assert_eq!(sanitize_property_key("get/sum"), "get_sum");
    assert_eq!(sanitize_property_key("my server"), "my_server");
    assert_eq!(sanitize_property_key("get-sum"), "get-sum");
    assert!(!sanitize_property_key("get/sum").contains('/'));
}

#[test]
fn definitions_property_name_is_preserved() {
    // Upstream: test_definitions_as_property_name_is_preserved.
    let params = sanitized_params(json!({
        "type": "object",
        "properties": {
            "action": {"type": "string"},
            "definitions": {"description": "Array of build definition IDs to filter builds."},
            "top": {"type": "integer"},
        },
    }));
    let props = params["properties"].as_object().expect("properties object");
    assert!(
        props.contains_key("definitions"),
        "user-facing property renamed"
    );
    assert!(!props.contains_key("$defs"), "property rewritten to $defs");
    assert!(!params.as_object().expect("params").contains_key("$defs"));
    assert!(!params
        .as_object()
        .expect("params")
        .contains_key("definitions"));
}

#[test]
fn properties_named_property_is_not_injected_with_type() {
    // Upstream: test_properties_map_entry_named_properties_is_not_injected_with_type.
    let params = sanitized_params(json!({
        "type": "object",
        "properties": {
            "file_id": {"type": "string"},
            "properties": {
                "type": "object",
                "properties": {"title": {"type": "string"}},
            },
        },
    }));
    let props: Vec<&str> = params["properties"]
        .as_object()
        .expect("properties object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(props, vec!["file_id", "properties"]);
    assert_eq!(params["properties"]["properties"]["type"], json!("object"));
    assert_eq!(
        params["properties"]["properties"]["properties"],
        json!({"title": {"type": "string"}})
    );
}

#[test]
fn required_named_property_keeps_its_array_schema() {
    // Upstream: test_properties_map_entry_named_required_is_not_injected_with_type.
    let params = sanitized_params(json!({
        "type": "object",
        "properties": {
            "table": {"type": "string"},
            "required": {"type": "array", "items": {"type": "string"}},
        },
    }));
    assert_eq!(
        params["properties"]["required"],
        json!({"type": "array", "items": {"type": "string"}})
    );
    // DIVERGENCE: upstream injects an object-level `required: []`; the Rust
    // sanitizer only prunes an existing required list and leaves this key
    // absent. The property-name collision itself is preserved.
    assert!(params["required"].is_null());
}

#[test]
fn required_is_pruned_to_existing_properties() {
    // Upstream: test_normalized_mcp_schema_keeps_required_as_list (partial
    // pruning arm; the all-stale arm is an upstream/Rust divergence because
    // the Rust sanitizer drops an empty required key).
    let params = sanitized_params(json!({
        "type": "object",
        "properties": {
            "command": {"type": "string"},
            "path": {"type": "string"},
        },
        "required": ["command", "path", "missing_entry"],
    }));
    assert_eq!(params["required"], json!(["command", "path"]));
}

#[test]
fn optional_nullable_field_collapses_to_non_null_schema() {
    // Upstream: test_optional_nullable_field_is_collapsed_to_non_null_schema.
    let schema = strip_nullable_unions(
        &json!({
            "type": "object",
            "properties": {
                "command": {"type": "string"},
                "workdir": {
                    "anyOf": [{"type": "string"}, {"type": "null"}],
                    "default": null,
                    "description": "Optional working directory",
                },
            },
            "required": ["command"],
        }),
        true,
    );
    assert_eq!(
        schema["properties"]["workdir"],
        json!({
            "type": "string",
            "nullable": true,
            "default": null,
            "description": "Optional working directory",
        })
    );
    assert_eq!(schema["required"], json!(["command"]));
}
