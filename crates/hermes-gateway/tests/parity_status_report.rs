//! Parity tests for `gateway/status_report/__init__.py` @ a6d60ed.
//!
//! Upstream `tests/gateway/status_report/__init__.py` is 0 LOC; the oracle is the package
//! docstring plus `test_launch_only.py`. These pin the package's one observable contract:
//! reports are off unless the launch environment carries the URL stamp.

use hermes_gateway::status_report::{enabled_from_launch_env, STATUS_REPORT_URL_ENV};

#[test]
fn launch_stamp_key_is_the_contract_key() {
    assert_eq!(STATUS_REPORT_URL_ENV, "GATEWAY_STATUS_REPORT_URL");
}

#[test]
fn reports_are_off_without_a_launch_stamp() {
    assert!(!enabled_from_launch_env(None));
    assert!(!enabled_from_launch_env(Some("")));
    assert!(!enabled_from_launch_env(Some("   \t ")));
}

#[test]
fn a_launch_stamp_switches_reports_on() {
    // Oracle: test_launch_only.py::test_the_launch_environment_switches_reports_on. The launch
    // environment is the only source allowed to carry the stamp.
    assert!(enabled_from_launch_env(Some("https://status.example.com/report?t=credential")));
}
