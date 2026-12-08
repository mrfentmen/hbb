//! Rust parity tests for `hermes_cli.plugin_compat` @ a6d60ed.
//!
//! No dedicated upstream test file at the pin; the removed compat layer's
//! empty results and always-true removal flag are the complete contract.

use hermes_cli::plugin_compat::{compat_report, removal_in_effect, summary_lines};
use serde_json::json;

#[test]
fn removed_compat_layer_reports_nothing() {
    assert!(compat_report(None, false).is_empty());
    assert!(compat_report(Some(&json!({})), true).is_empty());
    assert!(summary_lines(&json!({}), None).is_empty());
    assert!(summary_lines(&json!({"ignored": true}), Some("2026-09-14")).is_empty());
}

#[test]
fn removal_is_in_effect_regardless_of_the_supplied_date() {
    assert!(removal_in_effect(None));
    assert!(removal_in_effect(Some("2026-09-14")));
    assert!(removal_in_effect(Some("1999-01-01")));
}
