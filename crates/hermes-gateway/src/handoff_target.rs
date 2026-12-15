//! Where a `/handoff` lands: the current profile's home channel on a
//! platform the gateway can actually deliver to.
//!
//! PARITY: `gateway/handoff_target.py` @ a6d60ed (whole module, 43 LOC).
//!
//! Every surface that queues a handoff checks this before writing the row: a
//! platform with no live transport would sit `pending` until the client gives
//! up. The watcher re-resolves the live transport before dispatch.
//!
//! TRANSLATION NOTE: upstream delegates config loading and the platform
//! registry to `gateway.config` / `gateway.config_env` (separate ledger rows).
//! This module reads the real `HERMES_HOME/config.yaml` platform blocks
//! directly: `gateway.platforms.*` then `platforms.*` then
//! `gateway.<platform>` (later wins), and the pinned set of core and bundled
//! platform names. Env-driven enablement (`GATEWAY_RELAY_URL` and plugin
//! token env rows), the legacy `gateway.json` layer, and the runtime plugin
//! registry are not reimplemented here; relay fronting reads the same
//! `GATEWAY_RELAY_PLATFORMS` env source as upstream
//! `relay_platform_identities`. Discord link normalization belongs to
//! `gateway.config`, not this module; the home channel is returned as written.

use std::collections::BTreeMap;
use std::fmt;

use hermes_constants::get_hermes_home;
use serde_yaml::{Mapping, Value};

/// PARITY: `HandoffTargetError.reason` values.
pub const UNKNOWN_PLATFORM: &str = "unknown_platform";
pub const PLATFORM_NOT_ENABLED: &str = "platform_not_enabled";
pub const NO_HOME_CHANNEL: &str = "no_home_channel";

/// Core `Platform` members plus the bundled plugin directory names at the
/// pinned commit. A `<name>-platform` manifest key resolves to `<name>`.
const PLATFORM_NAMES: &[&str] = &[
    "local",
    "telegram",
    "discord",
    "whatsapp",
    "whatsapp_cloud",
    "slack",
    "signal",
    "mattermost",
    "matrix",
    "email",
    "sms",
    "api_server",
    "webhook",
    "msgraph_webhook",
    "bluebubbles",
    "relay",
    "a2a",
    "buzz",
    "google_chat",
    "irc",
    "line",
    "ntfy",
    "photon",
    "raft",
    "simplex",
    "teams",
];

/// PARITY: `HandoffTargetError(ValueError)` — `Display` is the reason, and
/// `platform` keeps the caller's original spelling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffTargetError {
    pub reason: &'static str,
    pub platform: String,
}

impl HandoffTargetError {
    fn new(reason: &'static str, platform: &str) -> Self {
        Self {
            reason,
            platform: platform.to_owned(),
        }
    }
}

impl fmt::Display for HandoffTargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason)
    }
}

impl std::error::Error for HandoffTargetError {}

/// PARITY: `gateway.config.HomeChannel`, the fields a handoff caller needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeChannel {
    pub platform: String,
    pub chat_id: String,
    pub name: String,
    pub thread_id: Option<String>,
    pub user_id: Option<String>,
    pub scope_id: Option<String>,
}

/// PARITY: `Platform(platform_name)` (`_missing_` strips/lower-cases and
/// resolves manifest aliases; nothing else is a platform).
fn canonical_platform(name: &str) -> Option<String> {
    let raw = name.trim().to_lowercase();
    if raw.is_empty() {
        return None;
    }
    let candidate = raw.strip_suffix("-platform").unwrap_or(&raw);
    if PLATFORM_NAMES.contains(&candidate) {
        Some(candidate.to_owned())
    } else {
        None
    }
}

fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value
        .as_mapping()
        .and_then(|map| map.get(Value::String(key.to_owned())))
}

fn as_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// PARITY: `config._coerce_bool` for the `enabled` field.
fn enabled(block: &Value) -> bool {
    match field(block, "enabled") {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(raw)) => {
            matches!(
                raw.trim().to_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        }
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        _ => false,
    }
}

fn merge_block(blocks: &mut BTreeMap<String, Value>, name: &str, block: &Value) {
    let Some(source) = block.as_mapping() else {
        return;
    };
    let entry = blocks
        .entry(name.to_owned())
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    if let Some(target) = entry.as_mapping_mut() {
        for (key, value) in source {
            if let Some(key) = key.as_str() {
                target.insert(Value::String(key.to_owned()), value.clone());
            }
        }
    }
}

