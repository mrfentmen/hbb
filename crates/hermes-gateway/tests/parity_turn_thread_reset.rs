//! Parity tests for `gateway/turn_thread_reset.py` @ a6d60ed, mirroring
//! `tests/gateway/test_turn_executor_reuse.py`: a parked worker must see none
//! of the previous turn's interrupt, sudo cache or thread-local state.

use std::sync::mpsc;
use std::thread;

use hermes_gateway::turn_thread_reset::{
    interrupt_state, is_interrupted, reset_reused_thread_state, set_interrupt, set_sudo_password,
    set_thread_local, sudo_password, thread_local_value, InterruptState, PER_TURN_THREAD_LOCALS,
};

const SLOT: &str = "tools.terminal_tool._callback_tls";

type Snapshot = (InterruptState, Option<String>, Option<String>);

fn snapshot() -> Snapshot {
    (
        interrupt_state(None),
        sudo_password(None),
        thread_local_value(SLOT),
    )
}

fn slot_name(module: &str, attr: &str) -> String {
    format!("{module}.{attr}")
}

#[test]
fn reset_drops_only_the_calling_threads_turn_state() {
    let (a_ready_tx, a_ready_rx) = mpsc::channel();
    let (b_ready_tx, b_ready_rx) = mpsc::channel();
    let (reset_tx, reset_rx) = mpsc::channel();
    let (a_done_tx, a_done_rx) = mpsc::channel();
    let (b_release_tx, b_release_rx) = mpsc::channel();
    let (b_done_tx, b_done_rx) = mpsc::channel();

    let worker_a = thread::spawn(move || {
        set_interrupt(true, None, Some("user pressed stop".to_owned()), true);
        set_thread_local(SLOT, "session-a approval callback".to_owned());
        set_sudo_password(None, Some("session-a sudo password".to_owned()));
        for &(module, attr) in PER_TURN_THREAD_LOCALS {
            set_thread_local(&slot_name(module, attr), "stale".to_owned());
        }
        a_ready_tx.send(thread::current().id()).unwrap();
        reset_rx.recv().unwrap();

        let before = snapshot();
        let interrupted = is_interrupted();
        reset_reused_thread_state();
        let after = snapshot();
        let leftovers: Vec<String> = PER_TURN_THREAD_LOCALS
            .iter()
            .map(|&(module, attr)| slot_name(module, attr))
            .filter(|slot| thread_local_value(slot).is_some())
            .collect();
        a_done_tx
            .send((before, interrupted, after, leftovers))
            .unwrap();
    });

    let worker_b = thread::spawn(move || {
        set_interrupt(true, None, Some("session-b stop".to_owned()), false);
        set_thread_local(SLOT, "session-b approval callback".to_owned());
        set_sudo_password(None, Some("session-b sudo password".to_owned()));
        let tid = thread::current().id();
        b_ready_tx.send(tid).unwrap();
        b_release_rx.recv().unwrap();
        b_done_tx.send((tid, snapshot())).unwrap();
        reset_reused_thread_state();
    });

    let a_tid = a_ready_rx.recv().unwrap();
    let b_tid = b_ready_rx.recv().unwrap();
    assert_ne!(a_tid, b_tid);
    assert_eq!(
        interrupt_state(Some(a_tid)),
        InterruptState {
            active: true,
            reason: Some("user pressed stop".to_owned()),
            pending_yield: true,
        }
    );

    reset_tx.send(()).unwrap();
    let (before, interrupted, after, leftovers) = a_done_rx.recv().unwrap();
    assert!(interrupted);
    assert_eq!(
        before,
        (
            InterruptState {
                active: true,
                reason: Some("user pressed stop".to_owned()),
                pending_yield: true,
            },
            Some("session-a sudo password".to_owned()),
            Some("session-a approval callback".to_owned()),
        )
    );
    assert_eq!(after, (InterruptState::default(), None, None));
    assert!(leftovers.is_empty(), "per-turn locals survived reset");

    b_release_tx.send(()).unwrap();
    let (b_after_tid, b_after) = b_done_rx.recv().unwrap();
    assert_eq!(b_after_tid, b_tid);
    assert_eq!(
        b_after,
        (
            InterruptState {
                active: true,
                reason: Some("session-b stop".to_owned()),
                pending_yield: false,
            },
            Some("session-b sudo password".to_owned()),
            Some("session-b approval callback".to_owned()),
        )
    );

    worker_a.join().unwrap();
    worker_b.join().unwrap();
}
