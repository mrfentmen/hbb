//! Inventory key: `tests.cron.test_cronjob_gateway_liveness`
//! Upstream case source: `tests/cron/test_cronjob_gateway_liveness.py` @ a6d60ed.
//!
//! Tool actions and gateway probing are later packages. The tri-state
//! liveness result the create/list cases assert is pinned here.

use hermes_cron::job_args::gateway_liveness_notice;
use serde_json::json;

#[test]
fn create_with_gateway_running_has_no_warning() {
    let result = gateway_liveness_notice(false, Some(true));
    assert_eq!(result["gateway_running"], json!(true));
    assert!(!result.contains_key("warning"));
}

#[test]
fn create_without_gateway_warns_not_scheduled() {
    let result = gateway_liveness_notice(false, Some(false));
    assert_eq!(result["gateway_running"], json!(false));
    let warning = result["warning"].as_str().expect("warning");
    assert!(warning.contains("this job is saved"), "{warning}");
    assert!(warning.contains("will NOT fire"), "{warning}");
}

#[test]
fn list_without_gateway_warns_jobs_inert() {
    let result = gateway_liveness_notice(true, Some(false));
    assert_eq!(result["gateway_running"], json!(false));
    let warning = result["warning"].as_str().expect("warning");
    assert!(warning.contains("these jobs are saved"), "{warning}");
}

#[test]
fn failed_probe_stays_neutral() {
    let result = gateway_liveness_notice(false, None);
    assert_eq!(result["gateway_running"], json!(null));
    assert!(!result.contains_key("warning"));
}
