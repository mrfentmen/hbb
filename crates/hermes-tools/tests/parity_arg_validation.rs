//! Parity oracles for the argument-name gate, mirroring
//! upstream tests/tools/test_arg_validation.py @ a6d60ed.
//!
//! The upstream tests drive the real dispatch (`handle_function_call`); the
//! Rust gate is handler-agnostic, so the same shapes run through synthetic
//! [`ArgEntry`] schemas plus `call_with_arg_checks` with a counting handler.
//! Evidence tier: unit (no subprocess, no filesystem, no network).

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use serde_json::{json, Map, Value};

use hermes_tools::arg_validation::{
    call_with_arg_checks, check_tool_args, closed_parameters, closed_schema_refusal,
    flag_unknown_args, is_builtin_tool, missing_and_unknown, served_parameters, with_choices,
    ArgEntry,
};

fn builtin_entry_for_test(name: &str, toolset: &str, params: Value) -> ArgEntry {
    ArgEntry::builtin_simple(
        name,
        toolset,
        json!({"name": name, "description": "probe", "parameters": params}),
    )
}

// ── helpers ────────────────────────────────────────────────────────────────

fn set(names: &[&str]) -> HashSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn builtin(name: &str, params: Value, compat: &[&str], checked: &[&str]) -> ArgEntry {
    ArgEntry::new(
        name,
        "file",
        json!({"name": name, "description": "probe", "parameters": params}),
        set(compat),
        set(checked),
        None,
        true,
    )
}

fn search_like() -> ArgEntry {
    builtin(
        "search_files",
        json!({
            "type": "object",
            "properties": {
                "pattern": {"type": "string"},
                "target": {"type": "string"},
                "path": {"type": "string"}
            },
            "required": ["pattern"]
        }),
        &[],
        &["pattern"],
    )
}

fn read_like() -> ArgEntry {
    builtin(
        "read_file",
        json!({
            "type": "object",
            "properties": {"path": {"type": "string"}, "offset": {"type": "integer"}},
            "required": ["path"]
        }),
        &[],
        &[],
    )
}

fn object(args: &Value) -> Map<String, Value> {
    args.as_object().expect("object args").clone()
}

// ── upstream test 1: missing required ─────────────────────────────────────

#[test]
fn missing_required_is_refused_before_the_handler_runs() {
    let entry = read_like();
    let args = json!({"offset": 3});
    let (refusal, unknown, valid) = check_tool_args(Some(&entry), &args);
    let refusal = refusal.expect("refusal");
    assert!(refusal.contains("path"), "{refusal}");
    assert!(refusal.contains("NOT invoked"), "{refusal}");
    assert!(unknown.is_empty());
    assert_eq!(valid, "path, offset");

    let ran = Arc::new(Mutex::new(0usize));
    let ran2 = ran.clone();
    let out = call_with_arg_checks(Some(&entry), &args, |_| {
        *ran2.lock().expect("lock") += 1;
        json!({"ok": true}).to_string()
    });
    assert_eq!(*ran.lock().expect("lock"), 0);
    assert!(out.contains("path") && out.contains("NOT invoked"), "{out}");
}

#[test]
fn self_checked_missing_stays_with_the_handler() {
    // Upstream `search_files`: `pattern` is self-checked, so a files
    // listing (`target: files`, no pattern) and a tab pattern both reach
    // the handler; only a content search without one is refused by it.
    let entry = search_like();
    let files = json!({"target": "files", "path": "/tmp"});
    let (refusal, unknown, _) = check_tool_args(Some(&entry), &files);
    assert!(refusal.is_none());
    assert!(unknown.is_empty());

    let tab = json!({"pattern": "\t", "path": "/tmp"});
    let (refusal, unknown, _) = check_tool_args(Some(&entry), &tab);
    assert!(refusal.is_none());
    assert!(unknown.is_empty());

    let seen: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    for args in [&files, &tab] {
        let out = call_with_arg_checks(Some(&entry), args, |a| {
            seen2.lock().expect("lock").push(a.clone());
            json!({"ok": true}).to_string()
        });
        assert!(out.contains("ok"), "{out}");
    }
    assert_eq!(*seen.lock().expect("lock"), vec![files, tab]);
}

