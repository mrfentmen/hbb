//! Parity oracles for `tools/process_manage_tool.py` @ a6d60ed (118 LOC).
//!
//! Upstream has no dedicated test file for this module (missing-test gap);
//! the schema-shape oracle is `tests/tools/test_process_schema_diet.py`,
//! the dispatch oracles are the module source plus
//! `tests/tools/test_arg_validation.py` (unknown args flow to the handler)
//! and the `_not_found` / `process_deadline_floor` contracts in
//! `terminal_backends/process_registry*.py`.

use std::sync::Mutex;

use serde_json::{json, Value};

use hermes_tools::process_manage_tool::{
    coerce_session_id, handle_process_manage, is_output_bearing, is_session_action,
    max_wait_timeout, parse_action, process_deadline_floor, register_process_manage,
    ProcessAction, ProcessManageBackend, PROCESS_MANAGE_SCHEMA,
};
use hermes_tools::registry::registry;

struct RecordingBackend {
    calls: Mutex<Vec<(String, String)>>,
    allowed: bool,
    list: Value,
}

impl RecordingBackend {
    fn new(allowed: bool) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            allowed,
            list: json!({"processes": []}),
        }
    }

    fn with_list(list: Value) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            allowed: true,
            list,
        }
    }
}

impl ProcessManageBackend for RecordingBackend {
    fn list_processes(&self, _task_id: Option<&str>) -> Value {
        self.calls
            .lock()
            .unwrap()
            .push(("list".to_string(), String::new()));
        self.list.clone()
    }

    fn session_action(&self, action: &str, session_id: &str, args: &Value) -> Value {
        self.calls.lock().unwrap().push((
            action.to_string(),
            session_id.to_string(),
        ));
        json!({"status": "ok", "action": action, "seen_args": args})
    }

    fn handoff(&self, session_id: &str, _args: &Value, _task_id: Option<&str>) -> Value {
        self.calls
            .lock()
            .unwrap()
            .push(("handoff".to_string(), session_id.to_string()));
        json!({"status": "handed_off", "session_id": session_id})
    }

    fn resolve_actionable(&self, session_id: &str, _task_id: Option<&str>) -> (bool, String) {
        if self.allowed {
            (true, format!("proc_full_{session_id}"))
        } else {
            (false, session_id.to_string())
        }
    }

    fn apply_wait_poll_policy(&self, _action: &str, _session_id: &str, result: Value) -> Value {
        result
    }

    fn redact(&self, mut result: Value) -> Value {
        result["redacted"] = Value::Bool(true);
        result
    }
}

fn backend() -> RecordingBackend {
    RecordingBackend::new(true)
}

