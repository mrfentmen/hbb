//! Host-wide singleton rendezvous: one lock + one record per role per OS user.
//!
//! PARITY: `gateway/host_rendezvous.py` @ a6d60ed (whole module, 812 LOC).
//!
//! N profiles share one OS-user lock root, so a second `hermes serve` or
//! `hermes gateway run` cannot take its own per-home lock and bind a second
//! port: it finds the winner's record, proves the live incarnation and the
//! owner's identity endpoint, then attaches.
//!
//! DIVERGENCES (upstream helper modules are separate ledger rows, not ported):
//! - [`host_state_dir`] reproduces `gateway.status._get_lock_dir` here.
//! - Locks use `std::fs::File::try_lock` (`flock` on Unix), the same
//!   cross-process primitive as `gateway.status._try_acquire_file_lock`.
//! - [`SystemProbe`] reads `/proc` on Linux and `ps` on macOS for process
//!   birth/start ticks; Windows (no psutil equivalent) reports unprovable.
//!   The macOS birth is wall-clock seconds from `ps lstart`, not psutil's
//!   clock-step-stable kernel start; both sides read the same source here.
//! - `cleanup_on_exit` returns an RAII guard instead of prepending SIGTERM /
//!   atexit handlers: the Rust gateway runtime owns signal handling, and a
//!   library must not re-raise its process's signals. The guard drops the
//!   record, token and lock on normal shutdown.
//! - No `gateway.host_attach` cache to invalidate; no Windows DACL writer.
//! - `served_profiles` reads live profile dirs directly; plugins that run a
//!   profile elsewhere (no Rust plugin registry) are not excluded.

use std::collections::HashMap;
use std::env;
use std::fmt;
use std::fmt::Write as FmtWrite;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{json, Value};
use sha2::Digest;

/// Bumped when the record shape or attach handshake changes incompatibly.
pub const HOST_PROTOCOL_VERSION: i64 = 1;
/// Token-gated endpoint an owner answers with its own identity.
pub const HOST_IDENTITY_PATH: &str = "/api/host/identity";
/// A closed, black-holed or foreign listener must cost seconds, not a hang.
pub const PROBE_TIMEOUT_S: f64 = 2.0;
/// Same-host start-tick drift allowed by `gateway.status` (2s at 100 ticks/s).
pub const START_TIME_DRIFT_TOLERANCE: i64 = 200;

pub const ROLE_GATEWAY: &str = "gateway";
pub const ROLE_SERVE: &str = "serve";
pub const ROLE_DESKTOP_SERVE: &str = "desktop-serve";
const ROLES: [&str; 3] = [ROLE_GATEWAY, ROLE_SERVE, ROLE_DESKTOP_SERVE];
const LEGACY_BOOT_SLACK_S: f64 = 120.0;
const LOCKS_DIRNAME: &str = "gateway-locks";

