//! Degraded state for an unwritable cron store (`cron/store_health.py:1-301`).
//!
//! One in-memory record per store: the first failed write sets it, later writes
//! update it, and a `jobs.json` save that lands clears it. While set, dispatch
//! skips the advance/claim work that cannot be persisted and re-probes at most
//! once a minute. `probe_report` is the cross-process view used by `cron status`
//! and `doctor`.
//!
//! Divergences (RULES §2), all forced by the still-frozen job store:
//! - Upstream finds the active store through `cron.jobs._current_cron_store()`.
//!   Here every function takes an explicit `cron_dir`; the caller owns the
//!   profile scope and passes the same path it uses for saves.
//! - `recheck_idle` takes the real `save_jobs(load_jobs())` step as a callback
//!   instead of importing the job store. No default save is invented.
//! - `free_bytes` reads `statvfs` directly (root uses free blocks, everyone else
//!   available blocks); on Windows, where this crate has no disk-usage FFI, it
//!   reports `None` rather than a made-up number.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Local, SecondsFormat, TimeZone};
use serde_json::Value;

/// `PROBE_INTERVAL_SECONDS` (`cron/store_health.py:27`).
pub const PROBE_INTERVAL_SECONDS: f64 = 60.0;
/// `LOW_FREE_BYTES` (`cron/store_health.py:31`).
pub const LOW_FREE_BYTES: u64 = 100 << 20;
/// `FIX_HINT` (`cron/store_health.py:32`).
pub const FIX_HINT: &str = "free disk space, remount it read-write, or fix permissions on {store}";

#[cfg(target_os = "macos")]
const EDQUOT: i32 = 69;
#[cfg(not(target_os = "macos"))]
const EDQUOT: i32 = 122;

const EPERM: i32 = 1;
const ENOENT: i32 = 2;
const EIO: i32 = 5;
const EACCES: i32 = 13;
const EISDIR: i32 = 21;
const ENOSPC: i32 = 28;
const EROFS: i32 = 30;

/// Store-write failures that degrade the store instead of failing the tick
/// (`cron/store_health.py:29`).
pub const UNWRITABLE_ERRNOS: &[i32] = &[EPERM, EACCES, ENOSPC, EROFS, EDQUOT];
const DISPATCH_SITES: &[&str] = &["advance", "claim"];

/// POSIX errno name, matching `errno.errorcode` for the codes this module uses.
pub fn errno_name(errno: i32) -> Option<&'static str> {
    match errno {
        EPERM => Some("EPERM"),
        ENOENT => Some("ENOENT"),
        EIO => Some("EIO"),
        EACCES => Some("EACCES"),
        EISDIR => Some("EISDIR"),
        ENOSPC => Some("ENOSPC"),
        EROFS => Some("EROFS"),
        EDQUOT => Some("EDQUOT"),
        _ => None,
    }
}

/// `errno in UNWRITABLE_ERRNOS`.
pub fn is_unwritable_errno(errno: i32) -> bool {
    UNWRITABLE_ERRNOS.contains(&errno)
}

/// OSError equivalent: the errno, its message, and the path it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreWriteError {
    pub errno: Option<i32>,
    pub text: String,
    pub path: Option<PathBuf>,
}

impl StoreWriteError {
    pub fn new(errno: i32, text: impl Into<String>) -> Self {
        Self {
            errno: Some(errno),
            text: text.into(),
            path: None,
        }
    }

    /// Convert a real I/O failure, dropping Rust's ` (os error N)` suffix so
    /// the text matches Python's `strerror`.
    pub fn from_io(err: &io::Error) -> Self {
        let errno = err.raw_os_error();
        let raw = err.to_string();
        let text = match errno {
            Some(n) => {
                let suffix = format!(" (os error {n})");
                raw.strip_suffix(&suffix).unwrap_or(raw.as_str()).to_owned()
            }
            None => raw,
        };
        Self {
            errno,
            text,
            path: None,
        }
    }

    pub fn with_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn describe(&self) -> String {
        describe_error(self.errno, &self.text)
    }
}

