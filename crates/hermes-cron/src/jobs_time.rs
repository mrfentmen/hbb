//! Per-job `timezone` and `grace_minutes` knobs (`cron/jobs_time.py` @ a6d60ed).
//!
//! PARITY: `cron/jobs_time.py` (178 lines) @ a6d60ed. Upstream behavior tests:
//! `tests/cron/test_jobs_time.py`.
//!
//! A job may pin its own IANA `timezone` (its cron expression is then that
//! zone's wall clock, independent of the profile zone) and a `grace_minutes`
//! override for the catch-up window. `0` is a real value ("never catch up")
//! that must not collapse into unset, and a corrupt persisted zone degrades
//! to the profile zone (warned once) instead of breaking the tick.
//!
//! Inputs arrive as `serde_json::Value` because the knobs live in the job's
//! JSON record; see `jobs_tristate` for the same seam.
//!
//! Divergences (RULES §2):
//! - IANA validation uses the bundled `chrono-tz` database instead of the
//!   host `zoneinfo`; unknown names are still rejected before storage.
//! - Digit checks are ASCII-only; Python `str.isdigit` accepts some Unicode
//!   digits that are rejected here as non-numeric.
//! - `oneshot_instant` with no pinned zone reads a naive stamp as
//!   machine-local wall time, matching upstream `_ensure_aware` (naive read
//!   as system-local, then converted); the returned instant is identical.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde_json::{Map, Value};

use crate::error::CronError;
use crate::tz::Zone;

/// `TIMEZONE_KEY` (`cron/jobs_time.py:24`): job-record key for the IANA pin.
pub const TIMEZONE_KEY: &str = "timezone";

/// `GRACE_KEY` (`cron/jobs_time.py:25`): job-record key for the override.
pub const GRACE_KEY: &str = "grace_minutes";

/// `MIN_GRACE_MINUTES` (`cron/jobs_time.py:29`): `0` never catches up.
pub const MIN_GRACE_MINUTES: i64 = 0;

/// `MAX_GRACE_MINUTES` (`cron/jobs_time.py:31`): a day is the most a late run
/// can usefully be.
pub const MAX_GRACE_MINUTES: i64 = 24 * 60;

/// Warn-once set (`cron/jobs_time.py:34-47`): a corrupt persisted value logs
/// once per distinct value instead of on every 60s scan.
static WARNED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn warned() -> &'static Mutex<HashSet<String>> {
    WARNED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// `reset_warning_state` (`cron/jobs_time.py:38-40`): forget warned values
/// (tests, config reloads).
pub fn reset_warning_state() {
    if let Ok(mut set) = warned().lock() {
        set.clear();
    }
}

fn warn_once(kind: &str, value_repr: &str, detail: &str) {
    let key = format!("{kind}:{value_repr}");
    let first = match warned().lock() {
        Ok(mut set) => set.insert(key),
        Err(_) => false,
    };
    if first {
        log::warn!(
            "Job {kind} {value_repr} is invalid ({detail}); falling back to the profile setting. Fix or clear it with `hermes cron edit`."
        );
    }
}

/// Python `type(x).__name__` for the JSON scalar types that reach a knob.
fn json_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.as_i64().is_some() || n.as_u64().is_some() {
                "int"
            } else {
                "float"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// Python `repr` for a knob value in error text: strings render single-quoted
/// (`'soon'`), matching `{value!r}` upstream.
fn py_repr(value: &Value) -> String {
    match value {
        Value::String(s) => format!("'{s}'"),
        _ => value.to_string(),
    }
}

fn whole_number_error(value: &Value) -> CronError {
    CronError::InvalidJob(format!(
        "grace_minutes must be a whole number of minutes, not {}.",
        py_repr(value)
    ))
}

fn check_grace_range(minutes: i128) -> Result<Option<i64>, CronError> {
    if minutes < MIN_GRACE_MINUTES as i128 || minutes > MAX_GRACE_MINUTES as i128 {
        return Err(CronError::InvalidJob(format!(
            "grace_minutes must be between {MIN_GRACE_MINUTES} and {MAX_GRACE_MINUTES} (0 = never catch up), got {minutes}."
        )));
    }
    Ok(Some(minutes as i64))
}

/// `normalize_timezone` (`cron/jobs_time.py:50-72`): validate a job's
/// `timezone` and return the canonical IANA key.
///
/// `None`/blank means "inherit the profile timezone", stored as an absent
/// key. Anything that is not a resolvable IANA zone raises before the record
/// is written, so a typo can never reach the tick loop.
pub fn normalize_timezone(value: &Value) -> Result<Option<String>, CronError> {
    match value {
        Value::Null => Ok(None),
        Value::String(s) => {
            let name = s.trim();
            if name.is_empty() {
                return Ok(None);
            }
            match name.parse::<Tz>() {
                Ok(tz) => Ok(Some(tz.name().to_owned())),
                Err(_) => Err(CronError::InvalidJob(format!(
                    "Unknown timezone '{name}'. Use an IANA key from `zoneinfo.available_timezones()`, e.g. 'Asia/Hong_Kong'."
                ))),
            }
        }
        other => Err(CronError::InvalidJob(format!(
            "timezone must be an IANA name such as 'Asia/Hong_Kong', not {}.",
            json_type_name(other)
        ))),
    }
}

/// `normalize_grace_minutes` (`cron/jobs_time.py:75-108`): validate a job's
/// `grace_minutes` override; `None` means "use the computed window".
///
/// `0` is a real value (never catch up) and must never collapse into absent;
/// bools are rejected explicitly because `0 == False` in Python.
pub fn normalize_grace_minutes(value: &Value) -> Result<Option<i64>, CronError> {
    match value {
        Value::Null => Ok(None),
        Value::Bool(_) => Err(CronError::InvalidJob(
            "grace_minutes must be a whole number of minutes (0 = never catch up), not a boolean."
                .to_owned(),
        )),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                return check_grace_range(i as i128);
            }
            if let Some(u) = n.as_u64() {
                return check_grace_range(u as i128);
            }
            match n.as_f64() {
                Some(f) if f.fract() == 0.0 => check_grace_range(f as i128),
                _ => Err(whole_number_error(value)),
            }
        }
        Value::String(s) => {
            let text = s.trim();
            if text.is_empty() {
                return Ok(None);
            }
            let digits = text.trim_start_matches(|c| c == '+' || c == '-');
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(whole_number_error(value));
            }
            match text.parse::<i128>() {
                Ok(minutes) => check_grace_range(minutes),
                Err(_) => Err(whole_number_error(value)),
            }
        }
        _ => Err(whole_number_error(value)),
    }
}