#[derive(Debug)]
pub enum HostError {
    InvalidRole(String),
    Io(io::Error),
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRole(role) => write!(f, "unknown host role: {role:?}"),
            Self::Io(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for HostError {}

impl From<io::Error> for HostError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostRole {
    Gateway,
    Serve,
    DesktopServe,
}

impl HostRole {
    fn parse(role: &str) -> Result<Self, HostError> {
        match role {
            ROLE_GATEWAY => Ok(Self::Gateway),
            ROLE_SERVE => Ok(Self::Serve),
            ROLE_DESKTOP_SERVE => Ok(Self::DesktopServe),
            _ => Err(HostError::InvalidRole(role.to_owned())),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Gateway => ROLE_GATEWAY,
            Self::Serve => ROLE_SERVE,
            Self::DesktopServe => ROLE_DESKTOP_SERVE,
        }
    }
}

/// A published host-role owner. `profiles` is the SERVED set, not the launch
/// profile. Added without protocol bumps: an older owner's record must stay
/// attachable after `home`/`start_time`/`boot_epoch` landed.
#[derive(Debug, Clone, PartialEq)]
pub struct HostRecord {
    pub role: String,
    pub pid: u32,
    pub create_time: Option<f64>,
    pub host: String,
    pub port: Option<u16>,
    pub protocol_version: i64,
    pub token_fingerprint: String,
    pub profiles: Vec<String>,
    pub updated_at: String,
    pub home: String,
    pub start_time: Option<i64>,
    pub boot_epoch: String,
}

impl HostRecord {
    /// PARITY: `HostRecord.to_json` (114–128). Field order matches upstream.
    pub fn to_json(&self) -> Value {
        json!({
            "role": self.role,
            "home": self.home,
            "pid": self.pid,
            "createTime": self.create_time,
            "startTime": self.start_time,
            "bootEpoch": self.boot_epoch,
            "host": self.host,
            "port": self.port,
            "protocolVersion": self.protocol_version,
            "tokenFingerprint": self.token_fingerprint,
            "profiles": self.profiles,
            "updatedAt": self.updated_at,
        })
    }

    /// PARITY: `HostRecord.from_json` (130–160). Unknown protocol versions are
    /// kept here and refused by [`record_is_stale`], not rejected at parse time.
    pub fn from_json(payload: &Value) -> Option<Self> {
        if !payload.is_object() {
            return None;
        }
        let pid = payload.get("pid")?.as_u64()?;
        let role = payload.get("role")?.as_str()?;
        if pid == 0 || pid > u32::MAX as u64 || !ROLES.contains(&role) {
            return None;
        }
        let create = payload.get("createTime").and_then(Value::as_f64);
        let start = payload
            .get("startTime")
            .and_then(Value::as_i64)
            .filter(|value| *value > 0);
        let port = payload
            .get("port")
            .and_then(Value::as_u64)
            .filter(|value| *value > 0 && *value <= u16::MAX as u64)
            .map(|value| value as u16);
        let version = payload
            .get("protocolVersion")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let profiles = payload
            .get("profiles")
            .and_then(Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            role: role.to_owned(),
            pid: pid as u32,
            create_time: create,
            host: text_field(payload.get("host")),
            port,
            protocol_version: version,
            token_fingerprint: text_field(payload.get("tokenFingerprint")),
            profiles,
            updated_at: text_field(payload.get("updatedAt")),
            home: text_field(payload.get("home")),
            start_time: start,
            boot_epoch: text_field(payload.get("bootEpoch")),
        })
    }
}

/// PARITY: `str(payload.get(key) or "")` in `HostRecord.from_json`.
fn text_field(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

/// Process facts upstream takes from `psutil`, `gateway.status` and
/// `gateway.drain_control`. Tests supply a deterministic probe (the Rust
/// equivalent of the upstream `monkeypatch` calls).
pub trait ProcessProbe {
    fn create_time(&self, pid: Option<u32>) -> Option<f64>;
    fn alive_matches(&self, pid: u32, create_time: Option<f64>) -> Option<bool>;
    fn start_time(&self, pid: u32) -> Option<i64>;
    fn boot_time(&self) -> Option<f64>;
    fn boot_epoch(&self) -> String;
}

/// Real host process identity: `/proc` on Linux, `ps` on macOS, unknown
/// elsewhere. Never reads argv to decide identity.
pub struct SystemProbe;

impl SystemProbe {
    fn host_create_time(pid: u32) -> Option<f64> {
        #[cfg(target_os = "linux")]
        {
            let (_, ticks) = proc_stat(pid)?;
            let boot = linux_boot_time()?;
            return Some(boot + ticks as f64 / clock_ticks() as f64);
        }
        #[cfg(target_os = "macos")]
        {
            return ps_create_time(pid);
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = pid;
            None
        }
    }
}

impl ProcessProbe for SystemProbe {
    fn create_time(&self, pid: Option<u32>) -> Option<f64> {
        Self::host_create_time(pid.unwrap_or_else(std::process::id))
    }

    fn alive_matches(&self, pid: u32, create_time: Option<f64>) -> Option<bool> {
        #[cfg(target_os = "linux")]
        {
            let Some((state, _)) = proc_stat(pid) else {
                return Some(false);
            };
            if state == 'Z' {
                return Some(false);
            }
            if create_time.is_none() {
                return Some(true);
            }
            let current = Self::host_create_time(pid)?;
            return Some((current - create_time?).abs() < 2.0);
        }
        #[cfg(target_os = "macos")]
        {
            let output = std::process::Command::new("ps")
                .args(["-p", &pid.to_string(), "-o", "state="])
                .env("LC_ALL", "C")
                .output()
                .ok()?;
            if !output.status.success() {
                return Some(false);
            }
            if String::from_utf8_lossy(&output.stdout).trim().starts_with('Z') {
                return Some(false);
            }
            if create_time.is_none() {
                return Some(true);
            }
            let current = Self::host_create_time(pid)?;
            return Some((current - create_time?).abs() < 2.0);
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = (pid, create_time);
            None
        }
    }

    fn start_time(&self, pid: u32) -> Option<i64> {
        #[cfg(target_os = "linux")]
        {
            return Some(proc_stat(pid)?.1);
        }
        #[cfg(target_os = "macos")]
        {
            let ticks = (Self::host_create_time(pid)? * 100.0).round() as i64;
            return (ticks > 0).then_some(ticks);
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = pid;
            None
        }
    }

    fn boot_time(&self) -> Option<f64> {
        #[cfg(target_os = "linux")]
        {
            return linux_boot_time();
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }

    fn boot_epoch(&self) -> String {
        #[cfg(target_os = "linux")]
        {
            let boot_id = fs::read_to_string("/proc/sys/kernel/random/boot_id")
                .unwrap_or_default()
                .trim()
                .to_owned();
            let pid1 = fs::read_to_string("/proc/1/stat")
                .ok()
                .and_then(|raw| {
                    let tail = raw.rsplit(')').next()?.split_whitespace().nth(19)?.to_owned();
                    Some(tail)
                })
                .unwrap_or_default();
            if boot_id.is_empty() && pid1.is_empty() {
                String::new()
            } else {
                format!("{boot_id}:{pid1}")
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            String::new()
        }
    }
}

#[cfg(target_os = "linux")]
fn proc_stat(pid: u32) -> Option<(char, i64)> {
    let raw = fs::read(format!("/proc/{pid}/stat")).ok()?;
    let tail = raw.rsplit(|byte| *byte == b')').next()?;
    let fields: Vec<&[u8]> = tail
        .split(|byte| byte.is_ascii_whitespace())
        .filter(|field| !field.is_empty())
        .collect();
    let state = *fields.first()?.first()? as char;
    let ticks = std::str::from_utf8(*fields.get(19)?)?.parse::<i64>().ok()?;
    Some((state, ticks))
}

#[cfg(target_os = "linux")]
fn clock_ticks() -> i64 {
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as i64;
    if ticks > 0 {
        ticks
    } else {
        100
    }
}

#[cfg(target_os = "linux")]
fn linux_boot_time() -> Option<f64> {
    let raw = fs::read_to_string("/proc/stat").ok()?;
    raw.lines()
        .find_map(|line| line.strip_prefix("btime ")?.split_whitespace().next())
        .and_then(|value| value.parse::<f64>().ok())
}

#[cfg(target_os = "macos")]
fn ps_create_time(pid: u32) -> Option<f64> {
    use chrono::{Local, NaiveDateTime, TimeZone};

    let output = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "lstart="])
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let stamp = NaiveDateTime::parse_from_str(raw.trim(), "%a %b %e %H:%M:%S %Y").ok()?;
    Local
        .from_local_datetime(&stamp)
        .single()
        .map(|moment| moment.timestamp() as f64)
}

/// Per-OS-user rendezvous dir, shared by every profile of this user.
///
/// PARITY: `host_state_dir` → `gateway.status._get_lock_dir` (319–335).
pub fn host_state_dir() -> PathBuf {
    let override_dir = env::var_os("HERMES_GATEWAY_LOCK_DIR");
    if let Some(dir) = override_dir.filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    let xdg = env::var("XDG_STATE_HOME").unwrap_or_default();
    let state_home = if Path::new(&xdg).is_absolute() {
        PathBuf::from(xdg)
    } else {
        home_dir().join(".local").join("state")
    };
    state_home.join("hermes").join(LOCKS_DIRNAME)
}

fn home_dir() -> PathBuf {
    for key in ["HOME", "USERPROFILE"] {
        if let Some(value) = env::var_os(key).filter(|value| !value.is_empty()) {
            return PathBuf::from(value);
        }
    }
    PathBuf::from(".")
}

/// Create the rendezvous dir owner-only (`0o700`) and repair a widened one.
///
/// PARITY: `ensure_host_state_dir` (170–184); upstream `make_user_dir`.
pub fn ensure_host_state_dir() -> io::Result<PathBuf> {
    let dir = host_state_dir();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(0o700).create(&dir)?;
        let metadata = fs::metadata(&dir)?;
        if metadata.permissions().mode() & 0o077 != 0 {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o700);
            fs::set_permissions(&dir, permissions)?;
        }
    }
    #[cfg(not(unix))]
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// A record is only authoritative when its file and dir belong to this user.
/// PARITY: `_record_is_own` (187–208).
fn record_is_own(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(info) = fs::metadata(path) else {
            return false;
        };
        let Some(parent) = path.parent().and_then(|parent| fs::metadata(parent).ok()) else {
            return false;
        };
        let uid = unsafe { libc::getuid() };
        if info.uid() != uid || parent.uid() != uid {
            log::warn!(
                "ignoring host record {}: owned by uid {} (expected {})",
                path.display(),
                info.uid(),
                uid
            );
            return false;
        }
    }
    true
}

