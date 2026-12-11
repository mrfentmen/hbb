//! Human-wait accounting for the approval gate (per session).
//!
//! PARITY: `approval/human_wait.py` @ a6d60ed (160 LOC, ported 1:1).
//!
//! Tracks wall-clock time the agent spends verifiably blocked on a HUMAN
//! prompt (CLI approval prompt, gateway approval round-trip). The concurrent
//! tool batch deadline excludes this time so a slow human answer never times
//! a batch out — but ONLY this time. Measuring at the source (rather than
//! residency in the authorization gate, which is arbitrary code) keeps a
//! wedged pre_tool_call plugin or a dead approval client from growing the
//! exclusion 1:1 with wall clock and defeating the deadline entirely.
//! Keyed by session so one gateway session's pending approval cannot extend
//! a different session's batch deadline; state is process-global like the
//! rest of the approval state, bounded by [`HUMAN_WAIT_MAX_SESSIONS`].
//!
//! DOCUMENTED DIVERGENCES:
//! - Approval-timeout source: upstream reads `approvals.timeout` from the
//!   config cache (`approval.context._get_approval_timeout`). That context
//!   is not ported in this crate, so the timeout is a process-global seam
//!   defaulting to 300.0s ([`approval_timeout`],
//!   [`set_approval_timeout_override_for_test`]); the platform must wire the
//!   real config value. Clamp math is identical.
//! - Session-key source: upstream resolves contextvar → gateway session env
//!   → `os.environ`. Here an explicit key wins, then the test seam, then the
//!   `HERMES_SESSION_KEY` env var (non-empty), then `"default"`
//!   ([`resolve_session_key`]).
//! - Activity callback: upstream calls the thread-local
//!   `terminal_backends.environment` callback (no-op when absent). Here the
//!   hook is a process-global seam ([`set_activity_hook_for_test`]); unset
//!   means no-op, matching the minimal tool-only environment path.
//! - Table: `IndexMap` preserves upstream dict insertion order, so the
//!   idle-first eviction pass is identical by construction.
//! - Clock: `Instant` is monotonic like `time.monotonic`; saturating elapsed
//!   matches `max(0.0, now - started)`.
//! - Window: RAII [`HumanWaitGuard`] instead of `@contextmanager`; `Drop`
//!   runs the same close-side clamp. The ceiling is resolved BEFORE locking
//!   on both paths, exactly like upstream (the config read must never nest
//!   under the wait lock).

use std::sync::Mutex;
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use once_cell::sync::Lazy;

/// Margin added on top of `approvals.timeout` when clamping a window's
/// contribution (read-side AND close-side) and when bounding the
/// authorization gate's serialization-lock acquire. One constant so the
/// clamps can't drift apart.
///
/// PARITY: `HUMAN_WAIT_MARGIN_S` (upstream lines 32-35).
pub const HUMAN_WAIT_MARGIN_S: f64 = 60.0;

/// Platform-safe cap for any single wait (~1 year off-Windows; the DWORD-ms
/// `WaitForSingleObject` bound on Windows).
///
/// PARITY: `agent.deadline.MAX_SAFE_TIMEOUT_S` (upstream lines 55-64).
#[cfg(target_os = "windows")]
pub const MAX_SAFE_TIMEOUT_S: f64 = (0xFFFF_FFFFu64 - 1000) as f64 / 1000.0;
/// Platform-safe cap for any single wait (365 days off-Windows).
///
/// PARITY: `agent.deadline.MAX_SAFE_TIMEOUT_S` (upstream lines 55-64).
#[cfg(not(target_os = "windows"))]
pub const MAX_SAFE_TIMEOUT_S: f64 = 31_536_000.0;

/// Default `approvals.timeout`: gateway push notifications may not be seen
/// for minutes; 60s failed closed before Telegram taps landed.
///
/// PARITY: `_get_approval_timeout` default (upstream lines 327-337).
pub const DEFAULT_APPROVAL_TIMEOUT_S: f64 = 300.0;

