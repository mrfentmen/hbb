//! Notices `hermes config set` prints for a key path the schema does not know.
//!
//! PARITY: `hermes_cli/config_key_notices.py` @ a6d60ed
//! (`unknown_subkey_refusal`).

use crate::colors::{color, Colors};

/// The refusal for a known key given under the wrong prefix
/// (`gateway.discord.foo`).
///
/// PARITY: `unknown_subkey_refusal` (upstream lines 8-16). `suggestion`
/// follows Python truthiness: an empty string suppresses the hint.
pub fn unknown_subkey_refusal(key: &str, suggestion: Option<&str>) -> String {
    let mut lines = vec![color(
        &format!("✗ '{key}' is not a recognized config key — nothing was written."),
        &[Colors::RED],
    )];
    if let Some(suggestion) = suggestion.filter(|value| !value.is_empty()) {
        lines.push(color(
            &format!("  Did you mean: {suggestion}"),
            &[Colors::YELLOW],
        ));
    }
    lines.push(color(
        "  (Custom top-level keys are supported; use --force to write this path anyway.)",
        &[Colors::DIM],
    ));
    lines.join("\n")
}
