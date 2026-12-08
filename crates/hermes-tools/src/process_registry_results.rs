//! Bounded, profile-local receipts for completed terminal processes.
//!
//! PARITY: `terminal_backends/process_registry_results.py` @ a6d60ed (130
//! lines). Receipts are read through process_manage, never replayed as
//! notifications or adopted as live PIDs. Each producer writes its own file
//! so independent one-shot parents cannot overwrite each other's results.
//!
//! Seams (same pattern as the other hermes-tools modules):
//! - [`LineageTip`] replaces `persistence.lineage.tip(parent)`. The gateway,
//!   which owns the state handle, supplies the resolver; [`NoLineage`] is the
//!   honest "no state DB available" default (direct-owner match still works).
//! - [`set_hosted_probe`] replaces `hosted_scope()`; default false.
//! - `HERMES_SESSION_ID` is read from the environment at call time, matching
//!   upstream's `get_session_env`.
//! - Redaction uses this crate's real [`crate::guard::redact_secrets`]. The
//!   larger tables in hermes-logging are not a dependency here; both strip
//!   the shaped `sk-` secret the upstream receipt tests assert on.
//!
//! DIVERGENCE: Python's `ProcessSession` is replaced by the plain data
//! carrier [`ReceiptSession`]; `session._completion_event.set()` becomes the
//! `completed` flag. The `_in`/`_at` entry points take an explicit directory
//! (and clock) so the filesystem contract is testable without global env
//! mutation; the wrappers use `get_hermes_home()/logs/process-results`.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use serde_json::{json, Map, Value};

/// Jobs can take days: retention is measured from completion (mtime), not start.
pub const RESULT_RETENTION_SECONDS: u64 = 7 * 24 * 60 * 60;
pub const MAX_RETAINED_RESULTS: usize = 64;
/// PARITY: `process_registry.MAX_OUTPUT_CHARS` (rolling output buffer).
pub const MAX_OUTPUT_CHARS: usize = 200_000;

/// PARITY: `_RESULT_FIELDS` — the fixed receipt field set.
pub const RESULT_FIELDS: [&str; 12] = [
    "id",
    "command",
    "cwd",
    "task_id",
    "owner_task_id",
    "session_key",
    "parent_session_id",
    "started_at",
    "exit_code",
    "completion_reason",
    "termination_source",
    "notify_on_complete",
];

/// A completed process receipt. Fields not needed as typed values stay as
/// `Value` so the JSON round-trip preserves upstream's exact shapes (nulls,
/// numbers, strings) without inventing conversions.
pub struct ReceiptSession {
    pub id: String,
    pub command: String,
    pub cwd: Value,
    pub task_id: Value,
    pub owner_task_id: Value,
    pub session_key: Value,
    pub parent_session_id: Option<String>,
    pub started_at: Value,
    pub exit_code: Value,
    pub completion_reason: Value,
    pub termination_source: Value,
    pub notify_on_complete: Value,
    pub output: String,
    pub sandbox_key: String,
    pub exited: bool,
    /// Mirrors `session._completion_event.set()` on restore.
    pub completed: bool,
}

impl Default for ReceiptSession {
    fn default() -> Self {
        Self {
            id: String::new(),
            command: String::new(),
            cwd: json!(""),
            task_id: Value::Null,
            owner_task_id: Value::Null,
            session_key: json!(""),
            parent_session_id: None,
            started_at: json!(0.0),
            exit_code: Value::Null,
            completion_reason: json!(""),
            termination_source: json!(""),
            notify_on_complete: json!(false),
            output: String::new(),
            sandbox_key: String::new(),
            exited: false,
            completed: false,
        }
    }
}

impl ReceiptSession {
    fn to_record(&self) -> Map<String, Value> {
        let mut record = Map::new();
        record.insert("id".into(), json!(self.id));
        record.insert("command".into(), json!(self.command));
        record.insert("cwd".into(), self.cwd.clone());
        record.insert("task_id".into(), self.task_id.clone());
        record.insert("owner_task_id".into(), self.owner_task_id.clone());
        record.insert("session_key".into(), self.session_key.clone());
        record.insert(
            "parent_session_id".into(),
            match &self.parent_session_id {
                Some(id) => json!(id),
                None => Value::Null,
            },
        );
        record.insert("started_at".into(), self.started_at.clone());
        record.insert("exit_code".into(), self.exit_code.clone());
        record.insert("completion_reason".into(), self.completion_reason.clone());
        record.insert("termination_source".into(), self.termination_source.clone());
        record.insert("notify_on_complete".into(), self.notify_on_complete.clone());
        record
    }
}

