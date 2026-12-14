//! Inventory key: `tests.cron.test_cron_provider_pin`
//! Upstream case source: `tests/cron/test_cron_provider_pin.py` @ a6d60ed.
//!
//! Model resolution and the job store are later packages. The `pinned` flag
//! that `_format_job` derives from the stored model is tested here against
//! the same job shapes.

use hermes_cron::job_args::format_job;
use serde_json::{json, Map, Value};

fn job(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

fn formatted(record: &Map<String, Value>) -> Map<String, Value> {
    format_job(record, "scheduled", &|s: &str| s.to_owned())
}

#[test]
fn unpinned_job_has_no_model_and_is_not_pinned() {
    let record = job(json!({
        "prompt": "do a thing",
        "schedule": {"kind": "interval", "minutes": 60}
    }));
    let result = formatted(&record);
    assert_eq!(result["model"], json!(null));
    assert_eq!(result["pinned"], json!(false));
}

#[test]
fn locked_main_model_is_reported_as_pinned() {
    let record = job(json!({
        "prompt": "do a thing",
        "schedule": {"kind": "interval", "minutes": 60},
        "model": "main-model",
        "provider": "openrouter"
    }));
    let result = formatted(&record);
    assert_eq!(result["model"], json!("main-model"));
    assert_eq!(result["provider"], json!("openrouter"));
    assert_eq!(result["pinned"], json!(true));
}

#[test]
fn explicit_model_is_kept_and_reported_as_pinned() {
    let record = job(json!({
        "prompt": "do a thing",
        "schedule": {"kind": "interval", "minutes": 60},
        "model": "my-model",
        "provider": "nous",
        "pinned": true
    }));
    let result = formatted(&record);
    assert_eq!(result["model"], json!("my-model"));
    assert_eq!(result["pinned"], json!(true));
}
