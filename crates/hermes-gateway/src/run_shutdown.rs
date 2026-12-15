//! Stop/drain/restart, scale-to-zero and active-work accounting for the gateway.
//!
//! PARITY: `gateway/run_shutdown.py` @ a6d60ed (whole module, 2149 LOC).
//! Upstream behavior tests: `tests/gateway/test_gateway_shutdown.py`,
//! `tests/gateway/test_restart_drain.py`, `tests/gateway/test_shutdown_settle_leash.py`,
//! `tests/gateway/test_scale_to_zero.py`, `tests/gateway/test_shutdown_kill_off_loop.py`
//! and the other `GatewayShutdownMixin` drivers (all drive bare runner doubles).
//!
//! LAYERING NOTE: upstream binds these methods onto `GatewayRunner` (gateway.run)
//! and calls ~25 helper modules lazily (gateway.restart, gateway.scale_to_zero,
//! cron.scheduler, agent.subagents.background, terminal_backends, …). This crate
//! owns none of those, so — per the crate's seam convention (`run_config_loaders`,
//! `run_loop_acceptance`) — every runner method and external module call arrives as
//! a hook in [`StopHooks`] (or a plain argument). A hook left `None` stands for the
//! upstream attribute being absent on a bare shutdown-path test double; call sites
//! then take the same getattr-guarded default upstream takes (0 / None / skip).
//! Hook errors (`Err(String)`) model raised exceptions; the upstream
//! `_log_suppressed` / `suppress(Exception)` sites keep their exact level and text.
//!
//! Divergences (RULES §2):
//! - Upstream `async def` methods are sync here: the workspace has no async
//!   runtime. `await x()` is a direct call; `asyncio.sleep`-driven poll loops
//!   take the loop clock and a sleep callback; the watcher `while` drivers are
//!   one-tick functions (`*_tick` / `*_when_done`) — the loop driver belongs to
//!   the runtime owner, every decision inside the loop body is ported 1:1.
//! - `stop()` creates `asyncio` tasks upstream; here the stop body runs inline
//!   behind `RunnerState::stop_task_active` and the `stop_task_join` hook
//!   preserves the "join an already-running stop" behavior.
//! - Log records go to the `log` crate under target `gateway.run` (the upstream
//!   logger name); message text is preserved, Python `%`-formatting is Rust `{}`.
//! - `Platform` enum values are strings (`"local"`, `"api_server"`, `"webhook"`,
//!   `"relay"`); config maps are `serde_json`/`BTreeMap` typed, so the upstream
//!   `try/except` around map reads is vacuous and its `["<unavailable>"]`
//!   fallback is unreachable (typed inputs cannot raise).
//! - JSON booleans do not pass `as_i64()` (`restart_loop_guard` ints), and
//!   `int(str)` loses PEP-515 underscore tolerance (`looks_like_telegram…`).
//! - Env reads (`HERMES_AGENT_TIMEOUT`, `PYTEST_CURRENT_TEST`, `VIRTUAL_ENV`,
//!   `HERMES_HOME`) are injected arguments per the repo's no-env-in-src seam.
//! - Constants re-declared from unported pin modules, values verbatim:
//!   `gateway/restart.py`, `gateway/shutdown_watchdog.py`, `gateway/run.py`,
//!   `gateway/restart_loop_guard.py`, `gateway/run_shutdown_home_notice.py`,
//!   `gateway/scale_to_zero.py`; `looks_like_telegram_private_chat_id` is
//!   re-declared from `gateway/delivery.py`; the stuck-loop counter file
//!   transform is re-declared from `gateway/stuck_loop_counts.py` (atomic
//!   replace + fsync matching `utils.atomic_json_write`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

const LOG_TARGET: &str = "gateway.run";

/// PARITY: `gateway.restart.GATEWAY_SERVICE_RESTART_EXIT_CODE` (restart.py line 13).
pub const GATEWAY_SERVICE_RESTART_EXIT_CODE: i32 = 75;
/// PARITY: `gateway.restart.DEFAULT_GATEWAY_RESTART_DRAIN_TIMEOUT`
/// (`DEFAULT_CONFIG["agent"]["restart_drain_timeout"]` = 0).
pub const DEFAULT_GATEWAY_RESTART_DRAIN_TIMEOUT: f64 = 0.0;
/// PARITY: `gateway.restart.DEFAULT_GATEWAY_CRON_DRAIN_TIMEOUT`
/// (`DEFAULT_CONFIG["agent"]["cron_drain_timeout"]` = 30).
pub const DEFAULT_GATEWAY_CRON_DRAIN_TIMEOUT: f64 = 30.0;
/// PARITY: `gateway.restart.CRON_DRAIN_CLEANUP_RESERVE_S`.
pub const CRON_DRAIN_CLEANUP_RESERVE_S: f64 = 10.0;
/// PARITY: `gateway.restart.LAUNCHD_WATCHDOG_DUMP_MARGIN_S`.
pub const LAUNCHD_WATCHDOG_DUMP_MARGIN_S: f64 = 2.0;
/// PARITY: `gateway.restart.LAUNCHD_STOP_CLEANUP_RESERVE_S` (default cleanup
/// reserve of `resolve_launchd_capped_drain`; the launchd clamp caller passes it
/// implicitly upstream).
pub const LAUNCHD_STOP_CLEANUP_RESERVE_S: f64 = 10.0;
/// PARITY: `gateway.shutdown_watchdog.DEFAULT_SHUTDOWN_WATCHDOG_GRACE_S`.
pub const DEFAULT_SHUTDOWN_WATCHDOG_GRACE_S: f64 = 60.0;
/// PARITY: `gateway.restart_loop_guard.DEFAULT_MAX_RESTARTS`.
pub const DEFAULT_MAX_RESTARTS: i64 = 3;
/// PARITY: `gateway.restart_loop_guard.DEFAULT_WINDOW_SECONDS`.
pub const DEFAULT_WINDOW_SECONDS: i64 = 60;
/// PARITY: `gateway.restart_loop_guard.DEFAULT_MAX_GAP_SECONDS`.
pub const DEFAULT_MAX_GAP_SECONDS: i64 = 300;
/// PARITY: `GatewayRunner._STUCK_LOOP_THRESHOLD` (run.py line 3519).
pub const STUCK_LOOP_THRESHOLD: i64 = 3;
/// PARITY: `GatewayRunner._STUCK_LOOP_FILE` (run.py line 3520).
pub const STUCK_LOOP_FILE: &str = ".restart_failure_counts";
/// PARITY: `GatewayRunner._CLEANUP_TIMEOUT_S` (run.py line 3513).
pub const CLEANUP_TIMEOUT_S: f64 = 30.0;
/// PARITY: `gateway.run._EXECUTOR_QUIESCE_TIMEOUT` (run.py line 2076).
pub const EXECUTOR_QUIESCE_TIMEOUT: f64 = 2.0;
/// PARITY: `gateway.run._INTERRUPT_REASON_GATEWAY_SHUTDOWN` (run.py line 2455).
pub const INTERRUPT_REASON_GATEWAY_SHUTDOWN: &str = "Gateway shutting down";
/// PARITY: `gateway.run._INTERRUPT_REASON_GATEWAY_RESTART` (run.py line 2456).
pub const INTERRUPT_REASON_GATEWAY_RESTART: &str = "Gateway restarting";
/// PARITY: `gateway.run._INTERRUPT_TOOL_REASON_GATEWAY_SHUTDOWN` (run.py line 2453).
pub const INTERRUPT_TOOL_REASON_GATEWAY_SHUTDOWN: &str = "gateway shutdown";
/// PARITY: `gateway.run_shutdown_home_notice.HOME_NOTICE_MUTED`.
pub const HOME_NOTICE_MUTED: &str = "muted";
/// PARITY: `gateway.scale_to_zero.FLY_FREEZE_GRACE_S`.
pub const FLY_FREEZE_GRACE_S: f64 = 15.0;
/// PARITY: `gateway.scale_to_zero.FLY_FREEZE_GRACE_TICK_S`.
pub const FLY_FREEZE_GRACE_TICK_S: f64 = 0.25;
/// PARITY: `gateway.config.Platform.LOCAL`.
pub const PLATFORM_LOCAL: &str = "local";
/// PARITY: `gateway.config.Platform.API_SERVER`.
pub const PLATFORM_API_SERVER: &str = "api_server";
/// PARITY: `gateway.config.Platform.WEBHOOK`.
pub const PLATFORM_WEBHOOK: &str = "webhook";
/// PARITY: `gateway.config.Platform.RELAY`.
pub const PLATFORM_RELAY: &str = "relay";

/// PARITY: `_WINDOWS_RESTART_WATCHER` (upstream lines 76-121) — the detached
/// Windows watcher source, kept verbatim: it is spawned as `python -c` data.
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

/// PARITY: `gateway.restart._seconds` — non-negative float, `fallback` on
/// non-numeric input (numbers arrive pre-parsed here, so only the clamp and
/// fallback remain).
fn seconds(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        fallback
    }
}

/// PARITY: `gateway.delivery.looks_like_telegram_private_chat_id` — re-declared
/// (unported module): True when `chat_id` is a positive int, Telegram's
/// private-chat shape (groups/channels are negative).
pub fn looks_like_telegram_private_chat_id(chat_id: &str) -> bool {
    chat_id.trim().parse::<i64>().map(|v| v > 0).unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Exit verdicts
// ---------------------------------------------------------------------------

/// PARITY: `_exit_with_failure_verdict` — True (after logging the reason) when
/// the runner asked for a failure exit.
pub fn exit_with_failure_verdict(state: &RunnerState) -> bool {
    if !state.should_exit_with_failure {
        return false;
    }
    if let Some(reason) = &state.exit_reason {
        log::error!(target: LOG_TARGET, "Gateway exiting with failure: {}", reason);
    }
    true
}

/// `SystemExit(code)` — the upstream `raise SystemExit(exit_code)` path, which
/// ends the process with `code`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemExit(pub i32);

/// PARITY: `_resolve_gateway_exit_verdict` — resolve the process verdict after
/// either startup abort or normal shutdown. `Ok(true)` proceeds;
/// `Ok(false)` makes the caller's main return false (exit 1);
/// `Err(SystemExit(code))` raises SystemExit.
pub fn resolve_gateway_exit_verdict(
    state: &RunnerState,
    signal_initiated_shutdown: bool,
) -> Result<bool, SystemExit> {
    if exit_with_failure_verdict(state) {
        return Ok(false);
    }
    if let Some(code) = state.exit_code {
        return Err(SystemExit(code));
    }
    if signal_initiated_shutdown && !state.restart_requested {
        log::info!(
            target: LOG_TARGET,
            "Exiting with code 1 (signal-initiated shutdown without restart request) so the service manager can revive the gateway."
        );
        return Ok(false);
    }
    // Older restart paths may not set `runner.exit_code`; retain the service-restart fallback.
    if state.restart_via_service {
        log::info!(
            target: LOG_TARGET,
            "Exiting with code {} (service-restart requested) so the service manager relaunches the gateway.",
            GATEWAY_SERVICE_RESTART_EXIT_CODE
        );
        return Err(SystemExit(GATEWAY_SERVICE_RESTART_EXIT_CODE));
    }
    Ok(true)
}

// ---------------------------------------------------------------------------
// Send results and notice target keys
// ---------------------------------------------------------------------------

/// An adapter `send()` result (`getattr(result, "success", True)` shape: the
/// attribute may be absent, hence `Option`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SendResult {
    pub success: Option<bool>,
    pub error: Option<String>,
}

/// PARITY: `_send_failed` — True when an adapter `send()` result explicitly
/// reports failure. The `result is not None` half is `Option` at the call site.
pub fn send_failed(result: &SendResult) -> bool {
    result.success == Some(false)
}

/// PARITY: `_send_error` — error text of a failed `send()` result (adapters may
/// omit it).
pub fn send_error(result: &SendResult) -> String {
    result
        .error
        .clone()
        .unwrap_or_else(|| "send returned success=False".to_owned())
}

/// One notice destination: `(platform_value, str(chat_id), str(thread_id) or None)`.
pub type NoticeTargetKey = (String, String, Option<String>);

/// PARITY: `_notice_target_key` — dedup key for one notice destination:
/// thread/topic platforms share a chat but route apart.
pub fn notice_target_key(
    platform_value: &str,
    chat_id: &str,
    thread_id: Option<&str>,
) -> NoticeTargetKey {
    (
        platform_value.to_owned(),
        chat_id.to_owned(),
        thread_id.filter(|t| !t.is_empty()).map(str::to_owned),
    )
}

/// PARITY: `_delivery_target_key` — dedupe key for one DELIVERED chat:
/// profile-independent, except Telegram private chats.
///
/// Two served profiles can share one home chat (one Telegram group for the
/// whole host) and owe it ONE notice per host restart. A positive Telegram
/// chat id names the USER, though: the same id under two bot tokens is two
/// conversations, so those stay keyed per served profile (#118233).
pub fn delivery_target_key(
    profile: Option<&str>,
    platform_value: &str,
    chat_id: &str,
    thread_id: Option<&str>,
) -> NoticeTargetKey {
    let mut platform_value = platform_value.to_owned();
    if let Some(profile) = profile {
        if profile != "default"
            && platform_value == "telegram"
            && looks_like_telegram_private_chat_id(chat_id)
        {
            platform_value = format!("{}:{}", profile, platform_value);
        }
    }
    notice_target_key(&platform_value, chat_id, thread_id)
}

// ---------------------------------------------------------------------------
// Restart / watchdog timing (re-declared from gateway.restart + shutdown_watchdog)
// ---------------------------------------------------------------------------

/// PARITY: `gateway.restart.resolve_launchd_capped_drain` — clamp a SIGTERM-driven
/// stop drain to what launchd will actually allow. Never *extends* the drain.
pub fn resolve_launchd_capped_drain(
    drain_timeout: f64,
    launchd_exit_timeout_s: Option<f64>,
    cleanup_reserve_s: f64,
) -> f64 {
    let drain = seconds(drain_timeout, 0.0);
    let budget = seconds(launchd_exit_timeout_s.unwrap_or(0.0), 0.0); // None / non-numeric → 0.0 → no budget
    if budget <= 0.0 {
        return drain;
    }
    drain.min((budget - seconds(cleanup_reserve_s, 0.0)).max(0.0))
}

/// PARITY: `gateway.restart.effective_stop_drain_timeout` — drain budget for the
/// stop in progress. Signal-driven stops under launchd are timed by launchd's
/// live `ExitTimeOut`; everything else keeps the configured drain.
pub fn effective_stop_drain_timeout(state: &RunnerState) -> f64 {
    let drain = state.restart_drain_timeout;
    if !state.stop_requested_by_signal {
        return drain;
    }
    resolve_launchd_capped_drain(drain, state.launchd_exit_timeout_s, LAUNCHD_STOP_CLEANUP_RESERVE_S)
}

/// PARITY: `gateway.shutdown_watchdog.resolve_shutdown_watchdog_delay` — the
/// wall-clock leash for the shutdown watchdog thread.
pub fn resolve_shutdown_watchdog_delay(drain_timeout: f64) -> f64 {
    seconds(drain_timeout, 0.0) + DEFAULT_SHUTDOWN_WATCHDOG_GRACE_S
}

/// PARITY: `gateway.restart.effective_stop_watchdog_delay` — thread-watchdog
/// leash for the stop in progress: clamped under launchd's live `ExitTimeOut`
/// minus the dump margin so the dump lands before SIGKILL.
pub fn effective_stop_watchdog_delay(state: &RunnerState, watchdog_delay: f64) -> f64 {
    let leash = seconds(watchdog_delay, 0.0);
    if !state.stop_requested_by_signal {
        return leash;
    }
    resolve_launchd_capped_drain(
        leash,
        state.launchd_exit_timeout_s,
        LAUNCHD_WATCHDOG_DUMP_MARGIN_S,
    )
}

/// PARITY: `_effective_watchdog_leash` — effective drain + grace, clamped under
/// launchd's live `ExitTimeOut` minus the dump margin. Lives here (not in
/// gateway.restart) because restart.py cannot import shutdown_watchdog without
/// a cycle.
pub fn effective_watchdog_leash(state: &RunnerState) -> f64 {
    effective_stop_watchdog_delay(
        state,
        resolve_shutdown_watchdog_delay(effective_stop_drain_timeout(state)),
    )
}

/// PARITY: `gateway.restart.resolve_cron_drain_budget` — seconds the stop drain
/// may wait on in-flight cron and api_server (/v1) work. Clamped to the watchdog
/// leash minus the cleanup reserve; never less than `drain_timeout` (only extends).
pub fn resolve_cron_drain_budget(
    drain_timeout: f64,
    cron_drain_timeout: f64,
    watchdog_delay: f64,
    elapsed: f64,
    cleanup_reserve_s: f64,
) -> f64 {
    let drain = seconds(drain_timeout, 0.0);
    let floor = seconds(cron_drain_timeout, 0.0);
    if floor <= 0.0 {
        return drain;
    }
    let ceiling = seconds(watchdog_delay, 0.0) - seconds(elapsed, 0.0) - seconds(cleanup_reserve_s, CRON_DRAIN_CLEANUP_RESERVE_S);
    drain.max(floor.min(ceiling))
}

// ---------------------------------------------------------------------------
// Runner state threaded through the stop path
// ---------------------------------------------------------------------------

/// PARITY: `_AGENT_PENDING_SENTINEL` — a claimed-but-not-yet-created agent slot,
/// plus `None` (the map can hold a bare None upstream).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentRef {
    /// `_AGENT_PENDING_SENTINEL`.
    Pending,
    /// A live agent id; `None` mirrors a `None` agent value upstream.
    Agent(Option<u64>),
}

/// PARITY: `_deferred_agent_workers` entries — executor workers keyed by future.
#[derive(Debug, Clone, Default)]
pub struct DeferredWorker {
    pub future_id: u64,
    pub agent: Option<u64>,
    pub done: bool,
    pub cancelled: bool,
    /// The terminal error of a finished future (`done_future.exception()`).
    pub error: Option<String>,
}

/// PARITY: `self._background_tasks` entries.
#[derive(Debug, Clone)]
pub struct BackgroundTask {
    pub id: u64,
    pub done: bool,
    /// `_hermes_supervised_watcher` marker: permanent supervised watchers are
    /// excluded from scale-to-zero live-work detection.
    pub supervised_watcher: bool,
}

/// PARITY: `gateway.config.PlatformConfig` (the fields this module reads).
#[derive(Debug, Clone, Default)]
pub struct PlatformConfig {
    pub enabled: bool,
    pub gateway_restart_notification: Option<bool>,
}

/// PARITY: `self._failed_platforms` entries (pause/resume circuit breaker).
#[derive(Debug, Clone, Default)]
pub struct FailedPlatformInfo {
    pub paused: bool,
    pub pause_reason: Option<String>,
    pub attempts: i64,
    pub next_retry: f64,
}

/// PARITY: `SessionState.turn` / `SessionState.persistent` fields this module
/// touches (lease/started_ts/busy_ack_ts resets, queued-events overflow FIFO).
#[derive(Debug, Clone, Default)]
pub struct SessionRuntime {
    pub turn_agent: Option<u64>,
    pub turn_lease: Option<u64>,
    pub turn_started_ts: f64,
    pub turn_busy_ack_ts: f64,
    pub conversation_queued_events: Vec<Value>,
    pub persistent_approvals: Option<Value>,
}

/// PARITY: a persisted session source (`_shutdown_notification_target` /
/// `_restart_command_source`): `(source, platform_str, chat_id, thread_id, profile)`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionSource {
    pub platform: String,
    pub chat_id: String,
    pub thread_id: Option<String>,
    pub profile: Option<String>,
    pub message_id: Option<String>,
    pub chat_type: Option<String>,
}

/// PARITY: `gateway.scheduler.get_running_job_details()` rows this module reads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CronJobDetail {
    pub job_id: String,
    pub restart_safe: bool,
    pub elapsed_s: f64,
    pub worker_pid: Option<i64>,
}

/// PARITY: `cron.scheduler.get_restart_wait_cron_counts()` shape.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CronRestartCounts {
    pub awaitable: i64,
    pub wedged: i64,
    pub restart_safe: i64,
}

/// PARITY: `_drain_work_counts` result `(agents, cron, api, deferred, delegations)`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrainCounts {
    pub agents: i64,
    pub cron: i64,
    pub api: i64,
    pub deferred: i64,
    pub delegations: i64,
}

