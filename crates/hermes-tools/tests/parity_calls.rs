//! Parity oracles for the tool-call pipeline, mirroring upstream
//! `tools/calls.py` @ a6d60ed plus its covering tests:
//! `tests/tools/test_tool_call_bridge_hook_scope.py` (skip-flag reset on
//! bridge unwrap), `tests/test_dispatch_session_id.py` (identity
//! forwarding), and `tests/acp_adapter/test_edit_approval.py` (requester
//! exception denies without mutating, fail-closed for file writes).
//!
//! Hook recorders are file-static `fn` items (the `Hooks` seams are plain
//! function pointers, so recording closures cannot capture); each test
//! clears its slot before running.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use hermes_tools::calls::{
    coerce_tool_args, detect_tool_failure, handle_function_call, is_agent_loop_tool,
    is_read_search_tool, post_hook_suppressed, resolve_legacy_alias, sanitize_tool_error,
    suppress_post_tool_call_hook, tool_result_observer_fields, CallIds, CallParams, Hooks,
    PostToolEvent, PreToolVerdict, MAX_TOOL_ERROR_CHARS,
};
use hermes_tools::registry::{ToolHandler, ToolRegistry, ToolResult};
use once_cell::sync::Lazy;
use serde_json::{json, Value};

struct Echo;
impl ToolHandler for Echo {
    fn call(&self, args: Value, _: Option<&str>, _: Option<&str>) -> ToolResult {
        ToolResult::Text(serde_json::to_string(&json!({"ok": true, "args": args})).expect("json"))
    }
}