#[test]
fn compat_call_skips_the_required_check() {
    let entry = builtin(
        "write_file",
        json!({
            "type": "object",
            "properties": {"path": {"type": "string"}},
            "required": ["path", "content"]
        }),
        &["cross_profile"],
        &[],
    );
    // A compat arg marks a shape the schema does not describe: missing is
    // skipped and the compat name is never unknown.
    let args = json!({"path": "a", "cross_profile": true});
    let (missing, unknown) =
        missing_and_unknown(&entry, closed_parameters(Some(&entry)).expect("closed"), &object(&args));
    assert!(missing.is_empty());
    assert!(unknown.is_empty());

    let (refusal, unknown, _) = check_tool_args(Some(&entry), &args);
    assert!(refusal.is_none());
    assert!(unknown.is_empty());
}

// ── upstream test 2: unknown reaches the handler and is flagged ───────────

#[test]
fn unknown_argument_reaches_the_handler_and_is_flagged() {
    let entry = ArgEntry::new(
        "process_manage",
        "test",
        json!({
            "name": "process_manage",
            "description": "probe",
            "parameters": {
                "type": "object",
                "properties": {
                    "action": {"type": "string"},
                    "session_id": {"type": "string"}
                },
                "required": ["action", "session_id"]
            }
        }),
        HashSet::new(),
        HashSet::new(),
        None,
        true,
    );
    let call = json!({"action": "handoff", "session_id": "proc_1", "sesion_id": "proc_2"});
    let (refusal, unknown, valid) = check_tool_args(Some(&entry), &call);
    assert!(refusal.is_none());
    assert_eq!(unknown, vec!["sesion_id".to_string()]);
    assert_eq!(valid, "action, session_id");

    let received: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let received2 = received.clone();
    let out = call_with_arg_checks(Some(&entry), &call, |a| {
        received2.lock().expect("lock").push(a.clone());
        json!({"status": "ok"}).to_string()
    });
    assert_eq!(*received.lock().expect("lock"), vec![call]);
    let payload: Value = serde_json::from_str(&out).expect("json");
    assert_eq!(payload["status"], json!("ok"));
    let warning = payload["_warning"].as_str().expect("warning");
    assert!(warning.contains("sesion_id"), "{warning}");
    assert!(warning.contains("process_manage"), "{warning}");
}

#[test]
fn third_party_open_schema_is_not_judged() {
    // Upstream `mcp_probe_handoff`: same args as above, but the toolset
    // exempts it, so the handler runs and the result carries no warning.
    let entry = ArgEntry::new(
        "mcp_probe_handoff",
        "mcp-probe",
        json!({
            "name": "mcp_probe_handoff",
            "description": "probe",
            "parameters": {
                "type": "object",
                "properties": {"a": {"type": "string"}},
                "required": ["a"]
            }
        }),
        HashSet::new(),
        HashSet::new(),
        None,
        false,
    );
    let call = json!({"action": "handoff", "session_id": "proc_1", "sesion_id": "proc_2"});
    let (refusal, unknown, valid) = check_tool_args(Some(&entry), &call);
    assert!(refusal.is_none());
    assert!(unknown.is_empty());
    assert!(valid.is_empty());
    let out = call_with_arg_checks(Some(&entry), &call, |_| json!({"status": "ok"}).to_string());
    assert_eq!(out, json!({"status": "ok"}).to_string());
}

// ── closed third-party schemas ────────────────────────────────────────────

#[test]
fn third_party_closed_schema_refuses_unknown() {
    let entry = ArgEntry::third_party_simple(
        "mcp_closed",
        "mcp-closed",
        json!({
            "name": "mcp_closed",
            "description": "probe",
            "parameters": {
                "type": "object",
                "properties": {"a": {"type": "string"}},
                "required": ["a"],
                "additionalProperties": false
            }
        }),
    );
    let (refusal, unknown, valid) =
        check_tool_args(Some(&entry), &json!({"a": "1", "b": "2"}));
    let refusal = refusal.expect("refusal");
    assert!(refusal.contains("b: not a parameter of mcp_closed"), "{refusal}");
    assert!(refusal.contains("NOT invoked"), "{refusal}");
    assert!(refusal.contains("Valid parameters: a."), "{refusal}");
    assert!(unknown.is_empty());
    assert!(valid.is_empty());
}

