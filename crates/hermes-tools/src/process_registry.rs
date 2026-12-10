//! In-memory registry for background processes spawned via
//! `terminal(background=true)`: rolling 200KB output buffer, poll/log/wait/kill,
//! JSON checkpoint for crash recovery, session-scoped tracking for gateway reset
//! protection.
//!
//! PARITY: `terminal_backends.process_registry` @ a6d60ed (2190 lines).
//! Nothing runs on the host unless the caller configures a local backend; other
//! backends run in their sandbox. The registry itself is process-global state:
//! [`process_registry`] mirrors the upstream module-level singleton.
//!
//! SEAMS (upstream imports these from modules that are separate ledger rows;
//! following the `process_registry_checkpoint` / `process_registry_output_log`
//! convention, each arrives as a [`RegistryHost`] method with a default that
//! reproduces the upstream LOCAL (non-hosted, non-worker, no-config) behavior):
//! - `terminal_backends.hosted_scope` — `producer_fields`/`sandbox_visible`/
//!   `event_visible` re-declared; the bound-scope lookup is
//!   [`RegistryHost::current_sandbox_key`] (empty outside a hosted scope, like
//!   upstream `hosted_scope() is None`).
//! - `terminal_backends.process_registry_results` — retained receipts arrive
//!   via [`RegistryHost::save_completed_result`] /
//!   [`RegistryHost::load_completed_results`].
//! - `terminal_backends.process_registry_termination` — tree kill and survivor
//!   verification are [`RegistryHost::terminate_host_pid`] /
//!   [`RegistryHost::post_kill_survivors`].
//! - `terminal_backends.process_registry_env_log` — `log_delta_command`,
//!   `parse_log_delta_reply` and `fallback_exit_code` are re-declared verbatim.
//! - `agent.completion_notices.rendering` — `heartbeat_output_tail`,
//!   `is_child_process_notification`, `should_surface_notification` re-declared;
//!   `format_process_notification` is [`RegistryHost::format_process_notification`].
//! - `agent.completion_notices.awaiting` — `retained_for_delivery` re-declared.
//! - `tools.process_registry_stdin` — the two stdin error messages re-declared.
//! - `hermes_cli.config` — [`RegistryHost::config_value`]; `None` falls back to
//!   the `config_defaults.py` values (2.0 / 600.0 / False).
//! - `process_registry_wait.max_wait_timeout` — [`RegistryHost::max_wait_timeout`]
//!   (upstream reads `TERMINAL_TIMEOUT`; the env read belongs to the caller).
//! - `hermes_cli._subprocess_compat.windows_hide_flags` — the default spawn
//!   adds no Windows creation flags (the compat row supplies them).
//! - `agent.redaction.exact_stream` — [`StreamScrubber`], passthrough by
//!   default; `agent.redact` — [`RegistryHost::redact_output`] /
//!   [`RegistryHost::redact_command`], backed by `guard::redact_secrets`.
//! - `hermes_cli.process_identity` ownership (spawn_owned / pgid supervision) —
//!   the default spawn is unowned (`start_new_session`), matching a
//!   non-gateway, non-worker caller in `_owns_job`.
//! - ptyprocess/pywinpty — no PTY backend exists in this workspace, so
//!   `use_pty=true` takes the upstream ImportError fallback: pipe mode with
//!   `pty_fallback = "the PTY library (ptyprocess/pywinpty) is not installed"`.
//!   A host that owns a PTY implementation supplies it via
//!   [`RegistryHost::spawn_pty`].
//!
//! DIVERGENCES (each unrepresentable in Rust or environment-injected):
//! - Session IDs use `proc_<12 hex>` generated from a SHA-256 of wall time,
//!   PID and a counter (no `uuid4` in std); the shape and entropy match
//!   `uuid.uuid4().hex[:12]`.
//! - `os.environ` is never read here (RULES §0.1 injected-input seam): the wait
//!   timeout, login-shell path, and spawn env base come from the host.
//! - `count_running` takes the registry lock: Rust cannot read a map length
//!   while another thread mutates it (Python's `len()` is atomic under the
//!   GIL). Still O(1).
//! - `str.splitlines()`/`s[-n:]`/`slice.indices` semantics are re-declared
//!   (`py_splitlines`, `py_tail_chars`, `py_slice_indices`) so buffer cuts and
//!   log pagination match upstream exactly.
//! - Windows-only PTY stdin str/bytes handling: `PtyHandle::write` takes bytes;
//!   the surrogateescape round-trip is a no-op for a `&str` input.
//! - `_reader_loop`'s `buffer.read1(4096)` maps to a plain pipe `read(4096)`:
//!   Rust pipe reads return as soon as any bytes are available, which is
//!   `read1`'s contract; the fd `poll` selector and the idle-after-exit counter
//!   carry the orphaned-pipe guard (#68915, #94928).

use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use indexmap::IndexMap;
use once_cell::sync::Lazy;
use parking_lot::{Condvar, Mutex};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::ansi_strip::strip_ansi;
use crate::process_registry_checkpoint::{
    CheckpointEnv, CheckpointPolicy, HostFate, ProcessCheckpoint, RecoveredSession,
    CHECKPOINT_FIELDS, WATCHER_ROUTE_KEYS,
};
use crate::process_registry_output_log::{
    open_output_log, record_exit_command, worker_output_log, FinishReason, OutputLogReader,
};
use crate::process_registry_wsl::is_wsl_launcher_command;

/// Rolling output buffer cap (upstream `MAX_OUTPUT_CHARS`).
pub const MAX_OUTPUT_CHARS: usize = 200_000;
/// Tail of the output a completion notification carries.
pub const COMPLETION_OUTPUT_CHARS: usize = 2000;
/// Keep finished processes 30 minutes.
pub const FINISHED_TTL_SECONDS: u64 = 1800;
/// Max tracked processes (LRU pruning).
pub const MAX_PROCESSES: usize = 64;
/// One watch-match notification per session per this many seconds.
pub const WATCH_MIN_INTERVAL_SECONDS: u64 = 15;
/// Consecutive strike windows that permanently disable watching.
pub const WATCH_STRIKE_LIMIT: u64 = 3;
/// Lifetime cap of delivered watch matches before falling back.
pub const WATCH_LIFETIME_MAX_HITS: u64 = 8;
/// Opt-in heartbeats fire at most once per this many seconds.
pub const HEARTBEAT_MIN_SECONDS: i64 = 60;
/// Heartbeat thread tick.
pub const HEARTBEAT_TICK_SECONDS: u64 = 5;
/// Reader final drain cap after a reconcile saw the direct child exit.
pub const FINAL_DRAIN_MAX_CHARS: usize = 1 << 20;
/// How long a reconcile waits for the reader's final drain.
pub const READER_FINAL_DRAIN_WAIT_SECONDS: f64 = 1.0;
/// Global watch breaker cap per rolling window.
pub const WATCH_GLOBAL_MAX_PER_WINDOW: u64 = 15;
/// Global watch breaker rolling window length.
pub const WATCH_GLOBAL_WINDOW_SECONDS: u64 = 10;
/// Global watch breaker cooldown once tripped.
pub const WATCH_GLOBAL_COOLDOWN_SECONDS: u64 = 30;

/// Minimum suffix chars for prefix resolution; `p`/`proc_1` are too
/// collision-prone.
const MIN_PREFIX_CHARS: usize = 4;

const WSL_CHAIN_NOTE: &str =
    "Spawned via a wsl[.exe] launcher: the recorded host PID is the short-lived \
launcher, not the Linux-side workers. Inspect them with `wsl -e ps` / \
`wsl --list --running` from the host.";

const SHELL_NOISE_SUBSTRINGS: [&str; 3] = [
    "no job control in this shell",
    "cannot set terminal process group",
    "tcsetattr: Inappropriate ioctl for device",
];

/// Kill sources that are agent-lifecycle cleanup (session end / compression /
/// error recovery / turn abandon), not a deliberate stop: those must skip
/// `persist_on_release` sessions. An explicit stop (process_manage kill,
/// CLI /stop) passes its own source string and still reaches them.
const LIFECYCLE_KILL_SOURCES: [&str; 3] = ["kill_all", "gateway_turn_timeout", "agent_close"];

/// Upstream `_checkpoint_path`: the active profile's crash-recovery checkpoint
/// file, resolved per call — the multiplexed gateway serves every profile from
/// one process, so an import-time path would pin every profile's process
/// checkpoint to the launch home.
pub fn checkpoint_path() -> PathBuf {
    hermes_constants::get_hermes_home().join("processes.json")
}

/// Upstream `format_uptime_short`: `59s`, `2m 5s`, `2h 2m`; negatives clamp to 0.
pub fn format_uptime_short(seconds: i64) -> String {
    let s = seconds.max(0);
    if s < 60 {
        return format!("{s}s");
    }
    let (mins, secs) = (s / 60, s % 60);
    if mins < 60 {
        return format!("{mins}m {secs}s");
    }
    let (hours, mins) = (mins / 60, mins % 60);
    format!("{hours}h {mins}m")
}

/// Upstream `_not_found`.
pub fn not_found(session_id: &str) -> Value {
    json!({"status": "not_found", "error": format!("No process with ID {session_id}")})
}

/// Last `n` CHARS of the buffer (Python `s[-n:]`), ANSI-stripped. The buffer is
/// masked as it fills, so this cut cannot split a registered secret.
pub fn output_tail(session: &ProcessSession, n: usize) -> String {
    let buffer = session.output_buffer();
    strip_ansi(&py_tail_chars(&buffer, n))
}

fn output_tail_locked(state: &SessionMutable, n: usize) -> String {
    strip_ansi(&py_tail_chars(&state.output_buffer, n))
}

/// Upstream `_completion_output`: the output sized by the session's
/// `completion_output_chars` plus `output_cut` when trimmed. Shared by the
/// completion notification AND the wait/poll/kill snapshots: a bot in an
/// api_server or one-shot session cannot receive notifications and polls
/// instead, so the polled result must carry the same whole reply and the same
/// cut marker (#115334).
fn completion_output_locked(state: &SessionMutable) -> Value {
    let limit = if state.completion_output_chars > 0 {
        state.completion_output_chars as usize
    } else {
        COMPLETION_OUTPUT_CHARS
    };
    let cut = state.output_buffer.chars().count() as i64 - limit as i64;
    let mut out = Map::new();
    out.insert("output".into(), json!(output_tail_locked(state, limit)));
    if cut > 0 {
        out.insert("output_cut".into(), json!(cut));
    }
    Value::Object(out)
}

/// Upstream `agent.completion_notices.rendering.heartbeat_output_tail`
/// (re-declared; that module is a separate ledger row): a tick's output capped
/// to its newest characters, plus the count of characters cut before it.
/// `omitted` counts characters already cut before `output`.
pub fn heartbeat_output_tail(output: &str, omitted: usize) -> (String, usize) {
    const HEARTBEAT_OUTPUT_CHARS: usize = 2000;
    let len = output.chars().count();
    if len > HEARTBEAT_OUTPUT_CHARS {
        let omitted = omitted + (len - HEARTBEAT_OUTPUT_CHARS);
        (py_tail_chars(output, HEARTBEAT_OUTPUT_CHARS), omitted)
    } else {
        (output.to_string(), omitted)
    }
}

/// Upstream `is_child_process_notification`: raw child process noise, not a
/// delegation or work-closeout deliverable.
pub fn is_child_process_notification(evt: &Value) -> bool {
    let kind = evt.get("type").and_then(Value::as_str).unwrap_or("");
    if kind == "async_delegation" || kind == "async_delegation_work_closeout" {
        return false;
    }
    let owner = evt
        .get("owner_task_id")
        .or_else(|| evt.get("task_id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    owner.starts_with("sa-")
}

/// Upstream `should_surface_notification`; the caller has already resolved the
/// `delegation.surface_child_process_notifications` config (the None arm takes
/// the DEFAULT_CONFIG value, False).
pub fn should_surface_notification(evt: &Value, surface_child: Option<bool>) -> bool {
    if !is_child_process_notification(evt) {
        return true;
    }
    surface_child.unwrap_or(false)
}

/// Upstream `agent.completion_notices.awaiting.retained_for_delivery`: a
/// finished entry whose completion is not yet published — pruning it would
/// erase the only record that a notice is coming.
fn retained_for_delivery(state: &SessionMutable, event: &Event) -> bool {
    state.finish_claimed && !event.is_set()
}

/// Upstream `hosted_scope.producer_fields`: the producer identity a
/// notification about a hosted agent's record carries (nothing for a local one,
/// so local events are unchanged).
pub fn producer_fields(sandbox_key: &str) -> Value {
    if sandbox_key.is_empty() {
        json!({})
    } else {
        json!({ "sandbox_key": sandbox_key })
    }
}

/// Upstream `hosted_scope.sandbox_visible`: a local activity sees local records
/// as today; a hosted agent sees only its own, and an activity with no hosted
/// scope bound sees no hosted agent's. Anything else is indistinguishable from
/// a missing record. The bound-scope lookup is
/// [`RegistryHost::current_sandbox_key`].
pub fn sandbox_visible(host: &dyn RegistryHost, sandbox_key: &str) -> bool {
    sandbox_key == host.current_sandbox_key()
}

/// Upstream `hosted_scope.event_visible`.
pub fn event_visible(host: &dyn RegistryHost, evt: &Value) -> bool {
    sandbox_visible(
        host,
        evt.get("sandbox_key").and_then(Value::as_str).unwrap_or(""),
    )
}

/// Upstream `tools.process_registry_stdin._no_pty_reason`: why a pty=true
/// relaunch of this local pipe-mode session would not help, or None when it
/// would. A recorded `pty_fallback` means the request already failed.
fn no_pty_reason(host: &dyn RegistryHost, session: &ProcessSession) -> Option<String> {
    let fallback = session.state.lock().pty_fallback.clone();
    if !fallback.is_empty() {
        return Some(format!(
            "pty=true was requested but {fallback}, so it runs without stdin"
        ));
    }
    if !session.state.lock().output_log.is_empty() {
        return Some(
            "background processes here run in an isolated worker that cannot give them a \
             pseudo-terminal"
                .to_string(),
        );
    }
    if !host.pty_backend_available() {
        return Some("the PTY library (ptyprocess/pywinpty) is not installed".to_string());
    }
    None
}

/// Upstream `tools.process_registry_stdin.already_exited_error` (re-declared;
/// that row is unported): an exited pipe-mode process had no stdin; if it read
/// stdin it got EOF at once.
fn already_exited_error(host: &dyn RegistryHost, session: &ProcessSession) -> String {
    let stdin_present = session.state.lock().stdin.is_some();
    if session.process().is_some() || stdin_present {
        return "Process has already finished".to_string();
    }
    if let Some(reason) = no_pty_reason(host, session) {
        return format!(
            "Process has already finished. It ran without stdin ({reason}), so if it read stdin, \
             it got end-of-file at once. Pass input non-interactively instead (arguments, a \
             here-doc, or `printf ... | cmd`)."
        );
    }
    "Process has already finished. It was started without stdin (terminal background=true \
     without pty=true), so if it read stdin, it got end-of-file at once. Relaunch it with \
     terminal(background=true, pty=true) to send input."
        .to_string()
}

/// Upstream `tools.process_registry_stdin.stdin_unavailable_error`.
fn stdin_unavailable_error(host: &dyn RegistryHost, session: &ProcessSession) -> String {
    const NON_INTERACTIVE: &str =
        "Pass input non-interactively instead (arguments, a here-doc, or \
                                   `printf ... | cmd`).";
    if session.process().is_none() {
        return format!(
            "Process stdin not available: it runs on a non-local terminal backend (or was \
             recovered after a restart), which has no live stdin. {NON_INTERACTIVE}"
        );
    }
    if let Some(reason) = no_pty_reason(host, session) {
        return format!(
            "This process has no stdin: {reason}. Relaunching with pty=true would not help. \
             {NON_INTERACTIVE}"
        );
    }
    "This process was started without stdin (terminal background=true without pty=true). \
     Relaunch it with terminal(background=true, pty=true) to send input."
        .to_string()
}

/// Python `str.splitlines()`: split on the full line-boundary set, keeping no
/// terminators. Rust `str::lines` misses `\r`-alone and the Unicode set.
fn py_splitlines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut start = 0usize;
    let mut idx = 0usize;
    while idx < chars.len() {
        let (pos, ch) = chars[idx];
        let boundary_len = match ch {
            '\n' | '\r' | '\u{0B}' | '\u{0C}' | '\u{85}' | '\u{2028}' | '\u{2029}' | '\u{1C}'
            | '\u{1D}' | '\u{1E}' => {
                if ch == '\r' && chars.get(idx + 1).map(|(_, c)| *c) == Some('\n') {
                    2
                } else {
                    1
                }
            }
            _ => 0,
        };
        if boundary_len > 0 {
            lines.push(&text[start..pos]);
            start = pos + boundary_len;
            if boundary_len == 2 {
                idx += 1;
            }
        }
        idx += 1;
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// Python `s[-n:]` over chars.
fn py_tail_chars(s: &str, n: usize) -> String {
    if n == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= n {
        return s.to_string();
    }
    s.chars().skip(count - n).collect()
}

/// Python `slice(start, stop).indices(len)` for a positive step: negative
/// indices count from the end, both clamp to `[0, len]`.
fn py_slice_indices(start: i64, stop: i64, len: usize) -> (i64, i64) {
    let n = len as i64;
    let resolve = |v: i64| -> i64 {
        if v < 0 {
            (n + v).max(0)
        } else {
            v.min(n)
        }
    };
    (resolve(start), resolve(stop))
}

/// `shlex.quote`: leave shell-safe bytes bare, single-quote the rest.
fn shell_quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }
    if value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&byte))
    {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

static SESSION_SEQ: AtomicU64 = AtomicU64::new(0);
static EVENT_SEQ: AtomicU64 = AtomicU64::new(0);

fn hash_hex(parts: &[&[u8]], bytes: usize) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    let digest = hasher.finalize();
    digest
        .iter()
        .take(bytes)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Upstream `f"proc_{uuid.uuid4().hex[:12]}"`; no uuid4 in std, so entropy
/// comes from wall time + PID + a counter (see module DIVERGENCES).
fn new_session_id() -> String {
    let seq = SESSION_SEQ.fetch_add(1, Ordering::Relaxed).to_le_bytes();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos().to_le_bytes())
        .unwrap_or([0u8; 16]);
    let pid = std::process::id().to_le_bytes();
    format!("proc_{}", hash_hex(&[&nanos, &pid, &seq], 6))
}

/// Upstream `uuid.uuid4().hex` (32 chars) for watch-event ids.
fn new_event_id() -> String {
    let seq = EVENT_SEQ.fetch_add(1, Ordering::Relaxed).to_le_bytes();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos().to_le_bytes())
        .unwrap_or([0u8; 16]);
    hash_hex(&[&nanos, &seq], 16)
}

fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Anchor for the monotonic clock's f64 form; only deltas are used, so a
/// lazily-fixed origin matches `time.monotonic()`'s opaque base.
fn monotonic_seconds() -> f64 {
    static ANCHOR: OnceLock<Instant> = OnceLock::new();
    let anchor = ANCHOR.get_or_init(Instant::now);
    anchor.elapsed().as_secs_f64()
}

/// `threading.Event`: set/clear/is_set plus a timed wait.
#[derive(Debug, Default)]
pub struct Event {
    set: Mutex<bool>,
    cv: Condvar,
}

impl Event {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self) {
        *self.set.lock() = true;
        self.cv.notify_all();
    }

    pub fn clear(&self) {
        *self.set.lock() = false;
    }

    pub fn is_set(&self) -> bool {
        *self.set.lock()
    }

    /// Returns whether the event is set after waiting up to `timeout`.
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let guard = self.set.lock();
        let (guard, result) = self.cv.wait_timeout_while(guard, timeout, |set| !*set);
        let _ = deadline;
        if result.timed_out() {
            *guard
        } else {
            true
        }
    }
}

/// `ExactValueStreamScrubber` seam (`agent.redaction.exact_stream`, separate
/// row): values are masked on the way IN, because a reader cut through a
/// registered secret leaves a fragment no exact scrub matches.
pub trait StreamScrubber: Send + Sync {
    fn feed(&mut self, text: &str) -> String;
    fn flush(&mut self) -> String;
}

/// Default scrubber: pass every byte through untouched (upstream's scrubber is
/// built from profile secrets; without any registered secrets it is identity).
pub struct PassthroughScrubber;

impl StreamScrubber for PassthroughScrubber {
    fn feed(&mut self, text: &str) -> String {
        text.to_string()
    }

    fn flush(&mut self) -> String {
        String::new()
    }
}

/// One reply from a sandbox backend's `execute()`. Mirrors the dict fields the
/// registry reads: `output`, `returncode`, and `cwd_fallback.used`.
#[derive(Debug, Clone, Default)]
pub struct EnvReply {
    pub output: String,
    pub returncode: Option<i32>,
    pub cwd_fallback_used: Option<String>,
}

/// A non-local backend environment (`session.env_ref`). Upstream duck-types it;
/// only `execute` and the two flags the registry reads are required.
pub trait SandboxEnv: Send + Sync {
    fn execute(
        &self,
        command: &str,
        cwd: &str,
        timeout: u64,
        rewrite_compound_background: bool,
        allow_cwd_fallback: bool,
    ) -> Result<EnvReply, String>;

    /// Upstream `getattr(env, "get_temp_dir", None)`.
    fn get_temp_dir(&self) -> Option<String> {
        None
    }

    /// Upstream `getattr(env, "cleanup_stops_processes", True)` (env-scope row).
    fn cleanup_stops_processes(&self) -> bool {
        true
    }
}

/// Read end of a child's stdout (real pipe or test double).
pub trait ReadSend: Send {
    fn read_chunk(&mut self, n: usize) -> io::Result<Vec<u8>>;
    /// OS fd for select-based waiting; `None` when the stream has no real fd
    /// (upstream: mocked/alternate streams use the blocking read instead).
    fn raw_fd(&self) -> Option<i64> {
        None
    }
}

/// Write end of a child's stdin (real pipe or test double).
pub trait WriteSend: Send {
    fn write_bytes(&mut self, data: &[u8]) -> io::Result<()>;
    fn flush_out(&mut self) -> io::Result<()>;
    fn close_out(&mut self) -> io::Result<()>;
}

impl ReadSend for ChildStdout {
    fn read_chunk(&mut self, n: usize) -> io::Result<Vec<u8>> {
        let mut buf = vec![0u8; n];
        let read = Read::read(self, &mut buf)?;
        buf.truncate(read);
        Ok(buf)
    }

    fn raw_fd(&self) -> Option<i64> {
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            Some(self.as_raw_fd() as i64)
        }
        #[cfg(not(unix))]
        {
            None
        }
    }
}

impl WriteSend for ChildStdin {
    fn write_bytes(&mut self, data: &[u8]) -> io::Result<()> {
        Write::write_all(self, data)
    }

    fn flush_out(&mut self) -> io::Result<()> {
        Write::flush(self)
    }

