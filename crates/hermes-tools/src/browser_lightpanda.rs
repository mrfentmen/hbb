//! Lightpanda local engine.
//!
//! PARITY: `browser/lightpanda.py` @ a6d60ed (whole module, 379 LOC).
//! With `browser.engine: lightpanda` each browser session spawns one
//! `lightpanda serve` and `browser_exec` drives its CDP endpoint.
//!
//! DOCUMENTED DIVERGENCES (same names as in module docs):
//! - Upstream holds a `subprocess.Popen`; here the registry holds the pid
//!   plus the verified start time. Liveness is `kill(pid, 0)` and shutdown
//!   is SIGTERM, 5s grace, then SIGKILL. Observable behavior matches:
//!   `is_alive`, start-time-checked tree-kill, terminate fallback.
//! - `_browser_env` upstream builds the served-profile child env without
//!   credentials plus loopback `NO_PROXY` and a short `TMPDIR` via
//!   `browser.session` / proxy helpers (unported). Here the child inherits
//!   the process env with loopback `NO_PROXY` ensured; the session port
//!   applies credential scrubbing when it lands.
//! - `_cdp_ready` upstream delegates to
//!   `hermes_cli.browser_connect.is_browser_debug_ready` (GET
//!   `/json/version` then `/json`, no proxy on loopback, 2xx wins). Here
//!   the same two probes run over `std::net::TcpStream` with the same rule.
//! - `_safe_start_time` / `_terminate_host_pid` / `_pid_exists` /
//!   `get_process_start_time` upstream come from
//!   `terminal_backends.process_registry` / `gateway.status` / `psutil`
//!   (unported). Here they read `/proc` on Linux plus `kill(2)`; elsewhere
//!   they degrade to `None` / `false`, never signalling an unverified pid.
//! - `using_lightpanda_engine` / `lightpanda_engine_status` take explicit
//!   inputs supplied by the session ports when they land; precedence and
//!   reason strings match upstream.
//! - `_binary_supports_http_cache` upstream is `lru_cache(maxsize=1)`;
//!   here one cached verdict per binary path per process.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// PARITY: `LIGHTPANDA_INSTALL_URL` (upstream line 25).
pub const LIGHTPANDA_INSTALL_URL: &str =
    "https://lightpanda.io/docs/run-locally/installation/one-liner";

/// PARITY: `LIGHTPANDA_INSTALL_HINT` (upstream line 26).
pub fn lightpanda_install_hint() -> String {
    format!(
        "Install Lightpanda from {LIGHTPANDA_INSTALL_URL} and make sure `lightpanda` is on PATH"
    )
}

/// PARITY: `_READY_TIMEOUT_S` (upstream line 28).
pub const READY_TIMEOUT_S: f64 = 10.0;
/// PARITY: `_POLL_INTERVAL_S` (upstream line 29).
pub const POLL_INTERVAL_S: f64 = 0.1;
/// PARITY: `_STDERR_TAIL_LIMIT` (upstream line 30).
pub const STDERR_TAIL_LIMIT: usize = 2000;

/// PARITY: `_SANE_PATH_DIRS` (upstream lines 64-65).
pub const SANE_PATH_DIRS: &[&str] = &[
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/usr/local/sbin",
    "/usr/local/bin",
    "/usr/sbin",
    "/usr/bin",
    "/sbin",
    "/bin",
];

/// PARITY: `_HTTP_CACHE_FLAG` (upstream line 114).
pub const HTTP_CACHE_FLAG: &str = "--http-cache-dir";

/// A running `lightpanda serve` child.
///
/// PARITY: `LightpandaServer` dataclass (upstream lines 36-49). The `proc`
/// handle is a pid here; see module docs.
#[derive(Debug, Clone)]
pub struct LightpandaServer {
    pub session_name: String,
    pub port: u16,
    pub pid: u32,
    pub log_path: PathBuf,
    pub start_time: Option<u64>,
}

impl LightpandaServer {
    /// PARITY: `LightpandaServer.cdp_url` (upstream lines 44-46).
    pub fn cdp_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// PARITY: `LightpandaServer.is_alive` (upstream lines 48-49).
    pub fn is_alive(&self) -> bool {
        pid_exists(self.pid)
    }
}