#[test]
fn third_party_closed_empty_properties_names_none() {
    let entry = ArgEntry::third_party_simple(
        "mcp_empty",
        "mcp-x",
        json!({
            "name": "mcp_empty",
            "description": "probe",
            "parameters": {"type": "object", "additionalProperties": false}
        }),
    );
    let refusal = closed_schema_refusal(Some(&entry), &json!({"x": 1})).expect("refusal");
    assert!(refusal.contains("Valid parameters: none."), "{refusal}");
}

#[test]
fn third_party_closed_arguments_hint() {
    let entry = ArgEntry::third_party_simple(
        "mcp_wrap",
        "mcp-x",
        json!({
            "name": "mcp_wrap",
            "description": "probe",
            "parameters": {
                "type": "object",
                "properties": {"a": {"type": "string"}},
                "additionalProperties": false
            }
        }),
    );
    let refusal =
        closed_schema_refusal(Some(&entry), &json!({"arguments": {"a": "1"}})).expect("refusal");
    assert!(refusal.contains("Do not wrap the arguments"), "{refusal}");
}

#[test]
fn third_party_open_shapes_are_left_alone() {
    for params in [
        // No `additionalProperties: false`.
        json!({"type": "object", "properties": {"a": {"type": "string"}}}),
        // Truthy `additionalProperties` is open.
        json!({"type": "object", "properties": {"a": {"type": "string"}}, "additionalProperties": true}),
        // Union/open roots are never closed.
        json!({"type": "object", "properties": {"a": {"type": "string"}}, "additionalProperties": false, "anyOf": []}),
        json!({"type": "object", "properties": {"a": {"type": "string"}}, "additionalProperties": false, "$ref": "#/x"}),
        // Non-dict properties is malformed and left alone.
        json!({"type": "object", "properties": ["a"], "additionalProperties": false}),
    ] {
        let entry = ArgEntry::third_party_simple(
            "mcp_open",
            "mcp-x",
            json!({"name": "mcp_open", "description": "p", "parameters": params}),
        );
        assert!(
            closed_schema_refusal(Some(&entry), &json!({"zzz": 1})).is_none(),
            "{params}"
        );
    }
    // Builtin tools keep the warn-and-run contract even when closed.
    let entry = builtin_entry_for_test("closed_builtin", "file", json!({
        "type": "object",
        "properties": {"a": {"type": "string"}},
        "required": ["a"],
        "additionalProperties": false
    }));
    assert!(closed_schema_refusal(Some(&entry), &json!({"a": "1", "b": "2"})).is_none());
    // Non-object args are never judged.
    let third = ArgEntry::third_party_simple(
        "mcp_closed",
        "mcp-x",
        json!({
            "name": "mcp_closed", "description": "p",
            "parameters": {"type": "object", "properties": {"a": {"type": "string"}}, "additionalProperties": false}
        }),
    );
    for args in [json!(null), json!("s"), json!([1]), json!(1)] {
        assert!(closed_schema_refusal(Some(&third), &args).is_none());
        assert!(check_tool_args(Some(&third), &args).0.is_none());
    }
    assert!(closed_schema_refusal(None, &json!({"a": 1})).is_none());
}

// ── builtin open shapes skip the name check ───────────────────────────────

