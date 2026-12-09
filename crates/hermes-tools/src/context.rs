//! What a running tool call can ask Hermes, read from the thread or context it runs on.
//!
//! PARITY: `tools/context.py` @ a6d60ed (530 LOC, ported 1:1 observable behavior,
//! not line-for-line translation). Sections, in upstream order: interruption,
//! hosted scope, worker threads, coroutines, progress, call identity.
//!
//! Reuse (ponytail: no duplication):
//! * Interrupt bits live in [`crate::interrupt`] (the older `tools/interrupt.py`
//!   split); this module shares its `INTERRUPTED_THREADS` set so both entry
//!   points see the same state. Reasons, yield requests, and `acting_for` are
//!   owned here (upstream keeps all three under the one `_lock`).
//! * Worker-thread callback propagation lives in [`crate::thread_context`];
//!   it is re-exported here (vault/password-manager and plugin-whitelist
//!   slots arrive through that seam when those lanes land).
//! * Call identity lives in [`crate::calls::CallIds`]; it is re-exported here
//!   (upstream defines it at the bottom of `context.py`).
//!
//! DOCUMENTED DIVERGENCES (same names as upstream where one exists):
//! * Thread ids are `std::thread::ThreadId` (opaque, stable per thread), not
//!   Python int idents — same contract as `crate::interrupt`.
//! * `acting_for_tid` is a thread-local slot, not a `ContextVar`: set it with
//!   [`set_acting_for_tid`] around deadline-worker waits (upstream sets it in
//!   `terminal_tool.py` around `run_bounded_sync`); it clears on drop via
//!   [`ActingForGuard`].
//! * `run_if_not_interrupted` holds the shared interrupt-set lock across the
//!   check and the callback; the callback must not call any interrupt API
//!   (upstream documents the same restriction).
//! * `host_feature_enabled` returns `Result<bool, UnknownHostFeature>` instead
//!   of raising `KeyError` (same pattern as `fal_common` ports of
//!   `KeyError`/`TypeError`); `require_host_feature` returns
//!   `Result<(), HostedToolRefused>` instead of raising directly.
//! * The hosted-scope and run-elsewhere probes
//!   (`terminal_backends.hosted_scope`, `hermes_cli.profiles_run_elsewhere`,
//!   `hermes_constants.get_hermes_home`) are injectable hooks
//!   ([`set_hosted_probe`], [`set_home_elsewhere_probe`],
//!   [`set_run_elsewhere_message`]); default is a local install (never hosted,
//!   exactly like upstream with no scope bound).
//! * `run_async` has no Rust equivalent in this crate (no async runtime; same
//!   seam as the registry/calls docs: async tools adapt before registration).
//!   The only observable constant it owns — the 300 s caller timeout — is
//!   ported as [`RUN_ASYNC_TIMEOUT_SECS`].
//! * Progress throttling uses an injectable monotonic clock
//!   ([`set_progress_clock`], default `SystemTime`); tests pin it instead of
//!   monkeypatching `time.monotonic`.
//! * Callback failures in the progress reporter are swallowed with
//!   `log::debug!` (upstream catches `Exception` with a BLE001 comment).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::thread::ThreadId;

pub use crate::calls::CallIds;
pub use crate::thread_context::propagate_context_to_thread;

// --- Interruption ---

/// User-safe interrupt causes for the current thread (never the user's message text).
static INTERRUPT_REASONS: Mutex<HashMap<ThreadId, String>> = Mutex::new(HashMap::new());
/// Threads asked to yield a foreground command to the background instead of killing it.
static YIELD_THREADS: Mutex<HashSet<ThreadId>> = Mutex::new(HashSet::new());

thread_local! {
    /// Tool-worker tid a deadline worker acts for (upstream `acting_for_tid`).
    static ACTING_FOR_TID: RefCell<Option<ThreadId>> = const { RefCell::new(None) };
}

/// The tid this thread's deadline worker acts for, if any.
pub fn acting_for_tid() -> Option<ThreadId> {
    ACTING_FOR_TID.with(|s| s.borrow().clone())
}

/// Bind `acting_for_tid` for this thread (`None` clears it).
pub fn set_acting_for_tid(tid: Option<ThreadId>) {
    ACTING_FOR_TID.with(|s| *s.borrow_mut() = tid);
}

/// RAII guard restoring the previous `acting_for_tid` on drop.
pub struct ActingForGuard {
    prev: Option<ThreadId>,
}

impl Drop for ActingForGuard {
    fn drop(&mut self) {
        set_acting_for_tid(self.prev.clone());
    }
}

/// Bind `acting_for_tid` until the guard drops.
pub fn scoped_acting_for_tid(tid: Option<ThreadId>) -> ActingForGuard {
    let prev = acting_for_tid();
    set_acting_for_tid(tid);
    ActingForGuard { prev }
}

