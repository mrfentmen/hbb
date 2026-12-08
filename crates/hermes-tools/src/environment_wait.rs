//! Opt-in interrupt/poll tracing for process waits.
//!
//! PARITY: terminal_backends/environment_wait.py @ a6d60ed (75 LOC, ported).
//!
//! Mirrors `_WaitTrace`: every method is a no-op unless `enabled`. An
//! enabled trace logs one info-level line per wait event with iteration count,
//! elapsed monotonic time, activity-callback state and thread/pid identity. A
//! heartbeat fires at most once every 30 seconds and flags a callback that
//! disappeared during the wait.
//!
//! PARITY DIVERGENCES (documented):
//! - `logger` is not a parameter. The port uses `log::info!`, the crate's
//!   real info-level sink, instead of a supplied `logging.Logger`.
//! - Thread identity is `std::thread::ThreadId` (opaque, stable per thread)
//!   instead of Python's integer ident; `pid` is `Option<u32>` because not
//!   every process handle has a pid.
//! - Monotonic time and activity-callback presence are supplied by the caller
//!   as closures. `Instant::now` is monotonic like `time.monotonic`; the
//!   probe reports the wait-loop owner's real callback state. hermes-tools has
//!   no activity-callback registry yet, so the tracer never invents one.

use std::thread::ThreadId;
use std::time::{Duration, Instant};

use crate::interrupt::is_interrupted;

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);

/// Per-wait debug tracer. Every method is a no-op unless `enabled`.
pub struct WaitTrace {
    /// Poll count. The wait loop increments this once per poll, as upstream
    /// does with `trace.iterations += 1`.
    pub iterations: usize,
    pub enabled: bool,
    timeout_secs: u64,
    tid: ThreadId,
    pid: Option<u32>,
    start: Instant,
    last_heartbeat: Instant,
    cb_was_none: bool,
    now: Box<dyn Fn() -> Instant>,
    activity_cb_is_set: Box<dyn Fn() -> bool>,
}

impl WaitTrace {
    /// Build a tracer. `activity_cb_is_set` reports whether the wait-loop
    /// owner currently has an activity callback; `now` supplies monotonic
    /// time. Production callers pass their real closures.
    pub fn new(
        pid: Option<u32>,
        timeout_secs: u64,
        enabled: bool,
        activity_cb_is_set: impl Fn() -> bool + 'static,
        now: impl Fn() -> Instant + 'static,
    ) -> Self {
        let start = if enabled { now() } else { Instant::now() };
        let cb_was_none = if enabled {
            !activity_cb_is_set()
        } else {
            true
        };
        WaitTrace {
            iterations: 0,
            enabled,
            timeout_secs,
            tid: std::thread::current().id(),
            pid,
            start,
            last_heartbeat: start,
            cb_was_none,
            now: Box::new(now),
            activity_cb_is_set: Box::new(activity_cb_is_set),
        }
    }

    fn emit(&self, event: &str, detail: String) {
        log::info!(
            "[interrupt-debug] _wait_for_process {} tid={:?} pid={} {}",
            event,
            self.tid,
            pid_label(self.pid),
            detail
        );
    }

    fn elapsed(&self) -> f64 {
        (self.now)().duration_since(self.start).as_secs_f64()
    }

    /// Log loop entry: timeout, callback presence and initial interrupt state.
    pub fn enter(&self) {
        if !self.enabled {
            return;
        }
        let cb = if (self.activity_cb_is_set)() {
            "set"
        } else {
            "MISSING"
        };
        self.emit(
            "ENTER",
            format!(
                "timeout={}s activity_cb={} initial_interrupt={}",
                self.timeout_secs,
                cb,
                py_bool(is_interrupted())
            ),
        );
    }

    /// Log an interrupt hit before the process group is killed.
    pub fn interrupted(&self) {
        if !self.enabled {
            return;
        }
        self.emit(
            "INTERRUPT DETECTED",
            format!(
                "iter={} elapsed={:.1}s — killing process group",
                self.iterations,
                self.elapsed()
            ),
        );
    }

    /// Log the Hermes deadline expiring.
    pub fn timed_out(&self) {
        if !self.enabled {
            return;
        }
        self.emit(
            "TIMEOUT",
            format!("iter={} timeout={}s", self.iterations, self.timeout_secs),
        );
    }

    /// Prove the poll loop is alive, at most once per 30 seconds.
    pub fn heartbeat(&mut self) {
        if !self.enabled {
            return;
        }
        let now = (self.now)();
        if now.duration_since(self.last_heartbeat) < HEARTBEAT_INTERVAL {
            return;
        }
        let cb_set = (self.activity_cb_is_set)();
        let cb = if cb_set { "set" } else { "MISSING" };
        let lost = if !cb_set && !self.cb_was_none {
            " (LOST during run)"
        } else {
            ""
        };
        let elapsed = now.duration_since(self.start).as_secs_f64();
        self.emit(
            "HEARTBEAT",
            format!(
                "iter={} elapsed={:.0}s interrupt={} activity_cb={}{}",
                self.iterations,
                elapsed,
                py_bool(is_interrupted()),
                cb,
                lost
            ),
        );
        self.last_heartbeat = now;
        self.cb_was_none = !cb_set;
    }

    /// Log an exception exiting the poll loop before the group is killed.
    pub fn exception_exit(&self) {
        if !self.enabled {
            return;
        }
        self.emit(
            "EXCEPTION_EXIT",
            format!(
                "iter={} elapsed={:.1}s — killing subprocess group before re-raise",
                self.iterations,
                self.elapsed()
            ),
        );
    }

    /// Log natural process exit and its return code.
    pub fn natural_exit(&self, returncode: i32) {
        if !self.enabled {
            return;
        }
        self.emit(
            "EXIT (natural)",
            format!(
                "iter={} elapsed={:.1}s returncode={}",
                self.iterations,
                self.elapsed(),
                returncode
            ),
        );
    }
}

fn py_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

fn pid_label(pid: Option<u32>) -> String {
    match pid {
        Some(pid) => pid.to_string(),
        None => "None".to_string(),
    }
}
