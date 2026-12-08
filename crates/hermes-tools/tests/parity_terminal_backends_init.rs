//! Rust parity for `terminal_backends/__init__.py` @ a6d60ed (12 LOC).
//!
//! Upstream `tests/terminal_backends/__init__.py` is empty (0 LOC), so no
//! oracle test exists for this facade. Assertions below are derived from the
//! pinned module itself: its package name and its `__all__` export list.
//! `BaseEnvironment` is a separate ledger row and is deliberately not
//! re-exported or stubbed here.

use hermes_tools::terminal_backends::{is_exported, ALL, PACKAGE};

#[test]
fn facade_package_name() {
    assert_eq!(PACKAGE, "terminal_backends");
}

#[test]
fn facade_exports_only_base_environment() {
    assert_eq!(ALL, ["BaseEnvironment"]);
    assert_eq!(ALL.len(), 1);
    assert!(is_exported("BaseEnvironment"));
    assert!(!is_exported("environment"));
    assert!(!is_exported("rebind_loaded_modules"));
}