#[test]
fn builtin_open_shapes_skip_checks() {
    for params in [
        json!({"type": "object", "properties": {"a": {"type": "string"}}, "additionalProperties": true}),
        json!({"type": "object", "properties": {"a": {"type": "string"}}, "anyOf": []}),
        json!({"type": "object", "properties": {"a": {"type": "string"}}, "oneOf": []}),
        json!({"type": "object", "properties": {"a": {"type": "string"}}, "allOf": []}),
        json!({"type": "object", "properties": {"a": {"type": "string"}}, "$ref": "#/x"}),
        json!({"type": "object", "properties": {"a": {"type": "string"}}, "patternProperties": {}}),
        json!({"type": "object", "properties": {}, "required": ["a"]}),
        json!({"type": "object", "required": ["a"]}),
    ] {
        let entry = builtin_entry_for_test("open_builtin", "file", params);
        assert!(closed_parameters(Some(&entry)).is_none());
        let (refusal, unknown, valid) = check_tool_args(Some(&entry), &json!({"zzz": 1}));
        assert!(refusal.is_none());
        assert!(unknown.is_empty());
        assert!(valid.is_empty());
    }
    assert!(closed_parameters(None).is_none());
    let third = ArgEntry::third_party_simple("t", "mcp-x", json!({}));
    assert!(closed_parameters(Some(&third)).is_none());
    // Non-dict args skip the builtin check too.
    let entry = read_like();
    for args in [json!(null), json!("s"), json!([1])] {
        let (refusal, unknown, valid) = check_tool_args(Some(&entry), &args);
        assert!(refusal.is_none());
        assert!(unknown.is_empty());
        assert!(valid.is_empty());
    }
}

// ── dynamic (served) schemas ──────────────────────────────────────────────

#[test]
fn dynamic_override_decides_required_and_adds_names() {
    let live: Arc<dyn Fn() -> Value + Send + Sync> = Arc::new(|| {
        json!({"parameters": {
            "type": "object",
            "properties": {
                "pattern": {"type": "string"},
                "patch": {"type": "string"}
            },
            "required": []
        }})
    });
    let entry = ArgEntry::new(
        "patch",
        "file",
        json!({
            "name": "patch", "description": "p",
            "parameters": {
                "type": "object",
                "properties": {"pattern": {"type": "string"}},
                "required": ["pattern"]
            }
        }),
        set(&["patch"]),
        HashSet::new(),
        Some(live),
        true,
    );
    // Registered schema alone would miss `pattern`, but the served schema
    // drops the requirement and adds `patch`.
    let params = closed_parameters(Some(&entry)).expect("closed");
    let served = served_parameters(&entry, params).expect("served");
    assert!(served["properties"].get("pattern").is_some());
    assert!(served["properties"].get("patch").is_some());

    let (refusal, unknown, _) = check_tool_args(Some(&entry), &json!({"patch": "x"}));
    assert!(refusal.is_none(), "{refusal:?}");
    assert!(unknown.is_empty());
}

#[test]
fn dynamic_third_party_addition_is_never_refused() {
    let live: Arc<dyn Fn() -> Value + Send + Sync> = Arc::new(|| {
        json!({"parameters": {"properties": {"b": {"type": "string"}}}})
    });
    let entry = ArgEntry::new(
        "mcp_dyn",
        "mcp-x",
        json!({
            "name": "mcp_dyn", "description": "p",
            "parameters": {
                "type": "object",
                "properties": {"a": {"type": "string"}},
                "additionalProperties": false
            }
        }),
        HashSet::new(),
        HashSet::new(),
        Some(live),
        false,
    );
    assert!(closed_schema_refusal(Some(&entry), &json!({"a": "1", "b": "2"})).is_none());
}

#[test]
fn dynamic_failure_skips_checks() {
    let failing: Arc<dyn Fn() -> Value + Send + Sync> = Arc::new(|| panic!("no schema"));
    let entry = ArgEntry::new(
        "unlucky",
        "file",
        json!({
            "name": "unlucky", "description": "p",
            "parameters": {
                "type": "object",
                "properties": {"a": {"type": "string"}},
                "required": ["a"]
            }
        }),
        HashSet::new(),
        HashSet::new(),
        Some(failing),
        true,
    );
    assert!(served_parameters(&entry, closed_parameters(Some(&entry)).expect("closed")).is_none());
    let (refusal, unknown, valid) = check_tool_args(Some(&entry), &json!({}));
    assert!(refusal.is_none());
    assert!(unknown.is_empty());
    assert!(valid.is_empty());

    // A non-dict live `parameters` keeps the registered schema.
    let live: Arc<dyn Fn() -> Value + Send + Sync> = Arc::new(|| json!({"other": 1}));
    let entry = ArgEntry::new(
        "plain",
        "file",
        json!({
            "name": "plain", "description": "p",
            "parameters": {
                "type": "object",
                "properties": {"a": {"type": "string"}},
                "required": ["a"]
            }
        }),
        HashSet::new(),
        HashSet::new(),
        Some(live),
        true,
    );
    let (refusal, _, _) = check_tool_args(Some(&entry), &json!({}));
    assert!(refusal.expect("refusal").contains("missing required argument(s): a"));
}

