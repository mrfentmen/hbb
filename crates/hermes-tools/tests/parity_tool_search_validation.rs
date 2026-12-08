//! Parity oracles for `tools/tool_search_validation.py` @ `a6d60ed` (behavior in
//! `tools/deferral.py`).
//!
//! Mirrors `tests/tools/test_tool_search.py::TestDeferredCallSchemaProbe` and
//! `tests/tools/test_connector_bridge_wiring.py` normalize cases. The upstream
//! registry, dispatcher, coercion, and catalog are not ported here: schemas and
//! registry answers are passed in directly (see module docs), and coercible
//! inputs (`"42"` for an integer field) are refused rather than repaired.

use hermes_tools::tool_search_validation::{
    format_validation_path, is_bridge_tool, local_batch_error, missing_required_args,
    normalize_tool_call_entries, not_deferrable_error, schema_for_local_validation,
    schema_has_external_ref, session_unavailable_error, unavailable_in_session_reason,
    validate_deferred_call_args, validate_required_args, PathSegment, BRIDGE_TOOL_NAMES,
};
use serde_json::{json, Value};

fn params(props: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": props,
        "required": required,
    })
}

fn doc_params() -> Value {
    params(
        json!({
            "document_id": {"type": "string", "description": "Doc id"},
            "format": {"type": "string"},
        }),
        &["document_id"],
    )
}

// ── Bridge names ────────────────────────────────────────────────────────

#[test]
fn bridge_names_match_upstream() {
    assert_eq!(
        BRIDGE_TOOL_NAMES,
        ["tool_search", "tool_describe", "tool_call"]
    );
    assert!(is_bridge_tool("tool_call"));
    assert!(!is_bridge_tool("read_file"));
}

// ── normalize_tool_call_entries ─────────────────────────────────────────

#[test]
fn normalize_single_legacy_shape() {
    let entries = normalize_tool_call_entries(
        &json!({"name": "session_search", "arguments": {"query": "x"}}),
    )
    .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "session_search");
    assert_eq!(entries[0].arguments, json!({"query": "x"}));
}

#[test]
fn normalize_parses_string_envelope_batch() {
    let calls = json!([{"name": "session_search", "arguments": {"query": "x"}}]);
    let entries =
        normalize_tool_call_entries(&json!({"calls": calls.to_string()})).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "session_search");
}

#[test]
fn normalize_parses_string_envelope_single_dict() {
    let call = json!({"name": "session_search", "arguments": {"query": "x"}});
    let entries =
        normalize_tool_call_entries(&json!({"calls": call.to_string()})).unwrap();
    assert_eq!(entries, vec![hermes_tools::tool_search_validation::ToolCallEntry {
        name: "session_search".to_string(),
        arguments: json!({"query": "x"}),
    }]);
}

#[test]
fn normalize_blank_arguments_become_empty_object() {
    for blank in [json!(null), json!(""), json!("   ")] {
        let entries = normalize_tool_call_entries(
            &json!({"name": "session_search", "arguments": blank}),
        )
        .unwrap();
        assert_eq!(entries[0].arguments, json!({}));
    }
    // Missing arguments key entirely.
    let entries =
        normalize_tool_call_entries(&json!({"name": "session_search"})).unwrap();
    assert_eq!(entries[0].arguments, json!({}));
}

#[test]
fn normalize_rejects_malformed_batches() {
    let bad: Vec<(Value, &str)> = vec![
        (json!({}), "requires 'calls'"),
        (json!({"calls": []}), "non-empty array"),
        (json!({"calls": [{"arguments": {}}]}), "requires a 'name'"),
        (json!({"calls": [{"name": "tool_search"}]}), "itself a bridge tool"),
        (
            json!({"calls": [{"name": "x", "arguments": "not json {"}]}),
            "not valid JSON",
        ),
        (
            json!({"calls": [{"name": "x", "arguments": 42}]}),
            "must be an object",
        ),
        (json!({"calls": "nope"}), "not valid JSON"),
        (json!({"calls": {"query": "x"}}), "requires a 'name'"),
    ];
    for (args, fragment) in bad {
        let err = normalize_tool_call_entries(&args).unwrap_err();
        assert!(
            err.contains(fragment),
            "expected {fragment:?} in {err:?} for {args:?}"
        );
    }
}

