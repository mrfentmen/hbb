//! Rust parity for `gateway/session_active_list.py` @ a6d60ed.
//!
//! Cases mirror upstream `tests/gateway/test_authority_active_list.py` and
//! `tests/gateway/test_active_list_viewer_requests.py`, plus the bounded
//! refusals of `tests/gateway/test_canonical_wire_contract.py`.
//! Executable checks deferred to CI (RULES §0.1).

use std::collections::HashSet;

use serde_json::{json, Map, Value};

use hermes_gateway::session_active_list::{
    active_list, session_status, ActiveListEntry, AuthorityRefusal,
};

fn row(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

fn caps() -> HashSet<String> {
    HashSet::from(["session:read".to_string()])
}

fn entry(session_id: &str) -> ActiveListEntry {
    ActiveListEntry {
        session_id: session_id.to_string(),
        row: row(json!({
            "source": "telegram",
            "started_at": 100.0,
            "message_count": 3,
            "model": "gpt",
            "title": "A chat",
        })),
        closed: false,
        execution_state: "idle".to_string(),
        control_snapshot: Vec::new(),
        viewer_requests: Vec::new(),
        pending: Vec::new(),
    }
}

fn sessions(reply: Value) -> Vec<Value> {
    reply["sessions"].as_array().unwrap().clone()
}

#[test]
fn rejects_unknown_params_before_checking_capabilities() {
    let params = row(json!({
        "profile": "live",
        "current_session_id": "chat",
        "session_id": "chat",
    }));
    assert_eq!(
        active_list(&params, &HashSet::new(), &[]),
        Err(AuthorityRefusal::InvalidParams)
    );
    assert_eq!(AuthorityRefusal::InvalidParams.reason(), "invalid_params");
    assert_eq!(AuthorityRefusal::PermissionDenied.reason(), "permission_denied");
}

#[test]
fn rejects_actor_without_session_read() {
    let params = row(json!({"profile": "live"}));
    let no_caps = HashSet::from(["session:submit".to_string()]);
    assert_eq!(
        active_list(&params, &no_caps, &[]),
        Err(AuthorityRefusal::PermissionDenied)
    );
    assert_eq!(active_list(&params, &caps(), &[]).unwrap(), json!({"sessions": []}));
}

#[test]
fn running_turn_reads_working_and_a_question_makes_it_waiting() {
    let mut live = entry("chat");
    live.execution_state = "running".to_string();
    assert_eq!(session_status(&live), "working");

    let params = row(json!({}));
    let reply = active_list(&params, &caps(), &[live]).unwrap();
    assert_eq!(sessions(reply)[0]["status"], json!("working"));

    // Shared control (approval) holds the turn.
    live.control_snapshot = vec![json!({"kind": "approval"})];
    assert_eq!(session_status(&live), "waiting");

    // Viewer request (sudo / clarify / secret / vault) holds it too.
    live.control_snapshot.clear();
    live.viewer_requests = vec![json!({"method": "sudo"})];
    assert_eq!(session_status(&live), "waiting");
    let reply = active_list(&params, &caps(), &[live]).unwrap();
    assert_eq!(sessions(reply)[0]["status"], json!("waiting"));
}

#[test]
fn admitted_not_yet_claimed_turn_reads_starting() {
    let mut live = entry("chat");
    live.pending = vec![row(json!({"status": "queued"}))];
    assert_eq!(session_status(&live), "starting");

    live.pending = vec![row(json!({"status": "started"}))];
    assert_eq!(session_status(&live), "idle");
}

#[test]
fn row_keeps_the_live_item_shape_and_current_flag() {
    let params = row(json!({"current_session_id": "chat"}));
    let reply = active_list(&params, &caps(), &[entry("chat"), entry("other")]).unwrap();
    let rows = sessions(reply);
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0],
        json!({
            "current": true,
            "id": "chat",
            "session_key": "chat",
            "last_active": 100.0,
            "started_at": 100.0,
            "message_count": 3,
            "model": "gpt",
            "preview": "",
            "title": "A chat",
            "source": "telegram",
            "status": "idle",
        })
    );
    assert_eq!(rows[1]["current"], json!(false));
    assert_eq!(rows[1]["id"], json!("other"));

    // str() coercion of a non-string selector: "42" names session 42.
    let params = row(json!({"current_session_id": 42}));
    let reply = active_list(&params, &caps(), &[entry("42")]).unwrap();
    assert_eq!(sessions(reply)[0]["current"], json!(true));
}

#[test]
fn internal_sources_and_closed_rows_stay_out_of_the_feed() {
    let params = row(json!({}));
    for source in ["kanban", "tool", "oneshot"] {
        let mut live = entry("chat");
        live.row.insert("source".into(), json!(source));
        let reply = active_list(&params, &caps(), &[live]).unwrap();
        assert!(sessions(reply).is_empty(), "{source} must be skipped");
    }
    let mut closed = entry("chat");
    closed.closed = true;
    let reply = active_list(&params, &caps(), &[closed]).unwrap();
    assert!(sessions(reply).is_empty());
}

#[test]
fn scalar_coercion_follows_python_falsy_fallbacks() {
    let mut live = entry("chat");
    live.row.insert("ended_at".into(), json!(250.0));
    live.row.insert("message_count".into(), json!("7"));
    live.row.insert("model".into(), json!(1234));
    live.row.insert("title".into(), json!(false));
    live.row.insert("started_at".into(), json!("1.5"));

    let reply = active_list(&row(json!({})), &caps(), &[live]).unwrap();
    let row_value = &sessions(reply)[0];
    assert_eq!(row_value["last_active"], json!(250.0));
    assert_eq!(row_value["started_at"], json!(1.5));
    assert_eq!(row_value["message_count"], json!(7));
    assert_eq!(row_value["model"], json!("1234"));
    assert_eq!(row_value["title"], json!(""));
}
