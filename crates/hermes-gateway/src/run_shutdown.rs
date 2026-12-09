//! Stop/drain/restart accounting for `GatewayRunner`.
//!
//! PARITY: `gateway/run_shutdown.py` @ a6d60ed (2149 LOC, split out of
//! `gateway/run.py`). Upstream behavior tests:
//! `tests/gateway/test_restart_drain.py`, `tests/gateway/test_runtime_downgrade_exit.py`,
//! `tests/gateway/test_stuck_loop.py`, `tests/gateway/test_restart_wait_unreal_work.py`,
//! `tests/gateway/test_shutdown_settle_leash.py`, `tests/gateway/test_scale_to_zero.py`.
//!
//! LAYERING NOTE: the 2149-line upstream module is a `GatewayRunner` mixin whose
//! methods mutate that runner, its adapters, its session authority and its
//! asyncio tasks. This crate owns none of those, so the async orchestration
//! phases (`_stop_impl`, the `_stop_*` phases, the scale-to-zero watcher,
//! detached restart spawning) are not invented here. This module ports the
//! module's observable decisions and accounting: exit verdicts, notice
//! dedup keys and gating, send-result classification, watchdog leashes,
//! active-work arithmetic, restart-loop guard config, stuck-loop counters,
//! and the watchdog snapshot. The caller supplies the runner's counts and
//! callbacks; no stand-in runner is defined here.
//!
//! Divergences (RULES §2):
//! - Python raises `SystemExit` for an explicit exit code; [`ExitVerdict`]
//!   returns `Exit(code)` so the caller can raise at its process boundary.
//! - Log-only side effects (suppressed exception logging, INFO notices) are
//!   not reproduced; the decisions they accompany are.
//! - `_restart_watcher_env` / `_spawn_*_restart_command` resolve process env,
//!   directories and subprocess flags; the caller owns those seams.

use std::path::Path;

use serde_json::{Map, Value};

/// `gateway.restart.GATEWAY_SERVICE_RESTART_EXIT_CODE`.
pub const SERVICE_RESTART_EXIT_CODE: i32 = 75;

/// `gateway.restart_loop_guard` defaults.
pub const DEFAULT_MAX_RESTARTS: i64 = 3;
pub const DEFAULT_WINDOW_SECONDS: i64 = 60;
pub const DEFAULT_MAX_GAP_SECONDS: i64 = 300;

/// `gateway.run.GatewayRunner._STUCK_LOOP_THRESHOLD` / `_STUCK_LOOP_FILE`.
pub const STUCK_LOOP_THRESHOLD: i64 = 3;
pub const STUCK_LOOP_FILE: &str = ".restart_failure_counts";

/// The Windows detached restart watcher source (`_WINDOWS_RESTART_WATCHER`).
/// It waits for the gateway PID to exit, then spawns the restart command.
pub const WINDOWS_RESTART_WATCHER: &str = r#"import os, subprocess, sys, time
from hermes_cli._subprocess_compat import windows_detach_flags_without_breakaway
pid = int(sys.argv[1])
restart_after_s = float(sys.argv[2])
cmd = sys.argv[3:]
deadline = time.monotonic() + restart_after_s

def _alive(p):
    # On Windows, os.kill(pid, 0) is NOT a no-op — it maps to
    # GenerateConsoleCtrlEvent(0, pid) (bpo-14484). Use the
    # Win32 handle-based existence check instead.
    if os.name == 'nt':
        import ctypes
        k32 = ctypes.windll.kernel32
        k32.OpenProcess.restype = ctypes.c_void_p
        k32.WaitForSingleObject.restype = ctypes.c_uint
        k32.GetLastError.restype = ctypes.c_uint
        h = k32.OpenProcess(0x1000 | 0x100000, False, int(p))
        if not h:
            return k32.GetLastError() != 87
        try:
            return k32.WaitForSingleObject(h, 0) == 0x102
        finally:
            k32.CloseHandle(h)
    try:
        os.kill(int(p), 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    except OSError:
        return False

while time.monotonic() < deadline:
    if not _alive(pid):
        break
    time.sleep(0.2)
subprocess.Popen(
    cmd,
    stdout=subprocess.DEVNULL,
    stderr=subprocess.DEVNULL,
    creationflags=windows_detach_flags_without_breakaway(),
)"#;

/// The process verdict after a startup abort or normal shutdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitVerdict {
    /// Continue with the normal successful exit.
    Success,
    /// Exit with failure so the service manager revives the gateway.
    Failure,
    /// Raise this explicit exit code at the process boundary.
    Exit(i32),
}

