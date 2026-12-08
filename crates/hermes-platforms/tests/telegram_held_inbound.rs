//! Parity tests for `plugins/platforms/telegram/telegram_held_inbound` @ `a6d60ed`.
//!
//! Upstream-derived assertions:
//! - `tests/gateway/test_telegram_held_inbound_order.py`: an update held after the delivery fence
//!   replays behind the earlier buffered batch of every text/photo/album combination; teardown
//!   salvage keeps arrival order; an interrupted drain keeps its remainder ahead of a newer update;
//!   a replacement replays the old adapter's buffered batch before the old teardown finishes.
//! - `tests/gateway/test_telegram_text_batching.py`: PTB-acked events are held (never dropped),
//!   deduped by identity, capped by evicting the oldest, and drained after reconnect; a disconnect
//!   or dispatch failure mid-drain re-holds the remainder; permanent fatal discards; a connected
//!   hold schedules its own drain.
//!
//! Checks deferred to CI (agent execution disabled per RULES §0.1).

use hermes_platforms::telegram_held_inbound::{
    DispatchOutcome, HeldEvent, TelegramHeldInbound, HELD_INBOUND_MAX,
};

#[derive(Debug, Clone, Copy)]
enum BufferKind {
    Text,
    Photo,
    Album,
}

fn buffer(adapter: &TelegramHeldInbound, kind: BufferKind, mut event: HeldEvent) {
    adapter.note_arrival(&mut event);
    match kind {
        BufferKind::Text => adapter.buffer_text("k", event),
        BufferKind::Photo => adapter.buffer_photo("k", event),
        BufferKind::Album => adapter.buffer_album("k", event),
    }
}

fn hold_after_fence(adapter: &TelegramHeldInbound, mut event: HeldEvent) {
    adapter.note_arrival(&mut event);
    adapter.hold(event, "late", true);
}

// PARITY: tests/gateway/test_telegram_held_inbound_order.py::
// test_update_held_after_the_fence_replays_after_the_earlier_buffered_one @ a6d60ed
#[test]
fn held_after_the_fence_replays_after_each_earlier_batch_kind() {
    let kinds = [BufferKind::Text, BufferKind::Photo, BufferKind::Album];
    for first in kinds {
        for late in kinds {
            let adapter = TelegramHeldInbound::new("old");
            buffer(&adapter, first, HeldEvent::new("earlier"));
            adapter.mark_disconnected();
            hold_after_fence(&adapter, HeldEvent::new("later"));
            adapter.salvage_buffered_inbound();

            assert_eq!(adapter.held_texts(), ["earlier", "later"], "{first:?}/{late:?}");
        }
    }
}

// PARITY: tests/gateway/test_telegram_held_inbound_order.py::
// test_teardown_salvage_keeps_arrival_order_across_batch_kinds @ a6d60ed
#[test]
fn teardown_salvage_keeps_arrival_order_across_batch_kinds() {
    let adapter = TelegramHeldInbound::new("old");
    buffer(&adapter, BufferKind::Album, HeldEvent::new("first"));
    buffer(&adapter, BufferKind::Text, HeldEvent::new("second"));
    buffer(&adapter, BufferKind::Photo, HeldEvent::new("third"));
    adapter.mark_disconnected();
    adapter.salvage_buffered_inbound();

    assert_eq!(adapter.held_texts(), ["first", "second", "third"]);
    // Fenced salvage must not schedule a drain that would dispatch into the torn-down session.
    assert!(!adapter.has_pending_drain());
}

// PARITY: tests/gateway/test_telegram_held_inbound_order.py::
// test_interrupted_replay_keeps_its_remaining_updates_ahead_of_a_newer_one @ a6d60ed
#[test]
fn interrupted_replay_keeps_remaining_updates_ahead_of_a_newer_one() {
    let adapter = TelegramHeldInbound::new("old");
    adapter.mark_disconnected();
    for text in ["a", "b", "c"] {
        hold_after_fence(&adapter, HeldEvent::new(text));
    }

    let summary = adapter.drain_with(|event| {
        if event.text == "a" {
            adapter.mark_disconnected();
            hold_after_fence(&adapter, HeldEvent::new("d"));
        }
        DispatchOutcome::Delivered
    });

    assert_eq!(summary.delivered, ["a"]);
    assert_eq!(adapter.held_texts(), ["b", "c", "d"]);
    assert_eq!(summary.reheld, ["b", "c", "d"]);
    assert!(!summary.followup_scheduled);
}

