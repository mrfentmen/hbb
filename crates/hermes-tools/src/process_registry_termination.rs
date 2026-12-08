//! Process-tree termination and post-kill survivor verification.
//!
//! PARITY: `terminal_backends/process_registry_termination.py` @ a6d60ed
//! (191 LOC): `ProcessTerminationMixin._terminate_host_pid`,
//! `_proc_alive`, `_live_descendants`, `_post_kill_survivors`, and
//! `_probe_survivors`.
//!
//! DOCUMENTED DIVERGENCES (RULES §2):
//! - The Python subclass hooks (`_host_pid_is_ours`, `_is_host_pid_alive`,
//!   `_detached_host_fate`, `_daemon_term_grace_seconds`,
//!   `_safe_host_start_time`) become the `TerminationHost` trait.
//!   `DefaultHost` supplies the real OS behavior.
//! - `ProcessSession` becomes `SessionSnapshot`, holding only the fields
//!   this module reads. `pty.isalive()` is computed by the caller and passed
//!   as `pty_alive`; `process.poll()` is passed as `process.running`.
//! - psutil is replaced by `libc::kill(pid, 0)` plus `/proc` state on Linux.
//!   Off Linux a zombie cannot be distinguished from a live PID without
//!   psutil; it counts as alive, which is fail-closed for survivor checks.
//!   Descendants come from `/proc` (Linux) or `ps -axo pid=,ppid=` (macOS),
//!   with argv only — never a shell string.
//! - Kernel start time is `/proc/<pid>/stat` field 22 on Linux. Elsewhere it
//!   is unavailable, so `host_pid_is_ours` degrades to a liveness check, the
//!   same fallback upstream uses when the baseline cannot be read.
//! - Windows keeps the upstream `taskkill /PID N /T /F` branch; descendant
//!   enumeration is delegated to taskkill there.

use std::collections::HashSet;
#[cfg(any(target_os = "macos", windows))]
use std::process::Command;
use std::time::{Duration, Instant};

/// Upstream `terminal.daemon_term_grace_seconds` default (`config_defaults.py:305`).
pub const DEFAULT_DAEMON_TERM_GRACE_SECONDS: f64 = 2.0;
/// Upstream `_KILL_SETTLE_SECONDS` — time for SIGKILL delivery and reaping.
pub const KILL_SETTLE_SECONDS: f64 = 1.0;
/// The default settle window for `post_kill_survivors`.
pub const DEFAULT_KILL_SETTLE: Duration = Duration::from_secs(1);

const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// PARITY: `_detached_host_fate` string results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostFate {
    /// Alive and still ours (no baseline, or baseline matches).
    Running,
    /// Alive but the PID belongs to someone else; never signal it.
    Reused,
    /// Not alive.
    Gone,
}

/// PARITY: `ProcessSession.pid_scope` values read by `_probe_survivors`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PidScope {
    Host,
    Env,
}

/// The process handle fields `_probe_survivors` reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessSnapshot {
    pub pid: u32,
    /// `true` when upstream `process.poll()` would return `None`.
    pub running: bool,
}

/// The session fields `_probe_survivors` and `_post_kill_survivors` read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionSnapshot {
    pub pid: u32,
    pub pid_scope: PidScope,
    pub host_start_time: Option<u64>,
    pub process: Option<ProcessSnapshot>,
    pub pty_alive: bool,
}

/// Supplies the host lookups the Python mixin expects from its subclass.
/// `DefaultHost` talks to the real OS; tests can implement it with leases.
pub trait TerminationHost {
    /// PARITY: `_daemon_term_grace_seconds` — a negative config value is
    /// floored at zero, meaning SIGTERM only, no escalation.
    fn daemon_term_grace_seconds(&self) -> f64 {
        DEFAULT_DAEMON_TERM_GRACE_SECONDS.max(0.0)
    }

    /// PARITY: `_is_host_pid_alive` — zombies report dead.
    fn is_host_pid_alive(&self, pid: u32) -> bool {
        proc_alive(pid)
    }

    /// PARITY: `_safe_host_start_time` — `None` when the kernel value is
    /// unavailable (any non-Linux host here).
    fn process_start_time(&self, pid: u32) -> Option<u64> {
        process_start_time(pid)
    }

    /// PARITY: `_host_pid_is_ours` — a recycled PID is never ours.
    fn host_pid_is_ours(&self, pid: u32, expected_start: Option<u64>) -> bool {
        self.is_host_pid_alive(pid)
            && (expected_start.is_none() || self.process_start_time(pid) == expected_start)
    }