fn servers_slot() -> &'static Mutex<HashMap<String, LightpandaServer>> {
    static SLOT: OnceLock<Mutex<HashMap<String, LightpandaServer>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(HashMap::new()))
}

fn probe_cache_slot() -> &'static Mutex<HashMap<String, bool>> {
    static SLOT: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Test seam: clear the in-memory registry (mirrors the upstream fixture
/// clearing `lp._servers`).
#[doc(hidden)]
pub fn clear_servers_for_test() {
    if let Ok(mut map) = servers_slot().lock() {
        map.clear();
    }
}

/// Test seam: clear the http-cache probe verdicts.
#[doc(hidden)]
pub fn clear_probe_cache_for_test() {
    if let Ok(mut map) = probe_cache_slot().lock() {
        map.clear();
    }
}

/// PARITY: `_home_candidates` (upstream lines 52-60), explicit-home form.
pub fn home_candidates_at(user_home: &Path, hermes_home: &Path) -> Vec<PathBuf> {
    let mut out = vec![
        user_home.join(".lightpanda").join("lightpanda"),
        user_home.join(".local").join("bin").join("lightpanda"),
        hermes_home.join("bin").join("lightpanda"),
    ];
    out.retain(|p| !p.as_os_str().is_empty());
    out
}

/// Process form of [`home_candidates_at`].
pub fn home_candidates() -> Vec<PathBuf> {
    let user = hermes_constants::get_real_home(None);
    let user_home = if user.is_empty() {
        PathBuf::from("/")
    } else {
        PathBuf::from(user)
    };
    let hermes_home = hermes_constants::get_hermes_home();
    home_candidates_at(&user_home, &hermes_home)
}

/// PARITY: `merge_sane_path` (upstream lines 68-74).
pub fn merge_sane_path(existing_path: &str) -> String {
    if cfg!(windows) {
        return existing_path.to_string();
    }
    let sep = ":";
    let mut parts: Vec<String> = existing_path
        .split(sep)
        .filter(|p| !p.is_empty())
        .map(|p| p.to_string())
        .collect();
    for dir in SANE_PATH_DIRS {
        if !parts.iter().any(|p| p == dir) && Path::new(dir).is_dir() {
            parts.push(dir.to_string());
        }
    }
    parts.join(sep)
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.is_file()
        && path
            .metadata()
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

fn which_in(path_env: &str, name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    let sep = ';';
    #[cfg(not(windows))]
    let sep = ':';
    for dir in path_env.split(sep).filter(|p| !p.is_empty()) {
        let candidate = Path::new(dir).join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// PARITY: `find_lightpanda_binary` (upstream lines 77-84), explicit-input
/// form. `is_windows` mirrors `os.name == "nt"`.
pub fn find_lightpanda_binary_with(
    path_env: &str,
    candidates: &[PathBuf],
    is_windows: bool,
) -> Option<String> {
    if is_windows {
        return None;
    }
    if let Some(found) = which_in(&merge_sane_path(path_env), "lightpanda") {
        return Some(found.to_string_lossy().into_owned());
    }
    candidates
        .iter()
        .find(|c| is_executable(c))
        .map(|c| c.to_string_lossy().into_owned())
}

/// Process form of [`find_lightpanda_binary_with`].
pub fn find_lightpanda_binary() -> Option<String> {
    #[cfg(windows)]
    {
        log::debug!("Lightpanda has no Windows build");
        return None;
    }
    #[cfg(not(windows))]
    {
        let path_env = std::env::var("PATH").unwrap_or_default();
        find_lightpanda_binary_with(&path_env, &home_candidates(), false)
    }
}

/// PARITY: `_pick_free_loopback_port` (upstream lines 87-91).
pub fn pick_free_loopback_port() -> std::io::Result<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

/// PARITY: `_state_dir` (upstream lines 94-98), explicit-home form.
pub fn state_dir_at(hermes_home: &Path) -> PathBuf {
    let path = hermes_home
        .join("cache")
        .join("browser-use")
        .join("lightpanda");
    let _ = std::fs::create_dir_all(&path);
    path
}

/// Process form of [`state_dir_at`].
pub fn state_dir() -> PathBuf {
    state_dir_at(&hermes_constants::get_hermes_home())
}

/// PARITY: `_http_cache_dir` (upstream lines 101-111), explicit form.
pub fn http_cache_dir_at(state_dir: &Path) -> PathBuf {
    let path = state_dir.join("http-cache");
    let _ = std::fs::create_dir_all(&path);
    path
}

/// Process form of [`http_cache_dir_at`].
pub fn http_cache_dir() -> PathBuf {
    let dir = state_dir();
    http_cache_dir_at(&dir)
}

/// Pure probe verdict: true when `help` output mentions the cache flag.
///
/// PARITY: the `_HTTP_CACHE_FLAG in stdout+stderr` check inside
/// `_binary_supports_http_cache` (upstream line 131).
pub fn help_output_supports_http_cache(output: &str) -> bool {
    output.contains(HTTP_CACHE_FLAG)
}

/// PARITY: `_binary_supports_http_cache` (upstream lines 117-136).
pub fn binary_supports_http_cache(binary: &str) -> bool {
    if let Ok(map) = probe_cache_slot().lock() {
        if let Some(hit) = map.get(binary) {
            return *hit;
        }
    }
    let verdict = probe_binary_help(binary);
    if let Ok(mut map) = probe_cache_slot().lock() {
        map.insert(binary.to_string(), verdict);
    }
    verdict
}

fn probe_binary_help(binary: &str) -> bool {
    let mut child = match std::process::Command::new(binary)
        .arg("help")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            log::debug!("lightpanda http-cache probe failed ({e}); assuming no");
            return false;
        }
    };
    let deadline = Instant::now() + Duration::from_secs_f64(3.0);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    log::debug!("lightpanda http-cache probe timed out; assuming no");
                    return false;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                log::debug!("lightpanda http-cache probe failed ({e}); assuming no");
                return false;
            }
        }
    }
    let mut out = String::new();
    let mut err = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_string(&mut out);
    }
    if let Ok(output) = child.wait_with_output() {
        err = String::from_utf8_lossy(&output.stderr).into_owned();
        out.push_str(&String::from_utf8_lossy(&output.stdout));
    }
    help_output_supports_http_cache(&(out + &err))
}

