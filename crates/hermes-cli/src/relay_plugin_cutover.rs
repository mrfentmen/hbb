//! Shared migration guards for Hermes' native NeMo Relay ownership.
//!
//! PARITY: hermes_cli/relay_plugin_cutover.py @ a6d60ed.
//! PORT SEAM: config values and the environment are passed in as slices/maps
//! instead of being read from the frozen config and process lanes.

use std::collections::HashMap;

pub const RELAY_PLUGINS_CONFIG_ENV: &str = "HERMES_NEMO_RELAY_PLUGINS_TOML";

pub const LEGACY_RELAY_PLUGIN_KEYS: [&str; 2] = ["nemo_relay", "observability/nemo_relay"];

pub const LEGACY_RELAY_EXPORT_ENV_VARS: [&str; 12] = [
    "HERMES_NEMO_RELAY_ATOF_ENABLED",
    "HERMES_NEMO_RELAY_ATOF_OUTPUT_DIRECTORY",
    "HERMES_NEMO_RELAY_ATOF_FILENAME",
    "HERMES_NEMO_RELAY_ATOF_MODE",
    "HERMES_NEMO_RELAY_ATIF_ENABLED",
    "HERMES_NEMO_RELAY_ATIF_OUTPUT_DIRECTORY",
    "HERMES_NEMO_RELAY_ATIF_FILENAME_TEMPLATE",
    "HERMES_NEMO_RELAY_ATIF_AGENT_NAME",
    "HERMES_NEMO_RELAY_ATIF_AGENT_VERSION",
    "HERMES_NEMO_RELAY_ATIF_EXPORT_TIMEOUT_S",
    "HERMES_NEMO_RELAY_ATIF_MODEL_NAME",
    "HERMES_NEMO_RELAY_ATIF_SUBAGENT_EXPORT_MODE",
];

/// Removed Relay plugin identities present in a config value, sorted and unique.
pub fn legacy_relay_plugin_keys(values: &[String]) -> Vec<String> {
    let mut found: Vec<String> = values
        .iter()
        .filter(|value| LEGACY_RELAY_PLUGIN_KEYS.contains(&value.as_str()))
        .cloned()
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Non-empty legacy Relay exporter variables in `env`, sorted.
pub fn configured_legacy_relay_env_vars(env: &HashMap<&str, &str>) -> Vec<String> {
    let mut found: Vec<String> = LEGACY_RELAY_EXPORT_ENV_VARS
        .iter()
        .filter(|name| {
            env.get(**name)
                .is_some_and(|value| !value.trim().is_empty())
        })
        .map(|name| name.to_string())
        .collect();
    found.sort();
    found
}