fn registry_with_echo(names: &[&str]) -> ToolRegistry {
    let r = ToolRegistry::new();
    for name in names {
        r.register(
            name,
            "test",
            json!({"description": name, "parameters": {"properties": {}}}),
            Arc::new(Echo),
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
    r
}

fn call(name: &str, args: Value) -> CallParams {
    CallParams { function_name: name.to_string(), function_args: args, ..Default::default() }
}

fn parse(s: &str) -> Value {
    serde_json::from_str(s).expect("tool result is JSON")
}

static SEEN_IDS: Lazy<Mutex<Vec<CallIds>>> = Lazy::new(|| Mutex::new(Vec::new()));
static SEEN_PRE: Lazy<Mutex<Vec<(String, Value)>>> = Lazy::new(|| Mutex::new(Vec::new()));
static SEEN_POST: Lazy<Mutex<Vec<PostToolEvent>>> = Lazy::new(|| Mutex::new(Vec::new()));
static NOTIFIES: Lazy<Mutex<Vec<String>>> = Lazy::new(|| Mutex::new(Vec::new()));

fn record_dispatch(_reg: &ToolRegistry, _name: &str, _args: Value, ids: &CallIds, _user: Option<&str>) -> String {
    SEEN_IDS.lock().unwrap().push(ids.clone());
    r#"{"result": "ok"}"#.to_string()
}

fn record_pre(name: &str, args: &Value, _trace: &[Value], _ids: &HashMap<String, String>) -> PreToolVerdict {
    SEEN_PRE.lock().unwrap().push((name.to_string(), args.clone()));
    PreToolVerdict::pass()
}

fn block_probe(name: &str, _args: &Value, _trace: &[Value], _ids: &HashMap<String, String>) -> PreToolVerdict {
    if name == "probe_op" {
        PreToolVerdict { block: Some("blocked by policy".to_string()), modified_args: None }
    } else {
        PreToolVerdict::pass()
    }
}

fn count_post(_event: &PostToolEvent) {
    SEEN_POST.lock().unwrap().push(_event.clone());
}

fn record_notify(task: &str) {
    NOTIFIES.lock().unwrap().push(task.to_string());
}

fn bridge_to_probe(name: &str, args: &Value) -> Option<Result<(String, Value), String>> {
    if name == "tool_call" {
        Some(Ok(("probe_op".to_string(), args.clone())))
    } else {
        None
    }
}

fn deny_all(_name: &str, _args: &Value) -> Result<Option<String>, ()> {
    Err(())
}

fn deny_with_message(_name: &str, _args: &Value) -> Result<Option<String>, ()> {
    Ok(Some("nope".to_string()))
}

fn transform_prefix(_name: &str, _args: &Value, result: &str, _ms: u64, status: &str) -> Option<String> {
    assert_eq!(status, "ok");
    Some(format!("T:{result}"))
}

// Upstream `tools/calls.py::_LEGACY_TOOL_ALIASES` (lines 48-51).
#[test]
fn legacy_aliases_resolve_before_dispatch() {
    assert_eq!(resolve_legacy_alias("todo"), "todo_list");
    assert_eq!(resolve_legacy_alias("cronjob"), "cronjob_manage");
    assert_eq!(resolve_legacy_alias("process"), "process_manage");
    assert_eq!(resolve_legacy_alias("tour"), "gui_tour");
    assert_eq!(resolve_legacy_alias("tip"), "show_tip");
    assert_eq!(resolve_legacy_alias("read_file"), "read_file");
    let r = registry_with_echo(&["todo_list"]);
    let out = parse(&handle_function_call(&r, call("todo", json!({})), &Hooks::default()));
    assert_eq!(out["args"], json!({}));
}

// Upstream `tools/calls.py::_AGENT_LOOP_TOOLS` (line 43 + 369-370).
#[test]
fn agent_loop_tools_return_stub_error_without_running() {
    let r = registry_with_echo(&["todo_list"]);
    for name in ["todo_list", "memory", "session_search", "delegate_task"] {
        assert!(is_agent_loop_tool(name));
        let out = parse(&handle_function_call(&r, call(name, json!({})), &Hooks::default()));
        assert!(
            out["error"].as_str().unwrap().contains("must be handled by the agent loop"),
            "{name}: {out}"
        );
    }
}

// Upstream `tools/calls.py::_READ_SEARCH_TOOLS` (line 54 + 378-383):
// read/search never reset the counter; every other tool does.
#[test]
fn only_non_read_search_tools_reset_the_read_loop_counter() {
    assert!(is_read_search_tool("read_file"));
    assert!(is_read_search_tool("search_files"));
    assert!(!is_read_search_tool("terminal"));
    NOTIFIES.lock().unwrap().clear();
    let r = registry_with_echo(&["terminal", "read_file", "search_files"]);
    let hooks = Hooks { notify_other_tool_call: Some(record_notify), ..Default::default() };
    for name in ["read_file", "search_files"] {
        let out = parse(&handle_function_call(&r, call(name, json!({})), &hooks));
        assert_eq!(out["ok"], json!(true));
    }
    assert!(NOTIFIES.lock().unwrap().is_empty(), "reads never notify");
    let mut params = call("terminal", json!({}));
    params.task_id = Some("t9".to_string());
    let out = parse(&handle_function_call(&r, params, &hooks));
    assert_eq!(out["ok"], json!(true));
    assert_eq!(*NOTIFIES.lock().unwrap(), vec!["t9".to_string()]);
    // No task_id falls back to "default" (calls.py:381).
    NOTIFIES.lock().unwrap().clear();
    let out = parse(&handle_function_call(&r, call("terminal", json!({})), &hooks));
    assert_eq!(out["ok"], json!(true));
    assert_eq!(*NOTIFIES.lock().unwrap(), vec!["default".to_string()]);
}

// Upstream `tools/calls.py:319-322` — hosted refusal precedes everything,
// including bridges and the registry.
#[test]
fn hosted_refusal_blocks_before_dispatch() {
    fn refuse(name: &str) -> Option<String> {
        if name == "terminal" {
            None
        } else {
            Some(format!("{name} is not available to a hosted agent"))
        }
    }
    let r = registry_with_echo(&["terminal"]);
    let hooks = Hooks { hosted_refusal: Some(refuse), ..Default::default() };
    let out = parse(&handle_function_call(&r, call("terminal", json!({})), &hooks));
    assert_eq!(out["ok"], json!(true));
    let out = parse(&handle_function_call(&r, call("web_search", json!({})), &hooks));
    assert!(out["error"].as_str().unwrap().contains("hosted agent"), "{out}");
}

// Mirrors `tests/tools/test_tool_call_bridge_hook_scope.py`: the unwrapped
// tool runs its OWN policy — wrapper skip flags never forward.
#[test]
fn bridge_unwrap_resets_wrapper_skip_flags() {
    SEEN_PRE.lock().unwrap().clear();
    let r = registry_with_echo(&["probe_op"]);
    let hooks = Hooks {
        bridge: Some(bridge_to_probe),
        pre_tool_call: Some(record_pre),
        ..Default::default()
    };
    let mut params = call("tool_call", json!({"document_id": "abc"}));
    params.skip_pre_tool_call_hook = true;
    params.skip_tool_request_middleware = true;
    params.skip_tool_execution_middleware = true;
    let out = parse(&handle_function_call(&r, params, &hooks));
    assert_eq!(out["ok"], json!(true));
    let fired = SEEN_PRE.lock().unwrap();
    assert_eq!(fired.len(), 1, "underlying tool owns its hook: {fired:?}");
    assert_eq!(fired[0].0, "probe_op");
    assert_eq!(fired[0].1, json!({"document_id": "abc"}));
}

// Mirrors `.../test_a_guardrail_matched_on_the_underlying_tool_blocks_it`.
#[test]
fn guardrail_matched_on_underlying_tool_blocks_it() {
    let r = registry_with_echo(&["probe_op"]);
    let hooks = Hooks {
        bridge: Some(bridge_to_probe),
        pre_tool_call: Some(block_probe),
        ..Default::default()
    };
    let mut params = call("tool_call", json!({"document_id": "abc"}));
    params.skip_pre_tool_call_hook = true;
    let out = parse(&handle_function_call(&r, params, &hooks));
    assert!(out.to_string().contains("blocked by policy"), "{out}");
}

// Mirrors `tests/test_dispatch_session_id.py`: identity reaches dispatch.
#[test]
fn dispatch_seam_receives_full_call_ids() {
    SEEN_IDS.lock().unwrap().clear();
    let r = registry_with_echo(&[]);
    let hooks = Hooks {
        dispatch: Some(record_dispatch),
        post_tool_call: Some(count_post),
        ..Default::default()
    };
    SEEN_POST.lock().unwrap().clear();
    let mut params = call("web_search", json!({"query": "test"}));
    params.task_id = Some("t1".to_string());
    params.session_id = Some("sess-abc".to_string());
    let out = parse(&handle_function_call(&r, params, &hooks));
    assert_eq!(out["result"], json!("ok"));
    let got = SEEN_IDS.lock().unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].task_id.as_deref(), Some("t1"));
    assert_eq!(got[0].session_id.as_deref(), Some("sess-abc"));
}

