//! MCP server session health: stdio recycle clocks, suspect latch, proven
//! session reset, log shaping, list-changed dispatch, keepalive fallback,
//! in-flight fail-fast accounting, and stdio child liveness.
//!
//! PARITY: `tools/mcp/health.py` @ a6d60ed (261 LOC, `MCPServerHealthMixin`).
//! Module name is `mcp_health`: bare `health` is too generic inside
//! `hermes_tools` and collides conceptually with unrelated health probes.
//!
//! Only the synchronous, observable contract is ported. Async runtime seams
//! stay with the caller and are documented here, not reimplemented:
//! `_schedule_tools_refresh` (spawn + strong-ref task set), `_refresh_tools`
//! (refresh-lock + rpc-lock + registry rewrite), `_keepalive_probe` I/O
//! (`send_ping` / `list_tools` with a 30s timeout), `_watch_stdio_children`
//! (sleep loop), and `run()` teardown ordering. The pure decisions those
//! seams rest on — deadlines, reasons, levels, truncation, dispatch,
//! fallback, victim counts, liveness — live below and are fully tested.

/// PARITY: `_KEEPALIVE_RPC_TIMEOUT` (health.py:17); bounds one keepalive RPC.
pub const KEEPALIVE_RPC_TIMEOUT_SECS: f64 = 30.0;

/// PARITY: payload cap in `_make_logging_callback` (health.py:88); a chatty
/// server must not flood the log.
pub const LOG_DATA_CAP: usize = 2000;

/// PARITY: truncation marker appended past the cap (health.py:89).
pub const LOG_TRUNCATION_SUFFIX: &str = "... [truncated]";

/// PARITY: poll interval in `_watch_stdio_children` (health.py:260);
/// never block the loop (upstream cites #36163).
pub const STDIO_WATCH_POLL_SECS: f64 = 0.25;

/// PARITY: `MCPServerTask._is_http` (health.py:23-24): `"url" in config`.
/// Takes key presence because Python tests presence, not truthiness.
pub fn is_http_config(has_url_key: bool) -> bool {
    has_url_key
}

/// Lifecycle + recycle clocks for one stdio server task.
///
/// PARITY: `_lifecycle_started_at`, `_last_tool_call_at`,
/// `_recycled_reason` (client.py:491-492, health.py:34-36, 54-58).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifecycleClocks {
    pub lifecycle_started_at: f64,
    pub last_tool_call_at: f64,
    pub recycled_reason: Option<String>,
}

impl LifecycleClocks {
    /// PARITY: fresh task state before `_mark_lifecycle_started`.
    pub fn new(now: f64) -> Self {
        Self {
            lifecycle_started_at: now,
            last_tool_call_at: now,
            recycled_reason: None,
        }
    }

    /// PARITY: `mark_tool_call` (health.py:30-32).
    pub fn mark_tool_call(&mut self, now: f64) {
        self.last_tool_call_at = now;
    }

    /// PARITY: `_mark_lifecycle_started` (health.py:34-36).
    pub fn mark_lifecycle_started(&mut self, now: f64) {
        self.lifecycle_started_at = now;
        self.last_tool_call_at = now;
        self.recycled_reason = None;
    }

    /// PARITY: `_mark_stdio_recycled` (health.py:54-58): mark dormant before
    /// the transport finishes closing. The caller drops the session itself.
    pub fn mark_stdio_recycled(&mut self, reason: &str) {
        self.recycled_reason = Some(reason.to_string());
    }

    /// PARITY: `_is_recycled_stdio` (health.py:26-28).
    pub fn is_recycled_stdio(&self, has_url_key: bool) -> bool {
        !is_http_config(has_url_key) && self.recycled_reason.is_some()
    }
}