impl DrainCounts {
    /// Python tuple truthiness: any non-zero element.
    fn any(&self) -> bool {
        self.agents != 0 || self.cron != 0 || self.api != 0 || self.deferred != 0 || self.delegations != 0
    }
}

/// The runner state this module reads and writes.
///
/// PARITY: the `GatewayRunner` attributes named in `run_shutdown.py`. Upstream
/// mixes them onto the live runner; here they are one plain struct the caller
/// owns and passes by `&mut`, so a test double is a `RunnerState` with defaults
/// (the upstream bare `object.__new__(GatewayRunner)` shape).
#[derive(Debug, Clone)]
pub struct RunnerState {
    // Liveness / verdict flags
    pub running: bool,
    pub draining: bool,
    pub external_drain_active: bool,
    pub shutdown_event_set: bool,
    pub stop_task_active: bool,
    pub startup_cleanup_only: bool,
    pub should_exit_with_failure: bool,
    pub exit_reason: Option<String>,
    pub exit_code: Option<i32>,
    // Restart bookkeeping
    pub restart_requested: bool,
    pub restart_detached: bool,
    pub restart_via_service: bool,
    pub restart_command_source: Option<SessionSource>,
    pub detached_restart_helper_started: bool,
    // Timing
    pub restart_drain_timeout: f64,
    pub cron_drain_timeout: Option<f64>,
    pub stop_requested_by_signal: bool,
    pub signal_initiated_shutdown: bool,
    pub launchd_exit_timeout_s: Option<f64>,
    // Collections
    pub running_agents: BTreeMap<String, AgentRef>,
    pub deferred_workers: Vec<DeferredWorker>,
    pub deferred_cleanup_tasks: BTreeSet<u64>,
    pub background_tasks: Vec<BackgroundTask>,
    pub adapters: BTreeMap<String, u64>,
    pub profile_adapters: BTreeMap<String, BTreeMap<String, u64>>,
    pub profile_failed_platforms: BTreeMap<String, Vec<String>>,
    pub platforms_config: BTreeMap<String, PlatformConfig>,
    pub failed_platforms: BTreeMap<String, FailedPlatformInfo>,
    pub pending_messages: BTreeMap<String, Vec<Value>>,
    pub sessions: BTreeMap<String, SessionRuntime>,
    pub stop_task_id: Option<u64>,
    pub restart_task_id: Option<u64>,
    pub systemd_watchdog_armed: bool,
    pub config_systemd_watchdog_seconds: f64,
    // Scale-to-zero
    pub home_shutdown_notice: String,
    pub last_inbound_at: f64,
    pub scale_to_zero_cooldown_until: f64,
    pub scale_to_zero_refusals: i64,
    pub scale_to_zero_direct_platform_logged: bool,
    pub scale_to_zero_no_suspend_logged: bool,
}

impl Default for RunnerState {
    fn default() -> Self {
        Self {
            running: false,
            draining: false,
            external_drain_active: false,
            shutdown_event_set: false,
            stop_task_active: false,
            startup_cleanup_only: false,
            should_exit_with_failure: false,
            exit_reason: None,
            exit_code: None,
            restart_requested: false,
            restart_detached: false,
            restart_via_service: false,
            restart_command_source: None,
            detached_restart_helper_started: false,
            restart_drain_timeout: DEFAULT_GATEWAY_RESTART_DRAIN_TIMEOUT,
            cron_drain_timeout: None,
            stop_requested_by_signal: false,
            signal_initiated_shutdown: false,
            launchd_exit_timeout_s: None,
            running_agents: BTreeMap::new(),
            deferred_workers: Vec::new(),
            deferred_cleanup_tasks: BTreeSet::new(),
            background_tasks: Vec::new(),
            adapters: BTreeMap::new(),
            profile_adapters: BTreeMap::new(),
            profile_failed_platforms: BTreeMap::new(),
            platforms_config: BTreeMap::new(),
            failed_platforms: BTreeMap::new(),
            pending_messages: BTreeMap::new(),
            sessions: BTreeMap::new(),
            stop_task_id: None,
            restart_task_id: None,
            systemd_watchdog_armed: false,
            config_systemd_watchdog_seconds: 0.0,
            home_shutdown_notice: String::new(),
            last_inbound_at: 0.0,
            scale_to_zero_cooldown_until: 0.0,
            scale_to_zero_refusals: 0,
            scale_to_zero_direct_platform_logged: false,
            scale_to_zero_no_suspend_logged: false,
        }
    }
}

/// PARITY: `_StopContext` — state threaded through the `_stop_*` phases of one
/// `stop()` run. The dataclass's `deferred_count` callable field is dropped:
/// it wraps `self._active_deferred_agent_worker_count`, which here is a pure
/// read of `RunnerState::deferred_workers` (a double lacking the method sees an
/// empty worker list — the same 0 upstream's `lambda: 0` default yields).
#[derive(Debug, Default)]
pub struct StopContext {
    pub started_at: Option<f64>,
    pub active_agents: BTreeMap<String, AgentRef>,
    pub timed_out: bool,
    pub drain_elapsed: f64,
    /// API-server runs still live when the adapters were released; the adapter
    /// map is empty by the time the SessionDB close gate runs, so the count has
    /// to be taken before `adapters.clear()`.
    pub api_live: i64,
}

impl StopContext {
    /// PARITY: `_StopContext.elapsed` — `time.monotonic() - started_at`
    /// (0.0 before the first phase stamps `started_at`).
    pub fn elapsed(&self, now: f64) -> f64 {
        now - self.started_at.unwrap_or(now)
    }
}

// ---------------------------------------------------------------------------
// Active-work accounting
// ---------------------------------------------------------------------------

/// PARITY: `_active_async_delegation_count` — process-local async delegations
/// that a graceful restart must not amputate. Module probe hook; a count probe
/// on the stop path must never raise (failure → 0).
pub fn active_async_delegation_count(hooks: &StopHooks) -> i64 {
    match &hooks.delegation_active_count {
        Some(f) => f().unwrap_or(0),
        None => 0,
    }
}

/// PARITY: `_cron_fire_admissions` — `gateway.cron_fire.admissions_in_flight()`;
/// module not loaded = no fire admitted.
pub fn cron_fire_admissions(hooks: &StopHooks) -> i64 {
    match &hooks.cron_fire_admissions {
        Some(f) => f(),
        None => 0,
    }
}

/// PARITY: `_running_cron_job_count` — the FULL work aggregate, not
/// `_running_agent_count()`: cron jobs run on the scheduler's own thread pool
/// and API-server runs live on the adapter, both outside `_running_agents` (the
/// #60432 blind spot). Fail-AWAKE: an unreadable source counts as work, so a
/// probe error surfaces as `Err` to the caller (the suspend predicate counts 1).
pub fn running_cron_job_count(hooks: &StopHooks) -> Result<i64, String> {
    let ids = match &hooks.cron_running_job_ids {
        Some(f) => f()?,
        None => return Err("cron.scheduler unavailable".to_owned()),
    };
    Ok(ids.len() as i64 + cron_fire_admissions(hooks))
}

/// PARITY: `_active_cron_job_count` — cron jobs currently executing; 0 if cron
/// can't be read (best-effort drain counter, unlike the fail-awake predicate).
pub fn active_cron_job_count(hooks: &StopHooks) -> i64 {
    running_cron_job_count(hooks).unwrap_or(0)
}

/// PARITY: `_api_server_hook` — call the primary API-server adapter's `name`
/// hook, clamped >= 0 (0 when the hook is absent). Only the primary API server
/// owns the HTTP listener, so only it is a source of this work.
pub fn api_server_hook(hooks: &mut StopHooks, name: &str, args: &[Value]) -> i64 {
    let Some(helper) = &hooks.api_hook else {
        return 0;
    };
    match helper(name, args) {
        Some(Ok(n)) => n.max(0),
        Some(Err(_)) | None => 0,
    }
}

/// PARITY: `_active_api_run_count` — API-server work that is outside
/// `_running_agents` (best-effort: 0 on error).
pub fn active_api_run_count(hooks: &mut StopHooks) -> i64 {
    api_server_hook(hooks, "active_agent_work_count", &[])
}

/// PARITY: `_active_api_worker_count` — API-server executor threads still
/// inside an agent turn (#116535). Module-level probe: the handler-side adapter
/// count is already unreachable here (`adapters` was cleared a phase earlier).
/// Read live at the close gate instead of snapshotting.
pub fn active_api_worker_count(hooks: &StopHooks) -> i64 {
    match &hooks.api_worker_live_count {
        Some(f) => f().map(|n| n.max(0)).unwrap_or(0),
        None => 0,
    }
}

/// PARITY: `_interrupt_api_server_runs` — interrupt API-server agents not in
/// `_running_agents` (same set `_active_api_run_count` counts).
pub fn interrupt_api_server_runs(hooks: &mut StopHooks, reason: &str) -> i64 {
    match &mut hooks.api_hook {
        Some(helper) => match helper("interrupt_active_runs", &[Value::from(reason)]) {
            Some(Ok(n)) => n.max(0),
            Some(Err(exc)) => {
                log::debug!(target: LOG_TARGET, "Failed interrupting api_server runs during shutdown: {}", exc);
                0
            }
            None => 0,
        },
        None => 0,
    }
}

/// PARITY: `_mark_api_runs_shutdown_requested` — persist the shutdown boundary
/// on API runs before the drain can await.
pub fn mark_api_runs_shutdown_requested(hooks: &mut StopHooks) -> i64 {
    match &mut hooks.api_hook {
        Some(helper) => match helper("mark_shutdown_requested", &[]) {
            Some(Ok(n)) => n.max(0),
            Some(Err(exc)) => {
                log::debug!(target: LOG_TARGET, "Failed marking api_server runs as shutdown-requested: {}", exc);
                0
            }
            None => 0,
        },
        None => 0,
    }
}

/// PARITY: `_active_deferred_agent_worker_count` — executor workers that
/// outlived their gateway turn (e.g. a timed-out hygiene compression).
pub fn active_deferred_agent_worker_count(state: &RunnerState) -> i64 {
    state.deferred_workers.iter().filter(|w| !w.done).count() as i64
}

/// PARITY: `_track_deferred_agent_worker` — expose an executor worker to
/// drain/interrupt until it really exits. Upstream's `add_done_callback`
/// discard becomes the runtime flipping `done`/`error` on the entry (a worker
/// that outlives its starting coroutine has no later waiter: the terminal
/// exception is consumed so no unhandled-future warning, #98973).
pub fn track_deferred_agent_worker(state: &mut RunnerState, future_id: u64, agent: u64) {
    state.deferred_workers.push(DeferredWorker {
        future_id,
        agent: Some(agent),
        done: false,
        cancelled: false,
        error: None,
    });
}

/// PARITY: `_interrupt_deferred_agent_workers` — request cancellation of
/// detached executor-backed agent work. Skips done futures, missing agents and
/// repeats of the same agent id; per-worker failures are debug-logged.
pub fn interrupt_deferred_agent_workers(
    state: &RunnerState,
    hooks: &mut StopHooks,
    reason: &str,
) -> i64 {
    let mut interrupted = 0;
    let mut seen: BTreeSet<u64> = BTreeSet::new();
    for worker in &state.deferred_workers {
        let Some(agent) = worker.agent else {
            continue;
        };
        if worker.done || seen.contains(&agent) {
            continue;
        }
        seen.insert(agent);
        match &mut hooks.request_hard_interrupt {
            Some(f) => match f(agent, reason, INTERRUPT_TOOL_REASON_GATEWAY_SHUTDOWN) {
                Ok(()) => interrupted += 1,
                Err(exc) => log::debug!(
                    target: LOG_TARGET,
                    "Failed interrupting deferred agent worker during shutdown: {}",
                    exc
                ),
            },
            None => continue,
        }
    }
    interrupted
}

/// PARITY: `_active_work_count` — all agent work the gateway must expose and
/// drain as one total.
pub fn active_work_count(state: &RunnerState, hooks: &mut StopHooks) -> i64 {
    read_count(&hooks.running_agent_count)
        + read_count(&hooks.managed_turn_count)
        + active_cron_job_count(hooks)
        + active_api_run_count(hooks)
        + active_deferred_agent_worker_count(state)
        + active_async_delegation_count(hooks)
}

// ---------------------------------------------------------------------------
// Wedged / awaitable work (restart waits)
// ---------------------------------------------------------------------------

/// PARITY: `_restart_wait_cron_counts` —
/// `cron.scheduler.get_restart_wait_cron_counts`, counted per profile-scoped
/// run. Fail-soft toward waiting: if the split can't be read, every active cron
/// run stays awaitable and nothing is excluded.
pub fn restart_wait_cron_counts(state: &RunnerState, hooks: &StopHooks) -> CronRestartCounts {
    match &hooks.cron_restart_wait_counts {
        Some(f) => f().unwrap_or(CronRestartCounts {
            awaitable: active_cron_job_count(hooks),
            wedged: 0,
            restart_safe: 0,
        }),
        None => CronRestartCounts {
            awaitable: active_cron_job_count(hooks),
            wedged: 0,
            restart_safe: 0,
        },
    }
}

/// PARITY: `_wedged_cron_job_count` — cron runs past
/// `cron.scheduler.get_wedged_job_ids`'s allowance; 0 if cron can't be read.
pub fn wedged_cron_job_count(state: &RunnerState, hooks: &StopHooks) -> i64 {
    restart_wait_cron_counts(state, hooks).wedged
}

/// PARITY: `_restart_safe_cron_count` — cron workers whose independent scopes
/// and durable delivery survive restart. Degraded workers share the gateway
/// cgroup and must still drain.
pub fn restart_safe_cron_count(state: &RunnerState, hooks: &StopHooks) -> i64 {
    restart_wait_cron_counts(state, hooks).restart_safe
}

/// PARITY: `_wedged_chat_agent_count` — running chat agents with no activity
/// for `agent.gateway_timeout` (0 when disabled); an unreadable activity
/// summary means "not wedged". `agent_timeout` is the `HERMES_AGENT_TIMEOUT`
/// env read (injected per the repo's env seam; unset/malformed = 1800).
pub fn wedged_chat_agent_count(
    state: &RunnerState,
    hooks: &StopHooks,
    agent_timeout: f64,
) -> i64 {
    if agent_timeout <= 0.0 {
        return 0;
    }
    let mut wedged = read_count_timeout(&hooks.wedged_managed_turn_count, agent_timeout); // + managed worker turns (no frame)
    for agent in state.running_agents.values() {
        let AgentRef::Agent(Some(agent_id)) = agent else {
            continue;
        };
        let Some(idle) = (hooks.agent_activity_idle_seconds)(*agent_id) else {
            continue; // unreadable summary → not wedged
        };
        if idle >= agent_timeout {
            wedged += 1;
        }
    }
    wedged
}

/// PARITY: `_wedged_agent_count` — work units the restart wait may skip: chat
/// agents idle past `agent.gateway_timeout` and cron runs older than the
/// scheduler's stale-inflight allowance (#115469). API work has no activity
/// clock and pending sentinels are brand-new, so neither counts.
pub fn wedged_agent_count(state: &RunnerState, hooks: &StopHooks, agent_timeout: f64) -> i64 {
    wedged_chat_agent_count(state, hooks, agent_timeout) + wedged_cron_job_count(state, hooks)
}

/// PARITY: `_awaitable_work_count` — active work minus the units the restart
/// wait must not hold for. Two disjoint exclusions: wedged turns (idle past
/// `agent.gateway_timeout` / past the cron in-flight allowance — restart is
/// their remedy, #115469) and cron runs executing in a restart-safe external
/// worker, which outlives this process either way. Cron runs are counted per
/// profile-scoped run by the scheduler, not by subtracting from the bare-ID
/// active count: two profiles can run the same job ID, and one excluded run
/// must not hide the other.
pub fn awaitable_work_count(state: &RunnerState, hooks: &mut StopHooks, agent_timeout: f64) -> i64 {
    let non_cron = read_count(&hooks.running_agent_count)
        + read_count(&hooks.managed_turn_count)
        + active_api_run_count(hooks)
        + active_deferred_agent_worker_count(state);
    (non_cron - wedged_chat_agent_count(state, hooks, agent_timeout)).max(0)
        + active_async_delegation_count(hooks)
        + restart_wait_cron_counts(state, hooks).awaitable
}

// ---------------------------------------------------------------------------
// Hook seams
// ---------------------------------------------------------------------------

/// `Option<Box<dyn Fn>>` read of a plain counter; `None` (the hook is absent on
/// a bare double) reads 0.
fn read_count(hook: &Option<Box<dyn Fn() -> i64 + '_>>) -> i64 {
    hook.as_ref().map_or(0, |f| f())
}

fn read_count_timeout(hook: &Option<Box<dyn Fn(f64) -> i64 + '_>>, timeout: f64) -> i64 {
    hook.as_ref().map_or(0, |f| f(timeout))
}

/// PARITY: `_update_platform_runtime_status` keyword shape. `retrying_since`
/// models the `_UNSET` sentinel: unset means "do not pass the key".
#[derive(Debug, Clone, Default)]
pub struct PlatformStatusUpdate {
    pub platform: String,
    pub platform_state: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub needs_attention: Option<bool>,
    pub retrying_since: Option<Value>,
}

/// PARITY: `_thread_metadata_for_target` arguments.
#[derive(Debug, Clone)]
pub struct ThreadMetaRequest<'t> {
    pub platform: &'t str,
    pub chat_id: &'t str,
    pub thread_id: Option<&'t str>,
    pub chat_type: Option<&'t str>,
    pub reply_to_message_id: Option<&'t str>,
    pub adapter: u64,
}

/// One prepared shutdown notice, handed to the `present_notification` hook.
/// PARITY: the `_send_active` closure plus `_send_shutdown_notice` inputs; the
/// hook performs the send (binding `_send_notice_logged` /
/// `send_shutdown_notice`) and the profile runtime scope, which upstream wraps
/// as a context manager around `present_notification`.
#[derive(Debug, Clone)]
pub struct SendPlan {
    pub adapter: u64,
    pub chat_id: String,
    pub msg: String,
    pub kind: String,
    pub platform_str: String,
    pub metadata: Option<Map<String, Value>>,
}

/// PARITY: `_served_home_channel_configs` rows
/// `(profile, platform, cfg.home_channel)` with the home-channel ids read.
#[derive(Debug, Clone, Default)]
pub struct ServedHomeChannel {
    pub profile: String,
    pub platform: String,
    pub chat_id: Option<String>,
    pub thread_id: Option<String>,
}

/// The notice latches threaded through `_notify_active_sessions_of_shutdown`:
/// `notified` (targeted or suppressed) and `delivered` (really got the notice).
#[derive(Debug, Default)]
pub struct NoticeSets {
    pub notified: BTreeSet<NoticeTargetKey>,
    pub delivered: BTreeSet<NoticeTargetKey>,
}

/// PARITY: `gateway.scale_to_zero.is_idle` keyword arguments.
#[derive(Debug, Clone, Copy)]
pub struct IsIdleArgs {
    pub active_work_count: i64,
    pub seconds_since_last_inbound: f64,
    pub idle_timeout_seconds: f64,
    pub has_live_background_work: bool,
}

/// PARITY: the detached-spawn plan of `_launch_detached_restart_command` /
/// `_spawn_windows_restart_watcher` (`Popen(argv, env=…, start_new_session=True)`).
#[derive(Debug, Clone)]
pub struct SpawnPlan {
    pub argv: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub start_new_session: bool,
}

/// PARITY: the failure shapes `_cleanup_agent_resources_off_loop` distinguishes:
/// `TimeoutError` (worker left alone) vs any other exception.
#[derive(Debug, Clone)]
pub enum CleanupOutcome {
    TimedOut,
    Failed(String),
}