impl fmt::Display for StoreWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.errno {
            Some(errno) => write!(f, "[Errno {errno}] {}", self.text),
            None => write!(f, "{}", self.text),
        }
    }
}

/// `describe_error` (`cron/store_health.py:35-38`).
pub fn describe_error(errno: Option<i32>, text: &str) -> String {
    match errno.and_then(errno_name) {
        Some(code) => format!("{code}: {text}"),
        None => text.to_owned(),
    }
}

/// The distinct `(job id, next run)` pairs a failed dispatch did not run.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RunKey {
    pub id: Option<String>,
    pub next_run_at: Option<String>,
}

/// `_run_keys` (`cron/store_health.py:104-106`).
pub fn run_keys(jobs: &[Value]) -> BTreeSet<RunKey> {
    jobs.iter()
        .map(|job| RunKey {
            id: job.get("id").and_then(Value::as_str).map(str::to_owned),
            next_run_at: job
                .get("next_run_at")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
        .collect()
}

/// `_report_fields` output (`cron/store_health.py:41-44`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportFields {
    pub store: String,
    pub error: String,
    pub since: String,
    pub fix: String,
}

/// `StoreDegraded.notice_fields()` (`cron/store_health.py:63-64`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoticeFields {
    pub store: String,
    pub error: String,
    pub since: String,
    pub fix: String,
    pub skipped: usize,
}

/// `StoreDegraded` (`cron/store_health.py:47-64`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreDegraded {
    /// Resolved store path: the key shared by symlinked profile homes.
    pub store: String,
    /// Epoch seconds of the first failed write.
    pub since: f64,
    pub error: String,
    /// Epoch seconds of the first write that landed again.
    pub recovered_at: Option<f64>,
    pub sites: BTreeSet<String>,
    /// Distinct runs not run during the outage.
    pub skipped: BTreeSet<RunKey>,
    /// Monotonic seconds of the last failed dispatch write or re-probe.
    pub last_probe: Option<f64>,
}

impl StoreDegraded {
    pub fn skipped_runs(&self) -> usize {
        self.skipped.len()
    }

    pub fn notice_fields(&self) -> NoticeFields {
        let report = report_fields(&self.store, &self.error, Some(self.since));
        NoticeFields {
            store: report.store,
            error: report.error,
            since: report.since,
            fix: report.fix,
            skipped: self.skipped_runs(),
        }
    }
}

/// `FIX_HINT.format(store=...)`.
pub fn fix_hint(store: &str) -> String {
    FIX_HINT.replace("{store}", store)
}

fn since_text(since: Option<f64>) -> String {
    let Some(value) = since else {
        return "unknown".into();
    };
    if !value.is_finite() {
        return "unknown".into();
    }
    let floor = value.floor();
    let secs = floor as i64;
    let nanos = ((value - floor) * 1_000_000_000.0) as u32;
    match Local.timestamp_opt(secs, nanos).single() {
        Some(dt) => dt.to_rfc3339_opts(SecondsFormat::Secs, false),
        None => "unknown".into(),
    }
}

fn report_fields(store: &str, error: &str, since: Option<f64>) -> ReportFields {
    ReportFields {
        store: store.to_owned(),
        error: error.to_owned(),
        since: since_text(since),
        fix: fix_hint(store),
    }
}

type StoreMap = std::collections::BTreeMap<String, StoreDegraded>;
pub type Listener = Arc<dyn Fn(&str, &StoreDegraded) + Send + Sync>;

static DEGRADED: Mutex<StoreMap> = Mutex::new(std::collections::BTreeMap::new());
static RECOVERED: Mutex<StoreMap> = Mutex::new(std::collections::BTreeMap::new());
static LISTENER: RwLock<Option<Listener>> = RwLock::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

/// `set_transition_listener` (`cron/store_health.py:78-81`). A notice must never
/// break the tick that reports the transition; listener panics are swallowed.
pub fn set_transition_listener(listener: Option<Listener>) {
    let mut current = LISTENER.write().unwrap_or_else(|err| err.into_inner());
    *current = listener;
}

