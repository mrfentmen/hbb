//! Parity oracles for argument-name checks, mirroring upstream
//! `tests/tools/test_arg_validation.py` (real-dispatch, 53 lines) @ a6d60ed
//! plus the module-docstring contracts of `tools/arg_validation.py`.
//!
//! Upstream drives `handle_function_call` through the registry; the
//! dispatch seam (`registry.dispatch` + arg checks) belongs to another
//! lane, so these tests drive the same seam one level down:
//! [`call_with_arg_checks`] with a recording closure standing in for the
//! registry handler. Every assertion names observable behavior from the
//! upstream test or module: refusal text, handler ran / did not run,
//! arguments passed as received, `_warning` shape, and the third-party
//! closed-schema refusal (port of RooCodeInc/Roomote#2695).

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use hermes_tools::arg_validation::{
    call_with_arg_checks, check_tool_args, flag_unknown_args, is_builtin, ArgValidationEntry,
};
use hermes_tools::registry::{DynamicOverrides, ToolEntry, ToolHandler, ToolResult};
use serde_json::{json, Value};

struct NoopHandler;
impl ToolHandler for NoopHandler {
    fn call(&self, _: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        ToolResult::Text("{}".to_string())
    }
}

fn entry(
    name: &str,
    toolset: &str,
    owner: Option<&str>,
    parameters: Value,
    overrides: Option<Arc<DynamicOverrides>>,
) -> ToolEntry {
    ToolEntry {
        name: name.to_string(),
        toolset: toolset.to_string(),
        schema: json!({
            "name": name,
            "description": format!("probe {name}"),
            "parameters": parameters,
        }),
        handler: Arc::new(NoopHandler),
        check_fn: None,
        requires_env: vec![],
        description: name.to_string(),
        emoji: String::new(),
        max_result_size_chars: None,
        dynamic_schema_overrides: overrides,
        owner_module: owner.map(str::to_string),
    }
}

fn builtin_search_entry() -> ToolEntry {
    // Mirrors upstream `search_files`: `pattern` required but
    // self-checked, so a files listing is the handler's call.
    entry(
        "search_files",
        "file",
        None,
        json!({
            "type": "object",
            "properties": {
                "pattern": {"type": "string"},
                "path": {"type": "string"},
                "target": {"type": "string"},
            },
            "required": ["pattern", "path"],
        }),
        None,
    )
}

fn error_of(refusal: &Option<String>) -> String {
    let text = refusal.as_deref().expect("expected a refusal");
    let parsed: Value = serde_json::from_str(text).expect("refusal is JSON");
    parsed
        .get("error")
        .and_then(Value::as_str)
        .expect("refusal carries error")
        .to_string()
}

// Upstream test 1: `pattern` is required but self-checked. A bare path
// still reaches the handler, whose own guidance names `pattern` (the
// backend underneath is never hit); a files listing takes no pattern; a
// tab is a pattern (presence, not blankness, is checked).
#[test]
fn missing_self_checked_argument_reaches_the_handler() {
    let entry = builtin_search_entry();
    let view = ArgValidationEntry::with_sets(&entry, &[], &["pattern"]);
    let searched: RefCell<Vec<(String, String)>> = RefCell::new(vec![]);
    let handler = |args: &Value| {
        let target = args
            .get("target")
            .and_then(Value::as_str)
            .unwrap_or("content")
            .to_string();
        let pattern = args
            .get("pattern")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if target != "files" && pattern.is_empty() {
            // The handler's own guidance (upstream
            // `_handle_search_files`): a content search needs a pattern.
            return json!({
                "error": "search_files is missing required argument(s): pattern. \
                          The tool was NOT invoked. A content search needs text."
            })
            .to_string();
        }
        searched.borrow_mut().push((target, pattern));
        "{}".to_string()
    };
    let refused =
        call_with_arg_checks(Some(&view), &json!({"path": "/tmp/x"}), |args| handler(args));
    let refused: Value = serde_json::from_str(&refused).expect("handler error is JSON");
    let error = refused["error"].as_str().expect("error field");
    assert!(error.contains("pattern"), "unexpected: {error}");
    assert!(error.contains("NOT invoked"), "unexpected: {error}");
    assert!(searched.borrow().is_empty());
    // A files listing takes no pattern: the handler runs without one.
    let ok = call_with_arg_checks(
        Some(&view),
        &json!({"target": "files", "path": "/tmp/x"}),
        |args| handler(args),
    );
    assert_eq!(ok, "{}");
    // A tab is a pattern: the handler runs with it.
    let ok = call_with_arg_checks(
        Some(&view),
        &json!({"pattern": "\t", "path": "/tmp/x"}),
        |args| handler(args),
    );
    assert_eq!(ok, "{}");
    assert_eq!(
        *searched.borrow(),
        vec![
            ("files".to_string(), String::new()),
            ("content".to_string(), "\t".to_string()),
        ]
    );
}