/// Env for the `lightpanda serve` child: the process env with a loopback
/// `NO_PROXY` ensured so a system proxy never captures the local CDP dial.
///
/// PARITY: `_browser_env` (upstream lines 139-141); credential scrubbing
/// and `TMPDIR` shaping belong to the session port (see module docs).
pub fn browser_env() -> HashMap<String, String> {
    let mut env: HashMap<String, String> = std::env::vars().collect();
    for key in ["NO_PROXY", "no_proxy"] {
        let current = env.get(key).cloned().unwrap_or_default();
        let mut entries: Vec<String> = current
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        for host in ["127.0.0.1", "localhost"] {
            if !entries.iter().any(|e| e == host) {
                entries.push(host.to_string());
            }
        }
        env.insert(key.to_string(), entries.join(","));
    }
    env
}

fn cdp_host_port(url: &str) -> Option<(String, u16)> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("ws://"))
        .unwrap_or(url);
    let rest = rest.split('/').next().unwrap_or(rest);
    let mut parts = rest.rsplitn(2, ':');
    let port_part = parts.next().unwrap_or("");
    let host_part = parts.next().unwrap_or("");
    if host_part.is_empty() {
        return None;
    }
    let host = host_part
        .trim_matches(|c| c == '[' || c == ']')
        .to_string();
    let port: u16 = port_part.parse().ok()?;
    if host.is_empty() {
        return None;
    }
    Some((host, port))
}

