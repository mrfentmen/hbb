//! Rust parity tests for `hermes_cli.config_defaults_auxiliary` @ a6d60ed.
//!
//! // PARITY: hermes_cli/config_defaults_auxiliary.py @ a6d60ed
//!
//! No dedicated upstream test file at pin; these cases pin the pure factory.

use hermes_cli::auxiliary_defaults;
use serde_json::json;

// TIER: unit — standard block includes reasoning_effort by default, in upstream key order.
#[test]
fn unit_aux_defaults_include_reasoning_effort() {
    assert_eq!(
        auxiliary_defaults(30, true, &[]),
        json!({
            "provider": "auto",
            "model": "",
            "base_url": "",
            "api_key": "",
            "timeout": 30,
            "extra_body": {},
            "reasoning_effort": ""
        })
    );
}

// TIER: unit — reasoning_effort=False omits the key entirely.
#[test]
fn unit_aux_defaults_can_omit_reasoning_effort() {
    let block = auxiliary_defaults(7, false, &[]);
    assert!(block.get("reasoning_effort").is_none());
    assert_eq!(block.get("timeout"), Some(&json!(7)));
}

// TIER: unit — extra keys are appended after standard keys and override in place.
#[test]
fn unit_aux_defaults_extra_keys() {
    let block = auxiliary_defaults(
        12,
        false,
        &[("depth", json!(2)), ("provider", json!("custom"))],
    );
    assert_eq!(block.get("provider"), Some(&json!("custom")));
    assert_eq!(block.get("depth"), Some(&json!(2)));
    let keys: Vec<&str> = block
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        vec![
            "provider",
            "model",
            "base_url",
            "api_key",
            "timeout",
            "extra_body",
            "depth"
        ]
    );
}
