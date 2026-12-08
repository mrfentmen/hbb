//! Parity tests for `gateway/session_operator.py` @ a6d60ed, mirroring
//! `tests/gateway/test_local_turn_origin_execute_code_gate.py`::
//! `test_viewer_input_is_only_a_session_submit_row`.
//!
//! The upstream test that drives the whole FIFO/`execute_code` gate needs the
//! full gateway runner and is not reproducible in this crate yet; the
//! provenance rule itself is covered here.

use serde_json::{json, Value};

use hermes_gateway::session_operator::is_viewer_input;

fn row(request_id: Value, payload: Value) -> bool {
    is_viewer_input(&json!({"request_id": request_id, "payload": payload}))
}

#[test]
fn cli_submit_is_viewer_input() {
    assert!(row(
        json!("typed"),
        json!({"text": "hi", "cli_turn_v1": {"api_text": "[voice] hi"}, "finite": true})
    ));
}

#[test]
fn operator_submit_is_viewer_input() {
    assert!(row(
        json!("typed"),
        json!({"text": "hi", "local_operator_v1": {"principal_id": "op"}})
    ));
}

#[test]
fn automation_admission_is_not_viewer_input() {
    assert!(!row(
        json!(r#"["plugin","desk","route","x"]"#),
        json!({"text": "hi", "local_automation_v1": {"identity": "x"}})
    ));
}

#[test]
fn hosted_room_task_is_not_viewer_input() {
    assert!(!row(
        json!(r#"hosted:[{"task":1},0]"#),
        json!({"text": "room task"})
    ));
}

#[test]
fn messaging_envelope_is_not_viewer_input() {
    assert!(!row(
        json!("native"),
        json!({"text": "hi", "native_text_v1": {"source": {}}})
    ));
}

#[test]
fn text_is_required() {
    assert!(!row(json!("cli"), json!({"finite": true})));
    assert!(!row(json!("cli"), json!({})));
}

#[test]
fn every_local_input_field_is_allowed() {
    assert!(row(
        json!("cli"),
        json!({
            "text": "hi",
            "attachments_v1": [],
            "finite": true,
            "unattended": false,
            "surface_v1": "cli",
            "display_v1": "default",
            "cli_turn_v1": {},
            "kanban_card_v1": {},
            "local_operator_v1": {}
        })
    ));
}

#[test]
fn hosted_prefix_wins_over_operator_envelope() {
    assert!(!row(
        json!("hosted:room"),
        json!({"text": "hi", "local_operator_v1": {"principal_id": "op"}})
    ));
}

#[test]
fn missing_or_non_object_payload_is_refused() {
    assert!(!is_viewer_input(&json!({"request_id": "cli"})));
    assert!(!row(json!("cli"), json!(["text"])));
    assert!(!row(json!("cli"), json!(null)));
}

#[test]
fn non_string_request_id_with_plain_text_stays_viewer_input() {
    assert!(row(json!(42), json!({"text": "hi"})));
    assert!(row(json!(null), json!({"text": "hi"})));
}