// Upstream test 1 (tail): every other built-in is refused by the generic
// check — naming the field — before its handler.
#[test]
fn missing_required_argument_is_refused_before_the_handler_runs() {
    let entry = entry(
        "read_file",
        "file",
        None,
        json!({
            "type": "object",
            "properties": {"path": {"type": "string"}},
            "required": ["path"],
        }),
        None,
    );
    let view = ArgValidationEntry::from(&entry);
    let runs = Cell::new(0);
    let (refusal, unknown, valid) = check_tool_args(Some(&view), &json!({"offset": 3}));
    assert!(error_of(&refusal).contains("path"));
    assert!(error_of(&refusal).contains("NOT invoked"));
    assert!(unknown.is_empty() && valid.is_empty());
    let out = call_with_arg_checks(Some(&view), &json!({"offset": 3}), |_| {
        runs.set(runs.get() + 1);
        "{}".to_string()
    });
    assert_eq!(out, refusal.expect("refusal"));
    assert_eq!(runs.get(), 0);
}

// A required key with an enum lists its choices in the refusal.
#[test]
fn missing_required_lists_enum_choices() {
    let entry = entry(
        "probe",
        "file",
        None,
        json!({
            "type": "object",
            "properties": {"mode": {"type": "string", "enum": ["r", "w"]}},
            "required": ["mode"],
        }),
        None,
    );
    let view = ArgValidationEntry::from(&entry);
    let (refusal, _, _) = check_tool_args(Some(&view), &json!({}));
    assert!(error_of(&refusal).contains("mode (one of: r, w)"));
}

// Upstream test 1 (skill part): the flat single-op shape old transcripts
// replay carries compat names the schema does not describe, so the
// generic check leaves the whole call to the handler.
#[test]
fn compat_shape_skips_the_generic_check() {
    let entry = entry(
        "skill_manage",
        "skills",
        None,
        json!({
            "type": "object",
            "properties": {"operations": {"type": "array"}},
            "required": ["operations"],
        }),
        None,
    );
    let view = ArgValidationEntry::with_sets(&entry, &["action", "name", "content"], &[]);
    let runs = Cell::new(0);
    let out = call_with_arg_checks(
        Some(&view),
        &json!({"action": "create", "name": "n", "content": "c"}),
        |args| {
            runs.set(runs.get() + 1);
            assert_eq!(args["action"], json!("create"));
            json!({"success": true}).to_string()
        },
    );
    assert_eq!(runs.get(), 1);
    assert_eq!(out, json!({"success": true}).to_string());
}

// Upstream test 2 (first half): an unknown argument reaches the handler
// untouched, and the JSON-object result names it in `_warning`.
#[test]
fn unknown_argument_reaches_the_handler_and_is_flagged() {
    let entry = entry(
        "process_manage",
        "terminal",
        None,
        json!({
            "type": "object",
            "properties": {
                "action": {"type": "string"},
                "session_id": {"type": "string"},
            },
            "required": ["action", "session_id"],
        }),
        None,
    );
    let view = ArgValidationEntry::from(&entry);
    let call = json!({"action": "handoff", "session_id": "proc_1", "sesion_id": "proc_2"});
    let received: RefCell<Option<Value>> = RefCell::new(None);
    let out = call_with_arg_checks(Some(&view), &call, |args| {
        *received.borrow_mut() = Some(args.clone());
        json!({"status": "ok"}).to_string()
    });
    // Passed as received, typo included.
    assert_eq!(received.borrow().as_ref(), Some(&call));
    let flagged: Value = serde_json::from_str(&out).expect("flagged is JSON");
    assert_eq!(flagged["status"], json!("ok"));
    assert_eq!(
        flagged["_warning"],
        json!(
            "sesion_id: not a parameter of process_manage and was probably ignored. \
             Valid parameters: action, session_id."
        ),
    );
}

