//! Frozen exports for `hermes update` processes that predate the plugin compat
//! layer's removal.
//!
//! PARITY: `hermes_cli/plugin_compat.py` @ a6d60ed. Upstream keeps these as
//! inert compatibility exports for an old updater's post-update notice; there
//! is nothing left to report, so the empty results are the contract.

use std::collections::BTreeMap;

use serde_json::Value;

/// The removed compat layer reports no manifests.
pub fn compat_report(_manifests: Option<&Value>, _force: bool) -> BTreeMap<String, Vec<Value>> {
    BTreeMap::new()
}

/// The compat layer's removal date has passed.
pub fn removal_in_effect(_today: Option<&str>) -> bool {
    true
}

/// The removed layer has no summary lines.
pub fn summary_lines(_report: &Value, _today: Option<&str>) -> Vec<String> {
    Vec::new()
}
