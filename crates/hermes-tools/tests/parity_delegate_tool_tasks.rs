//! Parity oracles for tools/delegate_tool_tasks.py @ a6d60ed (162 LOC).
//!
//! Upstream oracles (the module has no dedicated test file; behavior is pinned
//! by these callers plus the module docstrings):
//! - tests/agent/subagents/test_delegate_batch_validation.py (batch gate via
//!   `delegate_task`: duplicates allowed, placeholders, template markers,
//!   code-shaped brackets, too-short, one-task shape, single-goal exempt)
//! - tests/tools/test_delegate_group_schema.py (direct `_normalize_task_list`:
//!   max-items limit, legacy group replay)
//! - tests/tools/test_delegate_output_schema.py::TestDelegateTaskDispatch
//!   (dispatch-time `output_schema` rejection; needs the full `delegate_task`
//!   spawn path, so it lands with the delegate_tool port — the helper-level
//!   coercion is pinned here instead)
//!
//! Evidence tier: unit. Deferred to CI: `cargo test -p hermes-tools --test parity_delegate_tool_tasks`
//! (agent execution forbidden by RULES §0.1).
//!
//! JSON-SCHEMA SEAM: `coerce_task_schemas` inherits the
//! `delegation_output_schema` degradation (no `jsonschema` crate): a schema
//! that is a dict but semantically invalid (e.g. `{"type": 42}`) is accepted
//! until the seam is wired. The rejection is pinned as an `#[ignore]`d test.

use hermes_tools::delegate_tool_tasks::{
    coerce_task_images, coerce_task_schemas, normalize_task_images, normalize_task_list,
    recover_tasks_from_json_string, validate_batch_tasks, MAX_TASK_IMAGES, MIN_BATCH_GOAL_LEN,
};
use serde_json::{json, Value};

const GOOD_A: &str = "Refactor the login handler to use the new session helper";
const GOOD_B: &str = "Write regression tests for the session expiry watcher";

