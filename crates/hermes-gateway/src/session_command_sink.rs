//! Capture target for side effects of local `slash.exec` handlers.
//!
//! PARITY: `gateway/session_command_sink.py` @ a6d60ed (whole module).
//!
//! A messaging handler sends an ack line and may enqueue a next turn. A local
//! session has no transport or FIFO reader, so those side effects are recorded
//! in the sink and returned to the client as one `send` directive; the client
//! submits the turn with its own durable input id.
//!
//! Divergence: upstream uses a `ContextVar` (task-local, inherited by child
//! contexts). This port uses `thread_local!` storage because the crate has no
//! async task runtime yet; spawned threads start with no active sink, and the
//! handle is `!Send`, so a capture cannot be moved across threads.

use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    static ACTIVE_SINK: RefCell<Option<Rc<RefCell<CommandSink>>>> = RefCell::new(None);
}

/// What a command handler produced outside its return value.
///
/// PARITY: `CommandSink` (upstream lines 19-23).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CommandSink {
    pub notices: Vec<String>,
    pub prompt: Option<String>,
    pub display: Option<String>,
}

/// The sink installed in this context, if a command is executing.
///
/// PARITY: `active_sink` (upstream lines 26-27). Returns a clone of the handle
/// so callers can mutate the same sink the capture owns.
pub fn active_sink() -> Option<Rc<RefCell<CommandSink>>> {
    ACTIVE_SINK.with(|slot| slot.borrow().clone())
}

/// Guard for one capture. Dropping it restores the previously active sink,
/// including on unwind (the upstream `finally`).
pub struct Capture {
    sink: Rc<RefCell<CommandSink>>,
    previous: Option<Rc<RefCell<CommandSink>>>,
}

impl Capture {
    /// The sink this capture installed, for the caller that owns the guard.
    pub fn sink(&self) -> &Rc<RefCell<CommandSink>> {
        &self.sink
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        ACTIVE_SINK.with(|slot| {
            *slot.borrow_mut() = self.previous.take();
        });
    }
}

/// Install a fresh sink for the duration of the guard.
///
/// PARITY: `capture` (upstream lines 30-37).
pub fn capture() -> Capture {
    let sink = Rc::new(RefCell::new(CommandSink::default()));
    let previous = ACTIVE_SINK.with(|slot| slot.replace(Some(sink.clone())));
    Capture { sink, previous }
}