    fn close_out(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The retained `subprocess.Popen`-equivalent handle (reaping only; the stdio
/// pipes are stored separately so the reader thread can own its read).
pub trait RawChild: Send + Sync {
    fn pid(&self) -> Option<i64>;
    /// `Popen.poll()`: `None` while running.
    fn poll(&self) -> Option<i32>;
    /// `Popen.wait()`.
    fn wait(&self) -> Result<i32, String>;
}

/// Real local child: `std::process::Child` behind a mutex.
pub struct StdChild {
    child: Mutex<Child>,
}

/// What a local child's stdout writes to: a pipe the registry reads, or the
/// worker's output log file.
pub enum SpawnOut {
    Pipe,
    File(PathBuf),
}

impl std::fmt::Debug for SpawnOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpawnOut::Pipe => write!(f, "Pipe"),
            SpawnOut::File(path) => write!(f, "File({})", path.display()),
        }
    }
}

/// Everything `ProcessOwnershipMixin._spawn_job` would hand to `Popen`.
#[derive(Debug)]
pub struct SpawnRequest {
    pub argv: Vec<String>,
    pub cwd: Option<String>,
    pub env: HashMap<String, String>,
    pub stdout: SpawnOut,
    pub merge_stderr: bool,
    pub stdin_devnull: bool,
}

/// A spawned child plus its stdio ends, split out for the reader thread.
pub struct SpawnedChild {
    pub child: Arc<dyn RawChild>,
    pub stdout: Option<Box<dyn ReadSend>>,
    pub stdin: Option<Box<dyn WriteSend>>,
}

impl StdChild {
    /// Upstream `Popen(argv, start_new_session=True, ...)`: setsid on POSIX,
    /// stdin=DEVNULL, stdout=pipe (or the worker's log file), stderr merged
    /// into stdout.
    pub fn spawn(req: &SpawnRequest) -> io::Result<SpawnedChild> {
        let mut command = Command::new(&req.argv[0]);
        command.args(&req.argv[1..]);
        if let Some(cwd) = &req.cwd {
            command.current_dir(cwd);
        }
        for (key, value) in &req.env {
            command.env(key, value);
        }
        command.stdin(Stdio::null());
        command.stdout(match &req.stdout {
            SpawnOut::Pipe => Stdio::piped(),
            SpawnOut::File(file) => Stdio::from(std::fs::File::create(file)?),
        });
        if req.merge_stderr {
            command.stderr(match &req.stdout {
                SpawnOut::Pipe => Stdio::piped(),
                SpawnOut::File(_) => Stdio::null(),
            });
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // start_new_session=True: the worker gets its own session so an
            // interactive TUI's foreground group is never stopped by a
            // background spawn (#70716).
            unsafe {
                command.pre_exec(|| {
                    if libc::setsid() == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        let mut child = command.spawn()?;
        let stdout = child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn ReadSend>);
        let stdin = child
            .stdin
            .take()
            .map(|s| Box::new(s) as Box<dyn WriteSend>);
        Ok(SpawnedChild {
            child: Arc::new(StdChild {
                child: Mutex::new(child),
            }),
            stdout,
            stdin,
        })
    }
}

impl RawChild for StdChild {
    fn pid(&self) -> Option<i64> {
        self.child.lock().id().try_into().ok()
    }

    fn poll(&self) -> Option<i32> {
        self.child
            .lock()
            .try_wait()
            .ok()
            .flatten()
            .and_then(|s| s.code())
    }

    fn wait(&self) -> Result<i32, String> {
        self.child
            .lock()
            .wait()
            .map(|status| status.code().unwrap_or(-1))
            .map_err(|e| e.to_string())
    }
}

/// A PTY handle (`ptyprocess.PtyProcess`-equivalent). POSIX reads bytes; a
/// Windows ConPTY host yields text but the byte form round-trips.
pub trait PtyHandle: Send + Sync {
    fn pid(&self) -> Option<i64>;
    fn isalive(&self) -> bool;
    /// Read up to `n` bytes; `Err` covers EOF (upstream `EOFError`) and errors.
    fn read(&self, n: usize) -> io::Result<Vec<u8>>;
    fn write(&self, data: &[u8]) -> Result<(), String>;
    fn terminate(&self, force: bool) -> Result<(), String>;
    /// `ptyprocess.wait()`.
    fn wait(&self) -> Result<i32, String>;
    /// `exitstatus`, `None` until reaped.
    fn exitstatus(&self) -> Option<i32>;
    /// `ptyprocess.sendeof()`.
    fn send_eof(&self) -> Result<(), String>;
    /// Idempotent master-fd close; raises only if the child ignores SIGKILL.
    fn close(&self) -> Result<(), String>;
}

/// Upstream `winpty`/`ptyprocess` import failure — the pipe-fallback trigger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PtySpawnError {
    /// The PTY library is not installed (upstream `ImportError`).
    NoBackend,
    /// Any other spawn failure (upstream re-raised exception text).
    Failed(String),
}

/// Immutable-at-rest session fields; everything upstream mutates under
/// `session._lock` lives in [`SessionMutable`].
pub struct ProcessSession {
    /// "proc_xxxxxxxxxxxx".
    pub id: String,
    pub command: String,
    /// RAW spawning task id ("sa-..."); ownership checks must use this, not
    /// task_id. Mutated only by `transfer_ownership` under the registry lock.
    pub owner_task_id: Mutex<String>,
    /// Hosted agent whose sandbox it runs in ("" = local activity).
    pub sandbox_key: String,
    /// time.time() of spawn.
    pub started_at: f64,
    pub max_output_chars: usize,
    /// Recovered from checkpoint (no pipe).
    pub detached: bool,
    /// "host" for local/PTY PIDs, "sandbox" for env-local PIDs.
    pub pid_scope: String,
    /// Spawned via a wsl[.exe] launcher chain (#120546).
    pub wsl_chain: bool,
    /// Opt out of agent-lifecycle cleanup (#41225).
    pub persist_on_release: bool,
    /// Environment object (sandbox spawns).
    pub env_ref: Option<Arc<dyn SandboxEnv>>,
    pub(crate) state: Mutex<SessionMutable>,
    /// Set by the `_move_to_finished` call that moved the session out of
    /// `_running`; only that call publishes the completion, so a duplicate
    /// finisher must not release waiters early.
    pub(crate) completion_event: Event,
    /// `_reader_finish_requested`: poll/kill asked this reader to stop.
    pub(crate) finish_requested: Event,
    self_weak: Mutex<Weak<ProcessSession>>,
}

/// Everything guarded by `session._lock` upstream.
pub struct SessionMutable {
    /// Task/sandbox isolation key (CONTAINER key, may be collapsed by
    /// `_resolve_container_task_id`).
    pub task_id: String,
    /// RAW spawning task id ("sa-..."); ownership checks must use this.
    pub owner_task_id: String,
    /// Gateway session key (reset protection).
    pub session_key: String,
    pub cwd: Option<String>,
    pub pid: Option<i64>,
    /// Kernel start ticks (/proc/<pid>/stat f22) — PID-reuse guard.
    pub host_start_time: Option<i64>,
    /// Child handle (local only).
    pub process: Option<Arc<dyn RawChild>>,
    pub stdout: Option<Box<dyn ReadSend>>,
    pub stdin: Option<Box<dyn WriteSend>>,
    pub pty: Option<Arc<dyn PtyHandle>>,
    pub exited: bool,
    /// time.time() of the FIRST move to finished (0 = unknown).
    pub exited_at: f64,
    /// None while running.
    pub exit_code: Option<i32>,
    /// exited|killed|lost.
    pub completion_reason: String,
    /// process.kill|kill_all|backend_lost|env_closed.
    pub termination_source: String,
    /// Rolling tail (last `max_output_chars` chars).
    pub output_buffer: String,
    /// Transient scope unit name when spawned under systemd-run.
    pub systemd_unit: String,
    /// Why a pty=true local spawn runs in pipe mode instead.
    pub pty_fallback: String,
    /// Why a subagent handed this process to its parent (rides the notice).
    pub handoff_note: String,
    /// File the process writes to (worker spawns; no pipe to lose).
    pub output_log: String,
    // Watcher routing fields (persisted for crash recovery).
    pub watcher_platform: String,
    pub watcher_chat_id: String,
    pub watcher_user_id: String,
    pub watcher_user_name: String,
    pub watcher_thread_id: String,
    /// Triggering message id — reply anchor for topic routing.
    pub watcher_message_id: String,
    /// 0 = no watcher configured.
    pub watcher_interval: i64,
    /// Session-db id of the spawning conversation.
    pub parent_session_id: String,
    /// Queue an agent notification on exit.
    pub notify_on_complete: bool,
    /// Output chars the completion carries; 0 = COMPLETION_OUTPUT_CHARS.
    pub completion_output_chars: i64,
    pub watch_patterns: Vec<String>,
    /// 0 = off; else a "heartbeat" event every N s while running.
    pub heartbeat_seconds: i64,
    /// Chars ever ingested (the buffer is a rolling tail).
    pub total_output_chars: i64,
    pub(crate) scrubber: Box<dyn StreamScrubber>,
    pub(crate) heartbeat_last: f64,
    pub(crate) heartbeat_total_at_last: i64,
    pub(crate) heartbeat_seq: i64,
    /// Total matches delivered.
    pub(crate) watch_hits: u64,
    /// Matches dropped by rate limit.
    pub(crate) watch_suppressed: u64,
    /// Permanently killed after strike limit.
    pub(crate) watch_disabled: bool,
    /// Rate-limit window state (see WATCH_*). A strike is a WINDOW with drops,
    /// not a drop.
    pub(crate) watch_cooldown_until: f64,
    pub(crate) watch_strike_candidate: bool,
    pub(crate) watch_consecutive_strikes: u64,
    /// The last stop of `systemd_unit` failed, so its descendants may still be
    /// alive; bulk cleanup retries the stop even after the session finished.
    pub(crate) scope_stop_pending: bool,
    pub(crate) reader_alive: bool,
    pub(crate) reader_selectable: bool,
    /// See `ProcessOwnershipMixin`: None when the job is not owned.
    pub(crate) owned_pgid: Option<i64>,
}

/// Constructor input for [`ProcessSession`]; mirrors the upstream dataclass
/// keyword surface (plus the fields tests set directly).
#[derive(Default)]
pub struct SessionSpec {
    pub id: String,
    pub command: String,
    pub task_id: String,
    pub owner_task_id: String,
    pub sandbox_key: String,
    pub session_key: String,
    pub cwd: Option<String>,
    pub started_at: f64,
    pub max_output_chars: usize,
    pub detached: bool,
    pub pid_scope: String,
    pub wsl_chain: bool,
    pub persist_on_release: bool,
    pub env_ref: Option<Arc<dyn SandboxEnv>>,
    pub pid: Option<i64>,
    pub host_start_time: Option<i64>,
    pub process: Option<Arc<dyn RawChild>>,
    pub exited: bool,
    pub exited_at: f64,
    pub exit_code: Option<i32>,
    pub completion_reason: String,
    pub termination_source: String,
    pub output_buffer: String,
    pub total_output_chars: i64,
    pub systemd_unit: String,
    pub pty_fallback: String,
    pub handoff_note: String,
    pub output_log: String,
    pub watcher_platform: String,
    pub watcher_chat_id: String,
    pub watcher_user_id: String,
    pub watcher_user_name: String,
    pub watcher_thread_id: String,
    pub watcher_message_id: String,
    pub watcher_interval: i64,
    pub parent_session_id: String,
    pub notify_on_complete: bool,
    pub completion_output_chars: i64,
    pub watch_patterns: Vec<String>,
    pub heartbeat_seconds: i64,
    pub scrubber: Option<Box<dyn StreamScrubber>>,
}

impl ProcessSession {
    /// Upstream `ProcessSession(...)` plus `__post_init__` (an owner-less
    /// session is owned by its own task, so ownership checks compare
    /// `owner_task_id` alone instead of repeating an `or task_id` fallback at
    /// every call site).
    pub fn new(spec: SessionSpec) -> Arc<Self> {
        let max_output_chars = if spec.max_output_chars == 0 {
            MAX_OUTPUT_CHARS
        } else {
            spec.max_output_chars
        };
        let completion_reason = if spec.completion_reason.is_empty() {
            "exited".to_string()
        } else {
            spec.completion_reason
        };
        let owner_task_id = if spec.owner_task_id.is_empty() {
            spec.task_id.clone()
        } else {
            spec.owner_task_id
        };
        let session = Arc::new(Self {
            owner_task_id: Mutex::new(owner_task_id),
            id: spec.id,
            command: spec.command,
            sandbox_key: spec.sandbox_key,
            started_at: spec.started_at,
            max_output_chars,
            detached: spec.detached,
            pid_scope: if spec.pid_scope.is_empty() {
                "host".to_string()
            } else {
                spec.pid_scope
            },
            wsl_chain: spec.wsl_chain,
            persist_on_release: spec.persist_on_release,
            env_ref: spec.env_ref,
            state: Mutex::new(SessionMutable {
                task_id: spec.task_id,
                session_key: spec.session_key,
                cwd: spec.cwd,
                pid: spec.pid,
                host_start_time: spec.host_start_time,
                process: spec.process,
                stdout: None,
                stdin: None,
                pty: None,
                exited: spec.exited,
                exited_at: spec.exited_at,
                exit_code: spec.exit_code,
                completion_reason,
                termination_source: spec.termination_source,
                output_buffer: spec.output_buffer,
                systemd_unit: spec.systemd_unit,
                pty_fallback: spec.pty_fallback,
                handoff_note: spec.handoff_note,
                output_log: spec.output_log,
                watcher_platform: spec.watcher_platform,
                watcher_chat_id: spec.watcher_chat_id,
                watcher_user_id: spec.watcher_user_id,
                watcher_user_name: spec.watcher_user_name,
                watcher_thread_id: spec.watcher_thread_id,
                watcher_message_id: spec.watcher_message_id,
                watcher_interval: spec.watcher_interval,
                parent_session_id: spec.parent_session_id,
                notify_on_complete: spec.notify_on_complete,
                completion_output_chars: spec.completion_output_chars,
                watch_patterns: spec.watch_patterns,
                heartbeat_seconds: spec.heartbeat_seconds,
                total_output_chars: spec.total_output_chars,
                scrubber: spec
                    .scrubber
                    .unwrap_or_else(|| Box::new(PassthroughScrubber)),
                heartbeat_last: 0.0,
                heartbeat_total_at_last: 0,
                heartbeat_seq: 0,
                watch_hits: 0,
                watch_suppressed: 0,
                watch_disabled: false,
                watch_cooldown_until: 0.0,
                watch_strike_candidate: false,
                watch_consecutive_strikes: 0,
                scope_stop_pending: false,
                reader_alive: false,
                reader_selectable: false,
                owned_pgid: None,
            }),
            completion_event: Event::new(),
            finish_requested: Event::new(),
            self_weak: Mutex::new(Weak::new()),
        });
        *session.self_weak.lock() = Arc::downgrade(&session);
        session
    }

    pub fn task_id(&self) -> String {
        self.state.lock().task_id.clone()
    }

    pub fn owner_task_id(&self) -> String {
        self.owner_task_id.lock().clone()
    }

    pub fn session_key(&self) -> String {
        self.state.lock().session_key.clone()
    }

    pub fn cwd(&self) -> Option<String> {
        self.state.lock().cwd.clone()
    }

    pub fn process(&self) -> Option<Arc<dyn RawChild>> {
        self.state.lock().process.clone()
    }

    pub fn pty(&self) -> Option<Arc<dyn PtyHandle>> {
        self.state.lock().pty.clone()
    }

    pub fn exited(&self) -> bool {
        self.state.lock().exited
    }

    pub fn exit_code(&self) -> Option<i32> {
        self.state.lock().exit_code
    }

    pub fn pid(&self) -> Option<i64> {
        self.state.lock().pid
    }

    pub fn host_start_time(&self) -> Option<i64> {
        self.state.lock().host_start_time
    }

    pub fn output_buffer(&self) -> String {
        self.state.lock().output_buffer.clone()
    }

    /// Point-in-time read of everything a consumer (results ledger, gateway,
    /// tests) needs; the mutable state stays behind the session lock.
    pub fn snapshot(&self) -> SessionSnapshot {
        let st = self.state.lock();
        SessionSnapshot {
            id: self.id.clone(),
            command: self.command.clone(),
            task_id: st.task_id.clone(),
            owner_task_id: self.owner_task_id.lock().clone(),
            sandbox_key: self.sandbox_key.clone(),
            session_key: st.session_key.clone(),
            cwd: st.cwd.clone(),
            started_at: self.started_at,
            max_output_chars: self.max_output_chars,
            detached: self.detached,
            pid_scope: self.pid_scope.clone(),
            wsl_chain: self.wsl_chain,
            persist_on_release: self.persist_on_release,
            pid: st.pid,
            host_start_time: st.host_start_time,
            exited: st.exited,
            exited_at: st.exited_at,
            exit_code: st.exit_code,
            completion_reason: st.completion_reason.clone(),
            termination_source: st.termination_source.clone(),
            output_buffer: st.output_buffer.clone(),
            total_output_chars: st.total_output_chars,
            systemd_unit: st.systemd_unit.clone(),
            pty_fallback: st.pty_fallback.clone(),
            handoff_note: st.handoff_note.clone(),
            output_log: st.output_log.clone(),
            watcher_platform: st.watcher_platform.clone(),
            watcher_chat_id: st.watcher_chat_id.clone(),
            watcher_user_id: st.watcher_user_id.clone(),
            watcher_user_name: st.watcher_user_name.clone(),
            watcher_thread_id: st.watcher_thread_id.clone(),
            watcher_message_id: st.watcher_message_id.clone(),
            watcher_interval: st.watcher_interval,
            parent_session_id: st.parent_session_id.clone(),
            notify_on_complete: st.notify_on_complete,
            completion_output_chars: st.completion_output_chars,
            watch_patterns: st.watch_patterns.clone(),
            heartbeat_seconds: st.heartbeat_seconds,
            watch_disabled: st.watch_disabled,
            watch_hits: st.watch_hits,
            finish_claimed: st.finish_claimed,
            reader_alive: st.reader_alive,
        }
    }

    /// Append to the rolling output buffer under the session lock, keeping the
    /// tail.
    pub fn append_output(&self, text: &str) {
        let mut st = self.state.lock();
        append_locked(&mut st, self.max_output_chars, text, false);
    }

    /// Append unless the session has exited. Decided under the lock a kill
    /// holds while it snapshots the output and sets `exited`, so a chunk is
    /// either in the kill's receipt or dropped, never added after it.
    pub fn append_output_if_running(&self, text: &str) -> bool {
        let mut st = self.state.lock();
        if st.exited {
            return false;
        }
        append_locked(&mut st, self.max_output_chars, text, false);
        true
    }

    /// Record an exit unless one is already recorded: the first observer's
    /// result (a raced kill, an env-close settlement, a reconcile) stands.
    /// Returns whether it recorded.
    pub fn mark_exited(&self, exit_code: Option<i32>, reason: &str, source: &str) -> bool {
        let mut st = self.state.lock();
        if st.exited {
            return false;
        }
        append_locked(&mut st, self.max_output_chars, "", true); // final: stream ended
        st.exited = true;
        st.exit_code = exit_code;
        st.completion_reason = reason.to_string();
        if !source.is_empty() {
            st.termination_source = source.to_string();
        }
        true
    }
}

/// A point-in-time read of a session (see [`ProcessSession::snapshot`]).
#[derive(Debug, Clone, Default)]
pub struct SessionSnapshot {
    pub id: String,
    pub command: String,
    pub task_id: String,
    pub owner_task_id: String,
    pub sandbox_key: String,
    pub session_key: String,
    pub cwd: Option<String>,
    pub started_at: f64,
    pub max_output_chars: usize,
    pub detached: bool,
    pub pid_scope: String,
    pub wsl_chain: bool,
    pub persist_on_release: bool,
    pub pid: Option<i64>,
    pub host_start_time: Option<i64>,
    pub exited: bool,
    pub exited_at: f64,
    pub exit_code: Option<i32>,
    pub completion_reason: String,
    pub termination_source: String,
    pub output_buffer: String,
    pub total_output_chars: i64,
    pub systemd_unit: String,
    pub pty_fallback: String,
    pub handoff_note: String,
    pub output_log: String,
    pub watcher_platform: String,
    pub watcher_chat_id: String,
    pub watcher_user_id: String,
    pub watcher_user_name: String,
    pub watcher_thread_id: String,
    pub watcher_message_id: String,
    pub watcher_interval: i64,
    pub parent_session_id: String,
    pub notify_on_complete: bool,
    pub completion_output_chars: i64,
    pub watch_patterns: Vec<String>,
    pub heartbeat_seconds: i64,
    pub watch_disabled: bool,
    pub watch_hits: u64,
    pub finish_claimed: bool,
    pub reader_alive: bool,
}

/// `ProcessSession._append_locked`: scrub, append, keep the tail, count chars.
fn append_locked(
    state: &mut SessionMutable,
    max_output_chars: usize,
    text: &str,
    final_chunk: bool,
) {
    let mut text = state.scrubber.feed(text);
    if final_chunk {
        // final: stream ended
        text.push_str(&state.scrubber.flush());
    }
    state.output_buffer.push_str(&text);
    state.total_output_chars += text.chars().count() as i64;
    let count = state.output_buffer.chars().count();
    if count > max_output_chars {
        state.output_buffer = py_tail_chars(&state.output_buffer, max_output_chars);
    }
}

/// The host-supplied dependencies. Every method has a default that reproduces
/// the upstream LOCAL (non-hosted, non-worker, no-config) behavior, except
/// [`RegistryHost::find_shell`], which upstream resolves from the environment
/// and which every caller must inject (RULES §0.1: no env reads in crate src).
pub trait RegistryHost: Send + Sync {
    /// `time.time()`.
    fn time_now(&self) -> f64 {
        now_seconds()
    }

    /// `time.monotonic()`.
    fn time_monotonic(&self) -> f64 {
        monotonic_seconds()
    }

    /// `hosted_scope.current_sandbox_key` — the bound hosted agent's sandbox
    /// key, or "" outside a hosted scope.
    fn current_sandbox_key(&self) -> String {
        String::new()
    }

    /// `hosted_scope.hosted_scope() is not None`.
    fn hosted(&self) -> bool {
        false
    }

    /// `gateway.session_context.get_session_env(key, "")`.
    fn session_env(&self, _key: &str) -> Option<String> {
        None
    }

    /// `agent.runtime_session_store.is_worker_process()`.
    fn is_worker_process(&self) -> bool {
        false
    }

    /// `hermes_cli.config.cfg_get(read_raw_config(), section, key)`: `None`
    /// falls back to the upstream `DEFAULT_CONFIG` values at the call sites
    /// (`daemon_term_grace_seconds` 2.0, `oneshot_completion_wait_seconds`
    /// 600.0, `surface_child_process_notifications` False).
    fn config_value(&self, _section: &str, _key: &str) -> Option<Value> {
        None
    }

    /// `terminal_backends.local._find_shell()`. Required: upstream reads
    /// `$SHELL`/the bundled bash; the embedding crate injects its resolution.
    fn find_shell(&self) -> String;

    /// `terminal_backends.local._resolve_safe_cwd(cwd or os.getcwd())`.
    fn resolve_safe_cwd(&self, cwd: Option<&str>) -> String {
        match cwd {
            Some(cwd) => cwd.to_string(),
            None => std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }

    /// `terminal_backends.sudo._rewrite_compound_background` (#68915).
    fn rewrite_compound_background(&self, command: &str) -> String {
        command.to_string()
    }

    /// `terminal_backends.local._append_dropped_path_entries` (#56634).
    fn append_dropped_path_entries(&self, command: &str, _parent_path: &str) -> String {
        command.to_string()
    }

    /// `agent.session_client_env.toolchain_environ(routed_terminal_base())`
    /// sanitized by `_sanitize_subprocess_env` + `_terminal_env`; the default
    /// passes the caller's `env_vars` through (a local activity's profile base).
    fn spawn_env_base(&self, env_vars: &HashMap<String, String>) -> HashMap<String, String> {
        env_vars.clone()
    }

    /// `gateway.restart.is_gateway_supervisor_process` (POSIX gate only).
    fn is_supervised_gateway(&self) -> bool {
        false
    }

    /// `gateway.systemd_scope._systemd_run_user_scope_available()`.
    fn systemd_run_user_scope_available(&self) -> bool {
        false
    }

    /// `gateway.systemd_scope._build_systemd_scope_argv`.
    fn build_systemd_scope_argv(&self, argv: Vec<String>, _unit_suffix: &str) -> Vec<String> {
        argv
    }

    /// `gateway.systemd_scope.systemd_user_bus_env`.
    fn systemd_user_bus_env(&self, env: HashMap<String, String>) -> HashMap<String, String> {
        env
    }

    /// `gateway.systemd_scope._stop_systemd_unit`.
    fn stop_systemd_unit(&self, _unit: &str) -> bool {
        false
    }

    /// `gateway.status._pid_exists` (upstream `_is_host_pid_alive`).
    fn host_pid_alive(&self, _pid: i64) -> bool {
        false
    }

    /// `gateway.status.get_process_start_time` (kernel start ticks).
    fn process_start_time(&self, _pid: i64) -> Option<i64> {
        None
    }

    /// `ProcessTerminationMixin._terminate_host_pid` (separate ledger row):
    /// tree-kill a host PID, revalidating `expected_start` first.
    fn terminate_host_pid(&self, _pid: Option<i64>, _expected_start: Option<i64>) {}

    /// `ProcessTerminationMixin._post_kill_survivors` (separate row): host PIDs
    /// still alive once the kill signals landed (#115490). Fail-closed.
    fn post_kill_survivors(&self, _session: &ProcessSession) -> Vec<i64> {
        Vec::new()
    }

    /// `tools.process_registry_wait.max_wait_timeout` (`TERMINAL_TIMEOUT`,
    /// default 180; the env read belongs to the embedding crate).
    fn max_wait_timeout(&self) -> i64 {
        180
    }

    /// `tools.context.is_interrupted()`; the crate's interrupt port is the
    /// local equivalent.
    fn is_interrupted(&self) -> bool {
        crate::interrupt::is_interrupted()
    }

    /// `tools.context.consume_yield(thread)`: a mid-turn steer/redirect.
    fn consume_yield(&self, _thread: std::thread::ThreadId) -> bool {
        false
    }

    /// Retained receipt for a completed process (`process_registry_results`
    /// row). The caller passes the session; the host decides durability.
    fn save_completed_result(&self, _session: &ProcessSession) {}

    /// `load_completed_results(prefix)`: retained receipts as sessions.
    fn load_completed_results(&self, _prefix: &str) -> HashMap<String, Arc<ProcessSession>> {
        HashMap::new()
    }

    /// `agent.subagents.background.restore_undelivered_completions(queue)`.
    fn restore_undelivered_completions(&self, _queue: &CompletionQueue) -> usize {
        0
    }

    /// `agent.completion_notices.rendering.format_process_notification`;
    /// `None` drops the event from the drain results, exactly like upstream's
    /// `if text := format_process_notification(evt)`.
    fn format_process_notification(&self, _evt: &Value) -> Option<String> {
        None
    }

    /// `tools.terminal_tool_result._apply_output_transform_hook` (#70760).
    fn transform_output(
        &self,
        _command: &str,
        output: &str,
        _returncode: Option<i32>,
        _task_id: &str,
    ) -> String {
        output.to_string()
    }

    /// `agent.redact.redact_terminal_output(value, command)`; the ported
    /// `guard::redact_secrets` is the in-crate redaction row until agent.redact
    /// lands.
    fn redact_output(&self, value: &str, _command: &str) -> String {
        crate::guard::redact_secrets(value)
    }

    /// `agent.redact.redact_sensitive_text(command, code_file=True)`.
    fn redact_command(&self, command: &str) -> String {
        crate::guard::redact_secrets(command)
    }

    /// `tools.process_registry_stdin._pty_available`: whether a PTY backend
    /// exists to relaunch a pipe-mode session with.
    fn pty_backend_available(&self) -> bool {
        false
    }

    /// `ProcessOwnershipMixin._owns_job` (process_identity row): a local job's
    /// process group goes to the owner-death supervisor while it runs. The
    /// default caller (not Windows, not persisted, jobs not outliving the host,
    /// not a worker, not the supervised gateway) owns its jobs — the default
    /// spawn is therefore the plain detached `Popen` when this returns false.
    fn owns_job(&self, _persist_on_release: bool) -> bool {
        false
    }

    /// `ProcessOwnershipMixin._spawn_job` default: `Popen(start_new_session=True)`
    /// (unowned). A process-identity host overrides for `spawn_owned`.
    fn spawn_local_job(&self, req: &SpawnRequest) -> io::Result<SpawnedChild> {
        StdChild::spawn(req)
    }

    /// `ProcessOwnershipMixin._own_pty_job` default: no-op (unowned job).
    fn own_pty_job(&self, _session: &ProcessSession, _pty: &dyn PtyHandle) {}

    /// `ProcessOwnershipMixin._take_handoff_group` (yield-to-background).
    fn take_handoff_group(&self, _session: &ProcessSession, _child: &dyn RawChild) {}

    /// `ProcessOwnershipMixin._return_handoff_group` (handoff failed).
    fn return_handoff_group(&self, _session: &ProcessSession, _child: &dyn RawChild) {}

    /// `ProcessOwnershipMixin._release_job_group`.
    fn release_job_group(&self, _session: &ProcessSession) {}

    /// `hermes_cli.process_identity` owner pid: the parent for a managed
    /// worker, otherwise this interpreter (`os.getppid()`/`os.getpid()`).
    fn owner_pid(&self) -> u64 {
        std::process::id()
    }

    /// ptyprocess/pywinpty equivalent: `PtyProcess.spawn(argv, cwd, env,
    /// dimensions=(30, 120))`. Default: no backend installed (upstream
    /// `ImportError` → pipe fallback).
    fn spawn_pty(&self, _req: &SpawnRequest) -> Result<Box<dyn PtyHandle>, PtySpawnError> {
        Err(PtySpawnError::NoBackend)
    }

    /// The exact scrubber the spawning tool's profile builds.
    fn make_scrubber(&self) -> Box<dyn StreamScrubber> {
        Box::new(PassthroughScrubber)
    }
}

/// Unified queue for all background events (distinguished by "type"); the CLI
/// process_loop and the gateway drain it after each agent turn to trigger new
/// turns.
#[derive(Debug, Default)]
pub struct CompletionQueue {
    inner: Mutex<std::collections::VecDeque<Value>>,
}

impl CompletionQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// `queue.put`.
    pub fn put(&self, event: Value) {
        self.inner.lock().push_back(event);
    }

    /// `queue.get_nowait()`.
    pub fn get_nowait(&self) -> Option<Value> {
        self.inner.lock().pop_front()
    }

    /// `queue.empty()`.
    pub fn is_empty(&self) -> bool {
        self.inner.lock().is_empty()
    }

    pub fn len(&self) -> usize {
        self.inner.lock().len()
    }
}

/// `LogDelta` from `process_registry_env_log` (re-declared; separate row). One
/// parsed `log_delta_command` reply. `exit_code` is None while the process
/// runs; once it has exited it is the recorded code, or -1 when the wrapper
/// recorded none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogDelta {
    pub size: u64,
    pub offset: u64,
    pub exit_code: Option<i32>,
    pub delta: String,
}

/// Upstream `log_delta_command` (verbatim re-declaration). Shell command that
/// reads only the log bytes written since `offset` (cat-ing the whole file
/// every poll re-sends all output over docker/SSH) and reports the process
/// status in the same exec (sandboxes rate-limit exec starts, so one poll must
/// cost one). Prints one header line `"<size> <offset> <status>"` then the
/// bytes in `[offset, size)`. The status is `run` while `kill -0` on the pid
/// file succeeds, else `exit:<code>` (`exit:` with no digits when the exit file
/// is missing or unreadable). It sits in the header line, ahead of the delta,
/// so log content cannot forge it. The status is taken BEFORE the size (the
/// wrapper shell writes the exit file only after the command it wraps has
/// returned); the size is read before the tail and the tail cut at that same
/// size, so a growing file never sends a byte twice; a file that shrank was
/// rotated or truncated, so the offset drops to 0 and the reader starts over.
/// While the process runs, the window end is pulled back to a UTF-8 character
/// boundary: up to 3 trailing continuation bytes are held for the next poll.
pub fn log_delta_command(
    quoted_log_path: &str,
    offset: u64,
    quoted_pid_path: &str,
    quoted_exit_path: &str,
) -> String {
    format!(
        "if kill -0 \"$(cat {quoted_pid_path} 2>/dev/null)\" 2>/dev/null; then T=run; \
         else T=\"exit:$(cat {quoted_exit_path} 2>/dev/null | tr -dc '0-9')\"; fi; \
         O={offset}; \
         S=$({{ wc -c < {quoted_log_path}; }} 2>/dev/null | tr -dc '0-9'); \
         S=${{S:-0}}; \
         if [ \"$S\" -lt \"$O\" ]; then O=0; fi; \
         case \"$T\" in exit:*) ;; *) \
         N=0; P=$S; while [ \"$P\" -gt \"$O\" ] && [ \"$N\" -lt 3 ]; do \
         B=$(tail -c +$P {quoted_log_path} 2>/dev/null | head -c 1 | od -An -to1 | tr -dc '0-9'); \
         case \"$B\" in 2[0-7][0-7]) P=$((P-1)); N=$((N+1));; *) break;; esac; done; \
         if [ \"$N\" -gt 0 ] || [ \"$P\" -eq \"$S\" ]; then \
         B=$(tail -c +$P {quoted_log_path} 2>/dev/null | head -c 1 | od -An -to1 | tr -dc '0-9'); \
         case \"$B\" in 3[0-3][0-7]) L=2;; 3[4-5][0-7]) L=3;; 3[6-7][0-7]) L=4;; *) L=1;; esac; \
         if [ \"$L\" -gt $((N+1)) ]; then S=$((P-1)); fi; fi; \
         esac; \
         echo \"$S $O $T\"; \
         if [ \"$S\" -gt \"$O\" ]; then \
         tail -c +$((O+1)) {quoted_log_path} 2>/dev/null | head -c $((S-O)); fi"
    )
}

/// Upstream `parse_log_delta_reply`. `None` when there is no usable header
/// (command failed, shell missing a tool): the caller drops that reply rather
/// than act on a half-read value.
pub fn parse_log_delta_reply(raw: &str) -> Option<LogDelta> {
    // ASCII digits only, bounded so a mangled reply cannot hit a digit limit.
    let header_re =
        fancy_regex::Regex::new(r"^([0-9]{1,20}) ([0-9]{1,20}) (?:(run)|exit:([0-9]{0,9}))$")
            .ok()?;
    let (header, delta) = match raw.split_once('\n') {
        Some((header, delta)) => (header, delta),
        None => (raw, ""),
    };
    let captures = header_re.captures(header.trim()).ok()??;
    let size = captures.get(1)?.as_str().parse::<u64>().ok()?;
    let offset = captures.get(2)?.as_str().parse::<u64>().ok()?;
    let running = captures.get(3).is_some();
    let exit_code = if running {
        None
    } else {
        Some(
            captures
                .get(4)
                .and_then(|code| code.as_str().parse::<i32>().ok())
                .unwrap_or(-1),
        )
    };
    Some(LogDelta {
        size,
        offset,
        exit_code,
        delta: delta.to_string(),
    })
}

/// Upstream `fallback_exit_code`: separate liveness and exit-code reads for a
/// reply the combined command could not deliver, so a backend that mangles it
/// still sees the exit. `None` while the process looks alive, else the recorded
/// code (-1 if none).
fn fallback_exit_code(
    env: &dyn SandboxEnv,
    quoted_pid_path: &str,
    quoted_exit_path: &str,
) -> Option<i32> {
    let check = env
        .execute(
            &format!("kill -0 \"$(cat {quoted_pid_path} 2>/dev/null)\" 2>/dev/null; echo $?"),
            "/",
            5,
            true,
            false,
        )
        .ok()?;
    let check_output = check.output.trim().to_string();
    if check_output.is_empty()
        || check_output
            .lines()
            .last()
            .map(|line| line.trim() == "0")
            .unwrap_or(false)
    {
        return None;
    }
    let exit_str = env
        .execute(
            &format!("cat {quoted_exit_path} 2>/dev/null"),
            "/",
            5,
            true,
            false,
        )
        .ok()?
        .output
        .trim()
        .to_string();
    Some(
        exit_str
            .lines()
            .last()
            .and_then(|line| line.trim().parse::<i32>().ok())
            .unwrap_or(-1),
    )
}

/// `on_output(session, chunk)` — the desktop live-output sink.
pub type OutputSink = Arc<dyn Fn(&ProcessSession, &str) + Send + Sync>;
/// `on_close(session_or_none, process_id)` — the desktop tab-drop sink.
pub type CloseSink =
    Arc<dyn Fn(Option<Arc<ProcessSession>>, &str) -> Result<(), String> + Send + Sync>;

#[derive(Debug, Default)]
struct GlobalWatchState {
    window_start: f64,
    tripped_until: f64,
    window_hits: u64,
    suppressed_during_trip: u64,
}

enum ReaderKind {
    /// `_reader_loop`: read a local child's pipe.
    Pipe,
    /// `_log_reader_loop` (output-log mixin): tail a worker log file.
    Log,
    /// `_pty_reader_loop`.
    Pty,
    /// `_env_poller_loop`: poll a sandbox log file.
    EnvPoller {
        log_path: String,
        pid_path: String,
        exit_path: String,
    },
}

/// The registry. Thread-safe: accessed from executor threads (terminal_tool,
/// process handlers), the gateway loop (watchers, reset checks) and the cleanup
/// thread.
pub struct ProcessRegistry {
    host: Arc<dyn RegistryHost>,
    running: Mutex<IndexMap<String, Arc<ProcessSession>>>,
    finished: Mutex<IndexMap<String, Arc<ProcessSession>>>,
    /// Side-channel for check_interval watchers (gateway reads after agent run).
    pub pending_watchers: Mutex<Vec<Value>>,
    pub completion_queue: CompletionQueue,
    /// Completions the agent already consumed via wait()/read_log() (output in
    /// hand): drain loops AND gateway/tui watchers skip them.
    completion_consumed: Mutex<HashSet<String>>,
    /// Sessions merely *observed* exited via poll(). poll() is read-only and
    /// must NOT mark consumed (a status check would suppress the watcher's
    /// autonomous delivery turn), but the CLI has the poll result inline in the
    /// same turn, so drain_notifications() skips these to avoid a duplicate
    /// [SYSTEM: ...]; gateway/tui watchers deliberately ignore this set. #8228.
    poll_observed: Mutex<HashSet<String>>,
    /// Global watch-match circuit breaker across all sessions so concurrent
    /// siblings can't collectively flood the user.
    global_watch_lock: Mutex<GlobalWatchState>,
    /// Driver-installed sinks (desktop gateway).
    pub on_output: Mutex<Option<OutputSink>>,
    pub on_close: Mutex<Option<CloseSink>>,
    heartbeat_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Once-per-process restore flag (upstream class attribute).
    completions_restored: AtomicBool,
    /// Set by recover_from_checkpoint: this host re-adopts the jobs a crashed
    /// predecessor left running (see `_owns_job`).
    pub jobs_outlive_host: AtomicBool,
    self_weak: Mutex<Weak<ProcessRegistry>>,
}

impl ProcessRegistry {
    pub fn new(host: Arc<dyn RegistryHost>) -> Arc<Self> {
        let registry = Arc::new(Self {
            host,
            running: Mutex::new(IndexMap::new()),
            finished: Mutex::new(IndexMap::new()),
            pending_watchers: Mutex::new(Vec::new()),
            completion_queue: CompletionQueue::new(),
            completion_consumed: Mutex::new(HashSet::new()),
            poll_observed: Mutex::new(HashSet::new()),
            global_watch_lock: Mutex::new(GlobalWatchState::default()),
            on_output: Mutex::new(None),
            on_close: Mutex::new(None),
            heartbeat_thread: Mutex::new(None),
            completions_restored: AtomicBool::new(false),
            jobs_outlive_host: AtomicBool::new(false),
            self_weak: Mutex::new(Weak::new()),
        });
        *registry.self_weak.lock() = Arc::downgrade(&registry);
        registry
    }

