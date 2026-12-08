//! Rust parity for `tests/cron/test_wrap_response_override.py:46-54`: strict
//! per-job tri-state normalizers. Executable checks deferred to CI (agent
//! execution disabled per RULES §0.1).

use hermes_cron::{normalize_catch_up, normalize_wrap_response, CronError};
use serde_json::{json, Value};

#[test]
fn normaliser_accepts_only_bool_or_null() {
    for (value, expected) in [
        (json!(true), Some(true)),
        (json!(false), Some(false)),
        (Value::Null, None),
    ] {
        assert_eq!(
            normalize_wrap_response(&value).unwrap(),
            expected,
            "{value}"
        );
        assert_eq!(normalize_catch_up(&value).unwrap(), expected, "{value}");
    }
}

#[test]
fn normaliser_rejects_strings_and_ints() {
    for value in [
        json!("false"),
        json!("true"),
        json!("off"),
        json!(0),
        json!(1),
    ] {
        assert_eq!(
            normalize_wrap_response(&value).unwrap_err(),
            CronError::InvalidJob(
                "wrap_response must be true, false, or null (inherit cron.wrap_response).".into()
            ),
            "{value}"
        );
        assert_eq!(
            normalize_catch_up(&value).unwrap_err(),
            CronError::InvalidJob(
                "catch_up must be true, false, or null (use the default).".into()
            ),
            "{value}"
        );
    }
}