fn validated_role(role: &str) -> Result<HostRole, HostError> {
    HostRole::parse(role)
}

/// PARITY: `record_path` (217–219).
pub fn record_path(role: &str) -> Result<PathBuf, HostError> {
    let role = validated_role(role)?;
    Ok(host_state_dir().join(format!("host-{}.json", role.as_str())))
}

/// PARITY: `lock_path` (221–223).
pub fn lock_path(role: &str) -> Result<PathBuf, HostError> {
    let role = validated_role(role)?;
    Ok(host_state_dir().join(format!("host-{}.lock", role.as_str())))
}

/// PARITY: `token_path` (225–227).
pub fn token_path(role: &str) -> Result<PathBuf, HostError> {
    let role = validated_role(role)?;
    Ok(host_state_dir().join(format!("host-{}.token", role.as_str())))
}

/// Short, non-reversible handle safe to publish in a record.
/// PARITY: `token_fingerprint` (229–232).
pub fn token_fingerprint(token: &str) -> String {
    if token.is_empty() {
        return String::new();
    }
    let digest = Sha256::digest(token.as_bytes());
    let mut handle = String::with_capacity(16);
    for byte in digest.iter().take(8) {
        let _ = write!(handle, "{byte:02x}");
    }
    handle
}

/// PARITY: `process_create_time` (234–239).
pub fn process_create_time(pid: Option<u32>) -> Option<f64> {
    SystemProbe.create_time(pid)
}