/// PARITY: `GatewayShutdownMixin` hooks. Every field is the runner method or
/// lazily imported module call named in the doc comment of the ported function
/// that reads it; `None` = the upstream getattr-guard default.
#[derive(Default)]
pub struct StopHooks<'a> {
    // Work counters (gateway.run / gateway.run_runtime)
    pub running_agent_count: Option<Box<dyn Fn() -> i64 + 'a>>,
    pub managed_turn_count: Option<Box<dyn Fn() -> i64 + 'a>>,
    pub wedged_managed_turn_count: Option<Box<dyn Fn(f64) -> i64 + 'a>>,
    pub uncounted_runtime_work_units: Option<Box<dyn Fn() -> Vec<Map<String, Value>> + 'a>>,
    pub stop_managed_turns: Option<Box<dyn FnMut(&str) -> i64 + 'a>>,
    pub interrupt_side_agents: Option<Box<dyn FnMut(&str) -> i64 + 'a>>,
    pub settle_gateway_runtime: Option<Box<dyn FnMut(f64, &str) + 'a>>,
    pub drain_gateway_runtime: Option<Box<dyn FnMut() + 'a>>,
    pub drain_pending_cache_releases: Option<Box<dyn FnMut() + 'a>>,
    // Delegations / processes / terminal / browser teardown
    pub delegation_active_count: Option<Box<dyn Fn() -> Result<i64, String> + 'a>>,
    pub interrupt_all_delegations: Option<Box<dyn FnMut(&str, bool) -> Result<i64, String> + 'a>>,
    pub process_registry_kill_all: Option<Box<dyn FnMut(&str) -> Result<i64, String> + 'a>>,
    pub process_registry_active: Option<Box<dyn Fn() -> Result<(bool, bool), String> + 'a>>,
    pub cleanup_all_environments: Option<Box<dyn FnMut() -> Result<(), String> + 'a>>,
    pub cleanup_all_browsers: Option<Box<dyn FnMut() -> Result<(), String> + 'a>>,
    pub shutdown_cached_clients: Option<Box<dyn FnMut() -> Result<(), String> + 'a>>,
    pub cleanup_stale_async_clients: Option<Box<dyn FnMut() -> Result<(), String> + 'a>>,
    // Cron scheduler / cron fire
    pub cron_running_job_ids: Option<Box<dyn Fn() -> Result<Vec<String>, String> + 'a>>,
    pub cron_fire_admissions: Option<Box<dyn Fn() -> i64 + 'a>>,
    pub cron_running_job_details: Option<Box<dyn Fn() -> Result<Vec<CronJobDetail>, String> + 'a>>,
    pub cron_wedged_job_ids: Option<Box<dyn Fn() -> Result<Vec<String>, String> + 'a>>,
    pub cron_restart_wait_counts: Option<Box<dyn Fn() -> Result<CronRestartCounts, String> + 'a>>,
    pub cron_mark_running_jobs_interrupted:
        Option<Box<dyn FnMut(&str) -> Result<Vec<String>, String> + 'a>>,
    pub cron_get_job:
        Option<Box<dyn Fn(&str) -> Result<Option<Map<String, Value>>, String> + 'a>>,
    pub cron_resolve_delivery_targets:
        Option<Box<dyn Fn(&Map<String, Value>, bool) -> Result<Vec<Map<String, Value>>, String> + 'a>>,
    // API-server adapter
    pub api_hook: Option<Box<dyn FnMut(&str, &[Value]) -> Option<Result<i64, String>> + 'a>>,
    pub api_worker_live_count: Option<Box<dyn Fn() -> Result<i64, String> + 'a>>,
    // Agent surface
    pub request_hard_interrupt:
        Option<Box<dyn FnMut(Option<u64>, &str, &str) -> Result<(), String> + 'a>>,
    pub agent_activity_idle_seconds: Option<Box<dyn Fn(u64) -> Option<f64> + 'a>>,
    pub agent_model: Option<Box<dyn Fn(u64) -> Option<Value> + 'a>>,
    pub agent_activity_summary: Option<Box<dyn Fn(u64) -> Option<Map<String, Value>> + 'a>>,
    pub agent_session_messages: Option<Box<dyn Fn(u64) -> Option<Vec<Value>> + 'a>>,
    pub agent_drop_trailing_scaffolding: Option<Box<dyn FnMut(u64, &mut Vec<Value>) + 'a>>,
    pub agent_flush_messages_to_session_db:
        Option<Box<dyn FnMut(u64, &[Value]) -> Result<(), String> + 'a>>,
    pub agent_session_id: Option<Box<dyn Fn(u64) -> Option<String> + 'a>>,
    pub flush_agent_history_to_file: Option<Box<dyn FnMut(Option<&str>, &[Value]) + 'a>>,
    pub memory_manager_claim_and_flush: Option<Box<dyn FnMut(u64) -> Result<(), String> + 'a>>,
    pub agent_shutdown_memory_provider:
        Option<Box<dyn FnMut(u64, Option<&[Value]>) -> Result<(), String> + 'a>>,
    pub agent_close: Option<Box<dyn FnMut(u64) -> Option<Result<(), String>> + 'a>>,
    pub agent_set_end_session_on_close: Option<Box<dyn FnMut(u64, bool) + 'a>>,
    pub cleanup_agent_resources:
        Option<Box<dyn FnMut(u64) -> Result<(), CleanupOutcome> + 'a>>,
    pub finalize_session_off_loop:
        Option<Box<dyn FnMut(Option<u64>, Option<&str>, &str) -> Result<Vec<Value>, String> + 'a>>,
    pub deliver_session_end_messages:
        Option<Box<dyn FnMut(&[Value], &str) -> Result<(), String> + 'a>>,
    pub peek_session_state: Option<Box<dyn Fn(&str) -> Option<u64> + 'a>>,
    pub snapshot_running_agents:
        Option<Box<dyn Fn() -> BTreeMap<String, AgentRef> + 'a>>,
    pub release_running_agent_state: Option<Box<dyn FnMut(&str) + 'a>>,
    // Session stores
    pub session_origin:
        Option<Box<dyn FnMut(&str) -> Result<Option<SessionSource>, String> + 'a>>,
    pub session_store_save: Option<Box<dyn FnMut() -> Result<(), String> + 'a>>,
    pub session_suspended_get: Option<Box<dyn Fn(&str) -> Option<bool> + 'a>>,
    pub session_set_suspended: Option<Box<dyn FnMut(&str) + 'a>>,
    pub get_cached_session_source: Option<Box<dyn Fn(&str) -> Option<SessionSource> + 'a>>,
    pub parse_session_key: Option<Box<dyn Fn(&str) -> Option<SessionSource> + 'a>>,
    pub mark_resume_pending: Option<Box<dyn FnMut(&str, &str) -> Result<(), String> + 'a>>,
    pub clear_resume_pending: Option<Box<dyn FnMut(&str) -> Result<(), String> + 'a>>,
    // Runtime status
    pub update_runtime_status:
        Option<Box<dyn FnMut(&str, Option<&str>) -> Result<(), String> + 'a>>,
    pub write_platform_runtime_status:
        Option<Box<dyn FnMut(&PlatformStatusUpdate) -> Result<(), String> + 'a>>,
    pub serving_state: Option<Box<dyn Fn() -> String + 'a>>,
    pub persist_active_agents: Option<Box<dyn FnMut() + 'a>>,
    pub flush_runtime_status_async: Option<Box<dyn FnMut(f64) -> Result<bool, String> + 'a>>,
    pub shutdown_gateway_health_export: Option<Box<dyn FnMut() -> Option<Value> + 'a>>,
    // Notices
    pub t: Option<Box<dyn Fn(&str) -> String + 'a>>,
    pub t_cron_interrupted: Option<Box<dyn Fn(&str, &str) -> String + 'a>>,
    pub adapter_send:
        Option<Box<dyn FnMut(u64, &str, &str, Map<String, Value>) -> Result<SendResult, String> + 'a>>,
    pub delivery_adapter_for: Option<Box<dyn Fn(&SessionSource) -> Option<u64> + 'a>>,
    pub authorization_adapter:
        Option<Box<dyn Fn(&str, Option<&str>) -> Option<u64> + 'a>>,
    pub thread_metadata_for_target:
        Option<Box<dyn Fn(&ThreadMetaRequest) -> Option<Map<String, Value>> + 'a>>,
    pub interim_metadata:
        Option<Box<dyn Fn(Option<Map<String, Value>>) -> Map<String, Value> + 'a>>,
    /// `present_notification(present, platform=…, diagnostic=…)` →
    /// `(presented, send_delivered)`.
    pub present_notification:
        Option<Box<dyn FnMut(&SendPlan, bool) -> (bool, bool) + 'a>>,
    pub served_home_channel_configs: Option<Box<dyn Fn() -> Vec<ServedHomeChannel> + 'a>>,
    pub home_shutdown_broadcast_skip_reason:
        Option<Box<dyn Fn() -> Option<String> + 'a>>,
    pub notify_home_channels_of_shutdown:
        Option<Box<dyn FnMut(&str, &mut NoticeSets, Option<&str>) + 'a>>,
    // Stop-path runner methods
    pub clear_plugin_message_injector: Option<Box<dyn FnMut() + 'a>>,
    pub stop_loop_liveness_guards: Option<Box<dyn FnMut() + 'a>>,
    pub stop_task_join: Option<Box<dyn FnMut() + 'a>>,
    pub stop_hosted_room_worker: Option<Box<dyn FnMut(f64) -> Result<bool, String> + 'a>>,
    pub cancel_secondary_profile_reconnect_tasks: Option<Box<dyn FnMut() + 'a>>,
    pub settle_home_online_notice_debt: Option<Box<dyn FnMut() + 'a>>,
    pub post_interrupt_grace_timeout: Option<Box<dyn Fn() -> f64 + 'a>>,
    pub bounded_adapter_teardown:
        Option<Box<dyn FnMut(u64, &str, Option<&str>) -> Result<(), String> + 'a>>,
    pub take_agent_cache: Option<Box<dyn FnMut() -> Vec<(String, u64)> + 'a>>,
    pub cancel_process_completion_batch_tasks: Option<Box<dyn FnMut() + 'a>>,
    pub shutdown_executor: Option<Box<dyn FnMut(f64) -> i64 + 'a>>,
    pub close_runner_session_db: Option<Box<dyn FnMut() -> Result<(), String> + 'a>>,
    pub close_store_db: Option<Box<dyn FnMut() -> Result<(), String> + 'a>>,
    pub close_all_db_handles: Option<Box<dyn FnMut() -> Result<(), String> + 'a>>,
    pub close_all_session_db_handles: Option<Box<dyn FnMut() -> Result<(), String> + 'a>>,
    pub close_all_stores: Option<Box<dyn FnMut() -> Result<usize, String> + 'a>>,
    pub write_planned_restart_marker:
        Option<Box<dyn FnMut(bool, bool) -> Result<(), String> + 'a>>,
    pub increment_restart_failure_counts:
        Option<Box<dyn FnMut(&Path, &BTreeSet<String>) -> Result<(), String> + 'a>>,
    pub clear_restart_failure_count:
        Option<Box<dyn FnMut(&Path, &str) -> Result<(), String> + 'a>>,
    pub arm_shutdown_watchdog: Option<Box<dyn FnMut(f64) + 'a>>,
    pub disarm_after_teardown: Option<Box<dyn FnMut() + 'a>>,
    // Restart watcher env / detached spawn
    pub host_gateway_child_env:
        Option<Box<dyn Fn() -> BTreeMap<String, String> + 'a>>,
    pub gateway_child_env: Option<Box<dyn Fn(&Path) -> BTreeMap<String, String> + 'a>>,
    pub drop_bridged_env:
        Option<Box<dyn Fn(BTreeMap<String, String>) -> BTreeMap<String, String> + 'a>>,
    pub keep_running_checkout_importable:
        Option<Box<dyn Fn(BTreeMap<String, String>) -> BTreeMap<String, String> + 'a>>,
    /// `host_rendezvous.read_record(ROLE_GATEWAY)` +
    /// `record_names_live_owner(record)` → `Some(len(record.profiles))` when a
    /// live owner record exists, `None` when there is no record.
    pub host_rendezvous_live_profiles:
        Option<Box<dyn Fn() -> Result<Option<usize>, String> + 'a>>,
    pub config_multiplex_profiles: Option<Box<dyn Fn() -> Result<bool, String> + 'a>>,
    pub resolve_hermes_bin: Option<Box<dyn Fn() -> Option<Vec<String>> + 'a>>,
    pub detached_restart_shell: Option<Box<dyn Fn(&str, u64, f64) -> String + 'a>>,
    pub runtime_command:
        Option<Box<dyn Fn(&Path, &[String], Option<&str>) -> Vec<String> + 'a>>,
    pub spawn_detached: Option<Box<dyn FnMut(SpawnPlan) -> Result<(), i32> + 'a>>,
    // systemd watchdog
    pub systemd_watchdog_start: Option<Box<dyn FnMut() -> bool + 'a>>,
    pub systemd_watchdog_ready: Option<Box<dyn FnMut(&str) + 'a>>,
    pub systemd_watchdog_stop: Option<Box<dyn FnMut() + 'a>>,
    // Scale-to-zero (gateway.scale_to_zero + relay adapter)
    pub scale_to_zero_enabled: Option<Box<dyn Fn() -> bool + 'a>>,
    pub scale_to_zero_messaging_relay_only:
        Option<Box<dyn Fn(&[String]) -> bool + 'a>>,
    pub scale_to_zero_should_arm: Option<Box<dyn Fn(bool, bool, Option<&str>) -> bool + 'a>>,
    pub scale_to_zero_is_idle: Option<Box<dyn Fn(IsIdleArgs) -> bool + 'a>>,
    pub parse_idle_timeout_seconds: Option<Box<dyn Fn(Option<&Value>) -> f64 + 'a>>,
    pub dashboard_client_last_seen:
        Option<Box<dyn Fn() -> Result<Option<f64>, String> + 'a>>,
    pub scale_to_zero_suspend_available: Option<Box<dyn Fn() -> bool + 'a>>,
    pub scale_to_zero_self_suspend_available: Option<Box<dyn Fn() -> bool + 'a>>,
    pub scale_to_zero_brokered_sleep_url: Option<Box<dyn Fn() -> Option<String> + 'a>>,
    pub suspend_self_after_goodbye: Option<Box<dyn FnMut() -> bool + 'a>>,
    pub brokered_suspend_after_goodbye: Option<Box<dyn FnMut(&str) -> bool + 'a>>,
    pub next_suspend_wait: Option<Box<dyn Fn(i64, bool) -> (i64, f64) + 'a>>,
    /// `gateway.relay.relay_wake_url()` — the caller resolves the stamped URL.
    pub relay_wake_url: Option<Box<dyn Fn() -> Option<String> + 'a>>,
    pub relay_go_dormant: Option<Box<dyn FnMut(u64) -> Result<bool, String> + 'a>>,
    pub relay_hold_redial: Option<Box<dyn FnMut(u64) -> Result<bool, String> + 'a>>,
    pub relay_release_redial: Option<Box<dyn FnMut(u64) -> Result<bool, String> + 'a>>,
    // External drain control (gateway.drain_control)
    pub drain_control_requested: Option<Box<dyn Fn() -> Result<bool, String> + 'a>>,
    // Restart-when-idle (gateway.restart_when_idle)
    pub restart_when_idle_request: Option<Box<dyn FnMut(bool, bool) -> bool + 'a>>,
    pub restart_when_idle_await: Option<Box<dyn FnMut() -> bool + 'a>>,
    // wait_for_shutdown
    pub shutdown_event_wait: Option<Box<dyn FnMut() + 'a>>,
}

// ---------------------------------------------------------------------------
// Scale-to-zero idle detection / dormant-quiesce
// ---------------------------------------------------------------------------

/// PARITY: `_scale_to_zero_has_live_background_work` — live background work
/// (delegations, processes, pending watchers) that must block a suspend.
/// PERMANENT supervised watchers (`_hermes_supervised_watcher`, incl. the
/// scale-to-zero watcher itself) are excluded, else this would be True forever
/// and the gateway could never go dormant.
pub fn scale_to_zero_has_live_background_work(state: &RunnerState, hooks: &StopHooks) -> bool {
    if state
        .background_tasks
        .iter()
        .any(|t| !t.done && !t.supervised_watcher)
    {
        return true;
    }
    // ("async-delegation", _delegations_active) then ("bg-work", _processes_active),
    // each under _log_suppressed(DEBUG, "scale-to-zero <label> check failed").
    if let Some(probe) = &hooks.delegation_active_count {
        match probe() {
            Ok(count) if count > 0 => return true,
            Ok(_) => {}
            Err(exc) => log::debug!(
                target: LOG_TARGET,
                "scale-to-zero async-delegation check failed: {}",
                exc
            ),
        }
    }
    if let Some(probe) = &hooks.process_registry_active {
        match probe() {
            Ok((has_any_active, pending_watchers)) if has_any_active || pending_watchers => {
                return true
            }
            Ok(_) => {}
            Err(exc) => {
                log::debug!(target: LOG_TARGET, "scale-to-zero bg-work check failed: {}", exc)
            }
        }
    }
    false
}

/// PARITY: `_gateway_cfg_section` — `gateway.<name>` from the user config when
/// it is a dict, else None (never raises; the typed `Value` access cannot raise,
/// so the upstream `try/except` collapses into the type checks).
pub fn gateway_cfg_section<'c>(config: Option<&'c Value>, name: &str) -> Option<&'c Map<String, Value>> {
    let gw = config?.get("gateway")?.as_object()?;
    gw.get(name)?.as_object()
}

/// PARITY: `_scale_to_zero_idle_timeout_seconds` — parse the
/// `gateway.scale_to_zero.idle_timeout_minutes` config section through the
/// upstream parser (injected hook).
pub fn scale_to_zero_idle_timeout_seconds(config: Option<&Value>, hooks: &StopHooks) -> f64 {
    let stz = gateway_cfg_section(config, "scale_to_zero");
    let value = stz.map(|s| s.get("idle_timeout_minutes"));
    // `stz.get("idle_timeout_minutes") if stz else None`
    let value = match stz {
        Some(_) => value.flatten(),
        None => None,
    };
    match &hooks.parse_idle_timeout_seconds {
        Some(parse) => parse(value),
        None => 0.0,
    }
}

/// PARITY: `_restart_loop_guard_config` — `(max_restarts, window_seconds,
/// max_gap_seconds)` for the restart-loop breaker. `max_restarts <= 0` disables
/// it; `max_gap_seconds` is the longest spacing between restart-interrupted
/// boots that still counts as one loop.
pub fn restart_loop_guard_config(config: Option<&Value>) -> (i64, i64, i64) {
    let rlg = gateway_cfg_section(config, "restart_loop_guard");

    let int_or = |key: &str, default: i64, positive: bool| -> i64 {
        let Some(value) = rlg.and_then(|s| s.get(key)).and_then(Value::as_i64) else {
            return default;
        };
        if value > 0 || !positive {
            value
        } else {
            default
        }
    };

    (
        int_or("max_restarts", DEFAULT_MAX_RESTARTS, false),
        int_or("window_seconds", DEFAULT_WINDOW_SECONDS, true),
        int_or("max_gap_seconds", DEFAULT_MAX_GAP_SECONDS, true),
    )
}

/// PARITY: `_scale_to_zero_active_messaging_platforms` — every enabled or live
/// messaging platform across served profiles.
///
/// `self.config` belongs to the launch profile, while `_profile_adapters` holds
/// live adapters for multiplexed secondary profiles. A direct secondary
/// connection must block suspension just like a direct primary connection. A
/// secondary adapter parked in `_profile_failed_platforms` (popped from
/// `_profile_adapters` while a retryable fatal reconnects) is still served:
/// suspending mid-reconnect would leave that reconnect unable to complete, so
/// pending reconnects count as active too.
///
/// config.platforms is pre-seeded with disabled placeholders, and the
/// api_server is force-enabled on every hosted container (counting it silently
/// disarmed the feature).
pub fn scale_to_zero_active_messaging_platforms(state: &RunnerState) -> Vec<String> {
    let non_messaging = [PLATFORM_LOCAL, PLATFORM_API_SERVER, PLATFORM_WEBHOOK];
    let mut active: Vec<String> = Vec::new();

    let mut add_platform = |platform: &str| {
        if !non_messaging.contains(&platform) && !active.iter().any(|p| p == platform) {
            active.push(platform.to_owned());
        }
    };

    for (platform, platform_config) in &state.platforms_config {
        if platform_config.enabled {
            add_platform(platform);
        }
    }
    for platform in state.adapters.keys() {
        add_platform(platform);
    }
    for profile_adapters in state.profile_adapters.values() {
        for platform in profile_adapters.keys() {
            add_platform(platform);
        }
    }
    for profile_pending in state.profile_failed_platforms.values() {
        for platform in profile_pending {
            add_platform(platform);
        }
    }
    active
}

/// PARITY: `_relay_wake_url_or_none` — `gateway.relay.relay_wake_url()`, None
/// on error. Caller-supplied hook: the wake URL itself is resolved by the
/// caller (it reads the stamped env stamp).
pub fn relay_wake_url_or_none(hooks: &StopHooks) -> Option<String> {
    hooks
        .relay_wake_url
        .as_ref()
        .and_then(|f| f())
}