fn http_get_returns_2xx(host: &str, port: u16, path: &str, timeout: Duration) -> bool {
    let addrs: Vec<_> = match (host, port).to_socket_addrs() {
        Ok(addrs) => addrs.collect(),
        Err(_) => return false,
    };
    for addr in addrs {
        let mut stream = match TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => stream,
            Err(_) => continue,
        };
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        let request = format!("GET {path} HTTP/1.0\r\nHost: {host}\r\nConnection: close\r\n\r\n");
        if stream.write_all(request.as_bytes()).is_err() {
            continue;
        }
        let mut buf = [0u8; 512];
        let mut reply = Vec::new();
        loop {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    reply.extend_from_slice(&buf[..n]);
                    if reply.len() >= 12 {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let status = String::from_utf8_lossy(&reply);
        if let Some(code) = status
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
        {
            if (200..300).contains(&code) {
                return true;
            }
        }
    }
    false
}

/// PARITY: `_cdp_ready` (upstream lines 144-150) via the
/// `is_browser_debug_ready` rule: 2xx from `/json/version` or `/json`.
pub fn cdp_ready(url: &str, timeout: Duration) -> bool {
    let Some((host, port)) = cdp_host_port(url) else {
        return false;
    };
    http_get_returns_2xx(&host, port, "/json/version", timeout)
        || http_get_returns_2xx(&host, port, "/json", timeout)
}

/// PARITY: `_read_log_tail` (upstream lines 153-159).
pub fn read_log_tail(path: &Path) -> String {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => return String::new(),
    };
    let start = bytes.len().saturating_sub(STDERR_TAIL_LIMIT);
    let text = String::from_utf8_lossy(&bytes[start..]);
    text
        .trim()
        .splitlines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .to_string()
}

/// True when `pid` currently exists (`kill(pid, 0)` succeeds or EPERM).
///
/// PARITY: `gateway.status._pid_exists` as used by the reaper (upstream
/// lines 315-317).
pub fn pid_exists(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        let rc = unsafe { libc::kill(pid as i32, 0) };
        if rc == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Best-effort host start time for `pid`.
///
/// PARITY: `ProcessRegistry._safe_host_start_time` (upstream lines 175-180).
/// Linux reads `/proc/<pid>/stat` field 22; elsewhere `None`.
pub fn safe_host_start_time(pid: u32) -> Option<u64> {
    process_start_time(pid)
}

/// PARITY: `gateway.status.get_process_start_time` as used by
/// `_is_lightpanda_process` (upstream line 300).
pub fn process_start_time(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let end = text.rfind(')')?;
        let after = text.get(end + 2..)?;
        after.split_whitespace().nth(19)?.parse::<u64>().ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

fn reap_child(pid: u32) {
    let _ = pid;
    #[cfg(unix)]
    unsafe {
        libc::waitpid(pid as i32, std::ptr::null_mut(), libc::WNOHANG);
    }
}

/// PARITY: `_terminate` (upstream lines 162-172): TERM, 5s grace, KILL.
pub fn terminate_pid(pid: u32) {
    if !pid_exists(pid) {
        reap_child(pid);
        return;
    }
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as i32, libc::SIGTERM);
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if !pid_exists(pid) {
            reap_child(pid);
            return;
        }
        reap_child(pid);
        std::thread::sleep(Duration::from_millis(50));
    }
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
    reap_child(pid);
}

/// PARITY: `_tree_kill` (upstream lines 183-186): verify start time, then
/// terminate the tree; refuses a recycled pid.
pub fn tree_kill(pid: u32, expected_start: Option<u64>) {
    if let Some(expected) = expected_start.filter(|v| *v != 0) {
        match process_start_time(pid) {
            Some(actual) if actual == expected => {}
            _ => return,
        }
    }
    if !pid_exists(pid) {
        return;
    }
    #[cfg(unix)]
    unsafe {
        let pgid = libc::getpgid(pid as i32);
        if pgid > 0 {
            if libc::killpg(pgid, libc::SIGTERM) != 0 {
                libc::kill(pid as i32, libc::SIGTERM);
            }
        } else {
            libc::kill(pid as i32, libc::SIGTERM);
        }
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if !pid_exists(pid) {
            reap_child(pid);
            return;
        }
        reap_child(pid);
        std::thread::sleep(Duration::from_millis(50));
    }
    #[cfg(unix)]
    unsafe {
        let pgid = libc::getpgid(pid as i32);
        if pgid > 0 {
            if libc::killpg(pgid, libc::SIGKILL) != 0 {
                libc::kill(pid as i32, libc::SIGKILL);
            }
        } else {
            libc::kill(pid as i32, libc::SIGKILL);
        }
    }
    reap_child(pid);
}

