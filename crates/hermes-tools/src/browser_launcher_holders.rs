//! Cross-process holders of a shared-profile Chromium.
//!
//! PARITY: `browser/launcher_holders.py` @ a6d60ed (211 LOC, whole module).
//! A persistent profile has ONE Chromium; every other Hermes process attaches
//! to it. Each attacher leaves a lease beside the launch record in the
//! profile's private state dir. The process holding the record stops the
//! browser on exit only when no other live Hermes process holds a lease;
//! otherwise it hands the record to one of them. A crashed holder is dropped
//! once its pid and start time no longer match, never on the pid alone.
//!
//! A pid means something only inside the PID namespace and boot that wrote
//! it: every record, lease and throwaway-dir name carries the writer's
//! [`ns_identity`]; one from another namespace or boot, or one lacking it, is
//! never judged dead. A lease is keyed by the record of the browser it holds,
//! whichever namespace wrote that record; only its holder part carries the
//! lease writer's tag. Every decision runs under the records dir's lock.
//!
//! Seams the module late-imports from `browser.launcher` (`_pid_alive` /
//! `_start_time`, the patched seams in upstream tests) are a [`PidProbe`]
//! supplied by the caller; [`RealPidProbe`] is the production probe. The
//! `ns_identity` monkeypatch seam is the explicit `*_with` variants plus
//! [`HolderScope`]: tests script the namespace instead of patching a global.
//!
//! DIVERGENCES:
//! - `records_lock` on non-Unix hosts takes no advisory lock (same rule as
//!   `process_registry_checkpoint::lock_file`); the Windows `msvcrt.locking`
//!   path is mapped to [`nt_lock_failure`] (fully pinned) instead of a live
//!   handle. Unix uses `flock` on `<records>/.holders.lock`.
//! - JSON is written with `atomic_json_write` indent 0 (newlines, no spaces);
//!   upstream `indent=None` writes one compact line. Parsed content is
//!   identical; only whitespace differs. Reads accept either form (plus BOM).
//! - `process_start_time` on non-Linux returns `None` (no `/proc`); upstream
//!   falls back to psutil there. A `None` start time still counts as alive
//!   when the pid is alive, exactly as upstream `process_alive` treats it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use hermes_utils::atomic::atomic_json_write;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Lock file name inside the records dir (upstream `_LOCK_NAME`).
pub const LOCK_NAME: &str = ".holders.lock";

/// Windows contention window (upstream `_NT_LOCK_TIMEOUT_S`).
pub const NT_LOCK_TIMEOUT_S: f64 = 30.0;

/// The browser one holder lease refers to (upstream `browser` arg of
/// `write_lease`: its `pid`, `start_time`, and `user_data_dir`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseBrowser {
    pub pid: i64,
    pub start_time: Option<i64>,
    pub user_data_dir: String,
}

/// The two `browser.launcher` seams (`_pid_alive` / `_start_time`).
/// Implement with the real process table; tests script the answers.
pub trait PidProbe {
    fn pid_alive(&self, pid: i64) -> bool;
    fn start_time(&self, pid: i64) -> Option<i64>;
}

/// Production [`PidProbe`]: `kill(pid, 0)` liveness plus the Linux
/// `/proc/<pid>/stat` start-time field (field 22). Non-Linux hosts have no
/// stable start time and report `None`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealPidProbe;

impl PidProbe for RealPidProbe {
    fn pid_alive(&self, pid: i64) -> bool {
        pid_alive_os(pid as i32)
    }

    fn start_time(&self, pid: i64) -> Option<i64> {
        process_start_time_os(pid as i32)
    }
}