fn notify(event: &str, record: &StoreDegraded) {
    let listener = {
        let guard = LISTENER.read().unwrap_or_else(|err| err.into_inner());
        match guard.as_ref() {
            Some(listener) => Arc::clone(listener),
            None => return,
        }
    };
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| listener(event, record))).is_err() {
        log::debug!(target: "cron.jobs", "Cron store {event} transition listener failed");
    }
}

/// `os.path.realpath`, including paths whose final component does not exist.
fn realpath(path: &Path) -> PathBuf {
    if let Ok(resolved) = fs::canonicalize(path) {
        return resolved;
    }
    let mut tail: Vec<OsString> = Vec::new();
    let mut current = path;
    loop {
        let Some(parent) = current.parent() else {
            return path.to_path_buf();
        };
        if let Ok(base) = fs::canonicalize(parent) {
            let mut resolved = base;
            for name in tail.iter().rev() {
                resolved.push(name);
            }
            return resolved;
        }
        if let Some(name) = current.file_name() {
            tail.push(name.to_os_string());
        }
        current = parent;
    }
}

/// `_key` (`cron/store_health.py:98-102`): resolved path, or the resolved
/// `<home>/cron` for a store key.
pub fn store_key(cron_dir: &Path) -> String {
    realpath(cron_dir).to_string_lossy().into_owned()
}

/// `store_key(home)` (`cron/store_health.py:165-167`).
pub fn home_store_key(home: &Path) -> String {
    store_key(&home.join("cron"))
}

/// `note_unwritable` with explicit wall/monotonic seconds.
pub fn note_unwritable_at(
    err: &StoreWriteError,
    consequence: &str,
    site: &str,
    skipped_jobs: &[Value],
    cron_dir: &Path,
    wall_now: f64,
    mono_now: f64,
) {
    let store = store_key(cron_dir);
    let skipped = run_keys(skipped_jobs);
    let (entered, record, new_site) = {
        let mut degraded = lock(&DEGRADED);
        let mut record = match degraded.get(&store) {
            Some(existing) => existing.clone(),
            None => {
                // An ended outage not yet seen by a saved scan carries its start.
                let since = lock(&RECOVERED)
                    .remove(&store)
                    .map_or(wall_now, |ended| ended.since);
                StoreDegraded {
                    store: store.clone(),
                    since,
                    error: String::new(),
                    recovered_at: None,
                    sites: BTreeSet::new(),
                    skipped: BTreeSet::new(),
                    last_probe: None,
                }
            }
        };
        let entered = !degraded.contains_key(&store);
        let new_site = !record.sites.contains(site);
        record.sites.insert(site.to_owned());
        // A failed dispatch write throttles the next attempt; once dispatch has
        // been tried, a failed scan save is this tick's write attempt too.
        if DISPATCH_SITES.contains(&site) || record.last_probe.is_some() {
            record.last_probe = Some(mono_now);
        }
        record.error = err.describe();
        record.skipped.extend(skipped);
        degraded.insert(store.clone(), record.clone());
        (entered, record, new_site)
    };
    if entered {
        log::warn!(target: "cron.jobs", "Cron store {store} is unwritable ({err}); {consequence}. Scheduled jobs are skipped until it accepts writes again, then each due job fires once. Fix: {}.", fix_hint(&store));
        notify("unwritable", &record);
    } else if new_site {
        log::info!(target: "cron.jobs", "Cron store {store} still unwritable ({err}); {consequence}");
    }
}

/// `note_unwritable` (`cron/store_health.py:108-136`).
pub fn note_unwritable(
    err: &StoreWriteError,
    consequence: &str,
    site: &str,
    skipped_jobs: &[Value],
    cron_dir: &Path,
) {
    note_unwritable_at(
        err,
        consequence,
        site,
        skipped_jobs,
        cron_dir,
        now_seconds(),
        mono_seconds(),
    );
}

