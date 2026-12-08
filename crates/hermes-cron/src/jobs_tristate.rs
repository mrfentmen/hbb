//! Strict tri-state normalizers for per-job boolean overrides
//! (`cron/jobs_tristate.py:1-21`).
//!
//! `None` inherits the default; only a real bool or JSON null is accepted.
//! Coercing a string such as `"false"` would silently flip an override, so
//! every other JSON value is rejected. The input is a `serde_json::Value`
//! because these overrides arrive in the job's JSON record.

use serde_json::Value;

use crate::error::CronError;

/// `normalize_catch_up` (`cron/jobs_tristate.py:9-13`).
pub fn normalize_catch_up(value: &Value) -> Result<Option<bool>, CronError> {
    match value {
        Value::Null => Ok(None),
        Value::Bool(b) => Ok(Some(*b)),
        _ => Err(CronError::InvalidJob(
            "catch_up must be true, false, or null (use the default).".into(),
        )),
    }
}

/// `normalize_wrap_response` (`cron/jobs_tristate.py:16-21`).
pub fn normalize_wrap_response(value: &Value) -> Result<Option<bool>, CronError> {
    match value {
        Value::Null => Ok(None),
        Value::Bool(b) => Ok(Some(*b)),
        _ => Err(CronError::InvalidJob(
            "wrap_response must be true, false, or null (inherit cron.wrap_response).".into(),
        )),
    }
}
