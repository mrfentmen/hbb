//! Parity tests for `gateway/session_local_close.py` @ a6d60ed.
//!
//! Upstream cases mirrored here:
//! - `tests/gateway/test_authority_listing_loop_turns.py::test_a_closed_unviewed_local_session_still_leaves_the_live_feed`
//! - `tests/gateway/test_refused_delete_read_detach.py::test_detaching_the_reads_subscription_after_a_refused_delete_restores_the_closed_row`
//!
//! The remaining cases pin the branches the batched listing feeds (detached,
//! history mount, malformed receipt, idle state) with injected facts.

use hermes_gateway::session_local_close::{
    closed_and_unviewed, closed_idle_unviewed, is_history_mount, LiveSession, LocalSessionFacts,
    IDLE,
};

fn live() -> LiveSession<'static> {
    LiveSession {
        subscribers: 0,
        detached: false,
        source: Some("tui"),
        route: "tui:main",
    }
}

fn facts<'a>(
    live: Option<LiveSession<'a>>,
    target: Option<&'a str>,
    ended_at: Option<f64>,
) -> LocalSessionFacts<'a> {
    LocalSessionFacts {
        live,
        execution_state: IDLE,
        local_target: target,
        target_ended_at: ended_at,
    }
}

#[test]
fn closed_idle_unviewed_needs_an_idle_unviewed_row_with_an_end_stamp() {
    let row = live();
    assert!(closed_idle_unviewed(Some(&row), IDLE, Some(1.0)));
    assert!(!closed_idle_unviewed(Some(&row), IDLE, None));
    assert!(!closed_idle_unviewed(None, IDLE, Some(1.0)));
    assert!(!closed_idle_unviewed(Some(&row), "running", Some(1.0)));
    assert!(!closed_idle_unviewed(Some(&row), "unknown", Some(1.0)));
}

#[test]
fn a_read_subscription_keeps_the_closed_row_live_until_it_detaches() {
    // Refused delete: the picker's `session.resume` left a viewer subscribed,
    // so the closed chat reappeared in the live section. A plain detach puts
    // it back as a closed, resumable row with its original end stamp.
    let mut read = live();
    read.subscribers = 1;
    assert!(!closed_idle_unviewed(Some(&read), IDLE, Some(1.0)));

    read.subscribers = 0;
    assert!(closed_idle_unviewed(Some(&read), IDLE, Some(1.0)));
}

#[test]
fn detached_and_history_mount_close_without_an_end_stamp() {
    let mut detached = live();
    detached.detached = true;
    assert!(closed_idle_unviewed(Some(&detached), IDLE, None));

    let mut history = live();
    history.source = None;
    history.route = "history:stored-1";
    assert!(is_history_mount(&history));
    assert!(closed_idle_unviewed(Some(&history), IDLE, None));

    // A history-prefixed route owned by a live source is an ordinary session:
    // without a receipt end stamp it stays live.
    history.source = Some("telegram");
    assert!(!is_history_mount(&history));
    assert!(!closed_idle_unviewed(Some(&history), IDLE, None));
}

#[test]
fn a_zero_end_stamp_counts_as_an_end() {
    // Python tests `target_ended_at is not None`, not truthiness.
    assert!(closed_idle_unviewed(Some(&live()), IDLE, Some(0.0)));
}

#[test]
fn closed_and_unviewed_keeps_the_batched_listing_rule() {
    // Upstream listing test: an ended local receipt target leaves the live
    // feed, an open one stays, a malformed receipt stays, missing row stays.
    let closed = facts(Some(live()), Some("target-closed"), Some(1.0));
    assert!(closed_and_unviewed(&closed));

    let open = facts(Some(live()), Some("target-open"), None);
    assert!(!closed_and_unviewed(&open));

    let malformed = facts(Some(live()), None, None);
    assert!(!closed_and_unviewed(&malformed));

    let missing_row = facts(Some(live()), Some("target-gone"), None);
    assert!(!closed_and_unviewed(&missing_row));
}

#[test]
fn closed_and_unviewed_refuses_a_falsy_receipt_target() {
    // `_local_target` returns None for a refused, non-local or malformed
    // receipt; an empty target is falsy in Python's `if target` too.
    let empty_target = facts(Some(live()), Some(""), Some(1.0));
    assert!(!closed_and_unviewed(&empty_target));

    let no_live = facts(None, Some("target"), Some(1.0));
    assert!(!closed_and_unviewed(&no_live));

    // Those gates do not erase a stored row's own verdict.
    let mut history = live();
    history.source = None;
    history.route = "history:stored-1";
    let stored = facts(Some(history), None, None);
    assert!(closed_and_unviewed(&stored));
}

#[test]
fn closed_and_unviewed_gates_on_the_handle_state() {
    let mut row = facts(Some(live()), Some("target"), Some(1.0));
    row.execution_state = "running";
    assert!(!closed_and_unviewed(&row));
    row.execution_state = IDLE;
    assert!(closed_and_unviewed(&row));

    let mut subscribed = live();
    subscribed.subscribers = 1;
    let watched = facts(Some(subscribed), Some("target"), Some(1.0));
    assert!(!closed_and_unviewed(&watched));
}
