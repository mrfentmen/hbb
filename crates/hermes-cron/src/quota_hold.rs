//! Hold a job's fires while a provider's usage window is closed (#89376).
//!
//! PARITY: `cron/quota_hold.py` @ a6d60ed. Upstream behavior test:
//! `tests/cron/test_quota_hold.py`.
//!
//! The failing run's one alert carries the hold notice; `plan_hold` then parks
//! `next_run_at` past the window (or at the first legal occurrence after it)
//! and stamps `quota_hold_until` so the stale-error re-arm leaves the job
//! alone. Any run that reaches the model clears the marker.
//!
//! Divergences (RULES §2, documented because these contracts are not ported):
//! - The Python exception/cause chain is passed as an ordered `Failure` slice;
//!   an owned slice cannot cycle, so the `id()` guard has no counterpart.
//! - `AuthError` carries only the fields this module reads. Its code literals
//!   stay identical to `hermes_cli/auth_constants.py`.
//! - The clock is injected. A job with no pinned zone falls back to UTC;
//!   upstream falls back to the profile zone.
//! - `extra_fire.queued` / `extra_fire.reschedule` are inlined: that module is
//!   a separate ledger row and only these two predicates are needed here.

use chrono::{DateTime, Duration, NaiveDateTime, TimeZone, Utc};
use serde_json::{Map, Value};

use crate::{cron_expr, next_fire};

/// Persisted instant the job is parked at (`quota_hold.py:29`).
pub const STATE_KEY: &str = "quota_hold_until";
/// Fingerprint of the schedule that earned the off-lattice recovery fire (`:30`).
pub const SCHEDULE_EXPR_KEY: &str = "quota_hold_cron_expr";
/// The hint was measured at probe time; land past the boundary (`:34`).
pub const HOLD_SLACK_SECONDS: i64 = 60;

/// `hermes_cli/auth_constants.py:119,121`.
pub const CODEX_RATE_LIMITED_CODE: &str = "codex_rate_limited";
pub const MODEL_RATE_LIMITED_CODE: &str = "model_rate_limited";

const RESTORE_KEY: &str = "manual_run_restore_at";
const MANUAL_RUN_KEY: &str = "manual_run_at";
const NEXT_RUN_KEY: &str = "next_run_at";

/// The `AuthError` fields the hold reads (`auth.py:429-433`, `quota_hold.py:44-55`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AuthError {
    pub message: String,
    pub provider: Option<String>,
    pub code: Option<String>,
    pub relogin_required: bool,
    pub retry_after: Option<f64>,
}

/// One link of the wrapped failure chain, outermost first. An `AuthError` is
/// the only link allowed to supply a wait hint.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// Any other exception (the `RuntimeError` wrapping the resolve failure).
    Other(String),
    Auth(AuthError),
}

/// `is_rate_limited_auth_error` (`auth.py:429-433`): quota/429, never a
/// re-login error, even when its text says "retry after Ns".
pub fn is_rate_limited_auth_error(error: &AuthError) -> bool {
    if error.relogin_required {
        return false;
    }
    matches!(
        error.code.as_deref(),
        Some(code) if code == CODEX_RATE_LIMITED_CODE || code == MODEL_RATE_LIMITED_CODE
    )
}

/// Case-insensitive `retry after (\d+)s` search (`quota_hold.py:36`).
fn retry_after_hint(text: &str) -> Option<f64> {
    let needle = b"retry after ";
    let bytes = text.as_bytes();
    if bytes.len() < needle.len() {
        return None;
    }
    for start in 0..=bytes.len() - needle.len() {
        if !bytes[start..start + needle.len()].eq_ignore_ascii_case(needle) {
            continue;
        }
        let digits_start = start + needle.len();
        let mut end = digits_start;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if end > digits_start && bytes.get(end) == Some(&b's') {
            if let Ok(seconds) = text[digits_start..end].parse::<f64>() {
                return Some(seconds);
            }
        }
    }
    None
}