/// The on-disk record for one session.
///
/// PARITY: `_write_record` payload (upstream lines 189-191).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LightpandaRecord {
    pub pid: u32,
    pub port: u16,
    pub owner_pid: u32,
    pub start_time: Option<u64>,
}

/// PARITY: `_write_record` (upstream lines 189-197), explicit-dir form.
/// Temp + rename so a concurrent sweep never sees a torn file.
pub fn write_record_at(
    state_dir: &Path,
    server: &LightpandaServer,
) -> std::io::Result<PathBuf> {
    let _ = std::fs::create_dir_all(state_dir);
    let path = state_dir.join(format!("{}.json", server.session_name));
    let record = serde_json::json!({
        "pid": server.pid,
        "port": server.port,
        "owner_pid": std::process::id(),
        "start_time": server.start_time,
        "started_at": SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0),
    });
    let text = serde_json::to_string(&record).expect("record serializes");
    hermes_utils::atomic::atomic_write_text(&path, &text, false, None, None, false)?;
    Ok(path)
}

/// Process form of [`write_record_at`].
pub fn write_record(server: &LightpandaServer) {
    let dir = state_dir();
    if let Err(e) = write_record_at(&dir, server) {
        log::debug!(
            "could not write lightpanda record for {}: {e}",
            server.session_name
        );
    }
}

/// PARITY: the `argv` built by `launch_lightpanda` (upstream lines 211-215),
/// pure form so the exact flag order is pinned.
pub fn build_serve_argv(
    binary: &str,
    port: u16,
    http_cache_dir: Option<&Path>,
    block_private_networks: bool,
) -> Vec<String> {
    let mut argv = vec![
        binary.to_string(),
        "serve".to_string(),
        "--host".to_string(),
        "127.0.0.1".to_string(),
        "--port".to_string(),
        port.to_string(),
    ];
    if let Some(dir) = http_cache_dir {
        argv.push(HTTP_CACHE_FLAG.to_string());
        argv.push(dir.to_string_lossy().into_owned());
    }
    if block_private_networks {
        argv.push("--block-private-networks".to_string());
    }
    argv
}

/// PARITY: the Windows branch of `launch_lightpanda` (upstream lines 205-207).
pub fn windows_unsupported_error() -> String {
    "browser.engine is 'lightpanda' but Lightpanda has no Windows build. Set browser.engine to auto (or run Hermes under WSL2).".to_string()
}

/// PARITY: the missing-binary branch of `launch_lightpanda` (upstream
/// lines 208-209).
pub fn missing_binary_error() -> String {
    format!(
        "browser.engine is 'lightpanda' but no lightpanda binary was found on PATH, ~/.lightpanda or ~/.local/bin. {}, or set browser.engine to auto.",
        lightpanda_install_hint()
    )
}

/// PARITY: the early-exit branch of `launch_lightpanda` (upstream line 232).
pub fn early_exit_error(url: &str, tail: &str) -> String {
    early_exit_error_with_code(url, tail, None)
}

/// Exact early-exit message with the observed exit code when known.
pub fn early_exit_error_with_code(url: &str, tail: &str, code: Option<i32>) -> String {
    let suffix = if tail.is_empty() {
        String::new()
    } else {
        format!(": {tail}")
    };
    match code {
        Some(rc) => format!("lightpanda serve exited with code {rc} before {url}/json/version answered{suffix}"),
        None => format!("lightpanda serve exited with code unknown before {url}/json/version answered{suffix}"),
    }
}

/// PARITY: the ready-timeout branch of `launch_lightpanda` (upstream line 239).
pub fn ready_timeout_error(url: &str, tail: &str) -> String {
    let detail = if tail.is_empty() {
        String::new()
    } else {
        format!(" (last stderr line: {tail})")
    };
    format!(
        "lightpanda serve did not expose {url}/json/version within {}s{detail}",
        READY_TIMEOUT_S as u64
    )
}

