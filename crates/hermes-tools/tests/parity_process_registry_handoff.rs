//! Parity tests for `tools/process_registry_handoff.py` @ a6d60ed (46 LOC).
//! Upstream ships no dedicated test file; every case derives from the module
//! source as oracle (branch order, exact error strings, success shape).

use hermes_tools::process_registry_handoff::{
    handoff_process, HandedSession, HandoffParent, MAX_HANDOFFS_PER_CHILD,
};
use serde_json::Value;

fn parent() -> HandoffParent {
    HandoffParent {
        owner: "parent-task".to_string(),
        session_key: "parent-session".to_string(),
        container_task_id: "profile:default".to_string(),
    }
}

fn handed() -> Option<HandedSession> {
    Some(HandedSession {
        id: "sess-1".to_string(),
        command: "sleep 300".to_string(),
    })
}

#[test]
fn cap_is_three_per_subagent() {
    assert_eq!(MAX_HANDOFFS_PER_CHILD, 3);
}

#[test]
fn no_live_parent_is_an_error_never_a_silent_noop() {
    let result = handoff_process("sess-1", "watch it", Some("child-1"), None, 0, |_| {
        panic!("transfer must not run without a live parent")
    });
    assert_eq!(
        result["error"],
        "handoff is only available to a running subagent with a live parent; you are not one."
    );
}

#[test]
fn parent_without_owner_id_is_an_error() {
    let orphan = HandoffParent {
        owner: String::new(),
        session_key: "parent-session".to_string(),
        container_task_id: "profile:default".to_string(),
    };
    let result = handoff_process("sess-1", "watch it", Some("child-1"), Some(&orphan), 0, |_| {
        panic!("transfer must not run without a parent owner id")
    });
    assert_eq!(
        result["error"],
        "parent has no process owner id yet; retry after the parent's turn has started."
    );
}

#[test]
fn cap_fires_before_the_note_check() {
    let p = parent();
    let result = handoff_process("sess-1", "", Some("child-1"), Some(&p), 3, |_| {
        panic!("transfer must not run past the cap")
    });
    let error = result["error"].as_str().unwrap();
    assert!(error.starts_with("handoff cap reached (3 per subagent)"), "{error}");
}

#[test]
fn missing_data_note_is_an_error() {
    let p = parent();
    for note in ["", "   ", "\t\n "] {
        let result = handoff_process("sess-1", note, Some("child-1"), Some(&p), 0, |_| {
            panic!("transfer must not run without a note")
        });
        assert_eq!(
            result["error"],
            "handoff requires `data`: one sentence saying what the process is for and what the parent should do with its result.",
            "note {note:?}"
        );
    }
}

#[test]
fn failed_ownership_move_names_the_session() {
    let p = parent();
    let result = handoff_process("sess-9", "watch it", Some("child-1"), Some(&p), 0, |_| None);
    assert_eq!(
        result["error"],
        "cannot hand off sess-9: not a running process you own (already exited? read its result with poll/log and report it instead)."
    );
}

#[test]
fn success_forwards_ownership_fields_and_returns_the_fixed_note() {
    let p = parent();
    let mut seen_from = String::new();
    let mut seen_to = String::new();
    let mut seen_task = String::new();
    let mut seen_key = String::new();
    let mut seen_note = String::new();
    let result = handoff_process("sess-1", "  watch the build  ", Some("child-1"), Some(&p), 2, |t| {
        seen_from = t.from_owner.to_string();
        seen_to = t.to_owner.to_string();
        seen_task = t.to_task_id.to_string();
        seen_key = t.to_session_key.to_string();
        seen_note = t.note.to_string();
        handed()
    });
    assert_eq!(seen_from, "child-1");
    assert_eq!(seen_to, "parent-task");
    assert_eq!(seen_task, "profile:default");
    assert_eq!(seen_key, "parent-session");
    assert_eq!(seen_note, "watch the build");
    assert_eq!(result["status"], "handed_off");
    assert_eq!(result["session_id"], "sess-1");
    assert_eq!(result["command"], "sleep 300");
    assert_eq!(
        result["note"],
        "Your parent now owns this process and will receive its completion; you will not. Mention the handoff in your final answer."
    );
    let parsed: Value = serde_json::from_str(&result.to_string()).unwrap();
    assert_eq!(parsed["status"], "handed_off");
}

#[test]
fn missing_child_task_id_means_empty_from_owner() {
    let p = parent();
    let mut seen_from = String::from("unset");
    let result = handoff_process("sess-1", "watch it", None, Some(&p), 0, |t| {
        seen_from = t.from_owner.to_string();
        handed()
    });
    assert_eq!(seen_from, "");
    assert_eq!(result["status"], "handed_off");
}