/// Last *n* characters of output with ANSI stripped. The buffer is masked as
/// it fills upstream, so this cut cannot split a registered secret.
///
/// PARITY: `output_tail` (lines 30-33). Python's `s[-0:]` is the whole string;
/// n == 0 keeps that quirk.
pub fn output_tail(output: &str, n: usize) -> String {
    let tail = if n == 0 {
        output.to_string()
    } else {
        tail_chars(output, n)
    };
    crate::ansi_strip::strip_ansi(&tail)
}

fn tail_chars(text: &str, n: usize) -> String {
    let count = text.chars().count();
    if n >= count {
        text.to_string()
    } else {
        text.chars().skip(count - n).collect()
    }
}

/// `$HERMES_HOME/logs/process-results` (not created).
pub fn results_dir() -> PathBuf {
    hermes_constants::get_hermes_home()
        .join("logs")
        .join("process-results")
}

/// Prune by completion time (mtime), then cap at `max`; returns kept paths,
/// newest first. Independent producers own distinct files, so no writer is
/// overwritten. Missing directory is an empty view, not an error.
///
/// PARITY: `_result_paths` (lines 36-53).
pub fn result_paths_at(
    dir: &Path,
    now: SystemTime,
    retention_secs: u64,
    max: usize,
) -> Vec<PathBuf> {
    let cutoff = now
        .checked_sub(Duration::from_secs(retention_secs))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut retained: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(OsStr::to_str) else {
            continue;
        };
        if !(name.starts_with("proc_") && name.ends_with(".json")) {
            continue;
        }
        let Ok(modified) = fs::metadata(&path).and_then(|m| m.modified()) else {
            continue; // Another producer pruned it.
        };
        if modified < cutoff {
            let _ = fs::remove_file(&path);
        } else {
            retained.push((modified, path));
        }
    }
    retained.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    for (_, path) in retained.iter().skip(max) {
        let _ = fs::remove_file(path);
    }
    retained.truncate(max);
    retained.into_iter().map(|(_, path)| path).collect()
}

/// PARITY: `_result_paths` with the live clock and pinned limits.
pub fn result_paths(dir: &Path) -> Vec<PathBuf> {
    result_paths_at(
        dir,
        SystemTime::now(),
        RESULT_RETENTION_SECONDS,
        MAX_RETAINED_RESULTS,
    )
}

fn make_user_dir(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// `record["id"]` must be a safe single filename stem: it is validated on
/// restore too (`proc_[\w]+`), and ids are generated as `proc_<hex>`.
pub fn valid_id(id: &str) -> bool {
    match id.strip_prefix("proc_") {
        Some(rest) => {
            !rest.is_empty() && rest.chars().all(|c| c == '_' || c.is_alphanumeric())
        }
        None => false,
    }
}

/// Retain a completion receipt under this profile's logs. A hosted agent's
/// process leaves no local receipt. Live-output opt-out must not persist raw
/// credentials, so output is capped before redaction and both output and
/// command are redacted with force (the crate redactor is unconditional).
///
/// PARITY: `save_completed_result` (lines 56-79). OSError is surfaced to the
/// caller instead of swallowed; the wrapper logs it and preserves live
/// delivery without claiming durability.
pub fn save_completed_result_in(
    session: &ReceiptSession,
    dir: &Path,
) -> std::io::Result<()> {
    if !session.sandbox_key.is_empty() {
        return Ok(());
    }
    if !valid_id(&session.id) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "receipt id is not a safe proc_ filename stem",
        ));
    }
    let mut record = session.to_record();
    let capped = tail_chars(&session.output, MAX_OUTPUT_CHARS);
    record.insert(
        "output".into(),
        json!(crate::guard::redact_secrets(&capped)),
    );
    record.insert(
        "command".into(),
        json!(crate::guard::redact_secrets(&session.command)),
    );

    make_user_dir(dir)?;
    let path = dir.join(format!("{}.json", session.id));
    hermes_utils::atomic_json_write(&path, &Value::Object(record), 2, Some(0o600), false)?;
    let _ = result_paths(dir);
    Ok(())
}

/// Production entry point: write under `$HERMES_HOME/logs/process-results`.
pub fn save_completed_result(session: &ReceiptSession) -> std::io::Result<()> {
    let outcome = save_completed_result_in(session, &results_dir());
    if let Err(err) = &outcome {
        log::warn!("Could not retain completed process result {}: {err}", session.id);
    }
    outcome
}

/// Replace `persistence.lineage.tip(session_id)`: the live end of a session's
/// compression chain, or None when no state handle is available.
pub trait LineageTip {
    fn tip(&self, session_id: &str) -> Option<String>;
}