fn child_exit_code(pid: u32) -> Option<i32> {
    #[cfg(unix)]
    {
        let mut status = 0;
        let rc = unsafe { libc::waitpid(pid as i32, &mut status, libc::WNOHANG) };
        if rc == pid as i32 {
            if libc::WIFEXITED(status) {
                return Some(libc::WEXITSTATUS(status));
            }
            if libc::WIFSIGNALED(status) {
                return Some(128 + libc::WTERMSIG(status));
            }
            return Some(-1);
        }
        None
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        None
    }
}

/// PARITY: `launch_lightpanda` (upstream lines 200-247).
pub fn launch_lightpanda(
    session_name: &str,
    block_private_networks: bool,
) -> Result<LightpandaServer, String> {
    #[cfg(windows)]
    {
        let _ = session_name;
        let _ = block_private_networks;
        return Err(windows_unsupported_error());
    }
    #[cfg(not(windows))]
    {
        let binary = find_lightpanda_binary().ok_or_else(missing_binary_error)?;

        let port = pick_free_loopback_port()
            .map_err(|e| format!("Failed to launch lightpanda serve ({binary}): {e}"))?;
        let cache_supported = binary_supports_http_cache(&binary);
        let cache_dir = if cache_supported {
            Some(http_cache_dir())
        } else {
            None
        };
        let argv = build_serve_argv(&binary, port, cache_dir.as_deref(), block_private_networks);
        let log_path = state_dir().join(format!("{session_name}.log"));
        let log_file = std::fs::File::create(&log_path)
            .map_err(|e| format!("Failed to launch lightpanda serve ({binary}): {e}"))?;

        #[cfg(unix)]
        use std::os::unix::process::CommandExt as _CommandExt;
        let mut command = std::process::Command::new(&argv[0]);
        command.args(&argv[1..]);
        command.stdin(std::process::Stdio::null());
        command.stdout(std::process::Stdio::null());
        command.stderr(std::process::Stdio::from(log_file));
        command.envs(browser_env());
        #[cfg(unix)]
        command.process_group(0);
        let child = command
            .spawn()
            .map_err(|e| format!("Failed to launch lightpanda serve ({binary}): {e}"))?;
        let pid = child.id();
        // The pid outlives the handle; shutdown and reaping go through
        // `terminate_pid` / `waitpid`, matching the upstream Popen path.
        std::mem::forget(child);

        let url = format!("http://127.0.0.1:{port}");
        let deadline = Instant::now() + Duration::from_secs_f64(READY_TIMEOUT_S);
        loop {
            if !pid_exists(pid) {
                let tail = read_log_tail(&log_path);
                let code = child_exit_code(pid);
                return Err(early_exit_error_with_code(&url, &tail, code));
            }
            if cdp_ready(&url, Duration::from_secs_f64(0.2)) {
                break;
            }
            if Instant::now() >= deadline {
                terminate_pid(pid);
                let tail = read_log_tail(&log_path);
                return Err(ready_timeout_error(&url, &tail));
            }
            std::thread::sleep(Duration::from_secs_f64(POLL_INTERVAL_S));
        }

        let server = LightpandaServer {
            session_name: session_name.to_string(),
            port,
            pid,
            log_path: log_path.to_string_lossy().into_owned().into(),
            start_time: safe_host_start_time(pid),
        };
        write_record(&server);
        if let Ok(mut map) = servers_slot().lock() {
            map.insert(session_name.to_string(), server.clone());
        }
        log::info!(
            "Started lightpanda serve (pid {} port {}) for session {}",
            server.pid,
            server.port,
            session_name
        );
        Ok(server)
    }
}

/// PARITY: `get_server` (upstream lines 250-252).
pub fn get_server(session_name: &str) -> Option<LightpandaServer> {
    servers_slot()
        .lock()
        .ok()
        .and_then(|map| map.get(session_name).cloned())
}