/// PARITY: `_pid_incarnation_matches` (241–245).
pub fn pid_incarnation_matches(pid: u32, create_time: Option<f64>) -> Option<bool> {
    SystemProbe.alive_matches(pid, create_time)
}

fn absolute_path(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    }
}

fn lock_key(role: HostRole) -> (String, PathBuf) {
    let path = lock_path(role.as_str()).unwrap_or_else(|_| host_state_dir().join("host.lock"));
    (role.as_str().to_owned(), absolute_path(path))
}

/// Open handles keyed by (role, lock path); the OS drops flock when the
/// process dies, so a crashed owner's lock is re-acquirable without a reaper.
static LOCK_HANDLES: Mutex<HashMap<(String, PathBuf), File>> = Mutex::new(HashMap::new());

fn lock_handles() -> MutexGuard<'static, HashMap<(String, PathBuf), File>> {
    LOCK_HANDLES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// PARITY: `HostLockOutcome` (497–508).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostLockOutcome {
    Acquired,
    HeldByOther,
    CouldNotOpen,
}

/// True when another process currently holds the lock; opens no new lock file.
fn probe_lock_file(path: &Path) -> io::Result<bool> {
    let handle = OpenOptions::new()
        .read(true)
        .write(true)
        .create(false)
        .truncate(false)
        .open(path)?;
    match handle.try_lock() {
        Ok(()) => {
            let _ = handle.unlock();
            Ok(false)
        }
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(std::fs::TryLockError::Error(err)) => Err(err),
    }
}

fn host_lock_is_free(role: HostRole) -> io::Result<Option<bool>> {
    if owns_host_lock(role.as_str()).unwrap_or(false) {
        return Ok(Some(false));
    }
    let Ok(path) = lock_path(role.as_str()) else {
        return Ok(None);
    };
    if !path.exists() {
        return Ok(Some(true));
    }
    match probe_lock_file(&path) {
        Ok(held) => Ok(Some(!held)),
        Err(_) => Ok(None),
    }
}

fn current_boot_epoch(probe: &dyn ProcessProbe) -> String {
    probe.boot_epoch()
}