/// PARITY: `_stdio_recycle_deadlines` (health.py:38-44): empty for HTTP or
/// while an RPC holds the lock; otherwise one entry per configured limit,
/// lifetime first so it wins ties in `_stdio_recycle_reason`.
pub fn stdio_recycle_deadlines(
    lifecycle_started_at: f64,
    last_tool_call_at: f64,
    max_lifetime_secs: Option<f64>,
    idle_timeout_secs: Option<f64>,
    is_http: bool,
    rpc_locked: bool,
) -> Vec<(f64, &'static str)> {
    if is_http || rpc_locked {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(2);
    if let Some(limit) = max_lifetime_secs {
        out.push((lifecycle_started_at + limit, "max_lifetime_seconds"));
    }
    if let Some(limit) = idle_timeout_secs {
        out.push((last_tool_call_at + limit, "idle_timeout_seconds"));
    }
    out
}

/// PARITY: `_stdio_recycle_reason` (health.py:46-49): first elapsed deadline
/// wins (lifetime first by construction), else None.
pub fn stdio_recycle_reason<'a>(deadlines: &[(f64, &'a str)], now: f64) -> Option<&'a str> {
    deadlines
        .iter()
        .find(|(deadline, _)| now >= *deadline)
        .map(|(_, reason)| *reason)
}

/// PARITY: `_next_stdio_recycle_deadline` (health.py:51-52).
pub fn next_stdio_recycle_deadline(deadlines: &[(f64, &str)]) -> Option<f64> {
    deadlines
        .iter()
        .map(|(deadline, _)| *deadline)
        .reduce(f64::min)
}

/// Proven-session + reconnect-budget reset.
///
/// PARITY: `_mark_session_proven` (health.py:201-221): only a proven session
/// (survived keepalive interval, or a tool-call success) clears
/// `_reconnect_retries`, so a flapping transport still reaches the park
/// (#62212). Returns true when the call newly proved the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionHealth {
    pub session_proven: bool,
    pub reconnect_retries: u32,
    pub park_reason: Option<String>,
    pub parked_probe_failures: u32,
    pub was_parked: bool,
    pub permanent_grace_used: bool,
    pub teardown_race: bool,
}

impl SessionHealth {
    pub fn new() -> Self {
        Self {
            session_proven: false,
            reconnect_retries: 0,
            park_reason: None,
            parked_probe_failures: 0,
            was_parked: false,
            permanent_grace_used: false,
            teardown_race: false,
        }
    }

    pub fn mark_proven(&mut self) -> bool {
        if self.session_proven {
            return false;
        }
        self.session_proven = true;
        self.reconnect_retries = 0;
        self.park_reason = None;
        self.parked_probe_failures = 0;
        if self.was_parked {
            self.was_parked = false;
        }
        self.permanent_grace_used = false;
        self.teardown_race = false;
        true
    }
}

impl Default for SessionHealth {
    fn default() -> Self {
        Self::new()
    }
}

/// Latched suspicion without I/O.
///
/// PARITY: `mark_suspect` (health.py:223-227): logs once (#81051/#77765/
/// #84132). Returns true exactly at the log site: previously unlatched and
/// the new reason non-empty. An empty reason clears the latch.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SuspectState {
    pub reason: Option<String>,
}

impl SuspectState {
    pub fn mark_suspect(&mut self, reason: &str) -> bool {
        let should_log = self.reason.is_none() && !reason.is_empty();
        if reason.is_empty() {
            self.reason = None;
        } else {
            self.reason = Some(reason.to_string());
        }
        should_log
    }
}

/// MCP syslog severity mapped onto Hermes log levels.
///
/// PARITY: `_MCP_LOG_LEVEL_MAP` (client.py:312-315, used by
/// `_make_logging_callback`, health.py:81). Unknown names fall back to info,
/// matching upstream `.get(..., logging.INFO)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpLogLevel {
    Debug,
    Info,
    Warning,
    Error,
}

/// PARITY: level lookup in `_make_logging_callback` (health.py:81).
pub fn mcp_log_level(name: &str) -> McpLogLevel {
    match name.to_ascii_lowercase().as_str() {
        "debug" => McpLogLevel::Debug,
        "info" | "notice" => McpLogLevel::Info,
        "warning" => McpLogLevel::Warning,
        "error" | "critical" | "alert" | "emergency" => McpLogLevel::Error,
        _ => McpLogLevel::Info,
    }
}

