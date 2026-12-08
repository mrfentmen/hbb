//! Which runtime records name the gateway that holds `gateway.lock` right now.
//!
//! PARITY: `gateway/status_pid_records.py` @ a6d60ed (whole module).
//!
//! `gateway.status.get_running_pid_identity_strict` validates the PID file and the
//! lock record against one live process. The PID file is advisory beside a HELD
//! lock: a launch-service gateway keeps serving after `gateway.pid` was unlinked
//! (#110166), and `gateway run --replace` can leave the previous gateway's PID
//! file behind (#143331). That leftover names a different process instance (its
//! own start time) that is gone or whose PID was recycled; comparing it with the
//! lock aborted every following `hermes update` at the Windows gateway pause
//! stage until the file was removed by hand.
//!
//! A PID file claiming the lock holder's own start time under another PID is not
//! a leftover but garbled state, so it still reaches the comparison and fails
//! closed; so does a PID file naming another LIVE instance.
//!
//! LAYERING NOTE: upstream imports `_read_pid_record`, `_pid_from_record`,
//! `_start_times_agree`, `_pid_exists` and `_get_process_start_time` from
//! `gateway.status`. The record helpers are reproduced here because they are
//! pure logic; the two live-process probes are supplied by the caller so this
//! module never invents a platform identity source. `pid_exists` must report a
//! live process (zombies are dead, as upstream `status._pid_exists` does), and
//! `process_start_time` must return the same fingerprint source as the records.

use std::fs;
use std::path::Path;

use serde_json::{json, Value};

/// PARITY: `status._read_pid_record(pid_path)` / `_read_json_file(..., bare_pid_ok=True)`
/// (status.py 829-863). Empty, unreadable, non-UTF-8 or non-object files give
/// `None`; a bare integer PID becomes `{"pid": N}`. Empty objects normalize to
/// `None` too: Python `all(records)` and `if pid_record` treat them as absent.
pub fn read_pid_record(pid_path: &Path) -> Option<Value> {
    let raw = fs::read_to_string(pid_path).ok()?;
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw).trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(value) = serde_json::from_str::<Value>(raw) {
        return match value {
            Value::Object(map) if !map.is_empty() => Some(Value::Object(map)),
            Value::Number(number) if number.is_i64() || number.is_u64() => {
                Some(json!({ "pid": number }))
            }
            // Python `isinstance(True, int)` is True, so a bare `true` is pid 1.
            Value::Bool(flag) => Some(json!({ "pid": flag })),
            _ => None,
        };
    }
    raw.parse::<i64>().ok().map(|pid| json!({ "pid": pid }))
}

/// PARITY: `status._pid_from_record` (status.py 870-874).
pub fn pid_from_record(record: Option<&Value>) -> Option<i64> {
    match record?.get("pid")? {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|value| value as i64)),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        Value::Bool(flag) => Some(i64::from(*flag)),
        _ => None,
    }
}

fn normalized(record: Option<&Value>) -> Option<Value> {
    match record {
        Some(Value::Object(map)) if !map.is_empty() => Some(Value::Object(map.clone())),
        _ => None,
    }
}

fn start_time(record: Option<&Value>) -> Option<f64> {
    match record?.get("start_time")? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        Value::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// PARITY: `status._start_times_agree` (status.py 446-449). Junk values are
/// rejected by [`start_time`] before reaching this, matching the `except
/// (TypeError, ValueError): return False` arm in the caller.
fn start_times_agree(current: f64, recorded: &[f64]) -> bool {
    if current <= 0.0 {
        return false;
    }
    for value in recorded {
        if *value <= 0.0 || (*value - current).abs() > 0.001 {
            return false;
        }
    }
    true
}

/// PARITY: `names_a_previous_gateway` (upstream lines 36-52).
pub fn names_a_previous_gateway(
    pid_record: Option<&Value>,
    lock_record: Option<&Value>,
    pid_exists: &dyn Fn(i64) -> bool,
    process_start_time: &dyn Fn(i64) -> Option<f64>,
) -> bool {
    let Some(pid) = pid_from_record(pid_record) else {
        return false;
    };
    let Some(recorded) = start_time(pid_record) else {
        return false;
    };
    let Some(held) = start_time(lock_record) else {
        return false;
    };
    if pid <= 0 || start_times_agree(held, &[recorded]) {
        return false;
    }
    if !pid_exists(pid) {
        return true;
    }
    process_start_time(pid).is_some_and(|live| !start_times_agree(live, &[recorded]))
}

/// PARITY: `strict_identity_records` (upstream lines 23-33). The returned slots
/// stand in for Python's tuple of truthy records: a `None` slot is what makes
/// `all(records)` fail, so a malformed PID file beside a held lock still aborts.
pub fn strict_identity_records(
    pid_path: &Path,
    lock_record: Option<&Value>,
    pid_file_exists: bool,
    pid_exists: &dyn Fn(i64) -> bool,
    process_start_time: &dyn Fn(i64) -> Option<f64>,
) -> Vec<Option<Value>> {
    let lock = normalized(lock_record);
    if !pid_file_exists {
        return vec![lock];
    }
    let pid = read_pid_record(pid_path);
    let previous = if let (Some(pid), Some(lock)) = (pid.as_ref(), lock.as_ref()) {
        names_a_previous_gateway(Some(pid), Some(lock), pid_exists, process_start_time)
    } else {
        false
    };
    if previous {
        vec![lock]
    } else {
        vec![pid, lock]
    }
}
