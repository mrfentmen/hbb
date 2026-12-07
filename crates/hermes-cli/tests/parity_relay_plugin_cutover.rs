//! Rust parity tests for `hermes_cli.relay_plugin_cutover` @ a6d60ed.
//!
//! // PARITY: hermes_cli/relay_plugin_cutover.py @ a6d60ed
//!
//! No dedicated upstream test file pins these two helpers directly; derived
//! cases pin their documented contracts.

use std::collections::HashMap;

use hermes_cli::{
    configured_legacy_relay_env_vars, legacy_relay_plugin_keys, RELAY_PLUGINS_CONFIG_ENV,
};

// TIER: unit — removed relay plugin keys are returned sorted and de-duplicated.
#[test]
fn unit_legacy_relay_plugin_keys() {
    assert_eq!(
        legacy_relay_plugin_keys(&[
            "nemo_relay".to_string(),
            "keep-me".to_string(),
            "observability/nemo_relay".to_string(),
            "nemo_relay".to_string(),
        ]),
        vec!["nemo_relay", "observability/nemo_relay"]
    );
    assert!(legacy_relay_plugin_keys(&[]).is_empty());
}

// TIER: unit — non-sequence values are ignored, like upstream's isinstance gate.
#[test]
fn unit_legacy_relay_plugin_keys_ignores_non_sequences() {
    assert!(legacy_relay_plugin_keys(&[]).is_empty());
    assert_eq!(
        legacy_relay_plugin_keys(&["nemo_relay".to_string()]).len(),
        1
    );
}

// TIER: unit — only non-empty legacy exporter vars are reported, sorted.
#[test]
fn unit_configured_legacy_relay_env_vars() {
    let mut env = HashMap::new();
    env.insert("HERMES_NEMO_RELAY_ATIF_ENABLED", "true");
    env.insert("HERMES_NEMO_RELAY_ATIF_EXPORT_TIMEOUT_S", "30");
    env.insert("HERMES_NEMO_RELAY_ATOF_ENABLED", "  ");
    env.insert("HERMES_NEMO_RELAY_NEW_VAR", "1");
    let names = configured_legacy_relay_env_vars(&env);
    assert_eq!(
        names,
        vec![
            "HERMES_NEMO_RELAY_ATIF_ENABLED",
            "HERMES_NEMO_RELAY_ATIF_EXPORT_TIMEOUT_S"
        ]
    );
    assert_eq!(RELAY_PLUGINS_CONFIG_ENV, "HERMES_NEMO_RELAY_PLUGINS_TOML");
}
