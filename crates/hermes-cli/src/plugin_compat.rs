//! Frozen exports for `hermes update` processes that predate the plugin
//! compat layer's removal.
//!
//! PARITY: `hermes_cli/plugin_compat.py` @ a6d60ed (whole module).
//! The Sep 2026 decomposition kept old import paths alive for external
//! plugins until 2026-09-14; that layer and its scanner are gone, so the
//! three names an old updater still lazy-imports stay as inert stubs
//! with nothing left to report. The behavior itself is upstream's: an
//! empty report, removal always in effect, no summary lines.

/// The compat report for the removed layer: always empty.
///
/// PARITY: `compat_report(manifests=None, *, force=False) -> {}` —
/// arguments accepted and ignored, exactly as upstream.
pub fn compat_report() -> Vec<(String, Vec<String>)> {
    Vec::new()
}

/// The removal date has passed, always.
///
/// PARITY: `removal_in_effect(today=None) -> True`.
pub fn removal_in_effect() -> bool {
    true
}

/// Summary lines for a (necessarily empty) report: none.
///
/// PARITY: `summary_lines(report, *, today=None) -> []`.
pub fn summary_lines() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_surface_is_inert() {
        assert!(compat_report().is_empty());
        assert!(removal_in_effect());
        assert!(summary_lines().is_empty());
    }
}
