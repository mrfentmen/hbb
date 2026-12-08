//! Parity tests for `gateway/session_worker_spawn.py` @ a6d60ed.
//!
//! Mirrors upstream `tests/gateway/test_managed_spawn_cancellation.py`:
//! cancelling a threaded spawn must reap the child it eventually creates.

use std::io;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use hermes_gateway::session_worker_spawn::{acquire_process, Closeable};

struct TrackedChild {
    child: Child,
    closed: Sender<()>,
}

impl Closeable for TrackedChild {
    fn close(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = self.closed.send(());
    }
}

fn sleeping_child(closed: Sender<()>) -> io::Result<TrackedChild> {
    let child = Command::new("sleep")
        .arg("30")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(TrackedChild { child, closed })
}

#[test]
fn cancelled_spawn_reaps_late_child() {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (closed_tx, closed_rx) = mpsc::channel();

    let handoff = Arc::new(acquire_process(move || {
        entered_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        sleeping_child(closed_tx)
    }));

    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let for_cancel = Arc::clone(&handoff);
    let canceller = thread::spawn(move || for_cancel.cancel());
    assert!(canceller.join().unwrap(), "cancellation wins before publication");
    release_tx.send(()).unwrap();

    assert!(handoff.acquire().expect("spawn failed").is_none());
    closed_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("late child was not closed");
}

#[test]
fn acquired_child_is_owned_by_the_owner() {
    let (closed_tx, closed_rx) = mpsc::channel();
    let handoff = acquire_process(move || sleeping_child(closed_tx));

    let child = handoff
        .acquire()
        .expect("spawn failed")
        .expect("spawned child");
    assert!(!handoff.cancel(), "cancel after acquisition must be a no-op");
    assert!(closed_rx.try_recv().is_err());
    child.close();
    closed_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("close did not reap the child");
}

#[test]
fn dropping_handoff_cancels_a_spawn_still_in_flight() {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (closed_tx, closed_rx) = mpsc::channel();

    {
        let handoff = acquire_process(move || {
            entered_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            sleeping_child(closed_tx)
        });
        entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        drop(handoff);
    }
    release_tx.send(()).unwrap();

    closed_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("abandoned handoff did not close the late child");
}
