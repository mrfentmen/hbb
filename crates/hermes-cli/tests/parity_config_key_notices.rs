//! Rust parity tests for `hermes_cli.config_key_notices` @ a6d60ed.
//!
//! The pinned tree has no dedicated upstream test file; these cases are
//! derived from `unknown_subkey_refusal` and pin its exact text, suggestion
//! truthiness, and line order.

use std::sync::Mutex;

use hermes_cli::unknown_subkey_refusal;

static ENV_LOCK: Mutex<()> = Mutex::new(());

const REFUSAL: &str =
    "✗ 'gateway.discord.foo' is not a recognized config key — nothing was written.";
const FOOTER: &str =
    "  (Custom top-level keys are supported; use --force to write this path anyway.)";

#[test]
fn refusal_without_suggestion_has_two_lines() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("NO_COLOR", "1") };
    let rendered = unknown_subkey_refusal("gateway.discord.foo", None);
    unsafe { std::env::remove_var("NO_COLOR") };

    assert_eq!(rendered, format!("{REFUSAL}\n{FOOTER}"));
}

#[test]
fn suggestion_is_indented_between_refusal_and_footer() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("NO_COLOR", "1") };
    let rendered = unknown_subkey_refusal("gateway.discord.foo", Some("gateway.discord.token"));
    unsafe { std::env::remove_var("NO_COLOR") };

    assert_eq!(
        rendered,
        format!("{REFUSAL}\n  Did you mean: gateway.discord.token\n{FOOTER}")
    );
}

#[test]
fn empty_suggestion_is_falsey_in_python_and_prints_no_hint() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe { std::env::set_var("NO_COLOR", "1") };
    let rendered = unknown_subkey_refusal("gateway.discord.foo", Some(""));
    unsafe { std::env::remove_var("NO_COLOR") };

    assert_eq!(rendered, format!("{REFUSAL}\n{FOOTER}"));
}
