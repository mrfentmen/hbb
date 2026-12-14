//! User-authorization decisions for the gateway runner.
//!
//! PARITY: `gateway/authz_mixin.py` @ a6d60ed. Upstream behavior tests:
//! `tests/gateway/test_buzz_authz.py` (npub/hex allowlists),
//! `tests/gateway/test_allowlist_qualified_ids.py` (qualified IDs),
//! `tests/gateway/test_unauthorized_dm_behavior.py` and
//! `tests/gateway/test_platform_entry_authz_fields.py`.
//!
//! The upstream mixin reads scoped secrets, adapter config and a live pairing
//! store. Those live in other lanes; their fresh values arrive here as data or
//! caller-supplied readers. This module owns the fail-closed allowlist parsing,
//! Nostr identity normalization and unauthorized-DM policy order.

use std::collections::BTreeSet;

use serde_json::Value;

/// `_GROUP_CHAT_TYPES` (line 26).
pub const GROUP_CHAT_TYPES: &[&str] = &["group", "forum", "channel"];
/// `_GROUP_FORUM_TYPES` (line 27).
pub const GROUP_FORUM_TYPES: &[&str] = &["group", "forum"];
/// `_TRUTHY` (line 28).
pub const TRUTHY: &[&str] = &["true", "1", "yes"];
/// `_GROUP_USER_ENV` (line 36).
pub const TELEGRAM_GROUP_USER_ENV: &str = "TELEGRAM_GROUP_ALLOWED_USERS";
/// Telegram's bundled `group_allowed_chats_env` declaration.
pub const TELEGRAM_GROUP_CHAT_ENV: &str = "TELEGRAM_GROUP_ALLOWED_CHATS";

/// `_BECH32_CHARSET` / `_BECH32_GENERATOR` (lines 111-112).
const BECH32_CHARSET: &str = "qpzry9x8gf2tvdw0s3jn54khce6mua7l";
const BECH32_GENERATOR: [u32; 5] = [0x3B6A57B2, 0x26508E6D, 0x1EA119FA, 0x3D4233DD, 0x2A1462B3];

fn bech32_polymod(values: &[usize]) -> u32 {
    let mut chk = 1_u32;
    for value in values {
        let top = chk >> 25;
        chk = (chk & 0x1FFFFFF) << 5 ^ *value as u32;
        for (i, gen) in BECH32_GENERATOR.iter().enumerate() {
            chk ^= if (top >> i) & 1 == 1 { *gen } else { 0 };
        }
    }
    chk
}

fn bech32_hrp_expand(hrp: &str) -> Vec<usize> {
    hrp.chars()
        .map(|c| (c as usize) >> 5)
        .chain(std::iter::once(0))
        .chain(hrp.chars().map(|c| (c as usize) & 31))
        .collect()
}

fn convertbits(data: &[usize], frombits: u32, tobits: u32, pad: bool) -> Option<Vec<u8>> {
    let mut acc = 0_u32;
    let mut bits = 0_u32;
    let mut ret = Vec::new();
    let maxv = (1_u32 << tobits) - 1;
    for value in data {
        let value = *value as u32;
        if (value >> frombits) != 0 {
            return None;
        }
        acc = (acc << frombits) | value;
        bits += frombits;
        while bits >= tobits {
            bits -= tobits;
            ret.push(((acc >> bits) & maxv) as u8);
        }
    }
    if pad && bits > 0 {
        ret.push(((acc << (tobits - bits)) & maxv) as u8);
    } else if !pad && (bits >= frombits || ((acc << (tobits - bits)) & maxv) != 0) {
        return None;
    }
    Some(ret)
}