/// Set or clear the interrupt for `thread_id` (default: current thread); `reason`
/// is an optional user-safe cause. Clearing also drops a pending yield request.
pub fn set_interrupt(active: bool, thread_id: Option<ThreadId>, reason: Option<&str>) {
    let tid = thread_id.unwrap_or_else(|| std::thread::current().id());
    crate::interrupt::set_interrupt(active, Some(tid.clone()));
    let mut reasons = INTERRUPT_REASONS.lock().unwrap_or_else(|e| e.into_inner());
    if active {
        if let Some(r) = reason {
            reasons.insert(tid.clone(), r.to_string());
        } else {
            reasons.remove(&tid);
        }
    } else {
        reasons.remove(&tid);
        YIELD_THREADS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&tid);
    }
}

/// Whether the current thread is interrupted: its own bit or its deadline
/// worker's `acting_for` target bit.
pub fn is_interrupted() -> bool {
    is_thread_interrupted(Some(std::thread::current().id()))
        || acting_for_tid()
            .map(|tid| is_thread_interrupted(Some(tid)))
            .unwrap_or(false)
}

/// Whether `thread_id` has an interrupt bit set (`None` never is).
pub fn is_thread_interrupted(thread_id: Option<ThreadId>) -> bool {
    match thread_id {
        None => false,
        Some(tid) => crate::interrupt::INTERRUPTED_THREADS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&tid),
    }
}

/// Ask the tool running on `thread_id` to yield its foreground command to the
/// background registry instead of killing it.
pub fn request_yield(thread_id: ThreadId) {
    YIELD_THREADS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(thread_id);
}

/// Atomically take the pending yield for `thread_id`; true if one was pending.
pub fn consume_yield(thread_id: Option<ThreadId>) -> bool {
    match thread_id {
        None => false,
        Some(tid) => YIELD_THREADS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&tid),
    }
}

/// Run a state transition atomically with current-thread interruption.
/// Returns false without calling `callback` when the current thread is already
/// interrupted. The callback runs under the interrupt-set lock and must not
/// block or re-enter any interrupt API.
pub fn run_if_not_interrupted(callback: impl FnOnce()) -> bool {
    let tid = std::thread::current().id();
    let guard = crate::interrupt::INTERRUPTED_THREADS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if guard.contains(&tid) {
        return false;
    }
    callback();
    true
}

/// User-safe interrupt cause for the current thread, if known.
pub fn get_interrupt_reason() -> Option<String> {
    INTERRUPT_REASONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&std::thread::current().id())
        .cloned()
}

/// Clear any interrupt bit on the current thread: gives a user-approved command
/// a clean slate right before it spawns its child.
pub fn clear_current_thread_interrupt() {
    set_interrupt(false, None, None);
}

// --- Hosted scope ---

/// Tools whose every effect goes through the agent's own sandbox (see the
/// per-tool reasons in `tools/context.py`).
pub const HOSTED_TOOL_ALLOWLIST: [&str; 7] = [
    "terminal",
    "process_manage",
    "execute_code",
    "read_file",
    "write_file",
    "patch",
    "search_files",
];

/// Agent features that read or write this host's profile state, or run here.
pub const HOST_FEATURES: [&str; 21] = [
    "context_files",
    "subdirectory_hints",
    "context_references",
    "workspace_snapshot",
    "backend_probe",
    "builtin_memory",
    "session_recall",
    "background_review",
    "trajectory_export",
    "file_mutation_bookkeeping",
    "checkpoints",
    "media_processing",
    "skills",
    "skill_inline_shell",
    "cron_scripts",
    "shell_hooks",
    "tool_host_artifacts",
    "mcp_stdio",
    "media_delivery",
    "transcription",
    "delegation",
];

/// Host features that start a process from a command line in the profile's own files.
pub const RUNS_PROFILE_COMMANDS: [&str; 4] = [
    "skill_inline_shell",
    "cron_scripts",
    "shell_hooks",
    "mcp_stdio",
];

/// A hosted scope asked for something that would run or read on this host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedToolRefused(pub String);

impl std::fmt::Display for HostedToolRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for HostedToolRefused {}

/// Unknown host-feature name (`KeyError` upstream).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownHostFeature(pub String);

impl std::fmt::Display for UnknownHostFeature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unknown host feature {:?}", self.0)
    }
}

impl std::error::Error for UnknownHostFeature {}

type HostedProbe = fn() -> bool;
static HOSTED_PROBE: Mutex<Option<HostedProbe>> = Mutex::new(None);
type HomeElsewhereProbe = fn() -> bool;
static HOME_ELSEWHERE_PROBE: Mutex<Option<HomeElsewhereProbe>> = Mutex::new(None);
type RunElsewhereMessage = fn() -> Option<String>;
static RUN_ELSEWHERE_MESSAGE: Mutex<Option<RunElsewhereMessage>> = Mutex::new(None);

