//! Parity tests for `hermes_cli.config_key_notices`.
//!
//! No upstream test module exists for this file (checked @ a6d60ed —
//! `tests/hermes_cli/test_config_key_notices.py` 404s); these assert the
//! docstring/formatting contract directly against `unknown_subkey_refusal`.

use hermes_cli::config_key_notices::unknown_subkey_refusal;

#[test]
fn refusal_without_suggestion_names_key_and_force_hint() {
    let out = unknown_subkey_refusal("gateway.discord.foo", None);
    assert!(out.contains("'gateway.discord.foo' is not a recognized config key"));
    assert!(out.contains("nothing was written."));
    assert!(out.contains("--force to write this path anyway."));
    assert!(!out.contains("Did you mean"));
    assert_eq!(out.lines().count(), 2);
}

#[test]
fn refusal_with_suggestion_inserts_did_you_mean_line() {
    let out = unknown_subkey_refusal("gateway.discord.foo", Some("gateway.discord.token"));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[1].contains("Did you mean: gateway.discord.token"));
}

#[test]
fn empty_suggestion_behaves_like_none() {
    // Python `if suggestion:` — empty string is falsy.
    let out = unknown_subkey_refusal("a.b", Some(""));
    assert!(!out.contains("Did you mean"));
    assert_eq!(out.lines().count(), 2);
}
