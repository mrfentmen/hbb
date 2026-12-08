//! Parity oracles for completion-notice awaiting,
//! mirroring `agent/completion_notices/awaiting.py` @ `a6d60ed`
//! (via the `tools/process_registry_awaiting.py` shim).
//!
//! Upstream oracles: `tests/tools/test_async_delegation_orphan_sweep.py`
//! (`take_ready`/`release` hold pairing), `tests/tui_gateway/
//! test_detached_process_notify_keepalive.py` (dequeue-then-route keeps the
//! session protected; protection ends when routing returns),
//! `tests/tui_gateway/test_unowned_notification_retention.py` (shutdown drain
//! hands back what it could not route), and the pruning-half of
//! `tests/tools/test_process_registry.py` (`retained_for_delivery`).
//!
//! Evidence tier: unit. Command: cargo test -p hermes-tools --test parity_process_registry_awaiting

use hermes_tools::process_registry_awaiting::{
    awaits_notification, notifies, partition_mine, retained_for_delivery, InFlightHolds,
    ProcessView,
};

fn owners(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

#[test]
fn empty_owner_list_never_awaits() {
    let holds = InFlightHolds::new();
    let live = ProcessView::live("owner", true);
    assert!(!awaits_notification(&[live], &["owner"], &holds, &[]));
    assert!(!awaits_notification(&[], &[], &holds, &[""]));
}

#[test]
fn running_notifying_process_awaits() {
    let holds = InFlightHolds::new();
    let live = ProcessView::live("owner", true);
    assert!(awaits_notification(&[live], &[], &holds, &["owner"]));
}

#[test]
fn running_process_without_notify_or_watch_does_not_await() {
    let holds = InFlightHolds::new();
    let quiet = ProcessView::live("owner", false);
    assert!(!notifies(&quiet));
    assert!(!awaits_notification(&[quiet], &[], &holds, &["owner"]));
}

#[test]
fn running_watched_process_awaits_until_watch_disabled() {
    let holds = InFlightHolds::new();
    let mut watched = ProcessView::live("owner", false);
    watched.has_watch_patterns = true;
    assert!(notifies(&watched));
    assert!(awaits_notification(&[watched], &[], &holds, &["owner"]));
    watched.watch_disabled = true;
    assert!(!notifies(&watched));
    assert!(!awaits_notification(&[watched], &[], &holds, &["owner"]));
}

#[test]
fn other_owners_process_does_not_await() {
    let holds = InFlightHolds::new();
    let live = ProcessView::live("other", true);
    assert!(!awaits_notification(&[live], &[], &holds, &["owner"]));
}

#[test]
fn exited_unpublished_notify_entry_awaits() {
    let holds = InFlightHolds::new();
    let mut done = ProcessView::live("owner", true);
    done.running = false;
    done.exited = true;
    assert!(awaits_notification(&[done.clone()], &[], &holds, &["owner"]));
    // Published: ordinary history again.
    done.completion_published = true;
    assert!(!awaits_notification(&[done], &[], &holds, &["owner"]));
}

#[test]
fn exited_watch_only_entry_awaits_nothing() {
    // State 2 checks notify_on_complete only: a watch-only exit publishes no
    // completion event, so there is no notice on its way.
    let holds = InFlightHolds::new();
    let mut done = ProcessView::live("owner", false);
    done.running = false;
    done.exited = true;
    done.has_watch_patterns = true;
    assert!(!awaits_notification(&[done], &[], &holds, &["owner"]));
}

#[test]
fn queued_event_for_owner_awaits() {
    let holds = InFlightHolds::new();
    assert!(awaits_notification(&[], &["owner"], &holds, &["owner"]));
    assert!(!awaits_notification(&[], &["other"], &holds, &["owner"]));
}

#[test]
fn in_flight_hold_protects_until_routing_returns() {
    // Mirrors the keepalive oracle: dequeued-but-unrouted keeps the session
    // protected; protection ends only when routing returns (release).
    let holds = InFlightHolds::new();
    holds.take(owners(&["owner"]));
    assert!(awaits_notification(&[], &[], &holds, &["owner"]));
    holds.release(owners(&["owner"]));
    assert!(!awaits_notification(&[], &[], &holds, &["owner"]));
}

#[test]
fn hold_counts_pair_take_with_release() {
    let holds = InFlightHolds::new();
    holds.take(owners(&["owner", "owner"]));
    holds.release(owners(&["owner"]));
    assert!(holds.is_held("owner"));
    holds.release(owners(&["owner"]));
    assert!(!holds.is_held("owner"));
    // Empty owner ids never create holds; releasing nothing is a no-op.
    holds.take(owners(&[""]));
    holds.release(owners(&[""]));
    assert!(!holds.is_held(""));
}

#[test]
fn retained_for_delivery_keeps_unpublished_finish() {
    // Mirrors the pruning oracle: an exit recorded before publication is the
    // only record that a notice is coming, so it survives pruning; once
    // published it is ordinary history, and an unclaimed entry retains nothing.
    assert!(retained_for_delivery(true, false));
    assert!(!retained_for_delivery(true, true));
    assert!(!retained_for_delivery(false, false));
}

#[test]
fn drain_partition_hands_back_foreign_events() {
    // Mirrors the shutdown-drain oracle: foreign events go back on the shared
    // queue, owned events route.
    let (mine, foreign) = partition_mine(vec!["a-owner", "b-other"], |e: &&str| {
        e.ends_with("owner")
    });
    assert_eq!(mine, vec!["a-owner"]);
    assert_eq!(foreign, vec!["b-other"]);
}
