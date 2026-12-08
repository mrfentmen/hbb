//! Rust parity test for `agent/redaction/__init__.py` @ a6d60ed.
//!
//! Source-as-oracle: upstream is a docstring-only facade with no dedicated
//! test package. The only observable value is `__doc__`, published as
//! `hermes_agent::redaction::PACKAGE_DOC`; `__all__ == []` (the package
//! re-exports nothing) is mirrored by the module surface being exactly that
//! one constant.

use hermes_agent::redaction::PACKAGE_DOC;

// TIER: unit — package docstring preserved verbatim.
// PARITY: agent/redaction/__init__.py @ a6d60ed
#[test]
fn redaction_package_doc_matches_upstream() {
    assert_eq!(
        PACKAGE_DOC,
        "Redaction topic modules that outgrew ``agent/redact.py``.\n\n``agent/redact.py`` stays the public entry point (``redact_sensitive_text`` and friends); its\nolder flat ``agent/redact_*.py`` siblings stay until touched. New redaction topics live here:\n\n- ``cdp_path``: masks the session token a Chrome DevTools URL carries in its path.\n- ``field_dumps``: masks ``field password = \"\u{2026}\"`` style labelled dumps and YAML config fields.\n- ``exact_stream``: masks registered exact secret values (vault, secret sources, the sudo\n  password) in output as it streams, before any output cap can cut a value in two.\n\nImport the topic module directly; this package re-exports nothing.\n"
    );
}