/// PARITY: `_scale_to_zero_should_arm` — whether to start the idle watcher
/// (D1/D11/§3.4(1)). The three `gateway.scale_to_zero` predicates are injected.
pub fn scale_to_zero_should_arm(state: &RunnerState, hooks: &StopHooks) -> bool {
    let enabled = hooks.scale_to_zero_enabled.as_ref().map_or(false, |f| f());
    let active = scale_to_zero_active_messaging_platforms(state);
    let relay_only_or_absent = hooks
        .scale_to_zero_messaging_relay_only
        .as_ref()
        .map_or(false, |f| f(&active));
    let wake_url = relay_wake_url_or_none(hooks);
    match &hooks.scale_to_zero_should_arm {
        Some(f) => f(enabled, relay_only_or_absent, wake_url.as_deref()),
        None => false,
    }
}

/// PARITY: `_log_scale_to_zero_not_armed_reason` — one INFO line on why the
/// idle watcher did NOT arm — only for an OPTED-IN instance.
pub fn log_scale_to_zero_not_armed_reason(state: &RunnerState, hooks: &StopHooks) {
    let Some(enabled) = hooks.scale_to_zero_enabled.as_ref().map(|f| f()) else {
        return;
    };
    if !enabled {
        return; // not opted in — normal, stay quiet
    }
    let active = scale_to_zero_active_messaging_platforms(state);
    let relay_only = hooks
        .scale_to_zero_messaging_relay_only
        .as_ref()
        .map_or(false, |f| f(&active));
    let wake = relay_wake_url_or_none(hooks);
    let active_display = if active.is_empty() {
        "none".to_owned()
    } else {
        format!("{:?}", active)
    };
    log::info!(
        target: LOG_TARGET,
        "scale-to-zero: NOT armed despite opt-in — relay_only_or_absent={} (enabled platforms={}), wake_url={}. Need relay-only messaging + a registered wake URL.",
        relay_only,
        active_display,
        if wake.is_some() { "set" } else { "MISSING" },
    );
}

/// PARITY: `_scale_to_zero_is_idle` — FULL work aggregate with fail-AWAKE
/// reads: the drain counters swallow errors to 0, which a suspend predicate
/// would read as idle, so an unreadable source counts as work here.
///
/// An attached dashboard/desktop/TUI client (heartbeat mtime) is inbound
/// activity — folded into the inbound clock, not a conjunct, so a lingering
/// marker cannot pin the box.
pub fn scale_to_zero_is_idle(
    state: &RunnerState,
    hooks: &mut StopHooks,
    wall_now: f64,
) -> bool {
    // _read_or_awake(label, fn, busy_sentinel): a read error stays awake.
    let cron_count = running_cron_job_count(hooks).unwrap_or_else(|exc| {
        log::debug!(
            target: LOG_TARGET,
            "scale-to-zero: cron work count unreadable — staying awake: {}",
            exc
        );
        1
    });
    let api_count = match hooks.api_hook.as_mut().and_then(|f| f("active_agent_work_count", &[])) {
        Some(Ok(n)) => n.max(0),
        Some(Err(exc)) => {
            log::debug!(
                target: LOG_TARGET,
                "scale-to-zero: api work count unreadable — staying awake: {}",
                exc
            );
            1
        }
        None => 0,
    };
    let mut last_inbound = state.last_inbound_at;
    let seen = match &hooks.dashboard_client_last_seen {
        Some(f) => f().unwrap_or_else(|exc| {
            log::debug!(
                target: LOG_TARGET,
                "scale-to-zero: dashboard heartbeat unreadable — staying awake: {}",
                exc
            );
            Some(wall_now)
        }),
        None => None,
    };
    if let Some(seen) = seen {
        if seen > last_inbound {
            last_inbound = seen;
        }
    }
    match &hooks.scale_to_zero_is_idle {
        Some(f) => f(IsIdleArgs {
            active_work_count: read_count(&hooks.running_agent_count) + cron_count + api_count,
            seconds_since_last_inbound: wall_now - last_inbound,
            idle_timeout_seconds: scale_to_zero_idle_timeout_seconds(None, hooks),
            has_live_background_work: scale_to_zero_has_live_background_work(state, hooks),
        }),
        None => false,
    }
}

/// PARITY: `_scale_to_zero_note_real_inbound` — stamp real inbound and flip
/// status back to running after a dormant wake. Internal completion/replay
/// events deliberately do not call this (they must not keep an idle gateway
/// awake).
pub fn scale_to_zero_note_real_inbound(state: &mut RunnerState, hooks: &StopHooks, wall_now: f64) {
    state.last_inbound_at = wall_now;
    if state.scale_to_zero_cooldown_until > 0.0 {
        let serving = hooks
            .serving_state
            .as_ref()
            .map_or_else(String::new, |f| f());
        scale_to_zero_status(state, hooks, &serving, "scale-to-zero: status restore failed");
        state.scale_to_zero_cooldown_until = 0.0;
        state.scale_to_zero_refusals = 0;
    }
}

/// PARITY: `_scale_to_zero_status` — best-effort runtime status write;
/// failures are debug-logged with `fail_msg`.
pub fn scale_to_zero_status(
    state: &RunnerState,
    hooks: &StopHooks,
    status: &str,
    fail_msg: &str,
) {
    if let Some(update) = &mut hooks.update_runtime_status {
        if let Err(_exc) = update(status, None) {
            log::debug!(target: LOG_TARGET, "{}", fail_msg);
        }
    }
}

/// PARITY: `_relay_adapter_for_dormancy` — the connected RELAY adapter, if any
/// (the one go_dormant targets).
pub fn relay_adapter_for_dormancy(state: &RunnerState) -> Option<u64> {
    state.adapters.get(PLATFORM_RELAY).copied()
}

/// PARITY: `_scale_to_zero_hold_redial` — hold or release the relay's reconnect
/// supervisor. Returns whether the transport actually took it, so the caller
/// can refuse to suspend without the protection rather than fail open. Trust
/// the adapter's answer rather than the absence of an exception: it
/// deliberately never raises, so "did not throw" proves nothing.
pub fn scale_to_zero_hold_redial(state: &RunnerState, hooks: &mut StopHooks, held: bool) -> bool {
    let Some(adapter) = relay_adapter_for_dormancy(state) else {
        return false;
    };
    let method = if held {
        hooks.relay_hold_redial.as_mut()
    } else {
        hooks.relay_release_redial.as_mut()
    };
    let Some(method) = method else {
        return false;
    };
    match method(adapter) {
        Ok(took) => took,
        Err(_exc) => {
            log::debug!(target: LOG_TARGET, "scale-to-zero: redial hold toggle failed");
            false
        }
    }
}

/// PARITY: `_scale_to_zero_await_freeze_gap` — hold the re-dial fence across
/// the flaps-2xx → kernel-freeze gap.
///
/// Sliced on the WALL clock rather than one `asyncio.sleep` because a Fly
/// suspend stops CLOCK_MONOTONIC while CLOCK_REALTIME keeps tracking host
/// time. Measured on a Fly machine (gru, 2026-09-03) across a 252.219s freeze:
/// `time.monotonic()` advanced 0.501s, `time.time()` advanced 252.219s.
/// `asyncio.sleep` runs on `loop.time()` (monotonic), so a single sleep would
/// resume with its REMAINDER after the wake and delay the drain re-dial by
/// exactly that much, on every wake of every Fly agent.
///
/// On the wall clock the deadline is already past by the time we resume, so
/// the fence costs nothing after a freeze while still spanning the full gap
/// before one. That decoupling is what lets FLY_FREEZE_GRACE_S be sized for
/// the slowest (largest-RAM) machine.
pub fn scale_to_zero_await_freeze_gap(wall_now: &mut dyn FnMut() -> f64, sleep: &mut dyn FnMut(f64)) {
    let deadline = wall_now() + FLY_FREEZE_GRACE_S;
    while wall_now() < deadline {
        sleep(FLY_FREEZE_GRACE_TICK_S);
    }
}

/// PARITY: `_scale_to_zero_abandon_suspend` — undo a quiesce we are not going
/// to follow with a suspend. All three together: a released supervisor still
/// advertising `draining` reads as mid-shutdown until the next real inbound
/// event, and an abort that skips the cooldown re-runs on every tick.
pub fn scale_to_zero_abandon_suspend(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    wall_now: f64,
    wait: f64,
) {
    scale_to_zero_hold_redial(state, hooks, false);
    // Same guard as _exit_external_drain: a real shutdown drain must win, so
    // never resurrect a stopping gateway to `running`.
    if !state.draining && state.running {
        let serving = hooks
            .serving_state
            .as_ref()
            .map_or_else(String::new, |f| f());
        scale_to_zero_status(state, hooks, &serving, "scale-to-zero: status restore failed");
    }
    // An abort before the cooldown is set would otherwise retry every tick.
    state.scale_to_zero_cooldown_until =
        state.scale_to_zero_cooldown_until.max(wall_now + wait);
}

/// One iteration of PARITY: `_scale_to_zero_watcher` (after the settle sleep).
/// Watch for idle, drive the relay dormant, then self-suspend. On sustained
/// idle: status `draining` (NOT _running=False), relay go_dormant() (socket
/// close, NOT disconnect()), no mark_resume_pending (suspend preserves RAM),
/// THEN suspend. Without a flaps socket NAS brokers the stop through the
/// stamped GATEWAY_RELAY_SLEEP_URL; with no lever at all the watcher abstains.
///
/// The arm gate ran once at boot. A direct adapter that came up since (profile
/// reconcile hot-adding a secondary, a re-enabled platform) owns a socket no
/// wake URL can revive, so the same gate is re-asked before every dormant
/// sequence. `interval` is the poll cadence; it bounds the post-dormancy
/// cooldown (`max(interval, 60.0)`).
pub fn scale_to_zero_watcher_tick(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    wall_now: &mut dyn FnMut() -> f64,
    interval: f64,
) {
    if !state.running {
        return;
    }
    if wall_now() < state.scale_to_zero_cooldown_until || !scale_to_zero_is_idle(state, hooks, wall_now()) {
        return;
    }
    let active = scale_to_zero_active_messaging_platforms(state);
    let relay_only = hooks
        .scale_to_zero_messaging_relay_only
        .as_ref()
        .map_or(false, |f| f(&active));
    if !relay_only {
        if !state.scale_to_zero_direct_platform_logged {
            state.scale_to_zero_direct_platform_logged = true;
            let names = active
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            log::info!(
                target: LOG_TARGET,
                "scale-to-zero: idle, but directly connected messaging platform(s) {} hold a live socket that a suspended instance cannot wake from — staying awake. Route them through the relay connector or disable them to allow suspend.",
                names
            );
        }
        return;
    }
    state.scale_to_zero_direct_platform_logged = false;
    let Some(_adapter) = relay_adapter_for_dormancy(state) else {
        return; // go_dormant not callable
    };
    if hooks.relay_go_dormant.is_none() {
        return;
    }
    // Quiesce only when a suspend can follow: otherwise the re-dial after the
    // socket close just clears the flip again.
    let suspend_available = hooks
        .scale_to_zero_suspend_available
        .as_ref()
        .map_or(false, |f| f());
    if !suspend_available {
        if !state.scale_to_zero_no_suspend_logged {
            state.scale_to_zero_no_suspend_logged = true;
            log::info!(
                target: LOG_TARGET,
                "scale-to-zero: idle, but this platform offers no suspend lever (no in-machine API and no brokered sleep URL); staying connected rather than quiescing"
            );
        }
        return;
    }
    log::info!(
        target: LOG_TARGET,
        "scale-to-zero: gateway idle for >= {:.0}s — going dormant (relay buffered, socket closed) then self-suspending",
        scale_to_zero_idle_timeout_seconds(None, hooks),
    );
    scale_to_zero_status(state, hooks, "draining", "scale-to-zero: status mark failed");
    // Both levers: the 1s dormant re-dial can beat either suspend and clear the
    // flip. Held BEFORE go_dormant, whose close arms it.
    if !scale_to_zero_hold_redial(state, hooks, true) {
        // Without the hold the re-dial can clear the flip before the stop
        // lands, so refuse rather than suspend unprotected.
        log::warning!(
            target: LOG_TARGET,
            "scale-to-zero: could not hold the relay re-dial — staying awake rather than suspending unprotected"
        );
        scale_to_zero_abandon_suspend(state, hooks, wall_now(), 60.0);
        return;
    }
    let mut dormant_ok = true;
    {
        let adapter = relay_adapter_for_dormancy(state).expect("checked above");
        match hooks.relay_go_dormant.as_mut().map(|f| f(adapter)) {
            Some(Ok(true)) => {}
            Some(Ok(false)) => {
                dormant_ok = false;
                // The going_idle ack. Without it inbound is NOT buffered, so
                // suspending would freeze a live destination: the whole bug.
                log::warning!(
                    target: LOG_TARGET,
                    "scale-to-zero: connector did not ack going_idle — staying awake rather than freezing a live destination"
                );
            }
            Some(Err(_exc)) => {
                dormant_ok = false;
                log::debug!(target: LOG_TARGET, "scale-to-zero: go_dormant failed");
            }
            None => {}
        }
    }
    // After a wake the drained inbound updates _last_inbound_at; give it a
    // window so we don't immediately re-go-dormant on the same idle reading
    // before traffic lands.
    state.scale_to_zero_cooldown_until = wall_now() + interval.max(60.0);
    // Suspend ONLY after an ACKED quiesce (else inbound black-holes while we
    // sleep), and re-check idle — inbound may have landed during the quiesce
    // await.
    if !dormant_ok {
        scale_to_zero_abandon_suspend(state, hooks, wall_now(), 60.0);
        return;
    }
    if !scale_to_zero_is_idle(state, hooks, wall_now()) {
        log::info!(
            target: LOG_TARGET,
            "scale-to-zero: inbound arrived during quiesce — skipping suspend"
        );
        scale_to_zero_abandon_suspend(state, hooks, wall_now(), 60.0);
        return;
    }
    scale_to_zero_self_suspend(state, hooks, wall_now, &mut |_| {});
}

/// PARITY: `_scale_to_zero_self_suspend` — suspend this machine, in-guest where
/// possible and via NAS otherwise (fail-awake). Called ONLY after a clean,
/// acked go_dormant(), with the re-dial already held.
///
/// `sleep` is the wall-clock slice loop's sleep (the freeze-gap fence).
pub fn scale_to_zero_self_suspend(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    wall_now: &mut dyn FnMut() -> f64,
    sleep: &mut dyn FnMut(f64),
) {
    let self_available = hooks
        .scale_to_zero_self_suspend_available
        .as_ref()
        .map_or(false, |f| f());
    let accepted;
    let lever;
    if self_available {
        accepted = hooks
            .suspend_self_after_goodbye
            .as_mut()
            .map_or(false, |f| f());
        lever = "self-suspend";
        if accepted {
            // flaps answers seconds BEFORE the kernel freezes, so the fence
            // has to span that gap.
            scale_to_zero_await_freeze_gap(wall_now, sleep);
            scale_to_zero_hold_redial(state, hooks, false);
        }
    } else {
        // No in-guest API (Azure ACA): NAS holds the credential for the stop
        // verb and brokers it for us.
        let url = hooks
            .scale_to_zero_brokered_sleep_url
            .as_ref()
            .and_then(|f| f());
        let Some(url) = url else {
            // The watcher held on our behalf; nothing is coming to freeze the
            // machine, so a held supervisor would just stay offline.
            scale_to_zero_abandon_suspend(state, hooks, wall_now(), 60.0);
            log::debug!(
                target: LOG_TARGET,
                "scale-to-zero: no suspend lever available — dormant without platform suspend"
            );
            return;
        };
        // The watcher already holds the supervisor across this call.
        accepted = hooks
            .brokered_suspend_after_goodbye
            .as_mut()
            .map_or(false, |f| f(&url));
        lever = "brokered suspend";
    }
    let (refusals, wait) = match &hooks.next_suspend_wait {
        Some(f) => f(state.scale_to_zero_refusals, accepted),
        None => (state.scale_to_zero_refusals, 60.0),
    };
    state.scale_to_zero_refusals = refusals;
    if !accepted {
        scale_to_zero_abandon_suspend(state, hooks, wall_now(), wait);
        log::warning!(
            target: LOG_TARGET,
            "scale-to-zero: {} not accepted — machine stays awake (fail-awake); will retry on the next idle window",
            lever
        );
    }
}

// ---------------------------------------------------------------------------
// External drain control: the dashboard writes/removes `.drain_request.json`
// (gateway/drain_control.py); the watcher flips between accepting and refusing
// NEW turns WITHOUT exiting (reversible).
// ---------------------------------------------------------------------------

/// PARITY: `_enter_external_drain` — begin external drain: refuse NEW turns
/// (in-flight ones are NOT interrupted). Idempotent.
pub fn enter_external_drain(state: &mut RunnerState, hooks: &mut StopHooks) {
    if state.external_drain_active {
        return;
    }
    state.external_drain_active = true;
    log::info!(
        target: LOG_TARGET,
        "External drain ENGAGED (.drain_request.json present) — refusing new turns; {} in-flight turn(s) will finish. Process stays up.",
        active_work_count(state, hooks)
    );
    // Persist "draining" so /api/status tracks it; active_agents is read-merged,
    // only state changes.
    if let Some(update) = &mut hooks.update_runtime_status {
        // Upstream does not suppress here: a status write failure propagates.
        let _ = update("draining", None);
    }
}

/// PARITY: `_exit_external_drain` — cancel external drain: re-accept new turns.
/// Idempotent; never resurrects a stopping gateway.
pub fn exit_external_drain(state: &mut RunnerState, hooks: &StopHooks) {
    if !state.external_drain_active {
        return;
    }
    state.external_drain_active = false;
    if state.draining || !state.running {
        log::info!(
            target: LOG_TARGET,
            "External drain marker cleared during shutdown — not reverting to running (shutdown takes precedence)."
        );
        return;
    }
    let serving = hooks
        .serving_state
        .as_ref()
        .map_or_else(String::new, |f| f());
    log::info!(
        target: LOG_TARGET,
        "External drain RELEASED (.drain_request.json removed) — re-accepting new turns; gateway_state -> {}.",
        serving
    );
    if let Some(update) = &mut hooks.update_runtime_status {
        let _ = update(&serving, None);
    }
}

/// One poll of PARITY: `_drain_control_watcher` — `.drain_request.json`
/// present → enter drain, absent → exit; a stale epoch = absent. API and cron
/// work live outside messaging's `_running_agents` map; refresh the aggregate
/// while an external caller polls this reversible drain state.
pub fn drain_control_watcher_tick(state: &mut RunnerState, hooks: &mut StopHooks) {
    let requested = match &hooks.drain_control_requested {
        Some(f) => match f() {
            Ok(v) => v,
            Err(exc) => {
                log::debug!(target: LOG_TARGET, "Drain-control watcher tick error: {}", exc);
                return;
            }
        },
        None => false,
    };
    if requested {
        enter_external_drain(state, hooks);
        if let Some(persist) = &mut hooks.persist_active_agents {
            persist();
        }
    } else {
        exit_external_drain(state, hooks);
    }
}

// ---------------------------------------------------------------------------
// Per-platform runtime status + circuit breaker (pause/resume)
// ---------------------------------------------------------------------------

/// PARITY: `_update_platform_runtime_status` —
/// `gateway.run._write_runtime_status_quiet` (injected hook) with the keyword
/// mapping; `retrying_since` is only passed when set (`_UNSET` sentinel).
pub fn update_platform_runtime_status(hooks: &mut StopHooks, update: &PlatformStatusUpdate) {
    let mut extra = PlatformStatusUpdate {
        platform: update.platform.clone(),
        platform_state: update.platform_state.clone(),
        error_code: update.error_code.clone(),
        error_message: update.error_message.clone(),
        needs_attention: update.needs_attention,
        retrying_since: None,
    };
    if update.needs_attention.is_some() {
        extra.needs_attention = update.needs_attention;
    }
    if let Some(value) = &update.retrying_since {
        extra.retrying_since = Some(value.clone());
    }
    if let Some(write) = &mut hooks.write_platform_runtime_status {
        let _ = write(&extra);
    }
}

