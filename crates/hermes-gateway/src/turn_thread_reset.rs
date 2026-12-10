//! Make a reused turn-executor thread look like a new one to its next item.
//!
//! PARITY: `gateway/turn_thread_reset.py` @ a6d60ed (50 LOC). Oracle:
//! `tests/gateway/test_turn_executor_reuse.py`.
//!
//! Turn code keys state by the running thread: the interrupt bit/reason/pending
//! yield, the thread-scoped sudo password cache, and per-turn thread-local
//! namespaces. A parked executor worker must drop all of it before it takes
//! another session's turn. Context variables need nothing here: every item
//! runs in a fresh context.
//!
//! Rust keeps the three state classes in one map keyed by `ThreadId`. The opaque
//! id replaces Python's integer ident (stable and unique per live thread, same
//! choice as `hermes_tools::interrupt`); string-keyed slots replace
//! `threading.local` namespaces. Observable behavior is unchanged: only the
//! calling thread's state is dropped.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::thread::{self, ThreadId};

/// Upstream `_PER_TURN_THREAD_LOCALS`: a new per-turn `threading.local` in turn
/// code belongs here. Entries are `(module, attribute)`.
pub const PER_TURN_THREAD_LOCALS: &[(&str, &str)] = &[
    ("tools.terminal_tool", "_callback_tls"),
    ("terminal_backends.environment", "_activity_callback_local"),
    ("agent.vault_backends.unlock", "_callback_tls"),
    ("agent.vault_backends.unlock", "_current_session_tls"),
    ("agent.auxiliary_client", "_aux_probe_state"),
    ("agent.auxiliary_client", "_aux_interrupt_protection"),
    ("agent.auxiliary_client", "_aux_progress"),
    ("agent.auxiliary_client", "_aux_dispatch"),
    ("agent.auxiliary_client", "_aux_provider_response"),
    ("agent.auxiliary_client", "_aux_stream_deadline"),
    ("agent.local_prompt_progress", "_reading"),
    ("hermes_cli.plugins", "_thread_tool_whitelist"),
    ("hermes_cli.observability.shared_metrics_events", "_compression_attempt"),
    ("hermes_logging", "_session_context"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InterruptState {
    pub active: bool,
    pub reason: Option<String>,
    pub pending_yield: bool,
}

#[derive(Clone, Debug, Default)]
struct ThreadState {
    interrupt: InterruptState,
    sudo_password: Option<String>,
    locals: HashMap<String, String>,
}

static THREAD_STATES: OnceLock<Mutex<HashMap<ThreadId, ThreadState>>> = OnceLock::new();

fn states() -> &'static Mutex<HashMap<ThreadId, ThreadState>> {
    THREAD_STATES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Set or clear the interrupt bit, reason and pending yield for `thread_id`
/// (`None` = calling thread). Clearing drops the reason and pending yield too.
pub fn set_interrupt(
    active: bool,
    thread_id: Option<ThreadId>,
    reason: Option<String>,
    pending_yield: bool,
) {
    let tid = thread_id.unwrap_or_else(|| thread::current().id());
    let mut states = states().lock().unwrap();
    let state = states.entry(tid).or_default();
    state.interrupt = InterruptState {
        active,
        reason: if active { reason } else { None },
        pending_yield: active && pending_yield,
    };
}

/// Interrupt state of `thread_id` (`None` = calling thread).
pub fn interrupt_state(thread_id: Option<ThreadId>) -> InterruptState {
    let tid = thread_id.unwrap_or_else(|| thread::current().id());
    states()
        .lock()
        .unwrap()
        .get(&tid)
        .map(|state| state.interrupt.clone())
        .unwrap_or_default()
}

/// Whether the calling thread has been interrupted.
pub fn is_interrupted() -> bool {
    interrupt_state(None).active
}

/// Insert or remove a thread-scoped sudo password (`None` thread = calling
/// thread). A `None` password removes the entry, like upstream's cache `pop`.
pub fn set_sudo_password(thread_id: Option<ThreadId>, password: Option<String>) -> Option<String> {
    let tid = thread_id.unwrap_or_else(|| thread::current().id());
    let mut states = states().lock().unwrap();
    match password {
        Some(password) => states
            .entry(tid)
            .or_default()
            .sudo_password
            .replace(password),
        None => states
            .get_mut(&tid)
            .and_then(|state| state.sudo_password.take()),
    }
}

/// Thread-scoped sudo password for `thread_id` (`None` = calling thread).
pub fn sudo_password(thread_id: Option<ThreadId>) -> Option<String> {
    let tid = thread_id.unwrap_or_else(|| thread::current().id());
    states()
        .lock()
        .unwrap()
        .get(&tid)
        .and_then(|state| state.sudo_password.clone())
}

/// Set a value in the calling thread's per-turn namespace.
pub fn set_thread_local(slot: &str, value: String) -> Option<String> {
    let tid = thread::current().id();
    let mut states = states().lock().unwrap();
    states
        .entry(tid)
        .or_default()
        .locals
        .insert(slot.to_owned(), value)
}

/// Read a value from the calling thread's per-turn namespace.
pub fn thread_local_value(slot: &str) -> Option<String> {
    let tid = thread::current().id();
    states()
        .lock()
        .unwrap()
        .get(&tid)
        .and_then(|state| state.locals.get(slot).cloned())
}

/// Drop the calling thread's turn-keyed state before the worker parks.
///
/// Call from the worker itself, between items. Other threads' state stays.
pub fn reset_reused_thread_state() {
    states().lock().unwrap().remove(&thread::current().id());
}
