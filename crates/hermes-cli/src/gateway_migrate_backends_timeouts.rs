//! Shared timeout budgets for `hermes gateway migrate --backends`.
//!
//! PARITY: `hermes_cli/gateway_migrate_backends_timeouts.py` @ a6d60ed.
//! The plan, host, and apply engine import this one leaf so all three read
//! the same budgets without cyclic imports.

/// Upper bound for the new gateway to answer on every address.
pub const VERIFY_SECONDS: f64 = 300.0;

/// Upper bound for `start_gateway` to hand over to a replacement process.
pub const RESTART_HANDOFF_SECONDS: f64 = 240.0;

/// Upper bound for the old backend to answer again during rollback or
/// `--restore`.
pub const ROLLBACK_VERIFY_SECONDS: f64 = 60.0;
