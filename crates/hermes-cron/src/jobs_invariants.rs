//! Execution-mode invariants every cron job definition must satisfy.
//!
//! PARITY: `cron/jobs_invariants.py` @ a6d60ed. Callers: `cron/jobs.py:1842-1843`
//! (create) and `:2101-2111` (update); no dedicated upstream test file, so the
//! tests below derive from the module plus those call sites.
//!
//! Divergences (RULES §2):
//! - Inputs are `serde_json::Value` (the job JSON record) instead of Python
//!   `Any`; empty-string monitor/script values count as absent, matching the
//!   upstream truthiness checks.
//! - `scripts_dir` and `file_exists` are injected instead of reading
//!   `hermes_constants` and `lifecycle_guard` globals (same pattern as
//!   `job_args::SessionEnv`); the caller resolves them from the real home.
//! - `normalize_*` are inlined from `cron/jobs_time.py` (open PR #947,
//!   unmerged) so this package stays independent; refactor to call
//!   `crate::jobs_time` when it lands. Messages and ranges match upstream.
//! - Timezones validate with `chrono-tz` (real IANA check); Python `{x!r}`
//!   quotes render with single quotes here.

use serde_json::Value;

use crate::error::CronError;

/// `NO_AGENT_WITHOUT_SCRIPT_ERROR` (`cron/jobs_invariants.py:7-10`).
pub const NO_AGENT_WITHOUT_SCRIPT_ERROR: &str =
    "no_agent=True requires a script — with no agent and no script there is nothing for the job to run.";

fn script_command_line_error(scripts_dir: &str, script: &str) -> String {
    format!(
        "script must name a file under {scripts_dir} (e.g. 'watchdog.sh'), not a shell command line: '{script}' has no such file. Write the command into a script there and pass its filename."
    )
}

/// `_script_is_command_line` (`cron/jobs_invariants.py:69-77`): whitespace
/// that resolves to no file is a command line; a plain missing filename stays
/// creatable (`hermes cron doctor` reports it).
pub fn script_is_command_line(script: &str, file_exists: impl Fn(&str) -> bool) -> bool {
    if !script.strip().chars().any(|c| c.is_whitespace()) {
        return false;
    }
    !file_exists(script)
}

fn present(value: Option<&str>) -> Option<&str> {
    value.filter(|s| !s.is_empty())
}

/// `_validate_job_mode_invariants` (`cron/jobs_invariants.py:21-43`).
pub fn validate_job_mode_invariants(
    monitor_script: Option<&str>,
    monitor_url: Option<&str>,
    no_agent: bool,
    script: Option<&str>,
    scripts_dir: &str,
    file_exists: impl Fn(&str) -> bool,
) -> Result<(), CronError> {
    let err = |s: String| CronError::InvalidJob(s);
    let monitor_script = present(monitor_script);
    let monitor_url = present(monitor_url);
    let script = present(script);
    if monitor_script.is_some() && monitor_url.is_some() {
        return Err(err("monitor_script and monitor_url are mutually exclusive — a job can only have one monitor source.".into()));
    }
    if monitor_script.or(monitor_url).is_some() && no_agent {
        return Err(err("monitor_script/monitor_url cannot be combined with no_agent=True — the whole point of a monitor job is to suppress or wake the AGENT based on source changes. Use a plain no_agent script job instead.".into()));
    }
    if no_agent && script.is_none() {
        return Err(err(NO_AGENT_WITHOUT_SCRIPT_ERROR.into()));
    }
    if let Some(s) = script {
        if script_is_command_line(s, &file_exists) {
            return Err(err(script_command_line_error(scripts_dir, s)));
        }
    }
    Ok(())
}

fn json_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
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

fn value_repr(value: &Value) -> String {
    match value {
        Value::String(s) => format!("'{s}'"),
        _ => value.to_string(),
    }
}

/// `normalize_timezone` (`cron/jobs_time.py:56-78`), inlined pending its port.
pub fn normalize_timezone_value(value: &Value) -> Result<Option<String>, CronError> {
    match value {
        Value::Null => Ok(None),
        Value::String(s) => {
            let name = s.trim();
            if name.is_empty() {
                return Ok(None);
            }
            name.parse::<chrono_tz::Tz>().map(|_| Some(name.to_owned())).map_err(|_| {
                CronError::InvalidJob(format!(
                    "Unknown timezone '{name}'. Use an IANA key from `zoneinfo.available_timezones()`, e.g. 'Asia/Hong_Kong'."
                ))
            })
        }
        _ => Err(CronError::InvalidJob(format!(
            "timezone must be an IANA name such as 'Asia/Hong_Kong', not {}.",
            json_type_name(value)
        ))),
    }
}

/// `normalize_grace_minutes` (`cron/jobs_time.py:80-109`), inlined pending its port.
pub fn normalize_grace_minutes_value(value: &Value) -> Result<Option<i64>, CronError> {
    match value {
        Value::Null => Ok(None),
        Value::Bool(_) => Err(CronError::InvalidJob(
            "grace_minutes must be a whole number of minutes (0 = never catch up), not a boolean."
                .into(),
        )),
        Value::String(s) => {
            if s.trim().is_empty() {
                return Ok(None);
            }
            let stripped = s.trim().trim_start_matches(['+', '-']);
            if stripped.is_empty() || !stripped.chars().all(|c| c.is_ascii_digit()) {
                return Err(CronError::InvalidJob(format!(
                    "grace_minutes must be a whole number of minutes, not {}.",
                    value_repr(value)
                )));
            }
            let minutes: i64 = s.trim().parse().map_err(|_| {
                CronError::InvalidJob(format!(
                    "grace_minutes must be a whole number of minutes, not {}.",
                    value_repr(value)
                ))
            })?;
            check_grace_range(minutes)
        }
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                return check_grace_range(i);
            }
            if let Some(u) = n.as_u64() {
                let i = i64::try_from(u).map_err(|_| {
                    CronError::InvalidJob(format!(
                        "grace_minutes must be a whole number of minutes, not {}.",
                        value_repr(value)
                    ))
                })?;
                return check_grace_range(i);
            }
            let f = n.as_f64().unwrap_or(f64::NAN);
            let minutes = f as i64;
            if (f - minutes as f64) != 0.0 {
                return Err(CronError::InvalidJob(format!(
                    "grace_minutes must be a whole number of minutes, not {}.",
                    value_repr(value)
                )));
            }
            check_grace_range(minutes)
        }
        _ => Err(CronError::InvalidJob(format!(
            "grace_minutes must be a whole number of minutes, not {}.",
            value_repr(value)
        ))),
    }
}

fn check_grace_range(minutes: i64) -> Result<Option<i64>, CronError> {
    if !(0..=1440).contains(&minutes) {
        return Err(CronError::InvalidJob(format!(
            "grace_minutes must be between 0 and 1440 (0 = never catch up), got {minutes}."
        )));
    }
    Ok(Some(minutes))
}

/// `validate_schedule_knobs` (`cron/jobs_invariants.py:45-66`).
pub fn validate_schedule_knobs(
    schedule_kind: &str,
    timezone: &Value,
    grace_minutes: &Value,
) -> Result<(), CronError> {
    normalize_timezone_value(timezone)?;
    let minutes = normalize_grace_minutes_value(grace_minutes)?;
    if minutes.is_none() {
        return Ok(());
    }
    if schedule_kind != "cron" {
        return Err(CronError::InvalidJob(format!(
            "grace_minutes only applies to cron schedules (a fixed wall clock that can be missed); this job's schedule kind is '{schedule_kind}'."
        )));
    }
    Ok(())
}
