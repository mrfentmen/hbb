//! Parity oracles for `tools/connectors/display.py` @ a6d60ed.
//! Observable contract from `tests/tools/test_connectors_display.py`: the
//! card payload carries no targets and echoes `suggested`; the settled
//! result reports connected / newly_connected / suggested, plus `said` for
//! composer words and `timed_out` for a deadline settle.

use std::collections::BTreeSet;

use hermes_tools::connectors_display::{
    apply_answer, connected_slugs, ConnectorRow, DisplayOperation, DisplaySettleReason,
    OFF_DESKTOP_NOTE,
};

fn rows(connected: &[&str]) -> Vec<ConnectorRow> {
    ["gmail", "linear", "slack"]
        .iter()
        .map(|slug| ConnectorRow::new(*slug, connected.contains(slug)))
        .collect()
}

fn set(slugs: &[&str]) -> BTreeSet<String> {
    slugs.iter().map(|slug| slug.to_string()).collect()
}

#[test]
fn off_desktop_note_names_desktop_and_portal() {
    assert_eq!(
        OFF_DESKTOP_NOTE,
        "The connector card shows only in the Hermes desktop app. Tell the user to connect apps from the desktop app or the portal."
    );
}

#[test]
fn request_payload_echoes_suggested() {
    let op = DisplayOperation::new(vec!["slack".to_string(), "linear".to_string()]);
    let payload = op.request_payload();
    assert_eq!(
        payload["display"]["suggested"],
        serde_json::json!(["slack", "linear"])
    );
}

#[test]
fn continue_answer_settles_without_words() {
    let mut op = DisplayOperation::new(vec!["slack".to_string()]);
    apply_answer(&mut op, r#"{"settled_by": "continue"}"#).unwrap();
    assert_eq!(op.settled_by, Some(DisplaySettleReason::Continue));
    assert_eq!(op.said, None);
}

#[test]
fn composer_words_settle_like_continue_and_trim() {
    let mut op = DisplayOperation::new(vec![]);
    apply_answer(&mut op, r#"{"said": " maybe later "}"#).unwrap();
    assert_eq!(op.said.as_deref(), Some("maybe later"));
    assert_eq!(op.settled_by, Some(DisplaySettleReason::Continue));
}

#[test]
fn blank_answer_leaves_the_card_open() {
    let mut op = DisplayOperation::new(vec![]);
    apply_answer(&mut op, r#"{"said": "   "}"#).unwrap();
    assert!(!op.settled());
    assert_eq!(op.said, None);
}

#[test]
fn malformed_answer_is_an_error_not_a_settle() {
    let mut op = DisplayOperation::new(vec![]);
    assert!(apply_answer(&mut op, "not json").is_err());
    assert!(!op.settled());
}

#[test]
fn connected_slugs_lowercase_and_skip_unconnected() {
    let slugs = connected_slugs(&[
        ConnectorRow::new("Gmail", true),
        ConnectorRow::new("Linear", false),
        ConnectorRow::new("SLACK", true),
    ]);
    assert_eq!(slugs, set(&["gmail", "slack"]));
}

#[test]
fn result_reports_connected_and_newly_connected() {
    // test_connectors_display.py "continue" ending: gmail before, slack added.
    let before = connected_slugs(&rows(&["gmail"]));
    let after = connected_slugs(&rows(&["gmail", "slack"]));
    let mut op = DisplayOperation::new(vec!["slack".to_string(), "linear".to_string()]);
    apply_answer(&mut op, r#"{"settled_by": "continue"}"#).unwrap();
    let out = op.result(&before, &after);
    assert_eq!(out["connected"], serde_json::json!(["gmail", "slack"]));
    assert_eq!(out["newly_connected"], serde_json::json!(["slack"]));
    assert_eq!(out["suggested"], serde_json::json!(["slack", "linear"]));
    assert!(out.get("said").is_none());
    assert!(out.get("timed_out").is_none());
}

#[test]
fn deadline_result_adds_timed_out() {
    let before = connected_slugs(&rows(&["gmail"]));
    let after = connected_slugs(&rows(&["gmail", "slack"]));
    let mut op = DisplayOperation::new(vec!["slack".to_string(), "linear".to_string()]);
    assert!(op.settle(DisplaySettleReason::Deadline));
    let out = op.result(&before, &after);
    assert_eq!(out["timed_out"], serde_json::json!(true));
    assert_eq!(out["newly_connected"], serde_json::json!(["slack"]));
}

#[test]
fn said_result_carries_the_words() {
    let before = connected_slugs(&rows(&["gmail"]));
    let after = connected_slugs(&rows(&["gmail", "slack"]));
    let mut op = DisplayOperation::new(vec!["slack".to_string(), "linear".to_string()]);
    apply_answer(&mut op, r#"{"said": " maybe later "}"#).unwrap();
    let out = op.result(&before, &after);
    assert_eq!(out["said"], serde_json::json!("maybe later"));
    assert!(out.get("timed_out").is_none());
}

#[test]
fn first_settle_wins() {
    let mut op = DisplayOperation::new(vec![]);
    assert!(op.settle(DisplaySettleReason::Deadline));
    apply_answer(&mut op, r#"{"said": "hello"}"#).unwrap();
    // Words are still recorded, but the deadline settle stands.
    assert_eq!(op.said.as_deref(), Some("hello"));
    assert_eq!(op.settled_by, Some(DisplaySettleReason::Deadline));
}