/// PARITY: payload truncation in `_make_logging_callback` (health.py:88-89).
/// The caller stringifies non-string payloads as JSON first (upstream
/// `json.dumps(..., ensure_ascii=False, default=str)`); this enforces the
/// character cap (Python `len` counts characters, so this counts `chars`).
pub fn truncate_log_data(data: &str) -> String {
    if data.chars().count() > LOG_DATA_CAP {
        let mut out: String = data.chars().take(LOG_DATA_CAP).collect();
        out.push_str(LOG_TRUNCATION_SUFFIX);
        out
    } else {
        data.to_string()
    }
}

/// PARITY: origin tag in `_make_logging_callback` (health.py:91-92):
/// `"<server>/<logger>"` when a logger name is present, else `"<server>"`.
pub fn log_origin(server: &str, logger_name: Option<&str>) -> String {
    match logger_name {
        Some(name) if !name.is_empty() => format!("{server}/{name}"),
        _ => server.to_string(),
    }
}

/// Notification payload after unwrapping SDK 2.x `.root`.
///
/// PARITY: `_make_message_handler` unwraps `message.root` (health.py:108)
/// then dispatches on the concrete payload type (health.py:109-117).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    ToolListChanged,
    PromptListChanged,
    ResourceListChanged,
    Other,
}

/// What the message handler does with one inbound message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageAction {
    ScheduleRefresh,
    Ignore,
}

/// PARITY: `_make_message_handler` dispatch (health.py:97-121). Exceptions
/// log at debug and never refresh; anything outside a supported
/// `ServerNotification` is ignored; only `ToolListChanged` schedules the
/// background refresh (a synchronous refresh would wedge the stdio
/// JSON-RPC stream, health.py:111-114). Prompt/resource changes log.
/// The caller passes the payload kind after the `.root` unwrap.
pub fn message_action(
    is_exception: bool,
    notifications_supported: bool,
    is_server_notification: bool,
    kind: Option<NotificationKind>,
) -> MessageAction {
    if is_exception {
        return MessageAction::Ignore;
    }
    if !notifications_supported || !is_server_notification {
        return MessageAction::Ignore;
    }
    match kind {
        Some(NotificationKind::ToolListChanged) => MessageAction::ScheduleRefresh,
        _ => MessageAction::Ignore,
    }
}

/// PARITY: toolset ownership in `_deregister_owned` (health.py:123-128):
/// only deregister names this server still owns (`mcp-<server>`), never a
/// colliding name owned by another server.
pub fn mcp_toolset_name(server_name: &str) -> String {
    format!("mcp-{server_name}")
}

/// Filter `tool_names` down to the ones owned by `server_name`.
/// `toolset_of` mirrors `registry.get_toolset_for_tool`.
pub fn owned_for_dereg(
    tool_names: &[String],
    server_name: &str,
    toolset_of: &dyn Fn(&str) -> Option<String>,
) -> Vec<String> {
    let owned = mcp_toolset_name(server_name);
    tool_names
        .iter()
        .filter(|name| toolset_of(name.as_str()).as_deref() == Some(owned.as_str()))
        .cloned()
        .collect()
}

/// PARITY: `_refresh_tools` set arithmetic (health.py:152, 157-158):
/// stale names deregistered first (no nuke-and-repave while live turns may
/// hold call ids), then the new registration prunes ambiguous leftovers.
/// Returns `(added, removed)`, each sorted for stable log lines.
pub fn diff_tool_names(old: &[String], new: &[String]) -> (Vec<String>, Vec<String>) {
    use std::collections::BTreeSet;
    let old_set: BTreeSet<&str> = old.iter().map(String::as_str).collect();
    let new_set: BTreeSet<&str> = new.iter().map(String::as_str).collect();
    let added = new_set
        .difference(&old_set)
        .map(|s| (*s).to_string())
        .collect();
    let removed = old_set
        .difference(&new_set)
        .map(|s| (*s).to_string())
        .collect();
    (added, removed)
}

