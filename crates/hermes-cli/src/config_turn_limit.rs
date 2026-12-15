//! Formatting for resolved foreground turn budgets.
//!
//! PARITY: hermes_cli/config_turn_limit.py @ a6d60ed (`turn_limit_label`).
//! PORT SEAM: upstream's sentinel is `sys.maxsize` (platform-dependent);
//! this port pins the 64-bit value as `i64::MAX`.

/// Platform-sized "no limit" sentinel (`sys.maxsize` at a6d60ed on 64-bit).
pub const TURN_LIMIT_UNLIMITED: i64 = i64::MAX;

/// How a resolved turn limit reads on screen.
pub fn turn_limit_label(limit: i64) -> String {
    if limit == TURN_LIMIT_UNLIMITED {
        "unlimited".to_string()
    } else {
        limit.to_string()
    }
}