/// Seam for [`stop_lightpanda`]: the kill step is injectable so tests can
/// record the exact `(pid, start_time)` without signalling a live pid.
pub fn stop_server_with(
    server: &LightpandaServer,
    kill: &dyn Fn(u32, Option<u64>),
    state_dir: &Path,
) {
    if server.is_alive() {
        kill(server.pid, server.start_time);
        // The tree-kill path owns termination; fall back when the pid is
        // observably still alive (mirrors the upstream try/except).
        if pid_exists(server.pid) {
            terminate_pid(server.pid);
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while pid_exists(server.pid) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        if pid_exists(server.pid) {
            terminate_pid(server.pid);
        }
    }
    let _ = std::fs::remove_file(state_dir.join(format!("{}.json", server.session_name)));
}

/// PARITY: `stop_lightpanda` (upstream lines 255-274).
pub fn stop_lightpanda(session_name: &str) {
    let server = servers_slot()
        .lock()
        .ok()
        .and_then(|mut map| map.remove(session_name));
    if let Some(server) = server {
        stop_server_with(&server, &tree_kill, &state_dir());
        log::debug!("Stopped lightpanda serve for session {session_name}");
    } else {
        let _ = std::fs::remove_file(state_dir().join(format!("{session_name}.json")));
    }
}

/// PARITY: `stop_all_lightpanda` (upstream lines 277-285).
pub fn stop_all_lightpanda() {
    let names: Vec<String> = servers_slot()
        .lock()
        .map(|map| map.keys().cloned().collect())
        .unwrap_or_default();
    for name in names {
        try_stop_lightpanda(&name);
    }
}

fn try_stop_lightpanda(name: &str) {
    // Idempotent; safe from atexit (mirrors upstream per-name try/except).
    stop_lightpanda(name);
}

/// Pure identity check.
///
/// PARITY: `_is_lightpanda_process` (upstream lines 288-303): the name must
/// contain `lightpanda`, the argv must contain `serve` and the port as whole
/// elements, and a recorded start time must match the observed one.
pub fn is_lightpanda_process_parts(
    process_name: &str,
    cmdline: &[String],
    port: u16,
    recorded_start: Option<u64>,
    actual_start: Option<u64>,
) -> bool {
    if !process_name.to_lowercase().contains("lightpanda") {
        return false;
    }
    let port_text = port.to_string();
    if !cmdline.iter().any(|arg| arg == "serve") {
        return false;
    }
    if !cmdline.iter().any(|arg| arg == &port_text) {
        return false;
    }
    if let Some(expected) = recorded_start.filter(|v| *v != 0) {
        return actual_start == Some(expected);
    }
    true
}

#[cfg(target_os = "linux")]
fn linux_process_identity(pid: u32) -> Option<(String, Vec<String>)> {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm"))
        .ok()?
        .trim()
        .to_string();
    let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let args: Vec<String> = raw
        .split(|b| *b == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect();
    Some((name, args))
}

/// PARITY: `_is_lightpanda_process` (upstream lines 288-303), process form.
pub fn is_lightpanda_process(pid: u32, port: u16, start_time: Option<u64>) -> bool {
    #[cfg(target_os = "linux")]
    {
        if pid == 0 {
            return false;
        }
        let Some((name, cmdline)) = linux_process_identity(pid) else {
            return false;
        };
        let actual = process_start_time(pid);
        is_lightpanda_process_parts(&name, &cmdline, port, start_time, actual)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (pid, port, start_time);
        false
    }
}

/// Reaper inputs; the production [`reap_orphaned_lightpanda`] wires the real
/// process probes, tests script the answers (mirrors upstream monkeypatching).
pub struct ReapProbes<'a> {
    pub own_pid: u32,
    pub is_tracked: &'a dyn Fn(&str) -> bool,
    pub pid_exists: &'a dyn Fn(u32) -> bool,
    pub is_lightpanda: &'a dyn Fn(u32, u16, Option<u64>) -> bool,
    pub kill: &'a dyn Fn(u32, Option<u64>),
}

/// PARITY: `reap_orphaned_lightpanda` (upstream lines 306-345), explicit-dir
/// form. Returns the reaped count; never touches a live owner and never
/// signals an unverified pid.
pub fn reap_orphaned_at(state_dir: &Path, probes: &ReapProbes<'_>) -> usize {
    let mut reaped = 0;
    let mut records: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(state_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                records.push(path);
            }
        }
    }
    records.sort();
    for record_path in records {
        let session_name = record_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let text = match std::fs::read_to_string(&record_path) {
            Ok(text) => text,
            Err(_) => {
                let _ = std::fs::remove_file(&record_path);
                continue;
            }
        };
        // Strip a UTF-8 BOM like Python's utf-8-sig (upstream line 323).
        let value: serde_json::Value =
            match serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)) {
                Ok(value) => value,
                Err(_) => {
                    let _ = std::fs::remove_file(&record_path);
                    continue;
                }
            };
        if !value.is_object() {
            let _ = std::fs::remove_file(&record_path);
            continue;
        }
        let owner_pid = value
            .get("owner_pid")
            .and_then(serde_json::Value::as_u64)
            .map(|v| v as u32);
        if owner_pid == Some(probes.own_pid) {
            if (probes.is_tracked)(&session_name) {
                continue;
            }
        } else if let Some(owner) = owner_pid {
            if (probes.pid_exists)(owner) {
                continue;
            }
        }
        let pid = value
            .get("pid")
            .and_then(serde_json::Value::as_u64)
            .map(|v| v as u32);
        let port = value
            .get("port")
            .and_then(serde_json::Value::as_u64)
            .map(|v| v as u16);
        let start_time = value
            .get("start_time")
            .and_then(serde_json::Value::as_u64);
        if let (Some(pid), Some(port)) = (pid, port) {
            if (probes.is_lightpanda)(pid, port, start_time) {
                (probes.kill)(pid, start_time);
                reaped += 1;
                log::info!("Reaped orphaned lightpanda serve pid {pid} (session {session_name})");
            }
        }
        let _ = std::fs::remove_file(&record_path);
    }
    reaped
}