    pub fn host(&self) -> &Arc<dyn RegistryHost> {
        &self.host
    }

    fn self_arc(&self) -> Arc<Self> {
        self.self_weak
            .lock()
            .upgrade()
            .expect("registry self-reference dropped while threads are running")
    }

    fn session_arc(&self, session: &ProcessSession) -> Arc<ProcessSession> {
        session
            .self_weak
            .lock()
            .upgrade()
            .expect("session self-reference dropped")
    }

    // ── heartbeat ───────────────────────────────────────────────────────────

    /// Enable periodic heartbeat events for `session`; returns the effective
    /// interval.
    pub fn arm_heartbeat(&self, session: &ProcessSession, seconds: i64) -> i64 {
        let seconds = seconds.max(HEARTBEAT_MIN_SECONDS);
        {
            let mut st = session.state.lock();
            st.heartbeat_seconds = seconds;
            st.heartbeat_last = self.host.time_now();
        }
        // The output baseline stays at spawn (field default 0), never here: the
        // spawn call arms the heartbeat only after its bookkeeping, and a
        // fast-starting process has already written its first lines by then.
        // Those lines belong to the first heartbeat.
        self.ensure_heartbeat_thread();
        seconds
    }

    fn ensure_heartbeat_thread(&self) {
        let mut handle = self.heartbeat_thread.lock();
        if handle.as_ref().is_some_and(|h| !h.is_finished()) {
            return;
        }
        let registry = self.self_arc();
        *handle = std::thread::Builder::new()
            .name("process-heartbeat".to_string())
            .spawn(move || registry.heartbeat_loop())
            .ok();
    }

    /// One daemon thread for every heartbeat session: reader threads block on
    /// the pipe and cannot keep time, and a per-process timer would leak one
    /// thread per job. Upstream loops forever; so does this thread.
    fn heartbeat_loop(self: Arc<Self>) {
        loop {
            std::thread::sleep(Duration::from_secs(HEARTBEAT_TICK_SECONDS));
            let now = self.host.time_now();
            let due: Vec<Arc<ProcessSession>> = {
                let running = self.running.lock();
                running
                    .values()
                    .filter(|s| {
                        let st = s.state.lock();
                        st.heartbeat_seconds > 0
                            && !st.exited
                            && now - st.heartbeat_last >= st.heartbeat_seconds as f64
                    })
                    .cloned()
                    .collect()
            };
            for session in due {
                self.emit_heartbeat(&session, now);
            }
        }
    }

    /// Queue a heartbeat carrying the output since the last one. A tick with
    /// nothing new is skipped outright: every queued event costs the owner a
    /// full model turn, and "still running, no output" is already visible on
    /// the process surfaces (status stack, /agents dock).
    pub(crate) fn emit_heartbeat(&self, session: &ProcessSession, now: f64) {
        session.state.lock().heartbeat_last = now;
        let (output, elapsed, interval, seq) = {
            let mut st = session.state.lock();
            let delta = st.total_output_chars - st.heartbeat_total_at_last;
            let output = if delta > 0 {
                py_tail_chars(&st.output_buffer, delta as usize)
            } else {
                String::new()
            };
            st.heartbeat_total_at_last = st.total_output_chars;
            if output.is_empty() {
                return;
            }
            st.heartbeat_seq += 1;
            (
                output,
                if session.started_at != 0.0 {
                    (now - session.started_at) as i64
                } else {
                    0
                },
                st.heartbeat_seconds,
                st.heartbeat_seq,
            )
        };
        let (output, omitted) = heartbeat_output_tail(&output, 0);
        let mut notification = Map::new();
        for (key, value) in self.watch_event_base(session) {
            notification.insert(key, value);
        }
        notification.insert("type".into(), json!("heartbeat"));
        notification.insert("seq".into(), json!(seq));
        notification.insert("interval".into(), json!(interval));
        notification.insert("elapsed".into(), json!(elapsed));
        notification.insert("output".into(), json!(output));
        notification.insert("omitted".into(), json!(omitted));
        notification.insert("started_at".into(), json!(session.started_at));
        let mut notification = Value::Object(notification);
        redact_process_result(self, &mut notification);
        self.completion_queue.put(notification);
    }

    /// Strip shell startup warnings from the beginning of output.
    pub(crate) fn clean_shell_noise(text: &str) -> String {
        let mut lines: Vec<&str> = py_splitlines(text);
        while !lines.is_empty()
            && lines[0].contains(
                SHELL_NOISE_SUBSTRINGS
                    .iter()
                    .find(|noise| lines[0].contains(**noise))
                    .unwrap(),
            )
        {
            lines.remove(0);
        }
        lines.join("\n")
    }

