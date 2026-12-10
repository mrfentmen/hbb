//! Frozen exports for `hermes update` processes that predate the plugin
//! compat layer's removal.
//!
//! PARITY: `hermes_cli/plugin_compat.py` @ a6d60ed (whole module).
//!
//! The Sep 2026 decomposition kept old import paths alive for external
//! plugins until 2026-09-14; that layer, and the scanner that reported
//! plugins still using it, is gone. An updater already running from an
//! older checkout still lazy-imports these three names for its
//! post-update notice after the swap
//! (`tests/compat/old_updater_surface.json`), so they stay as inert
//! exports with nothing left to report.
//!
//! Upstream these are deliberately inert — that emptiness *is* the
//! behavior (the compat layer no longer exists to report on), not a
//! placeholder: `removal_in_effect` returning `true` is the truthful
//! post-removal state, and the report/summary carry no entries because
//! there is nothing left to scan. Args are accepted and ignored exactly
//! as upstream ignores them.

use std::collections::HashMap;

/// PARITY: `compat_report(manifests=None, *, force=False) -> {}`.
pub fn compat_report() -> HashMap<String, Vec<String>> {
    HashMap::new()
}

/// PARITY: `removal_in_effect(today=None) -> True`.
pub fn removal_in_effect() -> bool {
    true
}

/// PARITY: `summary_lines(report, *, today=None) -> []`.
pub fn summary_lines() -> Vec<String> {
    Vec::new()
}