/// PARITY: `_record_incarnation_matches` (298–342). `lock_free` is the
/// read-only host-lock probe, `None` when it cannot be observed.
pub fn incarnation_matches_with(
    record: &HostRecord,
    probe: &dyn ProcessProbe,
    lock_free: Option<bool>,
) -> Option<bool> {
    let recorded_epoch = &record.boot_epoch;
    let epoch = current_boot_epoch(probe);
    if !recorded_epoch.is_empty() {
        if epoch.is_empty() {
            return None;
        }
        if recorded_epoch != &epoch {
            return Some(false);
        }
    }
    if record.start_time.is_none() && record.create_time.is_none() {
        return Some(false);
    }
    let matched = if let Some(started) = record.start_time {
        let alive = probe.alive_matches(record.pid, None);
        if alive != Some(true) {
            return alive;
        }
        probe
            .start_time(record.pid)
            .map(|current| (current - started).abs() <= START_TIME_DRIFT_TOLERANCE)
    } else {
        probe.alive_matches(record.pid, record.create_time)
    };
    if matched != Some(true) {
        return matched;
    }
    if record.role == ROLE_GATEWAY && recorded_epoch.is_empty() {
        match (record.create_time, probe.boot_time()) {
            (Some(create), Some(boot)) if create < boot - LEGACY_BOOT_SLACK_S => {
                match lock_free {
                    None => return None,
                    Some(true) => return Some(false),
                    Some(false) => {}
                }
            }
            _ => {}
        }
    }
    Some(true)
}

/// PARITY: `record_is_stale` (345–359). `None` from the liveness probe is
/// UNPROVABLE: a candidate for [`probe_owner`], never an immediate owner.
pub fn record_is_stale_with(
    record: Option<&HostRecord>,
    probe: &dyn ProcessProbe,
    lock_free: Option<bool>,
) -> bool {
    let Some(record) = record else {
        return true;
    };
    record.protocol_version != HOST_PROTOCOL_VERSION
        || incarnation_matches_with(record, probe, lock_free) == Some(false)
}

fn lock_free_for(role: &str) -> Option<bool> {
    HostRole::parse(role)
        .ok()
        .and_then(|role| host_lock_is_free(role).ok().flatten())
}

/// PARITY: `record_is_stale` with the real process/lock probes.
pub fn record_is_stale(record: Option<&HostRecord>) -> bool {
    let lock_free = record.and_then(|record| lock_free_for(&record.role));
    record_is_stale_with(record, &SystemProbe, lock_free)
}

/// PARITY: `liveness_is_proven` (362–371): a candidate with no incarnation
/// proof never vouches for a recycled PID, even when its `createTime` is null.
pub fn liveness_is_proven_with(
    record: &HostRecord,
    probe: &dyn ProcessProbe,
    lock_free: Option<bool>,
) -> bool {
    if record.create_time.is_none() && record.start_time.is_none() {
        return false;
    }
    incarnation_matches_with(record, probe, lock_free) == Some(true)
}

/// PARITY: `liveness_is_proven` with the real probes.
pub fn liveness_is_proven(record: &HostRecord) -> bool {
    liveness_is_proven_with(record, &SystemProbe, lock_free_for(&record.role))
}

/// PARITY: `dial_host` (374–378): wildcard binds are reached over loopback.
pub fn dial_host(record: &HostRecord) -> String {
    let host = if record.host.is_empty() {
        "127.0.0.1"
    } else {
        &record.host
    };
    if matches!(host, "0.0.0.0" | "::" | "*" | "") {
        "127.0.0.1".to_owned()
    } else {
        host.to_owned()
    }
}

/// PARITY: `probe_owner` (380–420). The recorded endpoint must answer both a
/// bounded TCP connect and a token-authenticated identity GET naming the same
/// role and PID; a record alone proves nothing about who holds that port.
pub fn probe_owner(record: &HostRecord, timeout: Duration) -> Option<Value> {
    let port = record.port?;
    let host = dial_host(record);
    for address in (host.as_str(), port).to_socket_addrs().ok()? {
        let Ok(stream) = TcpStream::connect_timeout(&address, timeout) else {
            continue;
        };
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        return request_identity(stream, record, &host, port);
    }
    None
}