    /// Forward a chunk to the live-output sink; called from reader threads,
    /// never raises.
    fn emit_output(&self, session: &ProcessSession, chunk: &str) {
        let sink = self.on_output.lock().clone();
        if sink.is_none() || chunk.is_empty() || !session.sandbox_key.is_empty() {
            // the UI sinks are local surfaces with no scope
            return;
        }
        if let Some(sink) = sink {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sink(session, chunk)));
        }
    }

    /// Scan a freshly-read chunk for watch patterns and queue notifications.
    /// Per-session rate limiting (see WATCH_* constants): one match per cooldown
    /// window, a match inside the window is one strike, WATCH_STRIKE_LIMIT
    /// consecutive strikes or WATCH_LIFETIME_MAX_HITS total deliveries disable
    /// watching and promote the session to notify_on_complete.
    pub(crate) fn check_watch_patterns(&self, session: &ProcessSession, new_text: &str) {
        let (patterns, watch_disabled) = {
            let st = session.state.lock();
            (st.watch_patterns.clone(), st.watch_disabled)
        };
        if patterns.is_empty() || watch_disabled {
            return;
        }
        // Late chunks after the reader declared exit are post-exit noise;
        // dropping them avoids stale notifications minutes after the process
        // ended.
        if session.exited() {
            return;
        }
        // (first matching pattern, line) — one match per line
        let mut hits: Vec<(String, String)> = Vec::new();
        for line in py_splitlines(new_text) {
            if let Some(pattern) = patterns.iter().find(|p| line.contains(p.as_str())) {
                hits.push((pattern.clone(), line.trim_end().to_string()));
            }
        }
        if hits.is_empty() {
            return;
        }
        let matched_pattern = hits[0].0.clone();
        let matched_lines: Vec<String> = hits.into_iter().map(|(_, line)| line).collect();
        let now = self.host.time_now();
        let mut lifetime_exhausted = false;
        let mut suppressed = 0u64;
        {
            let mut st = session.state.lock();
            if st.watch_cooldown_until != 0.0 && now < st.watch_cooldown_until {
                // Inside the cooldown: drop, count one strike per window,
                // disable + promote once the strike limit is hit.
                st.watch_suppressed += matched_lines.len() as u64;
                if st.watch_strike_candidate {
                    return;
                }
                st.watch_strike_candidate = true;
                st.watch_consecutive_strikes += 1;
                if st.watch_consecutive_strikes < WATCH_STRIKE_LIMIT {
                    return;
                }
                st.watch_disabled = true;
                // Promote so the agent still gets exactly one notification on
                // exit, plus exactly one summary so it sees why things went
                // quiet.
                st.notify_on_complete = true;
                self.emit_watch_disabled(
                    session,
                    st.watch_suppressed,
                    &format!(
                        "{WATCH_STRIKE_LIMIT} consecutive rate-limit windows triggered \
                         (min spacing {WATCH_MIN_INTERVAL_SECONDS}s). "
                    ),
                );
                return;
            }
            // Cooldown expired. A prior window with no drops resets the
            // consecutive-strike counter (healthy cadence again).
            if st.watch_cooldown_until != 0.0 && !st.watch_strike_candidate {
                st.watch_consecutive_strikes = 0;
            }
            st.watch_strike_candidate = false;
            // Emit and start a new cooldown window.
            st.watch_cooldown_until = now + WATCH_MIN_INTERVAL_SECONDS as f64;
            st.watch_hits += 1;
            suppressed = st.watch_suppressed;
            st.watch_suppressed = 0;
            // Lifetime cap: this match is still delivered, but no further ones.
            lifetime_exhausted = st.watch_hits >= WATCH_LIFETIME_MAX_HITS;
            if lifetime_exhausted {
                st.watch_disabled = true;
                st.notify_on_complete = true;
            }
        }
        let mut output = matched_lines
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        if output.chars().count() > 2000 {
            output = format!("{}\n...(truncated)", py_tail_chars(&output, 2000));
        }
        if self.global_watch_admit(now) {
            let mut notification = Map::new();
            for (key, value) in self.watch_event_base(session) {
                notification.insert(key, value);
            }
            notification.insert("type".into(), json!("watch_match"));
            notification.insert("pattern".into(), json!(matched_pattern));
            notification.insert("output".into(), json!(output));
            notification.insert("suppressed".into(), json!(suppressed));
            let mut notification = Value::Object(notification);
            redact_process_result(self, &mut notification);
            self.completion_queue.put(notification);
        }
        // Even when the breaker drops the final match, still explain the silence.
        if lifetime_exhausted {
            self.emit_watch_disabled(
                session,
                0,
                &format!(
                    "reached the lifetime cap of {WATCH_LIFETIME_MAX_HITS} delivered matches. "
                ),
            );
        }
    }

    /// Queue the one-shot watch_disabled summary (strike-limit or lifetime-cap
    /// path).
    fn emit_watch_disabled(&self, session: &ProcessSession, suppressed: u64, why: &str) {
        let mut event = Map::new();
        for (key, value) in self.watch_event_base(session) {
            event.insert(key, value);
        }
        event.insert("type".into(), json!("watch_disabled"));
        event.insert("suppressed".into(), json!(suppressed));
        event.insert(
            "message".into(),
            json!(format!(
                "Watch patterns disabled for process {} — {why}Falling back to \
                 notify_on_complete semantics; you'll get exactly one notification when the \
                 process exits.",
                session.id
            )),
        );
        self.completion_queue.put(Value::Object(event));
    }

    /// Session identity + watcher routing fields shared by every watch event.
    fn watch_event_base(&self, session: &ProcessSession) -> Vec<(String, Value)> {
        let st = session.state.lock();
        let mut base = vec![
            ("event_id".to_string(), json!(new_event_id())),
            ("started_at".to_string(), json!(session.started_at)),
            ("parent_session_id".to_string(), json!(st.parent_session_id)),
            ("session_id".to_string(), json!(session.id)),
            ("session_key".to_string(), json!(st.session_key)),
            ("task_id".to_string(), json!(st.task_id)),
            ("owner_task_id".to_string(), json!(session.owner_task_id())),
        ];
        if let Some(fields) = producer_fields(&session.sandbox_key).as_object() {
            base.extend(fields.clone());
        }
        base.push(("command".to_string(), json!(session.command)));
        for key in WATCHER_ROUTE_KEYS {
            let value = match key {
                "platform" => &st.watcher_platform,
                "chat_id" => &st.watcher_chat_id,
                "user_id" => &st.watcher_user_id,
                "user_name" => &st.watcher_user_name,
                "thread_id" => &st.watcher_thread_id,
                _ => &st.watcher_message_id,
            };
            base.push((format!("watcher_{key}"), json!(value)));
        }
        base
    }

    /// Unaddressed (all-sessions) watch breaker event.
    fn global_watch_event(kind: &str, message: &str, extra: Value) -> Value {
        let mut event = json!({
            "session_id": "",
            "session_key": "",
            "command": "",
            "type": kind,
            "message": message,
            "platform": "",
            "chat_id": "",
            "user_id": "",
            "user_name": "",
            "thread_id": "",
        });
        if let (Some(base), Some(extra)) = (event.as_object_mut(), extra.as_object()) {
            for (key, value) in extra {
                base.insert(key.clone(), value.clone());
            }
        }
        event
    }

    /// True if this watch_match may pass the global breaker. In cooldown: drop
    /// and count. Otherwise slide the rolling window; exceeding the cap trips
    /// the breaker for WATCH_GLOBAL_COOLDOWN_SECONDS with ONE "tripped" summary,
    /// and the cooldown's end emits ONE "released" summary.
    pub(crate) fn global_watch_admit(&self, now: f64) -> bool {
        let mut events: Vec<Value> = Vec::new();
        let admit;
        {
            let mut state = self.global_watch_lock.lock();
            // Handle cooldown expiry first so we can emit the release summary.
            if state.tripped_until != 0.0 && now >= state.tripped_until {
                let suppressed = state.suppressed_during_trip;
                state.tripped_until = 0.0;
                state.suppressed_during_trip = 0;
                state.window_start = now;
                state.window_hits = 0;
                if suppressed > 0 {
                    events.push(Self::global_watch_event(
                        "watch_overflow_released",
                        &format!(
                            "Watch-pattern notifications resumed. {suppressed} match event(s) \
                             were suppressed during the flood."
                        ),
                        json!({ "suppressed": suppressed }),
                    ));
                }
            }
            if state.tripped_until != 0.0 && now < state.tripped_until {
                // Still in cooldown — drop and count.
                state.suppressed_during_trip += 1;
                admit = false;
            } else {
                if now - state.window_start >= WATCH_GLOBAL_WINDOW_SECONDS as f64 {
                    state.window_start = now;
                    state.window_hits = 0;
                }
                admit = state.window_hits < WATCH_GLOBAL_MAX_PER_WINDOW;
                if admit {
                    state.window_hits += 1;
                } else {
                    state.tripped_until = now + WATCH_GLOBAL_COOLDOWN_SECONDS as f64;
                    state.suppressed_during_trip += 1;
                    events.push(Self::global_watch_event(
                        "watch_overflow_tripped",
                        &format!(
                            "Watch-pattern overflow: >{WATCH_GLOBAL_MAX_PER_WINDOW} \
                             notifications in {WATCH_GLOBAL_WINDOW_SECONDS}s across all \
                             processes. Suppressing further watch_match events for \
                             {WATCH_GLOBAL_COOLDOWN_SECONDS}s."
                        ),
                        json!({}),
                    ));
                }
            }
        }
        for event in events {
            self.completion_queue.put(event);
        }
        admit
    }

    /// Best-effort liveness check for host-visible PIDs.
    fn is_host_pid_alive(&self, pid: Option<i64>) -> bool {
        match pid {
            Some(pid) => self.host.host_pid_alive(pid),
            None => false,
        }
    }

    /// Kernel start ticks for a host PID, or None when unavailable.
    fn safe_host_start_time(&self, pid: Option<i64>) -> Option<i64> {
        pid.and_then(|pid| self.host.process_start_time(pid))
    }

    /// True only if `pid` is alive AND still the process we spawned. The kernel
    /// recycles PIDs, so a stored number can later name an unrelated process
    /// (seen in the wild: a browser's session leader tree-killed). The kernel
    /// start time captured at spawn must match the live one; with no baseline
    /// (legacy checkpoints, no `/proc`) degrade to a bare liveness check.
    fn host_pid_is_ours(&self, pid: Option<i64>, expected_start: Option<i64>) -> bool {
        self.is_host_pid_alive(pid)
            && (expected_start.is_none() || self.safe_host_start_time(pid) == expected_start)
    }

    /// How a recovered host PID should be supervised.
    ///
    /// `running` — alive and still ours (start time matches, no baseline, or the
    /// start-time probe could not be read). Re-attach; do not invent an exit.
    /// `reused` — alive, and the start time positively differs. The number
    /// belongs to someone else; close our entry and never signal that PID.
    /// `gone` — the PID is not alive. Prune it; no exit status was collected.
    fn detached_host_fate(&self, pid: Option<i64>, expected_start: Option<i64>) -> HostFate {
        if self.host_pid_is_ours(pid, expected_start) {
            return HostFate::Running;
        }
        if pid.is_none() || !self.is_host_pid_alive(pid) {
            return HostFate::Gone;
        }
        if expected_start.is_none() {
            return HostFate::Running;
        }
        let current = self.safe_host_start_time(pid);
        if current.is_none() || current == expected_start {
            return HostFate::Running;
        }
        HostFate::Reused
    }

    /// Re-attach, close, or prune a recovered host-PID session.
    ///
    /// A completion is not queued here: recovery has no waitable handle, so it
    /// never collected an exit status.
    fn refresh_detached_session(
        &self,
        session: Option<Arc<ProcessSession>>,
    ) -> Option<Arc<ProcessSession>> {
        let session = session?;
        let (exited, output_log) = {
            let st = session.state.lock();
            (st.exited, st.output_log.clone())
        };
        // a log-backed adoption's reader collects the recorded exit itself
        if exited || !session.detached || session.pid_scope != "host" || !output_log.is_empty() {
            return Some(session);
        }
        match self.detached_host_fate(session.pid(), session.state.lock().host_start_time) {
            HostFate::Running => Some(session),
            HostFate::Gone => self.prune_uncollected_detached(&session),
            HostFate::Reused => {
                self.close_reused_detached(&session);
                Some(session)
            }
        }
    }

    /// Close an entry whose PID was recycled onto another process.
    ///
    /// The stranger is not signalled, and no completion is queued: we never
    /// collected an exit status for the process we spawned.
    fn close_reused_detached(&self, session: &Arc<ProcessSession>) {
        {
            let mut st = session.state.lock();
            if st.exited {
                return;
            }
            append_locked(&mut st, session.max_output_chars, "", true);
            st.exited = true;
        }
        {
            let mut running = self.running.lock();
            let mut finished = self.finished.lock();
            if running.contains_key(&session.id) {
                session.state.lock().exited_at = self.host.time_now();
                running.shift_remove(&session.id);
            }
            finished.insert(session.id.clone(), session.clone());
        }
        self.write_checkpoint();
        session.completion_event.set();
    }

    /// Drop a recovered entry whose PID is gone, without inventing an exit.
    ///
    /// An owned systemd scope stays reachable so kill can still reap it. A
    /// scope-less entry is removed: poll/list must not report a collected exit.
    fn prune_uncollected_detached(
        &self,
        session: &Arc<ProcessSession>,
    ) -> Option<Arc<ProcessSession>> {
        {
            let mut st = session.state.lock();
            append_locked(&mut st, session.max_output_chars, "", true);
            st.exited = true;
        }
        let keep = !session.state.lock().systemd_unit.is_empty();
        {
            let mut running = self.running.lock();
            let mut finished = self.finished.lock();
            running.shift_remove(&session.id);
            if keep {
                finished.insert(session.id.clone(), session.clone());
            } else {
                finished.shift_remove(&session.id);
            }
        }
        self.write_checkpoint();
        session.completion_event.set();
        if keep {
            Some(session.clone())
        } else {
            None
        }
    }

    /// True when a detached entry was closed without a collected exit status and
    /// the PID is no longer alive. List/poll must not report that as exited.
    fn uncollected_gone(&self, session: Option<&Arc<ProcessSession>>) -> bool {
        let Some(session) = session else {
            return false;
        };
        let st = session.state.lock();
        st.exited
            && st.exit_code.is_none()
            && session.detached
            && session.pid_scope == "host"
            && !self.is_host_pid_alive(st.pid)
    }

    /// `terminal.<key>` as a non-negative float (0 disables); `fallback` if
    /// unreadable. Upstream `_config_value` falls back to DEFAULT_CONFIG, which
    /// the fallback argument carries (see module doc).
    fn config_seconds(&self, key: &str, fallback: f64) -> f64 {
        match self
            .host
            .config_value("terminal", key)
            .and_then(|v| v.as_f64())
        {
            Some(value) => value.max(0.0),
            None => fallback,
        }
    }

    /// Grace (s) between SIGTERM and escalated SIGKILL; 0 disables escalation.
    fn daemon_term_grace_seconds(&self) -> f64 {
        self.config_seconds("daemon_term_grace_seconds", 2.0)
    }

    // ----- Spawn -----

    fn new_session(
        &self,
        command: &str,
        task_id: &str,
        owner_task_id: &str,
        session_key: &str,
        cwd: Option<String>,
        extra: SessionSpec,
    ) -> Arc<ProcessSession> {
        let mut spec = extra;
        spec.id = new_session_id();
        spec.command = command.to_string();
        spec.task_id = task_id.to_string();
        spec.owner_task_id = owner_task_id.to_string();
        spec.sandbox_key = self.host.current_sandbox_key();
        spec.session_key = session_key.to_string();
        spec.parent_session_id = self
            .host
            .session_env("HERMES_SESSION_ID")
            .unwrap_or_default();
        spec.wsl_chain = is_wsl_launcher_command(command);
        spec.started_at = self.host.time_now();
        spec.cwd = cwd;
        ProcessSession::new(spec)
    }

    /// Return the writable sandbox temp dir for env-backed background tasks.
    fn env_temp_dir(&self, env: &Arc<dyn SandboxEnv>) -> String {
        if let Some(temp_dir) = env.get_temp_dir() {
            if temp_dir.starts_with('/') {
                let trimmed = temp_dir.trim_end_matches('/');
                return if trimmed.is_empty() {
                    "/".to_string()
                } else {
                    trimmed.to_string()
                };
            }
        }
        std::env::temp_dir().to_string_lossy().into_owned()
    }

    /// Login-shell argv for `safe_command` (parity with LocalEnvironment: rc
    /// files sourced, user tools on PATH), wrapped in a transient systemd scope
    /// when we are the supervised gateway (own cgroup: an OOM kills only the
    /// worker, not the gateway and its messaging control plane).
    fn scope_argv(
        &self,
        session: &ProcessSession,
        safe_command: &str,
        unit_suffix: &str,
        label: &str,
    ) -> Vec<String> {
        let shell = self.host.find_shell();
        let argv = vec![shell, "-lic".to_string(), format!("set +m; {safe_command}")];
        // This applies to both pipe mode and the PTY path. See #70716.
        let in_supervised_gateway = cfg!(target_os = "linux") && self.host.is_supervised_gateway();
        if in_supervised_gateway && self.host.systemd_run_user_scope_available() {
            let unit = format!("hermes-worker-{unit_suffix}.scope");
            session.state.lock().systemd_unit = unit;
            return self.host.build_systemd_scope_argv(argv, unit_suffix);
        }
        if in_supervised_gateway {
            // Under a supervisor but no private cgroup: a worker OOM can still
            // take the whole gateway down.
            log::debug!(
                "{label} background executor not isolated in a systemd scope \
                 (systemd-run --user unavailable); worker shares the gateway cgroup."
            );
        }
        argv
    }

    /// Sanitized child env from the served profile's base, as foreground
    /// commands; PYTHONUNBUFFERED.
    fn spawn_env(&self, env_vars: &HashMap<String, String>) -> HashMap<String, String> {
        let mut env = self.host.spawn_env_base(env_vars);
        env.insert("PYTHONUNBUFFERED".to_string(), "1".to_string());
        env
    }

    /// Register before the reader can publish completion, even for an exited
    /// child.
    fn track_started(&self, session: &Arc<ProcessSession>, kind: ReaderKind, reader_name: &str) {
        // Reader completion must retain the producer's multiplex profile scope.
        // (Upstream copies the spawning contextvars; the Rust registry carries
        // none — the thread inherits nothing.)
        let registry = self.self_arc();
        let reader_session = session.clone();
        session.state.lock().reader_alive = true;
        let spawn_result = std::thread::Builder::new()
            .name(reader_name.to_string())
            .spawn(move || registry.run_reader(&reader_session, kind));
        {
            let mut running = self.running.lock();
            self.prune_if_needed_locked(&mut running);
            match spawn_result {
                // Completion takes this lock too. Starting here also leaves no
                // ghost entry if the interpreter cannot start another thread.
                Ok(_) => {
                    running.insert(session.id.clone(), session.clone());
                }
                Err(_) => {
                    session.state.lock().reader_alive = false;
                    panic!("failed to start process reader thread");
                }
            }
        }
        self.write_checkpoint();
    }

    /// PTY spawn for interactive CLI tools (Codex, Claude Code, REPLs).
    /// Returns `Err` when no PTY backend is installed and on any spawn failure;
    /// `spawn_local` falls back to pipe mode in both cases.
    fn spawn_local_pty(
        &self,
        session: &Arc<ProcessSession>,
        safe_command: &str,
        env_vars: &HashMap<String, String>,
    ) -> Result<(), PtySpawnError> {
        let pty_argv = self.scope_argv(session, safe_command, &session.id, "PTY");
        let mut pty_env = self.spawn_env(env_vars);
        if !session.state.lock().systemd_unit.is_empty() {
            pty_env = self.host.systemd_user_bus_env(pty_env);
        }
        // A PTY is a real TTY, so pager-happy tools (git log/diff, man) WILL
        // page and hang waiting for `q` — default them to cat, honoring any
        // pager the user set.
        pty_env
            .entry("GIT_PAGER".to_string())
            .or_insert_with(|| "cat".to_string());
        pty_env
            .entry("PAGER".to_string())
            .or_insert_with(|| "cat".to_string());
        let req = SpawnRequest {
            argv: pty_argv,
            cwd: session.cwd(),
            env: pty_env,
            stdout: SpawnOut::Pipe,
            merge_stderr: false,
            stdin_devnull: false,
        };
        let pty_proc = self.host.spawn_pty(&req)?;
        self.host.own_pty_job(session, pty_proc.as_ref());
        {
            let pid = pty_proc.pid();
            let mut st = session.state.lock();
            st.pid = pid;
            st.pty = Some(Arc::from(pty_proc));
            st.host_start_time = self.safe_host_start_time(pid);
        }
        self.track_started(
            session,
            ReaderKind::Pty,
            &format!("proc-pty-reader-{}", session.id),
        );
        Ok(())
    }

    /// Spawn a background process locally (TERMINAL_ENV=local; other backends:
    /// `spawn_via_env()`). `use_pty` asks for a pseudo-terminal; on failure:
    /// pipe + `pty_fallback`. `persist_on_release`: no agent kill sweeps
    /// (#41225); `restore_login_path`: re-add reset PATH dirs (#56634).
    pub fn spawn_local(
        &self,
        command: &str,
        opts: &SpawnLocalOpts,
    ) -> Result<Arc<ProcessSession>, String> {
        let empty_env = HashMap::new();
        let env_vars = opts.env_vars.as_ref().unwrap_or(&empty_env);
        // Bash runs `A && B &` as a subshell holding our stdout pipe open while
        // a server B lives; the rewriter makes it `A && { B & }` (#68915).
        let safe_command = self.host.append_dropped_path_entries(
            &self.host.rewrite_compound_background(command),
            &if opts.restore_login_path {
                self.spawn_env(env_vars)
                    .get("PATH")
                    .cloned()
                    .unwrap_or_default()
            } else {
                String::new()
            },
        );
        let session = self.new_session(
            command,
            &opts.task_id,
            &opts.owner_task_id,
            &opts.session_key,
            Some(self.host.resolve_safe_cwd(opts.cwd.as_deref())),
            SessionSpec {
                persist_on_release: opts.persist_on_release,
                ..SessionSpec::default()
            },
        );
        let mut pty_scope_attempted = false;
        // A worker's pipe or PTY dies with the worker (the child's next write
        // is SIGPIPE): write to a log.
        let log = worker_output_log(&session.id, self.host.is_worker_process());
        if opts.use_pty && log.is_none() {
            match self.spawn_local_pty(&session, &safe_command, env_vars) {
                Ok(()) => return Ok(session),
                Err(PtySpawnError::NoBackend) => {
                    session.state.lock().pty_fallback =
                        "the PTY library (ptyprocess/pywinpty) is not installed".to_string();
                    log::warn!("ptyprocess not installed, falling back to pipe mode");
                }
                Err(PtySpawnError::Failed(e)) => {
                    session.state.lock().pty_fallback = format!("the PTY spawn failed ({e})");
                    log::warn!("PTY spawn failed ({e}), falling back to pipe mode");
                    if !session.state.lock().systemd_unit.is_empty() {
                        pty_scope_attempted = true;
                        let unit = session.state.lock().systemd_unit.clone();
                        if !self.host.stop_systemd_unit(&unit) {
                            return Err(
                                "PTY scope could not be reaped; refusing pipe fallback to avoid \
                                 duplicate command execution"
                                    .to_string(),
                            );
                        }
                        session.state.lock().systemd_unit = String::new();
                    }
                }
            }
        }
        // Pipe path (non-PTY or PTY fallback).
        let unit_suffix = if pty_scope_attempted {
            format!("{}-pipe-fallback", session.id)
        } else {
            session.id.clone()
        };
        let inner = match &log {
            Some(log) => record_exit_command(log, &safe_command),
            None => safe_command,
        };
        let spawn_argv = self.scope_argv(&session, &inner, &unit_suffix, "Local");
        let mut spawn_env = self.spawn_env(env_vars);
        if !session.state.lock().systemd_unit.is_empty() {
            spawn_env = self.host.systemd_user_bus_env(spawn_env);
        }
        // start_new_session is REQUIRED with systemd-run --scope too: the scope
        // does not give the worker a new session, so from an interactive TUI the
        // worker would share the foreground process group and background spawns
        // would stop the whole session (observed as dead TUIs in state T).
        // Cgroup isolation is unaffected — the scope attaches to the invoked
        // process, not the spawning session.
        let spawned = self
            .host
            .spawn_local_job(&SpawnRequest {
                argv: spawn_argv,
                cwd: session.cwd(),
                env: spawn_env,
                stdout: match &log {
                    Some(log) => SpawnOut::File(log.clone()),
                    None => SpawnOut::Pipe,
                },
                merge_stderr: true,
                stdin_devnull: true,
            })
            .map_err(|e| e.to_string())?;
        {
            let mut st = session.state.lock();
            st.process = Some(spawned.child.clone());
            st.stdout = spawned.stdout;
            st.stdin = spawned.stdin;
            st.output_log = log
                .as_ref()
                .map(|log| log.to_string_lossy().into_owned())
                .unwrap_or_default();
            st.pid = spawned.child.pid();
            st.host_start_time = self.safe_host_start_time(st.pid);
        }
        let kind = if log.is_some() {
            ReaderKind::Log
        } else {
            ReaderKind::Pipe
        };
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.track_started(&session, kind, &format!("proc-reader-{}", session.id));
        }))
        .is_err()
        {
            self.reap_untracked(&session, spawned.child.as_ref());
            return Err("failed to start process reader thread".to_string());
        }
        Ok(session)
    }

    /// Take over a still-running foreground child as a tracked background
    /// session (yield-to-background: the user sent a message while the command
    /// was running). The caller has stopped its own drain thread; the registry's
    /// reader continues from the pipe's current position and `output_so_far`
    /// seeds the buffer so nothing already captured is lost.
    pub fn adopt_local(
        &self,
        spawned: SpawnedChild,
        opts: &AdoptLocalOpts,
    ) -> Result<Arc<ProcessSession>, String> {
        let session = self.new_session(
            &opts.command,
            &opts.task_id,
            &opts.owner_task_id,
            &opts.session_key,
            opts.cwd.clone(),
            SessionSpec::default(),
        );
        {
            let mut st = session.state.lock();
            st.process = Some(spawned.child.clone());
            st.stdout = spawned.stdout;
            st.stdin = spawned.stdin;
            st.pid = spawned.child.pid();
            st.host_start_time = self.safe_host_start_time(st.pid);
            st.notify_on_complete = opts.notify_on_complete;
        }
        self.host
            .take_handoff_group(&session, spawned.child.as_ref());
        if !opts.output_so_far.is_empty() {
            session.append_output(&opts.output_so_far);
        }
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.track_started(
                &session,
                ReaderKind::Pipe,
                &format!("proc-reader-{}", session.id),
            );
        }))
        .is_err()
        {
            // The caller resumes its foreground wait: give it back its group,
            // still covered.
            self.host
                .return_handoff_group(&session, spawned.child.as_ref());
            return Err("failed to start process reader thread".to_string());
        }
        Ok(session)
    }

    /// Spawn a background process inside a non-local backend's sandbox: wrapped
    /// to capture its in-sandbox PID and log to a file later `execute()` calls
    /// poll (no live pipe/stdin). `persist_on_release` keeps it out of
    /// agent-lifecycle kill sweeps (#41225). `allow_cwd_fallback` is `execute`'s;
    /// a fallback sets `session.cwd`.
    pub fn spawn_via_env(
        &self,
        env: Arc<dyn SandboxEnv>,
        command: &str,
        opts: &SpawnViaEnvOpts,
    ) -> Result<Arc<ProcessSession>, String> {
        let session = self.new_session(
            command,
            &opts.task_id,
            &opts.owner_task_id,
            &opts.session_key,
            opts.cwd.clone(),
            SessionSpec {
                env_ref: Some(env.clone()),
                pid_scope: "sandbox".to_string(),
                persist_on_release: opts.persist_on_release,
                ..SessionSpec::default()
            },
        );
        let temp_dir = self.env_temp_dir(&env);
        let log_path = format!("{temp_dir}/hermes_bg_{}.log", session.id);
        let pid_path = format!("{temp_dir}/hermes_bg_{}.pid", session.id);
        let exit_path = format!("{temp_dir}/hermes_bg_{}.exit", session.id);
        let bg_command = format!(
            "mkdir -p {temp_dir_q} && \
             ( nohup bash -lc {command_q} > {log_q} 2>&1; \
             rc=$?; printf '%s\\n' \"$rc\" > {exit_q} ) & \
             echo $! > {pid_q} && cat {pid_q}",
            temp_dir_q = shell_quote(&temp_dir),
            command_q = shell_quote(command),
            log_q = shell_quote(&log_path),
            exit_q = shell_quote(&exit_path),
            pid_q = shell_quote(&pid_path),
        );
        let result = env.execute(
            &bg_command,
            opts.cwd.as_deref().unwrap_or(""),
            opts.timeout,
            false,
            opts.allow_cwd_fallback,
        )?;
        {
            let mut st = session.state.lock();
            st.cwd = result.cwd_fallback_used.or_else(|| st.cwd.clone());
        }
        let output = result.output.trim().to_string();
        let pid = output
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|line| line.parse::<i64>().ok());
        // No PID from the wrapper (no bash in the image, sandbox gone, broken
        // redirect): the command never started, so raise like a failed Popen
        // instead of returning a session.
        let Some(pid) = pid else {
            return Err(format!(
                "launch wrapper exited {} without a PID: {}",
                result
                    .returncode
                    .map(|rc| rc.to_string())
                    .unwrap_or_else(|| "None".to_string()),
                if output.is_empty() {
                    "(no output)"
                } else {
                    output.as_str()
                }
            ));
        };
        session.state.lock().pid = Some(pid);
        self.track_started(
            &session,
            ReaderKind::EnvPoller {
                log_path,
                pid_path,
                exit_path,
            },
            &format!("proc-poller-{}", session.id),
        );
        Ok(session)
    }

    // ----- Reader / Poller Threads -----

    /// Dispatch one reader loop (runs on its own thread via `track_started`).
    fn run_reader(self: Arc<Self>, session: &Arc<ProcessSession>, kind: ReaderKind) {
        match kind {
            ReaderKind::Pipe => self.reader_loop(session),
            ReaderKind::Log => {
                let log_path = session.state.lock().output_log.clone();
                let adapter = LogAdapter {
                    registry: self.clone(),
                    session: session.clone(),
                };
                crate::process_registry_output_log::tail_output_log(Path::new(&log_path), &adapter);
                session.state.lock().reader_alive = false;
            }
            ReaderKind::Pty => self.pty_reader_loop(session),
            ReaderKind::EnvPoller {
                log_path,
                pid_path,
                exit_path,
            } => {
                if let Some(env) = session.env_ref.clone() {
                    self.env_poller_loop(session, &env, &log_path, &pid_path, &exit_path);
                }
                session.state.lock().reader_alive = false;
            }
        }
    }

    /// Background reader: read stdout from a local child process. `read1(4096)`
    /// not `read(4096)`: on pipes the latter blocks until EOF, landing "live"
    /// output in one burst at exit. Orphaned-pipe guard: a backgrounded
    /// grandchild (`node server.js &`) inherits our pipe's write end so EOF
    /// never arrives while it lives, which would park this thread and never fire
    /// `notify_on_complete`; on POSIX we wait on an fd selector (no FD_SETSIZE
    /// cap, #94928) and stop draining shortly after the direct child exits.
    /// Windows pipes lack select(), so the lazy `reconcile_local_exit` is the
    /// net (#68915, #8340).
    fn reader_loop(&self, session: &Arc<ProcessSession>) {
        // `bash -lic` without a tty writes its startup warnings one write() per
        // line, so the reader can wake between them; strip leading noise from
        // every chunk until the process has produced real output, not just from
        // the first read.
        let mut head_noise = true;
        // A split multibyte UTF-8 char would become U+FFFD with stateless
        // decoding; the incremental decoder holds the partial sequence until
        // the rest arrives. (openclaw/openclaw#112325)
        let mut decoder = IncrementalUtf8::new();
        let has_stdout = session.state.lock().stdout.is_some();
        let result = if has_stdout {
            self.reader_pipe_loop(session, &mut head_noise, &mut decoder)
        } else {
            Ok(())
        };
        if let Err(e) = result {
            log::debug!("Process stdout reader ended: {e}");
        }
        session.state.lock().reader_alive = false;
        let mut append = |text: &str| {
            if head_noise {
                let cleaned = Self::clean_shell_noise(text);
                head_noise = !cleaned.trim().is_empty();
                self.ingest_output(session, &cleaned, false);
            } else {
                self.ingest_output(session, text, false);
            }
        };
        self.finish_reader(
            session,
            decoder,
            &mut append,
            "Process",
            || {
                session
                    .process()
                    .map(|child| child.wait())
                    .unwrap_or_else(|| Err("no process handle".to_string()))
            },
            || session.process().and_then(|child| child.poll()),
        );
    }

    /// The pipe-read loop proper. Returns Err only when a read failed (logged,
    /// then torn down).
    fn reader_pipe_loop(
        &self,
        session: &Arc<ProcessSession>,
        head_noise: &mut bool,
        decoder: &mut IncrementalUtf8,
    ) -> Result<(), String> {
        let stdout = session.state.lock().stdout.take();
        let Some(mut stdout) = stdout else {
            return Ok(());
        };
        let fd = stdout.raw_fd();
        let selectable = fd.is_some() && !cfg!(windows);
        let mut idle_after_exit = 0u32;
        let mut drained_after_request = 0usize;
        loop {
            if selectable {
                // Once a finish is requested, read only what is already
                // buffered: the exited child's tail, never an orphaned
                // grandchild's future writes.
                let wait_ms = if session.finish_requested.is_set() {
                    0
                } else {
                    200
                };
                let ready = fd.is_some_and(|fd| wait_readable(fd, wait_ms));
                if !ready {
                    if session.finish_requested.is_set() {
                        break;
                    }
                    // Direct child gone and pipe idle ~200ms: a few more cycles
                    // for a buffered tail, then stop rather than wait forever on
                    // an orphaned grandchild's pipe.
                    if session
                        .process()
                        .map(|child| child.poll().is_some())
                        .unwrap_or(false)
                    {
                        // See #68915.
                        idle_after_exit += 1;
                    }
                    if idle_after_exit >= 3 {
                        break;
                    }
                    continue;
                }
            }
            let raw = stdout.read_chunk(4096).map_err(|e| e.to_string())?;
            if raw.is_empty() {
                break; // true EOF — all writers closed
            }
            let chunk = decoder.decode(&raw);
            if !chunk.is_empty() {
                if *head_noise {
                    let cleaned = Self::clean_shell_noise(&chunk);
                    *head_noise = !cleaned.trim().is_empty();
                    self.ingest_output(session, &cleaned, false);
                } else {
                    self.ingest_output(session, &chunk, false);
                }
                if session.finish_requested.is_set() {
                    // A single chunk is not the tail: the child can exit with a
                    // whole pipe buffer unread. The cap only stops a grandchild
                    // that never lets the pipe go empty.
                    drained_after_request += chunk.chars().count();
                    if drained_after_request >= FINAL_DRAIN_MAX_CHARS {
                        break;
                    }
                }
            }
            idle_after_exit = 0;
        }
        Ok(())
    }

    /// Reader-thread teardown: flush the decoder (a truncated multibyte tail
    /// becomes one U+FFFD instead of vanishing), reap the child (no zombies),
    /// record the exit.
    ///
    /// A process may close stdout long before it exits. The reader owns a
    /// dedicated thread, so it must keep waiting rather than publish a false
    /// completion and discard the only handle that can reap the child.
    pub(crate) fn finish_reader(
        &self,
        session: &Arc<ProcessSession>,
        decoder: IncrementalUtf8,
        append: &mut dyn FnMut(&str),
        label: &str,
        wait: impl Fn() -> Result<i32, String>,
        exit_code: impl Fn() -> Option<i32>,
    ) {
        if let Ok(tail) = decoder.finish() {
            if !tail.is_empty() {
                append(&tail);
            }
        }
        match wait() {
            Ok(_) => {}
            Err(e) => {
                // A PTY child reaped by isalive() already has its exitstatus;
                // only an unknown status must stay tracked for later
                // reconciliation.
                if exit_code().is_none() {
                    log::warn!("{label} wait failed; leaving process tracked: {e}");
                    return;
                }
                log::warn!("{label} wait failed; recording known exit status: {e}");
            }
        }
        self.finish_exited(session, exit_code(), "exited", "");
    }

    /// Background thread: poll a sandbox log file for non-local backends.
    ///
    /// One `execute()` per tick: the read command also reports the process
    /// status (see `log_delta_command`). Sandboxes rate-limit exec starts.
    fn env_poller_loop(
        &self,
        session: &Arc<ProcessSession>,
        env: &Arc<dyn SandboxEnv>,
        log_path: &str,
        pid_path: &str,
        exit_path: &str,
    ) {
        // Byte offset already read from the log (bytes, not chars: the shell
        // counts bytes).
        let mut prev_output_bytes: u64 = 0;
        while !session.exited() {
            std::thread::sleep(Duration::from_secs(2));
            if self.env_poller_tick(
                session,
                env,
                log_path,
                pid_path,
                exit_path,
                &mut prev_output_bytes,
            ) {
                return;
            }
        }
    }

    /// One poller tick; returns true when the loop must stop.
    fn env_poller_tick(
        &self,
        session: &Arc<ProcessSession>,
        env: &Arc<dyn SandboxEnv>,
        log_path: &str,
        pid_path: &str,
        exit_path: &str,
        prev_output_bytes: &mut u64,
    ) -> bool {
        let raw = match env.execute(
            // absolute paths only: "/" survives the job deleting its cwd
            &log_delta_command(
                &shell_quote(log_path),
                *prev_output_bytes,
                &shell_quote(pid_path),
                &shell_quote(exit_path),
            ),
            "/",
            10,
            true,
            false,
        ) {
            Ok(reply) => reply.output,
            Err(_) => {
                // Environment might be gone (sandbox reaped, etc.). A kill that
                // already settled the session keeps its result.
                self.finish_exited(session, Some(-1), "lost", "backend_lost");
                return true;
            }
        };
        let reply = parse_log_delta_reply(&raw);
        let delta = reply.as_ref().map(|r| r.delta.clone()).unwrap_or_default();
        if let Some(reply) = &reply {
            if reply.offset < *prev_output_bytes {
                // log rotated/truncated: what we hold no longer lines up
                let mut st = session.state.lock();
                if st.exited {
                    return true;
                }
                st.output_buffer = String::new();
                // (scrubber flush — with any value prefix held back from the old
                // log; the passthrough scrubber holds nothing)
            }
            *prev_output_bytes = reply.size;
        }
        if !delta.is_empty() {
            // A kill that landed after this fetch already published its output
            // snapshot: leave the output as the kill reported it (as the PTY
            // reader does).
            {
                let mut st = session.state.lock();
                if st.exited {
                    return true;
                }
                append_locked(&mut st, session.max_output_chars, &delta, false);
            }
            self.check_watch_patterns(session, &delta);
            self.emit_output(session, &delta);
        }
        // Unreadable reply: separate liveness and exit-code reads, as before
        // the combined read.
        let exit_code = match &reply {
            Some(reply) => reply.exit_code,
            None => fallback_exit_code(
                env.as_ref(),
                &shell_quote(pid_path),
                &shell_quote(exit_path),
            ),
        };
        if let Some(code) = exit_code {
            self.finish_exited(session, Some(code), "exited", "");
            return true;
        }
        false
    }

    /// Background reader: read output from a PTY process.
    fn pty_reader_loop(&self, session: &Arc<ProcessSession>) {
        let Some(pty) = session.pty() else {
            session.state.lock().reader_alive = false;
            return;
        };
        // Same split-multibyte handling as `reader_loop`. PTY reads can split a
        // multibyte UTF-8 character across chunks just like pipe reads — hold
        // partial sequences until the rest arrives. (Ported from
        // openclaw/openclaw#112325.)
        let mut decoder = IncrementalUtf8::new();
        // Programs in a PTY can block waiting for replies to device-status /
        // window-size / cursor-position / DEC private-mode queries. Answer the
        // bounded set and strip the queries from captured output. POSIX only:
        // Windows ConPTY is a real console host that answers itself.
        let mut responder = if cfg!(windows) {
            None
        } else {
            Some(crate::terminal::PtyQueryResponder::new(30, 120))
        };
        while pty.isalive() {
            let chunk = match pty.read(4096) {
                Ok(chunk) => chunk,
                Err(_) => break, // EOFError included
            };
            if chunk.is_empty() {
                continue;
            }
            let (stripped, replies) = match responder.as_mut() {
                Some(responder) => responder.process(&chunk),
                None => (chunk, Vec::new()),
            };
            if !replies.is_empty() {
                if let Err(e) = pty.write(&replies) {
                    log::debug!("PTY query response write failed: {e}");
                }
            }
            let text = decoder.decode(&stripped);
            if !text.is_empty() {
                // A kill can leave this reader running while a detached
                // descendant holds the slave open. Keep draining, but leave the
                // killed session's output as the kill reported it.
                self.ingest_output(session, &text, true);
            }
        }
        if let Some(responder) = responder.as_mut() {
            // A query prefix split across the final reads is plain output after all.
            let tail = decoder.decode(&responder.flush());
            if !tail.is_empty() {
                self.ingest_output(session, &tail, true);
            }
        }
        session.state.lock().reader_alive = false;
        self.finish_reader(
            session,
            decoder,
            &mut |text: &str| self.ingest_output(session, text, true),
            "PTY",
            || pty.wait(),
            || pty.exitstatus(),
        );
    }

    /// Buffer a freshly-read chunk, then scan watch patterns and stream it live.
    /// `unless_exited` drops the chunk once the session has exited (atomically
    /// with a kill).
    pub(crate) fn ingest_output(&self, session: &ProcessSession, text: &str, unless_exited: bool) {
        if !unless_exited {
            session.append_output(text);
        } else if !session.append_output_if_running(text) {
            return;
        }
        self.check_watch_patterns(session, text);
        self.emit_output(session, text);
    }

    /// Mark an observed exit and finish; returns whether this call recorded the
    /// result. Under the session lock (like kill_process's commit) so the
    /// check-and-write is atomic against other finishers.
    pub(crate) fn finish_exited(
        &self,
        session: &Arc<ProcessSession>,
        exit_code: Option<i32>,
        reason: &str,
        source: &str,
    ) -> bool {
        let recorded = session.mark_exited(exit_code, reason, source);
        self.move_to_finished(session);
        recorded
    }

    /// Move a session from running to finished. Idempotent: kill_process() and
    /// the reader thread can both call this; only the FIRST move enqueues the
    /// completion notification, so no duplicates. Returns true when this call is
    /// the one that persisted the session.
    pub(crate) fn move_to_finished(&self, session: &Arc<ProcessSession>) -> bool {
        let was_running;
        {
            let mut running = self.running.lock();
            let mut finished = self.finished.lock();
            was_running = running.contains_key(&session.id);
            if was_running {
                {
                    let mut st = session.state.lock();
                    st.finish_claimed = true;
                    st.exited_at = self.host.time_now();
                }
                // Keep the session tracked until its result is durable. A
                // finite parent must not observe completion and exit during
                // this write.
                self.host.save_completed_result(session);
                running.shift_remove(&session.id);
            }
            finished.insert(session.id.clone(), session.clone());
        }
        self.host.release_job_group(session);
        // Release the retained child/PTY handles now: otherwise every
        // finished-but-unpruned session keeps its stdout pipe (or PTY master)
        // FD open until FINISHED_TTL_SECONDS elapses, and heavy background
        // churn can exhaust the gateway's FD limit. On the reader-thread path
        // the pipe is already at EOF; on the kill/reconcile paths the reader
        // may still be draining — its next read raises on the closed stream
        // and the loop exits, dropping at most the unread tail of a process
        // that was just killed. poll()/wait()/read_log() serve from the
        // buffered `output_buffer`, never from the pipe.
        let published = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.publish_finished(session, was_running);
        }));
        // The owner releases waiters only after its notice is queued (or its
        // publish failed, so a waiter never parks forever). A duplicate leaves
        // the event to it.
        if was_running || !session.state.lock().finish_claimed {
            session.completion_event.set();
        }
        if published.is_err() {
            std::panic::resume_unwind(published.unwrap_err());
        }
        was_running
    }

    fn publish_finished(&self, session: &Arc<ProcessSession>, was_running: bool) {
        self.release_finished_handles(session);
        self.write_checkpoint();
        if was_running && session.state.lock().notify_on_complete {
            let mut notification = Map::new();
            notification.insert("type".into(), json!("completion"));
            notification.insert("session_id".into(), json!(session.id));
            notification.insert("session_key".into(), json!(session.session_key()));
            notification.insert("task_id".into(), json!(session.task_id()));
            notification.insert("owner_task_id".into(), json!(session.owner_task_id()));
            if let Some(fields) = producer_fields(&session.sandbox_key).as_object() {
                for (key, value) in fields {
                    notification.insert(key.clone(), value.clone());
                }
            }
            notification.insert("command".into(), json!(session.command));
            let handoff_note = session.state.lock().handoff_note.clone();
            if !handoff_note.is_empty() {
                notification.insert("handoff_note".into(), json!(handoff_note));
            }
            for (key, value) in self.exit_fields(&session) {
                notification.insert(key, value);
            }
            for (key, value) in completion_output_locked(&session.state.lock()) {
                notification.insert(key, value);
            }
            // Stable producer identity across checkpoint recovery (unlike a
            // consumer-observed completion timestamp).
            notification.insert("started_at".into(), json!(session.started_at));
            let mut notification = Value::Object(notification);
            redact_process_result(self, &mut notification);
            self.completion_queue.put(notification);
        }
    }

    fn exit_fields(&self, session: &ProcessSession) -> Vec<(String, Value)> {
        let st = session.state.lock();
        vec![
            ("exit_code".to_string(), json!(st.exit_code)),
            ("completion_reason".to_string(), json!(st.completion_reason)),
            (
                "termination_source".to_string(),
                json!(st.termination_source),
            ),
        ]
    }

    /// Close a finished session's OS handles (pipes / PTY master). Best-effort
    /// and idempotent: no local child or handles already closed by the
    /// reader/kill path are fine; the close releases the parent's pipe FD, the
    /// retained-resource leak. On Windows a reader blocked in `read()` holds
    /// that stream's buffer lock, so another thread's close waits on it instead
    /// of raising into the read (#142193); that reader releases the pipe itself
    /// when its read ends, stdin closes here.
    fn release_finished_handles(&self, session: &ProcessSession) {
        let mut st = session.state.lock();
        if st.process.is_some() {
            st.stdout = None;
            if !(cfg!(windows) && st.reader_alive) {
                st.stdin = None;
            }
        }
        if let Some(pty) = st.pty.clone() {
            // A live ptyprocess reader sits in a blocking read holding the PTY
            // file object's buffer lock, and that read only ends once every
            // holder of the slave side is gone. A descendant that setsid()s past
            // the kill keeps it open, so close() here would block forever. The
            // reader closes the PTY itself once its read ends. pywinpty reads
            // don't block, so Windows closes here as before.
            if !cfg!(windows) && st.reader_alive {
                return;
            }
            // close() is idempotent and closes the master fd exactly once; it
            // raises only if the child ignores SIGKILL, which we don't want to
            // surface on the finish path.
            let _ = pty.close();
        }
    }

    // ----- Query Methods -----

    /// A reconcile saw the direct child exit and set `exited`, but the reader
    /// that owns the output is still on its final drain: the buffer is not the
    /// whole output yet, so nothing may consume it as the completion.
    fn reader_finalizing(&self, session: &ProcessSession) -> bool {
        let st = session.state.lock();
        session.finish_requested.is_set() && !session.completion_event.is_set() && st.reader_alive
    }

    /// True once wait/log/kill/acked poll consumed it; keyed by the full id,
    /// never a short prefix.
    pub fn is_completion_consumed(&self, session_id: &str) -> bool {
        self.completion_consumed.lock().contains(session_id)
    }

    /// Whether a goal loop (`hermes_cli.goals` wait barrier) should stay parked
    /// on this session: still running AND, with `watch_patterns`, none matched
    /// yet (a long-lived watcher unblocks on its trigger, not on exit).
    /// Unknown/exited/already-fired sessions return false so a stale barrier
    /// can never wedge the loop.
    pub fn is_session_waiting(&self, session_id: &str) -> bool {
        let session = if session_id.is_empty() {
            None
        } else {
            let running = self.running.lock();
            let finished = self.finished.lock();
            running
                .get(session_id)
                .cloned()
                .or_else(|| finished.get(session_id).cloned())
        };
        let Some(session) = session else {
            return false;
        };
        let Some(session) = self.refresh_detached_session(Some(session)) else {
            return false;
        };
        let st = session.state.lock();
        !st.exited && (st.watch_patterns.is_empty() || st.watch_disabled || st.watch_hits == 0)
    }

    /// Bounded linger for `notify_on_complete` background processes at one-shot
    /// exit. A one-shot CLI run (`hermes -q/-Q/-z`) exits when its turn ends; a
    /// background process it spawned still holds a stdout pipe owned by the
    /// dying parent and dies of SIGPIPE seconds later (Bot Mode handoff replies
    /// were the visible casualty). Only `notify_on_complete` processes carry a
    /// completion contract — servers/daemons/watchers aren't the parent's to
    /// wait for. `task_id=None` waits on every tracked process; `timeout=None`
    /// reads `terminal.oneshot_completion_wait_seconds` (`<= 0` disables). Each
    /// pass re-reconciles child state so an orphaned-pipe exit can't wedge the
    /// linger. Returns `{"waited", "completed", "timed_out"}` id lists.
    /// See #17327, #90879.
    pub fn wait_for_pending_completions(
        &self,
        task_id: Option<&str>,
        timeout: Option<f64>,
        poll_interval: f64,
    ) -> Value {
        let timeout = timeout.unwrap_or_else(|| self.oneshot_completion_wait_seconds());
        let mut result = json!({"waited": [], "completed": [], "timed_out": []});
        let pending: Vec<Arc<ProcessSession>> = {
            let running = self.running.lock();
            let finished = self.finished.lock();
            // `_finished` too: `move_to_finished` pops a session from `_running`
            // and enqueues its completion only after releasing handles and
            // writing the checkpoint. A parent whose turn ends inside that
            // window would otherwise see nothing pending, drain nothing and
            // exit without the follow-up turn.
            running
                .values()
                .chain(finished.values())
                .filter(|s| {
                    let st = s.state.lock();
                    st.notify_on_complete
                        && !s.completion_event.is_set()
                        && (task_id.is_none() || s.owner_task_id() == task_id.unwrap_or_default())
                })
                .cloned()
                .collect()
        };
        if pending.is_empty() || timeout <= 0.0 {
            return result;
        }
        let ids: Vec<String> = pending.iter().map(|s| s.id.clone()).collect();
        result["waited"] = json!(ids);
        log::info!(
            "One-shot exit lingering (bounded {}s) for {} notify_on_complete background \
             process(es): {}",
            timeout,
            pending.len(),
            ids.join(", ")
        );
        let deadline = self.host.time_monotonic() + timeout.max(0.0);
        let interval = poll_interval.max(0.05);
        let mut interrupted = false;
        for session in &pending {
            while !session.completion_event.is_set() {
                if interrupted || self.host.is_interrupted() {
                    // Stop waiting, but never let the interrupt skip the
                    // caller's durable teardown (session flush, end_session)
                    // that follows.
                    interrupted = true;
                    break;
                }
                let remaining = deadline - self.host.time_monotonic();
                if remaining <= 0.0 {
                    break;
                }
                // Reconcile first so orphaned-pipe and detached exits fire the
                // event (#17327).
                self.reconcile_local_exit(session);
                if self
                    .refresh_detached_session(Some(session.clone()))
                    .is_none()
                {
                    break;
                }
                if session.completion_event.is_set() {
                    break;
                }
                session
                    .completion_event
                    .wait_timeout(Duration::from_secs_f64(remaining.min(interval)));
            }
            let key = if session.completion_event.is_set() {
                "completed"
            } else {
                "timed_out"
            };
            result[key]
                .as_array_mut()
                .expect("initialized as array")
                .push(json!(session.id));
        }
        let timed_out: Vec<String> = result["timed_out"]
            .as_array()
            .map(|ids| {
                ids.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if !timed_out.is_empty() {
            log::warn!(
                "One-shot exit linger timed out after {}s with {} background process(es) still \
                 running: {} — they may be killed when this process exits.",
                timeout,
                timed_out.len(),
                timed_out.join(", ")
            );
        }
        result
    }

    /// Linger (s) for one-shot exits with pending notify_on_complete processes;
    /// 0 disables.
    fn oneshot_completion_wait_seconds(&self) -> f64 {
        self.config_seconds("oneshot_completion_wait_seconds", 600.0)
    }

    /// Skip a completion the CLI agent already has this turn — consumed via
    /// wait/log or observed inline via poll(). Gateway/tui watchers check only
    /// `is_completion_consumed` so a read-only poll never suppresses their turn.
    /// In both cases the CLI agent already has the result this turn, so
    /// injecting a [SYSTEM: ...] completion would be a duplicate (#8228).
    fn drain_should_skip(&self, session_id: &str, skip_poll_observed: bool) -> bool {
        self.completion_consumed.lock().contains(session_id)
            || (skip_poll_observed && self.poll_observed.lock().contains(session_id))
    }

    /// `delegation.surface_child_process_notifications`; false on any config
    /// error — never crash the drain loop.
    fn surface_child_process_notifications(&self) -> bool {
        self.host
            .config_value("delegation", "surface_child_process_notifications")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    /// Routing verdict for one drained event (see drain_notifications);
    /// false = requeue.
    fn owns_event(
        &self,
        evt: &Value,
        session_key: &str,
        owns_event: Option<&dyn Fn(&Value) -> bool>,
        is_async_delegation: bool,
    ) -> bool {
        if !event_visible(self.host.as_ref(), evt) {
            // another agent's: stays queued for it, whatever the session
            // routing says
            return false;
        }
        let evt_session_key = evt
            .get("session_key")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let requires_positive_proof = is_async_delegation
            || !evt_session_key.is_empty()
            || evt
                .get("origin_ui_session_id")
                .map(|v| !v.is_null())
                .unwrap_or(false);
        if requires_positive_proof {
            if let Some(owns_event) = owns_event {
                // fail closed — never leak on a broken check
                return owns_event(evt);
            }
        }
        if !session_key.is_empty() && requires_positive_proof {
            return evt_session_key == session_key;
        }
        // Restored payloads from a previous process: an unfiltered drain cannot
        // prove ownership, so leave them for the owner.
        !(is_async_delegation && evt.get("restored").map(|v| v.as_bool()).unwrap_or(false))
    }

    /// Rehydrate durable delegation completions from the LAUNCH profile's
    /// ledger, once per process. Called by the first consumer that drains the
    /// queue (CLI/TUI drain, gateway boot, TUI poller) so a mere import never
    /// touches state.db (#123265). Hosted: not its ledger, and the setter
    /// refuses.
    pub fn restore_completions(&self) -> usize {
        if self.completions_restored.load(Ordering::SeqCst) || self.host.hosted() {
            return 0;
        }
        self.completions_restored.store(true, Ordering::SeqCst);
        self.host
            .restore_undelivered_completions(&self.completion_queue)
    }

    /// Pop all pending events and return `(raw_event, formatted_text)` pairs.
    /// Skips completions per `drain_should_skip` (gateway/TUI pass
    /// `skip_poll_observed=false`). Routing (`owns_event`): async-delegation
    /// events always need ownership proof, ordinary events once they carry
    /// `session_key` or `origin_ui_session_id`; `owns_event(evt)` (strongest;
    /// the TUI passes a compression-chain-aware check) consumes ONLY on true,
    /// `session_key` uses plain equality; non-owned events are re-queued for
    /// their owner. No filter consumes everything (legacy single-session)
    /// except restored delegation payloads (fail-closed).
    pub fn drain_notifications(
        &self,
        session_key: &str,
        owns_event: Option<&dyn Fn(&Value) -> bool>,
        skip_poll_observed: bool,
    ) -> Vec<(Value, String)> {
        self.restore_completions();
        let mut results: Vec<(Value, String)> = Vec::new();
        let mut requeue: Vec<Value> = Vec::new();
        // delegation.surface_child_process_notifications, read at most once per
        // drain and only when an sa- event shows up.
        let mut surface_child: Option<bool> = None;
        while let Some(evt) = self.completion_queue.get_nowait() {
            let is_async_delegation =
                evt.get("type").and_then(Value::as_str) == Some("async_delegation");
            if !self.owns_event(&evt, session_key, owns_event, is_async_delegation) {
                requeue.push(evt);
                continue;
            }
            // Routing happened first so a foreign session cannot drop the
            // owner's event via its own consumed/observed state.
            let evt_sid = evt
                .get("session_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if evt.get("type").and_then(Value::as_str) == Some("completion")
                && self.drain_should_skip(&evt_sid, skip_poll_observed)
            {
                continue;
            }
            // Subagent-owned process notifications are suppressed by default —
            // the child's delegation result is the deliverable. Judge ownership
            // on owner_task_id (RAW spawning id; task_id is the container key).
            // Dropped, NOT requeued: children never drain, so a requeue would
            // pin the event forever. 'async_delegation' is the result itself
            // and is NEVER suppressed.
            if is_child_process_notification(&evt) {
                if surface_child.is_none() {
                    surface_child = Some(self.surface_child_process_notifications());
                }
                if !should_surface_notification(&evt, surface_child) {
                    let evt_task_id = evt
                        .get("owner_task_id")
                        .or_else(|| evt.get("task_id"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    log::debug!(
                        "Suppressed subagent-owned process notification \
                         (delegation.surface_child_process_notifications=false): type={} \
                         session_id={} task_id={}",
                        evt.get("type")
                            .and_then(Value::as_str)
                            .unwrap_or("completion"),
                        evt_sid,
                        evt_task_id
                    );
                    continue;
                }
            }
            if let Some(text) = self.host.format_process_notification(&evt) {
                results.push((evt, text));
            }
        }
        for evt in requeue {
            self.completion_queue.put(evt);
        }
        results
    }

    /// Session by full ID or unique prefix (`proc_4dae` / bare `4dae`, like git
    /// short hashes); ambiguous or too-short prefixes resolve to None, never a
    /// guess. Inside a hosted scope another agent's process is
    /// indistinguishable from a missing one.
    pub fn get(&self, session_id: &str) -> Option<Arc<ProcessSession>> {
        if session_id.is_empty() {
            return None;
        }
        let session = {
            let running = self.running.lock();
            let finished = self.finished.lock();
            running
                .get(session_id)
                .cloned()
                .or_else(|| finished.get(session_id).cloned())
        };
        let session = match session {
            Some(session) => Some(session),
            None => self
                .host
                .load_completed_results(session_id)
                .get(session_id)
                .cloned(),
        };
        let session = session.or_else(|| self.resolve_prefix(session_id));
        let session =
            session.filter(|session| sandbox_visible(self.host.as_ref(), &session.sandbox_key));
        self.refresh_detached_session(session)
    }

    /// Resolve a unique session-ID prefix (a bare hex tail is normalized to
    /// `proc_<tail>`); `get` tries exact first.
    fn resolve_prefix(&self, session_id: &str) -> Option<Arc<ProcessSession>> {
        let query = session_id.trim();
        if query.is_empty() {
            return None;
        }
        let query = if query.starts_with("proc_") {
            query.to_string()
        } else {
            format!("proc_{query}")
        };
        if query.len() - "proc_".len() < MIN_PREFIX_CHARS {
            return None;
        }
        let mut matches: IndexMap<String, Arc<ProcessSession>> = self
            .host
            .load_completed_results(&query)
            .into_iter()
            .collect();
        {
            let running = self.running.lock();
            let finished = self.finished.lock();
            for (sid, session) in running.iter().chain(finished.iter()) {
                if sid.starts_with(&query) {
                    matches.insert(sid.clone(), session.clone());
                }
            }
        }
        // Another agent's process neither matches nor makes a prefix ambiguous.
        matches.retain(|_, session| sandbox_visible(self.host.as_ref(), &session.sandbox_key));
        if matches.len() == 1 {
            matches.values().next().cloned()
        } else {
            None
        }
    }

    /// Reconcile `session.exited` against the real child state. The reader
    /// flips `exited` only at EOF; when the direct child has exited but a
    /// descendant (e.g. a daemon from `hermes update`) holds the pipe open,
    /// poll() would report "running" forever. If the child's poll has an exit
    /// code, drain readable bytes non-blocking and flip `exited`. No-op for
    /// env/PTY, exited and detached sessions. See #17327.
    pub(crate) fn reconcile_local_exit(&self, session: &ProcessSession) {
        if session.exited() {
            return;
        }
        let Some(child) = session.process() else {
            return;
        };
        let Some(rc) = child.poll() else {
            return; // Direct child still running — reader block is legitimate.
        };
        let (selectable, reader_alive) = {
            let st = session.state.lock();
            (st.reader_selectable, st.reader_alive)
        };
        if !cfg!(windows) && selectable && reader_alive {
            // The reader owns the pipe and completion payload. Asking it to
            // finish avoids a competing read here racing the reader, publishing
            // an empty owner-stamped result, then closing the pipe before the
            // buffered tail is ingested. It wakes within the reader's bounded
            // select interval and drains what is buffered.
            session.finish_requested.set();
            // Flipping `exited` before that drain lands would hand poll()/wait()
            // a truncated snapshot (and wait() marks it consumed), so give the
            // reader a moment to publish.
            if session
                .completion_event
                .wait_timeout(Duration::from_secs_f64(READER_FINAL_DRAIN_WAIT_SECONDS))
            {
                return;
            }
            session.mark_exited(Some(rc), "exited", "");
            log::info!(
                "Reconciled session {}: direct child exited with code {}; reader will publish \
                 the owned completion after its final drain.",
                session.id,
                rc
            );
            return;
        }
        // Best-effort non-blocking drain of whatever the reader hasn't consumed.
        #[cfg(unix)]
        {
            let drained = {
                let mut st = session.state.lock();
                st.stdout
                    .as_mut()
                    .and_then(|stdout| stdout.raw_fd())
                    .map(drain_nonblocking)
            };
            if let Some(Ok(chunk)) = drained {
                if !chunk.is_empty() {
                    let text = String::from_utf8_lossy(&chunk).into_owned();
                    session.append_output(&text);
                }
            }
        }
        session.mark_exited(Some(rc), "exited", "");
        log::info!(
            "Reconciled session {}: direct child exited with code {} but reader was still \
             blocked (orphaned pipe). Flipped to exited.",
            session.id,
            rc
        );
        self.move_to_finished(&self.session_arc(session));
    }

    fn status_head(&self, session: &ProcessSession) -> Vec<(String, Value)> {
        vec![
            ("session_id".to_string(), json!(session.id)),
            ("command".to_string(), json!(session.command)),
            (
                "status".to_string(),
                json!(if session.exited() {
                    "exited"
                } else {
                    "running"
                }),
            ),
        ]
    }

    /// Check status and get new output for a background process.
    pub fn poll(&self, session_id: &str, acknowledge: bool) -> Value {
        let session = self.get(session_id);
        if session.is_none() || self.uncollected_gone(session.as_ref()) {
            return not_found(session_id);
        }
        let session = session.expect("checked above");
        self.reconcile_local_exit(&session); // orphaned-pipe reader guard
                                             // Read with the preview under the lock the reader appends and exits
                                             // under, so the finalization check describes the output actually
                                             // returned.
        let (output_preview, exited, finalizing) = {
            let st = session.state.lock();
            (
                output_tail_locked(&st, 1000),
                st.exited,
                self.reader_finalizing(&session),
            )
        };
        let mut result = Map::new();
        for (key, value) in self.status_head(&session) {
            result.insert(key, value);
        }
        result.insert("pid".into(), json!(session.pid()));
        result.insert(
            "uptime_seconds".into(),
            json!((self.host.time_now() - session.started_at) as i64),
        );
        result.insert("output_preview".into(), json!(output_preview));
        if exited {
            for (key, value) in self.exit_fields(&session) {
                result.insert(key, value);
            }
            // Read-only unless acknowledged: `_poll_observed` is CLI inline
            // dedup only; a plain status check must not suppress the watcher's
            // autonomous turn (#10156), an acknowledged handled result must
            // (#94455). A preview taken before the reader's final drain is
            // partial and must not suppress the completion.
            if !finalizing {
                self.poll_observed.lock().insert(session.id.clone());
                if acknowledge {
                    self.completion_consumed.lock().insert(session.id.clone());
                }
            }
        }
        let (detached, output_log) = {
            let st = session.state.lock();
            (session.detached, st.output_log.clone())
        };
        if detached && output_log.is_empty() {
            result.insert("detached".into(), json!(true));
            result.insert(
                "note".into(),
                json!("Process recovered after restart -- output history unavailable"),
            );
        }
        Value::Object(result)
    }

    /// Read the full output log with optional pagination by lines.
    pub fn read_log(&self, session_id: &str, offset: Option<i64>, limit: i64) -> Value {
        let session = match self.get(session_id) {
            Some(session) => session,
            None => return not_found(session_id),
        };
        let (full_output, exited, finalizing) = {
            let st = session.state.lock();
            (
                strip_ansi(&st.output_buffer),
                st.exited,
                self.reader_finalizing(&session),
            )
        };
        let lines = py_splitlines(&full_output);
        let total_lines = lines.len();
        // An explicit offset=0 means "start from the first line" — previously it
        // was conflated with the default and silently returned the TAIL instead
        // of the head (same falsy-coercion class as the wait() timeout guard;
        // salvaged from PR #60004, credit @isheng-eqi).
        let (selected, observed_completion_output) = match offset {
            None if limit > 0 => {
                let start = total_lines.saturating_sub(limit.max(0) as usize);
                let selected: Vec<&str> = lines[start..].to_vec();
                let observed = !selected.is_empty() || total_lines == 0;
                (selected, observed)
            }
            offset => {
                let offset = offset.unwrap_or(0);
                let (start, stop) = py_slice_indices(offset, offset + limit, total_lines);
                let selected: Vec<&str> = if stop > start {
                    lines[start as usize..stop as usize].to_vec()
                } else {
                    Vec::new()
                };
                let observed =
                    total_lines == 0 || (!selected.is_empty() && stop == total_lines as i64);
                (selected, observed)
            }
        };
        let mut result = Map::new();
        for (key, value) in self.status_head(&session) {
            result.insert(key, value);
        }
        result.insert("output".into(), json!(selected.join("\n")));
        result.insert("total_lines".into(), json!(total_lines));
        result.insert("showing".into(), json!(format!("{} lines", selected.len())));
        if exited && observed_completion_output && !finalizing {
            self.completion_consumed.lock().insert(session.id.clone());
        }
        Value::Object(result)
    }

    /// Block until the process exits, the timeout elapses, the user interrupts,
    /// or a mid-turn user message (steer/redirect → `request_yield`) releases
    /// the wait. `timeout` defaults to (and is clamped by) the host's max wait
    /// timeout. Returns a dict with status
    /// exited|timeout|interrupted|not_found|error and an output snapshot.
    pub fn wait(&self, session_id: &str, timeout: Option<i64>) -> Value {
        let max_timeout = self.host.max_wait_timeout();
        // The schema says minimum=1 but not every caller enforces it; timeout=0
        // is falsy and would silently fall through to the default wait.
        if let Some(timeout) = timeout {
            if timeout <= 0 {
                return json!({
                    "status": "error",
                    "error": format!("timeout must be positive (got {timeout})")
                });
            }
        }
        let mut timeout_note: Option<String> = None;
        let effective_timeout = match timeout {
            Some(timeout) if timeout > max_timeout => {
                timeout_note = Some(format!(
                    "Requested wait of {timeout}s was clamped to configured limit of \
                     {max_timeout}s"
                ));
                max_timeout as f64
            }
            Some(timeout) => timeout as f64,
            None => max_timeout as f64,
        };
        let mut session = match self.get(session_id) {
            Some(session) => session,
            None => return not_found(session_id),
        };
        let deadline = self.host.time_monotonic() + effective_timeout;
        let current_thread = std::thread::current().id();
        while self.host.time_monotonic() < deadline {
            session = match self.refresh_detached_session(Some(session)) {
                Some(session) => session,
                None => return not_found(session_id),
            };
            self.reconcile_local_exit(&session); // orphaned-pipe reader guard
            let mut result: Option<Value> = None;
            if session.exited() && !self.reader_finalizing(&session) {
                self.completion_consumed.lock().insert(session.id.clone());
                result = Some(self.exit_snapshot(&session, "exited"));
            } else if self.host.is_interrupted() {
                result = Some(json!({
                    "status": "interrupted",
                    "command": session.command,
                    "output": output_tail(&session, 1000),
                    "note": "User sent a new message -- wait interrupted",
                }));
            } else if self.host.consume_yield(current_thread) {
                // A steer/redirect landed mid-turn: redirect() asks tool workers
                // to YIELD so the user's message is delivered instead of parked
                // behind this wait. The process is untouched and still
                // notify-tracked; the model should read the steer text and
                // respond, not re-issue the wait (kimi-code#3697 class).
                result = Some(json!({
                    "status": "interrupted",
                    "command": session.command,
                    "output": output_tail(&session, 1000),
                    "process_running": true,
                    "note": "User sent a new message -- wait released; the process is still \
                             running and you will be notified on exit. Respond to the user now.",
                }));
            }
            if let Some(mut result) = result {
                if let Some(note) = &timeout_note {
                    result["timeout_note"] = json!(note);
                }
                return result;
            }
            let remaining = deadline - self.host.time_monotonic();
            if remaining <= 0.0 {
                break;
            }
            session
                .completion_event
                .wait_timeout(Duration::from_secs_f64(remaining.min(1.0)));
        }
        let mut result = json!({
            "status": "timeout",
            "command": session.command,
            "output": output_tail(&session, 1000),
            // Not a failure — models re-issued identical waits after misreading
            // this as an error.
            "process_running": true,
        });
        let mut base_note = format!(
            "Wait window of {}s elapsed — the process is still running. This is not an error.",
            effective_timeout
        );
        if session.started_at != 0.0 {
            base_note += &format!(
                " Uptime: {}s.",
                (self.host.time_now() - session.started_at) as i64
            );
        }
        base_note += &if session.state.lock().notify_on_complete {
            " notify_on_complete is set: you will be notified on exit — do more work instead of \
             waiting again."
                .to_string()
        } else {
            " Poll again later or use terminal(background=true, notify_on_complete=true) next \
             time for automatic notification."
                .to_string()
        };
        result["timeout_note"] = json!(match &timeout_note {
            Some(note) => format!("{note}. {base_note}"),
            None => base_note,
        });
        result
    }

    /// Result dict for an exited session: exit metadata + the completion-sized
    /// output tail.
    fn exit_snapshot(&self, session: &ProcessSession, status: &str) -> Value {
        let mut result = Map::new();
        result.insert("status".into(), json!(status));
        result.insert("command".into(), json!(session.command));
        for (key, value) in self.exit_fields(&session) {
            result.insert(key, value);
        }
        for (key, value) in completion_output_locked(&session.state.lock()) {
            result.insert(key, value);
        }
        Value::Object(result)
    }

    /// Kill a background process and return its output snapshot.
    /// `consume_output` is true for explicit tool/RPC kills (the caller sees the
    /// output). Bulk cleanup passes false so it doesn't suppress an autonomous
    /// completion notification — except abandoned-turn reaping
    /// (`kill_started_since`), which passes true so a killed abandoned process
    /// can't revive stopped work.
    pub fn kill_process(&self, session_id: &str) -> Value {
        self.kill_process_opts(session_id, "process.kill", true)
    }

    pub fn kill_process_opts(&self, session_id: &str, source: &str, consume_output: bool) -> Value {
        let session = self.get(session_id);
        let Some(session) = session else {
            return not_found(session_id);
        };
        if session.exited() {
            // A double-forked descendant may still be alive in the systemd scope
            // even though the main process exited — stop the scope to reap
            // survivors. See #70716.
            let scope_stopped = self.stop_scope(&session);
            let (snapshot, finalizing) = {
                let st = session.state.lock();
                (
                    self.exit_snapshot(&session, "already_exited"),
                    self.reader_finalizing(&session),
                )
            };
            let mut result = snapshot;
            if !scope_stopped {
                result["scope_stop_failed"] = json!(session.state.lock().systemd_unit);
            }
            // Only suppress the autonomous turn after its output is present in
            // the explicit kill result, matching wait/log consumption.
            if consume_output && !finalizing {
                self.completion_consumed.lock().insert(session.id.clone());
            }
            return result;
        }
        let early = self.signal_kill(&session, consume_output);
        if let Some(early) = early {
            return early;
        }
        // Additive to the PID kill: stopping the scope reaps double-forked
        // descendants reparented inside the cgroup.
        let scope_stopped = self.stop_scope(&session);
        // Post-kill verification (#115490): the signals above can leave
        // survivors (SIGTERM-ignoring daemons, scope escapees). A kill that
        // leaves a live tree must not write a killed receipt or prune the
        // session — the survivors would become unmanageable. Keep the session
        // running so it stays listed and killable.
        let signal_race_exited = session.exited();
        // A reader that finalised the session mid-signal already proved real
        // exit; only a still-running session needs tree-death proof.
        let survivors = if signal_race_exited {
            Vec::new()
        } else {
            self.host.post_kill_survivors(&session)
        };
        if !survivors.is_empty() {
            let alive = survivors
                .iter()
                .map(|pid| pid.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            log::warn!(
                "Kill incomplete for {}: {} process(es) still alive ({}) — session kept running",
                session.id,
                survivors.len(),
                alive
            );
            return json!({
                "status": "error",
                "error": format!(
                    "Kill incomplete: {} process(es) still alive ({}); session running",
                    survivors.len(),
                    alive
                ),
                "session_id": session.id,
                "survivors": survivors,
                "process_running": true,
            });
        }
        // Descendants outside the root's tree are visible only to the scope; a
        // scope that did not stop leaves nothing proving they are gone, even
        // when the root exited meanwhile. The session keeps its unit, so a later
        // kill retries the stop.
        if !scope_stopped {
            let root_exited = session.exited();
            let unit = session.state.lock().systemd_unit.clone();
            log::warn!(
                "Kill incomplete for {}: systemd scope {} did not stop",
                session.id,
                unit
            );
            return json!({
                "status": "error",
                "error": format!("Kill incomplete: systemd scope {unit} did not stop"),
                "session_id": session.id,
                "scope_stop_failed": unit,
                "process_running": !root_exited,
            });
        }
        // Capture output, mark consumed, THEN expose `exited` to watcher tasks —
        // closes the delayed-notification race without losing the transcript.
        let output;
        {
            let mut st = session.state.lock();
            append_locked(&mut st, session.max_output_chars, "", true);
            output = completion_output_locked(&st);
            if consume_output {
                self.completion_consumed.lock().insert(session.id.clone());
            }
            st.exited = true;
            st.exit_code = Some(-15); // SIGTERM
            st.completion_reason = "killed".to_string();
            st.termination_source = source.to_string();
        }
        // The reader thread can finalise the session while the signal path
        // blocks in the SIGKILL grace window: its `save_completed_result` then
        // persists this kill as a plain `exited`. Re-write the receipt so the
        // durable record matches what the caller was told.
        if !self.move_to_finished(&self.session_arc(&session)) {
            self.host.save_completed_result(&session);
        }
        self.write_checkpoint();
        let mut result = json!({
            "status": "killed",
            "session_id": session.id,
            "completion_reason": session.state.lock().completion_reason,
            "termination_source": session.state.lock().termination_source,
        });
        if let (Some(result), Some(fields)) = (result.as_object_mut(), output.as_object()) {
            for (key, value) in fields {
                result.insert(key.clone(), value.clone());
            }
        }
        result
    }

    /// Stop the session's systemd scope: true when it has none or the stop
    /// worked. Every kill path stops the scope through here, so a failed stop
    /// always leaves it marked for retry.
    fn stop_scope(&self, session: &ProcessSession) -> bool {
        let unit = session.state.lock().systemd_unit.clone();
        if unit.is_empty() {
            return true;
        }
        let stopped = self.host.stop_systemd_unit(&unit);
        session.state.lock().scope_stop_pending = !stopped;
        stopped
    }

    /// Deliver the kill via PTY, local child tree, sandbox exec or recovered
    /// host PID. Returns a final result dict when the kill cannot proceed
    /// (recycled/dead recovered PID, or no runtime handle), else None.
    fn signal_kill(&self, session: &ProcessSession, consume_output: bool) -> Option<Value> {
        if let Some(pty) = session.pty() {
            if pty.terminate(true).is_err() {
                if let Some(pid) = session.pid() {
                    unsafe {
                        libc::kill(pid as libc::pid_t, libc::SIGTERM);
                    }
                }
            }
            return None;
        }
        if let Some(child) = session.process() {
            // Tree kill: on Windows terminate() only kills the shell wrapper and
            // leaves Git Bash descendants behind.
            self.host
                .terminate_host_pid(child.pid(), session.state.lock().host_start_time);
            return None;
        }
        if let Some(env_ref) = session.env_ref.clone() {
            if let Some(pid) = session.pid() {
                let _ = env_ref.execute(&format!("kill {pid} 2>/dev/null"), "/", 5, true, false);
                return None;
            }
        }
        if session.detached && session.pid_scope == "host" {
            if let Some(pid) = session.pid() {
                // Same fate as poll/list: a gone or reused PID means our process
                // is gone — never tree-kill the stranger — but a live PID with
                // an unreadable start time is still ours and must really be
                // killed. If this recovered session also carries an owned
                // systemd scope, stop that scope before returning: a daemonized
                // descendant may still be alive there even though the wrapper
                // PID exited or was recycled across the gateway restart
                // (#70716, teknium1 review).
                let expected_start = session.state.lock().host_start_time;
                if self.detached_host_fate(Some(pid), expected_start) != HostFate::Running {
                    let scope_stopped = self.stop_scope(session);
                    let output = completion_output_locked(&session.state.lock());
                    if consume_output {
                        self.completion_consumed.lock().insert(session.id.clone());
                    }
                    // No waitable handle, so this is not a collected exit. Close
                    // the entry without queueing a completion, and do not signal
                    // a PID whose start time does not match.
                    self.close_reused_detached(&self.session_arc(session));
                    let mut result = json!({
                        "status": "already_exited",
                        "exit_code": session.state.lock().exit_code,
                    });
                    if let (Some(result), Some(fields)) =
                        (result.as_object_mut(), output.as_object())
                    {
                        for (key, value) in fields {
                            result.insert(key.clone(), value.clone());
                        }
                    }
                    if !scope_stopped {
                        result["scope_stop_failed"] = json!(session.state.lock().systemd_unit);
                    }
                    return Some(result);
                }
                // Identity was just proven above. Re-passing the start time
                // would make an unreadable probe refuse the kill and leave the
                // re-adopted child running.
                self.host.terminate_host_pid(Some(pid), None);
                return None;
            }
        }
        Some(json!({
            "status": "error",
            "error": "Recovered process cannot be killed after restart because its original \
                      runtime handle is no longer available",
        }))
    }

    /// `pty_op(pty)` under PTY mode, else `pipe_op(stdin)` on the child's pipe;
    /// `ok` on success.
    fn stdin_op(
        &self,
        session_id: &str,
        pty_op: impl Fn(&dyn PtyHandle) -> Result<(), String>,
        pipe_op: impl Fn(&mut Box<dyn WriteSend>) -> Result<(), String>,
        ok: Value,
    ) -> Value {
        let session = self.get(session_id);
        let Some(session) = session else {
            return not_found(session_id);
        };
        if session.exited() {
            return json!({
                "status": "already_exited",
                "error": already_exited_error(self.host.as_ref(), &session),
            });
        }
        let result: Result<(), String> = (|| {
            if let Some(pty) = session.pty() {
                return pty_op(pty.as_ref());
            }
            let mut st = session.state.lock();
            match st.stdin.as_mut() {
                Some(stdin) => pipe_op(stdin),
                None => Err(stdin_unavailable_error(self.host.as_ref(), &session)),
            }
        })();
        match result {
            Ok(()) => ok,
            Err(e) => json!({"status": "error", "error": e}),
        }
    }

    /// Send raw data to a running process's stdin (no newline appended).
    pub fn write_stdin(&self, session_id: &str, data: &str) -> Value {
        let data = data.to_string();
        self.stdin_op(
            session_id,
            |pty| pty.write(data.as_bytes()),
            |stdin| {
                stdin
                    .write_bytes(data.as_bytes())
                    .and_then(|()| stdin.flush_out())
                    .map_err(|e| e.to_string())
            },
            json!({"status": "ok", "bytes_written": data.chars().count()}),
        )
    }

    /// Send data + Enter. On a PTY Enter is the CR a keyboard sends: raw-mode
    /// TUIs (prompt_toolkit, Ink) read `\n` as Ctrl+J and canonical children
    /// still get `\n` via ICRNL; a Windows PTY gets `\r\n` (a bare `\n` through
    /// pywinpty never ends a ConPTY line read). Pipes keep `\n`.
    pub fn submit_stdin(&self, session_id: &str, data: &str) -> Value {
        let session = self.get(session_id);
        let pty_enter = if cfg!(windows) { "\r\n" } else { "\r" };
        let suffix = match &session {
            Some(session) if session.pty().is_some() => pty_enter,
            _ => "\n",
        };
        self.write_stdin(session_id, &format!("{data}{suffix}"))
    }

    /// Ask the desktop GUI to close this process's read-only terminal tab. Does
    /// NOT kill the process — output keeps buffering and the tab can be reopened
    /// from the status stack. Errors when no UI close sink is wired.
    pub fn request_close_terminal(&self, session_id: &str) -> Value {
        let sink = self.on_close.lock().clone();
        let Some(sink) = sink else {
            return json!({
                "status": "error",
                "error": "close_terminal is only available in the Hermes desktop app.",
            });
        };
        // The session may already be finished (or pruned) — the tab can still
        // linger and be closed, so a missing session is not an error here.
        let session = self.get(session_id);
        match sink(session, session_id) {
            Ok(()) => json!({
                "status": "ok",
                "closed": session_id,
                "note": "Closed the read-only terminal tab. The process was not killed; its \
                         output remains available and the user can reopen the tab from the \
                         status stack.",
            }),
            Err(e) => json!({"status": "error", "error": e}),
        }
    }

    /// Close a running process's stdin / send EOF without killing the process.
    pub fn close_stdin(&self, session_id: &str) -> Value {
        let session = self.get(session_id);
        let message = match &session {
            Some(session) if session.pty().is_some() => "EOF sent",
            _ => "stdin closed",
        };
        self.stdin_op(
            session_id,
            |pty| pty.send_eof(),
            |stdin| stdin.close_out().map_err(|e| e.to_string()),
            json!({"status": "ok", "message": message}),
        )
    }

    /// O(1) running count for status-bar polling (the lock stands in for
    /// Python's GIL-atomic `len()`; see module DIVERGENCES).
    pub fn count_running(&self) -> usize {
        self.running.lock().len()
    }

    /// Running and recently-finished processes for `task_id` and/or
    /// `session_key`; cross-task entries sharing the gateway session (a
    /// forgotten preview server blocking session reset) are flagged
    /// `"session_scoped": true`.
    ///
    /// When `task_id` is given, processes that task spawned (its
    /// `owner_task_id`) are included. When `session_key` is also given,
    /// session-scoped background processes (`background: true`) registered under
    /// that gateway session are surfaced too, even if they belong to a different
    /// task — so the agent can discover a forgotten preview server that is
    /// blocking session reset (#29177).
    pub fn list_sessions(
        &self,
        task_id: Option<&str>,
        session_key: Option<&str>,
        include_retained: bool,
    ) -> Vec<Value> {
        // Only an explicit tool query reads historical receipts. Status bars and
        // gateway liveness scans call this frequently and need the live registry.
        let mut sessions: IndexMap<String, Arc<ProcessSession>> = if include_retained {
            self.host.load_completed_results("").into_iter().collect()
        } else {
            IndexMap::new()
        };
        {
            let finished = self.finished.lock();
            let running = self.running.lock();
            for (sid, session) in finished.iter() {
                sessions.insert(sid.clone(), session.clone());
            }
            for (sid, session) in running.iter() {
                sessions.insert(sid.clone(), session.clone());
            }
        }
        let mut all_sessions: Vec<Arc<ProcessSession>> = sessions
            .into_values()
            .filter(|session| sandbox_visible(self.host.as_ref(), &session.sandbox_key))
            .filter_map(|session| self.refresh_detached_session(Some(session)))
            .filter(|session| !self.uncollected_gone(Some(&session)))
            .collect();
        if task_id.is_some() || session_key.is_some() {
            all_sessions.retain(|session| {
                (task_id.is_some() && session.owner_task_id() == task_id.unwrap_or_default())
                    || (session_key.is_some()
                        && session.session_key() == session_key.unwrap_or_default())
            });
        }
        let mut result = Vec::new();
        for session in all_sessions {
            // List-only refreshes must observe child exit even while descendants
            // keep the capture pipe open; retain the existing completion owner.
            self.reconcile_local_exit(&session);
            let st = session.state.lock();
            let mut entry = Map::new();
            entry.insert("session_id".into(), json!(session.id));
            entry.insert(
                "command".into(),
                json!(py_tail_chars(&session.command, 200)),
            );
            entry.insert("cwd".into(), json!(st.cwd));
            entry.insert("pid".into(), json!(st.pid));
            entry.insert("owner_task_id".into(), json!(session.owner_task_id));
            entry.insert(
                "started_at".into(),
                json!(format_local_timestamp(session.started_at)),
            );
            entry.insert(
                "uptime_seconds".into(),
                json!((self.host.time_now() - session.started_at) as i64),
            );
            entry.insert(
                "status".into(),
                json!(if st.exited { "exited" } else { "running" }),
            );
            entry.insert(
                "output_preview".into(),
                json!(if st.output_buffer.is_empty() {
                    String::new()
                } else {
                    py_tail_chars(&st.output_buffer, 200)
                }),
            );
            // Flag processes surfaced only because they share the gateway
            // session (not the current task) — these are the long-lived
            // background processes a user may have forgotten about (#29177).
            if task_id.is_some()
                && session_key.is_some()
                && session.owner_task_id != task_id.unwrap_or_default()
                && st.session_key == session_key.unwrap_or_default()
            {
                entry.insert("session_scoped".into(), json!(true));
            }
            if session.wsl_chain {
                entry.insert("wsl_chain".into(), json!(true));
                entry.insert("wsl_note".into(), json!(WSL_CHAIN_NOTE));
            }
            // Trigger metadata for goal-loop judges (a watcher may never exit).
            if !st.watch_patterns.is_empty() && !st.watch_disabled {
                entry.insert("watch_patterns".into(), json!(st.watch_patterns));
                entry.insert("watch_hit".into(), json!(st.watch_hits > 0));
            }
            if st.notify_on_complete {
                entry.insert("notify_on_complete".into(), json!(true));
            }
            if session.persist_on_release {
                entry.insert("persist_on_release".into(), json!(true));
            }
            if st.exited {
                entry.insert("exit_code".into(), json!(st.exit_code));
                entry.insert("exited_at".into(), json!(st.exited_at));
                entry.insert("completion_reason".into(), json!(st.completion_reason));
            }
            if session.detached {
                entry.insert("detached".into(), json!(true));
            }
            result.push(Value::Object(entry));
        }
        result
    }

    // ----- Session/Task Queries (for gateway integration) -----

    /// True if any still-running session satisfies `predicate`, after refreshing
    /// detached sessions so a finished-but-unreaped process reads as inactive.
    fn any_running(&self, predicate: impl Fn(&ProcessSession) -> bool) -> bool {
        let sessions: Vec<Arc<ProcessSession>> = {
            let running = self.running.lock();
            running.values().cloned().collect()
        };
        for session in &sessions {
            self.refresh_detached_session(Some(session.clone()));
        }
        let running = self.running.lock();
        running.values().any(|s| {
            let st = s.state.lock();
            !st.exited && predicate(s)
        })
    }

    /// Whether any process for `task_id` is still running. Ownership is
    /// `owner_task_id` (the raw spawning id) like the other task-scoped queries:
    /// `task_id` on a session is the collapsed container key, shared across
    /// turns and delegate children, so a container-key match alone would miss a
    /// delegate child's own background work (#120546).
    pub fn has_active_processes(&self, task_id: &str) -> bool {
        self.any_running(|s| s.owner_task_id() == task_id)
    }

    /// Running processes whose RAW spawning owner is `owner_task_id`.
    pub fn running_owned_by(&self, owner_task_id: &str) -> Vec<Arc<ProcessSession>> {
        let running = self.running.lock();
        running
            .values()
            .filter(|s| {
                let st = s.state.lock();
                s.owner_task_id() == owner_task_id && !st.exited
            })
            .cloned()
            .collect()
    }

    /// Exited `notify_on_complete` processes of `owner_task_id` whose result
    /// nobody read (no wait/log/poll). A child's completion notice is suppressed
    /// in the parent, so an unread exit is otherwise lost silently.
    pub fn unread_completions_owned_by(&self, owner_task_id: &str) -> Vec<Arc<ProcessSession>> {
        let finished = self.finished.lock();
        let consumed = self.completion_consumed.lock();
        let observed = self.poll_observed.lock();
        finished
            .values()
            .filter(|s| {
                let st = s.state.lock();
                s.owner_task_id() == owner_task_id
                    && st.notify_on_complete
                    && st.exit_code.is_some()
                    && !consumed.contains(&s.id)
                    && !observed.contains(&s.id)
            })
            .cloned()
            .collect()
    }

    /// Move a RUNNING process from one owner to another under the registry lock.
    /// Ownership is the `owner_task_id` field: completion notices are stamped
    /// from it at exit time and teardown kills by it, so flipping it here is the
    /// whole transfer. Returns the session, or None when it is unknown, already
    /// exited, or not owned by `from_owner` (the caller must not report a
    /// transfer that did not happen).
    pub fn transfer_ownership(
        &self,
        session_id: &str,
        from_owner: &str,
        to_owner: &str,
        to_task_id: &str,
        to_session_key: &str,
        note: &str,
    ) -> Option<Arc<ProcessSession>> {
        let session = self.get(session_id);
        let mut running = self.running.lock();
        let Some(session) = session else {
            return None;
        };
        {
            let st = session.state.lock();
            if st.exited || session.owner_task_id() != from_owner {
                return None;
            }
        }
        {
            let mut st = session.state.lock();
            st.owner_task_id = to_owner.to_string();
            session.owner_task_id = to_owner.to_string();
            st.task_id = to_task_id.to_string();
            st.session_key = to_session_key.to_string();
            st.handoff_note = note.to_string();
        }
        running.contains_key(&session.id);
        Some(session)
    }

    /// Active processes for a gateway session key. Processes older than
    /// `max_active_age` seconds are ignored as stale so a forgotten
    /// `http.server` can't freeze session idle/daily reset forever; `None`
    /// keeps legacy behaviour (any running process blocks).
    pub fn has_active_for_session(&self, session_key: &str, max_active_age: Option<f64>) -> bool {
        let now = self.host.time_now();
        self.any_running(|s| {
            s.session_key() == session_key
                && max_active_age
                    .map(|max_age| (now - s.started_at) < max_age)
                    .unwrap_or(true)
        })
    }

    /// Whether ANY background process is running — scale-to-zero must not
    /// suspend a gateway with live background work or the process is lost.
    pub fn has_any_active(&self) -> bool {
        self.any_running(|_| true)
    }

    /// Running IDs owned by `task_id` (raw `owner_task_id`; `task_id` is the
    /// container key, shared across turns) — a turn-boundary marker: on timeout
    /// only processes absent from it belong to the abandoned turn. Read without
    /// `_lock` (the gateway takes it on its event loop at every turn start, and
    /// the prune path holds `_lock` across pipe closes that can block, #153063);
    /// the map copy is one step, and a marker read a moment early or late is
    /// still a turn boundary.
    pub fn snapshot_running_ids(&self, task_id: &str) -> HashSet<String> {
        self.running
            .lock()
            .values()
            .filter(|s| {
                let st = s.state.lock();
                s.owner_task_id() == task_id && !st.exited
            })
            .map(|s| s.id.clone())
            .collect()
    }

    /// Kill `task_id` processes created after `baseline_ids`. Output is consumed
    /// so an abandoned turn can't enqueue a follow-up reviving work the timeout
    /// deliberately stopped.
    pub fn kill_started_since(
        &self,
        task_id: &str,
        baseline_ids: &[String],
        source: &str,
    ) -> usize {
        self.kill_all_opts(Some(task_id), baseline_ids, source, true)
    }

    /// Kill all running processes, optionally only those `task_id` spawned (its
    /// `owner_task_id`). Returns how many it stopped. A session whose systemd
    /// scope did not stop is not counted (its descendants may live on), and a
    /// later sweep retries it even after it finished.
    ///
    /// Sessions with `persist_on_release=true` are skipped when `source` is an
    /// agent-lifecycle sweep (the default `kill_all` release path, a gateway
    /// turn timeout, or `agent_close`): an explicitly persisted background job
    /// must survive session end / compression / error recovery (#41225). An
    /// explicit operator stop (`process.kill` via process_manage, CLI /stop)
    /// passes its own source and still reaches them, so the user can always stop
    /// a persisted process on purpose.
    pub fn kill_all(&self, task_id: Option<&str>) -> usize {
        self.kill_all_opts(task_id, &[], "kill_all", false)
    }

    pub fn kill_all_opts(
        &self,
        task_id: Option<&str>,
        exclude_ids: &[String],
        source: &str,
        consume_output: bool,
    ) -> usize {
        let lifecycle = LIFECYCLE_KILL_SOURCES.contains(&source);
        // A sweep reaches only the current activity's own processes; a hosted
        // agent's run in its sandbox and end with it (its kill would go through
        // that agent's scope anyway).
        let targets: Vec<Arc<ProcessSession>> = {
            let running = self.running.lock();
            let finished = self.finished.lock();
            running
                .values()
                .chain(finished.values())
                .filter(|s| {
                    let st = s.state.lock();
                    (task_id.is_none() || s.owner_task_id() == task_id.unwrap_or_default())
                        && sandbox_visible(self.host.as_ref(), &s.sandbox_key)
                        && !exclude_ids.contains(&s.id)
                        && (!st.exited || st.scope_stop_pending)
                        && !(lifecycle && s.persist_on_release)
                })
                .cloned()
                .collect()
        };
        let results: Vec<Value> = targets
            .iter()
            .map(|s| self.kill_process_opts(&s.id, source, consume_output))
            .collect();
        results
            .iter()
            .filter(|r| {
                let status = r.get("status").and_then(Value::as_str).unwrap_or("");
                (status == "killed" || status == "already_exited")
                    && !r
                        .get("scope_stop_failed")
                        .map(|v| !v.is_null())
                        .unwrap_or(false)
            })
            .count()
    }

    // ----- Cleanup / Pruning -----

    /// Drop expired, then oldest-over-cap finished sessions; keep pending scope
    /// stops and unpublished notices.
    pub(crate) fn prune_if_needed(&self) {
        let mut running = self.running.lock();
        self.prune_if_needed_locked(&mut running);
    }

    fn prune_if_needed_locked(&self, running: &mut IndexMap<String, Arc<ProcessSession>>) {
        let mut finished = self.finished.lock();
        let now = self.host.time_now();
        let prunable: Vec<String> = finished
            .keys()
            .filter(|sid| {
                let session = &finished[*sid];
                let st = session.state.lock();
                !st.scope_stop_pending && !retained_for_delivery(&st, &session.completion_event)
            })
            .cloned()
            .collect();
        let mut expired: Vec<String> = prunable
            .iter()
            .filter(|sid| {
                let session = &finished[*sid];
                (now - session.started_at) > FINISHED_TTL_SECONDS as f64
            })
            .cloned()
            .collect();
        let over_cap = running.len() + finished.len() - expired.len() >= MAX_PROCESSES;
        if over_cap {
            let survivors: Vec<String> = prunable
                .iter()
                .filter(|sid| !expired.contains(sid))
                .cloned()
                .collect();
            if let Some(oldest) = survivors.iter().min_by_key(|sid| finished[*sid].started_at) {
                expired.push(oldest.clone());
            }
        }
        for sid in &expired {
            // Belt-and-suspenders handle release: sessions normally arrive in
            // `_finished` via `move_to_finished`, which already released their
            // child/PTY handles — but any session inserted into `_finished`
            // directly (defensive paths, historical checkpoints) would otherwise
            // carry its OS handles to the grave unreleased. The release is
            // idempotent, so double-closing is safe.
            if let Some(session) = finished.get(sid) {
                self.release_finished_handles(session);
            }
            finished.shift_remove(sid);
        }
        // Belt-and-suspenders against module-lifetime growth: forget consumed /
        // poll-observed marks for any session no longer tracked at all.
        let tracked: HashSet<String> = running
            .keys()
            .cloned()
            .chain(finished.keys().cloned())
            .collect();
        self.completion_consumed
            .lock()
            .retain(|sid| tracked.contains(sid));
        self.poll_observed
            .lock()
            .retain(|sid| tracked.contains(sid));
    }

    /// Post-Popen setup failed: kill the orphaned subprocess (and any setsid
    /// descendants) so nothing leaks untracked. (Ownership mixin's
    /// `_reap_untracked`, inlined against the host seams; issue #2749.)
    fn reap_untracked(&self, session: &ProcessSession, child: &dyn RawChild) {
        let unit = session.state.lock().systemd_unit.clone();
        if !unit.is_empty() {
            // Scope teardown is the authoritative cleanup for the worker
            // cgroup; the wrapper PID is terminated below as fallback.
            let _ = self.host.stop_systemd_unit(&unit);
        }
        // terminate_host_pid revalidates the kernel start time captured at
        // spawn before signalling: pgid == pid would only prove the pid leads a
        // group, and a reaped child can be recycled onto an unrelated leader.
        self.host
            .terminate_host_pid(child.pid(), session.host_start_time());
        let _ = child.wait();
        self.host.release_job_group(&self.session_arc(session));
    }

    /// Write running process metadata to the checkpoint file atomically (via
    /// the ported checkpoint satellite: hosted callers skip, the file lock is
    /// taken, foreign worker handoffs are preserved, commands redacted).
    pub(crate) fn write_checkpoint(&self) {
        let records: Vec<Value> = {
            let running = self.running.lock();
            running
                .values()
                .map(|session| self.checkpoint_record(session))
                .collect()
        };
        let policy = CheckpointBridge { registry: self };
        let mut checkpoint = ProcessCheckpoint::new(self.checkpoint_env());
        for record in &records {
            checkpoint.track_running(record.clone());
        }
        if let Err(e) = checkpoint.write(&policy, &[]) {
            // Upstream debug-logs and swallows write failures.
            log::debug!("Failed to write checkpoint file: {e}");
        }
    }

    fn checkpoint_env(&self) -> CheckpointEnv {
        CheckpointEnv {
            path: checkpoint_path(),
            output_dir: crate::process_registry_output_log::output_dir(),
            hosted: self.host.hosted(),
            owner_pid: self.host.owner_pid(),
        }
    }

    /// The session as an on-disk-shaped checkpoint record (the satellite
    /// validates, redacts, defaults and backfills from here).
    fn checkpoint_record(&self, session: &ProcessSession) -> Value {
        let st = session.state.lock();
        let mut record = Map::new();
        record.insert("session_id".into(), json!(session.id));
        record.insert("command".into(), json!(session.command));
        record.insert("pid".into(), json!(st.pid));
        record.insert("pid_scope".into(), json!(session.pid_scope));
        record.insert("host_start_time".into(), json!(st.host_start_time));
        record.insert("systemd_unit".into(), json!(st.systemd_unit));
        record.insert("wsl_chain".into(), json!(session.wsl_chain));
        record.insert("cwd".into(), json!(st.cwd));
        record.insert("started_at".into(), json!(session.started_at));
        record.insert("task_id".into(), json!(st.task_id));
        record.insert("owner_task_id".into(), json!(st.owner_task_id));
        record.insert("session_key".into(), json!(st.session_key));
        for key in WATCHER_ROUTE_KEYS {
            let value = match key {
                "platform" => &st.watcher_platform,
                "chat_id" => &st.watcher_chat_id,
                "user_id" => &st.watcher_user_id,
                "user_name" => &st.watcher_user_name,
                "thread_id" => &st.watcher_thread_id,
                _ => &st.watcher_message_id,
            };
            record.insert(format!("watcher_{key}"), json!(value));
        }
        record.insert("watcher_interval".into(), json!(st.watcher_interval));
        record.insert("parent_session_id".into(), json!(st.parent_session_id));
        record.insert("notify_on_complete".into(), json!(st.notify_on_complete));
        record.insert(
            "completion_output_chars".into(),
            json!(st.completion_output_chars),
        );
        record.insert("watch_patterns".into(), json!(st.watch_patterns));
        record.insert("heartbeat_seconds".into(), json!(st.heartbeat_seconds));
        record.insert(
            "persist_on_release".into(),
            json!(session.persist_on_release),
        );
        record.insert("output_log".into(), json!(st.output_log));
        record.insert("exited".into(), json!(st.exited));
        record.insert("sandbox_key".into(), json!(session.sandbox_key));
        Value::Object(record)
    }

    /// On gateway startup, probe PIDs from the checkpoint file; returns how many
    /// were recovered as detached sessions. This host adopts what a crashed
    /// predecessor left running, so the jobs it starts must survive its own
    /// crash for the next one (see `_owns_job`).
    pub fn recover_from_checkpoint(&self) -> usize {
        self.jobs_outlive_host.store(true, Ordering::SeqCst);
        let policy = CheckpointBridge { registry: self };
        let mut checkpoint = ProcessCheckpoint::new(self.checkpoint_env());
        let recovered = match checkpoint.recover(&policy) {
            Ok(recovered) => recovered,
            Err(_) => return 0,
        };
        let mut count = 0usize;
        for RecoveredSession { entry } in recovered {
            let Some(id) = entry
                .get("session_id")
                .and_then(Value::as_str)
                .map(str::to_string)
            else {
                continue;
            };
            {
                let running = self.running.lock();
                if running.contains_key(&id) {
                    // every profile's checkpoint carries every live process; a
                    // multiplexer recovering several homes adopts each once
                    continue;
                }
            }
            let str_field = |name: &str| -> String {
                entry
                    .get(name)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            let command = entry
                .get("command")
                .and_then(Value::as_str)
                .filter(|command| !command.is_empty())
                .unwrap_or("unknown");
            let session = ProcessSession::new(SessionSpec {
                id: id.clone(),
                command: command.to_string(),
                task_id: str_field("task_id"),
                owner_task_id: {
                    let owner = str_field("owner_task_id");
                    if owner.is_empty() {
                        str_field("task_id")
                    } else {
                        owner
                    }
                },
                sandbox_key: str_field("sandbox_key"),
                session_key: str_field("session_key"),
                cwd: entry.get("cwd").and_then(Value::as_str).map(str::to_string),
                started_at: entry
                    .get("started_at")
                    .and_then(Value::as_f64)
                    .unwrap_or_else(now_seconds),
                detached: true,
                pid_scope: {
                    let scope = str_field("pid_scope");
                    if scope.is_empty() {
                        "host".to_string()
                    } else {
                        scope
                    }
                },
                pid: entry.get("pid").and_then(Value::as_i64),
                host_start_time: entry.get("host_start_time").and_then(Value::as_i64),
                systemd_unit: str_field("systemd_unit"),
                wsl_chain: entry
                    .get("wsl_chain")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                output_log: str_field("output_log"),
                watcher_platform: str_field("watcher_platform"),
                watcher_chat_id: str_field("watcher_chat_id"),
                watcher_user_id: str_field("watcher_user_id"),
                watcher_user_name: str_field("watcher_user_name"),
                watcher_thread_id: str_field("watcher_thread_id"),
                watcher_message_id: str_field("watcher_message_id"),
                watcher_interval: entry
                    .get("watcher_interval")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
                parent_session_id: str_field("parent_session_id"),
                notify_on_complete: entry
                    .get("notify_on_complete")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                completion_output_chars: entry
                    .get("completion_output_chars")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
                watch_patterns: entry
                    .get("watch_patterns")
                    .and_then(Value::as_array)
                    .map(|patterns| {
                        patterns
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
                heartbeat_seconds: entry
                    .get("heartbeat_seconds")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
                persist_on_release: entry
                    .get("persist_on_release")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                ..SessionSpec::default()
            });
            // detached: no child handle, but can report status + kill; a worker
            // spawn's output log (and recorded exit) outlives its spawner, so
            // tail it from the start.
            if !session.state.lock().output_log.is_empty() {
                self.track_started(
                    &session,
                    ReaderKind::Log,
                    &format!("proc-log-reader-{}", session.id),
                );
            } else {
                self.running
                    .lock()
                    .insert(session.id.clone(), session.clone());
            }
            count += 1;
            log::info!(
                "Recovered detached process: {} (pid={})",
                py_tail_chars(&session.command, 60),
                session.pid().unwrap_or(0)
            );
            // Re-enqueue watcher so gateway can resume notifications
            if session.state.lock().watcher_interval > 0 {
                let mut watcher = Map::new();
                watcher.insert("session_id".into(), json!(session.id));
                watcher.insert(
                    "check_interval".into(),
                    json!(session.state.lock().watcher_interval),
                );
                watcher.insert(
                    "session_key".into(),
                    json!(session.state.lock().session_key),
                );
                for key in WATCHER_ROUTE_KEYS {
                    watcher.insert(
                        key.to_string(),
                        entry
                            .get(format!("watcher_{key}"))
                            .cloned()
                            .unwrap_or(Value::Null),
                    );
                }
                watcher.insert(
                    "notify_on_complete".into(),
                    json!(session.state.lock().notify_on_complete),
                );
                watcher.insert(
                    "parent_session_id".into(),
                    json!(session.state.lock().parent_session_id),
                );
                self.pending_watchers.lock().push(Value::Object(watcher));
            }
        }
        count
    }

    /// `transform_process_output` seam for background-process output — the
    /// poll/wait/log/kill results and the completion/heartbeat/watch
    /// notifications — so a plugin that rewrites terminal output sees the same
    /// command output whether it ran in the foreground or not (#70760). Same
    /// helper as the foreground path; callers redact AFTER it, never before, so
    /// a replacement the plugin returns is still masked. `returncode` is None
    /// while the process is running and `env_type` is not recorded per process,
    /// so it is passed empty.
    pub fn transform_process_output(
        &self,
        output: &str,
        command: &str,
        returncode: Option<i32>,
        task_id: &str,
    ) -> String {
        self.host
            .transform_output(command, output, returncode, task_id)
    }
}

/// `%Y-%m-%dT%H:%M:%S` in the system local time (upstream `time.localtime`).
fn format_local_timestamp(started_at: f64) -> String {
    chrono::Local
        .timestamp_opt(started_at as i64, 0)
        .single()
        .map(|time| time.format("%Y-%m-%dT%H:%M:%S").to_string())
        .unwrap_or_default()
}

/// Wait until `fd` is readable, up to `timeout_ms`; false on timeout.
#[cfg(unix)]
fn wait_readable(fd: i64, timeout_ms: i32) -> bool {
    let mut poll_fd = libc::pollfd {
        fd: fd as libc::c_int,
        events: libc::POLLIN,
        revents: 0,
    };
    let result = unsafe { libc::poll(&mut poll_fd, 1, timeout_ms) };
    result > 0 && (poll_fd.revents & libc::POLLIN) != 0
}

/// Non-blocking drain of a readable fd (upstream's fcntl O_NONBLOCK dance).
#[cfg(unix)]
fn drain_nonblocking(fd: i64) -> io::Result<Vec<u8>> {
    use std::os::unix::io::{FromRawFd, IntoRawFd};
    let flags = unsafe { libc::fcntl(fd as libc::c_int, libc::F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::fcntl(fd as libc::c_int, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut stream = unsafe { std::fs::File::from_raw_fd(fd as libc::c_int) };
    let mut out = Vec::new();
    let mut buf = [0u8; 65536];
    let result = loop {
        match stream.read(&mut buf) {
            Ok(0) => break Ok(()),
            Ok(read) => out.extend_from_slice(&buf[..read]),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break Ok(()),
            Err(e) => break Err(e),
        }
    };
    let raw = stream.into_raw_fd();
    unsafe {
        libc::fcntl(raw as libc::c_int, libc::F_SETFL, flags);
    }
    result.map(|()| out)
}

/// Bridge from the registry to the checkpoint satellite's policy seam: the
/// three decisions `ProcessRegistry` supplies upstream.
struct CheckpointBridge<'a> {
    registry: &'a ProcessRegistry,
}

impl CheckpointPolicy for CheckpointBridge<'_> {
    fn safe_host_start_time(&self, pid: u64) -> Option<i64> {
        self.registry.safe_host_start_time(Some(pid as i64))
    }

    fn detached_host_fate(&self, pid: Option<u64>, expected_start: Option<i64>) -> HostFate {
        self.registry
            .detached_host_fate(pid.map(|pid| pid as i64), expected_start)
    }

    fn stop_systemd_unit(&self, unit: &str) -> bool {
        self.registry.host.stop_systemd_unit(unit)
    }
}

/// The `ProcessOutputLogMixin` host adapter for recovered log-backed sessions.
struct LogAdapter {
    registry: Arc<ProcessRegistry>,
    session: Arc<ProcessSession>,
}

impl OutputLogReader for LogAdapter {
    fn clean_shell_noise(&self, text: &str) -> String {
        ProcessRegistry::clean_shell_noise(text)
    }

    fn ingest_output(&self, text: &str) {
        self.registry.ingest_output(&self.session, text, true);
    }

    fn finish_requested(&self) -> bool {
        self.session.finish_requested.is_set()
    }

    fn process_running(&self) -> bool {
        match self.session.process() {
            Some(child) => child.poll().is_none(),
            None => {
                let st = self.session.state.lock();
                self.registry.detached_host_fate(st.pid, st.host_start_time) == HostFate::Running
            }
        }
    }

    fn has_process_handle(&self) -> bool {
        self.session.process().is_some()
    }

    fn finish_with_process(&self) {
        self.registry.finish_exited(
            &self.session,
            self.session.process().and_then(|child| child.poll()),
            "exited",
            "",
        );
    }

    fn finish_exited(&self, exit_code: i32, reason: FinishReason, source: &'static str) {
        let reason = match reason {
            FinishReason::Exited => "exited",
            FinishReason::Lost => "lost",
        };
        self.registry
            .finish_exited(&self.session, Some(exit_code), reason, source);
    }
}

/// Streaming UTF-8 decoder with Python's `errors="replace"` behavior: hold an
/// incomplete sequence until the next chunk, emit U+FFFD for invalid bytes.
struct IncrementalUtf8 {
    pending: Vec<u8>,
}

impl IncrementalUtf8 {
    fn new() -> Self {
        Self {
            pending: Vec::new(),
        }
    }

    fn decode(&mut self, chunk: &[u8]) -> String {
        self.pending.extend_from_slice(chunk);
        let mut out = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(text) => {
                    out.push_str(text);
                    self.pending.clear();
                    return out;
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    // `valid_up_to` is a UTF-8 boundary by contract.
                    out.push_str(std::str::from_utf8(&self.pending[..valid]).unwrap_or(""));
                    match err.error_len() {
                        // Incomplete at the end of the chunk: buffer it.
                        None => {
                            self.pending.drain(..valid);
                            return out;
                        }
                        Some(len) => {
                            self.pending.drain(..valid + len);
                            out.push('\u{FFFD}');
                        }
                    }
                }
            }
        }
    }

    /// Flush a truncated multibyte tail: it becomes one U+FFFD.
    fn finish(self) -> String {
        if self.pending.is_empty() {
            String::new()
        } else {
            String::from_utf8_lossy(&self.pending).into_owned()
        }
    }
}

/// Spawn options for [`ProcessRegistry::spawn_local`].
#[derive(Default)]
pub struct SpawnLocalOpts {
    pub cwd: Option<String>,
    pub task_id: String,
    pub session_key: String,
    pub env_vars: Option<HashMap<String, String>>,
    pub use_pty: bool,
    pub owner_task_id: String,
    pub persist_on_release: bool,
    pub restore_login_path: bool,
}

/// Spawn options for [`ProcessRegistry::spawn_via_env`].
#[derive(Default)]
pub struct SpawnViaEnvOpts {
    pub cwd: Option<String>,
    pub task_id: String,
    pub session_key: String,
    pub timeout: u64,
    pub owner_task_id: String,
    pub persist_on_release: bool,
    pub allow_cwd_fallback: bool,
}

/// Adopt options for [`ProcessRegistry::adopt_local`]; `notify_on_complete`
/// defaults to true (the caller handed the wait to the registry).
#[derive(Default)]
pub struct AdoptLocalOpts {
    pub command: String,
    pub cwd: Option<String>,
    pub task_id: String,
    pub session_key: String,
    pub owner_task_id: String,
    pub output_so_far: String,
    pub notify_on_complete: bool,
}

/// `process_registry = ProcessRegistry()` — the module-level singleton.
pub fn process_registry() -> &'static Arc<ProcessRegistry> {
    static REGISTRY: OnceLock<Arc<ProcessRegistry>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        struct LocalHost;
        impl RegistryHost for LocalHost {
            fn find_shell(&self) -> String {
                // shortcut: PATH-resolved "bash" instead of pm.shell()'s
                // bundled resolution, until the pm row lands
                "bash".to_string()
            }
        }
        ProcessRegistry::new(Arc::new(LocalHost))
    })
}

/// Upstream `transform_process_output`: the `transform_terminal_output` seam
/// for background-process output, bound to the singleton's host.
pub fn transform_process_output(
    output: &str,
    command: &str,
    returncode: Option<i32>,
    task_id: &str,
) -> String {
    process_registry().transform_process_output(output, command, returncode, task_id)
}

/// Upstream `_redact_process_result`: transform, then redact secrets from
/// background-process output before it reaches the model, session.db and CLI,
/// mirroring the foreground `terminal` pipeline (hook first, redaction after)
/// so the two surfaces can't diverge. Respects `security.redact_secrets`;
/// `redact_terminal_output` picks `code_file` from the recorded command. The
/// command string itself is also redacted in case it carried an inline
/// credential. See #43025.
fn redact_process_result(registry: &ProcessRegistry, result: &mut Value) {
    if !result.is_object() {
        return;
    }
    let command = result
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    // The hook's task_id is the process OWNER's (poll/log/wait results carry
    // only session_id).
    let mut task_id = result
        .get("task_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if task_id.is_empty() {
        if let Some(session) = registry.get(
            result
                .get("session_id")
                .and_then(Value::as_str)
                .unwrap_or(""),
        ) {
            task_id = session.task_id();
        }
    }
    for key in ["output", "output_preview"] {
        let value = result.get(key).and_then(Value::as_str).unwrap_or("");
        if value.is_empty() {
            continue;
        }
        let transformed = registry.transform_process_output(
            value,
            &command,
            result.get("exit_code").and_then(Value::as_i32),
            &task_id,
        );
        result[key] = json!(registry.host.redact_output(&transformed, &command));
    }
    if !command.is_empty() {
        result["command"] = json!(registry.host.redact_command(&command));
    }
}

#[cfg(test)]
mod tests;