    /// PARITY: `_detached_host_fate`.
    fn detached_host_fate(&self, pid: u32, expected_start: Option<u64>) -> HostFate {
        if self.host_pid_is_ours(pid, expected_start) {
            return HostFate::Running;
        }
        if pid == 0 || !self.is_host_pid_alive(pid) {
            return HostFate::Gone;
        }
        let Some(start) = expected_start else {
            return HostFate::Running;
        };
        match self.process_start_time(pid) {
            Some(current) if current != start => HostFate::Reused,
            // Unknowable start time degrades to "running" — fail closed.
            _ => HostFate::Running,
        }
    }

    /// PARITY: `parent.children(recursive=True)` at kill time and
    /// `_live_descendants` at verification time.
    fn live_descendants(&self, pid: u32) -> Vec<u32> {
        live_descendants(pid)
    }
}

/// Real OS-backed host hooks.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultHost;

impl TerminationHost for DefaultHost {}

/// Convert a configured grace (seconds) to a duration, clamping negative,
/// infinite, and NaN values to zero as upstream does.
pub fn grace_duration(seconds: f64) -> Duration {
    if !seconds.is_finite() || seconds <= 0.0 {
        Duration::ZERO
    } else {
        Duration::from_secs_f64(seconds)
    }
}

/// PARITY: `_proc_alive` — running and not a zombie (already dead, just
/// unreaped). A PID of zero is never ours.
pub fn proc_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    if matches!(proc_state(pid), Some('Z') | Some('X')) {
        return false;
    }
    #[cfg(unix)]
    {
        unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
    }
    #[cfg(windows)]
    {
        let pid_text = pid.to_string();
        let filter = format!("PID eq {pid}");
        let Ok(output) = Command::new("tasklist")
            .args(["/FI", filter.as_str(), "/NH"])
            .stdin(std::process::Stdio::null())
            .output()
        else {
            return false;
        };
        let text = String::from_utf8_lossy(&output.stdout);
        text.lines()
            .any(|line| line.split_whitespace().next() == Some(pid_text.as_str()))
    }
}

/// Kernel start ticks of a host PID (field 22 of `/proc/<pid>/stat`), or
/// `None` off Linux and on any read/parse failure.
pub fn process_start_time(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let raw = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
        let after_comm = raw.rsplit(|b| *b == b')').next()?;
        let text = std::str::from_utf8(after_comm).ok()?;
        text.split_whitespace().nth(19)?.parse().ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

/// PARITY: `ProcessTerminationMixin._live_descendants` — PIDs of living,
/// non-zombie descendants of a host PID, best effort.
pub fn live_descendants(pid: u32) -> Vec<u32> {
    #[cfg(target_os = "linux")]
    let pairs = {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(child) = name.parse::<u32>() else {
                continue;
            };
            if let Some(parent) = proc_ppid(child) {
                pairs.push((child, parent));
            }
        }
        pairs
    };

    #[cfg(target_os = "macos")]
    let pairs = {
        let Ok(output) = Command::new("ps").args(["-axo", "pid=,ppid="]).output() else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&output.stdout);
        text.lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let child = fields.next()?.parse::<u32>().ok()?;
                let parent = fields.next()?.parse::<u32>().ok()?;
                Some((child, parent))
            })
            .collect::<Vec<(u32, u32)>>()
    };

    #[cfg(windows)]
    let pairs: Vec<(u32, u32)> = Vec::new(); // taskkill /T owns the tree here.

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let pairs: Vec<(u32, u32)> = Vec::new();

    let mut descendants = Vec::new();
    let mut frontier = vec![pid];
    let mut seen: HashSet<u32> = HashSet::from([pid]);
    while let Some(parent) = frontier.pop() {
        for (child, ppid) in &pairs {
            if *ppid == parent && seen.insert(*child) {
                descendants.push(*child);
                frontier.push(*child);
            }
        }
    }
    descendants.retain(|p| proc_alive(*p));
    descendants
}

#[cfg(target_os = "linux")]
fn proc_state(pid: u32) -> Option<char> {
    let raw = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    let after_comm = raw.rsplit(|b| *b == b')').next()?;
    let text = std::str::from_utf8(after_comm).ok()?;
    text.split_whitespace().next()?.chars().next()
}

#[cfg(not(target_os = "linux"))]
fn proc_state(_pid: u32) -> Option<char> {
    None
}

#[cfg(target_os = "linux")]
fn proc_ppid(pid: u32) -> Option<u32> {
    let raw = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    let after_comm = raw.rsplit(|b| *b == b')').next()?;
    let text = std::str::from_utf8(after_comm).ok()?;
    text.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(unix)]
fn send_signal(pid: u32, signal: libc::c_int) -> bool {
    unsafe { libc::kill(pid as libc::pid_t, signal) == 0 }
}