/// PARITY: `merge_platform_sections` — nested `gateway.platforms` first,
/// top-level `platforms` next, and `gateway.<platform>` shorthand last.
fn platform_blocks(doc: &Value) -> BTreeMap<String, Value> {
    let mut blocks = BTreeMap::new();
    if !doc.is_mapping() {
        return blocks;
    }
    let gateway = field(doc, "gateway");
    let nested_platforms = gateway.and_then(|gateway| field(gateway, "platforms"));
    let root_platforms = field(doc, "platforms");
    for source in [nested_platforms, root_platforms] {
        let Some(source) = source.and_then(Value::as_mapping) else {
            continue;
        };
        for (key, block) in source {
            if let Some(name) = key.as_str() {
                if let Some(name) = canonical_platform(name) {
                    merge_block(&mut blocks, &name, block);
                }
            }
        }
    }
    if let Some(gateway) = gateway.and_then(Value::as_mapping) {
        for (key, block) in gateway {
            if let Some(name) = key.as_str() {
                if let Some(name) = canonical_platform(name) {
                    merge_block(&mut blocks, &name, block);
                }
            }
        }
    }
    blocks
}

fn load_platform_blocks() -> BTreeMap<String, Value> {
    let path = get_hermes_home().join("config.yaml");
    // Upstream falls back to defaults when config.yaml is absent or invalid.
    let Ok(raw) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let Ok(doc) = serde_yaml::from_str::<Value>(&raw) else {
        return BTreeMap::new();
    };
    platform_blocks(&doc)
}

/// PARITY: `HomeChannel.from_dict` — optional provenance fields are stored
/// only when non-empty.
fn parse_home(platform: &str, block: &Value) -> Option<HomeChannel> {
    let home = field(block, "home_channel")?;
    if !home.is_mapping() {
        return None;
    }
    let optional = |key: &str| field(home, key).and_then(as_text).filter(|s| !s.is_empty());
    let chat_id = field(home, "chat_id").and_then(as_text).unwrap_or_default();
    let platform = field(home, "platform")
        .and_then(as_text)
        .and_then(|name| canonical_platform(&name))
        .unwrap_or_else(|| platform.to_owned());
    let name = field(home, "name")
        .and_then(as_text)
        .unwrap_or_else(|| "Home".to_owned());
    Some(HomeChannel {
        platform,
        chat_id,
        name,
        thread_id: optional("thread_id"),
        user_id: optional("user_id"),
        scope_id: optional("scope_id"),
    })
}

/// PARITY: `_relay_fronts` — an enabled RELAY block fronts the platform names
/// named by `GATEWAY_RELAY_PLATFORMS`; with no names it fronts `relay` itself.
fn relay_fronts(blocks: &BTreeMap<String, Value>, platform_name: &str) -> bool {
    let relay_enabled = blocks.get("relay").is_some_and(enabled);
    if !relay_enabled {
        return false;
    }
    let raw = std::env::var("GATEWAY_RELAY_PLATFORMS").unwrap_or_default();
    let names: Vec<&str> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if names.is_empty() {
        return platform_name == "relay";
    }
    names.contains(&platform_name)
}

/// PARITY: `resolve_handoff_home` (upstream lines 29-43).
pub fn resolve_handoff_home(platform_name: &str) -> Result<HomeChannel, HandoffTargetError> {
    let Some(platform) = canonical_platform(platform_name) else {
        return Err(HandoffTargetError::new(UNKNOWN_PLATFORM, platform_name));
    };
    let blocks = load_platform_blocks();
    let block = blocks.get(&platform);
    let native_enabled = block.is_some_and(enabled);
    if !native_enabled && !relay_fronts(&blocks, platform_name) {
        return Err(HandoffTargetError::new(PLATFORM_NOT_ENABLED, platform_name));
    }
    let Some(home) = block.and_then(|block| parse_home(&platform, block)) else {
        return Err(HandoffTargetError::new(NO_HOME_CHANNEL, platform_name));
    };
    if home.chat_id.is_empty() {
        return Err(HandoffTargetError::new(NO_HOME_CHANNEL, platform_name));
    }
    Ok(home)
}