/// Fallback session key when no key is bound.
///
/// PARITY: `get_current_session_key(default="default")` (upstream line 143).
pub const DEFAULT_SESSION_KEY: &str = "default";

/// Cap on tracked sessions; idle entries are evicted insertion-order-first.
///
/// PARITY: `_HUMAN_WAIT_MAX_SESSIONS` (upstream line 31).
pub const HUMAN_WAIT_MAX_SESSIONS: usize = 256;

struct HumanWaitState {
    pending: u64,
    window_started: Option<Instant>,
    completed_seconds: f64,
}

static HUMAN_WAIT_STATES: Lazy<Mutex<IndexMap<String, HumanWaitState>>> =
    Lazy::new(|| Mutex::new(IndexMap::new()));
static APPROVAL_TIMEOUT_OVERRIDE: Lazy<Mutex<Option<f64>>> = Lazy::new(|| Mutex::new(None));
static SESSION_KEY_OVERRIDE: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));
static ACTIVITY_HOOK: Lazy<Mutex<Option<ActivityHook>>> = Lazy::new(|| Mutex::new(None));

/// Reads `approvals.timeout` (default 300s), clamped to
/// [`MAX_SAFE_TIMEOUT_S`]: a larger value overflows `time_t` inside
/// `Thread.join` / `Lock.acquire` on macOS and crashed every parallel tool
/// batch; clamping at the single config-read site keeps every consumer
/// platform-safe at once.
///
/// PARITY: `approval.context._get_approval_timeout` (upstream lines 327-345).
pub fn approval_timeout() -> f64 {
    let raw = APPROVAL_TIMEOUT_OVERRIDE
        .lock()
        .unwrap()
        .unwrap_or(DEFAULT_APPROVAL_TIMEOUT_S);
    raw.min(MAX_SAFE_TIMEOUT_S)
}

/// Override the approval timeout (mirrors monkeypatching
/// `_get_approval_timeout`); `None` restores the 300s default.
pub fn set_approval_timeout_override_for_test(timeout: Option<f64>) {
    *APPROVAL_TIMEOUT_OVERRIDE.lock().unwrap() = timeout;
}

/// Max seconds a single window may contribute: `approvals.timeout` + margin.
/// Every legitimate human wait self-terminates at `approvals.timeout` (the
/// CLI prompt join and the gateway poll loop both enforce it), so a window
/// that overstays this ceiling is itself wedged and must not keep extending
/// a batch deadline. Never call while holding the wait lock — it reads the
/// config seam.
///
/// PARITY: `human_wait_ceiling` (upstream lines 38-50).
pub fn human_wait_ceiling() -> f64 {
    (approval_timeout() + HUMAN_WAIT_MARGIN_S).min(MAX_SAFE_TIMEOUT_S)
}

/// Seconds an open window contributes: elapsed, floored at 0, capped. Shared
/// by the close-time accrual and the open-window read so the two clamps stay
/// identical by construction.
///
/// PARITY: `_clamped_window_seconds` (upstream lines 53-57).
fn clamped_window_seconds(started: Instant, now: Instant, ceiling: f64) -> f64 {
    now.saturating_duration_since(started)
        .as_secs_f64()
        .min(ceiling)
}

/// Return the active session key: explicit key → test seam →
/// `HERMES_SESSION_KEY` env → `"default"`.
///
/// PARITY: `_resolve_key` + `get_current_session_key` (upstream lines 78-82, 143-148).
pub fn resolve_session_key(session_key: Option<&str>) -> String {
    if let Some(key) = session_key {
        return key.to_string();
    }
    if let Some(override_key) = SESSION_KEY_OVERRIDE.lock().unwrap().clone() {
        return override_key;
    }
    std::env::var("HERMES_SESSION_KEY")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_SESSION_KEY.to_string())
}

/// Override the default session key (mirrors monkeypatching
/// `get_current_session_key`); `None` restores env/default resolution.
pub fn set_session_key_override_for_test(key: Option<String>) {
    *SESSION_KEY_OVERRIDE.lock().unwrap() = key;
}