// Upstream test 2 (second half): a third-party schema's property list is
// no promise about what its handler accepts — the same call is unflagged.
#[test]
fn third_party_property_list_is_no_promise() {
    let entry = entry(
        "mcp_probe_handoff",
        "mcp-probe",
        Some("hermes_plugins.probe"),
        json!({
            "type": "object",
            "properties": {"a": {"type": "string"}},
            "required": ["a"],
        }),
        None,
    );
    let view = ArgValidationEntry::from(&entry);
    assert!(!is_builtin(&entry));
    let call = json!({"action": "handoff", "session_id": "proc_1", "sesion_id": "proc_2"});
    let (refusal, unknown, valid) = check_tool_args(Some(&view), &call);
    assert!(refusal.is_none() && unknown.is_empty() && valid.is_empty());
    let out =
        call_with_arg_checks(Some(&view), &call, |_| json!({"status": "ok"}).to_string());
    assert_eq!(out, json!({"status": "ok"}).to_string());
}

// A third-party schema that closes the object itself IS the promise: an
// undeclared name is refused before the call (port of
// RooCodeInc/Roomote#2695, cited in the upstream docstring).
#[test]
fn third_party_closed_schema_refuses_unknown() {
    let entry = entry(
        "mcp_closed",
        "mcp-probe",
        Some("hermes_plugins.probe"),
        json!({
            "type": "object",
            "properties": {"a": {"type": "string"}},
            "additionalProperties": false,
        }),
        None,
    );
    let view = ArgValidationEntry::from(&entry);
    let runs = Cell::new(0);
    let refusal = call_with_arg_checks(Some(&view), &json!({"a": "x", "b": 1}), |_| {
        runs.set(runs.get() + 1);
        "{}".to_string()
    });
    let parsed: Value = serde_json::from_str(&refusal).expect("refusal is JSON");
    let error = parsed["error"].as_str().expect("error field");
    assert!(error.contains("b: not a parameter of mcp_closed"), "unexpected: {error}");
    assert!(error.contains("The tool was NOT invoked"), "unexpected: {error}");
    assert!(error.contains("Valid parameters: a."), "unexpected: {error}");
    assert_eq!(runs.get(), 0);
    // Declared names still run.
    let out = call_with_arg_checks(Some(&view), &json!({"a": "x"}), |_| "{}".to_string());
    assert_eq!(out, "{}");
}

// The `arguments`-wrap hint fires only for that shape.
#[test]
fn closed_refusal_hints_against_the_arguments_wrapper() {
    let entry = entry(
        "mcp_closed",
        "mcp-probe",
        Some("hermes_plugins.probe"),
        json!({
            "type": "object",
            "properties": {"a": {"type": "string"}},
            "additionalProperties": false,
        }),
        None,
    );
    let view = ArgValidationEntry::from(&entry);
    let (refusal, _, _) = check_tool_args(Some(&view), &json!({"arguments": {"a": "x"}}));
    let error = error_of(&refusal);
    assert!(
        error.contains(
            "Do not wrap the arguments in an \"arguments\" field (that shape is only for tool_call); \
             pass each one at the top level."
        ),
        "unexpected: {error}"
    );
}

