//! Parity oracles for inventory key `tests.tools.test_local_env_blocklist`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_local_env_blocklist.py —
//! the child-environment policy cases (provider keys and adapter secrets never
//! reach children, profile passthrough, global env handling, shell quoting).
//! Profile manifests/plugin discovery need the CLI lane's resolver.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use hermes_tools::remote_common::{
    is_global_env, is_hermes_internal_secret, is_provider_env_blocklisted, prepend_unset,
    resolve_passthrough_env, shlex_quote, PassthroughSources,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn provider_and_adapter_secrets_never_reach_children() {
    // Upstream: test_adapter_and_provider_profile_secrets_never_reach_children.
    for name in [
        "OPENAI_API_KEY",
        "ANTHROPIC_API_KEY",
        "GEMINI_API_KEY",
        "FIRECRAWL_API_KEY",
    ] {
        assert!(
            is_provider_env_blocklisted(name, None),
            "not blocklisted: {name}"
        );
    }
    let mut registered = BTreeSet::new();
    registered.insert("CUSTOM_ADAPTER_SECRET".to_string());
    assert!(is_provider_env_blocklisted(
        "custom_adapter_secret",
        Some(&registered)
    ));
    assert!(!is_provider_env_blocklisted("SAFE_PUBLIC_VALUE", None));
}

#[test]
fn hermes_internal_markers_are_never_forwarded() {
    // Upstream: test_runtime_adapter_secret_follows_the_bound_profiles_registry.
    for name in [
        "HERMES_MODEL_API_KEY",
        "HERMES_DELEGATION_API_KEY",
        "AUXILIARY_OPENAI_API_KEY",
        "GATEWAY_RELAY_SECRET",
        "HERMES_CUSTOM_X_API_KEY",
    ] {
        assert!(is_hermes_internal_secret(name), "not internal: {name}");
    }
    assert!(!is_hermes_internal_secret("MY_APP_API_KEY"));
}

#[test]
fn passthrough_filters_implicit_secrets_but_keeps_explicit_opt_in() {
    // Upstream: test_terminal_child_observes_declared_policy.
    let _guard = ENV_LOCK.lock().expect("env lock");
    let mut sources = PassthroughSources::default();
    sources
        .passthrough_keys
        .insert("OPENAI_API_KEY".to_string());
    sources
        .passthrough_keys
        .insert("HBB_TEST_LOCAL_ENV_TOKEN".to_string());
    sources
        .registered_secrets
        .insert("HBB_TEST_LOCAL_ENV_TOKEN".to_string());
    let env_loader = || {
        let mut map = BTreeMap::new();
        map.insert(
            "HBB_TEST_LOCAL_ENV_TOKEN".to_string(),
            "from-dotenv".to_string(),
        );
        map
    };
    let (forwarded, unset) = resolve_passthrough_env(&[], &sources, &env_loader);
    assert!(forwarded.is_empty(), "secrets leaked: {forwarded:?}");
    assert!(unset.is_empty());

    let (forwarded, _) = resolve_passthrough_env(
        &["HBB_TEST_LOCAL_ENV_TOKEN".to_string()],
        &sources,
        &env_loader,
    );
    assert_eq!(
        forwarded
            .get("HBB_TEST_LOCAL_ENV_TOKEN")
            .map(String::as_str),
        Some("from-dotenv")
    );
}

#[test]
fn global_env_and_shell_quoting_follow_upstream() {
    // Upstream: test_pythonpath_literal_policy / test_env_poller_quotes_temp_paths_with_spaces.
    for name in ["PYTHONPATH", "PATH", "HOME", "HERMES_HOME"] {
        assert!(is_global_env(name), "not global: {name}");
    }
    assert!(!is_global_env("CUSTOM_ADAPTER_SECRET"));
    assert_eq!(shlex_quote(""), "''");
    assert_eq!(shlex_quote("SAFE_value-1"), "SAFE_value-1");
    assert_eq!(shlex_quote("/tmp/a path"), "'/tmp/a path'");
    assert_eq!(
        prepend_unset("echo ok", ["ZED", "ALPHA"]),
        "unset ALPHA ZED 2>/dev/null || true\necho ok"
    );
}
