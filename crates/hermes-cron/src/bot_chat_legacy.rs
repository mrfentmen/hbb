//! Legacy Bot Chat pending records: defer one output, then hand queued records
//! to the target profile's live owner on a later cron tick.
//!
//! PARITY: `cron/bot_chat_legacy.py` @ a6d60ed. Upstream behavior test:
//! `tests/cron/test_bot_chat_legacy_isolation.py` (one corrupt record becomes
//! `ambiguous` evidence and the tick continues). The outward message text comes
//! from `cron/scheduler_delivery.py::bot_chat_message` at the same pin.
//!
//! Records are never deleted: a disposition is written in place under the same
//! id, and a `claimed` record is never resent. A discovery failure or a failed
//! delivery leaves the record `queued` for the next tick; the live door is
//! idempotent per id, so retrying a replay is safe.
//!
//! Divergences (RULES §2):
//! - The caller supplies `hermes_home` instead of this crate reading
//!   `get_hermes_home()`; no process-global profile state lives here.
//! - The gateway/config/redaction owners are supplied through [`LegacyServices`].
//!   This crate owns the gates, record shape, message text and on-disk shape.
//! - `sequence_ns` is supplied by the caller instead of reading `time.time_ns()`.
//! - Upstream's per-path `_warned` set is owned by the caller through [`Warned`].
//! - Log lines omit the upstream exception text: a delivery error can quote the
//!   payload, and secrets must never reach logs (RULES §8).
//! - Paths are resolved with `canonicalize` when they exist; a missing target
//!   keeps its absolute lexical form. Atomic writes are POSIX-only, which is
//!   the crate's CI matrix (macOS + Linux).

use std::cmp::Ordering;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

/// `get_hermes_home().resolve() / "cron" / "bot_chat_pending"`.
pub const PENDING_DIR: &str = "cron/bot_chat_pending";
/// `BOT_CHAT_POLICY_PLATFORM` in `cron/scheduler_delivery.py`.
pub const BOT_CHAT_POLICY_PLATFORM: &str = "tui";
/// `_redact_cron_payload` fail-closed replacement.
pub const REDACTION_FAILURE: &str = "[REDACTED - redaction failed]";

/// One pending record, kept as a JSON object so unknown legacy keys survive.
pub type Record = Map<String, Value>;

/// `notification_category` passed to the live delivery door.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryCategory {
    Result,
    Diagnostic,
}

impl DeliveryCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Result => "result",
            Self::Diagnostic => "diagnostic",
        }
    }
}

/// `_dispose`: whether the record was written or left queued for another tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposition {
    Disposed,
    Deferred,
}

/// Real dependencies of the legacy drain, owned by their respective lanes.
///
/// No implementation is selected here: the scheduler supplies the gateway
/// owner/delivery door, the config owner the warning policy, and the redaction
/// owner the outward scrubber.
pub trait LegacyServices {
    /// `gateway.warning_notifications.warning_notifications_enabled("tui", config)`.
    fn warning_notifications_enabled(&self, home: &Path) -> bool;
    /// `bots.live_delivery.find_canonical_live_owner`; `Err` is discovery uncertainty.
    fn find_canonical_live_owner(&self, home: &Path) -> Result<Option<Value>, String>;
    /// `bots.live_delivery.deliver_to_live_owner`; `Err` leaves the record queued.
    fn deliver_to_live_owner(
        &self,
        home: &Path,
        owner: &Value,
        message: &str,
        delivery_id: &str,
        category: DeliveryCategory,
    ) -> Result<Value, String>;
    /// `agent.redact.redact_sensitive_text(text, force=True)`.
    fn redact(&self, text: &str) -> Result<String, String>;
}

/// Paths already reported at WARNING, so a repeated failure goes to DEBUG.
#[derive(Debug, Default)]
pub struct Warned(Mutex<HashSet<PathBuf>>);

impl Warned {
    /// True on the first call for `path`.
    pub fn newly_warned(&self, path: &Path) -> bool {
        let mut paths = self.0.lock().unwrap_or_else(|e| e.into_inner());
        paths.insert(path.to_path_buf())
    }
}

/// `time.time_ns()` for callers that do not need a reproducible sequence.
pub fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0)
}

/// The pending directory for one profile's cron home.
pub fn pending_root(hermes_home: &Path) -> PathBuf {
    resolve(hermes_home).join(PENDING_DIR)
}

/// `Path.resolve()` for an existing path; otherwise an absolute lexical path.
fn resolve(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_default()
            .join(path)
    };
    fs::canonicalize(&absolute).unwrap_or(absolute)
}

fn log_once(warned: &Warned, path: &Path, warning: &str, debug: &str) {
    if warned.newly_warned(path) {
        log::warn!("{} {}", warning, path.display());
    } else {
        log::debug!("{} {}", debug, path.display());
    }
}

