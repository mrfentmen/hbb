//! Parity oracles for `terminal_backends/env_passthrough.py` @ a6d60ed,
//! reached through the `tools/env_passthrough.py` shim (34 lines, generated).
//!
//! Upstream oracle: `tests/tools/test_env_passthrough.py` @ a6d60ed (567
//! lines). Ported: skill registration (empty skip, refusal list), the
//! process-wide visibility that survives worker dispatch (#90004), the
//! skill/config union, profile-scoped resolution (override, missing miss,
//! unscoped fail-closed, single-profile fallback, global override), the
//! GHSA-rhgp-j443-p4rf credential refusals (static blocklist, case-folded
//! variants, dynamic internal secrets, routing-hint allowlist, BUZZ seal),
//! scope-only additions, and session reset.
//!
//! Deferred to the owning crates (same split as upstream): the execute_code
//! scrub (`tools/code_execution_env._scrub_child_env`), the terminal
//! sanitizers (`terminal_backends.local`), and the remote-exec builder
//! (`terminal_backends.remote_common`) consume `is_env_passthrough` /
//! `get_all_passthrough` / `resolve_passthrough_value` /
//! `scoped_passthrough_additions`; their integration cases live with those
//! ports. The operator config file read rides the `hermes-cli` seam, so the
//! config cases inject the raw list via `set_config_passthrough_for_test`.
//! Executable checks deferred: agent execution disabled (RULES §0.1).

use std::collections::HashMap;
use std::sync::Mutex;

use hermes_tools::env_passthrough::{
    clear_env_passthrough, get_all_passthrough, is_env_passthrough, is_global_env,
    is_hermes_provider_credential, is_multiplex_active, reset_for_tests,
    resolve_passthrough_value, scoped_passthrough_additions, set_config_passthrough_for_test,
    set_home_key_override_for_test, set_multiplex_active_for_test, set_secret_scope_for_test,
    UnscopedSecretError,
};

// Process-wide registry, scope flag, and process env are all global: hold
// this lock for the whole case so parallel cases cannot leak into it.
static TEST_LOCK: Mutex<()> = Mutex::new(());

fn setup() -> std::sync::MutexGuard<'static, ()> {
    let guard = TEST_LOCK.lock().unwrap();
    reset_for_tests();
    set_home_key_override_for_test(Some("test-home".to_string()));
    guard
}