/// Runner state read by [`resolve_gateway_exit_verdict`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExitState {
    pub should_exit_with_failure: bool,
    pub exit_reason: Option<String>,
    pub exit_code: Option<i32>,
    pub restart_requested: bool,
    pub restart_via_service: bool,
}

/// `_exit_with_failure_verdict` / `_resolve_gateway_exit_verdict`
/// (upstream lines 45-74).
pub fn resolve_gateway_exit_verdict(
    state: &ExitState,
    signal_initiated_shutdown: bool,
) -> ExitVerdict {
    if state.should_exit_with_failure {
        return ExitVerdict::Failure;
    }
    if let Some(code) = state.exit_code {
        return ExitVerdict::Exit(code);
    }
    if signal_initiated_shutdown && !state.restart_requested {
        return ExitVerdict::Failure;
    }
    if state.restart_via_service {
        return ExitVerdict::Exit(SERVICE_RESTART_EXIT_CODE);
    }
    ExitVerdict::Success
}

/// `_send_failed` (upstream line 145): only an explicit `success: false`.
pub fn send_failed(result: &Value) -> bool {
    result.get("success") == Some(&Value::Bool(false))
}

/// `_send_error` (upstream line 150): the adapter's error text, if any.
pub fn send_error(result: &Value) -> String {
    result
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("send returned success=False")
        .to_owned()
}

/// `gateway.delivery.looks_like_telegram_private_chat_id`: a positive integer
/// chat id names a user; group/channel ids are negative.
pub fn looks_like_telegram_private_chat_id(chat_id: &str) -> bool {
    chat_id.trim().parse::<i64>().is_ok_and(|id| id > 0)
}

/// `_notice_target_key` (upstream line 155).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NoticeTargetKey {
    pub platform: String,
    pub chat_id: String,
    pub thread_id: Option<String>,
}

pub fn notice_target_key(
    platform: &str,
    chat_id: &str,
    thread_id: Option<&str>,
) -> NoticeTargetKey {
    NoticeTargetKey {
        platform: platform.to_owned(),
        chat_id: chat_id.to_owned(),
        thread_id: thread_id.filter(|id| !id.is_empty()).map(str::to_owned),
    }
}

/// `_delivery_target_key` (upstream lines 158-169): profile-independent,
/// except Telegram private chats, which are per-bot conversations.
pub fn delivery_target_key(
    platform: &str,
    chat_id: &str,
    thread_id: Option<&str>,
    profile: Option<&str>,
) -> NoticeTargetKey {
    let platform = if profile.is_some_and(|p| p != "default")
        && platform == "telegram"
        && looks_like_telegram_private_chat_id(chat_id)
    {
        format!("{}:{platform}", profile.unwrap())
    } else {
        platform.to_owned()
    };
    notice_target_key(&platform, chat_id, thread_id)
}

/// `gateway.restart.resolve_launchd_capped_drain` (upstream dependency):
/// a non-positive budget applies no cap; otherwise clamp to
/// `budget - reserve`, never below zero.
fn capped(value: f64, budget: Option<f64>, reserve: f64) -> f64 {
    let Some(budget) = budget else {
        return value;
    };
    if budget <= 0.0 {
        return value;
    }
    value.min((budget - reserve).max(0.0))
}