// PARITY: tests/gateway/test_telegram_held_inbound_order.py::
// test_a_replacement_replays_the_old_adapters_buffered_batch_before_its_teardown_finishes @ a6d60ed
#[test]
fn replacement_replays_old_batch_before_its_teardown_finishes() {
    let old = TelegramHeldInbound::new("old");
    let new = TelegramHeldInbound::new("new");
    buffer(&old, BufferKind::Text, HeldEvent::new("earlier"));
    old.mark_disconnected(); // fenced; its teardown salvage has not run yet
    new.adopt_held_inbound(&old);

    assert_eq!(new.held_texts(), ["earlier"]);
    assert_eq!(new.state.borrow().held[0].transport_adapter.as_deref(), Some("new"));
    assert!(new.has_pending_drain());
    let first = new.drain_with(|_| DispatchOutcome::Delivered);
    assert_eq!(first.delivered, ["earlier"]);
    assert!(new.held_texts().is_empty());

    // The slow teardown finally salvages: the late batch is forwarded, never replayed by the old.
    buffer(&old, BufferKind::Text, HeldEvent::new("late-salvage"));
    old.salvage_buffered_inbound();
    assert!(old.held_texts().is_empty());
    assert!(old.update_accepted());
    assert_eq!(new.held_texts(), ["late-salvage"]);
    assert_eq!(new.state.borrow().held[0].transport_adapter.as_deref(), Some("new"));
    let second = new.drain_with(|_| DispatchOutcome::Delivered);
    assert_eq!(second.delivered, ["late-salvage"]);
    assert!(new.held_texts().is_empty());
}

// PARITY: tests/gateway/test_telegram_text_batching.py::
// test_late_enqueue_held_and_redispatched_on_reconnect @ a6d60ed
#[test]
fn acked_update_is_held_until_reconnect_then_dispatched_once() {
    let adapter = TelegramHeldInbound::new("old");
    adapter.mark_disconnected();
    hold_after_fence(&adapter, HeldEvent::new("should survive disconnect"));
    assert_eq!(adapter.held_texts(), ["should survive disconnect"]);
    assert!(!adapter.has_pending_drain());

    adapter.mark_connected();
    assert!(adapter.has_pending_drain());
    let summary = adapter.drain_with(|_| DispatchOutcome::Delivered);
    assert_eq!(summary.delivered, ["should survive disconnect"]);
    assert!(adapter.held_texts().is_empty());
}

// PARITY: tests/gateway/test_telegram_text_batching.py::
// test_hold_dedupes_same_event_object / test_held_queue_cap_drops_oldest @ a6d60ed
#[test]
fn hold_dedupes_by_identity_and_caps_by_evicting_the_oldest() {
    let adapter = TelegramHeldInbound::new("old");
    adapter.mark_disconnected();
    let event = HeldEvent::new("once");
    adapter.hold(event.clone(), "a", true);
    adapter.hold(event, "b", true);
    assert_eq!(adapter.held_texts(), ["once"]);

    adapter.set_max_held(2);
    hold_after_fence(&adapter, HeldEvent::new("second"));
    hold_after_fence(&adapter, HeldEvent::new("third"));
    assert_eq!(adapter.held_texts(), ["second", "third"]);
}

// PARITY: tests/gateway/test_telegram_text_batching.py::
// test_redispatch_aborts_cleanly_if_disconnect_returns @ a6d60ed
#[test]
fn a_returned_disconnect_reholds_the_unfinished_remainder() {
    let adapter = TelegramHeldInbound::new("old");
    for text in ["a", "b", "c"] {
        adapter.hold(HeldEvent::new(text), "late", true);
    }
    let summary = adapter.drain_with(|event| {
        if event.text == "a" {
            adapter.mark_disconnected();
        }
        DispatchOutcome::Delivered
    });

    assert_eq!(summary.delivered, ["a"]);
    assert_eq!(summary.reheld, ["b", "c"]);
    assert_eq!(adapter.held_texts(), ["b", "c"]);
    assert!(!summary.followup_scheduled);
}

// PARITY: tests/gateway/test_telegram_text_batching.py::
// test_non_retryable_fatal_discards_held_with_warning / test_retryable_fatal_preserves_held_for_reconnect_drain
// @ a6d60ed
#[test]
fn only_non_retryable_fatal_discards_the_queue() {
    let doomed = TelegramHeldInbound::new("old");
    doomed.hold(HeldEvent::new("doomed"), "late", true);
    doomed.mark_fatal(false);
    assert!(doomed.held_texts().is_empty());
    doomed.hold(HeldEvent::new("too-late"), "late", true);
    assert!(doomed.held_texts().is_empty());
    assert_eq!(doomed.drain_with(|_| DispatchOutcome::Delivered).discarded, 0);

    let retryable = TelegramHeldInbound::new("old");
    retryable.mark_disconnected();
    retryable.hold(HeldEvent::new("survives-network-fatal"), "late", true);
    retryable.mark_fatal(true);
    assert_eq!(retryable.held_texts(), ["survives-network-fatal"]);
    retryable.mark_connected();
    let summary = retryable.drain_with(|_| DispatchOutcome::Delivered);
    assert_eq!(summary.delivered, ["survives-network-fatal"]);
}