/// Write JSON through a private temp file in the same directory, fsync the
/// file, replace atomically, then fsync the directory (`utils.atomic_json_write`).
fn atomic_json_write(path: &Path, record: &Record) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "record path has no parent")
    })?;
    let stem = path.file_stem().and_then(OsStr::to_str).unwrap_or("record");
    let tmp = dir.join(format!(
        ".{}_{}_{}.tmp",
        stem,
        std::process::id(),
        now_ns()
    ));
    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        let mut file = options.open(&tmp)?;
        let bytes = serde_json::to_vec_pretty(record)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        fs::rename(&tmp, path)?;
        if let Ok(open_dir) = File::open(dir) {
            let _ = open_dir.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// `defer`: park one never-admitted output under its delivery id.
///
/// An existing record (queued or already transferred) keeps its status. Only
/// the job's `id` and `name` are copied, as upstream. `sequence_ns` comes from
/// the caller; `home` is stored as given.
pub fn defer(
    hermes_home: &Path,
    key: &str,
    job: &Value,
    content: &str,
    home: &Path,
    for_failure: bool,
    sequence_ns: i64,
) -> io::Result<()> {
    if key.is_empty()
        || key.starts_with('.')
        || key.contains('/')
        || key.contains('\\')
        || key.contains('\0')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "delivery id must be a plain filename",
        ));
    }
    let root = pending_root(hermes_home);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&root)?;
    let path = root.join(format!("{key}.json"));
    if path.exists() {
        return Ok(());
    }
    let mut job_subset = Record::new();
    if let Some(object) = job.as_object() {
        for field in ["id", "name"] {
            if let Some(value) = object.get(field) {
                job_subset.insert(field.to_owned(), value.clone());
            }
        }
    }
    let mut record = Record::new();
    record.insert("id".to_owned(), Value::String(key.to_owned()));
    record.insert("status".to_owned(), Value::String("queued".to_owned()));
    record.insert("job".to_owned(), Value::Object(job_subset));
    record.insert("content".to_owned(), Value::String(content.to_owned()));
    record.insert("home".to_owned(), Value::String(home.display().to_string()));
    record.insert("for_failure".to_owned(), Value::Bool(for_failure));
    record.insert("sequence".to_owned(), Value::Number(sequence_ns.into()));
    atomic_json_write(&path, &record)
}

fn record_unreadable(path: &Path, warned: &Warned) {
    log_once(
        warned,
        path,
        "Unreadable legacy Bot Chat pending record kept as evidence:",
        "Legacy Bot Chat pending record still unreadable:",
    );
}

fn read_record(path: &Path, warned: &Warned) -> Option<Record> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(_) => {
            record_unreadable(path, warned);
            return None;
        }
    };
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text.strip_prefix('\u{feff}').unwrap_or(text),
        Err(_) => {
            record_unreadable(path, warned);
            return None;
        }
    };
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(record)) => Some(record),
        Ok(_) => {
            record_unreadable(path, warned);
            None
        }
        Err(_) => {
            record_unreadable(path, warned);
            None
        }
    }
}

fn sequence(record: &Record) -> f64 {
    match record.get("sequence") {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// `_queued`: usable JSON objects with `status == "queued"`, oldest first.
pub fn queued(root: &Path, warned: &Warned) -> Vec<(PathBuf, Record)> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(OsStr::to_str) != Some("json") || !path.is_file() {
            continue;
        }
        let Some(record) = read_record(&path, warned) else {
            continue;
        };
        if record.get("status").and_then(Value::as_str) == Some("queued") {
            found.push((path, record));
        }
    }
    found.sort_by(|(left_path, left), (right_path, right)| {
        sequence(left)
            .partial_cmp(&sequence(right))
            .unwrap_or(Ordering::Equal)
            .then_with(|| left_path.file_name().cmp(&right_path.file_name()))
    });
    found
}

fn non_empty_string(record: &Record, field: &str) -> bool {
    record
        .get(field)
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty())
}

/// Python's truthiness for `record.get("job") or {}`.
fn falsy_job(job: Option<&Value>) -> bool {
    match job {
        None | Some(Value::Null) | Some(Value::Bool(false)) => true,
        Some(Value::String(s)) => s.is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        Some(Value::Number(n)) => n.as_f64() == Some(0.0),
        Some(Value::Object(_)) => false,
        Some(Value::Bool(true)) => false,
    }
}

/// `_malformed`: why the record can never be handed off, if there is a reason.
pub fn malformed_reason(record: &Record) -> Option<String> {
    let missing: Vec<&str> = ["id", "home", "content"]
        .into_iter()
        .filter(|field| !non_empty_string(record, field))
        .collect();
    if !missing.is_empty() {
        return Some(format!(
            "malformed legacy bot-chat record (missing {}); not delivered",
            missing.join(", ")
        ));
    }
    if !falsy_job(record.get("job")) && !record.get("job").is_some_and(Value::is_object) {
        return Some(
            "malformed legacy bot-chat record (job is not an object); not delivered".into(),
        );
    }
    None
}