/// Mark the enclosed scope as time spent blocked on a human prompt. Wrap ONLY
/// code that is genuinely parked waiting for a user's answer (the CLI approval
/// prompt, the gateway approval poll loop). The concurrent tool batch deadline
/// excludes this time; wrapping anything else re-creates the hang where
/// arbitrary wedged code pushes the deadline out forever. Overlapping windows
/// for the same session coalesce (pending counter), so two serialized approval
/// prompts don't double-count the same wall clock.
///
/// PARITY: `human_wait_window` (upstream lines 98-131). See #79719.
pub fn human_wait_window(session_key: Option<&str>) -> HumanWaitGuard {
    let key = resolve_session_key(session_key);
    let now = Instant::now();
    {
        let mut states = HUMAN_WAIT_STATES.lock().unwrap();
        if !states.contains_key(&key) {
            for existing in states.keys().cloned().collect::<Vec<_>>() {
                if states.len() < HUMAN_WAIT_MAX_SESSIONS {
                    break;
                }
                // Entries with an open window are never evicted (that would
                // corrupt live accounting), so the cap is best-effort under
                // 256+ concurrently-pending sessions.
                if states.get(&existing).map(|s| s.pending == 0).unwrap_or(false) {
                    states.shift_remove(&existing);
                }
            }
            states.insert(
                key.clone(),
                HumanWaitState {
                    pending: 0,
                    window_started: None,
                    completed_seconds: 0.0,
                },
            );
        }
        let state = states.get_mut(&key).expect("just inserted");
        if state.pending == 0 {
            state.window_started = Some(now);
        }
        state.pending += 1;
    }
    HumanWaitGuard { key }
}

/// RAII handle for [`human_wait_window`]: dropping it accrues the window with
/// the close-side clamp.
pub struct HumanWaitGuard {
    key: String,
}

impl Drop for HumanWaitGuard {
    fn drop(&mut self) {
        // Clamp the accrual too: a window that overstayed the ceiling was
        // wedged — record at most the ceiling, not the whole overstay.
        // Resolved outside the lock: the config read must never nest under it.
        let now = Instant::now();
        let ceiling = human_wait_ceiling();
        let mut states = HUMAN_WAIT_STATES.lock().unwrap();
        if let Some(state) = states.get_mut(&self.key) {
            // Saturating: Drop runs exactly once per guard, so underflow is
            // misuse-only; never corrupt live accounting the way a negative
            // counter would.
            state.pending = state.pending.saturating_sub(1);
            if state.pending == 0 {
                if let Some(started) = state.window_started {
                    state.completed_seconds += clamped_window_seconds(started, now, ceiling);
                }
                state.window_started = None;
            }
        }
    }
}

/// Return total human-wait seconds recorded for the session: completed windows
/// plus the currently open one (if any). Monotonically non-decreasing for the
/// life of the process — except when an idle session's entry is evicted under
/// cap pressure, which can only shrink a consumer's baseline delta to zero
/// (the safe direction: the deadline fires sooner). Deadline consumers
/// snapshot a baseline at batch start and use the delta. Each window's
/// contribution is clamped to [`human_wait_ceiling`] (belt-and-braces for
/// #79719).
///
/// PARITY: `human_wait_seconds` (upstream lines 134-160).
pub fn human_wait_seconds(session_key: Option<&str>) -> f64 {
    let key = resolve_session_key(session_key);
    let now = Instant::now();
    // Resolve the clamp outside the lock: it reads the config seam, which
    // must never nest under the wait lock.
    let ceiling = human_wait_ceiling();
    let states = HUMAN_WAIT_STATES.lock().unwrap();
    match states.get(&key) {
        None => 0.0,
        Some(state) => {
            state.completed_seconds
                + state
                    .window_started
                    .map(|started| clamped_window_seconds(started, now, ceiling))
                    .unwrap_or(0.0)
        }
    }
}

