//! Parity tests for `gateway/platforms/__init__.py` @ a6d60ed.
//!
//! Oracle: source-as-oracle — upstream `tests/gateway/platforms/__init__.py`
//! is empty (0 LOC). The only observable runtime surface of the production
//! module is `__all__`, the package's public-name list.

use hermes_gateway::platforms::__ALL__;

#[test]
fn platforms_package_exports_exactly_upstream_all() {
    assert_eq!(__ALL__, ["BasePlatformAdapter", "MessageEvent", "SendResult"]);
}

#[test]
fn platforms_package_keeps_upstream_docstring() {
    const DOC: &str = "Platform adapters for messaging integrations (receive, send, auth, media)";
    let source = include_str!("../src/platforms/mod.rs");
    assert!(source.contains(DOC), "{source}");
}