#[cfg(windows)]
fn send_signal(pid: u32, _signal: libc::c_int) -> bool {
    let pid_text = pid.to_string();
    Command::new("taskkill")
        .args(["/PID", pid_text.as_str(), "/T", "/F"])
        .stdin(std::process::Stdio::null())
        .output()
        .is_ok()
}

/// Wait for all targets to become non-alive within the grace window.
fn wait_for_exit(targets: &[u32], grace: Duration) {
    if grace.is_zero() {
        return;
    }
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline && targets.iter().any(|pid| proc_alive(*pid)) {
        std::thread::sleep(POLL_INTERVAL);
    }
}

/// PARITY: `_terminate_host_pid` — snapshot descendants before signalling,
/// SIGTERM the parent first so it can reap its own children, then SIGTERM
/// survivors, then SIGKILL everything still alive after a second grace window.
/// A recycled PID is never signalled.
pub fn terminate_host_pid(host: &dyn TerminationHost, pid: u32, expected_start: Option<u64>) {
    if expected_start.is_some() && !host.host_pid_is_ours(pid, expected_start) {
        log::warn!(
            "Refusing to terminate host pid {pid}: start-time mismatch — \
             PID was recycled onto an unrelated process."
        );
        return;
    }

    if cfg!(windows) {
        let _ = send_signal(pid, 0);
        return;
    }

    if !proc_alive(pid) {
        return;
    }
    // Snapshot before signalling: once the parent exits, its children can no
    // longer be found reliably if the parent did not reap them.
    let descendants = host.live_descendants(pid);
    let signalled = send_signal(pid, libc::SIGTERM);
    if !signalled && !proc_alive(pid) {
        return;
    }

    let grace = grace_duration(host.daemon_term_grace_seconds());
    wait_for_exit(&[pid], grace);

    // Preserve descendants during the parent's shutdown window; only those
    // still alive after it are asked to terminate themselves.
    let remaining: Vec<u32> = if grace.is_zero() {
        descendants
    } else {
        descendants.into_iter().filter(|pid| proc_alive(*pid)).collect()
    };
    for descendant in &remaining {
        let _ = send_signal(*descendant, libc::SIGTERM);
    }
    if grace.is_zero() {
        return;
    }

    let mut targets = Vec::with_capacity(remaining.len() + 1);
    targets.push(pid);
    targets.extend(remaining);
    wait_for_exit(&targets, grace);

    // A parent that ignored SIGTERM may have spawned children after the first
    // snapshot. Re-snapshot while it is alive; after SIGKILL they reparent.
    if proc_alive(pid) {
        let known: HashSet<u32> = targets.iter().copied().collect();
        for descendant in host.live_descendants(pid) {
            if !known.contains(&descendant) {
                targets.push(descendant);
            }
        }
    }

    // Re-probe every target: psutil.wait_procs' gone/alive partition reaps and
    // mis-partitions across zombie transitions in a parent/child tree.
    let grace_seconds = host.daemon_term_grace_seconds();
    for target in targets {
        if proc_alive(target) && send_signal(target, libc::SIGKILL) {
            log::info!(
                "Escalated to SIGKILL for pid {target} (ignored SIGTERM within \
                 {grace_seconds:.1}s grace)"
            );
        }
    }
}

/// PARITY: `_post_kill_survivors` — re-probe until the tree is gone or the
/// settle deadline passes, so asynchronous SIGKILL delivery is not mistaken
/// for an incomplete kill.
pub fn post_kill_survivors(
    host: &dyn TerminationHost,
    session: &SessionSnapshot,
    settle: Duration,
) -> Vec<u32> {
    let deadline = Instant::now() + settle;
    loop {
        let survivors = probe_survivors(host, session);
        if survivors.is_empty() || Instant::now() >= deadline {
            return survivors;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

/// PARITY: `_probe_survivors` — host PIDs still alive after a kill.
/// Fail closed: an unverifiable host-scope root counts as a survivor, while
/// env-scope sessions have no host tree and report none.
pub fn probe_survivors(host: &dyn TerminationHost, session: &SessionSnapshot) -> Vec<u32> {
    let mut survivors: Vec<u32> = Vec::new();

    if let Some(process) = session.process {
        if process.running {
            let root = if process.pid == 0 { session.pid } else { process.pid };
            if root != 0 {
                survivors.push(root);
            }
        }
    }
    if session.pty_alive && session.pid != 0 && !survivors.contains(&session.pid) {
        survivors.push(session.pid);
    }

    if session.pid_scope == PidScope::Host
        && session.pid != 0
        && host.detached_host_fate(session.pid, session.host_start_time) == HostFate::Running
    {
        if !survivors.contains(&session.pid) {
            survivors.push(session.pid);
        }
        for pid in host.live_descendants(session.pid) {
            if pid != 0 && !survivors.contains(&pid) {
                survivors.push(pid);
            }
        }
    }

    survivors
}
