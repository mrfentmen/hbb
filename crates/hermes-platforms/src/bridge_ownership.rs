//! Port of `plugins/platforms/whatsapp/bridge_ownership.py` (pinned `a6d60ed`, 108 LOC).
//!
//! Non-destructive bridge allocation for multiplexed secondary profiles. A secondary never
//! takes a port another profile recorded, never claims a live listener it cannot prove is its
//! own, and keeps startup and standalone sends on one resolved port.
//!
//! `port_is_free` answers for the bridge's own bind semantics: `std::net::TcpListener::bind`
//! sets `SO_REUSEADDR` on every non-Windows target and not on Windows, exactly like libuv's
//! Node bridge. A port holding only TIME-WAIT therefore reads free; a live listener does not.
//!
//! Divergence: the macOS start-time fingerprint hashes `ps -o lstart=` instead of psutil's
//! quantized `create_time()`. It is stable for a live process and compared only against a
//! value recorded on the same host. Windows has no readable process start here and fails
//! closed.

use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};

/// Historical default profile port; secondaries allocate above it.
pub const SECONDARY_PORT_FIRST: i64 = 3001;
pub const SECONDARY_PORT_LAST: i64 = 3999;

const DEFAULT_BRIDGE_PORT: i64 = 3000;
const BRIDGE_PORT_RECORD: &str = "platforms/whatsapp/bridge_port";
const DELETED_PROFILES_DIR: &str = ".deleted";

/// A refused allocation, corrupt record, or unproven bridge owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeError(String);

impl BridgeError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for BridgeError {}

/// Whether the WhatsApp bridge could bind `port` on 127.0.0.1 right now.
///
/// This mirrors the bridge's bind semantics, not an arbitrary binder: a port with only
/// TIME-WAIT entries reads free, a live listener reads busy.
pub fn port_is_free(port: i64) -> bool {
    if port < 0 || port > u16::MAX as i64 {
        return false;
    }
    TcpListener::bind(("127.0.0.1", port as u16)).is_ok()
}

fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

fn bad_record(record: &Path) -> BridgeError {
    BridgeError::new(format!(
        "Bridge port record {} is not a port number; delete it to allocate a new port",
        record.display()
    ))
}

fn read_port_record(record: &Path) -> Result<i64, BridgeError> {
    let text = fs::read_to_string(record).map_err(|_| bad_record(record))?;
    strip_bom(&text)
        .trim()
        .parse::<i64>()
        .map_err(|_| bad_record(record))
}

fn validate_port(port: i64) -> Result<i64, BridgeError> {
    if (1..=65535).contains(&port) {
        Ok(port)
    } else {
        Err(BridgeError::new(format!("Invalid bridge port {port}")))
    }
}

/// Ports other profiles' records claim, even when their bridges are down.
fn sibling_claims(home: &Path) -> HashSet<i64> {
    let mut claims = HashSet::new();
    let Some(parent) = home.parent() else {
        return claims;
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return claims;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == home || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        if let Ok(port) = read_port_record(&path.join(BRIDGE_PORT_RECORD)) {
            claims.insert(port);
        }
    }
    claims
}

fn is_hermes_profiles_root(profiles_dir: &Path) -> bool {
    if profiles_dir
        .parent()
        .and_then(|root| root.file_name())
        .and_then(|name| name.to_str())
        == Some(".hermes")
    {
        return true;
    }
    if profiles_dir.join(DELETED_PROFILES_DIR).is_dir() {
        return true;
    }
    let Some(root) = profiles_dir.parent() else {
        return false;
    };
    ["config.yaml", ".env", "state.db"]
        .iter()
        .any(|marker| root.join(marker).exists())
}

/// `<root>/profiles/<name>` owning `path`, when `path` is under a named profile.
fn named_profile_home(path: &Path) -> Option<PathBuf> {
    let mut candidate = Some(path);
    while let Some(current) = candidate {
        let name = current.file_name().and_then(|n| n.to_str());
        let parent_name = current
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|n| n.to_str());
        if parent_name == Some("profiles")
            && name.is_some_and(|name| !name.starts_with('.'))
            && current.parent().is_some_and(is_hermes_profiles_root)
        {
            return Some(current.to_path_buf());
        }
        if name == Some(".hermes") {
            return None;
        }
        candidate = current.parent();
    }
    None
}

/// Create the record's parent, never resurrecting a deleted or renamed profile home.
fn mkdir_under_hermes_home(path: &Path) -> Result<(), BridgeError> {
    if let Some(home) = named_profile_home(path) {
        let name = home
            .file_name()
            .ok_or_else(|| BridgeError::new("Named profile home has no name"))?;
        let root = home
            .parent()
            .ok_or_else(|| BridgeError::new("Named profile home has no parent"))?;
        if !home.exists() || root.join(DELETED_PROFILES_DIR).join(name).exists() {
            return Err(BridgeError::new(format!(
                "Named profile home does not exist: {}. \
                 Create the profile explicitly before using it.",
                home.display()
            )));
        }
    }
    fs::create_dir_all(path).map_err(|err| BridgeError::new(err.to_string()))
}