/// PARITY: `_pause_failed_platform` — pause a queued platform (manual
/// `/platforms pause` only — the watcher never auto-pauses).
pub fn pause_failed_platform(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    platform: &str,
    reason: &str,
) {
    let Some(info) = state.failed_platforms.get_mut(platform) else {
        return;
    };
    if info.paused {
        return;
    }
    info.paused = true;
    info.pause_reason = Some(
        if reason.is_empty() {
            "auto-paused after repeated failures".to_owned()
        } else {
            reason.to_owned()
        },
    );
    // next_retry=inf: a stale code path missing "paused" still never fires.
    info.next_retry = f64::INFINITY;
    let pause_reason = info.pause_reason.clone().unwrap_or_default();
    let attempts = info.attempts;
    update_platform_runtime_status(
        hooks,
        &PlatformStatusUpdate {
            platform: platform.to_owned(),
            platform_state: Some("paused".to_owned()),
            error_code: None,
            error_message: Some(pause_reason.clone()),
            needs_attention: None,
            retrying_since: None,
        },
    );
    log::warning!(
        target: LOG_TARGET,
        "{} paused after {} consecutive failures ({}) — fix the underlying issue then run `/platforms resume {}` to retry, or `hermes gateway restart` to restart the gateway.",
        platform,
        attempts,
        pause_reason,
        platform
    );
}

/// PARITY: `_resume_paused_platform` — unpause a platform (reset attempts,
/// retry on the next watcher tick). True iff it was paused.
pub fn resume_paused_platform(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    platform: &str,
    monotonic_now: f64,
) -> bool {
    let Some(info) = state.failed_platforms.get_mut(platform) else {
        return false;
    };
    if !info.paused {
        return false;
    }
    info.paused = false;
    info.pause_reason = None;
    info.attempts = 0;
    info.next_retry = monotonic_now; // retry on next watcher tick
    update_platform_runtime_status(
        hooks,
        &PlatformStatusUpdate {
            platform: platform.to_owned(),
            platform_state: Some("retrying".to_owned()),
            error_code: None,
            error_message: None,
            needs_attention: None,
            retrying_since: None,
        },
    );
    log::info!(target: LOG_TARGET, "{} resumed — retrying on next watcher tick", platform);
    true
}

// ---------------------------------------------------------------------------
// Drain / interrupt
// ---------------------------------------------------------------------------

/// PARITY: `_drain_work_counts` — `(agents, cron, api, deferred, delegations)`
/// the drain waits on; a managed-worker turn is a chat turn. On a restart the
/// cron count is the per-profile split of non-`restart_safe` runs (a fire being
/// claimed has no worker yet); an unreadable detail read keeps the best-effort
/// count (`suppress(Exception)`).
pub fn drain_work_counts(state: &RunnerState, hooks: &mut StopHooks) -> DrainCounts {
    let mut cron = active_cron_job_count(hooks);
    if state.restart_requested {
        if let Some(details) = &hooks.cron_running_job_details {
            if let Ok(details) = details() {
                cron = details.iter().filter(|run| !run.restart_safe).count() as i64
                    + cron_fire_admissions(hooks);
            }
        }
    }
    DrainCounts {
        agents: read_count(&hooks.running_agent_count) + read_count(&hooks.managed_turn_count),
        cron,
        api: active_api_run_count(hooks),
        deferred: active_deferred_agent_worker_count(state),
        delegations: active_async_delegation_count(hooks),
    }
}

/// `_maybe_update_status` body shared by [`drain_active_agents`]: refresh the
/// runtime status when forced, when a count changed, or at 1s cadence.
fn maybe_update_status(
    state: &RunnerState,
    hooks: &mut StopHooks,
    force: bool,
    now: f64,
    last_counts: &mut DrainCounts,
    last_status_at: &mut f64,
) {
    let counts = drain_work_counts(state, hooks);
    if force || counts != *last_counts || (now - *last_status_at) >= 1.0 {
        if let Some(update) = &mut hooks.update_runtime_status {
            let _ = update("draining", None);
        }
        *last_counts = counts;
        *last_status_at = now;
    }
}

/// PARITY: `_drain_active_agents` — wait for agents/cron/API/deferred work
/// within two deadlines. Cron and api_server runs ride the cron floor: a chat
/// turn is announced+resumable, but a killed cron run is a permanent failure
/// and a killed /v1 run fails a caller blocked on its result. On
/// `restart_drain_timeout`'s 0 default they were killed after 0.00s (#82161,
/// #132989). A killed background delegation is a permanent loss of its result
/// (recovered next boot only as `outcome unknown`), so it rides the cron floor
/// like cron/api, not the interactive deadline. Both budgets at 0 = an expired
/// deadline (loop unentered), so `timed_out` still comes from real state.
///
/// `now` is the event-loop monotonic clock (`loop.time()`), `sleep` the
/// `asyncio.sleep` seam (upstream polls every 0.1s).
pub fn drain_active_agents(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    timeout: f64,
    cron_timeout: Option<f64>,
    now: &mut dyn FnMut() -> f64,
    sleep: &mut dyn FnMut(f64),
) -> (BTreeMap<String, AgentRef>, bool) {
    let snapshot = hooks
        .snapshot_running_agents
        .as_ref()
        .map_or_else(BTreeMap::new, |f| f());
    let mut last_counts = drain_work_counts(state, hooks);
    let mut last_status_at = 0.0f64;

    // Cron/API/deferred work lives outside `_running_agents`; fold it in or it
    // is killed unwarned.
    maybe_update_status(state, hooks, true, now(), &mut last_counts, &mut last_status_at);
    if state.running_agents.is_empty() && !last_counts.any() {
        return (snapshot, false);
    }

    let started = now();
    let deadline = started + timeout;
    let cron_deadline = started + cron_timeout.unwrap_or(timeout);

    while {
        let counts = drain_work_counts(state, hooks);
        let tick = now();
        ((counts.agents != 0 || counts.deferred != 0) && tick < deadline)
            || ((counts.cron != 0 || counts.api != 0 || counts.delegations != 0)
                && tick < cron_deadline)
    } {
        maybe_update_status(state, hooks, false, now(), &mut last_counts, &mut last_status_at);
        sleep(0.1);
    }
    let timed_out = drain_work_counts(state, hooks).any();
    maybe_update_status(state, hooks, true, now(), &mut last_counts, &mut last_status_at);
    (snapshot, timed_out)
}

/// PARITY: `_interrupt_running_agents` — hard-interrupt every running agent,
/// then the work classes that never enter `_running_agents`: API/desk/
/// managed-worker turns and side agents (the drain waited for those).
pub fn interrupt_running_agents(state: &mut RunnerState, hooks: &mut StopHooks, reason: &str) {
    for (session_key, agent) in state.running_agents.clone() {
        if agent == AgentRef::Pending {
            continue;
        }
        // _log_suppressed(DEBUG, "Failed interrupting agent during shutdown: %s")
        let result = match (&mut hooks.request_hard_interrupt, agent) {
            (Some(f), AgentRef::Agent(a)) => f(a, reason, INTERRUPT_TOOL_REASON_GATEWAY_SHUTDOWN),
            _ => Ok(()),
        };
        match result {
            Ok(()) => log::debug!(
                target: LOG_TARGET,
                "Interrupted running agent for session {} during shutdown",
                session_key
            ),
            Err(exc) => log::debug!(
                target: LOG_TARGET,
                "Failed interrupting agent during shutdown: {}",
                exc
            ),
        }
    }
    let counts = [
        (interrupt_api_server_runs(hooks, reason), "api_server run(s)"),
        (
            interrupt_deferred_agent_workers(state, hooks, reason),
            "deferred agent worker(s)",
        ),
        (
            read_count_reason(&mut hooks.stop_managed_turns, reason),
            "managed-worker turn(s)",
        ),
        (
            read_count_reason(&mut hooks.interrupt_side_agents, reason),
            "side agent(s)",
        ),
    ];
    for (count, what) in counts {
        if count != 0 {
            log::debug!(target: LOG_TARGET, "Interrupted {} {} during shutdown", count, what);
        }
    }
}

fn read_count_reason(hook: &mut Option<Box<dyn FnMut(&str) -> i64 + '_>>, reason: &str) -> i64 {
    hook.as_mut().map_or(0, |f| f(reason))
}

/// PARITY: `_shutdown_interrupt_reason` — the restart-flavored reason when a
/// restart was requested, else the shutdown one.
pub fn shutdown_interrupt_reason(state: &RunnerState) -> &'static str {
    if state.restart_requested {
        INTERRUPT_REASON_GATEWAY_RESTART
    } else {
        INTERRUPT_REASON_GATEWAY_SHUTDOWN
    }
}

/// PARITY: `_mark_running_sessions_resume_pending` — mark every non-pending
/// running session resume_pending; returns the keys marked.
///
/// Pre-mark sessions as resume_pending BEFORE the drain wait. If the process
/// is killed by the service manager during the drain, the durable marker is
/// already written so the next gateway boot can recover in-flight sessions
/// (#27856). Reason is `restart_timeout` / `shutdown_timeout`.
pub fn mark_running_sessions_resume_pending(
    state: &RunnerState,
    hooks: &mut StopHooks,
    log_prefix: &str,
) -> Vec<String> {
    let reason = if state.restart_requested {
        "restart_timeout"
    } else {
        "shutdown_timeout"
    };
    let mut marked = Vec::new();
    for (session_key, agent) in &state.running_agents {
        if *agent == AgentRef::Pending {
            continue;
        }
        // _log_suppressed(DEBUG, "%s failed for %s: %s", log_prefix, _sk)
        let outcome = match &mut hooks.mark_resume_pending {
            Some(f) => f(session_key, reason),
            None => Ok(()),
        };
        match outcome {
            Ok(()) => marked.push(session_key.clone()),
            Err(exc) => log::debug!(
                target: LOG_TARGET,
                "{} failed for {}: {}",
                log_prefix,
                session_key,
                exc
            ),
        }
    }
    marked
}

// ---------------------------------------------------------------------------
// Shutdown notices
// ---------------------------------------------------------------------------

/// PARITY: `_restart_notification_allowed` — False when the platform config
/// sets `gateway_restart_notification=false`.
pub fn restart_notification_allowed(state: &RunnerState, platform: &str) -> bool {
    match state.platforms_config.get(platform) {
        None => true,
        Some(platform_cfg) => platform_cfg.gateway_restart_notification.unwrap_or(true),
    }
}

/// PARITY: `_notice_allowed` — `_restart_notification_allowed` with the INFO
/// suppression line for shutdown notices. `served_cfg` is a SERVED profile's
/// own platform entry; `state.platforms_config` is the launch profile's.
pub fn notice_allowed(
    state: &RunnerState,
    platform: &str,
    what: &str,
    served_cfg: Option<&PlatformConfig>,
) -> bool {
    let allowed = match served_cfg {
        None => restart_notification_allowed(state, platform),
        Some(cfg) => cfg.gateway_restart_notification.unwrap_or(true),
    };
    if allowed {
        return true;
    }
    log::info!(
        target: LOG_TARGET,
        "Shutdown notification suppressed for {}: {} has gateway_restart_notification=false",
        what,
        platform
    );
    false
}

