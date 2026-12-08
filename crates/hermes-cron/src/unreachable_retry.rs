//! Bounded automatic re-runs for scheduled fires that provably ran no tools.
//!
//! PARITY: `cron/unreachable_retry.py` @ a6d60ed (whole module, 255 LOC).
//! A recurring job whose run failed on a transient provider resolution error
//! with zero completed model calls, or on a locked session store before any
//! tool ran, gets its `next_run_at` pulled earlier along a short ladder. A
//! run that gets past the transient gate resets the ladder; one-shots and
//! manual/extra fires never enter it. While a retry is parked the interim
//! failure notice is suppressed (`will_retry`).
//!
//! Divergence: this crate reads no config file and owns no clock, so `cfg`,
//! `now`, and the scheduling zone are injected by the caller. With no config
//! the upstream default (ON) applies; [`RetryPolicy::from_config`] applies
//! `cron.retry_unreachable: false`.

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use chrono_tz::Tz;
use serde_json::{json, Value};

use crate::next_fire::{compute_next_run, ZoneContext};
use crate::parse::{parse_once, ParseContext};
use crate::schedule::Schedule;

/// Cowork's ladder: 5, 15, then 30 minutes; then the schedule's own next fire.
pub const RETRY_DELAYS_SECONDS: [i64; 3] = [300, 900, 1800];
/// A store that already outwaited its own write patience gets two re-runs.
pub const STORAGE_BUSY_RETRY_DELAYS_SECONDS: [i64; 2] = [60, 300];

pub const MODEL_UNREACHABLE_CAUSE: &str = "model_unreachable";
pub const STORAGE_BUSY_CAUSE: &str = "storage_busy";
/// Persisted on the job while a retry cycle is active.
pub const STATE_KEY: &str = "unreachable_retry";

const TRANSIENT_NET_EXC_NAMES: [&str; 10] = [
    "ConnectError",
    "ConnectTimeout",
    "ReadTimeout",
    "WriteTimeout",
    "PoolTimeout",
    "NetworkError",
    "TimeoutException",
    "ClientConnectorError",
    "ClientConnectorDNSError",
    "ServerTimeoutError",
];
const DNS_FAILURE_NEEDLES: [&str; 2] = ["nodename nor servname", "name or service not known"];
const TRANSIENT_OSERROR_NEEDLES: [&str; 4] = [
    DNS_FAILURE_NEEDLES[0],
    DNS_FAILURE_NEEDLES[1],
    "temporary failure in name resolution",
    "network is unreachable",
];
const TRANSIENT_HTTP_NEEDLES: [&str; 8] = [
    TRANSIENT_OSERROR_NEEDLES[0],
    TRANSIENT_OSERROR_NEEDLES[1],
    TRANSIENT_OSERROR_NEEDLES[2],
    TRANSIENT_OSERROR_NEEDLES[3],
    "failed to resolve",
    "connection refused",
    "timed out",
    "timeout",
];

// Never mix socket.gaierror's EAI_* codes with an OSError errno. The host's
// numeric values differ; these are the Linux/macOS/Windows values at this pin.
#[cfg(target_os = "linux")]
const TRANSIENT_ERRNOS: [i32; 7] = [111, 104, 113, 101, 100, 110, 11];
#[cfg(all(not(target_os = "linux"), target_vendor = "apple"))]
const TRANSIENT_ERRNOS: [i32; 7] = [61, 54, 64, 51, 50, 60, 35];
#[cfg(all(not(target_os = "linux"), not(target_vendor = "apple")))]
const TRANSIENT_ERRNOS: [i32; 7] = [10061, 10054, 10064, 10051, 10050, 10060, 11];
#[cfg(target_os = "linux")]
const TRANSIENT_EAI_CODES: [i32; 4] = [-2, -3, -4, -4];
#[cfg(all(not(target_os = "linux"), target_vendor = "apple"))]
const TRANSIENT_EAI_CODES: [i32; 4] = [8, 7, 6, 8];
#[cfg(all(not(target_os = "linux"), not(target_vendor = "apple")))]
const TRANSIENT_EAI_CODES: [i32; 4] = [11001, 11002, 11003, 11004];

/// A provider error as observed by the scheduler: the exception type, module,
/// text, errno, and cause chain that upstream walks to classify a DNS/network
/// blip. `gaierror` selects the EAI namespace instead of plain errno.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProviderError {
    pub type_name: String,
    pub module: String,
    pub message: String,
    pub errno: Option<i32>,
    pub os_error: bool,
    pub gaierror: bool,
    pub cause: Option<Box<ProviderError>>,
    pub context: Option<Box<ProviderError>>,
}

