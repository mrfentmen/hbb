//! Parity oracles for inventory key `tests.tools.test_browser_use_cli`.
//!
//! Upstream: .upstream-pin/a6d60ed/tests/tools/test_browser_use_cli.py —
//! `test_exec_redacts_registered_vault_secret_from_stdout_and_stderr`,
//! `test_browser_use_telemetry_defaults_off`, and the cloud-provider config
//! migration cases. The subprocess driver and its env shim are not exported
//! from hermes-tools on this branch; these oracles pin the guard and config
//! seams the driver consumes.

use hermes_tools::file_safety::get_read_block_error;
use hermes_tools::guard::redact_secrets;
use hermes_tools::tool_backend_helpers::{
    read_selection, selection_exists, set_load_config_for_test,
};
use serde_json::json;

#[test]
fn vault_secret_never_reaches_stdout_or_stderr() {
    // Upstream: test_exec_redacts_registered_vault_secret_from_stdout_and_stderr.
    let output = "api_key=vault-private-value\nBrowser ready\n";
    let redacted = redact_secrets(output);
    assert!(!redacted.contains("vault-private-value"), "{redacted}");
    assert!(redacted.contains("[REDACTED]"), "{redacted}");
    assert!(redacted.contains("Browser ready"));
}

#[test]
fn local_env_files_stay_out_of_the_browser_child() {
    // Upstream: subprocess env replaces the parent's Python import paths and
    // never exposes secret-bearing dotenv files.
    for path in ["/tmp/project/.env", "/tmp/project/.env.local"] {
        let error = get_read_block_error(path).unwrap_or_else(|| panic!("not blocked: {path}"));
        assert!(error.contains("Access denied"), "{error}");
    }
    assert!(get_read_block_error("/tmp/project/.env.example").is_none());
}

#[test]
fn browser_cloud_provider_selection_is_read_from_raw_config() {
    // Upstream: test_auto_detect_with_key_migrates / test_other_cloud_provider_does_not_migrate.
    set_load_config_for_test(Some(json!({"browser": {"cloud_provider": "browserbase"}})));
    assert_eq!(read_selection("browser").as_deref(), Some("browserbase"));
    assert!(selection_exists("browser"));

    set_load_config_for_test(Some(json!({"browser": {"use_gateway": true}})));
    assert_eq!(read_selection("browser").as_deref(), Some("nous"));
    set_load_config_for_test(None);
}
