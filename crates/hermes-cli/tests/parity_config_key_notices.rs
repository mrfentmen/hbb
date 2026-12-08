//! Rust parity tests for `hermes_cli/config_key_notices.py` @ a6d60ed.
//! No dedicated upstream test file at the pin; these cases pin the refusal
//! text and the truthiness of the optional suggestion.

use hermes_cli::config_key_notices::unknown_subkey_refusal;

#[test]
fn refusal_names_the_key_and_says_nothing_was_written() {
    let text = unknown_subkey_refusal("gateway.discord.foo", None);
    assert_eq!(
        text,
        "✗ 'gateway.discord.foo' is not a recognized config key — nothing was written.\n  (Custom top-level keys are supported; use --force to write this path anyway.)"
    );
}

#[test]
fn suggestion_is_appended_as_a_second_line() {
    let text = unknown_subkey_refusal("gateway.discord.foo", Some("gateway.discord.token"));
    assert_eq!(
        text,
        "✗ 'gateway.discord.foo' is not a recognized config key — nothing was written.\n  Did you mean: gateway.discord.token\n  (Custom top-level keys are supported; use --force to write this path anyway.)"
    );
}

#[test]
fn empty_suggestion_is_falsy_and_adds_no_line() {
    assert_eq!(
        unknown_subkey_refusal("gateway.discord.foo", Some("")),
        unknown_subkey_refusal("gateway.discord.foo", None)
    );
}
