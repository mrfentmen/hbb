//! Parity tests for `hermes_cli.plugin_compat`.
//!
//! No upstream test module exists for this file (checked @ a6d60ed);
//! these assert the frozen-surface contract old updaters lazy-import.

use hermes_cli::plugin_compat::{compat_report, removal_in_effect, summary_lines};

#[test]
fn compat_report_is_empty_after_removal() {
    assert!(compat_report().is_empty());
}

#[test]
fn removal_is_in_effect() {
    assert!(removal_in_effect());
}

#[test]
fn summary_lines_is_empty() {
    assert!(summary_lines().is_empty());
}
