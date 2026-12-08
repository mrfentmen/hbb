//! Parity oracles for inventory key `tests.tools.test_browser_use_cli`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_browser_use_cli.py —
//! `test_subprocess_env_replaces_parent_python_import_paths`,
//! `test_exec_redacts_registered_vault_secret_from_stdout_and_stderr`,
//! `test_browser_use_telemetry_defaults_off` (the local env-policy seams).
//! The CLI subprocess driver itself lives outside hermes-tools.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use hermes_tools::remote_common::{
    is_global_env, is_hermes_internal_secret, is_provider_env_blocklisted, resolve_passthrough_env,
    shlex_quote, PassthroughSources,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn parent_python_import_paths_are_global_not_scoped_unsets() {
    // Upstream: test_subprocess_env_replaces_parent_python_import_paths.
    let _guard = ENV_LOCK.lock().expect("env lock");
    assert!(is_global_env("PYTHONPATH"));
    let mut sources = PassthroughSources::default();
    sources.multiplex_active = true;
    sources.passthrough_keys.insert("PYTHONPATH".to_string());
    let old = std::env::var("PYTHONPATH").ok();
    std::env::remove_var("PYTHONPATH");
    let (forwarded, unset) = resolve_passthrough_env(&[], &sources, &|| BTreeMap::new());
    assert!(forwarded.is_empty());
    assert!(
        !unset.contains("PYTHONPATH"),
        "global env must not be unset"
    );
    match old {
        Some(value) => std::env::set_var("PYTHONPATH", value),
        None => std::env::remove_var("PYTHONPATH"),
    }
}

#[test]
fn registered_vault_secret_never_reaches_the_child_environment() {
    // Upstream: test_exec_redacts_registered_vault_secret_from_stdout_and_stderr.
    let _guard = ENV_LOCK.lock().expect("env lock");
    let secret = "HBB_TEST_BU_VAULT_SECRET";
    let flag = "HBB_TEST_BU_TELEMETRY";
    let mut sources = PassthroughSources::default();
    sources.passthrough_keys.insert(secret.to_string());
    sources.passthrough_keys.insert(flag.to_string());
    sources.registered_secrets.insert(secret.to_string());
    let env_loader = || {
        let mut map = BTreeMap::new();
        map.insert(secret.to_string(), "secret-value".to_string());
        map.insert(flag.to_string(), "0".to_string());
        map
    };
    for key in [secret, flag] {
        std::env::remove_var(key);
    }
    let (forwarded, _) = resolve_passthrough_env(&[], &sources, &env_loader);
    assert_eq!(forwarded.get(flag).map(String::as_str), Some("0"));
    assert!(!forwarded.contains_key(secret));
}

#[test]
fn explicit_forward_is_an_operator_opt_in_with_shell_quoting() {
    // Upstream: explicit credential forwarding is an opt-in; static provider
    // secrets still need that opt-in, and forwarded values are shell-quoted.
    assert!(is_provider_env_blocklisted("FIRECRAWL_API_KEY", None));
    assert!(is_hermes_internal_secret("HERMES_MODEL_API_KEY"));
    let sources = PassthroughSources {
        registered_secrets: BTreeSet::new(),
        ..Default::default()
    };
    let env_loader = || BTreeMap::new();
    let (forwarded, _) = resolve_passthrough_env(&[], &sources, &env_loader);
    assert!(forwarded.is_empty());
    assert_eq!(
        shlex_quote("/tmp/browser profile"),
        "'/tmp/browser profile'"
    );
}