/// Resolve (and, for a fresh secondary, allocate and persist) this profile's bridge port.
pub fn secondary_bridge_port(home: &Path, explicit: Option<i64>) -> Result<i64, BridgeError> {
    let record = home.join(BRIDGE_PORT_RECORD);
    let port = match explicit {
        Some(port) => port,
        None if record.exists() => read_port_record(&record)?,
        None => {
            let claimed = sibling_claims(home);
            let found = (SECONDARY_PORT_FIRST..=SECONDARY_PORT_LAST)
                .find(|&port| !claimed.contains(&port) && port_is_free(port))
                .ok_or_else(|| {
                    BridgeError::new(format!(
                        "No free bridge port in {SECONDARY_PORT_FIRST}..{SECONDARY_PORT_LAST}"
                    ))
                })?;
            let parent = record
                .parent()
                .ok_or_else(|| BridgeError::new("Bridge port record has no parent"))?;
            mkdir_under_hermes_home(parent)?;
            fs::write(&record, found.to_string())
                .map_err(|err| BridgeError::new(err.to_string()))?;
            found
        }
    };
    validate_port(port)
}

/// Port for the launch profile's startup and out-of-process sends; never allocates.
///
/// Explicit config wins, then this profile's persisted record (written when it served as a
/// secondary), then the historical default 3000.
pub fn standalone_bridge_port(home: &Path, explicit: Option<i64>) -> Result<i64, BridgeError> {
    match explicit {
        Some(port) => validate_port(port),
        None => {
            let record = home.join(BRIDGE_PORT_RECORD);
            if !record.exists() {
                return Ok(DEFAULT_BRIDGE_PORT);
            }
            validate_port(read_port_record(&record)?)
        }
    }
}

fn optional_number(line: Option<&str>) -> Option<i64> {
    let line = line?.trim();
    if line.is_empty() {
        None
    } else {
        line.parse().ok()
    }
}

/// `(pid, kernel start time, port)` from `bridge.pid`; all `None` when absent or unparseable.
pub fn read_bridge_pidfile(session: &Path) -> (Option<i64>, Option<i64>, Option<i64>) {
    let Ok(text) = fs::read_to_string(session.join("bridge.pid")) else {
        return (None, None, None);
    };
    let mut lines = strip_bom(&text).split('\n');
    let Some(pid) = optional_number(lines.next()) else {
        return (None, None, None);
    };
    (
        Some(pid),
        optional_number(lines.next()),
        optional_number(lines.next()),
    )
}

/// Stable per-process start-time fingerprint, or `None` when unavailable.
#[cfg(target_os = "linux")]
pub fn process_start_time(pid: i64) -> Option<i64> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after_comm = text.rfind(')')? + 1;
    text[after_comm..].split_whitespace().nth(19)?.parse().ok()
}

/// Stable per-process start-time fingerprint, or `None` when unavailable.
#[cfg(all(unix, not(target_os = "linux")))]
pub fn process_start_time(pid: i64) -> Option<i64> {
    use std::process::Command;

    let output = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "lstart="])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stamp = String::from_utf8(output.stdout).ok()?;
    let stamp = stamp.trim();
    if stamp.is_empty() {
        return None;
    }
    // FNV-1a of the kernel-issued timestamp: stable across calls for one process,
    // and compared only to a value recorded on this same host.
    let mut fingerprint: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in stamp.as_bytes() {
        fingerprint = (fingerprint ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    Some((fingerprint & 0x7fff_ffff_ffff_ffff) as i64)
}

/// No process-start fingerprint without a readable process table: fail closed.
#[cfg(windows)]
pub fn process_start_time(_pid: i64) -> Option<i64> {
    None
}

/// The pid is live and its kernel start time still matches the recorded fingerprint.
pub fn bridge_pid_is_ours(pid: i64, expected_start: Option<i64>) -> bool {
    expected_start.is_some_and(|start| process_start_time(pid) == Some(start))
}

/// `"free"` when the port is unbound, `"ours"` when this profile's recorded bridge holds it.
///
/// Anything else bound on the port is a fatal error: a secondary never probes or signals a
/// bridge it cannot prove is its own.
pub fn check_secondary_ownership(session: &Path, port: i64) -> Result<&'static str, BridgeError> {
    if port_is_free(port) {
        return Ok("free");
    }
    let (pid, recorded_start, recorded_port) = read_bridge_pidfile(session);
    if let (Some(pid), Some(recorded_port)) = (pid, recorded_port) {
        if recorded_port == port && bridge_pid_is_ours(pid, recorded_start) {
            return Ok("ours");
        }
    }
    Err(BridgeError::new(format!(
        "Bridge port {port} is bound by a process this profile does not own"
    )))
}