// PARITY: tests/gateway/test_telegram_text_batching.py::
// test_connected_hold_schedules_redispatch / test_redispatch_exception_reholds_current_and_remainder
// @ a6d60ed
#[test]
fn connected_holds_drain_and_a_poison_event_is_reheld_without_a_followup() {
    let orphan = TelegramHeldInbound::new("old");
    orphan.hold(HeldEvent::new("orphan-without-drain"), "text-flush-cancelled", true);
    assert!(orphan.has_pending_drain());
    let first = orphan.drain_with(|_| DispatchOutcome::Delivered);
    assert_eq!(first.delivered, ["orphan-without-drain"]);
    assert!(orphan.held_texts().is_empty());

    let poisoned = TelegramHeldInbound::new("old");
    poisoned.hold(HeldEvent::new("boom"), "late", true);
    poisoned.hold(HeldEvent::new("after"), "late", true);
    let second = poisoned.drain_with(|event| {
        if event.text == "boom" {
            DispatchOutcome::RetryableFailure
        } else {
            DispatchOutcome::Delivered
        }
    });
    assert!(second.delivered.is_empty());
    assert_eq!(second.reheld, ["boom", "after"]);
    assert_eq!(poisoned.held_texts(), ["boom", "after"]);
    assert!(!second.followup_scheduled);
    assert!(!poisoned.has_pending_drain());
}

// PARITY: tests/gateway/test_telegram_text_batching.py::test_redispatch_task_cancelled_on_teardown
// @ a6d60ed
#[test]
fn cancellation_reholds_the_in_flight_event_without_a_fenced_followup() {
    let adapter = TelegramHeldInbound::new("old");
    adapter.hold(HeldEvent::new("during-redispatch"), "late", true);
    adapter.mark_disconnected();
    let summary = adapter.drain_with(|_| DispatchOutcome::Cancelled);

    assert!(summary.cancelled);
    assert_eq!(summary.reheld, ["during-redispatch"]);
    assert_eq!(adapter.held_texts(), ["during-redispatch"]);
    assert!(!summary.followup_scheduled);
}

// PARITY: plugins/platforms/telegram/telegram_held_inbound.py::_insert_by_arrival @ a6d60ed
#[test]
fn stamped_events_insert_by_arrival_and_unstamped_events_keep_append_order() {
    let adapter = TelegramHeldInbound::new("old");
    let mut later = HeldEvent::new("later");
    adapter.note_arrival(&mut later);
    let mut earlier = HeldEvent::new("earlier");
    adapter.note_arrival(&mut earlier);

    adapter.hold(later, "late", true);
    adapter.hold(earlier, "salvage", true);
    adapter.hold(HeldEvent::new("unstamped"), "teardown", true);
    assert_eq!(adapter.held_texts(), ["earlier", "later", "unstamped"]);

    // A second note never restamps an event: a batch keeps its first update's arrival position.
    let mut stamped = HeldEvent::new("stamped");
    adapter.note_arrival(&mut stamped);
    let first = stamped.arrival;
    adapter.note_arrival(&mut stamped);
    assert_eq!(stamped.arrival, first);
}

// PARITY: plugins/platforms/telegram/telegram_held_inbound.py::stop_inbound @ a6d60ed
#[test]
fn stop_inbound_fences_polling_even_without_a_running_updater() {
    let adapter = TelegramHeldInbound::new("old");
    adapter.stop_inbound();
    {
        let state = adapter.state.borrow();
        assert!(state.polling_teardown_started);
        assert!(!state.polling_progress_accepting);
        assert_eq!(state.polling_generation, 1);
        assert!(!state.updater_stopped);
    }

    adapter.state.borrow_mut().updater_running = true;
    adapter.stop_inbound();
    {
        let state = adapter.state.borrow();
        assert_eq!(state.polling_generation, 2);
        assert!(state.updater_stopped);
    }

    adapter.state.borrow_mut().webhook_mode = true;
    adapter.stop_inbound();
    assert_eq!(adapter.state.borrow().polling_generation, 2);
}

#[test]
fn default_cap_matches_upstream_held_inbound_max() {
    let adapter = TelegramHeldInbound::new("old");
    assert_eq!(adapter.state.borrow().max_held, HELD_INBOUND_MAX);
    assert_eq!(HELD_INBOUND_MAX, 64);
    adapter.set_max_held(0);
    assert_eq!(adapter.state.borrow().max_held, HELD_INBOUND_MAX);
}
