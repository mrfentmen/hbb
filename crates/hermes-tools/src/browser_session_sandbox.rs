//! The bot's Chromium inside the terminal backend's sandbox.
//!
//! PARITY: `browser/session_sandbox.py` @ a6d60ed (whole module, 265 lines).
//! Same browser a human takes over in the pane: the sandbox image's
//! Playwright Chromium on the dock profile, on the sandbox screen's DISPLAY.
//! Its DevTools port is the sandbox's loopback, unreachable from this host,
//! so it is forwarded over the sandbox's exec stream.
//!
//! PORT SEAMS (upstream imports resolved by the caller, injected here):
//! - sandbox env resolution (`bots.desktop.runtime._sandbox_env`,
//!   `published_env`) — the caller passes the env identity (`env_id`, the
//!   `id(env)` key component) and the resolved user-data dir; `None` env
//!   (sandbox not running) is passed as `None`.
//! - sandbox exec (`terminal_backends.streams.run_in`, `forward_port`,
//!   `forward_failures`, `sandbox_temp_dir`) and Chromium location/profile
//!   (`bots.desktop.sandbox_host`) — behind [`SandboxBackend`].
//! - launch argv (`browser.launcher.build_chromium_argv` with
//!   `SHARED_PROFILE_ARGS` + `CHROMIUM_SANDBOX_BYPASS_ARGS`) — the caller
//!   passes the final `chromium_argv`; [`dedupe_argv`] mirrors the
//!   `dict.fromkeys` dedupe upstream applies.
//! - session records (`browser.session._session_record`) — [`SandboxSession`]
//!   carries the `create_sandbox_session` outputs owned here (`cdp_url`,
//!   `launcher_key`, `shared_profile`); the random `session_name` stays with
//!   `browser.session` (PENDING).
//!
//! DOCUMENTED DIVERGENCE: `time.monotonic` reads go through
//! [`SandboxBackend::now_secs`] (plus [`SandboxBackend::sleep_secs`] for the
//! port wait) so tests drive a fake clock; a real backend uses `SystemTime`
//! and `thread::sleep`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

/// Seconds to wait for `DevToolsActivePort` after a launch (upstream
/// `_LAUNCH_TIMEOUT_S`).
pub const LAUNCH_TIMEOUT_S: f64 = 60.0;
/// How long a confirmed endpoint is trusted without a new probe (upstream
/// `_CONFIRMED_TTL_S`).
pub const CONFIRMED_TTL_S: f64 = 30.0;
/// Liveness-script exit code meaning "no browser running" (upstream
/// `_GONE_RC`).
pub const GONE_RC: i32 = 3;
/// Stop-script exit code meaning "pid is gone or not ours" (upstream
/// `_NOT_OURS_RC`).
pub const NOT_OURS_RC: i32 = 4;
/// Liveness answer when the sandbox reports no browser (upstream `GONE`).
pub const GONE: &str = "gone";

/// `$p`'s start time (clock ticks since boot): field 22 of
/// `/proc/<pid>/stat`, counted after the `(comm)` field, which may itself
/// hold spaces and parentheses. Empty when the sandbox has no `/proc`
/// (upstream `_START_TIME_OF_P`).
pub const START_TIME_OF_P: &str = "s=$(cat /proc/\"$p\"/stat 2>/dev/null) && s=${s##*\")\"} && set -- $s && printf %s \"${20}\"";

/// Failures from [`create_sandbox_session`], with the upstream
/// `RuntimeError` texts.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SandboxError {
    /// The sandbox did not answer whether its browser is running; launching
    /// blind would wipe a live browser's port file (upstream
    /// `create_sandbox_session` blind-launch guard).
    #[error("the terminal backend's sandbox did not answer whether its browser is running; try again")]
    NoAnswer,
    /// The launch exec failed or its output held no pid.
    #[error("{0}")]
    Launch(String),
    /// The launched Chromium never wrote a `DevToolsActivePort`.
    #[error("Chromium in the sandbox did not expose a DevTools endpoint in time")]
    NotReady,
    /// The sandbox-port forward failed.
    #[error("{0}")]
    Forward(String),
}

