//! Parity oracles for `gateway/restart_ack.py` @ a6d60ed.
//!
//! Mirrors `tests/gateway/test_restart_ack_before_teardown.py`. The async send
//! and teardown ordering belong to the gateway runtime (see module header in
//! `src/restart_ack.rs`); these tests pin the delivery decisions and metadata
//! that runtime must use.

use serde_json::{json, Map, Value};

use hermes_gateway::restart_ack::{
    mark_restart_ack_notify, restart_ack_delivered, should_attempt_restart_ack,
    RestartAckSendResult,
};

fn result(success: bool, error: Option<&str>, retryable: bool) -> RestartAckSendResult {
    RestartAckSendResult {
        success,
        error: error.map(str::to_string),
        retryable,
    }
}

#[test]
fn local_and_missing_adapters_do_not_send_an_early_ack() {
    // Upstream: `test_local_restart_returns_its_ack`. LOCAL send is a no-op,
    // so the handler's returned reply is the only copy the viewer sees.
    assert!(!should_attempt_restart_ack(None));
    assert!(!should_attempt_restart_ack(Some("local")));
    assert!(!should_attempt_restart_ack(Some("LOCAL")));
    assert!(should_attempt_restart_ack(Some("telegram")));
}

#[test]
fn ack_reply_metadata_is_notify_worthy_and_preserved() {
    // Upstream: `test_idle_restart_ack_carries_the_ordinary_reply_routing`.
    // A forum-topic reply goes by topic metadata; the reply anchor is supplied
    // by the caller, so only the metadata marking is observable here.
    let source: Map<String, Value> = json!({"thread_id": "42", "slack_team_id": "T1"})
        .as_object()
        .unwrap()
        .clone();
    let marked = mark_restart_ack_notify(Some(&source));

    assert_eq!(marked["thread_id"], "42");
    assert_eq!(marked["slack_team_id"], "T1");
    assert_eq!(marked["notify"], Value::Bool(true));
    // Upstream clones: the runner's own metadata is unchanged.
    assert!(source.get("notify").is_none());
}

#[test]
fn no_metadata_still_gets_the_notify_flag() {
    let marked = mark_restart_ack_notify(None);
    assert_eq!(marked, json!({"notify": true}).as_object().unwrap().clone());
}

#[test]
fn successful_send_is_delivered_once() {
    assert!(restart_ack_delivered(Some(&result(true, None, false))));
    // A success short-circuits the error checks even when retryable is set.
    assert!(restart_ack_delivered(Some(&result(true, Some("Timed out"), true))));
}

#[test]
fn plain_read_timeout_counts_as_delivered() {
    // Upstream: `test_timed_out_restart_ack_is_not_sent_twice`. A read/write
    // timeout may already have landed; the reply path must stay silent.
    assert!(restart_ack_delivered(Some(&result(false, Some("Timed out"), false))));
    assert!(restart_ack_delivered(Some(&result(
        false,
        Some("httpx.ReadTimeout: timed out"),
        false
    ))));
    assert!(restart_ack_delivered(Some(&result(false, Some("WriteTimeout"), false))));
}

#[test]
fn retryable_timeout_falls_back_to_the_reply_path() {
    // Upstream: `test_undelivered_timeout_falls_back_to_the_reply`.
    assert!(!restart_ack_delivered(Some(&result(false, Some("Timed out"), true))));
    assert!(!restart_ack_delivered(Some(&result(
        false,
        Some("httpx.ConnectTimeout: timed out"),
        false
    ))));
    assert!(!restart_ack_delivered(Some(&result(false, Some("ConnectionError"), false))));
}

#[test]
fn failed_send_or_expired_wait_falls_back() {
    // Any adapter exception or `wait_for` expiry returns False upstream.
    assert!(!restart_ack_delivered(None));
    assert!(!restart_ack_delivered(Some(&result(false, None, false))));
    assert!(!restart_ack_delivered(Some(&result(false, Some("Forbidden"), false))));
}