/// Wire the hosted-scope probe (owned by `terminal_backends.hosted_scope`).
/// `None` restores the default: local install, never hosted.
pub fn set_hosted_probe(probe: Option<HostedProbe>) {
    *HOSTED_PROBE.lock().unwrap_or_else(|e| e.into_inner()) = probe;
}

/// Wire the run-elsewhere probe (owned by `hermes_cli.profiles_run_elsewhere`).
pub fn set_home_elsewhere_probe(probe: Option<HomeElsewhereProbe>) {
    *HOME_ELSEWHERE_PROBE
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = probe;
}

/// Wire the run-elsewhere refusal message for the non-hosted path.
pub fn set_run_elsewhere_message(hook: Option<RunElsewhereMessage>) {
    *RUN_ELSEWHERE_MESSAGE
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = hook;
}

fn is_hosted() -> bool {
    let probe: Option<HostedProbe> = *HOSTED_PROBE.lock().unwrap_or_else(|e| e.into_inner());
    probe.map(|f| f()).unwrap_or(false)
}

fn home_runs_elsewhere() -> bool {
    let probe: Option<HomeElsewhereProbe> = *HOME_ELSEWHERE_PROBE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    probe.map(|f| f()).unwrap_or(false)
}

fn refusal_message(what: &str, why: &str) -> String {
    let mut tools: Vec<&str> = HOSTED_TOOL_ALLOWLIST.to_vec();
    tools.sort_unstable();
    format!(
        "{what} is not available to a hosted agent: {why}. A hosted agent's tools are {}, all run in its own sandbox.",
        tools.join(", ")
    )
}

/// Why a hosted scope may not run `tool_name`, or `None` (always `None`
/// outside a hosted scope, where the allowlist is not consulted).
pub fn hosted_tool_refusal(tool_name: &str) -> Option<String> {
    if !is_hosted() || HOSTED_TOOL_ALLOWLIST.contains(&tool_name) {
        return None;
    }
    Some(refusal_message(
        tool_name,
        "only tools that act solely through the agent's sandbox are enabled",
    ))
}

/// Whether `feature` may use this host's state now: never inside a hosted
/// scope; outside one always, except that a feature in
/// [`RUNS_PROFILE_COMMANDS`] is off while a plugin runs this process's profile
/// elsewhere.
pub fn host_feature_enabled(feature: &str) -> Result<bool, UnknownHostFeature> {
    if !HOST_FEATURES.contains(&feature) {
        return Err(UnknownHostFeature(feature.to_string()));
    }
    Ok(!is_hosted() && !(RUNS_PROFILE_COMMANDS.contains(&feature) && home_runs_elsewhere()))
}

/// [`host_feature_enabled`] as a message for `what`: the refusal in a hosted
/// scope, the run-elsewhere message for a profile a plugin runs elsewhere,
/// else `None`.
pub fn host_feature_refusal(
    feature: &str,
    what: &str,
) -> Result<Option<String>, UnknownHostFeature> {
    if host_feature_enabled(feature)? {
        return Ok(None);
    }
    if !is_hosted() {
        let hook: Option<RunElsewhereMessage> = *RUN_ELSEWHERE_MESSAGE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(message) = hook.and_then(|f| f()) {
            return Ok(Some(message));
        }
    }
    Ok(Some(refusal_message(
        what,
        &format!("it uses this host's {}", feature.replace('_', " ")),
    )))
}

/// Return `Err(HostedToolRefused)` when `feature` is off (a hosted scope); a
/// no-op otherwise.
pub fn require_host_feature(feature: &str, what: &str) -> Result<(), HostedToolRefused> {
    let refusal = host_feature_refusal(feature, what)
        .unwrap_or_else(|_| Some(format!("unknown host feature {feature:?}")));
    match refusal {
        Some(message) => Err(HostedToolRefused(message)),
        None => Ok(()),
    }
}

// --- Coroutines ---

/// Caller-side timeout (seconds) for the running-loop fallback in `run_async`.
pub const RUN_ASYNC_TIMEOUT_SECS: u64 = 300;

// --- Progress ---

/// Event name every viewer surface publishes (`tool.progress`).
pub const TOOL_PROGRESS_EVENT: &str = "tool.progress";
/// Minimum seconds between emissions for one call (first and final always pass).
pub const MIN_PROGRESS_INTERVAL_SECS: f64 = 0.5;

/// One `tool.progress` emission: upstream calls the agent callback as
/// `(event, tool_name, message, None, tool_call_id=, progress=, total=,
/// percent=)`; the struct carries the same fields.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgressEvent {
    pub tool_name: String,
    pub tool_call_id: String,
    pub message: Option<String>,
    pub progress: f64,
    pub total: Option<f64>,
    pub percent: Option<f64>,
}