/// Honest default when the state DB is unavailable: only a direct owner
/// match counts. Callers with a state handle pass a real resolver.
#[derive(Default)]
pub struct NoLineage;

impl LineageTip for NoLineage {
    fn tip(&self, _session_id: &str) -> Option<String> {
        None
    }
}

static HOSTED_PROBE: OnceLock<Mutex<Option<fn() -> bool>>> = OnceLock::new();

/// Wire (or clear) the `terminal_backends.hosted_scope` probe.
pub fn set_hosted_probe(probe: Option<fn() -> bool>) {
    let slot = HOSTED_PROBE.get_or_init(|| Mutex::new(None));
    *slot.lock().unwrap_or_else(|err| err.into_inner()) = probe;
}

/// True when a hosted agent owns the current session (no local receipts).
pub fn hosted_scope() -> bool {
    HOSTED_PROBE
        .get()
        .and_then(|slot| slot.lock().ok())
        .and_then(|guard| (*guard).map(|probe| probe()))
        .unwrap_or(false)
}

/// PARITY: `_owns_result` (lines 82-92). A receipt is readable by its direct
/// owner or by the live tip of the owner's lineage.
pub fn owns_result(owner: &str, parent: Option<&str>, lineage: &dyn LineageTip) -> bool {
    let Some(parent) = parent.filter(|id| !id.is_empty()) else {
        return false;
    };
    if parent == owner {
        return true;
    }
    lineage.tip(parent).as_deref() == Some(owner)
}

fn req_str(record: &Map<String, Value>, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn session_from_record(
    record: &Map<String, Value>,
    sandbox_key: String,
    output: String,
) -> Option<ReceiptSession> {
    if RESULT_FIELDS.iter().any(|key| !record.contains_key(*key)) {
        return None;
    }
    Some(ReceiptSession {
        id: req_str(record, "id")?,
        command: req_str(record, "command")?,
        cwd: record["cwd"].clone(),
        task_id: record["task_id"].clone(),
        owner_task_id: record["owner_task_id"].clone(),
        session_key: record["session_key"].clone(),
        parent_session_id: req_str(record, "parent_session_id"),
        started_at: record["started_at"].clone(),
        exit_code: record["exit_code"].clone(),
        completion_reason: record["completion_reason"].clone(),
        termination_source: record["termination_source"].clone(),
        notify_on_complete: record["notify_on_complete"].clone(),
        output,
        sandbox_key,
        exited: true,
        completed: true,
    })
}

/// Restore read-only snapshots from `dir`; no process handles, watchers, or
/// queue events. Pruning happens on every read (the expiry contract).
///
/// PARITY: `load_completed_results` (lines 95-130). BOM (`utf-8-sig`) is
/// accepted for receipts written by older producers.
pub fn load_completed_results_in(
    prefix: &str,
    dir: &Path,
    owner: &str,
    hosted: bool,
    lineage: &dyn LineageTip,
) -> BTreeMap<String, ReceiptSession> {
    let mut results = BTreeMap::new();
    if owner.is_empty() || hosted {
        return results;
    }
    for path in result_paths(dir) {
        let Some(stem) = path.file_stem().and_then(OsStr::to_str) else {
            continue;
        };
        if !stem.starts_with(prefix) {
            continue;
        }
        let Ok(raw) = fs::read(&path) else {
            continue;
        };
        // read_text(encoding="utf-8-sig") strips a leading BOM.
        let bytes: &[u8] = if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
            &raw[3..]
        } else {
            &raw
        };
        let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
            continue;
        };
        let Some(record) = value.as_object() else {
            continue;
        };
        let Some(id) = req_str(record, "id") else {
            continue;
        };
        if id != stem || !valid_id(&id) {
            continue;
        }
        if !owns_result(
            owner,
            record.get("parent_session_id").and_then(Value::as_str),
            lineage,
        ) {
            continue;
        }
        let Some(output) = req_str(record, "output") else {
            continue;
        };
        let sandbox_key = record
            .get("sandbox_key")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let Some(session) = session_from_record(record, sandbox_key, output) else {
            continue;
        };
        results.insert(id, session);
    }
    results
}

/// Production entry point: session id from env, hosted probe from the gateway,
/// explicit directory. Reading never opens or creates the state DB here.
pub fn load_completed_results(
    prefix: &str,
    lineage: &dyn LineageTip,
) -> BTreeMap<String, ReceiptSession> {
    let owner = std::env::var("HERMES_SESSION_ID").unwrap_or_default();
    load_completed_results_in(prefix, &results_dir(), &owner, hosted_scope(), lineage)
}