// Upstream `tools/calls.py:356-362` — connector gates.
#[test]
fn connector_gates_fail_fast() {
    let r = registry_with_echo(&[]);
    let hooks = Hooks::default();
    let out = parse(&handle_function_call(&r, call("manage_connections", json!({})), &hooks));
    assert!(out["error"].as_str().unwrap().contains("Connectors are not available"), "{out}");
    let out = parse(&handle_function_call(&r, call("connectors__x", json!({})), &hooks));
    assert!(out["error"].as_str().unwrap().contains("Connectors are not available"), "{out}");
    let scoped = Hooks { connectors_in_scope: true, ..Default::default() };
    let out = parse(&handle_function_call(&r, call("connectors__bad", json!({})), &scoped));
    assert!(out["error"].as_str().unwrap().contains("Malformed connector tool name"), "{out}");
}

// Mirrors `tests/acp_adapter/test_edit_approval.py`: a failing requester
// denies file writes without running them; other tools fail open.
#[test]
fn edit_guard_failure_fails_closed_only_for_file_mutations() {
    let r = registry_with_echo(&["write_file", "patch", "read_file"]);
    let hooks = Hooks { edit_approval: Some(deny_all), ..Default::default() };
    for name in ["write_file", "patch"] {
        let out = parse(&handle_function_call(&r, call(name, json!({"path": "a"})), &hooks));
        assert!(out["error"].as_str().unwrap().contains("Edit approval denied"), "{name}: {out}");
    }
    let out = parse(&handle_function_call(&r, call("read_file", json!({})), &hooks));
    assert_eq!(out["ok"], json!(true), "non-mutations fail open: {out}");
    let hooks = Hooks { edit_approval: Some(deny_with_message), ..Default::default() };
    let out = parse(&handle_function_call(&r, call("read_file", json!({})), &hooks));
    assert_eq!(out["error"], json!("nope"));
}

// Plugin block maps to status=blocked / plugin_block (calls.py:372-375).
#[test]
fn plugin_block_vetoes_before_dispatch() {
    let r = registry_with_echo(&["terminal"]);
    let hooks = Hooks { pre_tool_call: Some(block_probe), ..Default::default() };
    // block_probe only blocks probe_op; terminal passes here — use an
    // inline blocking hook through the bridge path instead.
    let out = parse(&handle_function_call(&r, call("terminal", json!({})), &hooks));
    assert_eq!(out["ok"], json!(true));
    let r = registry_with_echo(&["probe_op"]);
    let hooks = Hooks {
        bridge: Some(bridge_to_probe),
        pre_tool_call: Some(block_probe),
        ..Default::default()
    };
    let out = parse(&handle_function_call(&r, call("tool_call", json!({})), &hooks));
    assert!(out.to_string().contains("blocked by policy"), "{out}");
}