/// `hold_seconds_from_failure` (`quota_hold.py:39-57`). A structured
/// `retry_after` wins over the message, and a non-positive hint ends the walk
/// with None (it does not fall back to the text).
pub fn hold_seconds_from_failure(chain: &[Failure]) -> Option<f64> {
    for failure in chain {
        if let Failure::Auth(error) = failure {
            if is_rate_limited_auth_error(error) {
                let hint = error
                    .retry_after
                    .or_else(|| retry_after_hint(&error.message));
                return hint.filter(|seconds| *seconds > 0.0);
            }
        }
    }
    None
}

/// `cron/jobs.py:907` slice: RFC 3339 with an offset, or a naive ISO stamp
/// treated as UTC (the crate's rule for stored naive instants).
fn parse_aware(value: Option<&Value>) -> Option<DateTime<Utc>> {
    let text = value?.as_str()?;
    if let Ok(dt) = DateTime::parse_from_rfc3339(text) {
        return Some(dt.with_timezone(&Utc));
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(text, format) {
            return Some(Utc.from_utc_datetime(&naive));
        }
    }
    None
}

/// `hold_active` (`quota_hold.py:60-65`): an expired marker is inert, so the
/// stale-error re-arm may fire again.
pub fn hold_active(job: &Map<String, Value>, now: DateTime<Utc>) -> bool {
    parse_aware(job.get(STATE_KEY)).is_some_and(|until| until > now)
}

/// `clear_state` (`quota_hold.py:68-71`).
pub fn clear_state(job: &mut Map<String, Value>) {
    job.remove(STATE_KEY);
    job.remove(SCHEDULE_EXPR_KEY);
}

/// `is_recovery_fire` (`quota_hold.py:73-84`). The expression fingerprint keeps
/// a direct `jobs.json` schedule edit from inheriting the exception.
pub fn is_recovery_fire(job: &Map<String, Value>, next_run: &str) -> bool {
    let Some(schedule) = job.get("schedule").and_then(Value::as_object) else {
        return false;
    };
    schedule.get("kind").and_then(Value::as_str) == Some("cron")
        && job.get(STATE_KEY).and_then(Value::as_str) == Some(next_run)
        && job.get(SCHEDULE_EXPR_KEY) == schedule.get("expr")
}

/// `_window_end` (`quota_hold.py:87-90`).
pub fn window_end(hold_seconds: f64, now: DateTime<Utc>) -> DateTime<Utc> {
    let slack = (hold_seconds + HOLD_SLACK_SECONDS as f64) * 1_000_000.0;
    now + Duration::microseconds(slack as i64)
}

fn has_marker(job: &Map<String, Value>) -> bool {
    match job.get(STATE_KEY) {
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Null) | None => false,
        Some(_) => true,
    }
}

fn schedule_cadence(schedule: Option<&Value>) -> f64 {
    let Some(schedule) = schedule.and_then(Value::as_object) else {
        return 0.0;
    };
    match schedule.get("kind").and_then(Value::as_str) {
        Some("interval") => schedule
            .get("minutes")
            .and_then(Value::as_f64)
            .filter(|minutes| *minutes > 0.0)
            .map(|minutes| minutes * 60.0)
            .unwrap_or(0.0),
        Some("cron") => schedule
            .get("expr")
            .and_then(Value::as_str)
            .map(next_fire::schedule_cadence_seconds)
            .unwrap_or_default() as f64,
        _ => 0.0,
    }
}

/// `_recovery_worthwhile` (`quota_hold.py:93-110`): one off-lattice fire, only
/// when the next natural occurrence is at least half a period past the
/// boundary. A job already carrying the marker is itself that recovery fire.
pub fn recovery_worthwhile(
    job: &Map<String, Value>,
    natural_next: DateTime<Utc>,
    window_end: DateTime<Utc>,
) -> bool {
    if has_marker(job) {
        return false;
    }
    let cadence = schedule_cadence(job.get("schedule"));
    if cadence <= 0.0 {
        return false;
    }
    let elapsed = (natural_next - window_end)
        .num_microseconds()
        .map(|micros| micros as f64 / 1_000_000.0)
        .unwrap_or(f64::INFINITY);
    elapsed >= cadence / 2.0
}