fn pid_alive_os(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    #[cfg(unix)]
    {
        // SAFETY: kill with sig 0 performs error checking only.
        let rc = unsafe { libc::kill(pid, 0) };
        if rc == 0 {
            return true;
        }
        let err = io::Error::last_os_error().raw_os_error();
        return err == Some(libc::EPERM as i32);
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

fn process_start_time_os(pid: i32) -> Option<i64> {
    #[cfg(target_os = "linux")]
    {
        let raw = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let after = raw.rfind(')')?;
        let fields: Vec<&str> = raw[after + 1..].split_whitespace().collect();
        // Field 22 overall; fields after `(comm)` start at field 3.
        fields.get(19)?.parse::<i64>().ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

/// Explicit scope for the holder decisions: scripted probe, current pid, and
/// namespace identity (upstream monkeypatches `holders.ns_identity`).
pub struct HolderScope<'a> {
    pub probe: &'a dyn PidProbe,
    pub current_pid: i64,
    pub ns: Option<String>,
}

impl<'a> HolderScope<'a> {
    /// The real scope for this process.
    pub fn here(probe: &'a dyn PidProbe) -> Self {
        Self {
            probe,
            current_pid: std::process::id() as i64,
            ns: ns_identity(),
        }
    }
}

fn cached_identity() -> &'static Option<String> {
    static CACHE: OnceLock<Option<String>> = OnceLock::new();
    CACHE.get_or_init(read_ns_identity)
}

fn read_ns_identity() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let ino = fs::metadata("/proc/self/ns/pid").ok()?.ino();
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
        Some(format!("{}:{}", ino, boot.trim()))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// This process's PID namespace and boot (upstream `ns_identity`, cached).
pub fn ns_identity() -> Option<String> {
    cached_identity().clone()
}

/// Name suffix of this namespace's records, leases and throwaway dirs
/// (upstream `ns_tag`).
pub fn ns_tag() -> String {
    ns_tag_for(ns_identity().as_deref())
}

/// Pure core of [`ns_tag`]: the suffix for an explicit identity.
pub fn ns_tag_for(identity: Option<&str>) -> String {
    match identity {
        None => String::new(),
        Some(id) => {
            let digest = Sha256::digest(id.as_bytes());
            let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
            format!("-n{}", &hex[..12])
        }
    }
}

/// A record or lease written in this PID namespace and boot (upstream
/// `same_namespace`).
pub fn same_namespace(data: &Value) -> bool {
    same_namespace_with(data, ns_identity().as_deref())
}

/// Pure core of [`same_namespace`].
pub fn same_namespace_with(data: &Value, ns: Option<&str>) -> bool {
    match (data.get("ns").and_then(Value::as_str), ns) {
        (Some(a), Some(b)) => a == b,
        (None, None) => true,
        _ => false,
    }
}

/// This process wrote the record or lease named by `pid_field` (upstream
/// `held_here`).
pub fn held_here(data: &Value, pid_field: &str) -> bool {
    held_here_with(
        data,
        pid_field,
        std::process::id() as i64,
        ns_identity().as_deref(),
    )
}

/// Pure core of [`held_here`].
pub fn held_here_with(data: &Value, pid_field: &str, current_pid: i64, ns: Option<&str>) -> bool {
    data.get(pid_field).and_then(Value::as_i64) == Some(current_pid)
        && same_namespace_with(data, ns)
}

/// What a failed `msvcrt.locking` attempt means (upstream `nt_lock_failure`):
/// retry while the lock is contended and time is left, else the error text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NtLockDecision {
    /// The lock is held and time is left: retry.
    Retry,
    /// A real error: raise it unchanged (carries the errno).
    Raise(i32),
    /// Contended past the deadline: raise `TimeoutError` naming `records`.
    Timeout(String),
}

/// Pure core of upstream `nt_lock_failure` over a raw errno.
pub fn nt_lock_failure(code: i32, records: &Path, expired: bool) -> NtLockDecision {
    if !is_nt_lock_contended(code) {
        return NtLockDecision::Raise(code);
    }
    if expired {
        NtLockDecision::Timeout(format!(
            "browser launcher state {} stayed locked for {:.0} s",
            records.display(),
            NT_LOCK_TIMEOUT_S
        ))
    } else {
        NtLockDecision::Retry
    }
}

/// Upstream `_NT_LOCK_CONTENDED`: EACCES / EDEADLK / EDEADLOCK.
#[cfg(unix)]
pub fn is_nt_lock_contended(code: i32) -> bool {
    code == libc::EACCES as i32 || code == libc::EDEADLK as i32
}

/// Upstream `_NT_LOCK_CONTENDED` on Windows (`msvcrt.locking` reports a held
/// lock as EACCES/EDEADLOCK): MSVC `errno.h` values, EDEADLK == EDEADLOCK.
#[cfg(not(unix))]
pub fn is_nt_lock_contended(code: i32) -> bool {
    code == 13 || code == 36
}

/// Exclusive cross-process lock on `records` (upstream `records_lock`).
/// Yields `Some` guard when held (always `Some` when `blocking`); `None`
/// when a non-blocking attempt finds the lock held. Never nest: two locks on
/// one file in one process are two open descriptions, and the second would
/// wait forever.
pub struct RecordsLock {
    _file: fs::File,
}

impl RecordsLock {
    /// Acquire the lock (blocking or not). Creates `records` and the lock
    /// file (mode 0600) like upstream `os.open(..., O_CREAT, 0o600)`.
    pub fn acquire(records: &Path, blocking: bool) -> io::Result<Option<RecordsLock>> {
        fs::create_dir_all(records)?;
        let lock_path = records.join(LOCK_NAME);
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            // SAFETY: the file owns a valid descriptor until the guard drops.
            let flag = if blocking { libc::LOCK_EX } else { libc::LOCK_EX | libc::LOCK_NB };
            if unsafe { libc::flock(file.as_raw_fd(), flag) } != 0 {
                let err = io::Error::last_os_error();
                if !blocking
                    && matches!(
                        err.raw_os_error(),
                        Some(code) if code == libc::EWOULDBLOCK as i32
                    )
                {
                    return Ok(None);
                }
                return Err(err);
            }
        }
        set_lock_mode(&lock_path);
        Ok(Some(RecordsLock { _file: file }))
    }
}

