//! Parity tests for `plugins/platforms/slack/adapter_socket_lifecycle.py`
//! @ a6d60ed.
//!
//! Oracle: `tests/gateway/test_slack_socket_reconnect_heal.py` —
//! `test_drain_stop_inbound_closes_socket_and_cannot_be_reconnected` and
//! `test_drain_stop_inbound_waits_out_an_in_flight_reconnect`.
//! Test doubles live here; production code has no fake task or handler.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

// `src/lib.rs` is shared with other port agents; include the source directly.
#[path = "../src/slack_socket_lifecycle.rs"]
mod lifecycle;

use lifecycle::{SocketLifecycle, SocketModeHandler, WatchdogTask, WATCHDOG_STOP_FAILURE};

type Events = Arc<Mutex<Vec<&'static str>>>;

#[derive(Default)]
struct WatchdogState {
    done: AtomicBool,
    cancelled: AtomicBool,
    joined: AtomicBool,
}

struct TestWatchdog {
    state: Arc<WatchdogState>,
    events: Events,
    outcome: Result<(), String>,
}

impl WatchdogTask for TestWatchdog {
    fn is_done(&self) -> bool {
        self.state.done.load(Ordering::SeqCst)
    }

    fn cancel(&self) {
        self.state.cancelled.store(true, Ordering::SeqCst);
        self.events.lock().expect("events").push("watchdog_cancel");
    }

    fn join(self) -> Result<(), String> {
        self.state.joined.store(true, Ordering::SeqCst);
        self.events.lock().expect("events").push("watchdog_join");
        self.outcome
    }
}

struct TestHandler {
    events: Events,
}

impl SocketModeHandler for TestHandler {
    fn stop_socket_mode_handler(&mut self) {
        self.events.lock().expect("events").push("handler_stop");
    }
}

fn pending_watchdog(events: &Events) -> TestWatchdog {
    TestWatchdog {
        state: Arc::new(WatchdogState::default()),
        events: events.clone(),
        outcome: Ok(()),
    }
}

fn wait_for(events: &Events, event: &'static str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if events.lock().expect("events").iter().any(|seen| *seen == event) {
            return;
        }
        thread::sleep(Duration::from_millis(1));
    }
    panic!("event {event} not observed");
}

#[test]
fn stop_inbound_cancels_watchdog_then_closes_inbound() {
    let events: Events = Arc::new(Mutex::new(Vec::new()));
    let watchdog = pending_watchdog(&events);
    let state = watchdog.state.clone();
    let lifecycle = SocketLifecycle::new(TestHandler {
        events: events.clone(),
    });
    *lifecycle.watchdog_task.lock().expect("watchdog slot") = Some(watchdog);

    let debug_line = lifecycle.stop_inbound();

    assert!(debug_line.is_none());
    assert!(!lifecycle.running.load(Ordering::SeqCst));
    assert!(lifecycle.watchdog_task.lock().expect("watchdog slot").is_none());
    assert!(state.cancelled.load(Ordering::SeqCst));
    assert!(state.joined.load(Ordering::SeqCst));
    assert_eq!(
        *events.lock().expect("events"),
        ["watchdog_cancel", "watchdog_join", "handler_stop"]
    );
}

#[test]
fn done_watchdog_is_dropped_without_cancellation() {
    let events: Events = Arc::new(Mutex::new(Vec::new()));
    let mut watchdog = pending_watchdog(&events);
    watchdog.state.done.store(true, Ordering::SeqCst);
    let state = watchdog.state.clone();
    let lifecycle = SocketLifecycle::new(TestHandler {
        events: events.clone(),
    });
    *lifecycle.watchdog_task.lock().expect("watchdog slot") = Some(watchdog);

    assert!(lifecycle.stop_inbound().is_none());
    assert!(!state.cancelled.load(Ordering::SeqCst));
    assert!(!state.joined.load(Ordering::SeqCst));
    assert_eq!(*events.lock().expect("events"), ["handler_stop"]);
    assert!(lifecycle.watchdog_task.lock().expect("watchdog slot").is_none());
}

#[test]
fn stop_inbound_without_watchdog_still_closes_inbound() {
    let events: Events = Arc::new(Mutex::new(Vec::new()));
    let lifecycle = SocketLifecycle::new(TestHandler {
        events: events.clone(),
    });

    assert!(lifecycle.stop_inbound().is_none());
    assert_eq!(*events.lock().expect("events"), ["handler_stop"]);
}

#[test]
fn watchdog_await_error_becomes_the_debug_line() {
    let events: Events = Arc::new(Mutex::new(Vec::new()));
    let mut watchdog = pending_watchdog(&events);
    watchdog.outcome = Err("watchdog exploded".to_string());
    let lifecycle = SocketLifecycle::new(TestHandler {
        events: events.clone(),
    });
    *lifecycle.watchdog_task.lock().expect("watchdog slot") = Some(watchdog);

    let debug_line = lifecycle.stop_inbound().expect("debug line");

    assert!(debug_line.contains(WATCHDOG_STOP_FAILURE));
    assert!(debug_line.contains("watchdog exploded"));
    assert_eq!(
        *events.lock().expect("events"),
        ["watchdog_cancel", "watchdog_join", "handler_stop"]
    );
}

#[test]
fn stop_inbound_waits_out_an_in_flight_reconnect() {
    let events: Events = Arc::new(Mutex::new(Vec::new()));
    let lifecycle = Arc::new(SocketLifecycle::new(TestHandler {
        events: events.clone(),
    }));
    *lifecycle.watchdog_task.lock().expect("watchdog slot") = Some(pending_watchdog(&events));

    let (held_tx, held_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let reconnect_lifecycle = lifecycle.clone();
    let reconnect = thread::spawn(move || {
        let _guard = reconnect_lifecycle.reconnect_lock.lock().expect("reconnect lock");
        held_tx.send(()).expect("signal held lock");
        release_rx.recv().expect("release lock");
    });
    held_rx.recv().expect("reconnect holds lock");

    let stop_lifecycle = lifecycle.clone();
    let stop = thread::spawn(move || stop_lifecycle.stop_inbound());
    wait_for(&events, "watchdog_join");
    assert!(!events.lock().expect("events").contains(&"handler_stop"));

    release_tx.send(()).expect("release reconnect");
    assert!(stop.join().expect("stop thread").is_none());
    reconnect.join().expect("reconnect thread");

    assert_eq!(
        *events.lock().expect("events"),
        ["watchdog_cancel", "watchdog_join", "handler_stop"]
    );
}