// An omitted `properties` on a closed third-party schema declares no
// arguments; open root keywords (anyOf/oneOf/allOf/$ref/
// patternProperties) are not judged.
#[test]
fn closed_schema_edges() {
    let bare = entry(
        "mcp_bare",
        "mcp-probe",
        Some("hermes_plugins.probe"),
        json!({"type": "object", "additionalProperties": false}),
        None,
    );
    let view = ArgValidationEntry::from(&bare);
    let (refusal, _, _) = check_tool_args(Some(&view), &json!({"x": 1}));
    assert!(error_of(&refusal).contains("Valid parameters: none."));
    for keyword in ["anyOf", "oneOf", "allOf", "$ref", "patternProperties"] {
        let mut parameters = serde_json::Map::new();
        parameters.insert("type".to_string(), json!("object"));
        parameters.insert(
            "properties".to_string(),
            json!({"a": {"type": "string"}}),
        );
        parameters.insert("additionalProperties".to_string(), json!(false));
        parameters.insert(keyword.to_string(), json!(["x"]));
        let open = entry(
            "mcp_open",
            "mcp-probe",
            Some("hermes_plugins.probe"),
            Value::Object(parameters),
            None,
        );
        let view = ArgValidationEntry::from(&open);
        let (refusal, unknown, _) = check_tool_args(Some(&view), &json!({"zzz": 1}));
        assert!(refusal.is_none() && unknown.is_empty(), "keyword {keyword}");
    }
}

// The served (dynamic) schema decides `required`, and a name declared by
// either side counts — but only a finding pays for the dynamic lookup.
#[test]
fn dynamic_override_settles_findings() {
    // Static says `b` is required; the served schema drops it: no refusal.
    let entry = entry(
        "dyn",
        "file",
        None,
        json!({
            "type": "object",
            "properties": {"a": {"type": "string"}, "b": {"type": "string"}},
            "required": ["a", "b"],
        }),
        Some(Arc::new(|| {
            json!({"parameters": json!({
                "type": "object",
                "properties": {"a": {"type": "string"}},
                "required": ["a"],
            })})
        })),
    );
    let view = ArgValidationEntry::from(&entry);
    let (refusal, unknown, valid) = check_tool_args(Some(&view), &json!({"a": "x"}));
    assert!(refusal.is_none());
    assert!(unknown.is_empty());
    assert_eq!(valid, "a, b");
    // Static is clean, so the served schema is never consulted — even
    // though it would require more.
    let entry = entry(
        "dyn2",
        "file",
        None,
        json!({
            "type": "object",
            "properties": {"a": {"type": "string"}},
            "required": ["a"],
        }),
        Some(Arc::new(|| {
            json!({"parameters": json!({
                "type": "object",
                "properties": {"a": {"type": "string"}, "c": {"type": "string"}},
                "required": ["a", "c"],
            })})
        })),
    );
    let view = ArgValidationEntry::from(&entry);
    let (refusal, unknown, valid) = check_tool_args(Some(&view), &json!({"a": "x"}));
    assert!(refusal.is_none() && unknown.is_empty() && valid == "a");
    // A name the served schema adds counts as declared.
    let (refusal, unknown, valid) =
        check_tool_args(Some(&view), &json!({"a": "x", "c": "y"}));
    assert!(refusal.is_none());
    assert!(unknown.is_empty());
    assert_eq!(valid, "a, c");
}

// Non-dict dynamic parameters leave the registered schema standing.
#[test]
fn non_dict_dynamic_parameters_keep_registered_schema() {
    let entry = entry(
        "dyn3",
        "file",
        None,
        json!({
            "type": "object",
            "properties": {"a": {"type": "string"}},
            "required": ["a"],
        }),
        Some(Arc::new(|| json!({"parameters": ["not", "a", "dict"]}))),
    );
    let view = ArgValidationEntry::from(&entry);
    let (refusal, unknown, valid) = check_tool_args(Some(&view), &json!({"a": "x", "zzz": 1}));
    assert!(refusal.is_none());
    assert_eq!(unknown, vec!["zzz".to_string()]);
    assert_eq!(valid, "a");
}