// ── message shapes ────────────────────────────────────────────────────────

#[test]
fn missing_choices_name_enum_values() {
    let entry = builtin_entry_for_test("choosy", "file", json!({
        "type": "object",
        "properties": {"mode": {"type": "string", "enum": ["r", "w"]}},
        "required": ["mode"]
    }));
    let (refusal, _, valid) = check_tool_args(Some(&entry), &json!({}));
    let refusal = refusal.expect("refusal");
    assert!(refusal.contains("mode (one of: r, w)"), "{refusal}");
    assert!(refusal.contains("Valid parameters: mode."), "{refusal}");
    assert_eq!(valid, "mode");

    let mut props = Map::new();
    props.insert("mode".to_string(), json!({"type": "string", "enum": ["r", "w"]}));
    assert_eq!(with_choices("mode", &props), "mode (one of: r, w)");
    let mut bare = Map::new();
    bare.insert("mode".to_string(), json!({"type": "string"}));
    assert_eq!(with_choices("mode", &bare), "mode");
    assert_eq!(with_choices("missing", &bare), "missing");
}

// ── flag_unknown_args ─────────────────────────────────────────────────────

#[test]
fn flag_unknown_args_only_touches_json_objects() {
    assert_eq!(flag_unknown_args("not json", "t", &["x".to_string()], "a"), "not json");
    assert_eq!(flag_unknown_args("[1,2]", "t", &["x".to_string()], "a"), "[1,2]");
    assert_eq!(flag_unknown_args("1", "t", &["x".to_string()], "a"), "1");
    assert_eq!(flag_unknown_args("{\"a\":1}", "t", &[], "a"), "{\"a\":1}");
}

#[test]
fn flag_unknown_args_warns_appends_and_dedupes() {
    let warned = flag_unknown_args("{\"status\":\"ok\"}", "t", &["x".to_string()], "a");
    let payload: Value = serde_json::from_str(&warned).expect("json");
    assert_eq!(
        payload["_warning"],
        json!("x: not a parameter of t and was probably ignored. Valid parameters: a.")
    );

    // A second flag appends after the first warning.
    let twice = flag_unknown_args(&warned, "t", &["y".to_string()], "a");
    let payload: Value = serde_json::from_str(&twice).expect("json");
    let text = payload["_warning"].as_str().expect("warning");
    assert!(text.contains("x: not a parameter of t"), "{text}");
    assert!(text.contains("y: not a parameter of t"), "{text}");
    assert_eq!(text.lines().count(), 2);

    // Repeating the same warning is a double-check through the registry:
    // return the result unchanged.
    assert_eq!(flag_unknown_args(&twice, "t", &["x".to_string()], "a"), twice);

    // A tool-owned structured warning is never overwritten.
    assert_eq!(
        flag_unknown_args("{\"_warning\":42}", "t", &["x".to_string()], "a"),
        "{\"_warning\":42}"
    );
    // An empty previous warning is replaced, not prefixed.
    let replaced = flag_unknown_args("{\"_warning\":\"\"}", "t", &["x".to_string()], "a");
    let payload: Value = serde_json::from_str(&replaced).expect("json");
    assert!(payload["_warning"].as_str().expect("w").starts_with("x: not"), "{payload}");
}

// ── builtin derivation ────────────────────────────────────────────────────

#[test]
fn builtin_flag_follows_toolset_and_owner() {
    assert!(is_builtin_tool("file", None));
    assert!(is_builtin_tool("file", Some("tools.file_tools")));
    assert!(!is_builtin_tool("mcp-foo", None));
    assert!(!is_builtin_tool("mcp-probe", Some("tools.foo")));
    assert!(!is_builtin_tool("file", Some("hermes_plugins.acme")));
}