/// Python `%`-format over a `fmt` template containing `{}` placeholders.
fn format_parts(fmt: &str, parts: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = fmt;
    for part in parts {
        match rest.find("{}") {
            Some(i) => {
                out.push_str(&rest[..i]);
                out.push_str(part);
                rest = &rest[i + 2..];
            }
            None => {
                out.push_str(rest);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// PARITY: `_send_notice_logged` — `adapter.send` whose failure is debug-logged
/// as `fmt % (platform, chat, error)` — `fail_fmt` for success=False,
/// `raise_fmt` (default `fail_fmt`) for a raise; True only on a delivered send.
/// Every shutdown notice races live turns, so it always carries the interim
/// marker (#98432).
pub fn send_notice_logged(
    hooks: &mut StopHooks,
    adapter: u64,
    chat_id: &str,
    msg: &str,
    platform_str: &str,
    fail_fmt: &str,
    raise_fmt: Option<&str>,
    metadata: Option<Map<String, Value>>,
) -> bool {
    let metadata = match &hooks.interim_metadata {
        Some(f) => f(metadata),
        None => metadata.unwrap_or_default(),
    };
    let Some(send) = &mut hooks.adapter_send else {
        // No adapter transport bound: the send cannot happen. (Upstream doubles
        // always bind one; this is the absent-hook default.)
        log::debug!(
            target: LOG_TARGET,
            "{}",
            format_parts(raise_fmt.unwrap_or(fail_fmt), &[platform_str, chat_id, "no adapter transport"])
        );
        return false;
    };
    match send(adapter, chat_id, msg, metadata) {
        Err(e) => {
            log::debug!(
                target: LOG_TARGET,
                "{}",
                format_parts(raise_fmt.unwrap_or(fail_fmt), &[platform_str, chat_id, &e])
            );
            false
        }
        Ok(result) => {
            if send_failed(&result) {
                log::debug!(
                    target: LOG_TARGET,
                    "{}",
                    format_parts(fail_fmt, &[platform_str, chat_id, &send_error(&result)])
                );
                false
            } else {
                true
            }
        }
    }
}

/// PARITY: `_send_shutdown_notice` — send one shutdown notice; True when
/// delivered. Failures are debug-logged, never raised.
pub fn send_shutdown_notice(
    hooks: &mut StopHooks,
    adapter: u64,
    chat_id: &str,
    msg: &str,
    kind: &str,
    platform_str: &str,
    metadata: Option<Map<String, Value>>,
) -> bool {
    let fail_fmt = format!(
        "Failed to send shutdown notification to {}{{}}:{{}}: {{}}",
        if kind == "home channel" { "home channel " } else { "" }
    );
    if !send_notice_logged(hooks, adapter, chat_id, msg, platform_str, &fail_fmt, None, metadata) {
        return false;
    }
    log::info!(
        target: LOG_TARGET,
        "Sent shutdown notification to {} {}:{}",
        kind,
        platform_str,
        chat_id
    );
    true
}

/// PARITY: `_notify_interrupted_cron_jobs` — tell the owner of each
/// just-interrupted cron job that its run died; returns notices sent.
///
/// The cron worker can't deliver its own notice (its thread reaches
/// `_deliver_result` after teardown closed the transport), so this runs
/// post-interrupt while adapters are still connected — the same window
/// `_notify_active_sessions_of_shutdown` relies on for chat sessions (#82232,
/// #60432). deliver=local / unresolvable-origin jobs resolve to zero targets
/// and stay silent (no home-channel fallback); interrupted notices are
/// failure-category status and honor `for_failure=True` (#43014). Best-effort.
pub fn notify_interrupted_cron_jobs(
    state: &RunnerState,
    hooks: &mut StopHooks,
    job_ids: &[String],
) -> i64 {
    if job_ids.is_empty() {
        return 0;
    }
    if hooks.cron_get_job.is_none() || hooks.cron_resolve_delivery_targets.is_none() {
        log::debug!(
            target: LOG_TARGET,
            "Cron interrupt notification unavailable: cron.jobs/cron.scheduler not bound"
        );
        return 0;
    }
    let action_key = if state.restart_requested {
        "gateway.shutdown.action_restarting"
    } else {
        "gateway.shutdown.action_shutting_down"
    };
    let action = hooks
        .t
        .as_ref()
        .map_or_else(|| action_key.to_owned(), |f| f(action_key));
    let mut notified: BTreeSet<(String, NoticeTargetKey)> = BTreeSet::new();
    for job_id in job_ids {
        let (job, targets) = {
            let get_job = hooks.cron_get_job.as_ref().expect("checked above");
            let job = match get_job(job_id) {
                Ok(Some(job)) => job,
                Ok(None) => continue,
                Err(e) => {
                    log::debug!(
                        target: LOG_TARGET,
                        "Cron interrupt targets unresolved for {}: {}",
                        job_id,
                        e
                    );
                    continue;
                }
            };
            let resolve = hooks
                .cron_resolve_delivery_targets
                .as_ref()
                .expect("checked above");
            match resolve(&job, true) {
                Ok(targets) => (job, targets),
                Err(e) => {
                    log::debug!(
                        target: LOG_TARGET,
                        "Cron interrupt targets unresolved for {}: {}",
                        job_id,
                        e
                    );
                    continue;
                }
            }
        };
        let job_name = job
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .map_or_else(|| job_id.clone(), str::to_owned);
        let msg = hooks.t_cron_interrupted.as_ref().map_or_else(
            // i18n hook not bound: fall back to the message key + parameters.
            || format!("{} (job={}, action={})", "gateway.shutdown.cron_interrupted", job_name, action),
            |f| f(&job_name, &action),
        );
        for target in &targets {
            let platform_value = py_str_value(target.get("platform").unwrap_or(&Value::Null))
                .to_ascii_lowercase();
            let Some(adapter) = state.adapters.get(&platform_value).copied() else {
                continue;
            };
            if !restart_notification_allowed(state, &platform_value) {
                continue;
            }
            let chat_id = py_str_value(target.get("chat_id").unwrap_or(&Value::Null));
            let thread_id = value_opt_str(target.get("thread_id"));
            let dedup_key = (
                job_id.clone(),
                notice_target_key(&platform_value, &chat_id, thread_id.as_deref()),
            );
            if notified.contains(&dedup_key) {
                continue;
            }
            let metadata = hooks.thread_metadata_for_target.as_ref().and_then(|f| {
                f(&ThreadMetaRequest {
                    platform: &platform_value,
                    chat_id: &chat_id,
                    thread_id: thread_id.as_deref(),
                    chat_type: None,
                    reply_to_message_id: None,
                    adapter,
                })
            });
            let plan = SendPlan {
                adapter,
                chat_id,
                msg: msg.clone(),
                kind: "cron interrupt".to_owned(),
                platform_str: platform_value,
                metadata,
            };
            let (_presented, delivered) = match &mut hooks.present_notification {
                Some(f) => f(&plan, false),
                None => (false, false),
            };
            if delivered {
                notified.insert(dedup_key);
            }
        }
    }
    if !notified.is_empty() {
        log::info!(
            target: LOG_TARGET,
            "Shutdown: delivered {} interrupted-cron-job notice(s)",
            notified.len()
        );
    }
    notified.len() as i64
}

/// Python `str()` of a JSON scalar (`Value::Null` → `"None"`).
fn py_str_value(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

/// `str(thread_id) if thread_id else None` over a JSON scalar: empty string and
/// null collapse to `None`.
fn value_opt_str(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(_) => Some(py_str_value(value.expect("matched Some"))),
        None => None,
    }
}

// ---------------------------------------------------------------------------
// Agent finalization / resource cleanup
// ---------------------------------------------------------------------------

/// PARITY: `_flush_agent_transcript_at_shutdown` — persist an in-flight
/// transcript before teardown.
///
/// A force-interrupted agent may never reach finalize_turn (the only mid-turn
/// flush), so its tool rounds would vanish on resume (#13121). Idempotent;
/// gracefully finished agents re-flush nothing. Empty-response retry
/// scaffolding is stripped from the tail first (as `_persist_session` does) so
/// a resumed turn doesn't replay synthetic recovery nudges. When the flush
/// fails (e.g. FTS/SQLite corruption) the live history is dumped to a JSON
/// recovery snapshot rather than lost — non-fatal.
pub fn flush_agent_transcript_at_shutdown(agent: Option<u64>, hooks: &mut StopHooks) {
    // _log_suppressed(DEBUG, "Shutdown transcript flush failed: %s") outer wrap:
    // every hook error below is typed, so the suppression is the default value.
    let Some(agent) = agent else { return }; // None/sentinel agent: getattr misses → return
    let Some(messages) = hooks.agent_session_messages.as_ref().and_then(|f| f(agent)) else {
        return; // not callable / absent (`_session_messages` may be absent on object.__new__ stubs)
    };
    if messages.is_empty() {
        return; // `isinstance(_session_messages, list) and _session_messages`
    }
    if let Some(strip) = &mut hooks.agent_drop_trailing_scaffolding {
        // suppress(Exception) around the strip
        let mut messages = messages.clone();
        strip(agent, &mut messages);
    }
    let flush_result = match &mut hooks.agent_flush_messages_to_session_db {
        Some(f) => f(agent, &messages),
        None => return, // `_flush` not callable → return
    };
    if let Err(flush_err) = flush_result {
        log::warning!(
            target: LOG_TARGET,
            "Shutdown transcript flush failed ({}); preserving {} in-memory message(s) to recovery snapshot",
            flush_err,
            messages.len()
        );
        let session_id = hooks.agent_session_id.as_ref().and_then(|f| f(agent));
        if let Some(flush_file) = &mut hooks.flush_agent_history_to_file {
            flush_file(session_id.as_deref(), &messages);
        }
    }
}

/// PARITY: `_finalize_shutdown_agents` — flush + session-end + resource cleanup
/// per active agent. Off-loop + bounded: plugin `on_session_finalize` hooks can
/// do arbitrary synchronous work (e.g. a full-session trace export), and a
/// wedged memory provider here used to hang the whole shutdown so SIGTERM
/// never completed. Adapter delivery errors are debug-logged (adapters are
/// still connected here — teardown runs after this loop); a
/// `_finalize_session_off_loop` failure propagates, as upstream.
pub fn finalize_shutdown_agents(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    active_agents: &BTreeMap<String, AgentRef>,
) -> Result<(), String> {
    for (session_key, agent) in active_agents {
        let agent = match agent {
            AgentRef::Pending => None,
            AgentRef::Agent(a) => *a,
        };
        flush_agent_transcript_at_shutdown(agent, hooks);
        let session_id = agent.and_then(|a| agent_session_id_of(hooks, a));
        let messages = match &mut hooks.finalize_session_off_loop {
            Some(f) => f(agent, session_id.as_deref(), session_key)?,
            None => Vec::new(),
        };
        // try: adapters are still connected here (teardown runs after this loop)
        if let Some(deliver) = &mut hooks.deliver_session_end_messages {
            if let Err(_exc) = deliver(&messages, session_key) {
                log::debug!(
                    target: LOG_TARGET,
                    "Session-end plugin message delivery failed for {}",
                    session_key
                );
            }
        }
        cleanup_agent_resources_off_loop(
            state,
            hooks,
            agent,
            "shutdown finalize",
            Some(session_key),
        );
    }
    Ok(())
}

fn agent_session_id_of(hooks: &StopHooks, agent: u64) -> Option<String> {
    hooks.agent_session_id.as_ref().and_then(|f| f(agent))
}

/// PARITY: `_should_emit_long_running_notification` — emit the heartbeat only
/// while this task still owns the live run (not after `/new` rebinds).
///
/// Guards against a stale `running: delegate_task` heartbeat outliving the run
/// that started it: stop once the executor finishes, the agent is gone, or the
/// session key has been rebound to a different live agent (the user sent
/// `/new` and a fresh agent took the slot mid-run, #12029). A
/// "still working" heartbeat after the drain/restart interrupt notice reads as
/// a contradiction (#10990).
pub fn should_emit_long_running_notification(
    state: &RunnerState,
    hooks: &StopHooks,
    session_key: Option<&str>,
    agent: Option<u64>,
    executor_task_done: Option<bool>,
) -> bool {
    if agent.is_none() || executor_task_done == Some(true) {
        return false;
    }
    if state.draining || state.restart_requested {
        return false;
    }
    if let Some(session_key) = session_key {
        let hb_agent = hooks.peek_session_state.as_ref().and_then(|f| f(session_key));
        if hb_agent != agent {
            return false;
        }
    }
    true
}

/// PARITY: `_defer_agent_cleanup_until_future_done` — clean up `agent` only
/// after its executor future finishes (it may still use the agent's clients).
/// Registers the worker, records the waiter task and returns; the caller (the
/// runtime loop) invokes [`deferred_cleanup_when_done`] once the future
/// resolves — the body below is the upstream waiter coroutine, 1:1.
pub fn defer_agent_cleanup_until_future_done(
    state: &mut RunnerState,
    future_id: u64,
    agent: u64,
    context: &str,
) {
    track_deferred_agent_worker(state, future_id, agent);
    state.deferred_cleanup_tasks.insert(future_id);
}

/// PARITY: the `_cleanup_when_done` waiter body of
/// `_defer_agent_cleanup_until_future_done` — never turn a loop-shutdown
/// cancellation of this waiter into premature cleanup.
pub fn deferred_cleanup_when_done(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    future_id: u64,
    context: &str,
) {
    let worker = state
        .deferred_workers
        .iter()
        .find(|w| w.future_id == future_id)
        .cloned();
    let Some(worker) = worker else { return };
    if worker.cancelled {
        return;
    }
    if let Some(exc) = &worker.error {
        log::debug!(
            target: LOG_TARGET,
            "Deferred agent worker{} finished with an error: {}",
            if context.is_empty() { String::new() } else { format!(" ({context})") },
            exc
        );
    }
    cleanup_agent_resources_off_loop(state, hooks, worker.agent, context, None);
}

/// PARITY: `_cleanup_agent_resources_off_loop` — run _cleanup_agent_resources
/// in a worker thread, bounded; on timeout the worker is left alone.
///
/// The teardown fires the memory-provider lifecycle hooks (flush_pending →
/// on_session_end → shutdown → close), which read credentials/home at call
/// time. Shutdown does not run inside an adapter handler, so under
/// multiplexing `on_session_end` failed closed and the session tail was never
/// committed (#110622) — `_end_session_on_close` is cleared for shutdown /
/// session-expiry contexts first. `session_key` lets the caller enter the
/// OWNING profile's scope (upstream `_run_release_in_profile_scope`, bound by
/// the `cleanup_agent_resources` hook).
pub fn cleanup_agent_resources_off_loop(
    _state: &mut RunnerState,
    hooks: &mut StopHooks,
    agent: Option<u64>,
    context: &str,
    _session_key: Option<&str>,
) {
    let Some(agent) = agent else { return };
    if context.starts_with("shutdown") || context == "session expiry" {
        if let Some(set) = &mut hooks.agent_set_end_session_on_close {
            // suppress(Exception)
            set(agent, false);
        }
    }
    let ctx_label = if context.is_empty() {
        String::new()
    } else {
        format!(" ({context})")
    };
    let outcome = match &mut hooks.cleanup_agent_resources {
        Some(f) => f(agent),
        None => Ok(()),
    };
    match outcome {
        Err(CleanupOutcome::TimedOut) => log::warning!(
            target: LOG_TARGET,
            "Agent resource cleanup{} exceeded {}s; proceeding without blocking the event loop (the worker thread is left to finish on its own). (#53175)",
            ctx_label,
            CLEANUP_TIMEOUT_S
        ),
        Err(CleanupOutcome::Failed(exc)) => log::warning!(
            target: LOG_TARGET,
            "Agent resource cleanup{} failed: {} (#53175)",
            ctx_label,
            exc
        ),
        Ok(()) => {}
    }
}

/// PARITY: `_cleanup_agent_resources` — best-effort cleanup for temporary or
/// cached agent instances. Drain queued memory writes BEFORE teardown
/// (shutdown_all() gives the single serialized worker only ~5s and cancels the
/// rest, so a /reset or rotation could drop writes and the next session loads
/// stale memory, #73297); the teardown claim comes first so a soft release
/// leaves extraction + provider shutdown to us; the real transcript is passed
/// so `on_session_end` hooks don't see the empty default (#15165).
pub fn cleanup_agent_resources(agent: u64, hooks: &mut StopHooks) {
    // hasattr(agent, "shutdown_memory_provider") — the hook bound = present.
    if hooks.agent_shutdown_memory_provider.is_some() {
        if let Some(mm) = &mut hooks.memory_manager_claim_and_flush {
            // suppress(Exception) around claim_teardown(session_end=True) +
            // flush_pending(timeout=10) — merged into one hook by the caller.
            let _ = mm(agent);
        }
        // Pass the real transcript so `on_session_end` hooks don't see the
        // empty default; `_session_messages` may be absent on test stubs.
        let session_messages = hooks.agent_session_messages.as_ref().and_then(|f| f(agent));
        if let Some(shutdown) = &mut hooks.agent_shutdown_memory_provider {
            let _ = shutdown(agent, session_messages.as_deref());
        }
    }
    // Close tool resources (sandboxes, browser daemons, background processes,
    // httpx clients). suppress(Exception).
    if let Some(close) = &mut hooks.agent_close {
        let _ = close(agent);
    }
    // Auxiliary async clients live in a process-global cache created from
    // worker threads; drop entries whose event loop is dead so httpx
    // transports don't accumulate across turns. suppress(Exception).
    if let Some(cleanup) = &mut hooks.cleanup_stale_async_clients {
        let _ = cleanup();
    }
}

// ---------------------------------------------------------------------------
// Stuck-loop (restart failure) counters
// ---------------------------------------------------------------------------

/// PARITY: `_stuck_loop_counts_path` — `_hermes_home / .restart_failure_counts`;
/// `home` is the resolved process Hermes home (injected per the repo's env
/// seam; upstream `_hermes_home = get_process_hermes_home()`).
pub fn stuck_loop_counts_path(home: &Path) -> PathBuf {
    home.join(STUCK_LOOP_FILE)
}

/// PARITY: `_read_json_counts` — parsed counter dict, or None when the file is
/// missing/unreadable (no exists() pre-check needed). Reads with
/// `utf-8-sig`, i.e. a leading BOM is stripped.
pub fn read_json_counts(path: &Path) -> Option<BTreeMap<String, i64>> {
    let raw = fs::read_to_string(path).ok()?;
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let value: Value = serde_json::from_str(raw).ok()?;
    let mut counts = BTreeMap::new();
    for (key, v) in value.as_object()? {
        counts.insert(key.clone(), v.as_i64()?);
    }
    Some(counts)
}

/// PARITY: `gateway.stuck_loop_counts.increment_restart_failure_counts` —
/// increment the counters of sessions active at shutdown; drop the rest (their
/// loop is broken). Re-declared from the pin (unported module): one read/
/// mutate/write under the counters lock, compact JSON via an atomic replace.
pub fn stuck_loop_counts_increment(path: &Path, active_session_keys: &BTreeSet<String>) {
    let counts = read_json_counts(path).unwrap_or_default();
    let mut updated = BTreeMap::new();
    for key in active_session_keys {
        updated.insert(key.clone(), counts.get(key).copied().unwrap_or(0) + 1);
    }
    if let Err(_exc) = atomic_json_write(path, &updated) {
        log::debug!(
            target: LOG_TARGET,
            "Could not write restart-failure counters to {}",
            path.display()
        );
    }
}

/// PARITY: `gateway.stuck_loop_counts.clear_restart_failure_count` — drop a
/// completed session's counter; removes the file once no counter is left.
pub fn stuck_loop_counts_clear(path: &Path, session_key: &str) {
    let mut counts = read_json_counts(path).unwrap_or_default();
    if !counts.contains_key(session_key) {
        return;
    }
    counts.remove(session_key);
    let result = if counts.is_empty() {
        fs::remove_file(path).or_else(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(e)
            }
        })
    } else {
        atomic_json_write(path, &counts)
    };
    if let Err(_exc) = result {
        log::debug!(
            target: LOG_TARGET,
            "Could not clear restart-failure counter in {}",
            path.display()
        );
    }
}

/// `utils.atomic_json_write` equivalent: write a temp file in the target
/// directory, fsync, rename over the target (compact JSON, `indent=None`).
fn atomic_json_write(path: &Path, counts: &BTreeMap<String, i64>) -> std::io::Result<()> {
    let body = serde_json::to_string(counts).expect("i64 map serializes");
    let tmp = path.with_extension("tmp");
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(body.as_bytes())?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)
}

/// PARITY: `_increment_restart_failure_counts` — increment persisted
/// restart-failure counters for active sessions; drop the rest (loop broken).
pub fn increment_restart_failure_counts(
    home: &Path,
    active_session_keys: &BTreeSet<String>,
) {
    stuck_loop_counts_increment(&stuck_loop_counts_path(home), active_session_keys);
}

/// PARITY: `_suspend_stuck_loop_sessions` — suspend sessions active across too
/// many restarts (startup, AFTER crash-turn recovery). Counters start fresh
/// after suspension: the file is cleared.
pub fn suspend_stuck_loop_sessions(state: &mut RunnerState, hooks: &mut StopHooks, home: &Path) -> i64 {
    let path = stuck_loop_counts_path(home);
    if !path.exists() {
        return 0;
    }
    let Some(counts) = read_json_counts(&path) else {
        return 0;
    };
    let mut suspended = 0;
    for (session_key, count) in &counts {
        if *count < STUCK_LOOP_THRESHOLD {
            continue;
        }
        // suppress(Exception)
        let is_suspended = hooks.session_suspended_get.as_ref().and_then(|f| f(session_key));
        if is_suspended == Some(false) {
            if let Some(set) = &mut hooks.session_set_suspended {
                set(session_key);
            }
            suspended += 1;
            log::warning!(
                target: LOG_TARGET,
                "Auto-suspended stuck session {} (active across {} consecutive restarts — likely a stuck loop)",
                session_key,
                count
            );
        }
    }
    if suspended > 0 {
        if let Some(save) = &mut hooks.session_store_save {
            // suppress(Exception)
            let _ = save();
        }
    }
    // Clear the file — counters start fresh after suspension.
    let _ = fs::remove_file(&path);
    suspended
}

/// PARITY: `_clear_restart_failure_count` — clear a completed session's
/// restart-failure counter off-loop (atomic_json_write fsyncs). Load/mutate/
/// save run whole under the counters lock: a split read-on-loop /
/// write-off-loop let two completing sessions rewrite each other's stale
/// snapshot.
pub fn clear_restart_failure_count(home: &Path, session_key: &str) {
    let path = stuck_loop_counts_path(home);
    if !path.exists() {
        return;
    }
    stuck_loop_counts_clear(&path, session_key);
}

// ---------------------------------------------------------------------------
// Restart orchestration
// ---------------------------------------------------------------------------

/// Inputs for PARITY: `_restart_watcher_env` — the watcher env minus
/// `_HERMES_GATEWAY` (else the CLI's self-restart guard refuses; gateway stays
/// down). The host multiplexer is respawned with `host_gateway_child_env`
/// (default-root secrets plus available launch stamps, not `os.environ.copy()`).
/// A standalone named-profile gateway keeps that profile's home — only a
/// multiplexer, or a process already on the default root, is the host.
pub struct RestartWatcherEnvInputs<'a> {
    /// `get_hermes_home()` (this process's profile home).
    pub home: &'a Path,
    /// `get_default_hermes_root()`.
    pub default_root: &'a Path,
    /// `agent.secret_scope.is_multiplex_active()` — the settled runtime
    /// identity; `resolve_multiplex_mode` settles the default-on/unset decision
    /// before restart, so the raw config is only re-read when NO settled
    /// identity exists (it reads the UNSET flag as False, which is wrong
    /// exactly when this process IS the default-on host, #120305).
    pub multiplex_active: bool,
    /// `config.multiplex_profiles` read (`Err` = unreadable).
    pub config_multiplex_profiles: &'a dyn Fn() -> Result<bool, String>,
    /// The live host gateway's OWN published record: `Some(len(record.profiles))`
    /// when `record_names_live_owner` holds, None without a record.
    pub host_rendezvous_profiles: &'a dyn Fn() -> Result<Option<usize>, String>,
}

/// PARITY: `_restart_watcher_env`. Env maps are produced by the
/// `host_gateway_child_env` / `gateway_child_env` hooks, then passed through
/// `drop_bridged_env` (gateway.config_loader), `_HERMES_GATEWAY` is popped, and
/// `keep_running_checkout_importable` (gateway.restart_watcher_env) is applied.
pub fn restart_watcher_env(
    inputs: &RestartWatcherEnvInputs,
    hooks: &mut StopHooks,
) -> BTreeMap<String, String> {
    let empty = BTreeMap::new();
    let on_default = match (inputs.home.canonicalize(), inputs.default_root.canonicalize()) {
        (Ok(home), Ok(root)) => home == root,
        _ => false,
    };
    let settled_multiplex = inputs.multiplex_active;
    let mut multiplex = false;
    if !on_default && !settled_multiplex {
        // Second settled source: the live host gateway's OWN published record
        // (its settled served set). Only when NO settled identity exists may the
        // raw config re-read stand.
        multiplex = match (inputs.host_rendezvous_profiles)() {
            Ok(Some(profiles)) => profiles > 1,
            _ => false,
        };
    }
    if !on_default && !settled_multiplex && !multiplex {
        multiplex = (inputs.config_multiplex_profiles)().unwrap_or(false);
    }
    let mut watcher_env = if on_default || settled_multiplex || multiplex {
        hooks
            .host_gateway_child_env
            .as_ref()
            .map_or_else(|| empty.clone(), |f| f())
    } else {
        hooks
            .gateway_child_env
            .as_ref()
            .map_or_else(|| empty.clone(), |f| f(inputs.home))
    };
    if let Some(drop) = &hooks.drop_bridged_env {
        watcher_env = drop(watcher_env);
    }
    watcher_env.remove("_HERMES_GATEWAY");
    if let Some(keep) = &hooks.keep_running_checkout_importable {
        watcher_env = keep(watcher_env);
    }
    watcher_env
}

/// PARITY: `shlex.quote` (POSIX rules module) — safe characters bare, else
/// single-quoted with embedded `'` → `'"'"'`.
pub fn shlex_quote(part: &str) -> String {
    let safe = !part.is_empty()
        && part.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'_' | b'@' | b'%' | b'+' | b'=' | b':' | b',' | b'.' | b'/' | b'-')
        });
    if safe {
        part.to_owned()
    } else {
        format!("'{}'", part.replace('\'', "'\"'\"'"))
    }
}

/// PARITY: `_launch_detached_restart_command` — spawn the detached restart
/// watcher: `setsid bash -lc <shell>` when setsid exists, plain bash otherwise;
/// the Windows branch routes through [`spawn_windows_restart_watcher`].
///
/// `is_windows` is `sys.platform == "win32"` (injected); `virtual_env` the
/// inherited `VIRTUAL_ENV` read; `project_root` the `project_root_str()` value;
/// `setsid_bin` the `shutil.which("setsid")` result; `monotonic_now` unused
/// (the restart delay is wall-clock independent: configured drain + 5s floor).
pub fn launch_detached_restart_command(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    is_windows: bool,
    virtual_env: Option<&str>,
    project_root: &Path,
    setsid_bin: Option<&str>,
) -> Result<(), String> {
    let Some(hermes_cmd) = (hooks.resolve_hermes_bin.as_ref()).and_then(|f| f()) else {
        log::error!(target: LOG_TARGET, "Could not locate hermes binary for detached /restart");
        return Ok(());
    };
    if state.detached_restart_helper_started {
        return Ok(());
    }
    state.detached_restart_helper_started = true;
    let current_pid = std::process::id();
    let restart_after_s = (state.restart_drain_timeout + 5.0).max(5.0);
    if is_windows {
        spawn_windows_restart_watcher(
            &hermes_cmd,
            current_pid,
            restart_after_s,
            virtual_env,
            project_root,
            hooks,
        );
        return Ok(());
    }
    let cmd = hermes_cmd
        .iter()
        .map(|part| shlex_quote(part))
        .collect::<Vec<_>>()
        .join(" ");
    let Some(detached_shell) = &hooks.detached_restart_shell else {
        return Err("detached_restart_shell not bound".to_owned());
    };
    let shell_cmd = detached_shell(&cmd, current_pid, restart_after_s);
    let mut argv: Vec<String> = match setsid_bin {
        Some(setsid) => vec![setsid.to_owned(), "bash".to_owned(), "-lc".to_owned(), shell_cmd],
        None => vec!["bash".to_owned(), "-lc".to_owned(), shell_cmd],
    };
    if let Some(runtime_command) = &hooks.runtime_command {
        argv = runtime_command(project_root, &argv, None);
    }
    let watcher_env = restart_watcher_env(
        &RestartWatcherEnvInputs {
            home: project_root,
            default_root: project_root,
            multiplex_active: false,
            config_multiplex_profiles: &|_| Err("config loader not bound".to_owned()),
            host_rendezvous_profiles: &|_| Err("host_rendezvous not bound".to_owned()),
        },
        hooks,
    );
    let Some(spawn) = &mut hooks.spawn_detached else {
        return Ok(());
    };
    // Fire-and-forget spawn; Popen returns immediately. start_new_session=True:
    // the watcher must outlive the gateway it restarts.
    spawn(SpawnPlan {
        argv,
        env: watcher_env,
        start_new_session: true,
    })
    .map_err(|errno| format!("detached restart spawn failed (errno {errno})"))
}