#[test]
fn schema_names_tool_and_nine_verbs() {
    assert_eq!(PROCESS_MANAGE_SCHEMA["name"], "process_manage");
    let enum_values = PROCESS_MANAGE_SCHEMA["parameters"]["properties"]["action"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert_eq!(
        enum_values,
        vec![
            "list", "poll", "log", "wait", "kill", "write", "submit", "close", "handoff"
        ]
    );
    assert_eq!(
        PROCESS_MANAGE_SCHEMA["parameters"]["required"],
        json!(["action"])
    );
}

// test_process_schema_diet.py: the enum is the verb source — every
// session-scoped handler plus the two non-session verbs.
#[test]
fn enum_covers_session_actions_plus_list_and_handoff() {
    let mut from_enum: Vec<&str> = PROCESS_MANAGE_SCHEMA["parameters"]["properties"]["action"]
        ["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    from_enum.sort_unstable();
    let mut expected = vec![
        "close", "handoff", "kill", "list", "log", "poll", "submit", "wait", "write",
    ];
    expected.sort_unstable();
    assert_eq!(from_enum, expected);
    // Every enum member parses, and nothing else does.
    for verb in from_enum {
        assert!(parse_action(verb).is_some(), "{verb} parses");
    }
    assert_eq!(parse_action("stop"), None);
    assert_eq!(parse_action(""), None);
}

#[test]
fn action_round_trips_through_parse() {
    for action in [
        ProcessAction::List,
        ProcessAction::Poll,
        ProcessAction::Log,
        ProcessAction::Wait,
        ProcessAction::Kill,
        ProcessAction::Write,
        ProcessAction::Submit,
        ProcessAction::Close,
        ProcessAction::Handoff,
    ] {
        assert_eq!(parse_action(action.as_str()), Some(action));
    }
}

#[test]
fn session_action_set_matches_upstream_keys() {
    for verb in ["poll", "log", "wait", "kill", "write", "submit", "close"] {
        assert!(is_session_action(verb), "{verb} is session-scoped");
    }
    assert!(!is_session_action("list"));
    assert!(!is_session_action("handoff"));
    assert!(!is_session_action("stop"));
}

#[test]
fn only_output_bearing_actions_are_redacted() {
    for verb in ["poll", "log", "wait", "kill"] {
        assert!(is_output_bearing(verb), "{verb} redacts");
    }
    for verb in ["write", "submit", "close"] {
        assert!(!is_output_bearing(verb), "{verb} returns status only");
    }
}

#[test]
fn integer_session_id_coerces_to_string() {
    // Upstream: "some models send session_id as an integer".
    assert_eq!(coerce_session_id(Some(&json!(4))), "4");
    assert_eq!(coerce_session_id(Some(&json!("proc_abc"))), "proc_abc");
    assert_eq!(coerce_session_id(Some(&Value::Null)), "");
    assert_eq!(coerce_session_id(None), "");
}

#[test]
fn missing_session_id_is_a_typed_error_per_verb() {
    let b = backend();
    let refused: Value =
        serde_json::from_str(&handle_process_manage(&json!({"action": "poll"}), Some("t"), &b))
            .unwrap();
    assert_eq!(refused["error"], "session_id is required for poll");
    let refused: Value =
        serde_json::from_str(&handle_process_manage(&json!({"action": "handoff"}), Some("t"), &b))
            .unwrap();
    assert_eq!(refused["error"], "session_id is required for handoff");
}

#[test]
fn unknown_action_names_the_valid_verbs() {
    let b = backend();
    let refused: Value =
        serde_json::from_str(&handle_process_manage(&json!({"action": "stop"}), Some("t"), &b))
            .unwrap();
    assert_eq!(
        refused["error"],
        "Unknown process action: stop. Use: list, poll, log, wait, kill, write, submit, close, handoff"
    );
    // A missing action coerces to "" and takes the same arm.
    let refused: Value =
        serde_json::from_str(&handle_process_manage(&json!({}), Some("t"), &b)).unwrap();
    assert!(refused["error"].as_str().unwrap().starts_with("Unknown process action: "));
}

#[test]
fn refused_id_answers_with_the_not_found_shape() {
    let b = RecordingBackend::new(false);
    let result: Value =
        serde_json::from_str(&handle_process_manage(
            &json!({"action": "poll", "session_id": "proc_nope"}),
            Some("t"),
            &b,
        ))
        .unwrap();
    assert_eq!(result["status"], "not_found");
    assert_eq!(result["error"], "No process with ID proc_nope");
    // The handler never ran on a refused id.
    assert!(b.calls.lock().unwrap().is_empty());
}

#[test]
fn allowed_session_acts_on_the_resolved_full_id() {
    let b = backend();
    let result: Value =
        serde_json::from_str(&handle_process_manage(
            &json!({"action": "poll", "session_id": "4dae"}),
            Some("t"),
            &b,
        ))
        .unwrap();
    assert_eq!(result["status"], "ok");
    // resolve_actionable returned the full id; the prefix never reached the handler.
    assert_eq!(
        *b.calls.lock().unwrap(),
        vec![("poll".to_string(), "proc_full_4dae".to_string())]
    );
}

#[test]
fn poll_result_is_redacted_write_result_is_not() {
    let b = backend();
    let result: Value =
        serde_json::from_str(&handle_process_manage(
            &json!({"action": "poll", "session_id": "proc_1"}),
            Some("t"),
            &b,
        ))
        .unwrap();
    assert_eq!(result["redacted"], true);
    let b = backend();
    let result: Value =
        serde_json::from_str(&handle_process_manage(
            &json!({"action": "write", "session_id": "proc_1", "data": "x"}),
            Some("t"),
            &b,
        ))
        .unwrap();
    assert!(result.get("redacted").is_none());
}

#[test]
fn write_and_submit_dispatch_distinctly() {
    let b = backend();
    handle_process_manage(
        &json!({"action": "write", "session_id": "proc_1", "data": "raw"}),
        Some("t"),
        &b,
    );
    handle_process_manage(
        &json!({"action": "submit", "session_id": "proc_1", "data": "cmd"}),
        Some("t"),
        &b,
    );
    assert_eq!(
        *b.calls.lock().unwrap(),
        vec![
            ("write".to_string(), "proc_full_proc_1".to_string()),
            ("submit".to_string(), "proc_full_proc_1".to_string()),
        ]
    );
}

#[test]
fn list_returns_the_backend_value_without_a_session_id() {
    let b = RecordingBackend::with_list(json!({"processes": [{"session_id": "proc_1"}]}));
    let result: Value =
        serde_json::from_str(&handle_process_manage(&json!({"action": "list"}), Some("t"), &b))
            .unwrap();
    assert_eq!(result["processes"][0]["session_id"], "proc_1");
}

#[test]
fn handoff_reaches_the_backend_with_full_args() {
    let b = backend();
    let result: Value =
        serde_json::from_str(&handle_process_manage(
            &json!({"action": "handoff", "session_id": "proc_1", "data": "watch the build"}),
            Some("child-task"),
            &b,
        ))
        .unwrap();
    assert_eq!(result["status"], "handed_off");
    assert_eq!(
        *b.calls.lock().unwrap(),
        vec![("handoff".to_string(), "proc_1".to_string())]
    );
}

#[test]
fn deadline_floor_only_blocks_for_wait() {
    assert_eq!(process_deadline_floor(&json!({"action": "poll"})), None);
    assert_eq!(process_deadline_floor(&json!({"action": "list"})), None);
    let d = process_deadline_floor(&json!({"action": "wait"}));
    assert_eq!(d, Some(max_wait_timeout() as f64));
    // A request under the cap passes through; over the cap it clamps.
    let cap = max_wait_timeout() as f64;
    assert_eq!(
        process_deadline_floor(&json!({"action": "wait", "timeout": 30})),
        Some(30.0f64.min(cap))
    );
    assert_eq!(
        process_deadline_floor(&json!({"action": "wait", "timeout": 10_000})),
        Some(max_wait_timeout() as f64)
    );
    // Non-positive requests clear the window instead of blocking.
    assert_eq!(
        process_deadline_floor(&json!({"action": "wait", "timeout": 0})),
        None
    );
    assert_eq!(
        process_deadline_floor(&json!({"action": "wait", "timeout": -5})),
        None
    );
    // An unparseable timeout falls back to the default window; a numeric
    // string converts like upstream `float(requested)`.
    assert_eq!(
        process_deadline_floor(&json!({"action": "wait", "timeout": "soon"})),
        Some(max_wait_timeout() as f64)
    );
    assert_eq!(
        process_deadline_floor(&json!({"action": "wait", "timeout": "30"})),
        Some(30.0f64.min(cap))
    );
}

#[test]
fn registers_in_the_terminal_toolset() {
    register_process_manage();
    let entry = registry().get_entry("process_manage").unwrap();
    assert_eq!(entry.toolset, "terminal");
}
