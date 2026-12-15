<<<<<<< HEAD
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
=======
//! Rust parity tests for `hermes_cli.config_key_notices` @ a6d60ed.
//!
//! // PARITY: hermes_cli/config_key_notices.py @ a6d60ed
//!
//! No dedicated upstream test file at pin; these cases pin the printed text.

use std::sync::Mutex;

use hermes_cli::unknown_subkey_refusal;

static ENV_LOCK: Mutex<()> = Mutex::new(());

// TIER: unit — refusal has three lines with a suggestion, two without.
#[test]
fn unit_unknown_subkey_refusal_text() {
    let _guard = ENV_LOCK.lock().unwrap();
    unsafe { std::env::set_var("NO_COLOR", "1") };
    let with = unknown_subkey_refusal("gateway.discord.foo", Some("gateway.discord.token"));
    let without = unknown_subkey_refusal("gateway.discord.foo", None);
    unsafe { std::env::remove_var("NO_COLOR") };
    assert_eq!(
        with,
        concat!(
            "✗ 'gateway.discord.foo' is not a recognized config key — nothing was written.\n",
            "  Did you mean: gateway.discord.token\n",
            "  (Custom top-level keys are supported; use --force to write this path anyway.)"
        )
    );
    assert_eq!(
        without,
        concat!(
            "✗ 'gateway.discord.foo' is not a recognized config key — nothing was written.\n",
            "  (Custom top-level keys are supported; use --force to write this path anyway.)"
        )
    );
}

// TIER: unit — an empty suggestion is treated as absent.
#[test]
fn unit_empty_suggestion_is_absent() {
    let _guard = ENV_LOCK.lock().unwrap();
    unsafe { std::env::set_var("NO_COLOR", "1") };
    let text = unknown_subkey_refusal("k", Some(""));
    unsafe { std::env::remove_var("NO_COLOR") };
    assert!(!text.contains("Did you mean"));
    assert!(text.contains("nothing was written"));
>>>>>>> 654ff1c5 (port(cli): key notices, tui wrap and gateway timeouts at a6d60ed)
}