fn tasks(v: Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

// ── constants ─────────────────────────────────────────────────────────────

#[test]
fn image_ceiling_and_goal_floor_match_upstream() {
    assert_eq!(MAX_TASK_IMAGES, 8);
    assert_eq!(MIN_BATCH_GOAL_LEN, 10);
}

// ── recover_tasks_from_json_string ─────────────────────────────────────────

#[test]
fn non_string_tasks_pass_through_as_no_recovery() {
    for v in [json!(null), json!([{"goal": GOOD_A}]), json!({"goal": GOOD_A}), json!(42)] {
        let (recovered, err) = recover_tasks_from_json_string(&v);
        assert!(recovered.is_none(), "v: {v}");
        assert!(err.is_none(), "v: {v}");
    }
}

#[test]
fn blank_string_tasks_teach_single_vs_batch() {
    for s in ["", "   ", "\n\t "] {
        let (recovered, err) = recover_tasks_from_json_string(&json!(s));
        assert!(recovered.is_none());
        assert_eq!(
            err.as_deref(),
            Some("Provide either 'goal' (single task) or 'tasks' (batch).")
        );
    }
}

#[test]
fn unparseable_string_tasks_report_json_failure() {
    let (recovered, err) = recover_tasks_from_json_string(&json!("not json at all"));
    assert!(recovered.is_none());
    let err = err.expect("error");
    assert!(
        err.contains("could not be parsed as JSON"),
        "err: {err}"
    );
}

#[test]
fn non_list_json_reports_python_type_name() {
    let (recovered, err) = recover_tasks_from_json_string(&json!("{\"goal\": 1}"));
    assert!(recovered.is_none());
    assert!(
        err.unwrap().contains("parsed dict instead"),
        "dict expected"
    );
    let (_, err) = recover_tasks_from_json_string(&json!("\"hi\""));
    assert!(err.unwrap().contains("parsed str instead"));
    let (_, err) = recover_tasks_from_json_string(&json!("123"));
    assert!(err.unwrap().contains("parsed int instead"));
    let (_, err) = recover_tasks_from_json_string(&json!("null"));
    assert!(err.unwrap().contains("parsed NoneType instead"));
}

#[test]
fn json_array_string_recovers() {
    let raw = serde_json::to_string(&json!([{"goal": GOOD_A}])).unwrap();
    let (recovered, err) = recover_tasks_from_json_string(&json!(raw));
    assert!(err.is_none());
    assert_eq!(recovered.unwrap(), vec![json!({"goal": GOOD_A})]);
}

// ── validate_batch_tasks (upstream TestBatchPlaceholderGoals) ───────────────

#[test]
fn bare_todo_rejected_case_insensitive() {
    for todo in ["TODO", "todo", "ToDo", "  todo  "] {
        let err = validate_batch_tasks(&[json!({"goal": GOOD_A}), json!({"goal": todo})]);
        let err = err.expect("placeholder must fail");
        assert!(err.to_lowercase().contains("placeholder"), "err: {err}");
    }
}

#[test]
fn task_n_placeholder_rejected() {
    // 'Task 123456789' is >10 chars, so only the bare-'task N' shape check can reject it.
    let err = validate_batch_tasks(&[json!({"goal": GOOD_A}), json!({"goal": "Task 123456789"})]);
    let err = err.expect("error");
    assert!(err.to_lowercase().contains("placeholder"), "err: {err}");
}

#[test]
fn task_variants_rejected() {
    for g in ["task1", "task 2", "TASK 007", "  Task   42  "] {
        assert!(
            validate_batch_tasks(&[json!({"goal": GOOD_A}), json!({"goal": g})])
                .unwrap_or_default()
                .to_lowercase()
                .contains("placeholder"),
            "goal: {g}"
        );
    }
}

#[test]
fn unexpanded_markers_rejected() {
    for g in [
        "Implement <feature_name> end to end",
        "Summarize {file_path} for the report",
        "Deploy the service to <target environment> when ready",
        "Backfill rows for {customer id} in the billing table",
        "Ship <FEATURE-NAME> behind the beta flag",
    ] {
        let err = validate_batch_tasks(&[json!({"goal": GOOD_A}), json!({"goal": g})]);
        let err = err.expect("marker must fail");
        assert!(err.to_lowercase().contains("template"), "goal: {g} err: {err}");
    }
}

#[test]
fn code_shaped_brackets_not_rejected() {
    // Generics, HTML tags, JSON snippets, glob braces, f-string `{i}` are legitimate goals.
    for g in [
        "Refactor the parser to return Vec<T> instead of raw pointers",
        "Fix the Result<String> error propagation in the config loader",
        "Render the sidebar inside a <div> wrapper with flex layout",
        "Update the fixture to emit {\"key\": 1} for the happy path",
        "Add a glob rule matching src/{a,b}/*.py to the lint config",
        "Rewrite the loop so {i} interpolates via f-strings correctly",
    ] {
        assert!(
            validate_batch_tasks(&[json!({"goal": GOOD_A}), json!({"goal": g})]).is_none(),
            "goal must pass: {g}"
        );
    }
}

#[test]
fn too_short_goal_rejected_in_fanout_only() {
    let err = validate_batch_tasks(&[json!({"goal": GOOD_A}), json!({"goal": "fix bug"})]);
    let err = err.expect("short goal must fail");
    assert!(err.contains("too short"), "err: {err}");
    assert!(err.contains("at least 10 characters"), "err: {err}");
}

#[test]
fn single_short_goal_passes_batch_gate_directly() {
    // One-entry lists are the canonical single-task shape; short is legitimate there.
    assert!(validate_batch_tasks(&[json!({"goal": "fix bug"})]).is_none());
    assert!(validate_batch_tasks(&[json!({"goal": GOOD_A})]).is_none());
}

#[test]
fn exact_duplicate_goals_accepted() {
    // Post-#81141 audit: identical-goal fan-outs (best-of-N) must pass.
    assert!(validate_batch_tasks(&[json!({"goal": GOOD_A}), json!({"goal": GOOD_A})]).is_none());
    assert!(
        validate_batch_tasks(&[json!({"goal": GOOD_A}), json!({"goal": GOOD_A.to_uppercase()})])
            .is_none()
    );
}

// ── normalize_task_list ────────────────────────────────────────────────────

#[test]
fn five_tasks_hit_max_four_like_group_schema_test() {
    let five: Vec<Value> = (0..5).map(|n| json!({"goal": format!("Review module {n}")})).collect();
    let (normalized, error) = normalize_task_list(
        &Value::Null,
        &Value::Null,
        &json!(five),
        &Value::Null,
        "leaf",
        4,
    );
    assert!(normalized.is_none());
    assert!(
        error.unwrap().contains("max_concurrent_children is 4"),
        "limit must name the configured cap"
    );
}

#[test]
fn legacy_group_replay_passes_through_untouched() {
    let input = json!([
        {"goal": "Review first module", "group": "join"},
        {"goal": "Review second module", "group": "join"},
        {"goal": "Review third module"},
    ]);
    let (normalized, error) = normalize_task_list(
        &Value::Null,
        &Value::Null,
        &input,
        &Value::Null,
        "leaf",
        3,
    );
    assert!(error.is_none());
    assert_eq!(normalized.unwrap(), tasks(input));
}

#[test]
fn no_tasks_without_goal_teaches_batch_shape() {
    let (normalized, error) = normalize_task_list(
        &Value::Null,
        &Value::Null,
        &Value::Null,
        &Value::Null,
        "leaf",
        10,
    );
    assert!(normalized.is_none());
    assert!(error.unwrap().contains("No tasks provided"));
}

#[test]
fn empty_tasks_array_with_blank_goal_is_no_tasks_not_batch_error() {
    // Small models emit tasks=[] alongside a goal; must not trip a count gate.
    let (normalized, error) = normalize_task_list(
        &json!(""),
        &Value::Null,
        &json!([]),
        &Value::Null,
        "leaf",
        10,
    );
    assert!(normalized.is_none());
    let err = error.unwrap();
    assert!(err.contains("No tasks provided"), "err: {err}");
    assert!(!err.contains("at least 2 tasks"), "err: {err}");
}

#[test]
fn empty_tasks_array_falls_through_to_single_goal() {
    let (normalized, error) = normalize_task_list(
        &json!("do the thing inline"),
        &json!("ctx"),
        &json!([]),
        &Value::Null,
        "leaf",
        10,
    );
    assert!(error.is_none());
    let list = normalized.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["goal"], json!("do the thing inline"));
    assert_eq!(list[0]["role"], json!("leaf"));
}