/// `_npub_to_hex` (lines 149-163): decode an `npub1…` bech32 string to a
/// 64-character hex pubkey, else `None`.
pub fn npub_to_hex(npub: &str) -> Option<String> {
    let npub = npub.trim().to_ascii_lowercase();
    if !npub.starts_with("npub1") {
        return None;
    }
    let data: Vec<usize> = npub["npub1".len()..]
        .chars()
        .map(|c| BECH32_CHARSET.find(c))
        .collect::<Option<Vec<_>>>()?;
    let mut values = bech32_hrp_expand("npub");
    values.extend_from_slice(&data);
    if bech32_polymod(&values) != 1 {
        return None;
    }
    let decoded = convertbits(&data[..data.len().saturating_sub(6)], 5, 8, false)?;
    if decoded.len() != 32 {
        return None;
    }
    Some(decoded.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// `_normalize_nostr_allow_entries` (lines 166-173): add the hex form of every
/// valid npub entry; invalid entries are kept as-is (default-deny).
pub fn normalize_nostr_allow_entries(entries: &BTreeSet<String>) -> BTreeSet<String> {
    let mut normalized = entries.clone();
    for entry in entries {
        if entry.to_ascii_lowercase().starts_with("npub1") {
            if let Some(hex) = npub_to_hex(entry) {
                normalized.insert(hex);
            }
        }
    }
    normalized
}

/// `decode_json_list_literal` (`gateway/platforms/_shared.py:121-135`) followed
/// by `_coerce_allow_set` (lines 88-95): YAML list, JSON list literal string,
/// or comma-separated scalar — never a fail-open on malformed JSON.
pub fn coerce_allow_set(raw: Option<&Value>) -> BTreeSet<String> {
    let Some(raw) = raw else {
        return BTreeSet::new();
    };
    let decoded = match raw {
        Value::String(s) if s.trim_start().starts_with('[') => serde_json::from_str::<Value>(s)
            .ok()
            .filter(|v| v.is_array())
            .unwrap_or(raw.clone()),
        other => other.clone(),
    };
    if let Value::Array(items) = decoded {
        return items
            .iter()
            .map(py_string)
            .map(|part| part.trim().to_owned())
            .filter(|part| !part.is_empty())
            .collect();
    }
    py_string(&decoded)
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

fn py_string(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// `_allows` (lines 98-100). An empty allowlist grants nothing; only an
/// explicit `*` wildcard does.
pub fn allows(allowed: &BTreeSet<String>, candidate: Option<&str>) -> bool {
    allowed.contains("*") || candidate.is_some_and(|candidate| allowed.contains(candidate))
}

/// `_env_truthy` (lines 56-57). `env_reader` is the caller's scoped reader: a
/// secondary profile must never borrow the launch process's environment.
pub fn env_truthy(name: &str, env_reader: impl Fn(&str) -> String) -> bool {
    TRUTHY.contains(&env_reader(name).to_ascii_lowercase().as_str())
}

/// `_group_chat_env` (lines 66-71). `declared` is the platform registry
/// entry's `group_allowed_chats_env` (resolved by the caller).
pub fn group_chat_env(platform: Option<&str>, declared: Option<&str>) -> String {
    let Some(platform) = platform else {
        return String::new();
    };
    if let Some(name) = declared {
        return name.to_owned();
    }
    if platform == "telegram" {
        return TELEGRAM_GROUP_CHAT_ENV.to_owned();
    }
    String::new()
}

/// One persisted route used by `_space_has_thread_of_another_profile`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route<'a> {
    pub platform: &'a str,
    pub chat_id: &'a str,
    pub thread_id: Option<&'a str>,
    pub profile: &'a str,
}

/// `_space_has_thread_of_another_profile` (lines 45-53): a thread-less send
/// into a Google Chat space can reach another profile's thread.
pub fn space_has_thread_of_another_profile(
    routes: &[Route<'_>],
    space: &str,
    profile: &str,
) -> bool {
    routes.iter().any(|route| {
        route.platform == "google_chat"
            && route.thread_id.is_some_and(|thread| !thread.is_empty())
            && route.profile != profile
            && (route.chat_id == space
                || route
                    .thread_id
                    .is_some_and(|thread| thread.starts_with(&format!("{space}/threads/"))))
    })
}

/// Alias expansion a caller binds for a WhatsApp bridge home; other platforms
/// pass empty aliases. Both closures are real services in their own lanes.
pub struct IdentityAliases<'a> {
    pub expand: &'a dyn Fn(&str) -> Vec<String>,
    pub normalize: &'a dyn Fn(&str) -> Option<String>,
}

/// `_principal_matches_allowlist` (lines 176-203): check the qualified id, not
/// a bare `@` localpart. WhatsApp aliases expand for both sides; Buzz npubs
/// decode to the hex form inbound events carry.
pub fn principal_matches_allowlist(
    platform: Option<&str>,
    user_id: &str,
    allowed_ids: &BTreeSet<String>,
    aliases: &IdentityAliases<'_>,
) -> bool {
    let mut check_ids = BTreeSet::new();
    check_ids.insert(user_id.to_owned());
    let mut allowed = allowed_ids.clone();
    if matches!(platform, Some("whatsapp" | "whatsapp_cloud")) {
        let mut expanded = BTreeSet::new();
        for entry in allowed_ids {
            for alias in (aliases.expand)(entry) {
                expanded.insert(alias);
            }
        }
        if !expanded.is_empty() {
            allowed = expanded;
        }
        for alias in (aliases.expand)(user_id) {
            check_ids.insert(alias);
        }
        if let Some(normalized) = (aliases.normalize)(user_id) {
            check_ids.insert(normalized);
        }
    }
    if platform == Some("buzz") {
        allowed = normalize_nostr_allow_entries(&allowed);
        if user_id.starts_with("npub") {
            if let Some(hex) = npub_to_hex(user_id) {
                check_ids.insert(hex);
            }
        }
    }
    check_ids.intersection(&allowed).next().is_some()
}

/// Facts `_get_unauthorized_dm_behavior` reads (lines 952-994).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmBehaviorFacts<'a> {
    pub platform: Option<&'a str>,
    /// Config value only when the platform's own key is present.
    pub per_platform_override: Option<&'a str>,
    /// Global config value only when it is not the default `"pair"`.
    pub global_override: Option<&'a str>,
    pub dm_policy: &'a str,
    pub allowlist_suppresses_pairing: bool,
    pub allowed_users_env: Option<&'a str>,
    pub group_user_env: Option<&'a str>,
    pub group_chat_declared: Option<&'a str>,
    pub is_telegram: bool,
}

/// `_get_unauthorized_dm_behavior`: explicit config, Email silent drop,
/// adapter DM policy, then configured allowlists; default is pairing.
pub fn unauthorized_dm_behavior(
    facts: &DmBehaviorFacts<'_>,
    env_reader: impl Fn(&str) -> String,
) -> String {
    if let Some(behavior) = facts.per_platform_override {
        return behavior.to_owned();
    }
    if facts.platform == Some("email") {
        return "ignore".to_owned();
    }
    if let Some(behavior) = facts.global_override.filter(|behavior| *behavior != "pair") {
        return behavior.to_owned();
    }
    if let Some(platform) = facts.platform {
        if facts.dm_policy == "pairing" {
            return "pair".to_owned();
        }
        if matches!(facts.dm_policy, "allowlist" | "disabled") {
            return "ignore".to_owned();
        }
        let group_user = if facts.is_telegram {
            facts.group_user_env
        } else {
            None
        };
        let group_chat = group_chat_env(Some(platform), facts.group_chat_declared);
        let keys: Vec<&str> = if facts.allowlist_suppresses_pairing {
            [
                facts.allowed_users_env.unwrap_or_default(),
                group_user.unwrap_or_default(),
                group_chat.as_str(),
                "GATEWAY_ALLOWED_USERS",
            ]
            .to_vec()
        } else {
            vec!["GATEWAY_ALLOWED_USERS"]
        };
        if keys
            .iter()
            .any(|key| !key.is_empty() && !env_reader(key).trim().is_empty())
        {
            return "ignore".to_owned();
        }
    }
    "pair".to_owned()
}