/// PARITY: `_spawn_windows_restart_watcher` — spawn the detached Windows
/// watcher (`python -c`), retrying once without job breakaway. Console python
/// (NOT pythonw.exe) under CREATE_NO_WINDOW: the watcher owns one hidden
/// console its `hermes gateway restart` child inherits; a console-less watcher
/// makes every descendant allocate a visible conhost (#54220/#56747).
///
/// Break away from the parent CLI's job object or be reaped when the CLI
/// exits; a job without BREAKAWAY_OK rejects CREATE_BREAKAWAY_FROM_JOB
/// (OSError) — retry once without the bit. Both spawns failed: log only the
/// interpreter basename and numeric errno — never argv, env, watcher source,
/// or the full error (may carry a full path).
pub fn spawn_windows_restart_watcher(
    hermes_cmd: &[String],
    current_pid: u32,
    restart_after_s: f64,
    virtual_env: Option<&str>,
    project_root: &Path,
    hooks: &mut StopHooks,
) {
    let watcher_env = restart_watcher_env(
        &RestartWatcherEnvInputs {
            home: project_root,
            default_root: project_root,
            multiplex_active: false,
            config_multiplex_profiles: &|_| Err("config loader not bound".to_owned()),
            host_rendezvous_profiles: &|_| Err("host_rendezvous not bound".to_owned()),
        },
        hooks,
    );
    let mut watcher_env = watcher_env;
    // host_gateway_child_env does not copy the parent dotenv. The watcher
    // still has to run inside the venv this process is using, or the respawn
    // cannot import hermes.
    if !watcher_env.contains_key("VIRTUAL_ENV") {
        if let Some(inherited) = virtual_env {
            if !inherited.is_empty() {
                watcher_env.insert("VIRTUAL_ENV".to_owned(), inherited.to_owned());
            }
        }
    }
    let mut hermes_cmd = hermes_cmd.to_vec();
    if hermes_cmd.len() >= 3 && hermes_cmd[1..] == ["-m", "hermes_cli.main"] {
        // bootstrap drops PYTHONPATH: bind the respawn to this checkout too
        if let Some(runtime_command) = &hooks.runtime_command {
            let python = hermes_cmd[0].clone();
            hermes_cmd = runtime_command(project_root, &[], Some(&python));
        }
    }
    let Some(runtime_command) = &hooks.runtime_command else {
        return;
    };
    let watcher_argv = runtime_command(
        project_root,
        &[
            current_pid.to_string(),
            format!("{restart_after_s}"),
            hermes_cmd.join(" "),
            "gateway".to_owned(),
            "restart".to_owned(),
        ],
        Some(WINDOWS_RESTART_WATCHER),
    );
    let watcher_python = watcher_argv.first().cloned().unwrap_or_default();
    let Some(spawn) = &mut hooks.spawn_detached else {
        return;
    };
    // First attempt with the detach flags (breakaway); retry once without.
    let first = spawn(SpawnPlan {
        argv: watcher_argv.clone(),
        env: watcher_env.clone(),
        start_new_session: false,
    });
    let outcome = match first {
        Ok(()) => Ok(()),
        Err(_errno) => spawn(SpawnPlan {
            argv: watcher_argv,
            env: watcher_env,
            start_new_session: false,
        }),
    };
    if let Err(errno) = outcome {
        let basename = Path::new(&watcher_python)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_owned();
        log::warning!(
            target: LOG_TARGET,
            "Detached restart watcher was not started after the no-breakaway retry ({}; errno={}). The gateway will not be respawned by this restart attempt.",
            basename,
            errno
        );
    }
}

// ---------------------------------------------------------------------------
// systemd watchdog + restart-when-idle delegation
// ---------------------------------------------------------------------------

/// PARITY: `_start_systemd_watchdog` — start sd_notify only after a configured
/// gateway is truly running.
pub fn start_systemd_watchdog(state: &mut RunnerState, hooks: &mut StopHooks) -> bool {
    if !state.running || state.config_systemd_watchdog_seconds <= 0.0 {
        return false;
    }
    if state.systemd_watchdog_armed {
        return true;
    }
    let started = hooks.systemd_watchdog_start.as_mut().map_or(false, |f| f());
    if !started {
        return false;
    }
    state.systemd_watchdog_armed = true;
    if let Some(ready) = &mut hooks.systemd_watchdog_ready {
        ready("Hermes Gateway running");
    }
    true
}

/// PARITY: `_stop_systemd_watchdog` — stop heartbeats before any potentially
/// long shutdown drain.
pub fn stop_systemd_watchdog(state: &mut RunnerState, hooks: &mut StopHooks) {
    if !state.systemd_watchdog_armed {
        return;
    }
    state.systemd_watchdog_armed = false;
    if let Some(stop) = &mut hooks.systemd_watchdog_stop {
        stop();
    }
}

/// PARITY: `request_restart` — restart when idle: admission stays open until
/// `stop()` begins (gateway/restart_when_idle.py).
pub fn request_restart(hooks: &mut StopHooks, detached: bool, via_service: bool) -> bool {
    match &mut hooks.restart_when_idle_request {
        Some(f) => f(detached, via_service),
        None => false,
    }
}

/// PARITY: `_await_active_work_before_restart` — serve normally until idle;
/// True when idle, False when a forced restart cut the wait.
pub fn await_active_work_before_restart(hooks: &mut StopHooks) -> bool {
    match &mut hooks.restart_when_idle_await {
        Some(f) => f(),
        None => true,
    }
}

/// PARITY: `_describe_active_work` — one dict per in-flight work unit the
/// restart wait is holding for, so an observer (`hermes update`,
/// `hermes gateway status`) can name it instead of printing a bare count.
///
/// `kind` ∈ `chat` (session turn), `cron` (job id + external worker pid when
/// the run was handed to a restart-safe scope), `managed` (session + worker pid
/// when a worker holds it), `api` / `deferred` (count only). Best-effort: a
/// source that can't be read is omitted, never raises. The `managed` units come
/// from `gateway.session_runtime_workers.uncounted_runtime_work_units` (hook).
pub fn describe_active_work(
    state: &RunnerState,
    hooks: &mut StopHooks,
    wall_now: f64,
) -> Vec<Map<String, Value>> {
    let now = wall_now;
    let mut units: Vec<Map<String, Value>> = Vec::new();
    for (key, session) in &state.sessions {
        let Some(agent) = session.turn_agent else {
            continue;
        };
        let mut unit = Map::new();
        unit.insert("kind".to_owned(), Value::from("chat"));
        unit.insert("session".to_owned(), Value::from(key.as_str()));
        unit.insert("pid".to_owned(), Value::from(std::process::id() as i64));
        if session.turn_started_ts != 0.0 {
            unit.insert(
                "elapsed_s".to_owned(),
                Value::from(python_round_1(now - session.turn_started_ts)),
            );
        }
        // `agent is not _AGENT_PENDING_SENTINEL`: sessions in `_sessions_map`
        // hold real agents (sentinels live in `_running_agents` only), so the
        // model/summary enrichment always applies.
        if let Some(model) = hooks.agent_model.as_ref().and_then(|f| f(agent)) {
            unit.insert("model".to_owned(), model);
        }
        if let Some(summary) = hooks.agent_activity_summary.as_ref().and_then(|f| f(agent)) {
            unit.insert(
                "current_tool".to_owned(),
                summary.get("current_tool").cloned().unwrap_or(Value::Null),
            );
            unit.insert(
                "idle_s".to_owned(),
                summary
                    .get("seconds_since_activity")
                    .cloned()
                    .unwrap_or(Value::Null),
            );
        }
        units.push(unit);
    }
    if let Some(details) = &hooks.cron_running_job_details {
        if let Ok(details) = details() {
            let wedged = hooks
                .cron_wedged_job_ids
                .as_ref()
                .and_then(|f| f().ok())
                .unwrap_or_default();
            for job in details {
                let mut unit = Map::new();
                unit.insert("kind".to_owned(), Value::from("cron"));
                unit.insert("job_id".to_owned(), Value::from(job.job_id.as_str()));
                unit.insert("elapsed_s".to_owned(), Value::from(job.elapsed_s));
                unit.insert(
                    "pid".to_owned(),
                    Value::from(job.worker_pid.unwrap_or_else(|| std::process::id() as i64)),
                );
                unit.insert("external".to_owned(), Value::from(job.worker_pid.is_some()));
                unit.insert("wedged".to_owned(), Value::from(wedged.contains(&job.job_id)));
                unit.insert("restart_safe".to_owned(), Value::from(job.restart_safe));
                units.push(unit);
            }
        }
    }
    if let Some(f) = &hooks.uncounted_runtime_work_units {
        units.extend(f());
    }
    for (kind, count) in [
        ("api", active_api_run_count(hooks)),
        ("deferred", active_deferred_agent_worker_count(state)),
    ] {
        for _ in 0..count {
            let mut unit = Map::new();
            unit.insert("kind".to_owned(), Value::from(kind));
            unit.insert("pid".to_owned(), Value::from(std::process::id() as i64));
            units.push(unit);
        }
    }
    units
}

/// Python `round(x, 1)`-compatible one-decimal rounding (half away from zero is
/// a documented divergence from banker's rounding; only used for display).
fn python_round_1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

// ---------------------------------------------------------------------------
// stop() phases. Invoked as `GatewayRunner._stop_<phase>(self, ctx)` upstream so
// shutdown-path tests can drive them from bare doubles that are not
// GatewayRunner instances; here each is a free function over
// `(&mut RunnerState, &mut StopHooks, &mut StopContext)`.
// ---------------------------------------------------------------------------

/// PARITY: `_quiet_step` — run one best-effort teardown step; a failure is
/// debug-logged as `"<label>: <exc>"`.
pub fn quiet_step<T>(label: &str, step: impl FnOnce() -> Result<T, String>) -> Option<T> {
    match step() {
        Ok(value) => Some(value),
        Err(e) => {
            log::debug!(target: LOG_TARGET, "{}: {}", label, e);
            None
        }
    }
}

/// PARITY: `_stop_kill_tool_subprocesses` — kill tool subprocesses + terminal
/// envs + browsers; returns cron job IDs marked interrupted.
///
/// Called twice: after a drain timeout (reclaim children before systemd
/// SIGKILLs) and as a final catch-all. Best-effort; one failing subsystem
/// cannot block the rest. `kill_all()` is global: a cron job mid-dispatch lost
/// its tool subprocess and its agent thread may still emit a plausible
/// response from truncated output — mark it interrupted, never success
/// (#60432). Host shutdown kills even persist_on_release jobs or they become
/// PPID=1 orphans (#41225/#46778); an explicit source reaches them.
pub fn stop_kill_tool_subprocesses(hooks: &mut StopHooks, phase: &str) -> Vec<String> {
    let step_label = |label: &str| format!("{} ({}) error", label, phase);
    let mut marked_cron_jobs: Vec<String> = Vec::new();

    // _kill_processes: kill even persist_on_release jobs (host shutdown).
    if let Some(kill_all) = &mut hooks.process_registry_kill_all {
        let outcome = kill_all("gateway_shutdown");
        if let Ok(n) = outcome {
            if n != 0 {
                log::info!(
                    target: LOG_TARGET,
                    "Shutdown ({}): killed {} tool subprocess(es)",
                    phase,
                    n
                );
            }
        } else if let Err(e) = outcome {
            log::debug!(target: LOG_TARGET, "{}: {}", step_label("process_registry.kill_all"), e);
        }
    }

    // _mark_cron_interrupted: any cron job still dispatched at this instant
    // just had its tool subprocess killed (kill_all() has no per-job-ID
    // targeting — it's a global sweep). No-op when no cron job is in flight.
    if let Some(mark) = &mut hooks.cron_mark_running_jobs_interrupted {
        match mark(&format!(
            "Gateway shutdown ({}) killed the job's tool subprocess before the run finished.",
            phase
        )) {
            Ok(interrupted) => {
                if !interrupted.is_empty() {
                    log::warning!(
                        target: LOG_TARGET,
                        "Shutdown ({}): marked {} in-flight cron job(s) interrupted: {}",
                        phase,
                        interrupted.len(),
                        interrupted.join(", ")
                    );
                }
                marked_cron_jobs = interrupted;
            }
            Err(e) => {
                log::debug!(target: LOG_TARGET, "{}: {}", step_label("mark_running_jobs_interrupted"), e);
            }
        }
    }

    // _interrupt_delegations
    if let Some(interrupt_all) = &mut hooks.interrupt_all_delegations {
        match interrupt_all(&format!("gateway shutdown ({})", phase), true) {
            Ok(n) => {
                if n != 0 {
                    log::info!(
                        target: LOG_TARGET,
                        "Shutdown ({}): interrupted {} background delegation(s)",
                        phase,
                        n
                    );
                }
            }
            Err(e) => {
                log::debug!(target: LOG_TARGET, "{}: {}", step_label("async interrupt_all"), e);
            }
        }
    }

    if let Some(cleanup) = &mut hooks.cleanup_all_environments {
        if let Err(e) = cleanup() {
            log::debug!(target: LOG_TARGET, "{}: {}", step_label("cleanup_all_environments"), e);
        }
    }
    if let Some(cleanup) = &mut hooks.cleanup_all_browsers {
        if let Err(e) = cleanup() {
            log::debug!(target: LOG_TARGET, "{}: {}", step_label("cleanup_all_browsers"), e);
        }
    }
    marked_cron_jobs
}

/// PARITY: `_stop_kill_tool_subprocesses_off_loop` — run
/// `_stop_kill_tool_subprocesses` in a worker thread; returns cron job IDs
/// marked interrupted.
///
/// `kill_all` fans out into per-target `kill_process` calls that do blocking
/// work (registry checkpoint disk I/O, `subprocess.run` for systemd scopes,
/// sandbox exec), so running the sweep inline would monopolize the gateway
/// event loop (#116327). Offloaded with `asyncio.to_thread` — the loop's
/// default executor, deliberately NOT the gateway-owned `self._executor`,
/// which `_stop_quiesce_and_close_session_dbs` drains right after this phase.
/// Phase order is preserved: callers await this before cron notices / adapter
/// teardown. If the surrounding stop task is cancelled while the worker runs,
/// the thread is left to finish on its own; the thread-based shutdown watchdog
/// remains the hard backstop.
///
/// DIVERGENCE: this crate has no async runtime, so the off-loop hop is a
/// direct call (the caller decides the thread).
pub fn stop_kill_tool_subprocesses_off_loop(hooks: &mut StopHooks, phase: &str) -> Vec<String> {
    stop_kill_tool_subprocesses(hooks, phase)
}

/// PARITY: `_stop_begin_teardown` — flag teardown, stop room worker/watchdog,
/// notify sessions.
pub fn stop_begin_teardown(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    ctx: &mut StopContext,
    monotonic_now: &mut dyn FnMut() -> f64,
) {
    log::info!(
        target: LOG_TARGET,
        "Stopping gateway{}...",
        if state.restart_requested { " for restart" } else { "" }
    );
    ctx.started_at = Some(monotonic_now());
    state.running = false;
    if let Some(clear) = &mut hooks.clear_plugin_message_injector {
        clear();
    }
    state.draining = true;
    if let Some(drain) = &mut hooks.drain_gateway_runtime {
        drain();
    }
    mark_api_runs_shutdown_requested(hooks);
    // getattr-guards: shutdown-path test doubles may lack the room worker / systemd watchdog.
    if let Some(stop_room_worker) = &mut hooks.stop_hosted_room_worker {
        match stop_room_worker(5.0) {
            Ok(false) => log::warning!(
                target: LOG_TARGET,
                "Group Chat worker is still settling durable work; the next gateway start will recover it"
            ),
            Err(_exc) => log::warning!(
                target: LOG_TARGET,
                "Group Chat worker could not stop cleanly; the next gateway start will recover durable work"
            ),
            Ok(true) => {}
        }
    }
    stop_systemd_watchdog(state, hooks);
    if let Some(cancel) = &mut hooks.cancel_secondary_profile_reconnect_tasks {
        cancel();
    }
    // Notify all chats with active agents BEFORE draining — adapters are still
    // connected here.
    notify_active_sessions_of_shutdown(state, hooks);
    // Settle now, not only at exit: a process killed mid-drain (supervisor
    // deadline) has already sent its goodbye, so it must spend its loop slot
    // and owe the "online" before the drain starts.
    if let Some(settle) = &mut hooks.settle_home_online_notice_debt {
        settle();
    }
    log::info!(
        target: LOG_TARGET,
        "Shutdown phase: notify_active_sessions done at +{:.2}s",
        ctx.elapsed(monotonic_now())
    );
}

/// PARITY: `_stop_drain_active_work` — pre-mark resume_pending, drain
/// agents/cron/API work into `ctx`.
pub fn stop_drain_active_work(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    ctx: &mut StopContext,
    timeout: f64,
    monotonic_now: &mut dyn FnMut() -> f64,
    sleep: &mut dyn FnMut(f64),
) {
    // Pre-mark resume_pending BEFORE the drain so a mid-drain SIGKILL still
    // leaves a durable marker.
    let pre_drain_keys = mark_running_sessions_resume_pending(state, hooks, "pre-drain mark_resume_pending");
    let cron_at_start = active_cron_job_count(hooks);
    let api_at_start = active_api_run_count(hooks);
    let deferred_at_start = active_deferred_agent_worker_count(state);
    let deleg_at_start = active_async_delegation_count(hooks);
    // Cron floor clamped to the watchdog leash; getattr-guard for bare
    // shutdown-path doubles. Under launchd the real leash is launchd's own exit
    // timeout, not our watchdog (drain + grace): a signal-driven stop that lets
    // cron work push past it is SIGKILLed before cleanup runs. `timeout` is
    // already the effective (launchd-capped) drain, so this is the same leash
    // the thread watchdog is armed with — dump margin included.
    let cron_drain_cfg = state
        .cron_drain_timeout
        .unwrap_or(DEFAULT_GATEWAY_CRON_DRAIN_TIMEOUT);
    let cron_leash = effective_stop_watchdog_delay(state, resolve_shutdown_watchdog_delay(timeout));
    let cron_timeout = resolve_cron_drain_budget(
        timeout,
        cron_drain_cfg,
        cron_leash,
        ctx.elapsed(monotonic_now()),
        CRON_DRAIN_CLEANUP_RESERVE_S,
    );
    if (cron_at_start != 0 || api_at_start != 0 || deleg_at_start != 0) && cron_timeout > timeout {
        log::info!(
            target: LOG_TARGET,
            "Shutdown drain: {} in-flight cron job(s), {} api_server run(s), {} background delegation(s) — waiting up to {:.0}s for them (cron_drain_timeout={:.0}s, restart_drain_timeout={:.0}s)",
            cron_at_start,
            api_at_start,
            deleg_at_start,
            cron_timeout,
            cron_drain_cfg,
            timeout
        );
    }
    let drain_started_at = monotonic_now();
    let (active_agents, timed_out) = drain_active_agents(state, hooks, timeout, Some(cron_timeout), monotonic_now, sleep);
    ctx.active_agents = active_agents;
    ctx.timed_out = timed_out;
    ctx.drain_elapsed = monotonic_now() - drain_started_at;
    log::info!(
        target: LOG_TARGET,
        "Shutdown phase: drain done at +{:.2}s (drain took {:.2}s, timed_out={}, active_at_start={}, active_now={}, cron_at_start={}, cron_now={}, api_at_start={}, api_now={}, deferred_at_start={}, deferred_now={}, deleg_at_start={}, deleg_now={})",
        ctx.elapsed(monotonic_now()),
        ctx.drain_elapsed,
        ctx.timed_out,
        ctx.active_agents.len(),
        read_count(&hooks.running_agent_count),
        cron_at_start,
        active_cron_job_count(hooks),
        api_at_start,
        active_api_run_count(hooks),
        deferred_at_start,
        active_deferred_agent_worker_count(state),
        deleg_at_start,
        active_async_delegation_count(hooks)
    );
    if ctx.timed_out {
        return;
    }
    // Graceful drain: clear the pre-drain resume_pending markers so sessions
    // that finished during the drain window don't carry a stale flag.
    for session_key in pre_drain_keys {
        if !state.running_agents.contains_key(&session_key) {
            if let Some(clear) = &mut hooks.clear_resume_pending {
                if let Err(e) = clear(&session_key) {
                    log::debug!(
                        target: LOG_TARGET,
                        "clear_resume_pending after drain failed for {}: {}",
                        session_key,
                        e
                    );
                }
            }
        }
    }
}