/// Sink for [`ProgressEvent`]s (the agent's `tool_progress_callback` relay).
pub type ProgressCallback =
    std::sync::Arc<dyn Fn(ProgressEvent) + Send + Sync>;

type ProgressClock = fn() -> f64;
static PROGRESS_CLOCK: Mutex<Option<ProgressClock>> = Mutex::new(None);

/// Pin the monotonic clock (seconds) for deterministic throttle tests.
/// `None` restores `SystemTime`.
pub fn set_progress_clock(clock: Option<ProgressClock>) {
    *PROGRESS_CLOCK.lock().unwrap_or_else(|e| e.into_inner()) = clock;
}

fn now_monotonic_secs() -> f64 {
    let hook: Option<ProgressClock> = *PROGRESS_CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    match hook {
        Some(f) => f(),
        None => std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0),
    }
}

struct ReporterInner {
    callback: ProgressCallback,
    tool_name: String,
    tool_call_id: String,
    last: Mutex<f64>,
}

/// The running call's throttled reporter (upstream `ProgressReporter`).
#[derive(Clone)]
pub struct ProgressReporter {
    inner: std::sync::Arc<ReporterInner>,
}

impl ProgressReporter {
    fn new(callback: ProgressCallback, tool_name: &str, tool_call_id: &str) -> Self {
        Self {
            inner: std::sync::Arc::new(ReporterInner {
                callback,
                tool_name: tool_name.to_string(),
                tool_call_id: tool_call_id.to_string(),
                last: Mutex::new(0.0),
            }),
        }
    }

    /// Emit a progress update unless throttled: the first update and the one
    /// reaching `total` always pass; the rest pass at most every 0.5 s.
    pub fn report(&self, progress: f64, total: Option<f64>, message: Option<&str>) {
        let done = total.map(|t| t > 0.0 && progress >= t).unwrap_or(false);
        let now = now_monotonic_secs();
        {
            let mut last = self.inner.last.lock().unwrap_or_else(|e| e.into_inner());
            if *last != 0.0 && !done && now - *last < MIN_PROGRESS_INTERVAL_SECS {
                return;
            }
            *last = now;
        }
        let percent = total.map(|t| {
            if t > 0.0 {
                ((progress / t).clamp(0.0, 1.0) * 100.0).round()
            } else {
                0.0
            }
        });
        let event = ProgressEvent {
            tool_name: self.inner.tool_name.clone(),
            tool_call_id: self.inner.tool_call_id.clone(),
            message: message.map(|s| s.to_string()),
            progress,
            total,
            percent,
        };
        let callback = self.inner.callback.clone();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(event)))
            .map_err(|_| log::debug!("tool.progress callback failed for {}", self.inner.tool_name));
    }
}

thread_local! {
    static CURRENT_REPORTER: RefCell<Option<ProgressReporter>> = const { RefCell::new(None) };
}

/// The running call's reporter, or `None` outside a dispatched tool call.
pub fn current_tool_progress() -> Option<ProgressReporter> {
    CURRENT_REPORTER.with(|s| s.borrow().clone())
}

/// RAII guard restoring the previous progress binding on drop.
pub struct ProgressGuard {
    prev: Option<ProgressReporter>,
}

impl Drop for ProgressGuard {
    fn drop(&mut self) {
        CURRENT_REPORTER.with(|s| *s.borrow_mut() = self.prev.clone());
    }
}

/// Bind this call's relay for the guard's lifetime (no-op when the agent has
/// no progress callback).
pub fn bound_tool_progress(
    callback: Option<ProgressCallback>,
    tool_name: &str,
    tool_call_id: &str,
) -> ProgressGuard {
    let prev = CURRENT_REPORTER.with(|s| s.borrow().clone());
    let next = callback.map(|cb| ProgressReporter::new(cb, tool_name, tool_call_id));
    CURRENT_REPORTER.with(|s| *s.borrow_mut() = next);
    ProgressGuard { prev }
}

/// The `tool.progress` wire payload every viewer surface publishes:
/// `percent` is 0-100 when the server sent a `total`, else `None`.
pub fn tool_progress_payload(
    name: Option<&str>,
    message: Option<&str>,
    tool_call_id: &str,
    progress: f64,
    total: Option<f64>,
    percent: Option<f64>,
) -> serde_json::Value {
    serde_json::json!({
        "tool_id": tool_call_id.to_string(),
        "name": name.unwrap_or("").to_string(),
        "progress": progress,
        "total": total,
        "percent": percent,
        "message": message.map(|s| s.to_string()).filter(|s| !s.is_empty()),
    })
}