/// `note_writable` with an explicit wall clock.
pub fn note_writable_at(cron_dir: &Path, wall_now: f64) {
    let store = store_key(cron_dir);
    let record = {
        let mut degraded = lock(&DEGRADED);
        match degraded.remove(&store) {
            None => return,
            Some(mut record) => {
                record.recovered_at = Some(wall_now);
                lock(&RECOVERED).insert(store.clone(), record.clone());
                record
            }
        }
    };
    log::warn!(target: "cron.jobs", "Cron store {} is writable again; {} skipped run(s), catching up once per job", store, record.skipped_runs());
    notify("recovered", &record);
}

/// `note_writable` (`cron/store_health.py:139-152`).
pub fn note_writable(cron_dir: &Path) {
    note_writable_at(cron_dir, now_seconds());
}

/// `degraded_record` (`cron/store_health.py:155-157`).
pub fn degraded_record(cron_dir: &Path) -> Option<StoreDegraded> {
    lock(&DEGRADED).get(&store_key(cron_dir)).cloned()
}

/// `outage_covers` (`cron/store_health.py:159-163`).
pub fn outage_covers(cron_dir: &Path, due_at: f64, grace: f64) -> bool {
    let store = store_key(cron_dir);
    let degraded = lock(&DEGRADED).get(&store).cloned();
    let recovered = lock(&RECOVERED).get(&store).cloned();
    [degraded, recovered].iter().flatten().any(|record| {
        record.since <= due_at + grace
            && record.recovered_at.is_none_or(|at| due_at <= at)
    })
}

/// `forget_stores` (`cron/store_health.py:170-179`).
pub fn forget_stores<I, S>(stores: I)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let stores: BTreeSet<String> = stores
        .into_iter()
        .map(|store| store.as_ref().to_owned())
        .collect();
    lock(&DEGRADED).retain(|store, _| !stores.contains(store));
    lock(&RECOVERED).retain(|store, _| !stores.contains(store));
}

/// `degraded_records` (`cron/store_health.py:181-184`).
pub fn degraded_records() -> Vec<StoreDegraded> {
    lock(&DEGRADED).values().cloned().collect()
}

/// `end_recovery_window` (`cron/store_health.py:209-214`): a due scan's save
/// landed after the outage ended, so normal grace applies again.
pub fn end_recovery_window(cron_dir: &Path) {
    if lock(&RECOVERED).is_empty() {
        return;
    }
    lock(&RECOVERED).remove(&store_key(cron_dir));
}

/// `dispatch_blocked` with an explicit monotonic clock. The probe is real file
/// I/O and stays outside the lock.
pub fn dispatch_blocked_at(due_jobs: &[Value], cron_dir: &Path, mono_now: f64) -> bool {
    let store = store_key(cron_dir);
    let last_probe = lock(&DEGRADED)
        .get(&store)
        .and_then(|record| record.last_probe);
    // Entered in load/scan (last_probe None): dispatch has not been tried yet.
    let Some(last_probe) = last_probe else {
        return false;
    };
    let throttled = mono_now - last_probe < PROBE_INTERVAL_SECONDS;
    let error = if throttled {
        None
    } else {
        probe_store(cron_dir)
    };
    let error_text = error.as_ref().map(|err| err.describe());
    let skipped = run_keys(due_jobs);
    let mut degraded = lock(&DEGRADED);
    match degraded.get_mut(&store) {
        None => false,
        Some(record) => {
            if !throttled {
                record.last_probe = Some(mono_now);
            }
            if let Some(text) = error_text {
                record.error = text;
            }
            let blocked = throttled || error.is_some();
            if blocked {
                record.skipped.extend(skipped);
            }
            blocked
        }
    }
}

/// `dispatch_blocked` (`cron/store_health.py:186-206`).
pub fn dispatch_blocked(due_jobs: &[Value], cron_dir: &Path) -> bool {
    dispatch_blocked_at(due_jobs, cron_dir, mono_seconds())
}