#[test]
fn non_object_task_rejected_with_python_type() {
    let (normalized, error) = normalize_task_list(
        &Value::Null,
        &Value::Null,
        &json!([{"goal": GOOD_A}, "nope"]),
        &Value::Null,
        "leaf",
        10,
    );
    assert!(normalized.is_none());
    let err = error.unwrap();
    assert!(err.contains("Task 1 must be an object, got str."), "err: {err}");
}

#[test]
fn missing_goal_rejected() {
    let (normalized, error) = normalize_task_list(
        &Value::Null,
        &Value::Null,
        &json!([{"goal": GOOD_A}, {"context": "x"}]),
        &Value::Null,
        "leaf",
        10,
    );
    assert!(normalized.is_none());
    assert!(error.unwrap().contains("Task 1 is missing a 'goal'."));
    let (normalized, error) = normalize_task_list(
        &Value::Null,
        &Value::Null,
        &json!([{"goal": "   "}]),
        &Value::Null,
        "leaf",
        10,
    );
    assert!(normalized.is_none());
    assert!(error.unwrap().contains("Task 0 is missing a 'goal'."));
}

#[test]
fn json_string_tasks_recovered_then_validated() {
    let raw = serde_json::to_string(&json!([{"goal": GOOD_A}, {"goal": "x"}])).unwrap();
    let (normalized, error) = normalize_task_list(
        &Value::Null,
        &Value::Null,
        &json!(raw),
        &Value::Null,
        "leaf",
        10,
    );
    assert!(normalized.is_none());
    assert!(error.unwrap().contains("too short"));
    let bad = json!("{not json");
    let (normalized, error) = normalize_task_list(
        &Value::Null,
        &Value::Null,
        &bad,
        &Value::Null,
        "leaf",
        10,
    );
    assert!(normalized.is_none());
    assert!(error.unwrap().contains("could not be parsed as JSON"));
}

#[test]
fn single_goal_form_wraps_with_role_context_schema_and_is_exempt() {
    // goal="test" is short — must NOT trip the batch-only length check.
    let schema = json!({"type": "object"});
    let (normalized, error) = normalize_task_list(
        &json!("test"),
        &json!("base context"),
        &Value::Null,
        &schema,
        "leaf",
        10,
    );
    assert!(error.is_none());
    let list = normalized.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["goal"], json!("test"));
    assert_eq!(list[0]["context"], json!("base context"));
    assert_eq!(list[0]["role"], json!("leaf"));
    assert_eq!(list[0]["output_schema"], schema);
}

#[test]
fn two_distinct_goals_pass_validation() {
    let (normalized, error) = normalize_task_list(
        &Value::Null,
        &Value::Null,
        &json!([{"goal": GOOD_A}, {"goal": GOOD_B}]),
        &Value::Null,
        "leaf",
        10,
    );
    assert!(error.is_none());
    assert_eq!(normalized.unwrap().len(), 2);
}

// ── coerce_task_schemas ────────────────────────────────────────────────────