/// `extra_fire.queued` (`:17-22`): a run-now whose marker and saved slot are
/// both still in place.
fn extra_queued(job: &Map<String, Value>) -> bool {
    match job.get(MANUAL_RUN_KEY) {
        Some(marker) if !marker.is_null() && Some(marker) == job.get(NEXT_RUN_KEY) => {
            job.contains_key(RESTORE_KEY)
        }
        _ => false,
    }
}

/// `extra_fire.reschedule` (`:72-78`): a queued run-now's marker moves with the
/// parked instant; the delayed run-now must not consume the saved slot.
fn reschedule(job: &mut Map<String, Value>, at: &str, queued: bool) {
    if queued {
        job.insert(MANUAL_RUN_KEY.to_owned(), Value::String(at.to_owned()));
    }
    job.insert(NEXT_RUN_KEY.to_owned(), Value::String(at.to_owned()));
}

fn job_zone(job: &Map<String, Value>) -> chrono_tz::Tz {
    job.get("timezone")
        .and_then(Value::as_str)
        .and_then(|name| name.parse().ok())
        .unwrap_or(chrono_tz::UTC)
}

/// `plan_hold` (`quota_hold.py:113-154`). Called after the natural
/// `next_run_at` was computed for a failed run. Returns true when parked.
pub fn plan_hold(
    job: &mut Map<String, Value>,
    hold_seconds: f64,
    recover_consumed_fire: bool,
    now: DateTime<Utc>,
) -> bool {
    let schedule = job
        .get("schedule")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let kind = schedule
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if (kind != "cron" && kind != "interval")
        || job.get("state").and_then(Value::as_str) == Some("paused")
    {
        clear_state(job);
        return false;
    }

    let end = window_end(hold_seconds, now);
    let natural_next = parse_aware(job.get(NEXT_RUN_KEY));
    let blocked = natural_next.is_none_or(|next| next < end);
    let recover = kind == "cron"
        && !blocked
        && recover_consumed_fire
        && natural_next.is_some_and(|next| recovery_worthwhile(job, next, end));
    if !blocked && !recover {
        clear_state(job);
        return false;
    }

    let queued = extra_queued(job);
    let parked = if kind == "cron" && blocked && !queued {
        // Coalesce cron occurrences inside the window to the first legal slot
        // after it. A queued run-now is not an occurrence: it waits for the
        // boundary, not the next slot.
        schedule
            .get("expr")
            .and_then(Value::as_str)
            .and_then(|expr| {
                cron_expr::next_in_zone(expr, end, &job_zone(job))
                    .map(|(instant, _)| instant.to_rfc3339())
            })
            .unwrap_or_else(|| end.to_rfc3339())
    } else {
        end.to_rfc3339()
    };

    if recover {
        if let Some(expr) = schedule.get("expr") {
            job.insert(SCHEDULE_EXPR_KEY.to_owned(), expr.clone());
        } else {
            job.remove(SCHEDULE_EXPR_KEY);
        }
    } else {
        job.remove(SCHEDULE_EXPR_KEY);
    }
    reschedule(job, &parked, queued);
    job.insert(STATE_KEY.to_owned(), Value::String(parked.clone()));

    let label = job
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| job.get("id").and_then(Value::as_str))
        .unwrap_or("?");
    log::warn!(
        "Job '{label}': provider usage window closed for {hold_seconds:.0}s — holding fires until {parked} instead of failing on every cadence tick"
    );
    true
}

/// `hold_notice` (`quota_hold.py:157-167`): the single line appended to the
/// one failure alert delivered when entering the hold.
pub fn hold_notice(
    job: &Map<String, Value>,
    hold_seconds: Option<f64>,
    now: DateTime<Utc>,
) -> String {
    let Some(seconds) = hold_seconds.filter(|seconds| *seconds != 0.0) else {
        return String::new();
    };
    let kind = job
        .get("schedule")
        .and_then(Value::as_object)
        .and_then(|schedule| schedule.get("kind"))
        .and_then(Value::as_str);
    if kind != Some("cron") && kind != Some("interval") {
        return String::new();
    }
    format!(
        "\nThe provider's usage window is closed for about {:.1}h. This job is held through {} and resumes at the first safe opportunity afterwards; no further alerts are sent while the provider is unavailable.",
        seconds / 3600.0,
        window_end(seconds, now).format("%Y-%m-%d %H:%M %Z")
    )
}