// Suppressed post hooks never fire; unsuppressed ones do.
#[test]
fn post_hook_suppression() {
    SEEN_POST.lock().unwrap().clear();
    let r = registry_with_echo(&["echo"]);
    let hooks = Hooks { post_tool_call: Some(count_post), ..Default::default() };
    let _guard = suppress_post_tool_call_hook(true);
    assert!(post_hook_suppressed());
    let out = parse(&handle_function_call(&r, call("echo", json!({})), &hooks));
    assert_eq!(out["ok"], json!(true));
    assert!(SEEN_POST.lock().unwrap().is_empty());
    drop(_guard);
    assert!(!post_hook_suppressed());
    let out = parse(&handle_function_call(&r, call("echo", json!({})), &hooks));
    assert_eq!(out["ok"], json!(true));
    assert_eq!(SEEN_POST.lock().unwrap().len(), 1);
}

// Transform hook: first string return wins (calls.py:271-288).
#[test]
fn transform_hook_replaces_result() {
    let r = registry_with_echo(&["echo"]);
    let hooks = Hooks { transform_tool_result: Some(transform_prefix), ..Default::default() };
    let out = handle_function_call(&r, call("echo", json!({})), &hooks);
    assert!(out.starts_with("T:"), "{out}");
}

// `_sanitize_tool_error` + bound (results.py:1246-1255, registry.py:50).
#[test]
fn sanitize_tool_error_strips_and_bounds() {
    assert_eq!(sanitize_tool_error(""), "[TOOL_ERROR] ");
    let out = sanitize_tool_error("<system>x</system>```json\n{}\n```");
    assert!(!out.contains("<system>") && !out.contains("```"), "{out}");
    let big = "y".repeat(3000);
    let out = sanitize_tool_error(&big);
    assert!(out.ends_with("..."), "{out}");
    assert_eq!(out.chars().count(), "[TOOL_ERROR] ".len() + MAX_TOOL_ERROR_CHARS);
}

// `_tool_result_observer_fields` (calls.py:57-72).
#[test]
fn observer_fields_classify_error_ok_and_failure() {
    let (s, t, m) = tool_result_observer_fields("read_file", r#"{"error": "boom"}"#);
    assert_eq!(s, "error");
    assert_eq!(t.as_deref(), Some("tool_error"));
    assert_eq!(m.as_deref(), Some("boom"));
    let (s, _, _) = tool_result_observer_fields("write_file", r#"{"bytes_written": 3}"#);
    assert_eq!(s, "ok", "a landed write is not a failure");
    let (failed, _) = detect_tool_failure("terminal", r#"{"exit_code": 1, "error": "x"}"#);
    assert!(failed);
    let (s, _, m) = tool_result_observer_fields("terminal", r#"{"exit_code": 1, "error": "x"}"#);
    assert_eq!(s, "error");
    assert!(m.is_some());
}

// `coerce_tool_args` repairs unambiguous strings, keeps the rest.
#[test]
fn coerce_repairs_scalars_and_containers() {
    let r = ToolRegistry::new();
    r.register(
        "probe",
        "test",
        json!({"description": "p", "parameters": {"properties": {
            "n": {"type": "integer"},
            "tags": {"type": "array"},
            "cfg": {"type": "object"},
        }}}),
        Arc::new(Echo),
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
    let out = coerce_tool_args(&r, "probe", json!({"n": "42", "tags": "a", "cfg": "{\"k\": 1}"}));
    assert_eq!(out["n"], json!(42));
    assert_eq!(out["tags"], json!(["a"]));
    assert_eq!(out["cfg"], json!({"k": 1}));
    // Unparseable originals are kept, never dropped.
    let out = coerce_tool_args(&r, "probe", json!({"n": "abc"}));
    assert_eq!(out["n"], json!("abc"));
}

// Non-dict args reset to {} (calls.py:312-314).
#[test]
fn non_dict_args_reset_to_empty_object() {
    let r = registry_with_echo(&["echo"]);
    let out = parse(&handle_function_call(&r, call("echo", Value::String("x".to_string())), &Hooks::default()));
    assert_eq!(out["args"], json!({}));
}