/// Platform activity hook fired by [`ActivityHeartbeat::ping`]; mirrors the
/// `terminal_backends.environment` activity callback.
pub type ActivityHook = std::sync::Arc<dyn Fn(String) + Send + Sync>;

/// Install (or clear with `None`) the activity hook. Unset matches upstream's
/// minimal tool-only environments: the heartbeat is a no-op.
pub fn set_activity_hook_for_test(hook: Option<ActivityHook>) {
    *ACTIVITY_HOOK.lock().unwrap() = hook;
}

/// Pings the agent's inactivity tracker (at most every ~10s) while a human
/// wait is parked, so the gateway watchdog does not kill the agent while the
/// user is still answering. No-op when no activity hook is installed.
///
/// PARITY: `activity_heartbeat` (upstream lines 85-95).
pub struct ActivityHeartbeat {
    label: String,
    start: Instant,
    last_touch: Instant,
    interval_secs: f64,
}

/// Build an [`ActivityHeartbeat`] for `label`; see its docs.
pub fn activity_heartbeat(label: &str) -> ActivityHeartbeat {
    let now = Instant::now();
    ActivityHeartbeat {
        label: label.to_string(),
        start: now,
        last_touch: now,
        interval_secs: 10.0,
    }
}

impl ActivityHeartbeat {
    /// Fire the activity hook if due (at most every `interval_secs`,
    /// default 10s). Hook failures never propagate — upstream swallows all
    /// exceptions here.
    pub fn ping(&mut self) {
        let now = Instant::now();
        if now.saturating_duration_since(self.last_touch).as_secs_f64() < self.interval_secs {
            return;
        }
        self.last_touch = now;
        let elapsed = now.saturating_duration_since(self.start).as_secs();
        let message = format!("{} ({}s elapsed)", self.label, elapsed);
        if let Some(hook) = ACTIVITY_HOOK.lock().unwrap().clone() {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hook(message)));
        }
    }

    /// Backdate `last_touch` by `age_secs` (test seam for the ~10s throttle).
    pub fn rewind_for_test(&mut self, age_secs: f64) {
        self.last_touch = Instant::now() - Duration::from_secs_f64(age_secs.max(0.0));
    }
}

/// Drop all tracked sessions and reset every seam (timeout, session key,
/// activity hook). Test fixture helper mirroring the upstream autouse
/// fixture that clears `_human_wait_states`.
pub fn reset_for_test() {
    HUMAN_WAIT_STATES.lock().unwrap().clear();
    set_approval_timeout_override_for_test(None);
    set_session_key_override_for_test(None);
    set_activity_hook_for_test(None);
}

/// Sessions currently tracked (test seam for the eviction-cap assertion).
pub fn table_len_for_test() -> usize {
    HUMAN_WAIT_STATES.lock().unwrap().len()
}

/// Whether `session_key` has a tracked entry (test seam).
pub fn contains_for_test(session_key: &str) -> bool {
    HUMAN_WAIT_STATES.lock().unwrap().contains_key(session_key)
}

/// Open-window depth for `session_key` (test seam for the pending counter).
pub fn pending_for_test(session_key: &str) -> u64 {
    HUMAN_WAIT_STATES
        .lock()
        .unwrap()
        .get(session_key)
        .map(|state| state.pending)
        .unwrap_or(0)
}

/// Backdate the open window's start by `age_secs` (test seam mirroring
/// upstream tests that poke `state.window_started` to simulate a wedged
/// window). Returns false when no window is open.
pub fn rewind_window_for_test(session_key: &str, age_secs: f64) -> bool {
    let backdated = Instant::now() - Duration::from_secs_f64(age_secs.max(0.0));
    let mut states = HUMAN_WAIT_STATES.lock().unwrap();
    match states.get_mut(session_key).and_then(|state| {
        state.window_started.map(|_| {
            state.window_started = Some(backdated);
        })
    }) {
        Some(()) => true,
        None => false,
    }
}
