//! Parity oracles for `tools/terminal_scope.py` @ a6d60ed (shim) and its
//! target `terminal_backends/terminal_scope.py`.
//!
//! Covered upstream behavior (`tests/tools/test_terminal_scope_multiplex.py`
//! and `tests/terminal_backends/test_terminal_scope_managed.py`):
//! no-scope reads keep process-env behavior; a scoped read never falls
//! through to ambient env; refusal fails closed; list/dict config values
//! encode as JSON, never repr. Gateway/config-file builders belong to other
//! lanes and are not exercised here.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use hermes_tools::terminal_scope;

fn scoped(policy: &[(&str, &str)]) -> HashMap<String, String> {
    policy
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn assert_std_error<E: std::error::Error>(_: &E) {}

#[test]
fn no_scope_keeps_process_env_behavior() {
    // test_no_scope_keeps_process_env_behavior: unscoped reads are the
    // process env, then the default.
    assert!(terminal_scope::get_terminal_scope().is_none());
    std::env::set_var("HERMS_SCOPE_TEST_PRESENT", "scoped-value");
    std::env::remove_var("HERMS_SCOPE_TEST_ABSENT");
    assert_eq!(
        terminal_scope::terminal_env("HERMS_SCOPE_TEST_PRESENT", "").unwrap(),
        "scoped-value"
    );
    assert_eq!(
        terminal_scope::terminal_env("HERMS_SCOPE_TEST_ABSENT", "fallback").unwrap(),
        "fallback"
    );
    std::env::remove_var("HERMS_SCOPE_TEST_PRESENT");
}

#[test]
fn scoped_read_never_falls_through_to_process_env() {
    // test_scoped_read_never_falls_through_to_process_env: an omitted key
    // yields the default, never the ambient value.
    std::env::set_var("HERMS_SCOPE_TEST_AMBIENT", "launch-secret");
    let token = terminal_scope::set_terminal_scope(scoped(&[("TERMINAL_ENV", "local")]));
    assert_eq!(
        terminal_scope::terminal_env("TERMINAL_ENV", "").unwrap(),
        "local"
    );
    assert_eq!(
        terminal_scope::terminal_env("HERMS_SCOPE_TEST_AMBIENT", "").unwrap(),
        ""
    );
    assert_eq!(
        terminal_scope::terminal_env("HERMS_SCOPE_TEST_AMBIENT", "dflt").unwrap(),
        "dflt"
    );
    assert_eq!(
        std::env::var("HERMS_SCOPE_TEST_AMBIENT").unwrap(),
        "launch-secret"
    );
    terminal_scope::reset_terminal_scope(token);
    std::env::remove_var("HERMS_SCOPE_TEST_AMBIENT");
    assert!(terminal_scope::get_terminal_scope().is_none());
}

#[test]
fn refusal_scope_fails_closed() {
    // test_malformed_profile_config_refuses_execution: under a refusal
    // scope every read raises instead of running on ambient policy.
    let _guard = terminal_scope::install_refusal_scope("cannot parse config.yaml");
    assert!(matches!(
        terminal_scope::get_terminal_scope(),
        Some(terminal_scope::ActiveScope::Refusal(_))
    ));
    let err = terminal_scope::terminal_env("TERMINAL_ENV", "").unwrap_err();
    assert_eq!(
        err.to_string(),
        "terminal policy unavailable for this profile: cannot parse config.yaml"
    );
    assert_eq!(
        err.message(),
        "terminal policy unavailable for this profile: cannot parse config.yaml"
    );
    let denial = terminal_scope::enforce_no_refusal().unwrap_err();
    assert!(denial.to_string().contains("cannot parse config.yaml"));
    assert_std_error(&denial);
    let unavailable = terminal_scope::TerminalPolicyUnavailable::new("terminal policy gone");
    assert_eq!(unavailable.message(), "terminal policy gone");
    let refusal = terminal_scope::TerminalPolicyRefusal::new("r");
    assert_eq!(refusal.reason(), "r");
}

#[test]
fn nested_scopes_restore_outer_on_reset() {
    let outer = terminal_scope::set_terminal_scope(scoped(&[("TERMINAL_ENV", "local")]));
    let inner = terminal_scope::set_terminal_scope(scoped(&[("TERMINAL_ENV", "docker")]));
    assert_eq!(
        terminal_scope::terminal_env("TERMINAL_ENV", "").unwrap(),
        "docker"
    );
    terminal_scope::reset_terminal_scope(inner);
    assert_eq!(
        terminal_scope::terminal_env("TERMINAL_ENV", "").unwrap(),
        "local"
    );
    let stray = terminal_scope::set_refusal_scope("boom");
    assert!(terminal_scope::enforce_no_refusal().is_err());
    terminal_scope::reset_terminal_scope(stray);
    assert!(terminal_scope::enforce_no_refusal().is_ok());
    terminal_scope::reset_terminal_scope(outer);
    assert!(terminal_scope::get_terminal_scope().is_none());
}

#[test]
fn guard_resets_bounded_scope_on_drop() {
    // install_and_reset_profile_terminal_scope: the turn boundary resets.
    {
        let _guard = terminal_scope::install_scope(scoped(&[("TERMINAL_ENV", "local")]));
        assert_eq!(
            terminal_scope::terminal_env("TERMINAL_ENV", "").unwrap(),
            "local"
        );
    }
    assert!(terminal_scope::get_terminal_scope().is_none());
}

#[test]
fn deferred_policy_builds_once_on_first_read() {
    let calls = Arc::new(AtomicUsize::new(0));
    let probe = calls.clone();
    let deferred = Arc::new(terminal_scope::DeferredTerminalPolicy::new(move || {
        probe.fetch_add(1, Ordering::SeqCst);
        Ok(scoped(&[("TERMINAL_ENV", "local")]))
    }));
    let token = terminal_scope::set_deferred_scope(deferred);
    assert_eq!(
        terminal_scope::terminal_env("TERMINAL_ENV", "").unwrap(),
        "local"
    );
    assert_eq!(
        terminal_scope::terminal_env("TERMINAL_ENV", "").unwrap(),
        "local"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    terminal_scope::reset_terminal_scope(token);
}

#[test]
fn deferred_build_failure_becomes_refusal() {
    // prepare_profile_terminal_scope: never raises; unresolvable is refusal.
    let deferred = Arc::new(terminal_scope::DeferredTerminalPolicy::new(|_| {
        Err("cannot read .env".to_string())
    }));
    let token = terminal_scope::set_deferred_scope(deferred);
    assert!(matches!(
        terminal_scope::get_terminal_scope(),
        Some(terminal_scope::ActiveScope::Refusal(_))
    ));
    assert!(terminal_scope::terminal_env("TERMINAL_ENV", "").is_err());
    assert!(terminal_scope::enforce_no_refusal().is_err());
    terminal_scope::reset_terminal_scope(token);
}

#[test]
fn config_values_encode_json_not_repr() {
    // test_config_list_and_dict_values_are_json_not_repr: str() would emit
    // Python repr and break the consumer's json.loads.
    let list = serde_json::json!(["EMAIL_HOME_ADDRESS"]);
    assert_eq!(
        terminal_scope::terminal_env_value(&list).unwrap(),
        "[\"EMAIL_HOME_ADDRESS\"]"
    );
    let map = serde_json::json!({"FOO": "bar"});
    let encoded = terminal_scope::terminal_env_value(&map).unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&encoded).unwrap(), map);
    assert_eq!(
        terminal_scope::terminal_env_value(&serde_json::Value::String("local".into())).unwrap(),
        "local"
    );
    assert_eq!(
        terminal_scope::terminal_env_value(&serde_json::json!(22)).unwrap(),
        "22"
    );
    assert_eq!(
        terminal_scope::terminal_env_value(&serde_json::json!(true)).unwrap(),
        "true"
    );
    assert!(terminal_scope::terminal_env_value(&serde_json::Value::Null).is_none());
}