/// `retry_enabled` (`cron/unreachable_retry.py:59-72`): only an explicit
/// `cron.retry_unreachable: false` disables the ladder.
pub fn retry_enabled(cfg: Option<&Value>) -> bool {
    let Some(cfg) = cfg else {
        return true;
    };
    let Some(cron_cfg) = cfg.get("cron") else {
        return true;
    };
    if !cron_cfg.is_object() {
        return true;
    }
    !matches!(cron_cfg.get("retry_unreachable"), Some(Value::Bool(false)))
}

/// `_is_transient_provider_resolve_error` (`cron/scheduler_preflight.py:43-79`).
pub fn is_transient_provider_resolve_error(error: &ProviderError) -> bool {
    let mut current = Some(error);
    while let Some(err) = current {
        let msg = err.message.to_lowercase();
        if TRANSIENT_NET_EXC_NAMES.contains(&err.type_name.as_str()) {
            return true;
        }
        if ["httpx", "httpcore", "aiohttp"]
            .iter()
            .any(|m| err.module.contains(*m))
            && TRANSIENT_HTTP_NEEDLES.iter().any(|n| msg.contains(*n))
        {
            return true;
        }
        if err.gaierror {
            if err.errno.is_some_and(|e| TRANSIENT_EAI_CODES.contains(&e)) {
                return true;
            }
        } else if err.os_error && err.errno.is_some_and(|e| TRANSIENT_ERRNOS.contains(&e)) {
            return true;
        }
        if err.os_error && TRANSIENT_OSERROR_NEEDLES.iter().any(|n| msg.contains(*n)) {
            return true;
        }
        if DNS_FAILURE_NEEDLES.iter().any(|n| msg.contains(*n)) {
            return true;
        }
        current = err.cause.as_deref().or_else(|| err.context.as_deref());
    }
    false
}

/// `is_model_unreachable_failure` (`:75-83`): a transient resolution error
/// that consumed no API call is safe to repeat.
pub fn is_model_unreachable_failure(error: Option<&ProviderError>, session_api_calls: i64) -> bool {
    if session_api_calls > 0 {
        return false;
    }
    error.is_some_and(is_transient_provider_resolve_error)
}

/// `is_session_storage_busy_failure` (`:85-98`): the turn failed closed on a
/// locked store with `tool_calls_attempted` unset.
pub fn is_session_storage_busy_failure(result: Option<&Value>) -> bool {
    let Some(result) = result else {
        return false;
    };
    matches!(result.get("failed"), Some(Value::Bool(true)))
        && result.get("failure_reason").and_then(Value::as_str)
            == Some("session_persistence_failed:locked")
        && !result.get("tool_calls_attempted").is_some_and(truthy)
}

/// `is_extra` (`cron/extra_fire.py:56-59`): a manual run-now keeps its pending
/// slot and must not be mistaken for a scheduled occurrence.
pub fn is_extra_fire(job: &Value) -> bool {
    job.get("fire_claim")
        .and_then(|claim| claim.get("extra_slot"))
        .is_some_and(truthy)
}

/// `flag_transient_retry_failure` (`:100-125`): returns the cause to plan for,
/// or None when a re-run cannot safely repeat this fire.
pub fn flag_transient_retry_failure(
    job: &mut Value,
    error: Option<&ProviderError>,
    session_api_calls: i64,
    result: Option<&Value>,
) -> Option<&'static str> {
    if ["script", "monitor_script", "monitor_url", "manual_run_prompt"]
        .iter()
        .any(|key| job.get(*key).is_some_and(truthy))
        || is_extra_fire(job)
    {
        return None;
    }
    let Some(obj) = job.as_object_mut() else {
        return None;
    };
    if is_model_unreachable_failure(error, session_api_calls) {
        obj.insert("_model_unreachable".into(), Value::Bool(true));
        return Some(MODEL_UNREACHABLE_CAUSE);
    }
    if is_session_storage_busy_failure(result) {
        obj.insert("_session_storage_busy".into(), Value::Bool(true));
        return Some(STORAGE_BUSY_CAUSE);
    }
    None
}

/// `clear_state` (`:187-190`): any run past the gate resets the ladder.
pub fn clear_state(job: &mut Value) {
    if let Some(obj) = job.as_object_mut() {
        obj.remove(STATE_KEY);
    }
}

