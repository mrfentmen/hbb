//! Parity oracles for `terminal_backends/env_passthrough.py` @ a6d60ed.
//!
//! Upstream tests: `tests/tools/test_env_passthrough.py` (whole file) and the
//! registration half of `tests/tools/test_skill_env_passthrough.py`
//! (skill_view wiring itself lives in the unported skills crate; here the
//! registry contract it relies on is pinned). The execute_code / terminal /
//! remote-exec consumer surfaces are owned by their own lanes; this file pins
//! the registry plus the scope-resolution semantics those consumers read.
//!
//! Evidence tiers:
//! - unit: allowlist registration, credential refusal (static + dynamic),
//!   config allowlist + union, ownership re-check, scope resolution,
//!   scoped additions.
//! - seam: `set_config_passthrough_for_tests` stands in for
//!   `load_user_config_effective` + `cfg_get` (no yaml dependency);
//!   `set_secret_scope` / `set_multiplex_active` stand in for
//!   `agent.secret_scope`; `set_dynamic_blocked_for_tests` stands in for the
//!   adapter/config credential discovery; `set_blocklist_unavailable_for_tests`
//!   reproduces the import-failure fail-closed path.
//!
//! No executable check is run by the agent: `cargo test` is deferred to CI.

#[path = "../src/env_passthrough.rs"]
mod env_passthrough;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};

use env_passthrough::{
    clear_env_passthrough, get_all_passthrough, get_secret, is_env_passthrough,
    is_hermes_provider_credential, register_env_passthrough, reset_for_tests,
    resolve_passthrough_value, scoped_passthrough_additions, set_blocklist_unavailable_for_tests,
    set_config_passthrough_for_tests, set_dynamic_blocked_for_tests, set_multiplex_active,
    set_secret_scope,
};

/// Process-wide registry + env reads: serialize every test.
static TEST_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap()
}