/// Liveness of the sandbox Chromium on one user-data dir: the
/// [`Liveness::Unknown`] arm (exec failed or timed out) proves nothing either
/// way (upstream `_live_devtools`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Liveness {
    /// The sandbox answered "not running" (upstream `GONE`).
    Gone,
    /// The DevTools port answers: `(port, "/devtools/browser/<id>")`.
    Found { port: i64, path: String },
    /// The exec itself failed or timed out, or its output was inconclusive.
    Unknown,
}

/// Outcome of signalling a launched pid (upstream `_stop_launched`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOutcome {
    /// The pid was still the launched browser and got SIGTERM.
    Stopped,
    /// The pid is gone or no longer that browser; it was left alone.
    NotOurs,
}

/// Session on the sandbox Chromium (upstream `create_sandbox_session`
/// return, minus the `session_name` owned by `browser.session`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxSession {
    /// `ws://127.0.0.1:<local port>/devtools/browser/<id>`.
    pub cdp_url: String,
    /// The shared launcher key: every session on this container's Chromium
    /// carries it, so the browser stops only at the last teardown.
    pub launcher_key: String,
    /// Always true: sandbox sessions share the dock profile.
    pub shared_profile: bool,
}

/// The sandbox side of a session backend: exec, port forwards, and the
/// clock. A real implementation shells out inside the sandbox; tests inject
/// a fake (upstream `terminal_backends.streams` + `sandbox_host` surface).
pub trait SandboxBackend: Sync {
    /// Monotonic clock in seconds (upstream `time.monotonic`).
    fn now_secs(&self) -> f64;
    /// Sleep between port-file polls (upstream `time.sleep(0.5)`).
    fn sleep_secs(&self, _secs: f64) {}
    /// One exec: the Chromium on `udd` while its DevTools port answers
    /// (upstream `_live_devtools`).
    fn live_devtools(&self, udd: &str) -> Liveness;
    /// Read `udd/DevToolsActivePort` once (upstream `_read_devtools`).
    fn read_devtools(&self, udd: &str) -> Option<(i64, String)>;
    /// Launch Chromium detached in the sandbox; returns its sandbox pid and
    /// start time (`None` when unreadable) (upstream `_start_chromium`,
    /// minus argv assembly, which the caller passes in).
    fn launch_chromium(&self, udd: &str, argv: &[String]) -> Result<(i64, Option<String>), String>;
    /// Forward the sandbox DevTools port to this host (upstream
    /// `streams.forward_port`).
    fn forward_port(&self, sandbox_port: i64) -> Result<i64, String>;
    /// Failed connections through the forward (upstream
    /// `streams.forward_failures`).
    fn forward_failures(&self, sandbox_port: i64) -> u64;
    /// SIGTERM `pid` only while it is still the launched browser
    /// (upstream stop exec running [`stop_script`]).
    fn stop_pid(&self, pid: i64, start: &str, udd: &str) -> Result<StopOutcome, String>;
}