/// `recheck_idle` with an explicit monotonic clock and the real save step.
/// `save` must clear the degraded state through [`note_writable`] on success,
/// exactly as a `jobs.json` save does.
pub fn recheck_idle_at<F>(cron_dir: &Path, mono_now: f64, save: F)
where
    F: FnOnce() -> Result<(), StoreWriteError>,
{
    let store = store_key(cron_dir);
    let last_probe = lock(&DEGRADED)
        .get(&store)
        .and_then(|record| record.last_probe);
    match last_probe {
        Some(last) if mono_now - last < PROBE_INTERVAL_SECONDS => return,
        None if !lock(&DEGRADED).contains_key(&store) => return,
        _ => {}
    }
    if let Some(record) = lock(&DEGRADED).get_mut(&store) {
        record.last_probe = Some(mono_now);
    }
    let mut error = probe_store(cron_dir);
    if error.is_none() {
        match save() {
            Ok(()) => return,
            Err(err) => error = Some(err),
        }
    }
    if let Some(err) = error {
        if let Some(record) = lock(&DEGRADED).get_mut(&store) {
            record.error = err.describe();
        }
    }
}

/// `recheck_idle` (`cron/store_health.py:216-240`).
pub fn recheck_idle<F>(cron_dir: &Path, save: F)
where
    F: FnOnce() -> Result<(), StoreWriteError>,
{
    recheck_idle_at(cron_dir, mono_seconds(), save);
}

/// `probe_report` (`cron/store_health.py:242-253`).
pub fn probe_report(cron_dir: &Path) -> Option<ReportFields> {
    let error = probe_store(cron_dir)?;
    let jobs_file = cron_dir.join("jobs.json");
    let since = fs::metadata(&jobs_file)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|age| age.as_secs_f64());
    Some(report_fields(
        &cron_dir.to_string_lossy(),
        &error.describe(),
        since,
    ))
}

/// `free_bytes` (`cron/store_health.py:256-265`).
pub fn free_bytes(path: &Path) -> Option<u64> {
    sys::free_bytes(path)
}

/// POSIX `geteuid() == 0` (`free_bytes` treats root's reserved blocks as free).
pub fn is_root() -> bool {
    sys::is_root()
}

fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|age| age.as_secs_f64())
        .unwrap_or(0.0)
}

fn mono_seconds() -> f64 {
    // `Instant` has no epoch; its duration since process start is monotonic and
    // shares the same "difference between two calls" contract as Python's.
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let start = START.get_or_init(std::time::Instant::now);
    start.elapsed().as_secs_f64()
}

/// `mkstemp_beside` (`utils/files.py:270-287`): stage beside the symlink's real
/// target, falling back to the link's directory on a permission error.
fn mkstemp_beside(jobs_file: &Path) -> Result<(File, PathBuf), StoreWriteError> {
    let link_dir = jobs_file.parent().unwrap_or_else(|| Path::new("."));
    let publish = if fs::symlink_metadata(jobs_file)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false)
    {
        realpath(jobs_file)
    } else {
        jobs_file.to_path_buf()
    };
    let stage_dir = publish.parent().unwrap_or(link_dir);
    match create_temp(stage_dir) {
        Ok(created) => Ok(created),
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied && stage_dir != link_dir => {
            create_temp(link_dir).map_err(|err| StoreWriteError::from_io(&err))
        }
        Err(err) => Err(StoreWriteError::from_io(&err)),
    }
}

fn create_temp(dir: &Path) -> io::Result<(File, PathBuf)> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    for _ in 0..64 {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!(".probe_{nanos}_{seq}_{}", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not create a probe temp file",
    ))
}

