//! Persisted per-session restart-failure counters (`.restart_failure_counts`, #7536).
//!
//! PARITY: `gateway/stuck_loop_counts.py` @ a6d60ed (whole module).
//!
//! Every load/mutate/save runs under one process-global lock: session completions
//! clear their counter from worker threads concurrently, and an unserialized
//! pair rewrites a stale snapshot that resurrects the other session's counter.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::{Number, Value};

use hermes_constants::get_hermes_home;

const COUNTS_FILE: &str = ".restart_failure_counts";

// Nothing re-acquires it while held, so a plain Lock suffices.
static COUNTS_LOCK: Mutex<()> = Mutex::new(());
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// PARITY: runner `_stuck_loop_counts_path` — the file lives in the active
/// Hermes home, so profile overrides resolve to that profile's counters.
pub fn counts_path() -> PathBuf {
    get_hermes_home().join(COUNTS_FILE)
}

/// PARITY: `read_json_or_empty` — missing, unreadable, malformed and non-object
/// documents all become an empty counter map. A UTF-8 BOM is tolerated.
fn read_counts(path: &Path) -> BTreeMap<String, Value> {
    let Ok(raw) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::Object(map)) => map.into_iter().collect(),
        _ => BTreeMap::new(),
    }
}

/// PARITY: `atomic_json_write(path, counts, indent=None)` — compact JSON,
/// temp file beside the target, fsync, then atomic replace. The temp name is
/// unique per process and per write; the global lock covers the read/modify/
/// write pair, not just this call.
fn write_counts(path: &Path, counts: &BTreeMap<String, Value>) -> io::Result<()> {
    let payload = serde_json::to_vec(counts).map_err(io::Error::other)?;
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(
        ".{stem}_{}_{}.tmp",
        std::process::id(),
        TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> io::Result<()> {
        let permissions = fs::metadata(path).ok().map(|m| m.permissions());
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        if let Some(permissions) = permissions {
            fs::set_permissions(&tmp, permissions)?;
        }
        file.write_all(&payload)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Python `counts.get(key, 0) + 1`; a non-numeric stored value raises in
/// upstream and cancels that write, so return None for the same case.
fn bump_count(current: Option<&Value>) -> Option<Value> {
    let Some(current) = current else {
        return Some(Value::Number(Number::from(1)));
    };
    let Value::Number(number) = current else {
        return None;
    };
    let next = if let Some(i) = number.as_i64() {
        Number::from(i.checked_add(1)?)
    } else if let Some(u) = number.as_u64() {
        Number::from(u.checked_add(1)?)
    } else {
        Number::from_f64(number.as_f64()? + 1.0)?
    };
    Some(Value::Number(next))
}

/// PARITY: `increment_restart_failure_counts` (upstream lines 18-27).
/// Sessions that are no longer active are dropped from the snapshot.
pub fn increment_restart_failure_counts<'a>(
    path: &Path,
    active_session_keys: impl IntoIterator<Item = &'a str>,
) {
    let _guard = COUNTS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let counts = read_counts(path);
    let mut updated = BTreeMap::new();
    for key in active_session_keys {
        let Some(next) = bump_count(counts.get(key)) else {
            return;
        };
        updated.insert(key.to_string(), next);
    }
    if let Err(err) = write_counts(path, &updated) {
        log::debug!(
            "Could not write restart-failure counters to {}: {err}",
            path.display()
        );
    }
}

/// PARITY: `clear_restart_failure_count` (upstream lines 29-46). A missing
/// key is a no-op; the last clear unlinks the counter file.
pub fn clear_restart_failure_count(path: &Path, session_key: &str) {
    let _guard = COUNTS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut counts = read_counts(path);
    if counts.remove(session_key).is_none() {
        return;
    }
    let result = if counts.is_empty() {
        match fs::remove_file(path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
            other => other,
        }
    } else {
        write_counts(path, &counts)
    };
    if let Err(err) = result {
        log::debug!(
            "Could not clear restart-failure counter in {}: {err}",
            path.display()
        );
    }
}