/// `gateway.restart.effective_stop_drain_timeout` for a stop in progress.
pub fn effective_stop_drain_timeout(
    configured_drain: f64,
    stop_requested_by_signal: bool,
    launchd_exit_timeout_s: Option<f64>,
    cleanup_reserve_s: f64,
) -> f64 {
    if !stop_requested_by_signal {
        return configured_drain;
    }
    capped(configured_drain, launchd_exit_timeout_s, cleanup_reserve_s)
}

/// `gateway.restart.effective_stop_watchdog_delay`.
pub fn effective_stop_watchdog_delay(
    watchdog_delay: f64,
    stop_requested_by_signal: bool,
    launchd_exit_timeout_s: Option<f64>,
    dump_margin_s: f64,
) -> f64 {
    if !stop_requested_by_signal {
        return watchdog_delay;
    }
    capped(watchdog_delay, launchd_exit_timeout_s, dump_margin_s)
}

/// `_effective_watchdog_leash` (upstream lines 172-176): effective drain, the
/// supervisor-agnostic delay resolved from it, then the launchd clamp.
pub fn effective_watchdog_leash(
    configured_drain: f64,
    resolve_watchdog_delay: impl Fn(f64) -> f64,
    stop_requested_by_signal: bool,
    launchd_exit_timeout_s: Option<f64>,
    cleanup_reserve_s: f64,
    dump_margin_s: f64,
) -> f64 {
    let drain = effective_stop_drain_timeout(
        configured_drain,
        stop_requested_by_signal,
        launchd_exit_timeout_s,
        cleanup_reserve_s,
    );
    effective_stop_watchdog_delay(
        resolve_watchdog_delay(drain),
        stop_requested_by_signal,
        launchd_exit_timeout_s,
        dump_margin_s,
    )
}

/// `_active_async_delegation_count` (upstream lines 179-186): a failing
/// process-local probe counts as zero on the stop path.
pub fn active_async_delegation_count<E>(probe: impl FnOnce() -> Result<i64, E>) -> i64 {
    probe().unwrap_or(0)
}

/// `_restart_loop_guard_config` (upstream lines 380-399). A positive-only key
/// accepts any non-positive value as "disable the limit", matching upstream.
pub fn restart_loop_guard_config(section: Option<&Map<String, Value>>) -> (i64, i64, i64) {
    let int_or = |key: &str, default: i64, positive: bool| -> i64 {
        section
            .and_then(|section| section.get(key))
            .and_then(Value::as_i64)
            .filter(|value| *value > 0 || !positive)
            .unwrap_or(default)
    };
    (
        int_or("max_restarts", DEFAULT_MAX_RESTARTS, false),
        int_or("window_seconds", DEFAULT_WINDOW_SECONDS, true),
        int_or("max_gap_seconds", DEFAULT_MAX_GAP_SECONDS, true),
    )
}

/// `_read_json_counts` (upstream lines 1301-1307): the parsed counter map, or
/// `None` for a missing, unreadable or malformed file.
pub fn read_json_counts(path: &Path) -> Option<Map<String, Value>> {
    let text = std::fs::read_to_string(path).ok()?;
    let parsed: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    parsed.as_object().cloned()
}

/// The session keys whose persisted count reached the auto-suspend threshold
/// (upstream lines 1314-1339, before the session-store mutation).
pub fn stuck_loop_session_keys(counts: &Map<String, Value>, threshold: i64) -> Vec<String> {
    counts
        .iter()
        .filter(|(_, value)| {
            value
                .as_i64()
                .is_some_and(|count| count >= threshold)
                || value
                    .as_f64()
                    .is_some_and(|count| count >= threshold as f64)
        })
        .map(|(key, _)| key.clone())
        .collect()
}

/// `_active_work_count` (upstream lines 209-218): all agent work that must be
/// exposed and drained as one total. Counts are supplied by the caller.
pub fn active_work_count(
    running_agents: i64,
    managed_turns: i64,
    active_cron: i64,
    active_api: i64,
    deferred_workers: i64,
    async_delegations: i64,
) -> i64 {
    running_agents + managed_turns + active_cron + active_api + deferred_workers + async_delegations
}

