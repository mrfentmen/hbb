//! Parity oracles for `tools/deferral.py` @ a6d60ed, reached via the
//! `tools/tool_search.py` shim (34 LOC, forwards to `tools.deferral`).
//! Upstream oracles: `tests/tools/test_tool_search.py`
//! (`TestClassification::test_bridge_tools_never_defer`), the
//! `normalize_tool_call_entries` contract (`deferral.py:209-260`), and the
//! `local_batch_error` / `_clip_description` / `estimate_tokens_from_schemas`
//! shapes. Registry-backed paths (`resolve_underlying_call`,
//! `dispatch_tool_search`, BM25) need the registry/config seams and stay a
//! future `deferral` port; they are not asserted here.

use hermes_tools::tool_search::{
    clip_description, estimate_tokens_from_schemas, is_bridge_tool, local_batch_error,
    normalize_tool_call_entries, BRIDGE_TOOL_NAMES, CHARS_PER_TOKEN, DESCRIPTION_CLIP_CAP,
    ECHO_ARGS_MAX_CHARS, MAX_DESCRIBE_NAMES_PER_CALL, MAX_QUERIES_PER_CALL, TOOL_CALL_NAME,
    TOOL_DESCRIBE_NAME, TOOL_SEARCH_NAME, ToolCallEntry,
};
use serde_json::{json, Value};

fn entry(name: &str, arguments: Value) -> ToolCallEntry {
    ToolCallEntry {
        name: name.to_string(),
        arguments,
    }
}

// ── Bridge names ──────────────────────────────────────────────────────────

#[test]
fn bridge_names_match_upstream_catalog() {
    assert_eq!(TOOL_SEARCH_NAME, "tool_search");
    assert_eq!(TOOL_DESCRIBE_NAME, "tool_describe");
    assert_eq!(TOOL_CALL_NAME, "tool_call");
    assert_eq!(
        BRIDGE_TOOL_NAMES,
        ["tool_search", "tool_describe", "tool_call"]
    );
}

#[test]
fn bridge_tools_are_bridge_and_nothing_else_is() {
    // test_bridge_tools_never_defer: no bridge name ever defers, so the
    // predicate must accept exactly the three.
    for name in BRIDGE_TOOL_NAMES {
        assert!(is_bridge_tool(name));
    }
    for name in ["terminal", "todo_list", "", "tool_searchx", "mcp__gh__get_issue"] {
        assert!(!is_bridge_tool(name));
    }
}

#[test]
fn bridge_caps_match_upstream() {
    assert_eq!(CHARS_PER_TOKEN, 4.0);
    assert_eq!(DESCRIPTION_CLIP_CAP, 500);
    assert_eq!(ECHO_ARGS_MAX_CHARS, 1500);
    assert_eq!(MAX_QUERIES_PER_CALL, 7);
    assert_eq!(MAX_DESCRIBE_NAMES_PER_CALL, 10);
}

// ── clip_description ──────────────────────────────────────────────────────

#[test]
fn short_description_passes_through() {
    assert_eq!(clip_description("do things"), "do things");
    assert_eq!(clip_description(""), "");
}

#[test]
fn long_description_clips_with_ellipsis_marker() {
    let text = "x".repeat(DESCRIPTION_CLIP_CAP + 50);
    let clipped = clip_description(&text);
    assert_eq!(clipped.chars().count(), DESCRIPTION_CLIP_CAP + 1);
    assert!(clipped.ends_with('…'));
    assert_eq!(&clipped[..DESCRIPTION_CLIP_CAP], &text[..DESCRIPTION_CLIP_CAP]);
}

#[test]
fn description_at_cap_is_untouched() {
    let text = "y".repeat(DESCRIPTION_CLIP_CAP);
    assert_eq!(clip_description(&text), text);
}

// ── estimate_tokens_from_schemas ──────────────────────────────────────────

#[test]
fn token_estimate_grows_with_schema_size() {
    // test_token_estimate_proportional_to_schema_size analog on pure values.
    let small = vec![json!({"type": "function"})];
    let big = vec![json!({"type": "function", "function": {"name": "x", "pad": "z".repeat(400)}})];
    assert_eq!(estimate_tokens_from_schemas(&[]), 0);
    let small_tokens = estimate_tokens_from_schemas(&small);
    let big_tokens = estimate_tokens_from_schemas(&big);
    assert!(small_tokens > 0);
    assert!(big_tokens > small_tokens);
}

// ── normalize_tool_call_entries ───────────────────────────────────────────

#[test]
fn legacy_single_shape_is_one_call() {
    let args = json!({"name": "todo_list", "arguments": {"limit": 5}});
    let entries = normalize_tool_call_entries(&args).expect("single shape");
    assert_eq!(
        entries,
        vec![entry("todo_list", json!({"limit": 5}))]
    );
}

#[test]
fn missing_calls_and_name_is_rejected() {
    let err = normalize_tool_call_entries(&json!({})).expect_err("must reject");
    assert_eq!(
        err,
        "tool_call requires 'calls' (an array of {name, arguments})"
    );
}