/// `shlex.quote` equivalent: safe words pass through, anything else is
/// single-quoted with embedded quotes escaped.
pub fn shell_quote(s: &str) -> String {
    fn safe(byte: u8) -> bool {
        matches!(
            byte,
            b'A'..=b'Z'
                | b'a'..=b'z'
                | b'0'..=b'9'
                | b'@'
                | b'%'
                | b'_'
                | b'+'
                | b'='
                | b':'
                | b','
                | b'.'
                | b'/'
                | b'-'
        )
    }
    if !s.is_empty() && s.bytes().all(safe) {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

/// `shlex.join` equivalent over an argv slice.
pub fn shell_join(argv: &[String]) -> String {
    argv.iter()
        .map(|arg| shell_quote(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `list(dict.fromkeys(argv))` equivalent: drop later duplicates, keep
/// launch order (upstream `_start_chromium`).
pub fn dedupe_argv(argv: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    argv.into_iter()
        .filter(|arg| seen.insert(arg.clone()))
        .collect()
}

/// `udd/DevToolsActivePort` (upstream `_read_devtools` path).
pub fn devtools_active_port(udd: &str) -> String {
    format!("{udd}/DevToolsActivePort")
}

/// Parse `DevToolsActivePort` text into `(port, "/devtools/browser/<id>")`
/// (upstream `_read_devtools` / `_live_devtools` line check).
pub fn parse_devtools_text(stdout: &str) -> Option<(i64, String)> {
    let mut lines = stdout.lines();
    let port = lines.next()?.trim();
    let path = lines.next()?.trim();
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if !path.starts_with("/devtools/browser/") {
        return None;
    }
    Some((port.parse().ok()?, path.to_string()))
}

/// Classify a liveness-probe exec result (upstream `_live_devtools`
/// tail: `GONE` on [`GONE_RC`], `None` on any other inconclusive answer).
pub fn classify_probe(returncode: i32, stdout: &str) -> Liveness {
    if returncode == GONE_RC {
        return Liveness::Gone;
    }
    if returncode == 0 {
        if let Some((port, path)) = parse_devtools_text(stdout) {
            return Liveness::Found { port, path };
        }
        return Liveness::Unknown;
    }
    log::debug!("sandbox browser liveness probe inconclusive (exit {returncode})");
    Liveness::Unknown
}

/// Liveness script run as one exec inside the sandbox (upstream
/// `_live_devtools` script).
pub fn build_liveness_script(udd: &str) -> String {
    let active = shell_quote(&devtools_active_port(udd));
    format!(
        "[ -s {active} ] || exit {gone}; p=$(head -n1 {active}); \
         ( exec 3<>\"/dev/tcp/127.0.0.1/$p\" ) 2>/dev/null || exit {gone}; cat {active}",
        gone = GONE_RC,
    )
}

/// Launch script: `setsid` execs in place so `$!` is Chromium itself, whose
/// start time is fixed from the fork on (upstream `_start_chromium`).
pub fn build_launch_script(udd: &str, argv: &[String]) -> String {
    let dir = shell_quote(udd);
    let port_file = shell_quote(&devtools_active_port(udd));
    format!(
        "mkdir -p {dir} && rm -f {port_file} && \
         (setsid {args} >/dev/null 2>&1 & p=$!; echo \"$p $({start})\")",
        args = shell_join(argv),
        start = START_TIME_OF_P,
    )
}

/// Parse a launch exec's stdout into `(sandbox pid, start time)` (upstream
/// `_start_chromium` tail). `stderr` is the full stderr; only its last 500
/// chars reach the error, as upstream slices `[-500:]`.
pub fn parse_launch_output(
    stdout: &str,
    returncode: i32,
    stderr: &str,
) -> Result<(i64, Option<String>), SandboxError> {
    let word0 = if returncode == 0 {
        stdout.lines().last().unwrap_or("").split_whitespace().next()
    } else {
        None
    }
    .unwrap_or("");
    if word0.is_empty() || !word0.bytes().all(|b| b.is_ascii_digit()) {
        let tail: String = {
            let chars: Vec<char> = stderr.chars().collect();
            let skip = chars.len().saturating_sub(500);
            chars[skip..].iter().collect()
        };
        return Err(SandboxError::Launch(format!(
            "Chromium could not be started in the sandbox: {tail}"
        )));
    }
    let pid: i64 = word0
        .parse()
        .map_err(|_| SandboxError::Launch("Chromium could not be started in the sandbox: ".into()))?;
    let start = stdout
        .lines()
        .last()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .filter(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_string);
    Ok((pid, start))
}

/// Stop script: signal `$1` only while it is still the launched browser —
/// same start time (`$2`) and its argv carries the launch's exact
/// `--user-data-dir` token (`$3`) — checked and signalled in one exec
/// inside the sandbox (upstream `_STOP_SCRIPT`).
pub fn stop_script() -> String {
    format!(
        "p=$1; t=$({start}); [ -n \"$t\" ] && [ \"$t\" = \"$2\" ] || exit {not_ours}; \
         ok=; while IFS= read -r -d \"\" a; do [ \"$a\" = \"$3\" ] && ok=1; done < /proc/\"$p\"/cmdline; \
         [ -n \"$ok\" ] || exit {not_ours}; kill -TERM \"$p\"",
        start = START_TIME_OF_P,
        not_ours = NOT_OURS_RC,
    )
}

/// Stop argv: `argv[4]` is the pid the identity check gates, `argv[6]` the
/// `--user-data-dir` token (upstream `_stop_launched`).
pub fn build_stop_argv(pid: i64, start: &str, udd: &str) -> Vec<String> {
    vec![
        "bash".to_string(),
        "-c".to_string(),
        stop_script(),
        "hermes-sandbox-browser-stop".to_string(),
        pid.to_string(),
        start.to_string(),
        format!("--user-data-dir={udd}"),
    ]
}

/// The launcher key every session on one container's Chromium shares.
/// Keyed by the container, never by profile (upstream `_shared_key`).
pub fn shared_key(env_id: u64, udd: &str) -> String {
    format!("sandbox:{env_id:x}:{udd}")
}

/// `ws://127.0.0.1:<local port>/devtools/browser/<id>` (upstream
/// `create_sandbox_session` / `sandbox_browser_alive` URL shape).
pub fn cdp_url_for(local_port: i64, devtools_path: &str) -> String {
    format!("ws://127.0.0.1:{local_port}{devtools_path}")
}

// Sandbox Chromium this process launched, per shared key:
// ``(env id, pid, start time, user-data-dir)``. The env id is the
// container's identity in this process (upstream `_launched`).
type LaunchedEntry = (u64, i64, Option<String>, String);
// Endpoints a liveness probe confirmed: ``(env id, sandbox port, forward
// failures then, when)`` (upstream `_confirmed`).
type ConfirmedEntry = (u64, i64, u64, f64);

static LAUNCHED: OnceLock<Mutex<HashMap<String, LaunchedEntry>>> = OnceLock::new();
static CONFIRMED: OnceLock<Mutex<HashMap<String, ConfirmedEntry>>> = OnceLock::new();
static KEY_LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();

fn launched_map() -> &'static Mutex<HashMap<String, LaunchedEntry>> {
    LAUNCHED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn confirmed_map() -> &'static Mutex<HashMap<String, ConfirmedEntry>> {
    CONFIRMED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key_locks_map() -> &'static Mutex<HashMap<String, Arc<Mutex<()>>>> {
    KEY_LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock<T>(slot: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Per shared key: held across "is a browser running?" + launch + claim,
/// and across the stop, so two sessions first using one container never
/// both see no browser and both launch (upstream `_key_lock`).
pub fn key_lock(key: &str) -> Arc<Mutex<()>> {
    lock(key_locks_map())
        .entry(key.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

/// Snapshot of the launched registry (callers read; tests assert).
pub fn launched_snapshot() -> HashMap<String, LaunchedEntry> {
    lock(launched_map()).clone()
}

/// Clear all three registries. Test seam only.
pub fn reset_sandbox_registries_for_tests() {
    lock(launched_map()).clear();
    lock(confirmed_map()).clear();
    lock(key_locks_map()).clear();
}

/// Record a confirmed endpoint (upstream `_confirm`).
pub fn confirm_endpoint<B: SandboxBackend>(
    backend: &B,
    cdp_url: &str,
    env_id: u64,
    sandbox_port: i64,
) {
    let failures = backend.forward_failures(sandbox_port);
    let now = backend.now_secs();
    lock(confirmed_map()).insert(cdp_url.to_string(), (env_id, sandbox_port, failures, now));
}

/// Whether a confirmation is still inside its trust window (upstream
/// `_CONFIRMED_TTL_S` check in `sandbox_browser_alive`).
pub fn confirmation_fresh(confirmed_at: f64, now: f64) -> bool {
    now - confirmed_at < CONFIRMED_TTL_S
}

fn wait_for_port<B: SandboxBackend>(
    backend: &B,
    udd: &str,
) -> Result<(i64, String), SandboxError> {
    let deadline = backend.now_secs() + LAUNCH_TIMEOUT_S;
    loop {
        // One slow exec is another not-ready answer; the deadline decides
        // readiness (upstream `_wait_for_port`).
        if let Some(found) = backend.read_devtools(udd) {
            return Ok(found);
        }
        if backend.now_secs() >= deadline {
            break;
        }
        backend.sleep_secs(0.5);
    }
    Err(SandboxError::NotReady)
}

fn stop_launched<B: SandboxBackend>(backend: &B, key: &str) {
    let launched = lock(launched_map()).remove(key);
    let Some((_env_id, pid, start, udd)) = launched else {
        return;
    };
    let Some(start) = start else {
        log::warn!(
            "browser: leaving sandbox Chromium pid {pid} running: its start time could not be read at \
             launch, so the pid cannot be proven to still be that browser"
        );
        return;
    };
    match backend.stop_pid(pid, &start, &udd) {
        Ok(StopOutcome::NotOurs) => log::info!(
            "browser: not signalling sandbox pid {pid}: it is gone or no longer the Chromium launched on {udd}"
        ),
        Ok(StopOutcome::Stopped) => {}
        Err(err) => log::debug!("sandbox browser stop for pid {pid} failed: {err}"),
    }
}

/// Session on the sandbox Chromium (attach to the running one, else launch
/// it) (upstream `create_sandbox_session`).
pub fn create_sandbox_session<B: SandboxBackend>(
    backend: &B,
    env_id: u64,
    udd: &str,
    chromium_argv: &[String],
) -> Result<SandboxSession, SandboxError> {
    let key = shared_key(env_id, udd);
    let guard = key_lock(&key);
    let _held = guard.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut spawned = false;
    let (port, path) = match backend.live_devtools(udd) {
        // Launching blind would wipe a live browser's port file and lose
        // to its singleton.
        Liveness::Unknown => return Err(SandboxError::NoAnswer),
        Liveness::Found { port, path } => (port, path),
        Liveness::Gone => {
            let (pid, start) = backend
                .launch_chromium(udd, chromium_argv)
                .map_err(SandboxError::Launch)?;
            lock(launched_map()).insert(key.clone(), (env_id, pid, start, udd.to_string()));
            spawned = true;
            match wait_for_port(backend, udd) {
                Ok(found) => found,
                Err(err) => {
                    stop_launched(backend, &key);
                    return Err(err);
                }
            }
        }
    };
    let local_port = match backend.forward_port(port) {
        Ok(local_port) => local_port,
        Err(err) => {
            // A timeout, a failed forward or an interrupt must not leave a
            // spawned browser running unowned.
            if spawned {
                stop_launched(backend, &key);
            }
            return Err(SandboxError::Forward(err));
        }
    };
    let session = SandboxSession {
        cdp_url: cdp_url_for(local_port, &path),
        launcher_key: key,
        shared_profile: true,
    };
    confirm_endpoint(backend, &session.cdp_url, env_id, port);
    log::info!("Created sandbox browser session for {udd}");
    Ok(session)
}

/// Whether the sandbox Chromium still serves this session's endpoint through
/// the current port forward (upstream `sandbox_browser_alive`).
///
/// Re-probed only after a connection through the forward failed or the last
/// confirmation expired; a probe that cannot reach the sandbox keeps the
/// session. `env_id` is `None` when the sandbox itself is gone.
/// A forward that now fails also keeps the session (fail-open, same as an
/// unreachable sandbox).
pub fn sandbox_browser_alive<B: SandboxBackend>(
    backend: &B,
    env_id: Option<u64>,
    udd: &str,
    cdp_url: &str,
) -> bool {
    let Some(env_id) = env_id else {
        return false;
    };
    let now = backend.now_secs();
    if let Some((confirmed_env, confirmed_port, confirmed_failures, confirmed_at)) =
        lock(confirmed_map()).get(cdp_url).copied()
    {
        if confirmed_env == env_id
            && backend.forward_failures(confirmed_port) == confirmed_failures
            && confirmation_fresh(confirmed_at, now)
        {
            return true;
        }
    }
    match backend.live_devtools(udd) {
        Liveness::Unknown => true,
        Liveness::Gone => {
            lock(confirmed_map()).remove(cdp_url);
            false
        }
        Liveness::Found { port, path } => {
            let local_port = match backend.forward_port(port) {
                Ok(local_port) => local_port,
                Err(_) => return true,
            };
            if cdp_url != cdp_url_for(local_port, &path) {
                lock(confirmed_map()).remove(cdp_url);
                return false;
            }
            confirm_endpoint(backend, cdp_url, env_id, port);
            true
        }
    }
}

/// SIGTERM the sandbox Chromium this process launched on the session's
/// shared key (best effort; the sandbox's lifetime bounds it). The caller
/// guarantees no other live session uses it (upstream
/// `stop_sandbox_browser`).
pub fn stop_sandbox_browser<B: SandboxBackend>(
    backend: &B,
    cdp_url: &str,
    launcher_key: &str,
) {
    lock(confirmed_map()).remove(cdp_url);
    let guard = key_lock(launcher_key);
    let _held = guard.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    stop_launched(backend, launcher_key);
}