impl Drop for RecordsLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            // SAFETY: the file owns a valid descriptor until this guard drops.
            unsafe {
                libc::flock(self._file.as_raw_fd(), libc::LOCK_UN);
            }
        }
    }
}

#[cfg(unix)]
fn set_lock_mode(lock_path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(lock_path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn set_lock_mode(_lock_path: &Path) {}

/// Acquire the records lock (upstream `records_lock` context manager).
/// Returns `Some` guard when held (always `Some` when `blocking`); `None`
/// when a non-blocking attempt finds the lock held.
pub fn records_lock(records: &Path, blocking: bool) -> io::Result<Option<RecordsLock>> {
    RecordsLock::acquire(records, blocking)
}

/// Lease path for `holder_pid` on `record` (upstream `_lease_path`).
pub fn lease_path(record: &Path, holder_pid: i64) -> PathBuf {
    lease_path_for(record, holder_pid, &ns_tag())
}

/// Pure core of [`lease_path`].
pub fn lease_path_for(record: &Path, holder_pid: i64, tag: &str) -> PathBuf {
    let stem = record
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    record.with_file_name(format!("{stem}@{holder_pid}{tag}.lease"))
}

/// Load a record or lease dict; delete and return `None` when the file is
/// missing, unreadable, not UTF-8, not JSON, or not a dict (upstream `_load`).
pub fn load_json_dict(path: &Path) -> Option<Value> {
    let raw = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => {
            let _ = fs::remove_file(path);
            return None;
        }
    };
    let text = match String::from_utf8(raw) {
        Ok(text) => text,
        Err(_) => {
            let _ = fs::remove_file(path);
            return None;
        }
    };
    let body = text.strip_prefix('\u{feff}').unwrap_or(&text);
    match serde_json::from_str::<Value>(body) {
        Ok(Value::Object(_)) => serde_json::from_str(body).ok(),
        _ => {
            let _ = fs::remove_file(path);
            None
        }
    }
}

/// `pid` is still the process that wrote a record or lease (upstream
/// `process_alive`): alive, and with the recorded start time (a recycled pid
/// has another one). A `None` start time needs liveness only.
pub fn process_alive(pid: &Value, start_time: &Value, probe: &dyn PidProbe) -> bool {
    let Some(pid) = pid.as_i64() else {
        return false;
    };
    if !probe.pid_alive(pid) {
        return false;
    }
    match start_time.as_i64() {
        None => true,
        Some(recorded) => probe.start_time(pid) == Some(recorded),
    }
}

/// This process holds `browser` (caller holds the records lock; upstream
/// `write_lease`).
pub fn write_lease(record: &Path, browser: &LeaseBrowser, probe: &dyn PidProbe) -> io::Result<()> {
    let me = std::process::id() as i64;
    write_lease_as(
        record,
        browser,
        me,
        probe.start_time(me),
        ns_identity().as_deref(),
    )
}

/// Pure core of [`write_lease`] with an explicit holder identity.
pub fn write_lease_as(
    record: &Path,
    browser: &LeaseBrowser,
    holder_pid: i64,
    holder_start_time: Option<i64>,
    ns: Option<&str>,
) -> io::Result<()> {
    let data = serde_json::json!({
        "holder_pid": holder_pid,
        "holder_start_time": holder_start_time,
        "pid": browser.pid,
        "start_time": browser.start_time,
        "user_data_dir": browser.user_data_dir,
        "ns": ns,
    });
    atomic_json_write(
        &lease_path_for(record, holder_pid, &ns_tag_for(ns)),
        &data,
        0,
        None,
        false,
    )
}

/// Drop this process's lease on `record` (upstream `drop_lease`).
pub fn drop_lease(record: &Path) {
    let _ = fs::remove_file(lease_path(record, std::process::id() as i64));
}

/// Pure core of [`drop_lease`].
pub fn drop_lease_as(record: &Path, holder_pid: i64, ns: Option<&str>) {
    let _ = fs::remove_file(lease_path_for(record, holder_pid, &ns_tag_for(ns)));
}

/// Proven gone: written in this namespace and boot, and its pid + start time
/// no longer match (upstream `_holder_gone`).
pub fn holder_gone(lease: &Value, probe: &dyn PidProbe) -> bool {
    holder_gone_with(lease, ns_identity().as_deref(), probe)
}

/// Pure core of [`holder_gone`].
pub fn holder_gone_with(lease: &Value, ns: Option<&str>, probe: &dyn PidProbe) -> bool {
    same_namespace_with(lease, ns)
        && !process_alive(
            lease.get("holder_pid").unwrap_or(&Value::Null),
            lease.get("holder_start_time").unwrap_or(&Value::Null),
            probe,
        )
}

fn lease_sort_key(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Leases of OTHER live processes on the browser `record` names (caller holds
/// the records lock; upstream `other_live_holders`). A lease of a dead
/// holder, or one naming an earlier browser on the same pid (another start
/// time, from whichever namespace knew it), is removed; one from another
/// namespace counts as live.
pub fn other_live_holders(
    record: &Path,
    browser_start_time: &Value,
    scope: &HolderScope<'_>,
) -> Vec<Value> {
    let Some(parent) = record.parent() else {
        return Vec::new();
    };
    let stem = record
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let prefix = format!("{stem}@");
    let mut paths: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(parent) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.starts_with(&prefix) && name.ends_with(".lease") {
                paths.push(path);
            }
        }
    }
    paths.sort_by_key(lease_sort_key);
    let mut holders = Vec::new();
    for path in paths {
        let Some(lease) = load_json_dict(&path) else {
            continue;
        };
        if held_here_with(&lease, "holder_pid", scope.current_pid, scope.ns.as_deref()) {
            continue;
        }
        let other_launch = lease.get("start_time") != Some(browser_start_time)
            && (same_namespace_with(&lease, scope.ns.as_deref())
                || !lease.get("start_time").unwrap_or(&Value::Null).is_null());
        if other_launch || holder_gone_with(&lease, scope.ns.as_deref(), scope.probe) {
            let _ = fs::remove_file(&path);
            continue;
        }
        holders.push(lease);
    }
    holders
}

/// Leases whose holder is gone (caller holds the records lock; upstream
/// `drop_dead_leases`).
pub fn drop_dead_leases(records: &Path, scope: &HolderScope<'_>) {
    if let Ok(entries) = fs::read_dir(records) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("lease") {
                continue;
            }
            if let Some(lease) = load_json_dict(&path) {
                if holder_gone_with(&lease, scope.ns.as_deref(), scope.probe) {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
}

/// The live holder a record can be handed to (upstream `successor`): one in
/// this namespace (a pid from another one names nobody here).
pub fn successor(holders: &[Value]) -> Option<Value> {
    successor_with(holders, ns_identity().as_deref())
}

/// Pure core of [`successor`].
pub fn successor_with(holders: &[Value], ns: Option<&str>) -> Option<Value> {
    holders
        .iter()
        .find(|h| same_namespace_with(h, ns))
        .cloned()
}

/// Make `holder` the record's owner (upstream `hand_over`).
pub fn hand_over(record: &Path, data: &Value, holder: &Value) -> io::Result<()> {
    let mut merged = match data {
        Value::Object(map) => map.clone(),
        _ => serde_json::Map::new(),
    };
    if let Some(pid) = holder.get("holder_pid") {
        merged.insert("owner_pid".to_string(), pid.clone());
    }
    merged.insert(
        "owner_start_time".to_string(),
        holder
            .get("holder_start_time")
            .cloned()
            .unwrap_or(Value::Null),
    );
    atomic_json_write(record, &Value::Object(merged), 0, None, false)?;
    log::info!(
        "browser: Chromium pid {} is still used by Hermes pid {}; handed it over instead of stopping it",
        data.get("pid")
            .and_then(Value::as_i64)
            .map(|p| p.to_string())
            .unwrap_or_else(|| "?".to_string()),
        holder
            .get("holder_pid")
            .and_then(Value::as_i64)
            .map(|p| p.to_string())
            .unwrap_or_else(|| "?".to_string()),
    );
    Ok(())
}