#[test]
fn mapping_insert_skips_placeholders_and_none() {
    // _apply_terminal_mapping: None is skipped; cwd placeholders resolve
    // per-surface later, never as policy values.
    let mut scope = HashMap::new();
    terminal_scope::policy_insert(&mut scope, "TERMINAL_ENV", Some("docker"));
    terminal_scope::policy_insert(&mut scope, "TERMINAL_CWD", Some("auto"));
    terminal_scope::policy_insert(&mut scope, "TERMINAL_CWD", Some(" . "));
    terminal_scope::policy_insert(&mut scope, "TERMINAL_TIMEOUT", None);
    assert_eq!(scope.get("TERMINAL_ENV").unwrap(), "docker");
    assert!(!scope.contains_key("TERMINAL_CWD"));
    assert!(!scope.contains_key("TERMINAL_TIMEOUT"));
    terminal_scope::policy_insert(&mut scope, "TERMINAL_CWD", Some("/work/proj"));
    assert_eq!(scope.get("TERMINAL_CWD").unwrap(), "/work/proj");
}

#[test]
fn tool_level_defaults_cover_tool_keys() {
    // _TOOL_LEVEL_DEFAULTS: total projection base before DEFAULT_CONFIG.
    let defaults: HashMap<&str, &str> =
        terminal_scope::tool_level_defaults().into_iter().collect();
    assert_eq!(defaults["ssh_port"], "22");
    assert_eq!(defaults["lifetime_seconds"], "300");
    assert_eq!(defaults["home_mode"], "auto");
    assert_eq!(defaults["docker_orphan_reaper"], "true");
    assert_eq!(defaults.len(), 11);
}
