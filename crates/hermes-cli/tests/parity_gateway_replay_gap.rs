//! Rust parity tests for `hermes_cli.gateway_replay_gap` @ a6d60ed.
//!
//! No dedicated upstream test file at the pin; these cases derive from the
//! pending/settled/owed reply contracts.

use hermes_cli::gateway_replay_gap::{owed_reply, pending_status, settled, RESUMED};
use serde_json::json;

#[test]
fn pending_status_matches_only_the_requested_admission() {
    let pending = vec![
        json!({"admission_id": "a", "status": "queued"}),
        json!({"admission_id": "b", "status": "started"}),
    ];
    assert_eq!(
        pending_status(Some(pending.as_slice()), "a").as_deref(),
        Some("queued")
    );
    assert_eq!(
        pending_status(Some(pending.as_slice()), "b").as_deref(),
        Some("started")
    );
    assert_eq!(pending_status(Some(pending.as_slice()), "missing"), None);
    assert_eq!(pending_status(None, "a"), None);
}

#[test]
fn missing_status_or_non_string_status_is_unreadable() {
    let pending = vec![json!({"admission_id": "a"})];
    assert_eq!(pending_status(Some(pending.as_slice()), "a"), None);
    let pending = vec![json!({"admission_id": "b", "status": 3})];
    assert_eq!(pending_status(Some(pending.as_slice()), "b"), None);
}

#[test]
fn non_terminal_receipts_are_still_running() {
    assert_eq!(settled(&json!({"status": "running"})), Some(false));
    assert_eq!(settled(&json!({})), Some(false));
}

#[test]
fn terminal_receipts_with_a_reply_or_terminal_outcome_are_settled() {
    assert_eq!(
        settled(&json!({"status": "terminal", "result": "ok"})),
        Some(true)
    );
    for outcome in ["cancelled", "interrupted", "failed"] {
        assert_eq!(
            settled(&json!({"status": "terminal", "outcome": outcome})),
            Some(true),
            "{outcome}"
        );
    }
}

#[test]
fn terminal_receipt_without_reply_or_terminal_outcome_is_unreadable() {
    assert_eq!(settled(&json!({"status": "terminal"})), None);
    assert_eq!(
        settled(&json!({"status": "terminal", "outcome": "success"})),
        None
    );
}

#[test]
fn owed_reply_returns_only_the_unpainted_suffix() {
    assert_eq!(owed_reply("hello", "hello world"), " world");
    // The owner may prepend two newlines before the segment.
    assert_eq!(owed_reply("\n\nhello", "hello world"), " world");
    // Exact prefix is tried before the trailing-whitespace-trimmed prefix.
    assert_eq!(owed_reply("hello  ", "hello  world"), "world");
    assert_eq!(owed_reply("hello  ", "hello world"), " world");
}

#[test]
fn non_prefix_reply_gets_a_resume_marker_and_the_whole_text() {
    assert_eq!(
        owed_reply("different", "the reply"),
        format!("\n{RESUMED}\nthe reply")
    );
}

#[test]
fn empty_shown_prefix_owes_the_whole_reply() {
    assert_eq!(owed_reply("", "whole"), "whole");
}
