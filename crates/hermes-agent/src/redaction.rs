//! PARITY: `agent/redaction/__init__.py` @ a6d60ed (docstring-only facade).
//!
//! Upstream has no executable code: `__all__` is empty and the package
//! "re-exports nothing" — its only observable value is
//! `agent.redaction.__doc__`, which names the topic modules that carry the
//! behavior (`cdp_path`, `field_dumps`, `exact_stream`). The verbatim text is
//! published as [`PACKAGE_DOC`] so the contract is compiled and testable in
//! Rust. Those topic modules are separate ledger rows; no stand-ins live here.

/// `agent.redaction.__doc__` @ a6d60ed, verbatim.
pub const PACKAGE_DOC: &str = "Redaction topic modules that outgrew ``agent/redact.py``.\n\n``agent/redact.py`` stays the public entry point (``redact_sensitive_text`` and friends); its\nolder flat ``agent/redact_*.py`` siblings stay until touched. New redaction topics live here:\n\n- ``cdp_path``: masks the session token a Chrome DevTools URL carries in its path.\n- ``field_dumps``: masks ``field password = \"\u{2026}\"`` style labelled dumps and YAML config fields.\n- ``exact_stream``: masks registered exact secret values (vault, secret sources, the sudo\n  password) in output as it streams, before any output cap can cut a value in two.\n\nImport the topic module directly; this package re-exports nothing.\n";