/// `_awaitable_work_count` (upstream lines 1536-1556): the work a restart must
/// hold for, excluding wedged turns and restart-safe cron runs.
pub fn awaitable_work_count(
    non_cron: i64,
    wedged_chat: i64,
    async_delegations: i64,
    cron_awaitable: i64,
) -> i64 {
    (non_cron - wedged_chat).max(0) + async_delegations + cron_awaitable
}

/// `_notice_allowed` (upstream lines 918-928): a platform that opted out mutes
/// every shutdown notice.
pub fn notice_allowed(platform_restart_notification: bool) -> bool {
    platform_restart_notification
}

/// `_should_emit_long_running_notification` (upstream lines 1187-1206).
/// `session_agent_matches` is `None` when there is no session key to check.
pub fn should_emit_long_running_notification(
    agent_present: bool,
    executor_done: bool,
    draining: bool,
    restart_requested: bool,
    session_agent_matches: Option<bool>,
) -> bool {
    if !agent_present || executor_done || draining || restart_requested {
        return false;
    }
    session_agent_matches != Some(false)
}

/// `_StopContext` (upstream lines 192-207) threaded through the stop phases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopContext {
    pub deferred_count: i64,
    pub started_at: Option<f64>,
    pub timed_out: bool,
    pub drain_elapsed: f64,
    pub api_live: i64,
}

impl StopContext {
    /// Monotonic elapsed seconds, or `None` before the stop began.
    pub fn elapsed(&self, now: f64) -> Option<f64> {
        self.started_at.map(|started| now - started)
    }
}

/// Runner values read by [`shutdown_watchdog_snapshot`].
#[derive(Debug, Clone, PartialEq)]
pub struct WatchdogState {
    pub restart_requested: bool,
    pub draining: bool,
    pub running: bool,
    pub active_agents: i64,
    pub active_cron_jobs: i64,
    pub active_api_runs: i64,
    pub restart_drain_timeout: f64,
    pub launchd_exit_timeout_s: Option<f64>,
}

/// `_shutdown_watchdog_snapshot` (upstream lines 2072-2087): the state dumped
/// by the watchdog when teardown hangs.
pub fn shutdown_watchdog_snapshot(
    state: &WatchdogState,
    ctx: &StopContext,
    effective_drain: f64,
    watchdog_delay: f64,
    now: f64,
) -> Map<String, Value> {
    let mut snapshot = Map::new();
    snapshot.insert(
        "restart_requested".to_owned(),
        Value::Bool(state.restart_requested),
    );
    snapshot.insert("draining".to_owned(), Value::Bool(state.draining));
    snapshot.insert("running".to_owned(), Value::Bool(state.running));
    snapshot.insert("active_agents".to_owned(), json_number(state.active_agents));
    snapshot.insert(
        "active_cron_jobs".to_owned(),
        json_number(state.active_cron_jobs),
    );
    snapshot.insert(
        "active_api_runs".to_owned(),
        json_number(state.active_api_runs),
    );
    snapshot.insert(
        "active_deferred_agent_workers".to_owned(),
        json_number(ctx.deferred_count),
    );
    snapshot.insert(
        "restart_drain_timeout".to_owned(),
        json_float(state.restart_drain_timeout),
    );
    snapshot.insert(
        "effective_drain_timeout".to_owned(),
        json_float(effective_drain),
    );
    snapshot.insert(
        "launchd_exit_timeout_s".to_owned(),
        state.launchd_exit_timeout_s.map_or(Value::Null, json_float),
    );
    snapshot.insert("watchdog_delay_s".to_owned(), json_float(watchdog_delay));
    snapshot.insert(
        "phase_elapsed_s".to_owned(),
        ctx.elapsed(now).map_or(Value::Null, json_float),
    );
    snapshot
}

fn json_number(value: i64) -> Value {
    Value::Number(value.into())
}

fn json_float(value: f64) -> Value {
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}