fn scope(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

struct EnvGuard {
    saved: Vec<(&'static str, Option<String>)>,
}

impl EnvGuard {
    fn set(key: &'static str, value: &str) -> Self {
        let old = std::env::var(key).ok();
        std::env::set_var(key, value);
        EnvGuard {
            saved: vec![(key, old)],
        }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, old) in &self.saved {
            match old {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
    }
}

// ── skill allowlist ─────────────────────────────────────────────────────────

#[test]
fn skips_empty_names() {
    let _guard = lock();
    reset_for_tests();
    let refused = register_env_passthrough(["", "  ", "VALID_KEY"]);
    assert!(is_env_passthrough("VALID_KEY"));
    assert!(!is_env_passthrough(""));
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
fn registration_is_process_wide_across_threads() {
    // Upstream guards the ContextVar snapshot race (#90004): a registration
    // made inside one tool worker must be visible to the next tool. The Rust
    // registry is process-wide, so a worker-thread registration is visible on
    // the submitting thread with no context plumbing.
    let _guard = lock();
    reset_for_tests();
    let handle = std::thread::spawn(|| {
        register_env_passthrough(["NOTION_API_KEY"]);
    });
    handle.join().unwrap();
    assert!(is_env_passthrough("NOTION_API_KEY"));
}

// ── credential refusal (GHSA-rhgp-j443-p4rf) ────────────────────────────────

#[test]
fn refuses_static_provider_credentials() {
    let _guard = lock();
    reset_for_tests();
    let refused = register_env_passthrough(["OPENAI_API_KEY"]);
    assert_eq!(refused, vec!["OPENAI_API_KEY".to_string()]);
    assert!(!is_env_passthrough("OPENAI_API_KEY"));
    assert!(!get_all_passthrough().contains("OPENAI_API_KEY"));
}

#[test]
fn refuses_case_variants_of_blocklist() {
    // The remote-exec env builder resolves case-insensitively on Windows, so
    // `openai_api_key` would tunnel the real OPENAI_API_KEY into children.
    let _guard = lock();
    reset_for_tests();
    for var in [
        "openai_api_key",
        "OpenAi_Api_Key",
        "anthropic_api_key",
        "Aws_Bearer_Token_Bedrock",
    ] {
        let refused = register_env_passthrough([var]);
        assert_eq!(refused, vec![var.to_string()], "{var}");
        assert!(!is_env_passthrough(var), "{var}");
    }
    // AWS_BEARER_TOKEN_BEDROCK is the only AWS credential Hermes manages; the
    // general AWS chain stays inheritable by design (local_env_policy).
    assert!(is_hermes_provider_credential("AWS_BEARER_TOKEN_BEDROCK"));
    assert!(!is_hermes_provider_credential("AWS_ACCESS_KEY_ID"));
}

#[test]
fn refuses_dynamic_internal_secrets_but_allows_routing_hints() {
    let _guard = lock();
    reset_for_tests();
    for var in [
        "AUXILIARY_VISION_API_KEY",
        "AUXILIARY_VISION_BASE_URL",
        "GATEWAY_RELAY_SECRET",
        "GATEWAY_RELAY_DELIVERY_KEY",
        "HERMES_MODEL_API_KEY",
        "HERMES_BRIDGED_OWNER",
    ] {
        assert!(register_env_passthrough([var]).contains(&var.to_string()));
        assert!(!is_env_passthrough(var), "{var}");
    }
    register_env_passthrough([
        "AUXILIARY_VISION_PROVIDER",
        "AUXILIARY_VISION_MODEL",
        "GATEWAY_RELAY_URL",
    ]);
    assert!(is_env_passthrough("AUXILIARY_VISION_PROVIDER"));
    assert!(is_env_passthrough("AUXILIARY_VISION_MODEL"));
    assert!(is_env_passthrough("GATEWAY_RELAY_URL"));
}

#[test]
fn refuses_dynamic_adapter_secrets_and_first_party_buzz_names() {
    // Upstream the BUZZ_* / adapter names arrive via the plugin + config
    // discovery this seam stands in for; the GHSA seal keeps them refused and
    // the terminal-only carve-out opens no registration path (local.rs owns
    // the carve-out, not this registry).
    let _guard = lock();
    reset_for_tests();
    set_dynamic_blocked_for_tests(vec![
        "BUZZ_PRIVATE_KEY".to_string(),
        "BUZZ_AUTH_TAG".to_string(),
        "BUZZ_RELAY_URL".to_string(),
        "OP_SERVICE_ACCOUNT_TOKEN".to_string(),
    ]);
    for var in [
        "BUZZ_PRIVATE_KEY",
        "BUZZ_AUTH_TAG",
        "BUZZ_RELAY_URL",
        "OP_SERVICE_ACCOUNT_TOKEN",
    ] {
        assert!(register_env_passthrough([var]).contains(&var.to_string()));
        assert!(!is_env_passthrough(var), "{var}");
    }
    set_dynamic_blocked_for_tests(Vec::new());
}

#[test]
fn third_party_keys_stay_registerable() {
    // TENOR_API_KEY is the real gif-search skill example: non-Hermes keys
    // must keep working.
    let _guard = lock();
    reset_for_tests();
    assert!(register_env_passthrough(["TENOR_API_KEY"]).is_empty());
    assert!(register_env_passthrough(["MY_SKILL_CUSTOM_CONFIG"]).is_empty());
    assert!(is_env_passthrough("TENOR_API_KEY"));
    assert!(is_env_passthrough("MY_SKILL_CUSTOM_CONFIG"));
}

#[test]
fn blocklist_import_failure_fails_closed() {
    let _guard = lock();
    reset_for_tests();
    set_blocklist_unavailable_for_tests(true);
    assert!(is_hermes_provider_credential("OPENAI_API_KEY"));
    assert!(is_hermes_provider_credential("ANTHROPIC_API_KEY"));
    // Conservative direction: an unknown non-Hermes key is refused too while
    // the blocklist cannot be read.
    assert!(is_hermes_provider_credential("TENOR_API_KEY"));
    let refused = register_env_passthrough(["OPENAI_API_KEY", "TENOR_API_KEY"]);
    assert_eq!(
        refused,
        vec!["OPENAI_API_KEY".to_string(), "TENOR_API_KEY".to_string()]
    );
    assert!(!is_env_passthrough("OPENAI_API_KEY"));
    set_blocklist_unavailable_for_tests(false);
    reset_for_tests();
    assert!(is_env_passthrough("TENOR_API_KEY") || {
        register_env_passthrough(["TENOR_API_KEY"]);
        is_env_passthrough("TENOR_API_KEY")
    });
}

#[test]
fn ownership_change_after_acceptance_is_rechecked() {
    // A name accepted while benign becomes denied once a platform plugin
    // declares it as `required_env`: every consumer re-checks.
    let _guard = lock();
    reset_for_tests();
    register_env_passthrough(["SERVICE_TOKEN"]);
    assert!(is_env_passthrough("SERVICE_TOKEN"));
    set_dynamic_blocked_for_tests(vec!["SERVICE_TOKEN".to_string()]);
    assert!(!is_env_passthrough("SERVICE_TOKEN"));
    assert!(!get_all_passthrough().contains("SERVICE_TOKEN"));
}

// ── config allowlist ────────────────────────────────────────────────────────

#[test]
fn reads_from_config_and_unions_with_skill_names() {
    let _guard = lock();
    reset_for_tests();
    set_config_passthrough_for_tests(Some(vec![
        "MY_CUSTOM_KEY".to_string(),
        "ANOTHER_TOKEN".to_string(),
    ]));
    assert!(is_env_passthrough("MY_CUSTOM_KEY"));
    assert!(is_env_passthrough("ANOTHER_TOKEN"));
    assert!(!is_env_passthrough("UNRELATED_VAR"));

    register_env_passthrough(["SKILL_KEY"]);
    let all = get_all_passthrough();
    assert!(all.contains("SKILL_KEY"));
    assert!(all.contains("MY_CUSTOM_KEY"));
    assert_eq!(
        all,
        BTreeSet::from([
            "ANOTHER_TOKEN".to_string(),
            "MY_CUSTOM_KEY".to_string(),
            "SKILL_KEY".to_string(),
        ])
    );
}

#[test]
fn config_allowlist_refuses_case_variant_credentials() {
    let _guard = lock();
    reset_for_tests();
    set_config_passthrough_for_tests(Some(vec![
        "openai_api_key".to_string(),
        "MY_OWN_KEY".to_string(),
    ]));
    assert!(!is_env_passthrough("openai_api_key"));
    assert!(is_env_passthrough("MY_OWN_KEY"));
}

#[test]
fn clear_resets_skill_names_but_keeps_config() {
    let _guard = lock();
    reset_for_tests();
    set_config_passthrough_for_tests(Some(vec!["CONFIG_KEY".to_string()]));
    register_env_passthrough(["SKILL_KEY"]);
    clear_env_passthrough();
    assert!(!is_env_passthrough("SKILL_KEY"));
    assert!(is_env_passthrough("CONFIG_KEY"));
}

// ── profile-scoped resolution ───────────────────────────────────────────────

#[test]
fn active_scope_overrides_process_fallback() {
    let _guard = lock();
    reset_for_tests();
    set_multiplex_active(true);
    set_secret_scope(Some(scope(&[("SERVICE_TOKEN", "profile-b")])));
    assert_eq!(
        resolve_passthrough_value("SERVICE_TOKEN", Some("profile-a")).unwrap(),
        Some("profile-b".to_string())
    );
}

#[test]
fn active_scope_does_not_fall_back_to_another_profile() {
    let _guard = lock();
    reset_for_tests();
    set_multiplex_active(true);
    set_secret_scope(Some(BTreeMap::new()));
    assert_eq!(
        resolve_passthrough_value("SERVICE_TOKEN", Some("profile-a")).unwrap(),
        None
    );
}

#[test]
fn unscoped_multiplex_read_fails_closed() {
    let _guard = lock();
    reset_for_tests();
    set_multiplex_active(true);
    let err = resolve_passthrough_value("SERVICE_TOKEN", Some("profile-a")).unwrap_err();
    assert_eq!(err.secret_name, "SERVICE_TOKEN");
    assert!(err.to_string().contains("hermes gateway restart"));
    // get_secret raises the same way (fail-closed, fallback ignored).
    assert!(get_secret("SERVICE_TOKEN", Some("profile-a")).is_err());
}

#[test]
fn single_profile_keeps_caller_fallback_without_env_read() {
    let _guard = lock();
    reset_for_tests();
    assert_eq!(
        resolve_passthrough_value("SERVICE_TOKEN", Some("profile-a")).unwrap(),
        Some("profile-a".to_string())
    );
}

#[test]
fn single_profile_scope_miss_falls_through_to_process_env() {
    // Outside multiplexing the scope is a `.env` overlay, not a blindfold
    // (systemd / `op run` inject via the process env).
    let _guard = lock();
    reset_for_tests();
    let _env = EnvGuard::set("PARITY_OVERLAY_TOKEN", "from-process-env");
    set_secret_scope(Some(BTreeMap::new()));
    assert_eq!(
        get_secret("PARITY_OVERLAY_TOKEN", Some("fallback")).unwrap(),
        Some("from-process-env".to_string())
    );
}

#[test]
fn active_scope_keeps_explicit_global_override() {
    let _guard = lock();
    reset_for_tests();
    set_multiplex_active(true);
    set_secret_scope(Some(BTreeMap::new()));
    assert_eq!(
        resolve_passthrough_value("TERMINAL_CWD", Some("/explicit")).unwrap(),
        Some("/explicit".to_string())
    );
}

// ── scoped additions ────────────────────────────────────────────────────────

#[test]
fn scoped_additions_supply_routed_names_only() {
    let _guard = lock();
    reset_for_tests();
    register_env_passthrough(["SERVICE_TOKEN"]);
    set_multiplex_active(true);
    set_secret_scope(Some(scope(&[
        ("SERVICE_TOKEN", "token-for-routed-profile"),
        ("UNDECLARED_TOKEN", "never-forwarded"),
    ])));
    let additions =
        scoped_passthrough_additions([String::from("PATH"), String::from("HOME")]);
    assert_eq!(
        additions.get("SERVICE_TOKEN").map(String::as_str),
        Some("token-for-routed-profile")
    );
    assert!(!additions.contains_key("UNDECLARED_TOKEN"));

    // Present names are not re-added; globals are never added from scope.
    register_env_passthrough(["PRESENT_TOKEN", "TERMINAL_EXTRA"]);
    set_secret_scope(Some(scope(&[
        ("SERVICE_TOKEN", "token-for-routed-profile"),
        ("PRESENT_TOKEN", "already-there"),
        ("TERMINAL_EXTRA", "global-wins"),
    ])));
    let additions = scoped_passthrough_additions(["PRESENT_TOKEN"]);
    assert!(!additions.contains_key("PRESENT_TOKEN"));
    assert!(!additions.contains_key("TERMINAL_EXTRA"));
    assert!(additions.contains_key("SERVICE_TOKEN"));
}

#[test]
fn scoped_additions_empty_without_scope() {
    let _guard = lock();
    reset_for_tests();
    register_env_passthrough(["SERVICE_TOKEN"]);
    set_multiplex_active(true);
    assert!(scoped_passthrough_additions(["PATH"]).is_empty());
}