/// `is_retry_fire` (`:192-200`): the exact parked instant, fingerprinted by
/// the expression it was planned under so a direct schedule edit cannot
/// inherit the exception.
pub fn is_retry_fire(job: &Value, next_run: &str) -> bool {
    let state = job.get(STATE_KEY);
    state.and_then(|s| s.get("at")).and_then(Value::as_str) == Some(next_run)
        && state.and_then(|s| s.get("expr")) == job.get("schedule").and_then(|s| s.get("expr"))
}

/// `is_retry_run` (`:202-210`): this dispatch fired the parked ladder instant,
/// so it must not spend another `repeat` run.
pub fn is_retry_run(job: &Value) -> bool {
    let Some(at) = job
        .get(STATE_KEY)
        .and_then(|s| s.get("at"))
        .and_then(Value::as_str)
        .and_then(canonical_instant)
    else {
        return false;
    };
    job.get("_scheduled_instant")
        .and_then(Value::as_str)
        .and_then(canonical_instant)
        == Some(at)
}

/// Config-dependent decision surface. Free functions below use the upstream
/// default (enabled); a caller with a config supplies it here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    enabled: bool,
}

impl RetryPolicy {
    pub fn from_config(cfg: Option<&Value>) -> Self {
        Self {
            enabled: retry_enabled(cfg),
        }
    }

    pub const fn default_on() -> Self {
        Self { enabled: true }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// `will_retry` (`:167-185`): True iff `plan_retry` will park a re-run, so
    /// the scheduler may hold the interim failure notice.
    pub fn will_retry(&self, job: &Value, now: DateTime<Utc>, zones: ZoneContext) -> bool {
        let repeat = job.get("repeat");
        if let Some(times) = repeat
            .and_then(|r| r.get("times"))
            .and_then(Value::as_i64)
            .filter(|t| *t > 0)
        {
            let counted = i64::from(!is_retry_run(job));
            let completed = repeat
                .and_then(|r| r.get("completed"))
                .map(integer)
                .unwrap_or(0);
            if completed + counted >= times {
                return false;
            }
        }
        let Some(natural_next) = natural_next_for_job(job, now, zones) else {
            return false; // terminal one-shot: plan_retry never runs either
        };
        ladder_instant(job, Some(natural_next), now, &retry_cause(job), self.enabled).is_some()
    }

    /// `plan_retry` (`:212-255`): call under the jobs lock after the natural
    /// `next_run_at` was advanced. Pulls it earlier to the ladder instant when
    /// that is sooner; exhausted/inapplicable cycles clear state. The parked
    /// instant is derived from the stored `next_run_at`, not recomputed.
    pub fn plan_retry(&self, job: &mut Value, cause: &str, now: DateTime<Utc>) -> bool {
        let cause = normalize_cause(cause);
        let delays = delays_for(cause);
        let natural_next = job
            .get("next_run_at")
            .and_then(Value::as_str)
            .and_then(parse_aware);
        let attempt = attempt_of(job);
        let Some(retry_dt) = ladder_instant(job, natural_next, now, cause, self.enabled) else {
            if attempt >= delays.len() as i64 && ladder_applies(job, self.enabled) {
                log::warn!(
                    "Job '{}': {} after {} automatic re-runs — waiting for the scheduled occurrence at {}",
                    job_label(job),
                    if cause == STORAGE_BUSY_CAUSE {
                        "session storage still busy"
                    } else {
                        "model unreachable"
                    },
                    attempt,
                    job.get("next_run_at").and_then(Value::as_str).unwrap_or("?")
                );
            }
            clear_state(job);
            return false;
        };
        let delay = delays[attempt as usize];
        let retry_at = iso(retry_dt);
        let expr = job
            .get("schedule")
            .and_then(|s| s.get("expr"))
            .cloned()
            .unwrap_or(Value::Null);
        let Some(obj) = job.as_object_mut() else {
            return false;
        };
        obj.insert(
            STATE_KEY.into(),
            json!({"attempt": attempt + 1, "at": retry_at, "expr": expr, "cause": cause}),
        );
        obj.insert("next_run_at".into(), Value::String(retry_at.clone()));
        if !matches!(obj.get("state").and_then(Value::as_str), Some("paused")) {
            obj.insert("state".into(), Value::String("scheduled".into()));
        }
        log::info!(
            "Job '{}': {} — automatic re-run {}/{} in {}s (at {})",
            job_label(job),
            if cause == STORAGE_BUSY_CAUSE {
                "session storage busy before any tool ran"
            } else {
                "model unreachable with zero API calls"
            },
            attempt + 1,
            delays.len(),
            delay,
            retry_at
        );
        true
    }
}

/// `plan_retry` with the default config (`cron.retry_unreachable` on).
pub fn plan_retry(job: &mut Value, cause: &str, now: DateTime<Utc>) -> bool {
    RetryPolicy::default_on().plan_retry(job, cause, now)
}

/// `will_retry` with the default config (`cron.retry_unreachable` on).
pub fn will_retry(job: &Value, now: DateTime<Utc>, zones: ZoneContext) -> bool {
    RetryPolicy::default_on().will_retry(job, now, zones)
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().unwrap_or(0.0) != 0.0,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn integer(value: &Value) -> i64 {
    value
        .as_i64()
        .or_else(|| value.as_u64().and_then(|n| i64::try_from(n).ok()))
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
        .or_else(|| value.as_f64().map(|n| n as i64))
        .unwrap_or(0)
}

fn attempt_of(job: &Value) -> i64 {
    job.get(STATE_KEY)
        .and_then(|s| s.get("attempt"))
        .map(integer)
        .unwrap_or(0)
}

fn normalize_cause(cause: &str) -> &'static str {
    if cause == STORAGE_BUSY_CAUSE {
        STORAGE_BUSY_CAUSE
    } else {
        MODEL_UNREACHABLE_CAUSE
    }
}

fn delays_for(cause: &str) -> &'static [i64] {
    if cause == STORAGE_BUSY_CAUSE {
        &STORAGE_BUSY_RETRY_DELAYS_SECONDS
    } else {
        &RETRY_DELAYS_SECONDS
    }
}

