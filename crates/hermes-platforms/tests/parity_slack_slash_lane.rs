//! Parity oracles for `plugins/platforms/slack/adapter_slash_lane.py` @ a6d60ed.
//!
//! Mirrors the arrival-order contract exercised by
//! `tests/plugins/platforms/slack/test_slash_command_channel_prompt.py`
//! (`test_concurrent_slashes_reach_the_gateway_in_arrival_order`) and the
//! `release` cancellation note in the module docstring.
//!
//! Tier: behavior parity — reserve order, release gating, tail cleanup.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

use hermes_platforms::adapter_slash_lane::SlashHandoffLanes;

fn ready<F: Future + Unpin>(fut: &mut F) -> bool {
    let mut cx = Context::from_waker(Waker::noop());
    Pin::new(fut).poll(&mut cx).is_ready()
}

#[derive(Default)]
struct WakeCount(AtomicUsize);

impl Wake for WakeCount {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn same_session_slashes_hand_off_in_arrival_order() {
    let lanes = SlashHandoffLanes::new();

    let (ahead1, slot1) = lanes.reserve("C_OPS");
    assert!(ahead1.is_none(), "first slash has no slot ahead");
    let (ahead2, slot2) = lanes.reserve("C_OPS");
    // PARITY: adapter_slash_lane.py:21-23 @ a6d60ed — second slash sees the first tail.
    let mut ahead2 = ahead2.expect("second slash sees the first slot");
    assert!(!ready(&mut ahead2), "second slash waits before handoff");

    let (ahead_other, _other) = lanes.reserve("C_OTHER");
    assert!(ahead_other.is_none(), "a different session does not queue");

    // PARITY: adapter_slash_lane.py:33-38 @ a6d60ed — release opens the slot.
    lanes.release(Some("C_OPS"), None, Some(&slot1));
    assert!(ready(&mut ahead2), "second slash unblocks when first hands over");

    // A late repeat release must not drop the newer tail.
    lanes.release(Some("C_OPS"), None, Some(&slot1));
    assert!(!lanes.is_empty(), "second slash tail still reserved");

    lanes.release(Some("C_OPS"), Some(&slot1), Some(&slot2));
    assert!(lanes.is_empty(), "last slash clears the session tail");
}

#[test]
fn cancelled_middle_slash_keeps_later_one_behind_unfinished_work() {
    let lanes = SlashHandoffLanes::new();
    let (_, slot1) = lanes.reserve("C_OPS");
    let (ahead2, slot2) = lanes.reserve("C_OPS");
    let mut ahead2 = ahead2.expect("second slash waits on first");
    let (ahead3, slot3) = lanes.reserve("C_OPS");
    let mut ahead3 = ahead3.expect("third slash waits on second");

    // PARITY: adapter_slash_lane.py:25-31 @ a6d60ed — a cancelled slash still
    // defers its own slot until the slot ahead of it opens.
    lanes.release(Some("C_OPS"), Some(&slot1), Some(&slot2));
    assert!(!ready(&mut ahead2), "cancelled slash does not open early");
    assert!(!ready(&mut ahead3), "later slash stays behind unfinished work");
    assert!(!lanes.is_empty());

    lanes.release(Some("C_OPS"), None, Some(&slot1));
    assert!(ready(&mut ahead2));
    assert!(ready(&mut ahead3));
    assert!(!lanes.is_empty(), "third slash has not handed over yet");

    lanes.release(Some("C_OPS"), Some(&slot2), Some(&slot3));
    assert!(lanes.is_empty());
}

#[test]
fn opening_a_slot_wakes_its_waiter() {
    let lanes = SlashHandoffLanes::new();
    let (_, slot1) = lanes.reserve("C_OPS");
    let (ahead2, _) = lanes.reserve("C_OPS");
    let mut ahead2 = ahead2.expect("waiting on first slot");

    let count = Arc::new(WakeCount::default());
    let waker = Waker::from(count.clone());
    let mut cx = Context::from_waker(&waker);
    assert_eq!(
        Pin::new(&mut ahead2).poll(&mut cx),
        Poll::Pending,
        "slot stays pending before release"
    );

    lanes.release(Some("C_OPS"), None, Some(&slot1));
    assert_eq!(count.0.load(Ordering::SeqCst), 1, "waiter is woken once");
}