/// `zone_for_job` (`cron/jobs_time.py:111-133`): the zone a job's schedule is
/// expressed in, or `None` to inherit the profile's.
///
/// Accepts a job record or a bare `timezone` value. Never raises: a corrupt
/// stored value degrades to the profile zone (warned once per value) instead
/// of breaking the tick it is read in.
pub fn zone_for_job(value: &Value) -> Option<Tz> {
    let raw = match value {
        Value::Object(map) => match map.get(TIMEZONE_KEY) {
            None | Some(Value::Null) => return None,
            Some(v) => v,
        },
        other => other,
    };
    let name = match raw {
        Value::String(s) => s.trim(),
        _ => return None,
    };
    if name.is_empty() {
        return None;
    }
    match name.parse::<Tz>() {
        Ok(tz) => Some(tz),
        Err(_) => {
            warn_once(
                TIMEZONE_KEY,
                &raw.to_string(),
                &format!("unknown IANA zone '{name}'"),
            );
            None
        }
    }
}

/// `grace_seconds_override` (`cron/jobs_time.py:136-150`): catch-up window in
/// seconds from an explicit override, or `None` to compute it from cadence.
///
/// Tolerant read (the record may have been hand-edited): a bad value is
/// ignored rather than crashing the scan.
pub fn grace_seconds_override(value: &Value) -> Option<i64> {
    match normalize_grace_minutes(value) {
        Ok(None) => None,
        Ok(Some(minutes)) => Some(minutes * 60),
        Err(err) => {
            warn_once(GRACE_KEY, &value.to_string(), &err.to_string());
            None
        }
    }
}

/// Python truthiness for the inherited-knob prune: empty string, null, false,
/// zero, and empty containers all read as "cleared".
fn is_falsy(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f == 0.0),
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(m) => m.is_empty(),
    }
}

/// `prune_inherited_knobs` (`cron/jobs_time.py:153-167`): an explicitly
/// cleared knob is stored by dropping the key, not as null.
///
/// `grace_minutes` is tested with `is None`: `0` is the real "never catch up"
/// value and must survive.
pub fn prune_inherited_knobs(record: &mut Map<String, Value>) {
    if record.get(TIMEZONE_KEY).is_some_and(is_falsy) {
        record.remove(TIMEZONE_KEY);
    }
    if matches!(record.get(GRACE_KEY), Some(Value::Null)) {
        record.remove(GRACE_KEY);
    }
}

fn parse_naive_stamp(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f")
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M"))
        .ok()
}

fn attach_wall_clock(naive: NaiveDateTime, zone: Option<Tz>) -> Option<DateTime<Utc>> {
    match zone {
        Some(tz) => Zone::Iana(tz).candidates(naive)[0].map(|fold| fold.instant),
        // Upstream `_ensure_aware` reads a naive stamp as system-local wall
        // time; the instant is what the caller keeps.
        None => chrono::Local
            .from_local_datetime(&naive)
            .earliest()
            .map(|local| local.with_timezone(&Utc)),
    }
}

/// `oneshot_instant` (`cron/jobs_time.py:170-186`): parse a one-shot `run_at`
/// into an aware instant, or `None` when unparseable.
///
/// An offset-bearing value is already an instant. An offset-less value is the
/// job's own wall clock, so a pinned zone interprets it in that zone instead
/// of in the host's local time.
pub fn oneshot_instant(value: &Value, zone: Option<Tz>) -> Option<DateTime<Utc>> {
    let s = match value {
        Value::String(s) => s.as_str(),
        _ => return None,
    };
    if let Ok(aware) = DateTime::parse_from_rfc3339(s) {
        return Some(aware.with_timezone(&Utc));
    }
    if s.contains(' ') {
        let text = s.replacen(' ', "T", 1);
        if let Ok(aware) = DateTime::parse_from_rfc3339(&text) {
            return Some(aware.with_timezone(&Utc));
        }
        if let Some(naive) = parse_naive_stamp(&text) {
            return attach_wall_clock(naive, zone);
        }
    }
    let owned;
    let text = if s.len() == 10 && s.as_bytes().get(4) == Some(&b'-') {
        owned = format!("{s}T00:00:00");
        owned.as_str()
    } else {
        s
    };
    parse_naive_stamp(text).and_then(|naive| attach_wall_clock(naive, zone))
}
