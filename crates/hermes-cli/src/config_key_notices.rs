//! Notice printed for a config key path the schema does not know.
//!
//! PARITY: `hermes_cli/config_key_notices.py` @ a6d60ed (whole module).

use crate::colors::{color, Colors};

/// The refusal for a known key given under the wrong prefix
/// (`gateway.discord.foo`), with an optional suggestion line.
///
/// PARITY: `unknown_subkey_refusal`.
pub fn unknown_subkey_refusal(key: &str, suggestion: Option<&str>) -> String {
    let mut lines = vec![color(
        &format!("✗ '{key}' is not a recognized config key — nothing was written."),
        &[Colors::RED],
    )];
    if let Some(suggestion) = suggestion {
        lines.push(color(&format!("  Did you mean: {suggestion}"), &[Colors::YELLOW]));
    }
    lines.push(color(
        "  (Custom top-level keys are supported; use --force to write this path anyway.)",
        &[Colors::DIM],
    ));
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusal_without_suggestion_has_two_lines() {
        let out = unknown_subkey_refusal("gateway.discord.foo", None);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("✗ 'gateway.discord.foo' is not a recognized config key"));
        assert!(lines[0].contains("nothing was written."));
        assert!(lines[1].contains("Custom top-level keys are supported"));
        assert!(lines[1].contains("--force"));
    }

    #[test]
    fn refusal_with_suggestion_inserts_did_you_mean() {
        let out = unknown_subkey_refusal("gateway.discord.chanels", Some("gateway.discord.channels"));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1].trim(), "Did you mean: gateway.discord.channels");
    }
}