/// `probe_store` (`cron/store_health.py:268-301`): write a payload the size of
/// `jobs.json` plus a page where the save stages it, fsync it, then remove it.
pub fn probe_store(cron_dir: &Path) -> Option<StoreWriteError> {
    if !cron_dir.is_dir() {
        return None;
    }
    let jobs_file = cron_dir.join("jobs.json");
    let size = match fs::metadata(&jobs_file) {
        Ok(meta) => usize::try_from(meta.len())
            .unwrap_or(usize::MAX)
            .saturating_add(4096),
        Err(_) => 4096,
    };
    // A read-only jobs.json symlink target, or a tick lock the ticker cannot
    // open, fails the save even when the directory itself accepts writes.
    for target in [realpath(&jobs_file), cron_dir.join(".tick.lock")] {
        if target.exists() && OpenOptions::new().write(true).open(&target).is_err() {
            return Some(StoreWriteError::new(EACCES, "Permission denied").with_path(target));
        }
    }
    let (mut file, temp) = match mkstemp_beside(&jobs_file) {
        Ok(created) => created,
        Err(err) => return Some(err),
    };
    let chunk = [0u8; 65536];
    let mut left = size;
    let result = (|| -> io::Result<()> {
        while left > 0 {
            let count = left.min(chunk.len());
            file.write_all(&chunk[..count])?;
            left -= count;
        }
        file.flush()?;
        file.sync_all()
    })();
    let _ = fs::remove_file(&temp);
    result
        .err()
        .map(|err| StoreWriteError::from_io(&err).with_path(temp))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod sys {
    use std::ffi::CString;
    use std::mem::MaybeUninit;
    use std::os::raw::{c_char, c_int, c_ulong};
    #[cfg(target_os = "linux")]
    use std::os::raw::c_uint;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    // Populated by statvfs; only the free-block fields are read here.
    #[allow(dead_code)]
    #[repr(C)]
    struct Statvfs {
        f_bsize: c_ulong,
        f_frsize: c_ulong,
        f_blocks: u64,
        f_bfree: u64,
        f_bavail: u64,
        f_files: u64,
        f_ffree: u64,
        f_favail: u64,
        f_fsid: c_ulong,
        f_flag: c_ulong,
        f_namemax: c_ulong,
        #[cfg(target_os = "linux")]
        f_spare: [c_uint; 6],
    }

    #[link(name = "c")]
    unsafe extern "C" {
        fn statvfs(path: *const c_char, buf: *mut Statvfs) -> c_int;
        fn geteuid() -> c_uint;
    }

    pub(super) fn is_root() -> bool {
        unsafe { geteuid() == 0 }
    }

    pub(super) fn free_bytes(path: &Path) -> Option<u64> {
        let path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut buf = MaybeUninit::<Statvfs>::uninit();
        if unsafe { statvfs(path.as_ptr(), buf.as_mut_ptr()) } != 0 {
            return None;
        }
        let buf = unsafe { buf.assume_init() };
        let unit = buf.f_frsize as u64;
        let blocks = if is_root() { buf.f_bfree } else { buf.f_bavail };
        Some(blocks.saturating_mul(unit))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod sys {
    use std::path::Path;

    pub(super) fn is_root() -> bool {
        false
    }

    pub(super) fn free_bytes(_path: &Path) -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn error_descriptions_use_errno_names() {
        assert_eq!(
            describe_error(Some(ENOSPC), "No space left on device"),
            "ENOSPC: No space left on device"
        );
        assert_eq!(describe_error(Some(0), "odd"), "odd");
        assert_eq!(describe_error(None, "boom"), "boom");
        assert_eq!(errno_name(EDQUOT), Some("EDQUOT"));
        for errno in UNWRITABLE_ERRNOS {
            assert!(is_unwritable_errno(*errno));
        }
        assert!(!is_unwritable_errno(ENOENT));
    }

    #[test]
    fn since_text_reports_unknown_for_missing_time() {
        assert_eq!(since_text(None), "unknown");
        assert_eq!(since_text(Some(f64::NAN)), "unknown");
    }

    #[test]
    fn run_keys_deduplicate_job_instants() {
        let keys = run_keys(&[
            serde_json::json!({"id": "a", "next_run_at": "t"}),
            serde_json::json!({"id": "a", "next_run_at": "t"}),
            serde_json::json!({"id": "b", "next_run_at": "t"}),
        ]);
        assert_eq!(keys.len(), 2);
    }
}