fn set_status(record: &mut Record, status: &str, error: Value) {
    record.insert("status".to_owned(), Value::String(status.to_owned()));
    record.insert("error".to_owned(), error);
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => "None".to_owned(),
        other => other.to_string(),
    }
}

fn redact_payload<S: LegacyServices>(text: &str, services: &S, what: &str) -> String {
    if text.is_empty() {
        return text.to_owned();
    }
    match services.redact(text) {
        Ok(redacted) => redacted,
        Err(_) => {
            log::warn!("Failed to redact secrets from cron {what}");
            REDACTION_FAILURE.to_owned()
        }
    }
}

/// `cron.scheduler_delivery.bot_chat_message`: the inbound turn text.
pub fn bot_chat_message<S: LegacyServices>(job: &Record, content: &str, services: &S) -> String {
    let content = redact_payload(content, services, "bot-chat payload");
    let label = match job.get("name").or_else(|| job.get("id")) {
        Some(value) => scalar_text(value),
        None => "?".to_owned(),
    };
    let name = redact_payload(&label, services, "job name");
    format!(
        "[Cronjob \"{name}\" output — scheduled job, not the user. Review it, act on anything that needs action, and summarize for the chat.]\n\n{content}"
    )
}

/// `_dispose`: decide one queued record in place.
pub fn dispose<S: LegacyServices>(
    path: &Path,
    record: &mut Record,
    services: &S,
    warned: &Warned,
) -> Disposition {
    if let Some(reason) = malformed_reason(record) {
        set_status(record, "ambiguous", Value::String(reason));
        return Disposition::Disposed;
    }

    let home = resolve(Path::new(record["home"].as_str().unwrap_or_default()));
    let for_failure = record.get("for_failure").and_then(Value::as_bool).unwrap_or(false);
    if !home.join("state.db").is_file() {
        set_status(
            record,
            "ambiguous",
            Value::String(format!(
                "bot-chat delivery target no longer exists: {}",
                home.display()
            )),
        );
        return Disposition::Disposed;
    }
    if for_failure && !services.warning_notifications_enabled(&home) {
        set_status(record, "suppressed", Value::Null);
        return Disposition::Disposed;
    }

    let owner = match services.find_canonical_live_owner(&home) {
        Err(_) => return Disposition::Deferred,
        Ok(None) => return Disposition::Deferred,
        Ok(Some(owner)) => owner,
    };
    let job = match record.get("job").and_then(Value::as_object) {
        Some(job) => job.clone(),
        None => Record::new(),
    };
    let content = record["content"].as_str().unwrap_or_default();
    let id = record["id"].as_str().unwrap_or_default();
    let message = bot_chat_message(&job, content, services);
    let category = if for_failure {
        DeliveryCategory::Diagnostic
    } else {
        DeliveryCategory::Result
    };
    let receipt = match services.deliver_to_live_owner(&home, &owner, &message, id, category) {
        Ok(receipt) => receipt,
        Err(_) => {
            log_once(
                warned,
                path,
                "Legacy Bot Chat pending record not handed off yet:",
                "Legacy Bot Chat pending record still not handed off:",
            );
            return Disposition::Deferred;
        }
    };
    let receipt_status = receipt
        .get("status")
        .and_then(Value::as_str)
        .map(|s| Value::String(s.to_owned()))
        .unwrap_or(Value::Null);
    record.insert("status".to_owned(), Value::String("transferred".to_owned()));
    record.insert("error".to_owned(), Value::Null);
    record.insert("receipt_status".to_owned(), receipt_status);
    Disposition::Disposed
}

/// `drain_legacy_pending`: admit queued records without stopping the tick.
///
/// Each record is isolated: an unreadable file is kept as evidence, a failed
/// hand-off leaves that record queued, and a write failure leaves it queued too.
pub fn drain_legacy_pending<S: LegacyServices>(
    hermes_home: &Path,
    services: &S,
    warned: &Warned,
) {
    let root = pending_root(hermes_home);
    if !root.is_dir() {
        return;
    }
    for (path, mut record) in queued(&root, warned) {
        if dispose(&path, &mut record, services, warned) == Disposition::Deferred {
            continue;
        }
        if atomic_json_write(&path, &record).is_err() {
            log_once(
                warned,
                &path,
                "Legacy Bot Chat pending record left queued:",
                "Legacy Bot Chat pending record still queued:",
            );
            continue;
        }
        let name = path.file_name().map(OsStr::to_string_lossy).unwrap_or_default();
        let status = record.get("status").and_then(Value::as_str).unwrap_or("");
        log::info!("Legacy Bot Chat pending record {name} -> {status}");
    }
}