// ── local_batch_error ───────────────────────────────────────────────────

#[test]
fn local_batch_error_echoes_first_entry() {
    let entries = normalize_tool_call_entries(
        &json!({"calls": [{"name": "read_file", "arguments": {"path": "a.txt"}},
                          {"name": "read_file", "arguments": {"path": "b.txt"}}]}),
    )
    .unwrap();
    let err = local_batch_error(&entries);
    assert!(err.contains("you sent 2"));
    assert!(err.contains(
        r#"Retry with only: {"calls":[{"name":"read_file","arguments":{"path":"a.txt"}}]}"#
    ));
    assert!(err.contains("remaining 1 call(s)"));
    assert!(err.contains("Only connectors__ names may be batched together."));
}

#[test]
fn local_batch_error_truncates_huge_args() {
    let big = "x".repeat(2000);
    let entries = normalize_tool_call_entries(
        &json!({"calls": [{"name": "read_file", "arguments": {"path": big}},
                          {"name": "read_file", "arguments": {}}}]}),
    )
    .unwrap();
    let err = local_batch_error(&entries);
    assert!(err.contains(r#""arguments":{...}"#));
}

// ── availability errors ─────────────────────────────────────────────────

#[test]
fn unavailable_reason_text_is_verbatim() {
    assert_eq!(
        unavailable_in_session_reason("clarify"),
        "'clarify' is not available in this execution context. \
         Don't retry it — state the assumption and proceed with the work."
    );
}

#[test]
fn session_unavailable_needs_core_registered_and_absent() {
    let session = vec!["read_file".to_string()];
    // Carried tool: None.
    assert_eq!(
        session_unavailable_error("read_file", Some(&session), true, true, None),
        None
    );
    // No session context: None.
    assert_eq!(
        session_unavailable_error("clarify", None, true, true, None),
        None
    );
    // Non-core / unregistered: None (a stale catalog may still refresh).
    assert_eq!(
        session_unavailable_error("mcp__s__t", Some(&session), false, true, None),
        None
    );
    assert_eq!(
        session_unavailable_error("ghost", Some(&session), true, false, None),
        None
    );
    // Core + registered + absent: unavailable.
    let err =
        session_unavailable_error("clarify", Some(&session), true, true, None).unwrap();
    assert!(err.contains("not available in this execution context"));
    // GUI reason preferred when supplied.
    let gui = session_unavailable_error(
        "clarify",
        Some(&session),
        true,
        true,
        Some("needs a desktop-app session"),
    )
    .unwrap();
    assert_eq!(gui, "needs a desktop-app session");
}

#[test]
fn not_deferrable_distinguishes_known_and_unknown() {
    let err = not_deferrable_error("read_file", None, true, &[]);
    assert!(err.contains("directly-listed tool"));
    assert!(err.contains("Call it directly instead of via tool_call."));

    // Known but stripped from this session: unavailability, not "call directly".
    let session = vec!["read_file".to_string()];
    let err = not_deferrable_error("clarify", Some(&session), true, &[]);
    assert!(err.contains("not available in this execution context"));

    // Unknown with a suffix hit: did-you-mean.
    let err = not_deferrable_error(
        "mempalace_search",
        None,
        false,
        &["mcp__mempalace__mempalace_search".to_string()],
    );
    assert!(err.contains("not a known tool name"));
    assert!(err.contains("Did you mean 'mcp__mempalace__mempalace_search'?"));

    // Unknown without hits: search hint.
    let err = not_deferrable_error("nope", None, false, &[]);
    assert!(err.contains("Use tool_search to find the exact name."));
}

// ── schema helpers ──────────────────────────────────────────────────────

#[test]
fn nullable_extends_type_with_null() {
    let schema = json!({"type": "string", "nullable": true});
    assert_eq!(
        schema_for_local_validation(&schema),
        json!({"type": ["string", "null"]})
    );
    // Non-nullable schemas pass through unchanged.
    let plain = json!({"type": "string"});
    assert_eq!(schema_for_local_validation(&plain), plain);
}

#[test]
fn literal_enum_objects_survive_normalization_verbatim() {
    let literal = json!({"nullable": true, "$ref": "literal-not-a-schema"});
    let schema = json!({"type": "object",
        "properties": {"value": {"enum": [literal.clone()]}}});
    let normalized = schema_for_local_validation(&schema);
    assert_eq!(
        normalized["properties"]["value"]["enum"],
        json!([literal])
    );
    // …and the literal's keys never count as refs.
    assert!(!schema_has_external_ref(&schema));
    assert!(schema_has_external_ref(
        &json!({"properties": {"p": {"$ref": "https://example.invalid/s.json"}}})
    ));
}

#[test]
fn validation_path_formats_segments() {
    assert_eq!(format_validation_path(&[]), "arguments");
    assert_eq!(
        format_validation_path(&[
            PathSegment::Field("options".to_string()),
            PathSegment::Field("count".to_string()),
        ]),
        "arguments.options.count"
    );
    assert_eq!(
        format_validation_path(&[
            PathSegment::Field("region".to_string()),
            PathSegment::Index(4),
        ]),
        "arguments.region[4]"
    );
    assert_eq!(
        format_validation_path(&[PathSegment::Field("weird key".to_string())]),
        r#"arguments["weird key"]"#
    );
}

// ── validate_required_args / validate_deferred_call_args ────────────────

#[test]
fn missing_required_reports_schema() {
    let p = doc_params();
    let err = validate_required_args("mcp_probe_docs_get", &p, &json!({})).unwrap();
    let parsed: Value = serde_json::from_str(&err).unwrap();
    assert!(parsed["error"].as_str().unwrap().contains("document_id"));
    assert!(parsed["parameters"]["required"] == json!(["document_id"]));
    assert_eq!(parsed["path"], json!("arguments"));
    assert_eq!(parsed["constraint"], json!("required"));
}

#[test]
fn missing_required_args_is_presence_check() {
    let p = doc_params();
    assert!(missing_required_args(&p, &json!({"document_id": null})).is_empty());
    assert_eq!(
        missing_required_args(&p, &json!({})),
        vec!["document_id".to_string()]
    );
}

#[test]
fn unvalidatable_tools_dispatch() {
    // Unknown tool (no schema).
    assert_eq!(
        validate_deferred_call_args("mcp_no_such_tool_xyz", &json!({}), None, false, None),
        None
    );
    // Non-object schema.
    assert_eq!(
        validate_deferred_call_args("t", &json!({}), Some(&json!("nope")), false, None),
        None
    );
    // External ref fails open without resolution.
    let p = params(
        json!({"payload": {"$ref": "https://example.invalid/schema.json"}}),
        &[],
    );
    assert_eq!(
        validate_deferred_call_args(
            "t",
            &json!({"payload": {"anything": true}}),
            Some(&p),
            false,
            None
        ),
        None
    );
    // Unknown type name fails open (upstream: malformed schema dispatches).
    let p = params(json!({"value": {"type": "not-a-json-schema-type"}}), &[]);
    assert_eq!(
        validate_deferred_call_args("t", &json!({"value": "kept"}), Some(&p), false, None),
        None
    );
}

#[test]
fn valid_call_dispatches() {
    let p = doc_params();
    assert_eq!(
        validate_deferred_call_args(
            "mcp_probe_valid_op",
            &json!({"document_id": "abc"}),
            Some(&p),
            false,
            None
        ),
        None
    );
}

#[test]
fn invalid_enum_is_blocked_before_dispatch() {
    let p = params(json!({"priority": {"enum": ["low", "high"]}}), &[]);
    let err = validate_deferred_call_args(
        "t",
        &json!({"priority": "urgent"}),
        Some(&p),
        false,
        None,
    )
    .unwrap();
    let parsed: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(parsed["path"], json!("arguments.priority"));
    assert_eq!(parsed["constraint"], json!("enum"));
}

#[test]
fn nested_constraint_paths() {
    let p = params(
        json!({"options": {
            "type": "object",
            "properties": {"count": {"type": "integer"}},
            "required": ["count"],
            "additionalProperties": false,
        }}),
        &["options"],
    );
    let cases = vec![
        (
            json!({"options": {"count": "not-an-integer"}}),
            "arguments.options.count",
            "type",
        ),
        (json!({"options": {}}), "arguments.options", "required"),
        (
            json!({"options": {"count": 1, "extra": true}}),
            "arguments.options",
            "additionalProperties",
        ),
    ];
    for (args, path, constraint) in cases {
        let err =
            validate_deferred_call_args("t", &args, Some(&p), false, None).unwrap();
        let parsed: Value = serde_json::from_str(&err).unwrap();
        assert_eq!(parsed["path"], json!(path), "args={args}");
        assert_eq!(parsed["constraint"], json!(constraint), "args={args}");
    }
}

#[test]
fn builtin_maximum_stays_with_handler_but_minimum_refused() {
    // Non-builtin maximum: refused.
    let p = params(json!({"count": {"type": "integer", "maximum": 5}}), &[]);
    let err =
        validate_deferred_call_args("mcp_probe_bound", &json!({"count": 9}), Some(&p), false, None)
            .unwrap();
    let parsed: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(parsed["constraint"], json!("maximum"));

    // Built-in tool whose own schema states the same maximum: dispatch.
    let own = p.clone();
    assert_eq!(
        validate_deferred_call_args("read_file", &json!({"count": 9}), Some(&p), true, Some(&own)),
        None
    );

    // Minimum is never exempt (0/-1 often means "all" to a model).
    let p = params(json!({"limit": {"type": "integer", "minimum": 1}}), &[]);
    let err = validate_deferred_call_args(
        "process_manage",
        &json!({"limit": -1}),
        Some(&p),
        true,
        Some(&p),
    )
    .unwrap();
    let parsed: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(parsed["constraint"], json!("minimum"));

    // A limit only the served schema has (backend range) is still refused.
    let served = params(
        json!({"duration": {"type": "integer", "minimum": 1, "maximum": 10}}),
        &[],
    );
    let own = params(
        json!({"duration": {"type": "integer", "minimum": 1, "maximum": 60}}),
        &[],
    );
    let err = validate_deferred_call_args(
        "video_generate",
        &json!({"duration": 30}),
        Some(&served),
        true,
        Some(&own),
    )
    .unwrap();
    let parsed: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(parsed["constraint"], json!("maximum"));
}

#[test]
fn fixed_shape_lists_refused_but_builtin_limits_dispatch() {
    // Fixed-length list is a shape: refused even for built-ins.
    let p = params(
        json!({"region": {"type": "array", "minItems": 5, "maxItems": 5}}),
        &[],
    );
    let err = validate_deferred_call_args(
        "vision_analyze",
        &json!({"region": [0, 0, 10, 10, 10, 10]}),
        Some(&p),
        true,
        Some(&p),
    )
    .unwrap();
    let parsed: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(parsed["constraint"], json!("maxItems"));

    // Empty list under minItems: refused.
    let p = params(json!({"questions": {"type": "array", "minItems": 1}}), &[]);
    let err = validate_deferred_call_args(
        "clarify",
        &json!({"questions": []}),
        Some(&p),
        true,
        Some(&p),
    )
    .unwrap();
    let parsed: Value = serde_json::from_str(&err).unwrap();
    assert_eq!(parsed["constraint"], json!("minItems"));

    // Non-fixed maxItems stated by the tool's own schema: dispatch.
    let p = params(
        json!({"questions": {"type": "array", "maxItems": 5}}),
        &[],
    );
    let big: Vec<Value> = (0..6).map(Value::from).collect();
    assert_eq!(
        validate_deferred_call_args(
            "clarify",
            &json!({"questions": big}),
            Some(&p),
            true,
            Some(&p)
        ),
        None
    );
}

#[test]
fn nullable_value_accepted() {
    let raw = json!({"type": "object",
        "properties": {"value": {"type": "string", "nullable": true}},
        "required": ["value"]});
    assert_eq!(
        validate_deferred_call_args("t", &json!({"value": null}), Some(&raw), false, None),
        None
    );
}