/// PARITY: change lines in `_refresh_tools` (health.py:160-167): one
/// `"added: ..."` / `"removed: ..."` entry per non-empty set, joined with
/// `"; "` for the warning; empty diff logs the no-changes info instead.
pub fn refresh_change_lines(added: &[String], removed: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(2);
    if !added.is_empty() {
        out.push(format!("added: {}", added.join(", ")));
    }
    if !removed.is_empty() {
        out.push(format!("removed: {}", removed.join(", ")));
    }
    out
}

/// Outcome of one keepalive `ping` attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PingOutcome {
    Ok,
    MethodNotFound,
    Timeout,
    OtherFailure,
}

/// Next step for the keepalive probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepaliveNext {
    Healthy,
    UseListTools,
    Propagate,
}

/// PARITY: `_keepalive_probe` branch after `ping` (health.py:169-199).
/// `ping` is cheapest and runs for every server; `-32601` latches
/// `_ping_unsupported` and falls back to `list_tools` only when the server
/// advertises tools, else the error propagates. A silently-dropped ping
/// (timeout) is confirmed with `list_tools` before declaring death.
pub fn keepalive_after_ping(outcome: PingOutcome, advertises_tools: bool) -> KeepaliveNext {
    match outcome {
        PingOutcome::Ok => KeepaliveNext::Healthy,
        PingOutcome::MethodNotFound if advertises_tools => KeepaliveNext::UseListTools,
        PingOutcome::MethodNotFound => KeepaliveNext::Propagate,
        PingOutcome::Timeout if advertises_tools => KeepaliveNext::UseListTools,
        PingOutcome::Timeout => KeepaliveNext::Propagate,
        PingOutcome::OtherFailure => KeepaliveNext::Propagate,
    }
}

/// PARITY: silent-ping-drop confirm leg (health.py:186-196): when `ping`
/// timed out but `list_tools` succeeds the transport is alive (latch the
/// fallback); when both time out the original failure propagates.
pub fn keepalive_after_list_tools_for_timeout(list_ok: bool) -> KeepaliveNext {
    if list_ok {
        KeepaliveNext::Healthy
    } else {
        KeepaliveNext::Propagate
    }
}

/// PARITY: `_is_method_not_found_error` (errors.py:47-59) as used by the
/// keepalive fallback: structural `-32601` or a marker substring. Takes the
/// numeric code and the message separately so no SDK type is needed.
pub fn is_method_not_found_message(code: Option<i64>, message: &str) -> bool {
    if code == Some(-32601) {
        return true;
    }
    let lower = message.to_ascii_lowercase();
    lower.contains("-32601")
        || lower.contains("method not found")
        || lower.contains("unknown method")
        || lower.contains("not found: ping")
}

/// PARITY: `_fail_inflight_calls` victim count (health.py:229-240): every
/// not-done task is cancelled; an empty set returns early with no flags.
pub fn inflight_victim_count(is_done: &[bool]) -> usize {
    is_done.iter().filter(|done| !**done).count()
}

/// PARITY: suspect line in `_fail_inflight_calls` (health.py:238).
pub fn fail_inflight_message(reason: &str, victims: usize) -> String {
    format!("{reason} tore down {victims} in-flight call(s)")
}

/// PARITY: whether `_fail_inflight_calls` flags the teardown race
/// (`_reconnecting = _teardown_race = True`, health.py:237) so `run()`
/// treats the next reconnect as recovery, not a rapid-drop charge.
pub fn fail_inflight_flags_race(victims: usize) -> bool {
    victims > 0
}

/// PARITY: `_stdio_children_dead` (health.py:242-252). `pids` are the
/// tracked stdio child PIDs; `pid_exists` returns `Some(alive)` or `None`
/// when the probe is unavailable or failed. Fail-open: HTTP, no PIDs, or
/// an unknown probe never reports dead.
pub fn stdio_children_dead(
    is_http: bool,
    pids: &[u32],
    mut pid_exists: impl FnMut(u32) -> Option<bool>,
) -> bool {
    if is_http || pids.is_empty() {
        return false;
    }
    for pid in pids {
        match pid_exists(*pid) {
            Some(true) => return false,
            Some(false) => continue,
            None => return false,
        }
    }
    true
}
