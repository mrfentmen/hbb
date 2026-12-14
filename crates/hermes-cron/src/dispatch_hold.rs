//! Gateway-drain dispatch hold and one-shot grace extension.
//!
//! PARITY: `cron/dispatch_hold.py` @ a6d60ed. Upstream behavior test:
//! `tests/cron/test_oneshot_due_during_drain_hold.py`.
//!
//! While the gateway drains, each held tick stamps `<cron_dir>/dispatch_held.json`
//! with `since` (first held tick of this process) and `last` (latest tick). A
//! one-shot that came due inside that hold counts its grace from the hold's end
//! instead of its due time, so a drain that outlasts the grace does not retire
//! the reminder. A hold whose gateway never returned still retires it.
//!
//! Upstream resolves the cron directory from process context
//! (`_current_cron_store`, `_profile_cron_scope`). This module takes the
//! resolved cron directory as an argument; the caller owns the profile scope.
//! The wall-clock read is likewise moved to the caller: `note_held` takes the
//! instant explicitly so the ticker can stamp a deterministic time.
//! `atomic_json_write` is a local temp-file + fsync + rename here because
//! `hermes-utils` is not a dependency of this crate.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;

/// `_FILE` (`cron/dispatch_hold.py:25`).
pub const FILE_NAME: &str = "dispatch_held.json";
/// `TICK_SLACK_SECONDS` (`cron/dispatch_hold.py:27`): a held tick refreshes
/// `last` only once per ticker interval; the hold may have lasted longer.
pub const TICK_SLACK_SECONDS: f64 = 60.0;
/// `MAX_EXTENSION_SECONDS` (`cron/dispatch_hold.py:29`): an external drain has
/// no time limit, so a one-shot due hours into it must stay stale.
pub const MAX_EXTENSION_SECONDS: f64 = 1800.0;

/// `_hold_since` (`cron/dispatch_hold.py:32`): this process's ongoing holds,
/// keyed by cron directory so a failed write cannot reset `since`.
static HOLD_SINCE: OnceLock<Mutex<HashMap<PathBuf, f64>>> = OnceLock::new();
static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// The on-disk hold record (`{"since": ..., "last": ...}`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DispatchHold {
    pub since: f64,
    pub last: f64,
}

fn holds() -> &'static Mutex<HashMap<PathBuf, f64>> {
    HOLD_SINCE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_holds() -> std::sync::MutexGuard<'static, HashMap<PathBuf, f64>> {
    holds().lock().unwrap_or_else(|err| err.into_inner())
}

/// Python `time.time()` for callers that do not inject a tick time.
pub fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs_f64())
        .unwrap_or(0.0)
}

/// Python `float()` for the JSON scalars the sidecar may carry.
fn py_float(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// `read` (`cron/dispatch_hold.py:69-75`): missing, unreadable, corrupt or
/// incomplete sidecars are a normal "no hold", never an error. A UTF-8 BOM is
/// tolerated, as upstream's `utf-8-sig` read does.
pub fn read(cron_dir: &Path) -> Option<DispatchHold> {
    let text = fs::read_to_string(cron_dir.join(FILE_NAME)).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let data: Value = serde_json::from_str(text).ok()?;
    Some(DispatchHold {
        since: py_float(data.get("since")?)?,
        last: py_float(data.get("last")?)?,
    })
}

/// The `utils.atomic_json_write` half of `note_held`: temp file in the same
/// directory, fsync, atomic rename. An unwritable store is reported by the
/// tick itself, so the error is intentionally dropped by `note_held`.
fn write(cron_dir: &Path, hold: &DispatchHold) -> std::io::Result<()> {
    let path = cron_dir.join(FILE_NAME);
    let tmp = path.with_file_name(format!(
        ".{}.{}.{}",
        FILE_NAME,
        std::process::id(),
        TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let bytes = serde_json::to_vec_pretty(hold).map_err(std::io::Error::other)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// `note_held` (`cron/dispatch_hold.py:35-51`): stamp this held tick. A hold
/// already in this process keeps its `since`; a fresh process continues a
/// recent hold from another process, but starts a new one past the slack.
pub fn note_held(cron_dir: &Path, now: f64) {
    let mut holds = lock_holds();
    let since = match holds.get(cron_dir) {
        Some(since) => *since,
        None => {
            let since = match read(cron_dir) {
                Some(held) if now - held.last <= 2.0 * TICK_SLACK_SECONDS => held.since,
                _ => now,
            };
            holds.insert(cron_dir.to_path_buf(), since);
            since
        }
    };
    drop(holds);
    let _ = write(cron_dir, &DispatchHold { since, last: now });
}

/// `note_dispatching` (`cron/dispatch_hold.py:53-57`): dispatch resumed for
/// this cron directory, so this process's hold on it has ended.
pub fn note_dispatching(cron_dir: &Path) {
    lock_holds().remove(cron_dir);
}

/// `note_held_profiles` (`cron/dispatch_hold.py:60-67`): stamp every profile
/// home a multiplex ticker serves. The caller resolves each home's cron scope;
/// the upstream `(name, home)` name is unused and is not carried here.
pub fn note_held_profiles(homes: impl IntoIterator<Item = PathBuf>, now: f64) {
    for home in homes {
        note_held(&home.join("cron"), now);
    }
}

/// `grace_starts_at` (`cron/dispatch_hold.py:77-85`): when a one-shot due at
/// `due_at` starts its `grace`. Only a one-shot due inside the hold — and no
/// more than `MAX_EXTENSION_SECONDS` before its end — is extended. Every
/// bound is inclusive; the result is never earlier than the due time.
pub fn grace_starts_at(cron_dir: &Path, due_at: f64, grace: f64) -> f64 {
    match read(cron_dir) {
        Some(held)
            if held.since - grace <= due_at
                && due_at <= held.last + TICK_SLACK_SECONDS
                && due_at >= held.last - MAX_EXTENSION_SECONDS =>
        {
            due_at.max(held.last + TICK_SLACK_SECONDS)
        }
        _ => due_at,
    }
}