fn retry_cause(job: &Value) -> String {
    if truthy(job.get("_session_storage_busy")) {
        STORAGE_BUSY_CAUSE.into()
    } else if truthy(job.get("_model_unreachable")) {
        MODEL_UNREACHABLE_CAUSE.into()
    } else {
        normalize_cause(
            job.get(STATE_KEY)
                .and_then(|s| s.get("cause"))
                .and_then(Value::as_str)
                .unwrap_or(""),
        )
        .into()
    }
}

fn is_recurring(job: &Value) -> bool {
    job.get("schedule")
        .and_then(|s| s.get("kind"))
        .and_then(Value::as_str)
        .is_some_and(|kind| matches!(kind, "cron" | "interval"))
}

fn ladder_applies(job: &Value, enabled: bool) -> bool {
    is_recurring(job) && job.get("state").and_then(Value::as_str) != Some("paused") && enabled
}

fn ladder_instant(
    job: &Value,
    natural_next: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    cause: &str,
    enabled: bool,
) -> Option<DateTime<Utc>> {
    let delays = delays_for(cause);
    let attempt = attempt_of(job);
    if attempt >= delays.len() as i64 || !ladder_applies(job, enabled) {
        return None;
    }
    let retry_dt = now + Duration::seconds(delays[attempt as usize]);
    if natural_next.is_some_and(|next| next <= retry_dt) {
        return None; // the natural occurrence IS the retry
    }
    Some(retry_dt)
}

fn schedule_of(job: &Value) -> Option<Schedule> {
    serde_json::from_value(job.get("schedule")?.clone()).ok()
}

fn natural_next_for_job(job: &Value, now: DateTime<Utc>, zones: ZoneContext) -> Option<DateTime<Utc>> {
    let schedule = schedule_of(job)?;
    compute_next_run(&schedule, None, now, zones)
        .ok()?
        .map(|(instant, _)| instant)
}

fn parse_aware(value: &str) -> Option<DateTime<Utc>> {
    parse_once(value, &ParseContext::default())
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn canonical_instant(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn iso(dt: DateTime<Utc>) -> String {
    if dt.timestamp_subsec_micros() == 0 {
        dt.to_rfc3339_opts(SecondsFormat::Secs, false)
    } else {
        dt.to_rfc3339_opts(SecondsFormat::Micros, false)
    }
}

fn job_label(job: &Value) -> &str {
    job.get("name")
        .and_then(Value::as_str)
        .or_else(|| job.get("id").and_then(Value::as_str))
        .unwrap_or("?")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_enabled_needs_an_explicit_false() {
        assert!(retry_enabled(None));
        assert!(retry_enabled(Some(&json!({}))));
        assert!(retry_enabled(Some(&json!({"cron": "false"}))));
        assert!(retry_enabled(Some(&json!({"cron": {"retry_unreachable": null}}))));
        assert!(!retry_enabled(Some(&json!({"cron": {"retry_unreachable": false}}))));
    }

    #[test]
    fn integer_coercion_matches_int() {
        assert_eq!(integer(&json!("2")), 2);
        assert_eq!(integer(&json!(2.9)), 2);
        assert_eq!(integer(&Value::Null), 0);
    }
}