/// PARITY: `reap_orphaned_lightpanda` (upstream lines 306-345), process form.
pub fn reap_orphaned_lightpanda() -> usize {
    let dir = state_dir();
    let own = std::process::id();
    let probes = ReapProbes {
        own_pid: own,
        is_tracked: &|name: &str| {
            servers_slot()
                .lock()
                .map(|map| map.contains_key(name))
                .unwrap_or(false)
        },
        pid_exists: &pid_exists,
        is_lightpanda: &is_lightpanda_process,
        kill: &tree_kill,
    };
    reap_orphaned_at(&dir, &probes)
}

/// True when the configured engine name selects Lightpanda.
///
/// PARITY: `using_lightpanda_engine` (upstream lines 348-351); the caller
/// (session-cloud port) supplies `get_browser_engine()`.
pub fn using_lightpanda_engine(engine: &str) -> bool {
    engine == "lightpanda"
}

/// Inputs shadowing `browser.engine: lightpanda`, in upstream precedence.
///
/// PARITY: `lightpanda_engine_status` (upstream lines 354-379).
pub struct EngineGate {
    /// `get_browser_engine() == "lightpanda"`.
    pub engine_is_lightpanda: bool,
    /// `get_cdp_override_raw()`; non-empty shadows Lightpanda.
    pub cdp_override: String,
    /// `use_real_profile()`.
    pub use_real_profile: bool,
    /// `get_cloud_provider()` display name (`None` also covers the unknown
    /// explicit-provider `ValueError`: `browser_exec` reports it on use).
    pub cloud_provider: Option<String>,
    /// `is_legacy_browser_use_cloud_config(_read_browser_cfg())`.
    pub legacy_browser_use_cloud: bool,
}

/// PARITY: `lightpanda_engine_status` (upstream lines 354-379).
pub fn lightpanda_engine_status(gate: &EngineGate) -> (bool, String) {
    if !gate.engine_is_lightpanda {
        return (false, String::new());
    }
    if !gate.cdp_override.is_empty() {
        return (
            false,
            "a CDP override is active (/browser connect or browser.cdp_url)".to_string(),
        );
    }
    if gate.use_real_profile {
        return (
            false,
            "browser.use_real_profile is on (Lightpanda cannot load a Chromium profile)".to_string(),
        );
    }
    if let Some(name) = gate.cloud_provider.as_deref() {
        return (
            false,
            format!(
                "cloud provider {name} is selected (browser.cloud_provider, or auto-detected from credentials)"
            ),
        );
    }
    if gate.legacy_browser_use_cloud {
        return (
            false,
            "Browser Use cloud (BROWSER_USE_API_KEY) is selected".to_string(),
        );
    }
    (
        true,
        "Hermes spawns `lightpanda serve` per browser session".to_string(),
    )
}