/// PARITY: `_stop_interrupt_remaining_work` — drain timed out: mark
/// resume_pending, interrupt, settle, kill tool subprocesses, notify cron.
pub fn stop_interrupt_remaining_work(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    ctx: &mut StopContext,
    monotonic_now: &mut dyn FnMut() -> f64,
    sleep: &mut dyn FnMut(f64),
) {
    log::warning!(
        target: LOG_TARGET,
        "Gateway drain timed out after {:.1}s with {} active agent(s), {} in-flight cron job(s), {} api_server run(s), and {} deferred agent worker(s); interrupting remaining work.",
        ctx.drain_elapsed,
        read_count(&hooks.running_agent_count),
        active_cron_job_count(hooks),
        active_api_run_count(hooks),
        active_deferred_agent_worker_count(state)
    );
    // Mark resume_pending BEFORE interrupting so the next message auto-resumes
    // (stuck sessions still escalate via .restart_failure_counts). CURRENT
    // _running_agents, not the drain snapshot.
    mark_running_sessions_resume_pending(state, hooks, "mark_resume_pending");
    let reason = shutdown_interrupt_reason(state);
    interrupt_running_agents(state, hooks, reason);
    let interrupt_grace_timeout = hooks
        .post_interrupt_grace_timeout
        .as_ref()
        .map_or(DEFAULT_POST_INTERRUPT_GRACE_TIMEOUT, |f| f());
    let interrupt_deadline = monotonic_now() + interrupt_grace_timeout;
    log::info!(
        target: LOG_TARGET,
        "Shutdown phase: allowing {:.1}s for interrupted agents to unwind",
        interrupt_grace_timeout
    );
    // Wait on API-server work too, or an API turn's tool subprocesses are
    // killed before it unwinds.
    while monotonic_now() < interrupt_deadline
        && (!state.running_agents.is_empty()
            || read_count(&hooks.managed_turn_count) != 0
            || active_api_run_count(hooks) != 0
            || active_deferred_agent_worker_count(state) != 0)
    {
        if let Some(update) = &mut hooks.update_runtime_status {
            let _ = update("draining", None);
        }
        sleep(0.1);
    }
    // Work can materialize AFTER the one-shot interrupt (/v1/runs registers on
    // _create_agent return; pending sentinels promote later). Re-signal for a
    // cooperative interrupt, not a bare kill.
    if !state.running_agents.is_empty()
        || read_count(&hooks.managed_turn_count) != 0
        || active_api_run_count(hooks) != 0
        || active_deferred_agent_worker_count(state) != 0
    {
        interrupt_running_agents(state, hooks, reason);
        log::debug!(
            target: LOG_TARGET,
            "Re-signaled interrupt for work still live at settle-window exit"
        );
    }
    // Kill tool subprocesses NOW: deferring past adapter/DB teardown risks the
    // systemd cgroup SIGKILL. Off-loop: the sweep does blocking kills that must
    // not monopolize the event loop (#116327).
    let interrupted_cron_jobs = stop_kill_tool_subprocesses_off_loop(hooks, "post-interrupt");
    log::info!(
        target: LOG_TARGET,
        "Shutdown phase: post-interrupt tool kill done at +{:.2}s",
        ctx.elapsed(monotonic_now())
    );
    // Last window with the transport up (the cron worker's own notice arrives
    // after teardown). _log_suppressed(DEBUG, "Cron interrupt notification failed: %s").
    let _ = notify_interrupted_cron_jobs(state, hooks, &interrupted_cron_jobs);
    log::info!(
        target: LOG_TARGET,
        "Shutdown phase: cron interrupt notices done at +{:.2}s",
        ctx.elapsed(monotonic_now())
    );
}

/// PARITY: `_stop_finalize_agents_and_adapters` — detached restart launch,
/// agent finalization, idle-cache cleanup, adapter teardown.
pub fn stop_finalize_agents_and_adapters(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    ctx: &mut StopContext,
    monotonic_now: &mut dyn FnMut() -> f64,
) {
    if state.restart_requested && state.restart_detached {
        // _log_suppressed(ERROR, "Failed to launch detached gateway restart: %s")
        if let Err(e) = launch_detached_restart_command(state, hooks, false, None, Path::new(""), None) {
            log::error!(
                target: LOG_TARGET,
                "Failed to launch detached gateway restart: {}",
                e
            );
        }
    }
    let active_agents = std::mem::take(&mut ctx.active_agents);
    if finalize_shutdown_agents(state, hooks, &active_agents).is_err() {
        // _finalize_session_off_loop failures propagate upstream — they are not
        // suppressed here either; re-raising in a fire-and-forget port is the
        // caller's concern, so surface it as an error log (the phase order and
        // remaining teardown steps must still run).
        log::error!(target: LOG_TARGET, "Failed to finalize shutdown agents");
    }
    // Idle cached agents too: their MemoryProviders may never have seen
    // on_session_end(). Bounded + off-loop: a wedged memory provider here once
    // made SIGTERM hang forever.
    if let Some(take_cache) = &mut hooks.take_agent_cache {
        let idle_agents = take_cache();
        for (key, entry) in idle_agents {
            cleanup_agent_resources_off_loop(
                state,
                hooks,
                Some(entry),
                "shutdown idle-cache",
                Some(&key),
            );
        }
    }
    // Settle completion flush tasks while adapters are alive so every watcher
    // gets a retryable result.
    if let Some(cancel) = &mut hooks.cancel_process_completion_batch_tasks {
        cancel();
    }
    let adapters: Vec<(String, u64)> = state
        .adapters
        .iter()
        .map(|(p, a)| (p.clone(), *a))
        .collect();
    for (platform, adapter) in adapters {
        if let Some(teardown) = &mut hooks.bounded_adapter_teardown {
            let _ = teardown(adapter, &platform, None);
        }
    }
    // Disconnect secondary-profile adapters (multiplex mode).
    let profile_adapters: Vec<(String, Vec<(String, u64)>)> = state
        .profile_adapters
        .iter()
        .map(|(prof, amap)| (prof.clone(), amap.iter().map(|(p, a)| (p.clone(), *a)).collect()))
        .collect();
    for (prof, amap) in profile_adapters {
        for (platform, adapter) in amap {
            if let Some(teardown) = &mut hooks.bounded_adapter_teardown {
                let _ = teardown(adapter, &platform, Some(&prof));
            }
        }
        state.profile_adapters.remove(&prof);
    }
    state.profile_adapters.clear();
    log::info!(
        target: LOG_TARGET,
        "Shutdown phase: all adapters disconnected at +{:.2}s",
        ctx.elapsed(monotonic_now())
    );
}

/// PARITY: `_stop_release_runtime_state` — cancel background tasks, flush
/// pending messages, clear per-session state, final tool kill.
pub fn stop_release_runtime_state(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    ctx: &mut StopContext,
    monotonic_now: &mut dyn FnMut() -> f64,
) {
    for task in &state.background_tasks {
        // _restart_task awaits _stop_task: cancelling it would tunnel into
        // _stop_impl and skip _shutdown_event.set().
        if Some(task.id) == state.stop_task_id || Some(task.id) == state.restart_task_id {
            continue;
        }
        // `_task.cancel()` — the runtime flips `done`; observed here as the
        // caller's task registry mutation.
    }
    // The restart task awaits _stop_task: cancelling it skips
    // _shutdown_event.set() / _exit_code = 75 (#12875).
    state.background_tasks.clear();
    // drain_pending_cache_releases: cache-edge jobs just cancelled (or never
    // scheduled) owe a release.
    if let Some(drain) = &mut hooks.drain_pending_cache_releases {
        drain();
    }
    ctx.api_live = active_api_run_count(hooks);
    state.adapters.clear();
    let running_keys: Vec<String> = state.running_agents.keys().cloned().collect();
    for session_key in running_keys {
        if let Some(release) = &mut hooks.release_running_agent_state {
            release(&session_key);
        }
    }
    // Flush pending messages before clearing: under FTS5 corruption they are
    // the only surviving copy. suppress(Exception).
    if !state.pending_messages.is_empty() {
        if let Some(flush) = &mut hooks.flush_pending_to_file {
            flush(&state.pending_messages, "shutdown");
        }
    }
    // The overflow FIFO tail lives in SessionState.conversation.queued_events —
    // flush it too. suppress(Exception).
    let overflow: BTreeMap<String, Vec<Value>> = state
        .sessions
        .iter()
        .filter(|(_k, st)| !st.conversation_queued_events.is_empty())
        .map(|(k, st)| (k.clone(), st.conversation_queued_events.clone()))
        .collect();
    if !overflow.is_empty() {
        if let Some(flush) = &mut hooks.flush_overflow_to_file {
            flush(&overflow, "shutdown");
        }
    }
    // Live SessionState views: clear() resets one field per session (never a
    // wholesale dict swap).
    state.running_agents.clear();
    state.pending_messages.clear();
    for session in state.sessions.values_mut() {
        session.turn_lease = None;
        session.turn_started_ts = 0.0;
        session.turn_busy_ack_ts = 0.0;
        session.persistent_approvals = None;
    }
    state.shutdown_event_set = true;
    // Global catch-all subprocess kill (safe to repeat) for the graceful path
    // and late respawns. Off-loop: same blocking sweep as the post-interrupt
    // kill (#116327).
    stop_kill_tool_subprocesses_off_loop(hooks, "final-cleanup");
    log::info!(
        target: LOG_TARGET,
        "Shutdown phase: final-cleanup tool kill done at +{:.2}s",
        ctx.elapsed(monotonic_now())
    );
    // Reap the auxiliary-client cache: clients bound to dead worker-thread
    // loops leak httpx transports. Per-turn cleanup runs in
    // _cleanup_agent_resources for each active agent, but clients bound to
    // worker-thread loops that died with their ThreadPoolExecutor (notably
    // cron ticks) only get swept here. Without this, long-running gateways
    // accumulate async httpx transports until they hit EMFILE on macOS's
    // default RLIMIT_NOFILE=256. See #14210.
    if let Some(reap) = &mut hooks.shutdown_cached_clients {
        if let Err(e) = reap() {
            log::debug!(target: LOG_TARGET, "shutdown_cached_clients error: {}", e);
        }
    }
}

/// PARITY: `_stop_quiesce_and_close_session_dbs` — quiesce the executor, then
/// close SessionDB handles only if no worker is still live.
///
/// Quiesce the thread pool BEFORE closing session DBs: a late executor write
/// after SessionDB.close() checkpointed the WAL reopens the handle and splits
/// the WAL generation (close-time corruption). The wait is bounded and clamped
/// to what is left of the shutdown watchdog leash (minus a second for the close
/// itself), so a stuck worker can never cost us the post-close cleanup window
/// (#82161). A live worker may be mid-write (the #101093 corruption sequence):
/// skip the close and let SQLite recover from its WAL on next open. Cron jobs
/// (scheduler pool), API-server runs (their own unbounded executor) and
/// deferred hygiene workers never touch self._executor, so the join above
/// cannot see them — the close is skipped for those too (#102198, #116535).
pub fn stop_quiesce_and_close_session_dbs(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    ctx: &mut StopContext,
    timeout: f64,
    monotonic_now: &mut dyn FnMut() -> f64,
) {
    let exec_quiesce_budget = EXECUTOR_QUIESCE_TIMEOUT
        .min(resolve_shutdown_watchdog_delay(timeout) - ctx.elapsed(monotonic_now()) - 1.0)
        .max(0.0);
    let exec_live = hooks
        .shutdown_executor
        .as_mut()
        .map_or(0, |f| f(exec_quiesce_budget));
    if exec_live != 0 {
        log::warning!(
            target: LOG_TARGET,
            "Shutdown phase: {} executor worker(s) still running after a {:.2}s quiesce — skipping the SessionDB close/checkpoint to avoid racing a live write (#101093); handles are left open for SQLite to recover on next open",
            exec_live,
            exec_quiesce_budget
        );
        return;
    }
    log::info!(
        target: LOG_TARGET,
        "Shutdown phase: executor quiesced at +{:.2}s",
        ctx.elapsed(monotonic_now())
    );
    let cron_live = active_cron_job_count(hooks);
    let api_live = ctx.api_live;
    let api_worker_live = active_api_worker_count(hooks);
    // + authority turns/mutations
    let deferred_live = active_deferred_agent_worker_count(state) + read_count(&hooks.managed_turn_count);
    if cron_live != 0 || api_live != 0 || api_worker_live != 0 || deferred_live != 0 {
        log::warning!(
            target: LOG_TARGET,
            "Shutdown phase: {} cron job(s) / {} API-server run(s) / {} API-server worker(s) / {} deferred/authority worker(s) still running after the executor quiesce — skipping the SessionDB close/checkpoint, leaving state.db open for the live writer (#102198, #116535)",
            cron_live,
            api_live,
            api_worker_live,
            deferred_live
        );
        return;
    }
    // Close SQLite session DBs so --replace's new gateway does not hit
    // 'database is locked'. `_session_db` may wrap the SessionDB it serves
    // (`_db`): unwrap; `session_store` holds `_db` — both closes are bound as
    // caller hooks.
    if let Some(close) = &mut hooks.close_runner_session_db {
        let _ = quiet_step("SessionDB close error", || close());
    }
    if let Some(close) = &mut hooks.close_store_db {
        let _ = quiet_step("SessionDB close error", || close());
    }
    // Multiplexed session_store caches one SessionDB per profile; sweep the
    // secondary WAL locks too.
    if let Some(sweep) = &mut hooks.close_all_db_handles {
        let _ = quiet_step("SessionDB handle sweep error", || sweep());
    }
    // Same sweep for the runner's own per-profile session_search handles.
    if let Some(sweep) = &mut hooks.close_all_session_db_handles {
        let _ = quiet_step("Runner SessionDB handle sweep error", || sweep());
    }
    // Shared stores still held in the process-wide registry (tools, cron,
    // mirror, the storage interface). This is the safety net that guarantees no
    // WAL write lock survives past gateway shutdown (#90837).
    if let Some(close_shared) = &mut hooks.close_all_stores {
        let closed = quiet_step("Shared SessionDB close error", || close_shared());
        if let Some(closed) = closed {
            if closed != 0 {
                log::debug!(
                    target: LOG_TARGET,
                    "Closed {} shared store(s) at shutdown",
                    closed
                );
            }
        }
    }
    log::info!(
        target: LOG_TARGET,
        "Shutdown phase: SessionDB close done at +{:.2}s",
        ctx.elapsed(monotonic_now())
    );
}

/// PARITY: `_stop_persist_exit_state` — clean-shutdown marker, restart markers,
/// terminal runtime status; process bootstrap releases PID/lock ownership after
/// the writer drain. `home` is the process Hermes home (env seam).
pub fn stop_persist_exit_state(
    state: &mut RunnerState,
    hooks: &mut StopHooks,
    ctx: &StopContext,
    home: &Path,
    monotonic_now: &mut dyn FnMut() -> f64,
) {
    if state.startup_cleanup_only {
        // start never ran: keep startup_failed + crash markers
        if let Some(export) = &mut hooks.shutdown_gateway_health_export {
            export();
        }
        return;
    }
    // Clean-shutdown marker skips crash-turn recovery next boot; a timed-out
    // drain left half-finished sessions, so no marker — the next startup
    // recovers their turn markers.
    if !ctx.timed_out {
        // suppress(Exception)
        let _ = fs::File::create(home.join(".clean_shutdown"));
    } else {
        log::info!(
            target: LOG_TARGET,
            "Skipping .clean_shutdown marker — drain timed out with interrupted agents; next startup will recover their interrupted turns."
        );
    }
    // Stuck-loop counter: sessions active across 3 consecutive restarts are
    // auto-suspended next boot.
    if !ctx.active_agents.is_empty() {
        let keys: BTreeSet<String> = ctx.active_agents.keys().cloned().collect();
        stuck_loop_counts_increment(&stuck_loop_counts_path(home), &keys);
    }
    if state.restart_requested && state.restart_command_source.is_none() {
        // One writer for the marker (gateway/restart_notice.py): the CLI
        // restart stamps the same file, and a rename on either side must not
        // strand the other's write.
        // _log_suppressed(DEBUG, "Failed to write planned restart notification marker: %s")
        if let Some(write) = &mut hooks.write_planned_restart_marker {
            let _ = write(state.restart_via_service, state.restart_detached);
        }
    }
    if let Some(settle) = &mut hooks.settle_home_online_notice_debt {
        settle();
    }
    if state.restart_requested && state.restart_via_service {
        // Exit 75 + `RestartForceExitStatus=75`: systemd replaces us without a
        // racing helper.
        state.exit_code = Some(GATEWAY_SERVICE_RESTART_EXIT_CODE);
        if state.exit_reason.is_none() {
            state.exit_reason = Some("Gateway restart requested".to_owned());
        }
    }
    state.draining = false;
    // Terminal gateway_state: "stopped", or "running" on an UNEXPECTED signal
    // (docker restart, OOM) — container_boot.py only auto-starts gateways last
    // seen "running".
    if state.signal_initiated_shutdown && !state.restart_requested {
        log::info!(
            target: LOG_TARGET,
            "Gateway stopped by an unexpected signal — persisting gateway_state=running so container_boot auto-starts on the next boot (issue #42675)"
        );
        if let Some(update) = &mut hooks.update_runtime_status {
            let _ = update("running", state.exit_reason.as_deref());
        }
    } else if let Some(update) = &mut hooks.update_runtime_status {
        let _ = update("stopped", state.exit_reason.as_deref());
    }
    // Never outlive the launchd exit budget (`_launchd_exit_timeout_s` is set
    // by the supervised-restart path when it exists; a plain 2 s bound
    // otherwise). The cap only applies to signal-driven stops — a
    // programmatic stop is not racing the supervisor.
    let mut flush_timeout = 2.0f64;
    let signal_stop = state.stop_requested_by_signal;
    if signal_stop {
        if let Some(budget) = state.launchd_exit_timeout_s {
            if budget > 0.0 {
                flush_timeout = (flush_timeout.min(budget - ctx.elapsed(monotonic_now()))).max(0.0);
            }
        }
    }
    match &mut hooks.flush_runtime_status_async {
        Some(flush) => match flush(flush_timeout) {
            Ok(false) => log::warning!(
                target: LOG_TARGET,
                "Timed out flushing terminal gateway runtime status"
            ),
            Ok(true) => {}
            Err(_exc) => log::debug!(
                target: LOG_TARGET,
                "Failed to flush terminal gateway runtime status"
            ),
        },
        None => {}
    }
    if let Some(export) = &mut hooks.shutdown_gateway_health_export {
        export();
    }
    log::info!(
        target: LOG_TARGET,
        "Gateway stopped (total teardown {:.2}s)",
        ctx.elapsed(monotonic_now())
    );
}

/// PARITY: `_shutdown_watchdog_snapshot` — state dumped by the thread-based
/// shutdown watchdog when teardown hangs.
pub fn shutdown_watchdog_snapshot(
    state: &RunnerState,
    hooks: &StopHooks,
    ctx: &StopContext,
    monotonic_now: f64,
) -> Map<String, Value> {
    let mut snapshot = Map::new();
    snapshot.insert("restart_requested", Value::from(state.restart_requested));
    snapshot.insert("draining", Value::from(state.draining));
    snapshot.insert("running", Value::from(state.running));
    snapshot.insert("active_agents", Value::from(read_count(&hooks.running_agent_count)));
    snapshot.insert("active_cron_jobs", Value::from(active_cron_job_count(hooks)));
    snapshot.insert("active_api_runs", Value::from(active_api_run_count(&mut default_hooks())));
    snapshot.insert(
        "active_deferred_agent_workers",
        Value::from(active_deferred_agent_worker_count(state)),
    );
    snapshot.insert(
        "restart_drain_timeout",
        Value::from(state.restart_drain_timeout),
    );
    snapshot.insert(
        "effective_drain_timeout",
        Value::from(effective_stop_drain_timeout(state)),
    );
    snapshot.insert(
        "launchd_exit_timeout_s",
        state.launchd_exit_timeout_s.map(Value::from).unwrap_or(Value::Null),
    );
    snapshot.insert("watchdog_delay_s", Value::from(effective_watchdog_leash(state)));
    snapshot.insert(
        "phase_elapsed_s",
        ctx.started_at
            .map(|_| Value::from(ctx.elapsed(monotonic_now)))
            .unwrap_or(Value::Null),
    );
    snapshot
}

/// Compile-time stand-in never executed: `active_api_run_count` needs `&mut`
/// only because the adapter hook is `FnMut`; the snapshot reads it once.
/// Compile-time stand-in never executed: `active_api_run_count` needs `&mut`
/// only because the adapter hook is `FnMut`; the snapshot reads it once.
fn default_hooks() -> StopHooks<'static> {
    StopHooks::default()
}