#[test]
fn schemas_pass_through_and_top_level_applies_to_single_only() {
    let schema = json!({"type": "object"});
    let (out, err) = coerce_task_schemas(&[json!({"goal": GOOD_A})], &schema);
    assert!(err.is_none());
    assert_eq!(out, vec![Some(schema.clone())]);
    // Batch: top-level schema must NOT leak into tasks.
    let (out, err) = coerce_task_schemas(
        &[json!({"goal": GOOD_A}), json!({"goal": GOOD_B})],
        &schema,
    );
    assert!(err.is_none());
    assert_eq!(out, vec![None, None]);
}

#[test]
fn non_dict_output_schema_rejected_at_dispatch() {
    let (out, err) = coerce_task_schemas(
        &[
            json!({"goal": GOOD_A, "output_schema": "not-a-dict"}),
            json!({"goal": GOOD_B}),
        ],
        &Value::Null,
    );
    assert!(out.is_empty());
    let err = err.expect("error");
    assert!(err.contains("Task 0 output_schema invalid"), "err: {err}");
    assert!(err.contains("output_schema"), "err: {err}");
}

#[test]
#[ignore = "requires jsonschema crate: meta-validation currently degrades to accept"]
fn invalid_json_schema_is_rejected() {
    let (out, err) = coerce_task_schemas(
        &[json!({"goal": GOOD_A, "output_schema": {"type": 42}})],
        &Value::Null,
    );
    assert!(out.is_empty());
    assert!(err.is_some());
}

// ── images ─────────────────────────────────────────────────────────────────

#[test]
fn images_absent_is_none() {
    let (cleaned, err) = normalize_task_images(&json!({"goal": GOOD_A}), 0);
    assert!(err.is_none());
    assert!(cleaned.is_none());
}

#[test]
fn bare_string_image_wrapped() {
    let (cleaned, err) = normalize_task_images(&json!({"goal": GOOD_A, "images": "  a.png  "}), 0);
    assert!(err.is_none());
    assert_eq!(cleaned, Some(vec!["a.png".to_string()]));
}

#[test]
fn non_array_images_rejected() {
    let (cleaned, err) = normalize_task_images(&json!({"goal": GOOD_A, "images": 42}), 0);
    assert!(cleaned.is_none());
    assert!(
        err.unwrap().contains("'images' must be an array"),
        "must name the array contract"
    );
}

#[test]
fn blank_and_non_string_entries_rejected() {
    let (cleaned, err) =
        normalize_task_images(&json!({"goal": GOOD_A, "images": ["a.png", "  "]}), 1);
    assert!(cleaned.is_none());
    assert!(err.unwrap().contains("must be non-empty strings"));
    let (cleaned, err) =
        normalize_task_images(&json!({"goal": GOOD_A, "images": ["a.png", 7]}), 2);
    assert!(cleaned.is_none());
    assert!(err.unwrap().contains("must be non-empty strings"));
}

#[test]
fn over_limit_images_rejected_with_count() {
    let many: Vec<Value> = (0..9).map(|i| json!(format!("{i}.png"))).collect();
    let (cleaned, err) = normalize_task_images(&json!({"goal": GOOD_A, "images": many}), 0);
    assert!(cleaned.is_none());
    let err = err.unwrap();
    assert!(err.contains("9 images"), "err: {err}");
    assert!(err.contains("per-task limit is 8"), "err: {err}");
}

#[test]
fn top_level_images_apply_to_single_task_only() {
    let (out, err) = coerce_task_images(&[json!({"goal": GOOD_A})], &json!(["a.png"]));
    assert!(err.is_none());
    assert_eq!(out, vec![Some(vec!["a.png".to_string()])]);
    let (out, err) = coerce_task_images(
        &[json!({"goal": GOOD_A}), json!({"goal": GOOD_B})],
        &json!(["a.png"]),
    );
    assert!(err.is_none());
    assert_eq!(out, vec![None, None]);
}

#[test]
fn per_task_images_win_and_malformed_fails_whole_call() {
    let (out, err) = coerce_task_images(
        &[json!({"goal": GOOD_A, "images": ["own.png"]})],
        &json!(["top.png"]),
    );
    assert!(err.is_none());
    assert_eq!(out, vec![Some(vec!["own.png".to_string()])]);
    let (out, err) = coerce_task_images(&[json!({"goal": GOOD_A, "images": [7]})], &Value::Null);
    assert!(out.is_empty());
    assert!(err.unwrap().contains("must be non-empty strings"));
}