// Built-in but open-shaped schemas are not judged: truthy
// `additionalProperties`, union roots, or empty properties.
#[test]
fn builtin_open_shapes_are_not_judged() {
    let cases = [
        json!({
            "type": "object",
            "properties": {"a": {"type": "string"}},
            "required": ["a"],
            "additionalProperties": true,
        }),
        json!({
            "type": "object",
            "properties": {"a": {"type": "string"}},
            "required": ["a"],
            "anyOf": [{"required": ["a"]}],
        }),
        json!({"type": "object", "properties": {}}),
    ];
    for parameters in cases {
        let entry = entry("open", "file", None, parameters, None);
        let view = ArgValidationEntry::from(&entry);
        let (refusal, unknown, valid) = check_tool_args(Some(&view), &json!({}));
        assert!(refusal.is_none() && unknown.is_empty() && valid.is_empty());
    }
}

// `is_builtin`: the `mcp-` toolset and non-`tools` owners are third-party.
#[test]
fn builtin_identity() {
    let core = entry("c", "file", None, json!({}), None);
    assert!(is_builtin(&core));
    let owned = entry("c", "file", Some("tools.search"), json!({}), None);
    assert!(is_builtin(&owned));
    let mcp = entry("m", "mcp-server", None, json!({}), None);
    assert!(!is_builtin(&mcp));
    let plugin = entry("p", "extra", Some("hermes_plugins.extra"), json!({}), None);
    assert!(!is_builtin(&plugin));
}

// No entry, or non-object args: nothing to judge.
#[test]
fn nothing_to_judge() {
    let entry = builtin_search_entry();
    let view = ArgValidationEntry::with_sets(&entry, &[], &["pattern"]);
    assert_eq!(
        check_tool_args(None, &json!({})),
        (None, vec![], String::new())
    );
    assert_eq!(
        check_tool_args(Some(&view), &json!("just a string")),
        (None, vec![], String::new())
    );
    let out = call_with_arg_checks(None, &json!({"a": 1}), |_| "ran".to_string());
    assert_eq!(out, "ran");
}

#[test]
fn warning_shaping_edges() {
    // Non-JSON and non-object results pass through untouched.
    assert_eq!(flag_unknown_args("plain", "n", &["x".to_string()], "a"), "plain");
    assert_eq!(flag_unknown_args("[1,2]", "n", &["x".to_string()], "a"), "[1,2]");
    // A repeat is an inline executor checked twice: byte-identical.
    let once = flag_unknown_args(&json!({"ok": true}).to_string(), "n", &["x".to_string()], "a");
    assert_eq!(flag_unknown_args(&once, "n", &["x".to_string()], "a"), once);
    // A structured `_warning` is the tool's own: untouched.
    let structured = json!({"ok": true, "_warning": 7}).to_string();
    assert_eq!(
        flag_unknown_args(&structured, "n", &["x".to_string()], "a"),
        structured
    );
    // A different previous warning merges with a newline.
    let previous = json!({"ok": true, "_warning": "first"}).to_string();
    let merged: Value = serde_json::from_str(&flag_unknown_args(
        &previous,
        "n",
        &["x".to_string()],
        "a",
    ))
    .expect("merged is JSON");
    assert_eq!(
        merged["_warning"],
        json!("first\nx: not a parameter of n and was probably ignored. Valid parameters: a.")
    );
    // Non-string scalars render Python-style in choice lists, and `valid`
    // preserves schema property order.
    let entry = entry(
        "probe",
        "file",
        None,
        json!({
            "type": "object",
            "properties": {
                "count": {"enum": [1, 2]},
                "flag": {"enum": [true]},
                "nothing": {"enum": [null]},
            },
            "required": ["count", "flag", "nothing"],
        }),
        None,
    );
    let view = ArgValidationEntry::from(&entry);
    let (refusal, _, _) = check_tool_args(Some(&view), &json!({}));
    let error = error_of(&refusal);
    assert!(error.contains("count (one of: 1, 2)"), "unexpected: {error}");
    assert!(error.contains("flag (one of: True)"), "unexpected: {error}");
    assert!(error.contains("nothing (one of: None)"), "unexpected: {error}");
    let (refusal, unknown, valid) = check_tool_args(
        Some(&view),
        &json!({"count": 1, "flag": true, "nothing": null, "zzz": 0}),
    );
    assert!(refusal.is_none());
    assert_eq!(unknown, vec!["zzz".to_string()]);
    assert_eq!(valid, "count, flag, nothing");
}
