//! Pure-data factory for auxiliary model configuration defaults.
//!
//! PARITY: hermes_cli/config_defaults_auxiliary.py @ a6d60ed (`_aux`).
//! PORT SEAM: the private Python helper is exposed as `auxiliary_defaults`;
//! `**extra` becomes an ordered slice of key/value pairs.

use serde_json::{Map, Value};

/// Standard auxiliary-task model block.
///
/// `reasoning_effort=false` omits that key (MoA blocks configure depth per
/// slot); `extra` keys are appended after the standard ones. Key order is
/// preserved because config snapshots are compared as serialized data.
pub fn auxiliary_defaults(timeout: i64, reasoning_effort: bool, extra: &[(&str, Value)]) -> Value {
    let mut block = Map::new();
    block.insert("provider".to_string(), Value::String("auto".to_string()));
    block.insert("model".to_string(), Value::String(String::new()));
    block.insert("base_url".to_string(), Value::String(String::new()));
    block.insert("api_key".to_string(), Value::String(String::new()));
    block.insert("timeout".to_string(), Value::from(timeout));
    block.insert("extra_body".to_string(), Value::Object(Map::new()));
    if reasoning_effort {
        block.insert("reasoning_effort".to_string(), Value::String(String::new()));
    }
    for (key, value) in extra {
        block.insert((*key).to_string(), value.clone());
    }
    Value::Object(block)
}