fn request_identity(
    mut stream: TcpStream,
    record: &HostRecord,
    host: &str,
    port: u16,
) -> Option<Value> {
    let token = read_token(&record.role).unwrap_or_default();
    let mut request = format!(
        "GET {HOST_IDENTITY_PATH} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n"
    );
    if !token.is_empty() {
        let _ = write!(
            request,
            "X-Hermes-Token: {token}\r\nAuthorization: Bearer {token}\r\n"
        );
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = Vec::new();
    (&stream).take(65_536).read_to_end(&mut response).ok()?;
    let split = response.windows(4).position(|window| window == b"\r\n\r\n")?;
    let headers = String::from_utf8_lossy(&response[..split]);
    let status = headers
        .lines()
        .next()?
        .split_whitespace()
        .nth(1)?
        .parse::<u16>()
        .ok()?;
    if status != 200 {
        return None;
    }
    let payload: Value = serde_json::from_slice(&response[split + 4..]).ok()?;
    if !payload.is_object()
        || payload.get("role").and_then(Value::as_str) != Some(record.role.as_str())
        || payload.get("pid").and_then(Value::as_u64) != Some(record.pid as u64)
    {
        return None;
    }
    Some(payload)
}

/// PARITY: `read_record` (423–438).
pub fn read_record(
    role: &str,
    include_stale: bool,
) -> Result<Option<HostRecord>, HostError> {
    read_record_with(role, include_stale, &SystemProbe)
}

/// PARITY: `read_record` with the upstream tests' probe seam.
pub fn read_record_with(
    role: &str,
    include_stale: bool,
    probe: &dyn ProcessProbe,
) -> Result<Option<HostRecord>, HostError> {
    let path = record_path(role)?;
    if !record_is_own(&path) {
        return Ok(None);
    }
    let Ok(raw) = fs::read_to_string(&path) else {
        return Ok(None);
    };
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return Ok(None);
    };
    let Some(record) = HostRecord::from_json(&value) else {
        return Ok(None);
    };
    if include_stale || !record_is_stale_with(Some(&record), probe, lock_free_for(role)) {
        Ok(Some(record))
    } else {
        Ok(None)
    }
}

/// PARITY: `read_token` (441–453). Absent, BOM-prefixed or non-UTF-8 token
/// files read as `""`; the confidentiality check happens at write time.
pub fn read_token(role: &str) -> Result<String, HostError> {
    let path = token_path(role)?;
    let Ok(bytes) = fs::read(path) else {
        return Ok(String::new());
    };
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    Ok(String::from_utf8_lossy(bytes).trim().to_owned())
}

/// PARITY: `record_token_is_consistent` (456–465).
pub fn record_token_is_consistent(record: &HostRecord) -> Result<bool, HostError> {
    if record.token_fingerprint.is_empty() {
        return Ok(true);
    }
    Ok(token_fingerprint(&read_token(&record.role)?) == record.token_fingerprint)
}

