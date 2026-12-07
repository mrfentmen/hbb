//! Shared timeout budgets for `hermes gateway migrate --backends`.
//!
//! PARITY: hermes_cli/gateway_migrate_backends_timeouts.py @ a6d60ed
//! (three module constants).

/// Upper bound for the new gateway to answer on every address.
pub const VERIFY_SECONDS: f64 = 300.0;
/// Advisory upper bound for handing over to a replacement process.
pub const RESTART_HANDOFF_SECONDS: f64 = 240.0;
/// Upper bound for the old backend to answer during rollback/restore.
pub const ROLLBACK_VERIFY_SECONDS: f64 = 60.0;
