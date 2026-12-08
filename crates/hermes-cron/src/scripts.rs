//! Scripts shipped with the cron subsystem (runnable via ``python3 -m cron.scripts.<name>``).
//!
//! PARITY: `cron/scripts/__init__.py` @ a6d60ed. Upstream is a docstring-only
//! package marker: its observable value is `cron.scripts.__doc__`, pinned as
//! [`PACKAGE_DOC`] so the contract is compiled and testable in Rust.

/// `cron.scripts.__doc__` @ a6d60ed, verbatim (RST backticks included).
pub const PACKAGE_DOC: &str =
    "Scripts shipped with the cron subsystem (runnable via ``python3 -m cron.scripts.<name>``).";