/// Owner-only create/replace via temp + fsync + rename.
/// PARITY: `_write_private_text` (468–494); Windows DACL writer is omitted.
pub fn write_private_text(path: &Path, text: &str) -> io::Result<()> {
    let tmp = path.with_file_name(format!(
        "{}.tmp",
        path.file_name().map(|name| name.to_string_lossy()).unwrap_or_default()
    ));
    {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut handle = options.open(&tmp)?;
        if let Err(err) = handle.write_all(text.as_bytes()).and_then(|()| handle.flush()) {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        let _ = handle.sync_all();
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

/// PARITY: `claim_host_lock` (517–540). Idempotent per (role, lock path); a
/// blocked or read-only lock dir is COULD_NOT_OPEN, never HELD_BY_OTHER.
pub fn claim_host_lock(role: &str) -> Result<(HostLockOutcome, Option<io::Error>), HostError> {
    let role = validated_role(role)?;
    let key = lock_key(role);
    if lock_handles().contains_key(&key) {
        return Ok((HostLockOutcome::Acquired, None));
    }
    if let Err(err) = ensure_host_state_dir() {
        return Ok((HostLockOutcome::CouldNotOpen, Some(err)));
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let handle = match options.open(&key.1) {
        Ok(handle) => handle,
        Err(err) => return Ok((HostLockOutcome::CouldNotOpen, Some(err))),
    };
    match handle.try_lock() {
        Ok(()) => {
            lock_handles().insert(key, handle);
            Ok((HostLockOutcome::Acquired, None))
        }
        Err(_) => Ok((HostLockOutcome::HeldByOther, None)),
    }
}

/// PARITY: `release_host_lock` (543–553).
pub fn release_host_lock(role: &str) -> Result<(), HostError> {
    let key = lock_key(validated_role(role)?);
    if let Some(handle) = lock_handles().remove(&key) {
        let _ = handle.unlock();
    }
    Ok(())
}

/// PARITY: `owns_host_lock` (555–557).
pub fn owns_host_lock(role: &str) -> Result<bool, HostError> {
    Ok(lock_handles().contains_key(&lock_key(validated_role(role)?)))
}

/// PARITY: `host_lock_is_held` (560–579). Never retains a lock.
pub fn host_lock_is_held(role: &str) -> Result<Option<bool>, HostError> {
    let role = validated_role(role)?;
    if owns_host_lock(role.as_str()).unwrap_or(false) {
        return Ok(Some(true));
    }
    let path = lock_path(role.as_str())?;
    if !path.exists() {
        return Ok(Some(false));
    }
    Ok(probe_lock_file(&path).ok())
}

/// PARITY: `record_names_live_owner` (582–594): a free host lock falsifies a
/// record whose PID merely looks alive after a recycle or start-tick collision.
pub fn record_names_live_owner_with(
    record: &HostRecord,
    probe: &dyn ProcessProbe,
    lock_free: Option<bool>,
    lock_held: Option<bool>,
) -> bool {
    if !liveness_is_proven_with(record, probe, lock_free) {
        return false;
    }
    lock_held != Some(false)
}

/// PARITY: `record_names_live_owner` with the real probes.
pub fn record_names_live_owner(record: &HostRecord) -> bool {
    let lock_free = lock_free_for(&record.role);
    let held = HostRole::parse(&record.role)
        .ok()
        .and_then(|role| host_lock_is_held(role.as_str()).ok().flatten());
    record_names_live_owner_with(record, &SystemProbe, lock_free, held)
}

/// PARITY: `publish_record` (597–640). `None` on a failed write: discovery
/// must not claim an owner an attaching client cannot authenticate against.
pub fn publish_record(
    role: &str,
    host: &str,
    port: Option<u16>,
    profiles: &[String],
    token: Option<&str>,
    home: &str,
) -> Result<Option<HostRecord>, HostError> {
    let role = validated_role(role)?;
    let token = token.unwrap_or("");
    let record = HostRecord {
        role: role.as_str().to_owned(),
        pid: std::process::id(),
        create_time: process_create_time(None),
        start_time: SystemProbe.start_time(std::process::id()),
        boot_epoch: SystemProbe.boot_epoch(),
        host: host.to_owned(),
        port: port.filter(|port| *port > 0),
        protocol_version: HOST_PROTOCOL_VERSION,
        token_fingerprint: token_fingerprint(token),
        profiles: profiles.to_vec(),
        updated_at: chrono::Utc::now().to_rfc3339(),
        home: home.to_owned(),
    };
    if let Err(err) = ensure_host_state_dir() {
        log::warn!("host {} record could not be published: {}", record.role, err);
        return Ok(None);
    }
    if !token.is_empty() {
        let written = write_private_text(&token_path(role.as_str())?, token);
        if let Err(err) = written {
            log::warn!("host {} token could not be published: {}", record.role, err);
            return Ok(None);
        }
    }
    if let Err(err) = hermes_utils::atomic_json_write(
        &record_path(role.as_str())?,
        &record.to_json(),
        2,
        Some(0o600),
        false,
    ) {
        log::warn!("host {} record could not be published: {}", record.role, err);
        return Ok(None);
    }
    Ok(Some(record))
}

/// PARITY: `discard_dead_record` (651–685); the lock is held across the
/// re-read and unlink so a gateway claiming it mid-cleanup keeps its record.
pub fn discard_dead_record(role: &str) -> Result<bool, HostError> {
    discard_dead_record_with(role, &SystemProbe)
}

/// PARITY: `discard_dead_record` with the upstream tests' probe seam.
pub fn discard_dead_record_with(
    role: &str,
    probe: &dyn ProcessProbe,
) -> Result<bool, HostError> {
    let _ = validated_role(role)?;
    let Some(record) = read_record_with(role, true, probe)? else {
        return Ok(false);
    };
    let mut guard = None;
    if record.pid != std::process::id()
        && incarnation_matches_with(&record, probe, None) != Some(false)
    {
        // We hold the lock: the recorded owner may still be alive.
        if owns_host_lock(role).unwrap_or(false) {
            return Ok(false);
        }
        guard = hold_lock_briefly(role)?;
        if guard.is_none() {
            return Ok(false);
        }
    }
    if guard.is_some() && read_record_with(role, true, probe)?.is_none() {
        if let Some(handle) = &guard {
            let _ = handle.unlock();
        }
        return Ok(false);
    }
    for path in [record_path(role)?, token_path(role)?] {
        let _ = fs::remove_file(path);
    }
    if let Some(handle) = &guard {
        let _ = handle.unlock();
    }
    Ok(true)
}

/// PARITY: `_hold_lock_briefly` (688–701): no entry in the claim ledger.
fn hold_lock_briefly(role: &str) -> Result<Option<File>, HostError> {
    let path = lock_path(role)?;
    let Ok(handle) = OpenOptions::new().read(true).write(true).create(false).open(path) else {
        return Ok(None);
    };
    Ok(match handle.try_lock() {
        Ok(()) => Some(handle),
        Err(_) => None,
    })
}

/// PARITY: `clear_record` (704–713). Never retract another owner's record.
pub fn clear_record(role: &str) -> Result<(), HostError> {
    let _ = validated_role(role)?;
    let existing = read_record(role, true)?;
    if existing.is_some_and(|record| record.pid != std::process::id()) {
        return Ok(());
    }
    for path in [record_path(role)?, token_path(role)?] {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

/// Normal-shutdown cleanup for one role. PARITY: `cleanup_on_exit` (746–777),
/// with the signal/atexit registration replaced by an RAII guard.
#[must_use = "dropping the guard immediately would retract the record"]
pub struct HostCleanup {
    roles: Vec<HostRole>,
}

impl Drop for HostCleanup {
    fn drop(&mut self) {
        for role in &self.roles {
            let name = role.as_str();
            let _ = clear_record(name);
            let _ = release_host_lock(name);
        }
    }
}

/// Register `role` for cleanup; keep the returned guard until shutdown.
pub fn cleanup_on_exit(role: &str) -> Result<HostCleanup, HostError> {
    Ok(HostCleanup {
        roles: vec![validated_role(role)?],
    })
}

/// PARITY: `_multiplex_profiles_enabled` (779–788): an unset or explicit
/// `true` multiplexes; the retired `false` flag is ignored at boot upstream.
pub fn multiplex_profiles_enabled() -> bool {
    true
}

fn valid_profile_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 {
        return false;
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_lowercase() || first.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn profile_is_live(dir: &Path, root: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let marker = ["config.yaml", ".env", "SOUL.md", "profile.yaml", "auth.json", "state.db"]
        .iter()
        .any(|name| dir.join(name).exists());
    let tombstoned = root.parent().is_some_and(|parent| {
        parent
            .join(".deleted")
            .join(dir.file_name().unwrap_or_default())
            .exists()
    });
    marker && !tombstoned
}

fn profile_is_parked(dir: &Path) -> bool {
    dir.join("gateway.parked").exists()
}

fn profile_is_standalone(dir: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(dir.join("config.yaml")) else {
        return false;
    };
    let Ok(doc) = serde_yaml::from_str::<serde_yaml::Value>(&raw) else {
        return false;
    };
    doc.get("gateway")
        .and_then(|gateway| gateway.get("standalone"))
        .is_some_and(|value| match value {
            serde_yaml::Value::Bool(flag) => *flag,
            serde_yaml::Value::String(text) => matches!(
                text.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            ),
            serde_yaml::Value::Number(number) => number.as_i64().is_some_and(|n| n != 0),
            _ => false,
        })
}

/// PARITY: `served_profiles` (791–805): the served SET, not the launch
/// profile. Fail-closed `()` when the roster cannot be read.
pub fn served_profiles(multiplex: Option<bool>) -> Vec<String> {
    let active = env::var("HERMES_PROFILE")
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "default".to_owned());
    if multiplex == Some(false) {
        return vec![active];
    }
    let root = hermes_constants::get_default_hermes_root().join("profiles");
    let Ok(entries) = fs::read_dir(&root) else {
        return vec![active];
    };
    let mut names = vec!["default".to_owned()];
    let mut live: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            (name != "default" && valid_profile_name(&name)
                && profile_is_live(&entry.path(), &root)
                && !profile_is_parked(&entry.path())
                && !profile_is_standalone(&entry.path()))
            .then_some(name)
        })
        .collect();
    live.sort();
    names.extend(live);
    names
}

/// PARITY: `describe` (808–812).
pub fn describe(record: &HostRecord) -> String {
    let host = if record.host.is_empty() {
        "127.0.0.1"
    } else {
        &record.host
    };
    let where_ = match record.port {
        Some(port) => format!("{host}:{port}"),
        None => "no bound port".to_owned(),
    };
    let profiles = if record.profiles.is_empty() {
        "unknown".to_owned()
    } else {
        record.profiles.join(", ")
    };
    format!("PID {} ({}; profiles: {})", record.pid, where_, profiles)
}