#[test]
fn empty_calls_array_is_rejected() {
    let err = normalize_tool_call_entries(&json!({"calls": []})).expect_err("must reject");
    assert_eq!(
        err,
        "tool_call 'calls' must be a non-empty array of {name, arguments}"
    );
}

#[test]
fn non_array_calls_is_rejected() {
    let err = normalize_tool_call_entries(&json!({"calls": 5})).expect_err("must reject");
    assert_eq!(
        err,
        "tool_call 'calls' must be a non-empty array of {name, arguments}"
    );
}

#[test]
fn bare_object_calls_is_one_call() {
    let args = json!({"calls": {"name": "todo_list", "arguments": {}}});
    let entries = normalize_tool_call_entries(&args).expect("bare object wraps");
    assert_eq!(entries, vec![entry("todo_list", json!({}))]);
}

#[test]
fn calls_as_json_string_is_parsed() {
    let inner = serde_json::to_string(&json!([{"name": "todo_list", "arguments": {}}])).unwrap();
    let entries = normalize_tool_call_entries(&json!({"calls": inner})).expect("string envelope");
    assert_eq!(entries, vec![entry("todo_list", json!({}))]);
}

#[test]
fn calls_as_invalid_json_string_is_rejected() {
    let err = normalize_tool_call_entries(&json!({"calls": "{bad"}))
        .expect_err("must reject");
    assert!(err.starts_with("tool_call 'calls' is not valid JSON: "));
}

#[test]
fn non_object_entry_names_its_index() {
    let err = normalize_tool_call_entries(&json!({"calls": ["nope"]})).expect_err("must reject");
    assert_eq!(
        err,
        "tool_call calls[0] must be an object with 'name' and 'arguments'"
    );
}

#[test]
fn blank_name_names_its_index() {
    let err = normalize_tool_call_entries(&json!({"calls": [{"name": "  ", "arguments": {}}]}))
        .expect_err("must reject");
    assert_eq!(err, "tool_call calls[0] requires a 'name'");
}

#[test]
fn bridge_name_is_rejected_as_recursion() {
    // test_resolve_underlying_call_rejects_recursion analog at the envelope layer.
    for bridge in BRIDGE_TOOL_NAMES {
        let err = normalize_tool_call_entries(&json!({"name": bridge, "arguments": {}}))
            .expect_err("bridge must be rejected");
        assert_eq!(
            err,
            format!("tool_call cannot invoke '{bridge}' (it is itself a bridge tool)")
        );
    }
}

#[test]
fn blank_string_arguments_become_empty_object() {
    // #83937: gateways spell "no arguments" as "".
    for raw in [json!(""), json!("  \n"), json!(null)] {
        let entries =
            normalize_tool_call_entries(&json!({"calls": [{"name": "todo_list", "arguments": raw}]}))
                .expect("blank args");
        assert_eq!(entries, vec![entry("todo_list", json!({}))]);
    }
    let missing =
        normalize_tool_call_entries(&json!({"calls": [{"name": "todo_list"}]})).expect("missing");
    assert_eq!(missing, vec![entry("todo_list", json!({}))]);
}

#[test]
fn json_string_arguments_are_parsed() {
    let args = json!({"calls": [{"name": "todo_list", "arguments": "{\"limit\": 5}"}]});
    let entries = normalize_tool_call_entries(&args).expect("json args");
    assert_eq!(entries, vec![entry("todo_list", json!({"limit": 5}))]);
}

#[test]
fn malformed_json_arguments_fail_closed() {
    let err = normalize_tool_call_entries(
        &json!({"calls": [{"name": "todo_list", "arguments": "{\"todos\": ["}]}),
    )
    .expect_err("must reject");
    assert!(err.starts_with("tool_call calls[0].arguments is not valid JSON: "));
}

#[test]
fn non_object_arguments_are_rejected() {
    let err = normalize_tool_call_entries(&json!({"calls": [{"name": "todo_list", "arguments": [1]}]}))
        .expect_err("must reject");
    assert_eq!(err, "tool_call calls[0].arguments must be an object");
}

// ── local_batch_error ─────────────────────────────────────────────────────

#[test]
fn single_entry_error_restates_the_shape() {
    let err = local_batch_error(&[entry("todo_list", json!({"limit": 5}))]);
    assert_eq!(
        err,
        "tool_call takes exactly one entry for local tools; you sent 1. \
         Retry with only: {\"calls\":[{\"name\":\"todo_list\",\"arguments\":{\"limit\":5}}]}. \
         Only connectors__ names may be batched together."
    );
}

#[test]
fn multi_entry_error_counts_the_remainder() {
    let err = local_batch_error(&[
        entry("todo_list", json!({})),
        entry("terminal", json!({})),
        entry("read", json!({})),
    ]);
    assert!(err.contains("you sent 3."));
    assert!(err.contains("then issue the remaining 2 call(s) as separate tool_call invocations."));
}

#[test]
fn oversized_echo_collapses() {
    let big = json!({"blob": "z".repeat(ECHO_ARGS_MAX_CHARS + 1)});
    let err = local_batch_error(&[entry("todo_list", big)]);
    assert!(err.contains("\"arguments\":{...}"));
}