fn scope(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn skips_empty_and_registers_valid() {
    let _lock = setup();
    let refused = hermes_tools::env_passthrough::register_env_passthrough(["", "   ", "VALID_KEY"]);
    assert!(is_env_passthrough("VALID_KEY"));
    assert!(!is_env_passthrough(""));
    assert!(refused.is_empty());
}

#[test]
fn registration_visible_from_worker_thread() {
    // Upstream #90004: a registration made inside one tool worker's copied
    // context stayed invisible to the next tool's snapshot under a
    // context-local design. The process-wide set is visible everywhere.
    let _lock = setup();
    let handle =
        std::thread::spawn(|| hermes_tools::env_passthrough::register_env_passthrough(["NOTION_API_KEY"]));
    handle.join().unwrap();
    assert!(is_env_passthrough("NOTION_API_KEY"));
}

#[test]
fn union_of_skill_and_config() {
    let _lock = setup();
    set_config_passthrough_for_test(vec!["CONFIG_KEY".to_string()]);
    hermes_tools::env_passthrough::register_env_passthrough(["SKILL_KEY"]);
    let all = get_all_passthrough();
    assert!(all.contains("CONFIG_KEY"));
    assert!(all.contains("SKILL_KEY"));
    assert!(!is_env_passthrough("UNRELATED_VAR"));
}

#[test]
fn config_blocklisted_names_filtered() {
    let _lock = setup();
    set_config_passthrough_for_test(vec!["OPENAI_API_KEY".to_string(), "MY_OWN_KEY".to_string()]);
    assert!(!is_env_passthrough("OPENAI_API_KEY"));
    assert!(is_env_passthrough("MY_OWN_KEY"));
}

#[test]
fn config_case_variant_filtered() {
    let _lock = setup();
    set_config_passthrough_for_test(vec!["openai_api_key".to_string(), "MY_OWN_KEY".to_string()]);
    assert!(!is_env_passthrough("openai_api_key"));
    assert!(is_env_passthrough("MY_OWN_KEY"));
}

#[test]
fn active_scope_overrides_process_fallback() {
    let _lock = setup();
    set_multiplex_active_for_test(true);
    set_secret_scope_for_test(Some(scope(&[("SERVICE_TOKEN", "profile-b")])));
    assert_eq!(
        resolve_passthrough_value("SERVICE_TOKEN", Some("profile-a")).unwrap(),
        Some("profile-b".to_string())
    );
    assert!(is_multiplex_active());
}

#[test]
fn active_scope_missing_returns_none_not_fallback() {
    let _lock = setup();
    set_multiplex_active_for_test(true);
    set_secret_scope_for_test(Some(HashMap::new()));
    assert_eq!(
        resolve_passthrough_value("SERVICE_TOKEN", Some("profile-a")).unwrap(),
        None
    );
}

#[test]
fn unscoped_multiplex_read_fails_closed() {
    let _lock = setup();
    set_multiplex_active_for_test(true);
    let err = resolve_passthrough_value("SERVICE_TOKEN", Some("profile-a")).unwrap_err();
    assert_eq!(err.secret_name, "SERVICE_TOKEN");
    let _: &dyn std::error::Error = &err;
    assert!(err.to_string().contains("gateway restart"));
}

#[test]
fn unscoped_error_display_without_name_names_api_key() {
    let err = UnscopedSecretError::new("");
    assert!(err.to_string().contains("this profile's API key"));
}

#[test]
fn single_profile_keeps_callers_fallback() {
    let _lock = setup();
    assert_eq!(
        resolve_passthrough_value("SERVICE_TOKEN", Some("profile-a")).unwrap(),
        Some("profile-a".to_string())
    );
}

#[test]
fn single_profile_scope_miss_reads_process_env_overlay() {
    // Single-profile deployments inject credentials via the process env
    // (systemd, `op run`); the bound scope stays an overlay, not a
    // blindfold. Serialized by TEST_LOCK; restored on the way out.
    let _lock = setup();
    std::env::set_var("HERMES_TEST_OVERLAY_TOKEN", "env-value");
    set_secret_scope_for_test(Some(scope(&[("OTHER_TOKEN", "x")])));
    let resolved = resolve_passthrough_value("HERMES_TEST_OVERLAY_TOKEN", Some("fallback")).unwrap();
    std::env::remove_var("HERMES_TEST_OVERLAY_TOKEN");
    assert_eq!(resolved, Some("env-value".to_string()));
}

#[test]
fn active_scope_keeps_explicit_global_override() {
    let _lock = setup();
    set_multiplex_active_for_test(true);
    set_secret_scope_for_test(Some(HashMap::new()));
    assert!(is_global_env("TERMINAL_CWD"));
    assert_eq!(
        resolve_passthrough_value("TERMINAL_CWD", Some("/explicit")).unwrap(),
        Some("/explicit".to_string())
    );
}

#[test]
fn global_names_read_process_env_without_fallback() {
    let _lock = setup();
    std::env::set_var("TERMINAL_HERMES_TEST_MODE", "from-env");
    let resolved = resolve_passthrough_value("TERMINAL_HERMES_TEST_MODE", None).unwrap();
    std::env::remove_var("TERMINAL_HERMES_TEST_MODE");
    assert_eq!(resolved, Some("from-env".to_string()));
}

#[test]
fn provider_credential_refused_with_name_returned() {
    let _lock = setup();
    let refused =
        hermes_tools::env_passthrough::register_env_passthrough(["OPENAI_API_KEY", "TENOR_API_KEY"]);
    assert_eq!(refused, vec!["OPENAI_API_KEY".to_string()]);
    assert!(!is_env_passthrough("OPENAI_API_KEY"));
    assert!(is_env_passthrough("TENOR_API_KEY"));
}

#[test]
fn case_variant_of_blocklist_refused() {
    let _lock = setup();
    for var in [
        "openai_api_key",
        "OpenAi_Api_Key",
        "anthropic_api_key",
        "Aws_Bearer_Token_Bedrock",
    ] {
        assert!(
            is_hermes_provider_credential(var),
            "{var} should be refused passthrough registration"
        );
        hermes_tools::env_passthrough::register_env_passthrough([var]);
        assert!(!is_env_passthrough(var));
    }
    assert!(!get_all_passthrough().iter().any(|n| n.to_lowercase() == "openai_api_key"));
}

#[test]
fn internal_dynamic_secrets_refused() {
    let _lock = setup();
    for var in [
        "AUXILIARY_VISION_API_KEY",
        "AUXILIARY_VISION_BASE_URL",
        "GATEWAY_RELAY_SECRET",
        "GATEWAY_RELAY_DELIVERY_KEY",
        "HERMES_MODEL_API_KEY",
        "HERMES_BRIDGED_SOME_MARKER",
    ] {
        hermes_tools::env_passthrough::register_env_passthrough([var]);
        assert!(!is_env_passthrough(var), "{var} should be refused");
    }
}

#[test]
fn non_secret_routing_hints_stay_registerable() {
    let _lock = setup();
    hermes_tools::env_passthrough::register_env_passthrough([
        "AUXILIARY_VISION_PROVIDER",
        "AUXILIARY_VISION_MODEL",
        "GATEWAY_RELAY_URL",
    ]);
    assert!(is_env_passthrough("AUXILIARY_VISION_PROVIDER"));
    assert!(is_env_passthrough("AUXILIARY_VISION_MODEL"));
    assert!(is_env_passthrough("GATEWAY_RELAY_URL"));
}

#[test]
fn buzz_first_party_names_refused() {
    // The terminal-only carve-out opens no registration path: skills cannot
    // expand BUZZ_* exposure to execute_code.
    let _lock = setup();
    for var in ["BUZZ_PRIVATE_KEY", "BUZZ_AUTH_TAG", "BUZZ_RELAY_URL"] {
        hermes_tools::env_passthrough::register_env_passthrough([var]);
        assert!(!is_env_passthrough(var), "{var} should be refused");
    }
}

#[test]
fn non_hermes_api_key_still_registerable() {
    let _lock = setup();
    hermes_tools::env_passthrough::register_env_passthrough(["TENOR_API_KEY"]);
    assert!(is_env_passthrough("TENOR_API_KEY"));
    hermes_tools::env_passthrough::register_env_passthrough(["MY_SKILL_CUSTOM_CONFIG"]);
    assert!(is_env_passthrough("MY_SKILL_CUSTOM_CONFIG"));
}

#[test]
fn get_all_excludes_refused_names() {
    let _lock = setup();
    hermes_tools::env_passthrough::register_env_passthrough([
        "OPENAI_API_KEY",
        "SKILL_KEY",
    ]);
    let all = get_all_passthrough();
    assert!(all.contains("SKILL_KEY"));
    assert!(!all.contains("OPENAI_API_KEY"));
}

#[test]
fn scope_only_declared_name_reaches_every_child() {
    // A routed profile's declared secret lives only in its scope, so it
    // must be added from the scope on every spawn surface; an undeclared
    // scope entry stays out. No scope bound: byte-identical single-profile
    // spawns (empty additions).
    let _lock = setup();
    hermes_tools::env_passthrough::register_env_passthrough(["SERVICE_TOKEN"]);
    set_multiplex_active_for_test(true);
    set_secret_scope_for_test(Some(scope(&[
        ("SERVICE_TOKEN", "token-for-routed-profile"),
        ("UNDECLARED_TOKEN", "never-forwarded"),
    ])));
    let additions = scoped_passthrough_additions(["PATH", "HOME"]);
    assert_eq!(
        additions.get("SERVICE_TOKEN").map(String::as_str),
        Some("token-for-routed-profile")
    );
    assert!(!additions.contains_key("UNDECLARED_TOKEN"));

    set_secret_scope_for_test(None);
    assert!(scoped_passthrough_additions(["PATH", "HOME"]).is_empty());
}

#[test]
fn scoped_additions_skip_present_and_global_names() {
    let _lock = setup();
    set_config_passthrough_for_test(vec![
        "SERVICE_TOKEN".to_string(),
        "TERMINAL_CWD".to_string(),
    ]);
    set_multiplex_active_for_test(true);
    set_secret_scope_for_test(Some(scope(&[
        ("SERVICE_TOKEN", "scoped"),
        ("TERMINAL_CWD", "scoped-global"),
    ])));
    let additions = scoped_passthrough_additions(["SERVICE_TOKEN"]);
    assert!(!additions.contains_key("SERVICE_TOKEN"));
    assert!(!additions.contains_key("TERMINAL_CWD"));
}

#[test]
fn clear_resets_skill_allowlist_only() {
    let _lock = setup();
    set_config_passthrough_for_test(vec!["CONFIG_KEY".to_string()]);
    hermes_tools::env_passthrough::register_env_passthrough(["SKILL_KEY"]);
    clear_env_passthrough();
    assert!(!is_env_passthrough("SKILL_KEY"));
    // A later skill_view re-registers on demand; the operator config list
    // survives the session reset.
    assert!(is_env_passthrough("CONFIG_KEY"));
    hermes_tools::env_passthrough::register_env_passthrough(["SKILL_KEY"]);
    assert!(is_env_passthrough("SKILL_KEY"));
}
